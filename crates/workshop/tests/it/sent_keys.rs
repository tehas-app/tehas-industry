//! A sender gives its message a key, so a message posted again is in the
//! chat once (#3354).

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use http_body_util::{BodyExt, Empty};
use mcp::chat::{Chat, ChatError};
use serde_json::{Value, json};
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{AccountKind, Site, Standing};
use testing::TestDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::web::{App, MESSAGE_MAX, MESSAGES_PER_HOUR, Sender};
use workshop_auth::{Auth, Person, Sites};
use workshop_sessions::{Keep, Kind, Sink};
use workshop_sync::{Known, SENT_KEPT, Store};

use crate::doors::{self, Doors};
use crate::support::{Double, FACTORY, LANDING};

const CHAT: &str = "chat.example.org";

/// Two senders to the same factory.
const ONE: &str = "key-of-one";
const TWO: &str = "key-of-two";

struct Server {
    /// Its socket's folder: a store's folder has two workshops, one after
    /// the other.
    _socket: TestDir,
    app: Arc<App>,
    doors: Doors,
    /// The handle of somebody who may read the chat.
    reader: String,
    store: Arc<Store>,
    session: Arc<Double>,
    /// What the open pages of the chat are told: the factory and the line.
    pages: broadcast::Receiver<(String, i64)>,
}

fn dir() -> TestDir {
    TestDir::new("sent-keys")
}

/// The workshop over the store in `dir`: started twice, it is one that
/// restarted.
async fn server(dir: &Path) -> Server {
    let store = Arc::new(Store::open(&dir.join("chat.db")).unwrap());
    let (notify, pages) = broadcast::channel(64);
    let session = Arc::new(Double::default());
    let sink: Arc<dyn Sink> = session.clone();
    let app = App::new(store.clone(), notify, vec![(FACTORY.to_string(), sink)]);
    let sender = |name: &str, key: &str| Sender {
        name: name.into(),
        key: redact::Secret::new(key),
        factories: BTreeSet::from([FACTORY.to_owned()]),
    };
    app.senders_with(vec![sender("one", ONE), sender("two", TWO)]);
    app.sign_in_with(Arc::new(Auth::new(Sites {
        origin: format!("http://{LANDING}"),
    })));
    app.set_known(Known {
        factories: [FACTORY.to_owned()].into(),
        repos: BTreeMap::from([(FACTORY.to_owned(), "acme/web".to_owned())]),
        endpoints: Vec::new(),
    });
    let person = Person::new("jules".into(), "gho_jules".into());
    let world = World::new()
        .with_account(&person.login, AccountKind::Person, Standing::Read)
        .person(person.key(), &person.login);
    let site = Arc::new(FakeSite::new(&world)) as Arc<dyn Site>;
    app.keep_tickets(
        vec![crate::landing_reads::setup_of(FACTORY, "acme/web")],
        BTreeMap::from([(FACTORY.to_owned(), site)]),
    );
    let socket = TestDir::new("sent-keys-socket");
    let doors = Doors::of(&app, socket.path());
    let reader = doors.handle(person);
    Server {
        _socket: socket,
        app,
        doors,
        reader,
        store,
        session,
        pages,
    }
}

impl Server {
    async fn post(&self, sender: &str, body: &Value) -> (u16, Value) {
        self.ask("POST", "messages", sender, &body.to_string())
            .await
    }

    async fn get(&self, sender: &str, path: &str) -> (u16, Value) {
        self.ask("GET", path, sender, "").await
    }

    async fn ask(&self, method: &str, path: &str, sender: &str, body: &str) -> (u16, Value) {
        let path = format!("/api/{FACTORY}/{path}");
        let bearer = format!("Bearer {sender}");
        let with = [("authorization", bearer.as_str())];
        let ask = (method, CHAT, path.as_str());
        let got = self.doors.ask(ask, None, &with, body).await;
        (got.status, got.json())
    }

    /// The chat's lines, as its reader gets them.
    async fn lines(&self) -> Value {
        let path = format!("/api/{FACTORY}/lines");
        let ask = ("GET", CHAT, path.as_str());
        let got = self.doors.ask(ask, Some(&self.reader), &[], "").await;
        assert_eq!(got.status, 200, "{got:?}");
        got.json()
    }

    async fn message(&self, sender: &str, key: &str, text: &str) -> (u16, Value) {
        self.post(sender, &json!({"key": key, "message": text}))
            .await
    }

    /// The senders' messages in the chat: number, sender and text.
    fn chat(&self) -> Vec<(i64, String, String)> {
        let lines = self.store.since(FACTORY, 0, 1000).unwrap();
        lines
            .into_iter()
            .filter(|(_, l)| l.kind == Kind::Sender)
            .map(|(seq, l)| (seq, l.from.unwrap(), l.text))
            .collect()
    }

    fn heard(&self) -> usize {
        self.session.got().len()
    }
}

/// `{"id": id, "repeated": repeated}`, taken.
fn taken(id: i64, repeated: bool) -> (u16, Value) {
    (202, json!({"id": id, "repeated": repeated}))
}

/// The open pages of the chat hear of the message once, as of any other.
#[tokio::test]
async fn the_open_pages_hear_of_a_message_with_a_key_once() {
    let d = dir();
    let mut s = server(d.path()).await;
    let (_, first) = s.message(ONE, "k-1", "hold #12").await;
    let id = first["id"].as_i64().unwrap();
    assert_eq!(s.pages.try_recv(), Ok((FACTORY.to_owned(), id)));
    assert_eq!(s.message(ONE, "k-1", "hold #12").await, taken(id, true));
    assert!(s.pages.try_recv().is_err(), "a repeat is told to nobody");
    assert_eq!(s.message(ONE, "k-1", "hold #13").await.0, 409);
    assert!(s.pages.try_recv().is_err(), "a refusal is told to nobody");
}

#[tokio::test]
async fn a_message_posted_again_is_in_the_chat_once() {
    let d = dir();
    let s = server(d.path()).await;
    let (status, first) = s.message(ONE, "k-1", "hold #12").await;
    let id = first["id"].as_i64().unwrap();
    assert_eq!((status, first), taken(id, false));
    assert_eq!(s.post(TWO, &json!({"text": "other"})).await.0, 202);
    assert_eq!(s.message(ONE, "k-1", "hold #12").await, taken(id, true));
    let one = (id, "one".to_owned(), "hold #12".to_owned());
    assert_eq!(s.chat()[0], one);
    assert_eq!((s.chat().len(), s.heard()), (2, 2));
}

/// A server on the way to the workshop at `to`, which asks it for the chat's
/// site. Of the first connection it passes on what is asked, waits until the
/// workshop answers, and breaks it without a word of the answer.
async fn way_that_breaks_once(to: SocketAddr) -> SocketAddr {
    let way = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = way.local_addr().unwrap();
    tokio::spawn(async move {
        for breaks in [true, false] {
            let (mut from, _) = way.accept().await.unwrap();
            let mut on = TcpStream::connect(to).await.unwrap();
            let mut asked = Vec::new();
            while !asked.ends_with(b"\"}") {
                assert_ne!(from.read_buf(&mut asked).await.unwrap(), 0);
            }
            let asked = String::from_utf8(asked).unwrap();
            let site = asked.replace(&at.to_string(), CHAT);
            on.write_all(site.as_bytes()).await.unwrap();
            assert_eq!(on.peek(&mut [0; 1]).await.unwrap(), 1);
            if !breaks {
                let _ = tokio::io::copy_bidirectional(&mut from, &mut on).await;
            }
        }
    });
    at
}

/// The connection breaks after the workshop took the message and before its
/// answer: the sender tries again and has the message's number.
#[tokio::test]
async fn a_sender_that_got_no_answer_tries_again() {
    let d = dir();
    let s = server(d.path()).await;
    let at = way_that_breaks_once(doors::port(&s.app)).await;
    let chat = Chat::new(&format!("http://{at}"), ONE.into()).unwrap();
    let lost = chat.send_once(FACTORY, "k-1", "hold #12").await;
    assert!(matches!(lost, Err(ChatError::Failed(_))), "{lost:?}");
    assert_eq!(s.chat().len(), 1, "the workshop took it");
    let id = chat.send_once(FACTORY, "k-1", "hold #12").await;
    assert_eq!(id, Ok(s.chat()[0].0.unsigned_abs()));
    assert_eq!((s.chat().len(), s.heard()), (1, 1));
}

/// The same with a restart between the two tries.
#[tokio::test]
async fn a_key_is_known_after_a_restart() {
    let d = dir();
    let before = server(d.path()).await;
    let (_, first) = before.message(ONE, "k-1", "hold #12").await;
    let id = first["id"].as_i64().unwrap();
    let s = server(d.path()).await;
    assert_eq!(s.message(ONE, "k-1", "hold #12").await, taken(id, true));
    assert_eq!((s.chat().len(), s.heard()), (1, 0));
}

#[tokio::test]
async fn a_key_is_its_senders_own() {
    let d = dir();
    let s = server(d.path()).await;
    let (_, one) = s.message(ONE, "k-1", "hold #12").await;
    let (_, two) = s.message(TWO, "k-1", "hold #12").await;
    assert_eq!(two["repeated"], json!(false));
    assert_ne!(one["id"], two["id"]);
    let from: Vec<_> = s.chat().into_iter().map(|(_, from, _)| from).collect();
    assert_eq!(from, ["one", "two"]);
    assert_eq!(s.heard(), 2);
    // A key of another text of the other sender is refused by its own alone.
    assert_eq!(s.message(TWO, "k-2", "free #12").await.0, 202);
    assert_eq!(s.message(ONE, "k-2", "hold #13").await.0, 202);
}

#[tokio::test]
async fn a_key_of_another_text_is_refused() {
    let d = dir();
    let s = server(d.path()).await;
    assert_eq!(s.message(ONE, "k-1", "hold #12").await.0, 202);
    let (status, v) = s.message(ONE, "k-1", "hold #13").await;
    assert_eq!(status, 409, "{v}");
    let said = "this key was used for a message with another text: \
                give each message a key of its own";
    assert_eq!(v["title"], said);
    // A break at the end is another text too: it is compared byte for byte.
    assert_eq!(s.message(ONE, "k-1", "hold #12\n").await.0, 409);
    assert_eq!((s.chat().len(), s.heard()), (1, 1));
}

#[tokio::test]
async fn messages_at_once_under_one_key_are_one() {
    let d = dir();
    let s = server(d.path()).await;
    // As many as the hour allows but one: each counted, the last message
    // below would be one too many.
    for n in 0..MESSAGES_PER_HOUR - 2 {
        let text = json!({"text": format!("m{n}")});
        assert_eq!(s.post(ONE, &text).await.0, 202);
    }
    let post = || s.message(ONE, "k-1", "hold #12");
    let all = tokio::join!(post(), post(), post(), post(), post(), post());
    let all = [all.0, all.1, all.2, all.3, all.4, all.5];
    let id = s.chat().last().unwrap().0;
    let first = all.iter().filter(|a| **a == taken(id, false)).count();
    let again = all.iter().filter(|a| **a == taken(id, true)).count();
    assert_eq!((first, again), (1, 5), "{all:?}");
    assert_eq!(s.chat().len(), MESSAGES_PER_HOUR - 1);
    assert_eq!(s.heard(), MESSAGES_PER_HOUR - 1);
    assert_eq!(s.message(ONE, "k-2", "the last").await.0, 202);
}

/// A message sent again is not one more of the hour's, and is answered when
/// they are used up. A new one under a key is counted as any other.
#[tokio::test]
async fn a_message_sent_again_is_not_counted() {
    let d = dir();
    let s = server(d.path()).await;
    for n in 0..MESSAGES_PER_HOUR {
        let (key, text) = (format!("k-{n}"), format!("m{n}"));
        assert_eq!(s.message(ONE, &key, &text).await.0, 202);
        assert_eq!(s.message(ONE, &key, &text).await.1["repeated"], json!(true));
    }
    assert_eq!(s.message(ONE, "k-new", "one more").await.0, 429);
    assert_eq!(s.message(ONE, "k-0", "m0").await.0, 202);
    assert_eq!(s.message(ONE, "k-0", "m1").await.0, 409);
    assert_eq!(s.chat().len(), MESSAGES_PER_HOUR);
}

#[tokio::test]
async fn a_key_or_a_body_that_is_none_is_refused() {
    let d = dir();
    let s = server(d.path()).await;
    let bad_key = "a key is 1 to 128 characters: letters A to Z and a to z, digits, and - _ . :";
    let no_text = "the message has no text";
    let in_message = "a message with a key has its text in `message`, not in `text`";
    let long = "k".repeat(129);
    for (body, why) in [
        (json!({"key": "", "message": "x"}), bad_key),
        (json!({"key": long, "message": "x"}), bad_key),
        (json!({"key": "a b", "message": "x"}), bad_key),
        (json!({"key": "k\n", "message": "x"}), bad_key),
        (json!({"key": "käy", "message": "x"}), bad_key),
        (json!({"key": 7, "message": "x"}), bad_key),
        (json!({"key": "k", "text": "x"}), in_message),
        (json!({"key": "k", "text": "x", "message": "x"}), in_message),
        (json!({"key": "k"}), no_text),
        (json!({"key": "k", "message": " \n"}), no_text),
        (json!({"key": "k", "message": 7}), no_text),
        (json!({"message": "x"}), no_text),
    ] {
        let (status, v) = s.post(ONE, &body).await;
        assert_eq!((status, &v["title"]), (400, &json!(why)), "{body}");
    }
    let long = "x".repeat(MESSAGE_MAX + 1);
    assert_eq!(s.message(ONE, "k", &long).await.0, 413);
    assert_eq!((s.chat().len(), s.heard()), (0, 0));
    // Every character a key may have, at its longest; and none of the above
    // took its key.
    let whole = format!("aZ09-_.:{}", "k".repeat(120));
    assert_eq!(s.message(ONE, &whole, "x").await.0, 202);
    assert_eq!(s.message(ONE, "k", "x").await.1["repeated"], json!(false));
}

#[tokio::test]
async fn a_message_without_a_key_is_as_it_was() {
    let d = dir();
    let s = server(d.path()).await;
    for body in [json!({"text": "x"}), json!({"text": "x", "key": null})] {
        let (status, v) = s.post(ONE, &body).await;
        let id = s.chat().last().unwrap().0;
        assert_eq!((status, v), (202, json!({"id": id})));
    }
    assert_eq!((s.chat().len(), s.heard()), (2, 2));
}

#[tokio::test]
async fn a_key_that_ran_out_is_a_new_one() {
    let d = dir();
    let s = server(d.path()).await;
    let (_, first) = s.message(ONE, "k-1", "hold #12").await;
    let db = rusqlite::Connection::open(d.path().join("chat.db")).unwrap();
    let older = |by: i64| {
        let n = db.execute("UPDATE sent_keys SET at = at - ?1", [by]);
        assert_eq!(n, Ok(1));
    };
    older(SENT_KEPT - 60);
    let again = s.message(ONE, "k-1", "hold #12").await.1;
    assert_eq!(again, json!({"id": first["id"], "repeated": true}));
    older(60);
    let (status, v) = s.message(ONE, "k-1", "another text").await;
    assert_eq!((status, &v["repeated"]), (202, &json!(false)));
    assert_ne!(v["id"], first["id"]);
    assert_eq!((s.chat().len(), s.heard()), (2, 2));
}

/// A message the store does not keep whole is not there at all, and its key
/// is free.
#[tokio::test]
async fn a_message_that_is_not_kept_leaves_its_key_free() {
    let d = dir();
    let s = server(d.path()).await;
    let db = rusqlite::Connection::open(d.path().join("chat.db")).unwrap();
    let stop = "CREATE TRIGGER stop BEFORE INSERT ON sent_keys
         BEGIN SELECT RAISE(ABORT, 'no room'); END";
    db.execute_batch(stop).unwrap();
    let (status, v) = s.message(ONE, "k-1", "hold #12").await;
    let said = json!("the message could not be kept");
    assert_eq!((status, &v["title"]), (500, &said));
    assert_eq!((s.chat().len(), s.heard()), (0, 0));
    db.execute_batch("DROP TRIGGER stop").unwrap();
    let (_, v) = s.message(ONE, "k-1", "hold #12").await;
    assert_eq!(v["repeated"], json!(false));
    assert_eq!((s.chat().len(), s.heard()), (1, 1));
}

/// A message that a restart left says so to its sender alone, and at its
/// line in the chat; the same post again is a repeat and hands nothing to
/// the session.
#[tokio::test]
async fn a_message_that_a_restart_left_says_so() {
    let d = dir();
    let s = server(d.path()).await;
    let done = s.message(ONE, "k-1", "done").await.1["id"]
        .as_i64()
        .unwrap();
    s.store.set_answer(FACTORY, done, "it is").unwrap();
    let left = s.message(ONE, "k-2", "left").await.1["id"]
        .as_i64()
        .unwrap();
    s.store
        .leave_unanswered(FACTORY, 1_800_000_000, &|_| None)
        .unwrap();
    let s = server(d.path()).await;
    let answered = json!({"state": "answered", "answer": "it is"});
    let path = |id: i64| format!("messages/{id}");
    assert_eq!(s.get(ONE, &path(done)).await, (200, answered));
    let why = "the workshop started again before this message was answered";
    let gone = (200, json!({"state": "not-answered", "why": why}));
    assert_eq!(s.get(ONE, &path(left)).await, gone);
    assert_eq!(s.get(TWO, &path(left)).await.0, 404);
    // Posted again it is a repeat, for its sender to read the same of.
    assert_eq!(s.message(ONE, "k-2", "left").await, taken(left, true));
    assert_eq!(s.heard(), 0);
    assert_eq!(s.get(ONE, &path(left)).await, gone);
    // One posted now waits, as before.
    let new = s.message(ONE, "k-3", "new").await.1["id"].as_i64().unwrap();
    let waiting = (200, json!({"state": "waiting"}));
    assert_eq!(s.get(ONE, &path(new)).await, waiting);

    let states = |lines: &Value| -> Vec<(i64, Value)> {
        let lines = lines.as_array().unwrap().iter();
        lines
            .map(|l| (l["seq"].as_i64().unwrap(), l["state"].clone()))
            .collect()
    };
    let want = [
        (done, Value::Null),
        (left, json!("not-answered")),
        (new, Value::Null),
    ];
    assert_eq!(states(&s.lines().await), want);

    // And the page that is open has the same.
    let path = format!("/api/{FACTORY}/events?viewer=w1&after=0");
    let ask = ("GET", CHAT, path.as_str());
    let page = s.doors.open(ask, Some(&s.reader), &[], Empty::new()).await;
    assert_eq!(page.status(), 200, "no stream");
    let mut page = page.into_body();
    let mut read = Vec::new();
    let last = format!("\"seq\":{new}");
    while !String::from_utf8_lossy(&read).contains(&last) {
        let piece = page.frame().await.expect("the stream ended").unwrap();
        read.extend_from_slice(piece.data_ref().unwrap());
    }
    let read = String::from_utf8_lossy(&read).into_owned();
    let of = |id: i64| {
        let of = format!("\"seq\":{id}");
        read.lines().find(|l| l.contains(&of)).unwrap().to_owned()
    };
    let state = "\"state\":\"not-answered\"";
    assert!(of(left).contains(state), "{read}");
    assert!(!of(done).contains(state), "{read}");
}
