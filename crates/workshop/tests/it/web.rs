use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use queue::{Epic, Item, Order, Pin, State, Unnamed, View};
use serde_json::{Value, json};
use tehas_ports::fake::World;
use tehas_ports::{AccountKind, Standing};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::web::{App, BODY_MAX, MESSAGE_MAX, MESSAGES_PER_HOUR, Sender, TAIL_MAX};
use workshop::{KIT_JS, MILESTONES_JS};
use workshop_sessions::{Input, Keep, Kind, Line, Sink};
use workshop_sync::Store;

use crate::support::{
    Double, FACTORY, LANDING, REPO, WIZARD, WIZARD_KEY, code_in, frame_path, item,
    made_up_sign_ins, padded, seconds_now,
};

const CHAT: &str = "chat.example.org";
/// A sender's key for `FACTORY`, and one of a sender for another factory.
const KEY: &str = "key-of-work-session";
const ELSEWHERE_KEY: &str = "key-of-elsewhere";
/// A second sender to the same factory.
const SCRIPT_KEY: &str = "key-of-release-script";

fn dir() -> TestDir {
    TestDir::new("chat-web")
}

/// Epic #1 with parts #2 and #3; loose #9 and #10.
fn view() -> View {
    let mut epics = BTreeMap::new();
    epics.insert(
        1,
        Epic {
            epic: 1,
            title: "Maps".into(),
            parts: vec![item(2, State::CanStart), item(3, State::NeedsApproval)],
        },
    );
    let mut loose = BTreeMap::new();
    loose.insert(9, item(9, State::CanStart));
    loose.insert(10, item(10, State::CanStart));
    View {
        epics,
        loose,
        ..View::default()
    }
}

struct Server {
    _dir: TestDir,
    addr: SocketAddr,
    /// The database file, for a test that plants a row under the store.
    db: PathBuf,
    store: Arc<Store>,
    session: Arc<Double>,
    app: Arc<App>,
}

async fn server() -> Server {
    let d = dir();
    let db = d.path().join("chat.db");
    let store = Arc::new(Store::open(&db).unwrap());
    let (notify, _) = broadcast::channel(64);
    let session = Arc::new(Double::default());
    let sink: Arc<dyn Sink> = session.clone();
    let app = App::new(store.clone(), notify, vec![(FACTORY.to_string(), sink)]);
    app.synced(FACTORY, view(), vec![2]).await.unwrap();
    app.senders_with(vec![
        Sender {
            name: "work-session".into(),
            key: redact::Secret::new(KEY),
            factories: BTreeSet::from([FACTORY.to_owned()]),
        },
        Sender {
            name: "release-script".into(),
            key: redact::Secret::new(SCRIPT_KEY),
            factories: BTreeSet::from([FACTORY.to_owned()]),
        },
        Sender {
            name: "elsewhere".into(),
            key: redact::Secret::new(ELSEWHERE_KEY),
            factories: BTreeSet::from(["acme-api".to_owned()]),
        },
    ]);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(app.clone().serve(listener));
    Server {
        _dir: d,
        addr,
        db,
        store,
        session,
        app,
    }
}

impl Server {
    fn lines(&self) -> Vec<Line> {
        self.store
            .since(FACTORY, 0, 1000)
            .unwrap()
            .into_iter()
            .map(|(_, l)| l)
            .collect()
    }

    fn notes(&self) -> Vec<String> {
        self.lines()
            .into_iter()
            .filter(|l| l.kind == Kind::Note)
            .map(|l| l.text)
            .collect()
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        host: &str,
        viewer: Option<&str>,
        body: Option<String>,
    ) -> Response<Incoming> {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", host);
        if let Some(v) = viewer {
            req = req.header("x-viewer", v);
        }
        let body = body.unwrap_or_default();
        if !body.is_empty() {
            req = req.header("content-type", "application/json");
        }
        tx.send_request(req.body(Full::new(Bytes::from(body))).unwrap())
            .await
            .unwrap()
    }

    async fn ask(
        &self,
        method: &str,
        path: &str,
        viewer: Option<&str>,
        body: Option<Value>,
    ) -> (u16, String) {
        let resp = self
            .send(method, path, CHAT, viewer, body.map(|b| b.to_string()))
            .await;
        let status = resp.status().as_u16();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    async fn say(&self, viewer: &str, text: &str) -> (u16, String) {
        self.ask(
            "POST",
            &format!("/api/{FACTORY}/say"),
            Some(viewer),
            Some(json!({"text": text})),
        )
        .await
    }

    /// A sender's `POST /api/<factory>/messages`, with `key` as its bearer
    /// key and the cookie of `cookie`, if any.
    async fn message(&self, key: Option<&str>, cookie: Option<&str>, text: &str) -> (u16, Value) {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method("POST")
            .uri(format!("/api/{FACTORY}/messages"))
            .header("host", CHAT)
            .header("content-type", "application/json");
        if let Some(k) = key {
            req = req.header("authorization", format!("Bearer {k}"));
        }
        if let Some(c) = cookie {
            req = req.header("cookie", c);
        }
        let body = json!({ "text": text }).to_string();
        let resp = tx
            .send_request(req.body(Full::new(Bytes::from(body))).unwrap())
            .await
            .unwrap();
        let status = resp.status().as_u16();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    /// `POST /api/<factory>/messages` with `key` and `body` sent as it is,
    /// for bodies the padding helper made to an exact byte count.
    async fn message_padded(&self, key: Option<&str>, body: Value) -> (u16, Value) {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method("POST")
            .uri(format!("/api/{FACTORY}/messages"))
            .header("host", CHAT)
            .header("content-type", "application/json");
        if let Some(k) = key {
            req = req.header("authorization", format!("Bearer {k}"));
        }
        let resp = tx
            .send_request(req.body(Full::new(Bytes::from(body.to_string()))).unwrap())
            .await
            .unwrap();
        let status = resp.status().as_u16();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    /// `GET /api/<factory>/messages/<id>` with `key`, and no sign-in.
    async fn answer(&self, key: Option<&str>, id: &str) -> (u16, Value) {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method("GET")
            .uri(format!("/api/{FACTORY}/messages/{id}"))
            .header("host", CHAT);
        if let Some(k) = key {
            req = req.header("authorization", format!("Bearer {k}"));
        }
        let resp = tx
            .send_request(req.body(Full::new(Bytes::new())).unwrap())
            .await
            .unwrap();
        let status = resp.status().as_u16();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn queue(&self, viewer: &str, m: Value) -> (u16, String) {
        self.ask(
            "POST",
            &format!("/api/{FACTORY}/queue"),
            Some(viewer),
            Some(m),
        )
        .await
    }

    async fn stream(&self, viewer: &str) -> Stream {
        let resp = self
            .send(
                "GET",
                &format!("/api/{FACTORY}/events?viewer={viewer}"),
                CHAT,
                None,
                None,
            )
            .await;
        assert_eq!(resp.status(), 200);
        assert_eq!(
            resp.headers()["content-type"].to_str().unwrap(),
            "text/event-stream"
        );
        Stream {
            body: resp.into_body(),
            buf: String::new(),
        }
    }
}

struct Stream {
    body: Incoming,
    buf: String,
}

impl Stream {
    /// The next event, as its name and its data read as JSON.
    async fn next(&mut self) -> (String, Value) {
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let event: String = self.buf.drain(..end + 2).collect();
                let mut name = String::new();
                let mut data = String::new();
                for line in event.lines() {
                    if let Some(n) = line.strip_prefix("event: ") {
                        name = n.to_string();
                    } else if let Some(d) = line.strip_prefix("data: ") {
                        data.push_str(d);
                    }
                }
                if name.is_empty() {
                    // A comment, which keeps the stream open.
                    continue;
                }
                return (name, serde_json::from_str(&data).unwrap());
            }
            let frame = tokio::time::timeout(Duration::from_secs(10), self.body.frame())
                .await
                .expect("an event within ten seconds")
                .expect("the stream is open")
                .unwrap();
            if let Ok(data) = frame.into_data() {
                self.buf.push_str(&String::from_utf8_lossy(&data));
            }
        }
    }

    /// The next event called `name`, skipping others.
    async fn next_named(&mut self, name: &str) -> Value {
        loop {
            let (n, v) = self.next().await;
            if n == name {
                return v;
            }
        }
    }
}

fn pin9(at: usize) -> Value {
    json!({"kind": "pin", "pin": {"issue": 9}, "at": at})
}

// --- what waits on the administrator ---------------------------------------------

/// The report `text` as the session's keeper leaves it: the waits it names,
/// read into the store the page serves from.
fn feed(s: &Server, text: &str) {
    // The hold ages a row out from the report's own time, so a test's report
    // is dated now: an old one would be held no more than it is in life.
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let mut held = s.store.waits(FACTORY).unwrap();
    held.record(workshop_sessions::waits_of(text, at));
    s.store.set_waits(FACTORY, &held).unwrap();
}

/// A report that names two waits, as the skill teaches the model to write it.
fn report() -> &'static str {
    "2 pushes, 1 merged.\n\nWhat waits:\n\n\
     - #1260 https://github.com/o/r/pull/1260 Read and merge, or restart? choices: Read and merge | Leave it\n\
     - #1207 https://github.com/o/r/issues/1207 Name the findings backlog. choices:\n\n\
     Nothing else waits."
}

#[tokio::test]
async fn the_deck_is_served_and_a_press_takes_its_row() {
    let s = crate::web::server().await;
    // Nothing has said anything waits, so the deck is empty and says so.
    let (status, body) = s
        .ask("GET", &format!("/api/{FACTORY}/waits"), Some("v1"), None)
        .await;
    assert_eq!(status, 200);
    assert_eq!(body, "[]", "{body}");

    feed(&s, report());
    let (status, body) = s
        .ask("GET", &format!("/api/{FACTORY}/waits"), Some("v1"), None)
        .await;
    assert_eq!(status, 200);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 2, "{body}");
    assert_eq!(v[0]["issue"], 1260);
    assert_eq!(v[0]["options"][0], "Read and merge");
    assert_eq!(v[0]["link"], "o/r/pull/1260");

    // A press takes its row and leaves the other.
    let (status, _) = s
        .ask(
            "POST",
            &format!("/api/{FACTORY}/waits"),
            Some("v1"),
            Some(json!({"issue": 1260})),
        )
        .await;
    assert_eq!(status, 200);
    let (_, body) = s
        .ask("GET", &format!("/api/{FACTORY}/waits"), Some("v1"), None)
        .await;
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 1, "{body}");
    assert_eq!(v[0]["issue"], 1207);
}

/// A stored deck row the store cannot read is a failure, not a report that
/// nothing waits: answering it with `[]` would tell every window to empty
/// the administrator's deck.
#[tokio::test]
async fn a_waits_row_that_cannot_be_read_is_not_answered_as_an_empty_deck() {
    let s = crate::web::server().await;
    let db = rusqlite::Connection::open(&s.db).unwrap();
    db.execute(
        "INSERT INTO kv (factory, key, value) VALUES (?1, 'waits', 'not json')",
        rusqlite::params![FACTORY],
    )
    .unwrap();
    drop(db);
    let (status, body) = s
        .ask("GET", &format!("/api/{FACTORY}/waits"), Some("v1"), None)
        .await;
    assert_eq!(status, 500, "{body}");
    assert_ne!(body.trim(), "[]", "the deck was answered as empty: {body}");
}

/// A stream whose deck cannot be read sends no waits event, so each window
/// keeps the deck it already shows rather than emptying it.
#[tokio::test]
async fn a_stream_with_an_unreadable_deck_sends_no_waits() {
    let s = crate::web::server().await;
    let db = rusqlite::Connection::open(&s.db).unwrap();
    db.execute(
        "INSERT INTO kv (factory, key, value) VALUES (?1, 'waits', 'not json')",
        rusqlite::params![FACTORY],
    )
    .unwrap();
    drop(db);
    // Open the stream, then bring a line through the App: the store's own
    // append says nothing to the windows, and a line stored before the
    // connect is inside the stream's starting number, so only a line kept
    // through the App after it reaches the page. Its arrival means every
    // earlier event had its turn.
    let mut a = s.stream("v1").await;
    s.app.note(FACTORY, "a line");
    let mut names: Vec<String> = Vec::new();
    loop {
        let (name, _) = a.next().await;
        if name == "line" {
            break;
        }
        names.push(name);
    }
    assert!(
        !names.contains(&"waits".to_owned()),
        "waits was sent: {names:?}"
    );
}

#[tokio::test]
async fn a_press_follows_the_presence_rule_and_needs_an_issue() {
    let s = crate::web::server().await;
    feed(&s, report());
    // Someone else has control: a press is an act on the factory, so it is
    // refused as a message is.
    s.ask(
        "POST",
        &format!("/api/{FACTORY}/control"),
        Some("other"),
        None,
    )
    .await;
    let (status, body) = s
        .ask(
            "POST",
            &format!("/api/{FACTORY}/waits"),
            Some("v1"),
            Some(json!({"issue": 1260})),
        )
        .await;
    assert_eq!(status, 423, "{body}");
    // The row is still held: a refused press changes nothing.
    let (_, kept) = s
        .ask("GET", &format!("/api/{FACTORY}/waits"), Some("v1"), None)
        .await;
    assert_eq!(
        serde_json::from_str::<Value>(&kept)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // A press with no issue, or one that is not a number, is a bad request.
    for bad in [
        json!({}),
        json!({"issue": 0}),
        json!({"issue": "x"}),
        json!(null),
    ] {
        let (status, _) = s
            .ask(
                "POST",
                &format!("/api/{FACTORY}/waits"),
                Some("v1"),
                Some(bad.clone()),
            )
            .await;
        assert_eq!(status, 400, "{bad}");
    }
}

#[tokio::test]
async fn only_a_reply_of_the_millwright_fills_the_deck() {
    let s = crate::web::server().await;
    // What the administrator typed is not a report, even when it reads like
    // one: the deck is what the millwright says waits, and only the session's
    // own reply puts rows in the store.
    let (status, _) = s.say("v1", report()).await;
    assert_eq!(status, 200);
    let (_, body) = s
        .ask("GET", &format!("/api/{FACTORY}/waits"), Some("v1"), None)
        .await;
    assert_eq!(body, "[]", "{body}");
}

#[tokio::test]
async fn say_appends_and_reaches_session() {
    let s = server().await;
    let (status, _) = s.say("w1", "prioritize epic 1").await;
    assert_eq!(status, 200);
    let lines = s.lines();
    let admin: Vec<&Line> = lines.iter().filter(|l| l.kind == Kind::Admin).collect();
    assert_eq!(admin.len(), 1);
    assert_eq!(admin[0].text, "prioritize epic 1");
    assert_eq!(
        s.session.got(),
        vec![Input::Admin("prioritize epic 1".into())]
    );
}

#[tokio::test]
async fn empty_say_is_400_and_not_sent() {
    let s = server().await;
    let (status, _) = s.say("w1", "   ").await;
    assert_eq!(status, 400);
    assert!(s.session.got().is_empty());
}

#[tokio::test]
async fn move_is_noted_in_chat_and_stored() {
    let s = server().await;
    let (status, body) = s.queue("w1", pin9(0)).await;
    assert_eq!(status, 200, "{body}");
    let order = s.store.order(FACTORY).unwrap();
    assert_eq!(order.priority, vec![Pin::Issue(9)]);
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(answer["order"]["priority"], json!([{"issue": 9}]));
    let note = "Viewer 1 moved #9 to Priority: it goes next";
    assert!(s.notes().iter().any(|n| n == note), "{:?}", s.notes());
    assert!(s.session.got().contains(&Input::Moved(note.into())));
}

#[tokio::test]
async fn refused_move_is_409_with_reason() {
    let s = server().await;
    let (status, body) = s
        .queue("w1", json!({"kind": "loose", "issue": 2, "at": 0}))
        .await;
    assert_eq!(status, 409);
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        answer["title"],
        "#2 is a part of epic #1, which keeps its chain order."
    );
    assert_eq!(s.store.order(FACTORY).unwrap().priority, Vec::<Pin>::new());
    assert!(s.session.got().is_empty());
}

#[tokio::test]
async fn bad_move_is_400() {
    let s = server().await;
    let (status, _) = s.queue("w1", json!({"kind": "close", "issue": 9})).await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn racing_moves_last_wins_both_noted() {
    let s = server().await;
    // The holder first, so both moves are its own.
    assert_eq!(s.say("w1", "hello").await.0, 200);
    let a = s.queue("w1", pin9(0));
    let b = s.queue("w1", json!({"kind": "loose", "issue": 9, "at": 1}));
    let (a, b) = (a.await, b.await);
    assert_eq!((a.0, b.0), (200, 200));
    let order = s.store.order(FACTORY).unwrap();
    assert_eq!(order.priority, vec![Pin::Issue(9)]);
    assert_eq!(order.loose, vec![10, 9]);
    let moved: Vec<String> = s
        .notes()
        .into_iter()
        .filter(|n| n.starts_with("Viewer 1 moved #9"))
        .collect();
    assert_eq!(
        moved,
        vec![
            "Viewer 1 moved #9 to Priority: it goes next".to_string(),
            "Viewer 1 moved #9 to place 2 in Bugs and chores".to_string(),
        ]
    );
}

#[tokio::test]
async fn first_act_notes_control() {
    let s = server().await;
    s.say("w1", "hello").await;
    s.say("w1", "again").await;
    let had: Vec<String> = s
        .notes()
        .into_iter()
        .filter(|n| n.ends_with("has control"))
        .collect();
    assert_eq!(had, vec!["Viewer 1 has control".to_string()]);
}

#[tokio::test]
async fn locked_say_is_423_and_not_sent() {
    let s = server().await;
    assert_eq!(s.say("w1", "first").await.0, 200);
    let before = s.lines().len();
    let (status, body) = s.say("w2", "second").await;
    assert_eq!(status, 423);
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(answer["holder"], "Viewer 1");
    assert_eq!(s.session.got(), vec![Input::Admin("first".into())]);
    assert_eq!(s.lines().len(), before);
}

#[tokio::test]
async fn locked_move_is_423_and_order_unchanged() {
    let s = server().await;
    assert_eq!(s.say("w1", "first").await.0, 200);
    let before = s.store.order(FACTORY).unwrap();
    let (status, _) = s.queue("w2", pin9(0)).await;
    assert_eq!(status, 423);
    assert_eq!(s.store.order(FACTORY).unwrap(), before);
    assert!(!s.session.got().iter().any(|i| matches!(i, Input::Moved(_))));
}

#[tokio::test]
async fn take_control_is_noted_for_everyone() {
    let s = server().await;
    let mut watcher = s.stream("w3").await;
    assert_eq!(watcher.next_named("presence").await["you"], "Viewer 1");
    assert_eq!(s.say("w1", "first").await.0, 200);
    let (status, _) = s
        .ask("POST", &format!("/api/{FACTORY}/control"), Some("w2"), None)
        .await;
    assert_eq!(status, 200);
    assert!(
        s.notes().iter().any(|n| n == "Viewer 3 took control"),
        "{:?}",
        s.notes()
    );
    // The watcher sees the note as a line, and the new holder, in either
    // order.
    let (mut noted, mut holder) = (false, false);
    while !(noted && holder) {
        let (name, v) = watcher.next().await;
        noted |= name == "line" && v["line"]["text"] == "Viewer 3 took control";
        holder |= name == "presence" && v["holder"] == "Viewer 3";
    }
    assert_eq!(s.say("w2", "mine now").await.0, 200);
    assert_eq!(s.say("w1", "and mine?").await.0, 423);
}

#[tokio::test]
async fn taking_free_control_is_not_noted_as_taken() {
    let s = server().await;
    let (status, _) = s
        .ask("POST", &format!("/api/{FACTORY}/control"), Some("w1"), None)
        .await;
    assert_eq!(status, 200);
    assert!(!s.notes().iter().any(|n| n.ends_with("took control")));
}

#[tokio::test]
async fn stream_sends_presence_on_connect_and_change() {
    let s = server().await;
    let mut a = s.stream("wa").await;
    let p = a.next_named("presence").await;
    assert_eq!(p, json!({"here": 1, "holder": null, "you": "Viewer 1"}));
    let mut b = s.stream("wb").await;
    assert_eq!(
        b.next_named("presence").await,
        json!({"here": 2, "holder": null, "you": "Viewer 2"})
    );
    assert_eq!(
        a.next_named("presence").await,
        json!({"here": 2, "holder": null, "you": "Viewer 1"})
    );
    assert_eq!(s.say("wb", "hi").await.0, 200);
    assert_eq!(
        a.next_named("presence").await,
        json!({"here": 2, "holder": "Viewer 2", "you": "Viewer 1"})
    );
    drop(b);
    assert_eq!(
        a.next_named("presence").await,
        json!({"here": 1, "holder": "Viewer 2", "you": "Viewer 1"})
    );
}

#[tokio::test]
async fn events_stream_sends_new_lines() {
    let s = server().await;
    let first = s
        .store
        .append(
            FACTORY,
            &Line {
                kind: Kind::Millwright,
                text: "before".into(),
                links: Vec::new(),
                at: 1,
                from: None,
            },
        )
        .unwrap();
    let mut a = s.stream("wa").await;
    assert_eq!(s.say("wa", "hello").await.0, 200);
    let mut texts = Vec::new();
    while texts.len() < 2 {
        let v = a.next_named("line").await;
        assert!(v["seq"].as_i64().unwrap() > first);
        texts.push(v["line"]["text"].as_str().unwrap().to_string());
    }
    // Lines from before the stream opened are the lines route's.
    assert_eq!(texts, vec!["Viewer 1 has control", "hello"]);

    let (status, body) = s
        .ask("GET", &format!("/api/{FACTORY}/lines?after=0"), None, None)
        .await;
    assert_eq!(status, 200);
    let lines: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(lines[0]["seq"], first);
    assert_eq!(lines[0]["line"]["text"], "before");
}

#[tokio::test]
async fn stream_after_sends_what_was_missed() {
    let s = server().await;
    let seq = s
        .store
        .append(
            FACTORY,
            &Line {
                kind: Kind::Millwright,
                text: "missed".into(),
                links: Vec::new(),
                at: 1,
                from: None,
            },
        )
        .unwrap();
    let resp = s
        .send(
            "GET",
            &format!("/api/{FACTORY}/events?viewer=wa&after={}", seq - 1),
            CHAT,
            None,
            None,
        )
        .await;
    let mut a = Stream {
        body: resp.into_body(),
        buf: String::new(),
    };
    assert_eq!(a.next_named("line").await["line"]["text"], "missed");
}

#[tokio::test]
async fn stream_tail_sends_only_the_last_lines() {
    let s = server().await;
    let seqs: Vec<i64> = (0..5)
        .map(|i| {
            s.store
                .append(
                    FACTORY,
                    &Line {
                        kind: Kind::Millwright,
                        text: format!("line {i}"),
                        links: Vec::new(),
                        at: i,
                        from: None,
                    },
                )
                .unwrap()
        })
        .collect();
    let resp = s
        .send(
            "GET",
            &format!("/api/{FACTORY}/events?viewer=wa&tail=2"),
            CHAT,
            None,
            None,
        )
        .await;
    assert_eq!(resp.status(), 200);
    let mut a = Stream {
        body: resp.into_body(),
        buf: String::new(),
    };
    let first = a.next_named("line").await;
    assert_eq!(first["seq"], seqs[3]);
    assert_eq!(a.next_named("line").await["seq"], seqs[4]);
}

#[tokio::test]
async fn stream_tail_is_at_most_tail_max() {
    let s = server().await;
    let line = |i: i64| Line {
        kind: Kind::Note,
        text: format!("line {i}"),
        links: Vec::new(),
        at: i,
        from: None,
    };
    let first = s.store.append(FACTORY, &line(0)).unwrap();
    for i in 1..=i64::from(TAIL_MAX) {
        s.store.append(FACTORY, &line(i)).unwrap();
    }
    let resp = s
        .send(
            "GET",
            &format!(
                "/api/{FACTORY}/events?viewer=wa&tail={}",
                u64::from(TAIL_MAX) * 2
            ),
            CHAT,
            None,
            None,
        )
        .await;
    assert_eq!(resp.status(), 200);
    let mut a = Stream {
        body: resp.into_body(),
        buf: String::new(),
    };
    assert_eq!(a.next_named("line").await["seq"], first + 1);
}

#[tokio::test]
async fn stream_with_a_bad_tail_is_400() {
    let s = server().await;
    let resp = s
        .send(
            "GET",
            &format!("/api/{FACTORY}/events?viewer=wa&tail=lots"),
            CHAT,
            None,
            None,
        )
        .await;
    assert_eq!(resp.status(), 400);
}

#[tokio::test]
async fn stream_sends_the_queue() {
    let s = server().await;
    let mut a = s.stream("wa").await;
    let q = a.next_named("queue").await;
    assert_eq!(q["next"], json!([2]));
    assert_eq!(q["view"]["loose"]["9"]["title"], "Issue 9");
    assert_eq!(s.queue("wa", pin9(0)).await.0, 200);
    let q = a.next_named("queue").await;
    assert_eq!(q["order"]["priority"], json!([{"issue": 9}]));
}

/// #824: what the overlap hold kept out of the start order, with why, goes
/// to the page with the next sync's queue.
#[tokio::test]
async fn the_queue_says_what_the_overlap_hold_keeps_out() {
    let s = server().await;
    let mut a = s.stream("wa").await;
    let q = a.next_named("queue").await;
    assert_eq!(q["held"], json!({}));
    s.app
        .board()
        .held_read(FACTORY, [(10, "it changes src/q.rs too".to_owned())].into());
    s.app.synced(FACTORY, view(), vec![2]).await.unwrap();
    let q = a.next_named("queue").await;
    assert_eq!(q["held"], json!({"10": "it changes src/q.rs too"}));
}

// --- activity of the work going on -----------------------------------------------

/// The gate's `usage --json` as the golden fixture holds it. Its `by_issue`
/// gives this factory's #31 1200 tokens in and 300 out, and no other row of
/// this factory.
fn usage() -> wire::Answer {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/usage.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The fixture's view, with #31 running and #32 being planned.
fn working() -> View {
    let mut v = view();
    v.loose.insert(31, item(31, State::Running));
    v.loose.insert(32, item(32, State::Planning));
    v
}

#[tokio::test]
async fn a_running_issue_gets_its_tokens_from_the_gates_by_issue() {
    // The source is the gate's `usage --json`, whose `by_issue` adds up the
    // gateway's records by factory and issue. Nothing here is a number
    // workshop was not given: 1200 and 300 are the fixture's row for #31.
    let s = server().await;
    s.app.synced(FACTORY, working(), vec![2]).await.unwrap();
    s.app.set_usage(usage(), seconds_now()).unwrap();
    let mut a = s.stream("wa").await;
    let got = a.next_named("activity").await;
    assert_eq!(got["issues"]["31"], json!({"input": 1200, "output": 300}));
    // Only work going on has a field, and the issues that wait have none.
    assert_eq!(
        got["issues"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        vec!["31", "32"]
    );
}

#[tokio::test]
async fn a_running_issue_with_no_reading_is_unknown_and_never_zero() {
    let s = server().await;
    s.app.synced(FACTORY, working(), vec![2]).await.unwrap();
    let mut a = s.stream("wa").await;
    // No answer of the gate yet: both are unknown, a null and not a 0.
    let got = a.next_named("activity").await;
    assert_eq!(got["issues"], json!({"31": null, "32": null}));
    // The gate answers, with a row for #31 and none for #32: #31 gets its
    // tokens, and #32 stays unknown rather than drawn as nothing spent.
    s.app.set_usage(usage(), seconds_now()).unwrap();
    let got = a.next_named("activity").await;
    assert_eq!(got["issues"]["31"], json!({"input": 1200, "output": 300}));
    assert_eq!(got["issues"]["32"], Value::Null);
}

#[tokio::test]
async fn activity_has_no_tokens_of_another_factory() {
    // The fixture's `by_issue` gives acme-api's #7 4000 tokens. The same
    // number running here is this factory's #7, which the gate has no row
    // for, so it is unknown.
    let s = server().await;
    let mut v = view();
    v.loose.insert(7, item(7, State::Running));
    s.app.synced(FACTORY, v, vec![2]).await.unwrap();
    s.app.set_usage(usage(), seconds_now()).unwrap();
    let mut a = s.stream("wa").await;
    let got = a.next_named("activity").await;
    assert_eq!(got["issues"], json!({"7": null}));
}

#[tokio::test]
async fn queue_route_says_paused_and_why() {
    let s = server().await;
    let (status, body) = s
        .ask("GET", &format!("/api/{FACTORY}/queue"), None, None)
        .await;
    assert_eq!(status, 200);
    let q: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(q["paused"], Value::Null);
    assert_eq!(q["order"]["loose"], json!([9, 10]));
    s.app
        .board()
        .paused(FACTORY, "the factory's status could not be read".into());
    let (_, body) = s
        .ask("GET", &format!("/api/{FACTORY}/queue"), None, None)
        .await;
    let q: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(q["paused"], "the factory's status could not be read");
}

#[tokio::test]
async fn queue_route_says_when_github_was_read_and_a_failed_sync_keeps_it() {
    let s = server().await;
    let get = || async {
        let (status, body) = s
            .ask("GET", &format!("/api/{FACTORY}/queue"), None, None)
            .await;
        assert_eq!(status, 200);
        serde_json::from_str::<Value>(&body).unwrap()
    };
    let q = get().await;
    let at = q["generatedAt"]
        .as_str()
        .expect("a time once GitHub was read");
    assert!(at.ends_with('Z') && at.len() == 20, "{at}");
    let age = q["age"].as_i64().expect("an age in seconds");
    assert!((0..60).contains(&age), "{age}");
    s.app
        .board()
        .paused(FACTORY, "GitHub did not answer".into());
    let after = get().await;
    assert_eq!(
        after["generatedAt"], q["generatedAt"],
        "a failed sync read nothing"
    );
}

/// A sync that took a kept read shows the read's time and age, not the
/// sync's (#1736): `generatedAt` and `age` come from when the read began.
#[tokio::test]
async fn the_queues_time_and_age_are_the_reads_not_the_syncs() {
    let s = server().await;
    let read_at = chrono::Utc::now().timestamp() - 150;
    s.app
        .synced_at(FACTORY, view(), vec![2], read_at)
        .await
        .unwrap();
    let (status, body) = s
        .ask("GET", &format!("/api/{FACTORY}/queue"), None, None)
        .await;
    assert_eq!(status, 200);
    let q: Value = serde_json::from_str(&body).unwrap();
    let at = chrono::DateTime::from_timestamp(read_at, 0)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert_eq!(q["generatedAt"], json!(at), "the read's time");
    let age = q["age"].as_i64().expect("an age in seconds");
    assert!((150..210).contains(&age), "the read's age: {age}");
}

#[tokio::test]
async fn a_move_asks_for_a_sync() {
    let s = server().await;
    let wanted = s.app.board().sync_wanted(FACTORY).unwrap();
    let waiting = tokio::spawn(async move { wanted.notified().await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(s.queue("w1", pin9(0)).await.0, 200);
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .expect("a sync is asked for")
        .unwrap();
}

#[tokio::test]
async fn sync_settles_priority_without_losing_a_move() {
    let s = server().await;
    assert_eq!(s.queue("w1", pin9(0)).await.0, 200);
    // #9 started: it leaves Priority once the sync sees it running.
    let mut v = view();
    v.loose.get_mut(&9).unwrap().state = State::Running;
    s.app.synced(FACTORY, v, vec![10]).await.unwrap();
    let order = s.store.order(FACTORY).unwrap();
    assert_eq!(
        order,
        Order {
            priority: Vec::new(),
            epics: vec![1],
            loose: vec![9, 10],
        }
    );
}

#[tokio::test]
async fn factories_lists_tabs_and_who_waits() {
    let s = server().await;
    let (status, body) = s.ask("GET", "/api/factories", None, None).await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!([{"name": FACTORY, "waiting": false, "repo": null, "origin": null, "tickets": null}])
    );
    s.store
        .append(
            FACTORY,
            &Line {
                kind: Kind::Question,
                text: "Can you approve #3?".into(),
                links: vec!["https://github.com/acme/acme-web/issues/3".into()],
                at: 2,
                from: None,
            },
        )
        .unwrap();
    let (_, body) = s.ask("GET", "/api/factories", None, None).await;
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!([{"name": FACTORY, "waiting": true, "repo": null, "origin": null, "tickets": null}])
    );
}

#[tokio::test]
async fn health_is_ok() {
    let s = server().await;
    assert_eq!(
        s.ask("GET", "/health", None, None).await,
        (200, "ok".into())
    );
}

#[tokio::test]
async fn unknown_host_is_404() {
    let s = server().await;
    let resp = s
        .send("GET", "/api/factories", "evil.example.org", None, None)
        .await;
    assert_eq!(resp.status(), 404);
    let resp = s.send("GET", "/", "industry.example.org", None, None).await;
    assert_eq!(resp.status(), 200);
    let resp = s
        .send("GET", "/", "chat.example.org:8490", None, None)
        .await;
    assert_eq!(resp.status(), 200);
}

#[tokio::test]
async fn unknown_factory_is_404() {
    let s = server().await;
    let (status, _) = s
        .ask(
            "POST",
            "/api/other/say",
            Some("w1"),
            Some(json!({"text": "hi"})),
        )
        .await;
    assert_eq!(status, 404);
    let (status, _) = s
        .ask("POST", "/api/other/queue", Some("w1"), Some(pin9(0)))
        .await;
    assert_eq!(status, 404);
    assert!(s.session.got().is_empty());
}

#[tokio::test]
async fn big_body_is_413() {
    let s = server().await;
    let text = "x".repeat(70 * 1024);
    let (status, _) = s.say("w1", &text).await;
    assert_eq!(status, 413);
    assert!(s.session.got().is_empty());
}

#[tokio::test]
async fn move_with_a_bad_viewer_is_400_and_moves_nothing() {
    // A missing X-Viewer from afar is refused too; the test's requests come
    // from the loopback, so the unit tests of mover_of in web.rs cover that.
    let s = server().await;
    let (status, body) = s.queue("not a viewer id", pin9(0)).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(s.store.order(FACTORY).unwrap().priority, Vec::<Pin>::new());
    assert!(s.session.got().is_empty());
    assert!(s.notes().is_empty(), "{:?}", s.notes());
}

#[tokio::test]
async fn say_with_a_bad_viewer_is_400() {
    let s = server().await;
    let (status, _) = s.say("not a viewer id", "hi").await;
    assert_eq!(status, 400);
    assert!(s.session.got().is_empty());
}

#[tokio::test]
async fn queue_cli_posts_move() {
    let s = server().await;
    let home = testing::TestDir::new("workshop-home");
    let queue = || tokio::process::Command::from(crate::program::workshop(&home));
    let out = queue()
        .args(["queue", FACTORY, &pin9(0).to_string()])
        .env("INDUSTRY_WORKSHOP_LISTEN", s.addr.to_string())
        .output()
        .await
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        s.store.order(FACTORY).unwrap().priority,
        vec![Pin::Issue(9)]
    );
    assert!(
        s.notes()
            .iter()
            .any(|n| n == "Millwright moved #9 to Priority: it goes next"),
        "{:?}",
        s.notes()
    );
    // Millwright made the move, so it is not handed back to it.
    assert!(!s.session.got().iter().any(|i| matches!(i, Input::Moved(_))));
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(printed["order"]["priority"], json!([{"issue": 9}]));

    // A refused move: its reason, and exit 1.
    let out = queue()
        .args(["queue", FACTORY, r#"{"kind":"loose","issue":2,"at":0}"#])
        .env("INDUSTRY_WORKSHOP_LISTEN", s.addr.to_string())
        .output()
        .await
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("keeps its chain order"));

    // With no move, the queue as it stands.
    let out = queue()
        .args(["queue", FACTORY])
        .env("INDUSTRY_WORKSHOP_LISTEN", s.addr.to_string())
        .output()
        .await
        .unwrap();
    assert!(out.status.success());
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(printed["next"], json!([2]));
}

/// A refused move is told in the refusal's title, the one error shape's
/// sentence (#2093): the subcommand reads no other member.
#[tokio::test]
async fn queue_cli_says_a_refusal_s_title() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let _ = s.read(&mut buf).await;
        let body = r#"{"type":"x:conflict","title":"Held back by its chain.","status":409}"#;
        let answer = format!(
            "HTTP/1.1 409 Conflict\r\ncontent-type: application/problem+json\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        s.write_all(answer.as_bytes()).await.unwrap();
    });
    let home = testing::TestDir::new("workshop-home");
    let out = tokio::process::Command::from(crate::program::workshop(&home))
        .args(["queue", FACTORY, &pin9(0).to_string()])
        .env("INDUSTRY_WORKSHOP_LISTEN", addr.to_string())
        .output()
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(out.status.code(), Some(1));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("Held back by its chain."), "{said}");
}

#[tokio::test]
async fn queue_cli_fails_closed() {
    let home = testing::TestDir::new("workshop-home");
    let run = |args: &[&str], listen: Option<&str>| {
        let mut c = crate::program::workshop(&home);
        c.args(args).env_remove("INDUSTRY_WORKSHOP_LISTEN");
        if let Some(l) = listen {
            c.env("INDUSTRY_WORKSHOP_LISTEN", l);
        }
        c.output().unwrap().status.code()
    };
    assert_eq!(run(&["queue", FACTORY], None), Some(78));
    assert_eq!(run(&["queue", FACTORY], Some("not an address")), Some(78));
    assert_eq!(
        run(&["queue", FACTORY, "not json"], Some("127.0.0.1:9")),
        Some(64)
    );
    assert_eq!(run(&["queue"], Some("127.0.0.1:9")), Some(64));
    assert_eq!(run(&["nonsense"], None), Some(64));
}

// --- Sign-in inside a frame (spec 2026-11-06-ticket-wizard.md) ---------------

use testing::TestDir;
use workshop_auth::{Auth, Person, Seat, Sites, WizardAccess, challenge};

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

/// `server` with the sign-in and the wizard's access, and jules's landing
/// cookie.
async fn signed_server() -> (Server, Arc<Auth>, String) {
    let s = server().await;
    let auth = Arc::new(
        Auth::new(Sites {
            origin: format!("http://{LANDING}"),
        })
        .with_factories([FACTORY.to_owned()]),
    );
    s.app.sign_in_with(Arc::clone(&auth));
    s.app
        .wizard_with(WizardAccess::new(WIZARD.into(), WIZARD_KEY.into()));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let id = auth
        .session_for(Person::new("jules".into(), "gho_secret".into()), now)
        .unwrap();
    (s, auth, format!("industry_session={id}"))
}

/// With no watched factory there is no sign-in site: a GitHub sign-in on the
/// landing site answers 503, naming why, and sends no one to GitHub (I4
/// slice 20a; 1.x signed in with no factory).
#[tokio::test]
async fn with_no_sign_in_site_a_sign_in_answers_503() {
    let (s, _auth, _) = signed_server().await;
    let (status, headers, body) = raw(&s, "GET", "/auth/signin?back=%2F", &[], None).await;
    assert_eq!(status, 503, "{body}");
    assert!(body.contains("no one signs in here"), "{body}");
    assert!(headers.get("location").is_none());
}

/// A request with `headers`: the status, the headers and the body.
async fn raw(
    s: &Server,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (u16, hyper::HeaderMap, String) {
    let stream = TcpStream::connect(s.addr).await.unwrap();
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(conn);
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", LANDING);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let resp = tx
        .send_request(req.body(Full::new(Bytes::from(body))).unwrap())
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test]
async fn the_frame_page_posts_only_to_the_wizard_origin() {
    let (s, auth, cookie) = signed_server().await;
    let path = frame_path(WIZARD, &challenge(VERIFIER));
    let (status, _, page) = raw(&s, "GET", &path, &[("cookie", &cookie)], None).await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page.matches("<script").count(), 1, "{page}");
    assert!(!page.contains("src="), "{page}");
    let code = code_in(&page);
    assert!(
        page.contains(&format!(
            "window.opener.postMessage({{code:\"{code}\"}},\"{WIZARD}\")"
        )),
        "{page}"
    );
    assert!(page.contains("window.close()"), "{page}");
    assert!(!page.contains("gho_secret"));
    assert!(
        auth.frame_take(Seat::Wizard, &code, VERIFIER, net::now())
            .is_some()
    );

    // Any other origin is refused before anything else.
    for other in [
        "http://evil.example",
        "http://wizard.tehas/",
        "http://wizard.tehas:8080",
        "https://wizard.tehas",
        "*",
    ] {
        let (status, _, body) = raw(
            &s,
            "GET",
            &frame_path(other, &challenge(VERIFIER)),
            &[("cookie", &cookie)],
            None,
        )
        .await;
        assert_eq!(status, 400, "{other}: {body}");
        assert!(!body.contains("postMessage"));
    }
    for bad in ["", "short", &"A".repeat(44)] {
        let (status, _, _) = raw(
            &s,
            "GET",
            &frame_path(WIZARD, bad),
            &[("cookie", &cookie)],
            None,
        )
        .await;
        assert_eq!(status, 400, "{bad}");
    }

    // Not signed in: the sign-in page, which comes back here.
    let (status, _, page) = raw(&s, "GET", &path, &[], None).await;
    assert_eq!(status, 200);
    assert!(!page.contains("postMessage"), "{page}");
    assert!(
        page.contains(&format!(
            "/auth/signin?back={}",
            workshop_auth::form(&path).replace('&', "&amp;")
        )),
        "{page}"
    );
}

#[tokio::test]
async fn the_frame_page_is_not_framable() {
    let (s, _, cookie) = signed_server().await;
    let path = frame_path(WIZARD, &challenge(VERIFIER));
    let (status, headers, page) = raw(&s, "GET", &path, &[("cookie", &cookie)], None).await;
    assert_eq!(status, 200);
    let csp = headers["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
    assert!(!csp.contains("unsafe-inline"), "{csp}");
    // The one script is allowed by its hash, and nothing else inline is.
    let at = page.find("<script>").unwrap() + "<script>".len();
    let end = page[at..].find("</script>").unwrap() + at;
    let hash = {
        use base64::Engine;
        use sha2::Digest;
        base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(&page[at..end]))
    };
    assert!(
        csp.contains(&format!("script-src 'sha256-{hash}'")),
        "{csp}"
    );
    assert_eq!(headers["cache-control"], "no-store");
}

#[tokio::test]
async fn the_frame_page_is_only_on_the_landing_site() {
    let (s, _, _) = signed_server().await;
    let path = frame_path(WIZARD, &challenge(VERIFIER));
    let resp = s.send("GET", &path, CHAT, None, None).await;
    assert_ne!(resp.status(), 200);
}

/// A frame session for jules, the way the wizard gets one.
async fn frame_session(s: &Server, cookie: &str) -> String {
    let path = frame_path(WIZARD, &challenge(VERIFIER));
    let (_, _, page) = raw(s, "GET", &path, &[("cookie", cookie)], None).await;
    let code = code_in(&page);
    let (status, _, body) = raw(
        s,
        "POST",
        "/wizard/take",
        &[("x-industry-wizard", WIZARD_KEY)],
        Some(json!({"code": code, "verifier": VERIFIER})),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    v["session"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn wizard_routes_without_the_key_are_401() {
    let (s, _, cookie) = signed_server().await;
    let session = frame_session(&s, &cookie).await;
    let (status, _, body) = raw(
        &s,
        "GET",
        "/wizard/who",
        &[
            ("x-industry-wizard", WIZARD_KEY),
            ("x-industry-session", &session),
        ],
        None,
    )
    .await;
    assert_eq!((status, body.as_str()), (200, "{\"login\":\"jules\"}"));

    let wrong = [
        vec![("x-industry-session", session.as_str())],
        vec![
            ("x-industry-wizard", "nope"),
            ("x-industry-session", session.as_str()),
        ],
        vec![
            ("x-industry-wizard", ""),
            ("x-industry-session", session.as_str()),
        ],
        vec![
            ("x-industry-wizard", "nope"),
            ("x-industry-session", session.as_str()),
            ("cookie", cookie.as_str()),
        ],
    ];
    for headers in &wrong {
        for (method, path) in [
            ("GET", "/wizard/who"),
            ("POST", "/wizard/take"),
            ("GET", "/wizard/other"),
        ] {
            let (status, _, body) = raw(&s, method, path, headers, Some(json!({}))).await;
            assert_eq!(status, 401, "{method} {path} {headers:?}: {body}");
            assert!(!body.contains("jules"));
        }
    }
    // The key without a live session is 401 too, and a cookie is no session.
    for headers in [
        vec![("x-industry-wizard", WIZARD_KEY)],
        vec![
            ("x-industry-wizard", WIZARD_KEY),
            ("x-industry-session", "nope"),
        ],
        vec![
            ("x-industry-wizard", WIZARD_KEY),
            ("cookie", cookie.as_str()),
        ],
    ] {
        let (status, _, _) = raw(&s, "GET", "/wizard/who", &headers, None).await;
        assert_eq!(status, 401, "{headers:?}");
    }
    // A code workshop never gave is 401.
    let (status, _, _) = raw(
        &s,
        "POST",
        "/wizard/take",
        &[("x-industry-wizard", WIZARD_KEY)],
        Some(json!({"code": "0".repeat(64), "verifier": VERIFIER})),
    )
    .await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn a_landing_sign_out_ends_the_frame_session() {
    let (s, _, cookie) = signed_server().await;
    let session = frame_session(&s, &cookie).await;
    let (status, _, _) = raw(
        &s,
        "POST",
        "/auth/signout",
        &[
            ("cookie", &cookie),
            ("origin", &format!("http://{LANDING}")),
        ],
        None,
    )
    .await;
    assert_eq!(status, 303);
    let (status, _, _) = raw(
        &s,
        "GET",
        "/wizard/who",
        &[
            ("x-industry-wizard", WIZARD_KEY),
            ("x-industry-session", &session),
        ],
        None,
    )
    .await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn without_a_wizard_there_is_no_frame_page_and_no_wizard_route() {
    let s = server().await;
    let auth = Arc::new(Auth::new(Sites {
        origin: format!("http://{LANDING}"),
    }));
    s.app.sign_in_with(Arc::clone(&auth));
    let id = auth
        .session_for(Person::new("jules".into(), "gho_secret".into()), net::now())
        .unwrap();
    let cookie = format!("industry_session={id}");
    let path = frame_path(WIZARD, &challenge(VERIFIER));
    let (status, _, _) = raw(&s, "GET", &path, &[("cookie", &cookie)], None).await;
    assert_eq!(status, 404);
    let (status, _, _) = raw(
        &s,
        "GET",
        "/wizard/who",
        &[("x-industry-wizard", WIZARD_KEY)],
        None,
    )
    .await;
    assert_eq!(status, 401);
}

/// A pass that guessed a verb (`queue next`) is told its argument was read as
/// a move and shown what a move looks like; JSON of another shape is told
/// apart from text that is not JSON at all.
#[test]
fn queue_cli_names_a_bad_move() {
    let home = testing::TestDir::new("workshop-home");
    let stderr = |m: &str| {
        let out = crate::program::workshop(&home)
            .args(["queue", FACTORY, m])
            .env("INDUSTRY_WORKSHOP_LISTEN", "127.0.0.1:9")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(64), "{m}");
        String::from_utf8(out.stderr).unwrap()
    };
    let next = stderr("next");
    assert!(next.contains("the move is not JSON"), "{next}");
    let shapes: Vec<&str> = next
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with('{'))
        .collect();
    assert_eq!(shapes.len(), 5, "{next}");
    for shape in shapes {
        serde_json::from_str::<queue::Move>(shape).unwrap_or_else(|e| panic!("{shape}: {e}"));
    }
    let other = stderr(r#"{"kind":"next"}"#);
    assert!(
        other.contains("the move is JSON but not a queue move"),
        "{other}"
    );
    assert!(
        other.contains(r#"{"kind":"loose","issue":9,"at":0}"#),
        "{other}"
    );
}

// --- Milestones (spec 2026-11-05-ticket-state.md) -----------------------------

const INDUSTRY: &str = "industry.example.org";

fn managed(release: bool) -> workshop_sync::milestones::Setup {
    workshop_sync::milestones::Setup {
        factory: FACTORY.to_owned(),
        repo: "acme/acme-web".to_owned(),
        release: release.then(|| settings::Release {
            files: vec!["Cargo.toml".to_owned()],
            pattern: "version = \"{version}\"".to_owned(),
            roll: settings::Roll::Off,
        }),
        mode: settings::Milestones::Industry,
        control: None,
    }
}

impl Server {
    async fn industry(&self, method: &str, path: &str, body: Option<Value>) -> (u16, String) {
        let resp = self
            .send(method, path, INDUSTRY, None, body.map(|b| b.to_string()))
            .await;
        let status = resp.status().as_u16();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }
}

fn milestone_view(release: bool) -> workshop_sync::milestones::View {
    let m = |number, title: &str| workshop_sync::milestones::Milestone {
        number,
        title: title.to_owned(),
        open: true,
        open_issues: 0,
        closed_issues: 1,
        due: None,
    };
    workshop_sync::milestones::view(
        &managed(release),
        &[m(1, "0.9 Ripeä Ilves"), m(2, "0.10 Rohkea Karhu")],
        &["v0.9.1".to_owned()],
        &[],
        Vec::new(),
        None,
    )
}

#[tokio::test]
async fn the_milestones_view_is_served_for_a_managed_factory() {
    let s = server().await;
    s.app
        .keep_milestones(vec![managed(true)], Default::default());
    let (status, body) = s
        .industry("GET", "/factory/acme-web/milestones.json", None)
        .await;
    assert_eq!(status, 200);
    assert!(body.contains("not been read yet"), "{body}");
    s.app.milestones_read(FACTORY, Ok(milestone_view(true)));
    let (_, body) = s
        .industry("GET", "/factory/acme-web/milestones.json", None)
        .await;
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["view"]["current"]["title"], "0.9 Ripeä Ilves");
    assert_eq!(v["view"]["buttons"]["patch"], "0.9.2");
    let (status, page) = s
        .industry("GET", "/factory/acme-web/milestones", None)
        .await;
    assert_eq!(status, 200);
    assert!(page.contains(MILESTONES_JS), "{page}");
    let kit = page
        .find("<link rel=\"modulepreload\" href=\"/kit.js\">")
        .expect("the shared helpers");
    assert!(
        kit < page
            .find(&format!("<script type=\"module\" src=\"{MILESTONES_JS}\">"))
            .unwrap(),
        "{page}"
    );
    // Without a sign-in there is no shell to open a ticket in, so issues
    // link to GitHub.
    assert!(page.contains("data-tickets=\"\""), "{page}");
    for script in [MILESTONES_JS, KIT_JS, "/kit.js"] {
        let (status, _) = s.industry("GET", script, None).await;
        assert_eq!(status, 200, "{script}");
    }
    for other in [
        "/factory/other/milestones",
        "/factory/other/milestones.json",
    ] {
        assert_eq!(s.industry("GET", other, None).await.0, 404, "{other}");
    }
}

#[tokio::test]
async fn a_factory_without_release_settings_shows_no_buttons() {
    let s = server().await;
    s.app
        .keep_milestones(vec![managed(false)], Default::default());
    s.app.milestones_read(FACTORY, Ok(milestone_view(false)));
    let (_, body) = s
        .industry("GET", "/factory/acme-web/milestones.json", None)
        .await;
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["view"]["buttons"], json!({"patch": null, "minor": null}));
    assert_eq!(v["view"]["next"]["title"], "0.10 Rohkea Karhu");
}

/// [`milestone_view`] with a pending press, as the store would give it.
fn pressed_view() -> workshop_sync::milestones::View {
    let mut v = milestone_view(true);
    v.pending = Some(workshop_sync::milestones::Pending {
        version: "0.9.2".into(),
        kind: workshop_sync::milestones::Kind::Patch,
        pull: 100,
        pressed_by: "jules".into(),
        pressed_at: 1,
        holds: vec![7],
        head: None,
        url: None,
        changes: Vec::new(),
        auto: false,
    });
    v
}

#[tokio::test]
async fn the_releases_view_is_read_only_and_framed_by_the_dashboard_alone() {
    let (s, _, _) = signed_server().await;
    s.app
        .keep_milestones(vec![managed(true)], Default::default());
    s.app.milestones_read(FACTORY, Ok(pressed_view()));
    // No cookie: the dashboard has no sign-in, and neither has this.
    let (status, headers, page) = raw(&s, "GET", "/factory/acme-web/releases", &[], None).await;
    assert_eq!(status, 200, "{page}");
    let policy = headers["content-security-policy"].to_str().unwrap();
    assert!(
        policy.ends_with("frame-ancestors http://acme-web.example.org"),
        "{policy}"
    );
    assert!(page.contains("data-frame=\"1\""), "{page}");
    assert!(
        page.contains("/factory/acme-web/milestones\" target=\"_blank\""),
        "{page}"
    );
    let (status, _, body) = raw(&s, "GET", "/factory/acme-web/releases.json", &[], None).await;
    assert_eq!(status, 200);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["view"]["current"]["title"], "0.9 Ripeä Ilves");
    assert_eq!(v["view"]["next"]["title"], "0.10 Rohkea Karhu");
    assert_eq!(v["view"]["buttons"], json!({"patch": null, "minor": null}));
    assert!(v["view"]["pending"].is_null(), "{body}");
    assert!(!body.contains("jules"), "no login: {body}");
    // The full view, its JSON and every press still need the sign-in.
    for (method, path) in [
        ("GET", "/factory/acme-web/milestones"),
        ("GET", "/factory/acme-web/milestones.json"),
        ("POST", "/factory/acme-web/milestones"),
        ("POST", "/factory/acme-web/releases"),
    ] {
        let (status, _, body) = raw(&s, method, path, &[], Some(json!({"action": "plan"}))).await;
        // A page without the sign-in is the sign-in page.
        let gated = status != 200 || !body.contains("data-factory");
        assert!(gated, "{method} {path}: {status} {body}");
    }
    // A factory without milestones has no Releases view.
    for path in ["/factory/other/releases", "/factory/other/releases.json"] {
        assert_eq!(raw(&s, "GET", path, &[], None).await.0, 404, "{path}");
    }
}

/// The factories are signed-in content: a signed-out visitor, at the
/// gate's sign-in page, at `/signin`, or at the Releases view the
/// dashboard frames with no sign-in, is told no factory's name. The
/// Releases view is a frame and draws no bar at all, cookie or not.
#[tokio::test]
async fn signed_out_no_page_names_a_factory() {
    let (s, _, cookie) = signed_server().await;
    s.app
        .keep_milestones(vec![managed(true)], Default::default());
    s.app.milestones_read(FACTORY, Ok(pressed_view()));
    let named = format!("href=\"/factory/{FACTORY}\">{FACTORY}</a>");
    for path in ["/", "/signin"] {
        let (status, _, page) = raw(&s, "GET", path, &[], None).await;
        assert_eq!(status, 200, "{path}: {page}");
        assert!(page.contains("class=\"signin-card\""), "{path}: {page}");
        assert!(page.contains("class=\"shell-bar\""), "{path}: {page}");
        assert!(!page.contains(&named), "{path}: {page}");
        assert!(!page.contains(">acme-web</a>"), "{path}: {page}");
    }
    let (_, _, page) = shell_get(&s, LANDING, "/room", &cookie).await;
    assert!(page.contains(&named), "signed in: {page}");
    for cookie in ["", cookie.as_str()] {
        let (status, _, page) = shell_get(&s, LANDING, "/factory/acme-web/releases", cookie).await;
        assert_eq!(status, 200, "{page}");
        assert!(page.contains("data-frame=\"1\""), "{page}");
        assert!(!page.contains("class=\"shell-bar\""), "{page}");
        assert!(!page.contains(&named), "{page}");
        assert!(!page.contains("jules"), "{page}");
    }
}

#[tokio::test]
async fn without_a_sign_in_there_is_no_releases_view() {
    // No sign-in names the dashboard's site, so nothing may frame it.
    let s = server().await;
    s.app
        .keep_milestones(vec![managed(true)], Default::default());
    s.app.milestones_read(FACTORY, Ok(milestone_view(true)));
    for path in [
        "/factory/acme-web/releases",
        "/factory/acme-web/releases.json",
    ] {
        assert_eq!(s.industry("GET", path, None).await.0, 404, "{path}");
    }
}

#[tokio::test]
async fn a_labels_factory_has_no_milestones_view() {
    let s = server().await;
    let (status, _) = s
        .industry("GET", "/factory/acme-web/milestones.json", None)
        .await;
    assert_eq!(status, 404);
    let (status, _) = s
        .industry(
            "POST",
            "/factory/acme-web/milestones",
            Some(json!({"action": "patch"})),
        )
        .await;
    assert_eq!(status, 404);
}

/// A project's milestones in tehas's World as the Milestones view's press
/// reaches them: current 0.9 (#1), next 0.10 (#2) and the backlog 0.11
/// (#3), tagged 0.9.1, and epic #40 with its parts #41 and #42; jules
/// signed in. The sites over `inner`, the World's site or a faulty one.
fn milestones_world(
    inner: impl FnOnce(&tehas_ports::fake::World) -> Arc<dyn tehas_ports::Site>,
) -> (tehas_ports::fake::World, workshop_sync::milestones::Sites) {
    use tehas_ports::{AccountKind, Standing, TicketKey};
    let world = tehas_ports::fake::World::new()
        .with_account("jules", AccountKind::Person, Standing::Write)
        .person(workshop::web::person_key("jules").as_str(), "jules");
    world.put_file("main", "Cargo.toml", b"version = \"0.9.1\"\n");
    let head = world.head("main").unwrap();
    world.clone().tag("v0.9.1", &head);
    for (n, t) in [
        (1, "0.9 Ripeä Ilves"),
        (2, "0.10 Rohkea Karhu"),
        (3, "0.11 Tyyni Kuikka"),
    ] {
        world.clone().target(&n.to_string(), t, None);
    }
    let key = |n: u64| TicketKey::Number(std::num::NonZeroU64::new(n).unwrap());
    for p in [41, 42] {
        world.clone().ticket(p, |t| t.title("a part"));
    }
    world.clone().ticket(40, |t| {
        t.title("An epic")
            .mark(github_client::ports::mark_of(queue::ticket::EPIC))
            .part(key(41))
            .part(key(42))
    });
    let site = inner(&world);
    let sites = workshop_sync::milestones::Sites {
        queue: workshop_sync::github::QueueSite::new(Arc::clone(&site), None),
        person: Some(site),
    };
    (world, sites)
}

/// A press on the Milestones view, from the site, as jules.
async fn milestones_press(s: &Server, cookie: &str, press: Value) -> (u16, String) {
    let origin = format!("http://{LANDING}");
    let (status, _, body) = raw(
        s,
        "POST",
        "/factory/acme-web/milestones",
        &[("cookie", cookie), ("origin", &origin)],
        Some(press),
    )
    .await;
    (status, body)
}

/// The Milestones view's press is written through tehas's ports as the
/// person who pressed (I4 slice 19): an epic and its parts pulled into the
/// next release, each a target set as jules.
#[tokio::test]
async fn a_milestones_press_is_written_as_the_person_on_the_ports() {
    let (s, _auth, cookie) = signed_server().await;
    let (world, sites) = milestones_world(|w| Arc::new(tehas_ports::fake::FakeSite::new(w)) as _);
    s.app.keep_milestones(
        vec![managed(false)],
        BTreeMap::from([(FACTORY.to_owned(), sites)]),
    );
    let (status, body) = milestones_press(
        &s,
        &cookie,
        json!({"action": "pull", "epic": 40, "into": "next"}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let placed: Vec<(String, u64, String)> = world
        .wrote()
        .into_iter()
        .filter_map(|w| match w.what {
            tehas_ports::Write::SetTarget {
                ticket: tehas_ports::TicketKey::Number(n),
                target: Some(t),
            } => Some((
                w.by.login.as_str().to_owned(),
                n.get(),
                t.as_str().to_owned(),
            )),
            _ => None,
        })
        .collect();
    let by = |n| ("jules".to_owned(), n, "2".to_owned());
    assert_eq!(placed, [by(40), by(41), by(42)]);
}

/// GitHub no longer taking jules's sign-in on a Milestones press is read
/// from the outcome: 401 `sign in first`, and the session ends.
#[tokio::test]
async fn a_signed_out_milestones_press_ends_the_session() {
    use tehas_ports::fake::{Fault, Faulty, Op, TicketsOp};
    let (s, _auth, cookie) = signed_server().await;
    let (world, sites) = milestones_world(|w| {
        Arc::new(
            Faulty::new(tehas_ports::fake::FakeSite::new(w))
                .on(Op::Tickets(TicketsOp::SetTarget), Fault::SignedOut),
        ) as _
    });
    s.app.keep_milestones(
        vec![managed(false)],
        BTreeMap::from([(FACTORY.to_owned(), sites)]),
    );
    let press = json!({"action": "pull", "epic": 40, "into": "next"});
    let (status, body) = milestones_press(&s, &cookie, press.clone()).await;
    assert_eq!(
        (status, body.contains("sign in first")),
        (401, true),
        "{body}"
    );
    assert!(world.wrote().is_empty());
    // The session ended: the next press is the sign-in page, and sends
    // nothing.
    let (_, body) = milestones_press(&s, &cookie, press).await;
    assert!(!body.contains("\"ok\""), "{body}");
    assert!(world.wrote().is_empty());
}

/// A pass that failed (a spent budget, an outage) leaves the last view it
/// read standing (I4 slice 19): the page and Obeya keep it, the failure is
/// the log's.
#[tokio::test]
async fn a_failed_milestones_pass_leaves_the_last_view_standing() {
    let s = server().await;
    s.app
        .keep_milestones(vec![managed(true)], Default::default());
    // With no view read yet, the failure is what there is.
    s.app.milestones_read(
        FACTORY,
        Err("the tags' read: GitHub could not be reached".into()),
    );
    let (_, body) = s
        .industry("GET", "/factory/acme-web/milestones.json", None)
        .await;
    assert!(body.contains("could not be reached"), "{body}");
    s.app.milestones_read(FACTORY, Ok(milestone_view(true)));
    s.app.milestones_read(
        FACTORY,
        Err("the tags' read: GitHub could not be reached".into()),
    );
    let (_, body) = s
        .industry("GET", "/factory/acme-web/milestones.json", None)
        .await;
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["view"]["current"]["title"], "0.9 Ripeä Ilves", "{body}");
}

#[tokio::test]
async fn a_press_without_a_sign_in_is_401() {
    let s = server().await;
    s.app
        .keep_milestones(vec![managed(true)], Default::default());
    let (status, _) = s
        .industry(
            "POST",
            "/factory/acme-web/milestones",
            Some(json!({"action": "patch"})),
        )
        .await;
    assert_eq!(status, 401);
}

// --- why a held issue does not start ---

/// One loose issue `n` in `state`.
fn alone(n: u64, state: State) -> View {
    View {
        epics: BTreeMap::new(),
        loose: [(
            n,
            Item {
                issue: n,
                title: "t".into(),
                state,
            },
        )]
        .into(),
        releases: BTreeMap::new(),
        working: Default::default(),
        refreshing: Default::default(),
    }
}

/// The words a person acts on for each reason tehas holds an issue, and
/// for a real wait, pinned as text: a substring would let the place to look
/// drift out of them.
#[test]
fn held_back_says_why_a_held_issue_does_not_start() {
    let says = |state: State| queue::held_back(&Pin::Issue(7), &alone(7, state));
    for (state, want) in [
        (
            State::Unnamed(Unnamed::NoMarker),
            "tehas holds it, and no comment names its blockers; the dispatcher counts a `<!-- tehas:blocked by=N -->` marker from an allowed account only",
        ),
        (
            State::Unnamed(Unnamed::Edited),
            "its blocker marker was edited by another account, so the dispatcher does not count it",
        ),
        (
            State::Unreadable,
            "its blocker marker does not read; check the numbers after `tehas:blocked by=` and the ` -->` that closes it",
        ),
        (
            State::Unnamed(Unnamed::InBody),
            "tehas holds it, but its blocker marker is in the body; tehas reads markers in comments only",
        ),
        (
            State::Unnamed(Unnamed::Linked),
            "tehas holds it on a blocked-by link the queue cannot name: one to an issue in another repository, or one it could not read",
        ),
        (State::Waits(vec![2]), "it waits on #2"),
        (State::Waits(vec![2, 3, 5]), "it waits on #2, #3 and #5"),
        (State::Waits(vec![]), "it waits on other issues"),
    ] {
        assert_eq!(says(state.clone()).as_deref(), Some(want), "{state:?}");
    }
}

/// The page shows each reason in the queue's own words, so the pill and the
/// chat's note cannot say different things.
#[test]
fn the_page_holds_the_queues_words_for_each_reason() {
    let js = include_str!("../../assets/industry-chat-queue.model.js");
    for why in [
        Unnamed::NoMarker,
        Unnamed::Edited,
        Unnamed::InBody,
        Unnamed::Linked,
    ] {
        let said = queue::held_back(&Pin::Issue(7), &alone(7, State::Unnamed(why))).unwrap();
        let line = format!("{why:?}: {},", serde_json::to_string(&said).unwrap());
        assert!(js.contains(&line), "the queue's model lacks {line}");
        assert_eq!(
            serde_json::to_value(State::Unnamed(why)).unwrap(),
            json!({ "Unnamed": format!("{why:?}") })
        );
    }
    // A marker that does not read is a state of its own, a bare string.
    let said = queue::held_back(&Pin::Issue(7), &alone(7, State::Unreadable)).unwrap();
    let line = format!("Unreadable: {},", serde_json::to_string(&said).unwrap());
    assert!(js.contains(&line), "the queue's model lacks {line}");
    assert_eq!(
        serde_json::to_value(State::Unreadable).unwrap(),
        json!("Unreadable")
    );
}

fn sent(s: &Server) -> Vec<Input> {
    s.session
        .got()
        .into_iter()
        .filter(|i| matches!(i, Input::Sender { .. }))
        .collect()
}

#[tokio::test]
async fn a_message_needs_its_senders_key_for_that_factory() {
    let s = server().await;
    assert_eq!(s.message(None, None, "hold #12").await.0, 401);
    assert_eq!(s.message(Some("not-a-key"), None, "hold #12").await.0, 401);
    // One byte off, at either end, is no key.
    assert_eq!(
        s.message(Some("key-of-work-sessio"), None, "x").await.0,
        401
    );
    assert_eq!(
        s.message(Some("key-of-work-session!"), None, "x").await.0,
        401
    );
    assert_eq!(
        s.message(Some(ELSEWHERE_KEY), None, "hold #12").await.0,
        403
    );
    assert!(s.session.got().is_empty());
    assert!(s.lines().is_empty());
}

#[tokio::test]
async fn a_message_is_at_most_8_kib() {
    let s = server().await;
    let (status, _) = s
        .message(Some(KEY), None, &"x".repeat(MESSAGE_MAX + 1))
        .await;
    assert_eq!(status, 413);
    assert!(s.session.got().is_empty());
    let (status, _) = s.message(Some(KEY), None, &"x".repeat(MESSAGE_MAX)).await;
    assert_eq!(status, 202);
    assert_eq!(s.message(Some(KEY), None, "  ").await.0, 400);
}

#[tokio::test]
async fn a_good_message_is_202_with_its_id_a_sender_line_and_a_sender_input() {
    let s = server().await;
    let (status, body) = s.message(Some(KEY), None, "hold #12 for the release").await;
    assert_eq!(status, 202, "{body}");
    let id = body["id"].as_i64().expect("no id");
    let kept = s.store.since(FACTORY, 0, 100).unwrap();
    let (seq, line) = kept.last().unwrap();
    assert_eq!(*seq, id);
    assert_eq!(line.kind, Kind::Sender);
    assert_eq!(line.from.as_deref(), Some("work-session"));
    assert_eq!(line.text, "hold #12 for the release");
    assert_eq!(
        s.session.got(),
        vec![Input::Sender {
            id,
            name: "work-session".into(),
            text: "hold #12 for the release".into(),
        }]
    );
    assert!(!s.lines().iter().any(|l| l.kind == Kind::Admin));
}

#[tokio::test]
async fn the_eleventh_message_in_an_hour_is_429() {
    let s = server().await;
    for i in 0..MESSAGES_PER_HOUR {
        assert_eq!(
            s.message(Some(KEY), None, &format!("m{i}")).await.0,
            202,
            "{i}"
        );
    }
    assert_eq!(s.message(Some(KEY), None, "one more").await.0, 429);
    assert_eq!(sent(&s).len(), MESSAGES_PER_HOUR);
}

#[tokio::test]
async fn a_message_while_a_person_holds_control_is_taken_and_they_keep_it() {
    let s = server().await;
    assert_eq!(s.say("w1", "first").await.0, 200);
    let (status, _) = s.message(Some(KEY), None, "hold #12").await;
    assert_eq!(status, 202);
    assert_eq!(sent(&s).len(), 1);
    // Viewer 1 still has control: another window is refused, they are not.
    let (status, body) = s.say("w2", "second").await;
    assert_eq!(status, 423);
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(answer["holder"], "Viewer 1");
    assert_eq!(s.say("w1", "third").await.0, 200);
}

#[tokio::test]
async fn the_message_route_stands_outside_the_sign_in_and_nothing_else_does() {
    use workshop_auth::{Auth, Sites};
    let s = server().await;
    s.app.sign_in_with(Arc::new(Auth::new(Sites {
        origin: "http://industry.example.org".into(),
    })));
    let (status, body) = s.message(Some(KEY), None, "hold #12").await;
    assert_eq!(status, 202);
    assert_eq!(s.message(None, None, "hold #12").await.0, 401);
    // Its answer is read the same way.
    let id = body["id"].as_i64().unwrap().to_string();
    assert_eq!(s.answer(Some(KEY), &id).await.0, 200);
    assert_eq!(s.answer(None, &id).await.0, 401);
    // Every other route still needs the sign-in.
    let (status, _) = s.say("w1", "hello").await;
    assert_eq!(status, 401);
    assert_eq!(sent(&s).len(), 1);
    assert!(!s.session.got().iter().any(|i| matches!(i, Input::Admin(_))));
}

#[tokio::test]
async fn a_message_is_waiting_until_its_turn_ends_and_then_answered() {
    let s = server().await;
    let (_, body) = s.message(Some(KEY), None, "is #12 held?").await;
    let id = body["id"].as_i64().unwrap();
    let (status, got) = s.answer(Some(KEY), &id.to_string()).await;
    assert_eq!(status, 200, "{got}");
    assert_eq!(got, json!({"state": "waiting"}));
    // What the session keeps as the turn ends.
    s.store
        .set_answer(FACTORY, id, "Yes, until the release.")
        .unwrap();
    let (status, got) = s.answer(Some(KEY), &id.to_string()).await;
    assert_eq!(status, 200, "{got}");
    assert_eq!(
        got,
        json!({"state": "answered", "answer": "Yes, until the release."})
    );
}

#[tokio::test]
async fn a_sender_reads_only_its_own_messages() {
    let s = server().await;
    let (_, body) = s.message(Some(KEY), None, "is #12 held?").await;
    let id = body["id"].as_i64().unwrap();
    s.store.set_answer(FACTORY, id, "Yes.").unwrap();
    let id = id.to_string();
    // Another sender's id is 404, as an id that is not there.
    let (status, got) = s.answer(Some(SCRIPT_KEY), &id).await;
    assert_eq!(status, 404, "{got}");
    assert_eq!(s.answer(Some(SCRIPT_KEY), "999999").await.0, 404);
    assert_eq!(s.answer(Some(KEY), "999999").await.0, 404);
    assert_eq!(s.answer(Some(KEY), "twelve").await.0, 404);
    // A line that is no sender's message is 404 too.
    assert_eq!(s.say("w1", "the administrator").await.0, 200);
    let admin = s.store.last_seq(FACTORY).unwrap().to_string();
    assert_eq!(s.answer(Some(KEY), &admin).await.0, 404);
    // No key, or a key for another factory, as when posting.
    assert_eq!(s.answer(None, &id).await.0, 401);
    assert_eq!(s.answer(Some("key-of-work-sessio"), &id).await.0, 401);
    assert_eq!(s.answer(Some(ELSEWHERE_KEY), &id).await.0, 403);
    assert_eq!(s.answer(Some(KEY), &id).await.0, 200);
}

/// The messages door reads its body through the shared gate of `web.rs`:
/// one byte past the cap answers 413 before any parse, and the cap itself
/// passes. The document says the fault; the gate sits behind the reader's
/// hop, where the route reader cannot follow it, so the proof stands at
/// the interface, as the wizard and Obeya POST doors' 413s do (#2189).
#[tokio::test]
async fn the_messages_door_answers_413_over_the_body_cap() {
    let s = server().await;
    let base = json!({ "text": "a message at the cap" });
    let (status, v) = s
        .message_padded(Some(KEY), padded(base.clone(), BODY_MAX + 1))
        .await;
    assert_eq!(status, 413, "one byte past the cap: {v}");
    assert_eq!(v["title"], "the request is too big");
    let (status, v) = s.message_padded(Some(KEY), padded(base, BODY_MAX)).await;
    assert_ne!(status, 413, "the cap itself passes: {v}");
}

// --- The raw path (behind Caddy's door, which reads the cleaned one) ---------

#[tokio::test]
async fn a_raw_path_that_climbs_or_hides_a_slash_is_400_before_any_route() {
    let (s, _, cookie) = signed_server().await;
    for path in [
        "/api/acme-web/messages/..%2F..%2Fwizard%2Fa",
        "/wizard/../api/acme-web/messages",
        "/wizard/./who",
        "/wizard/%2e%2e/auth/x",
        "/wizard/%2E%2E/auth/x",
        "/a%2fb",
        "/a%252fb",
        "/wizard/who%25",
        "/.",
        "/..",
    ] {
        let (status, _, body) = raw(
            &s,
            "GET",
            path,
            &[("cookie", &cookie), ("x-industry-wizard", WIZARD_KEY)],
            None,
        )
        .await;
        assert_eq!(status, 400, "{path}: {body}");
    }
    // A plain path is routed as before.
    let (status, _, _) = raw(&s, "GET", "/health", &[], None).await;
    assert_eq!(status, 200);
    // A dot inside a segment is a name, not a climb.
    let (status, _, _) = raw(&s, "GET", "/assets/theme.css", &[], None).await;
    assert_eq!(status, 200);
}

// --- What the wizard is served for -------------------------------------------

#[tokio::test]
async fn serves_needs_the_wizard_s_key_and_names_what_is_served() {
    let s = server().await;
    let auth = Arc::new(Auth::new(Sites {
        origin: format!("http://{LANDING}"),
    }));
    s.app.sign_in_with(auth);
    s.app.wizard_with(
        WizardAccess::new(WIZARD.into(), WIZARD_KEY.into())
            .with_factories(["acme-web".to_owned(), "acme-api".to_owned()]),
    );
    for key in [None, Some("not-the-key")] {
        let headers: Vec<(&str, &str)> =
            key.map(|k| ("x-industry-wizard", k)).into_iter().collect();
        let (status, _, body) = raw(&s, "GET", "/wizard/serves", &headers, None).await;
        assert_eq!(status, 401, "{body}");
        assert!(!body.contains("acme"), "{body}");
    }
    let (status, _, body) = raw(
        &s,
        "GET",
        "/wizard/serves",
        &[("x-industry-wizard", WIZARD_KEY)],
        None,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v, json!({"factories": ["acme-api", "acme-web"]}));
}

/// The factories' plugin skills as the gate reads them, counting each read:
/// acme-web has tehas's sample, acme-api lacks the feature, and acme-old's
/// gate fails its first read.
#[derive(Default)]
struct SkillsFloor(Mutex<BTreeMap<String, usize>>);

const SKILLS: &str = include_str!("../../../factory-api/tests/fixtures/plugin-skills.json");

impl workshop_sync::Floor for SkillsFloor {
    fn status<'a>(
        &'a self,
        _: &'a str,
    ) -> workshop_sync::ticket_chat::Fut<'a, factory_api::Status> {
        Box::pin(async { Err("not read here".to_owned()) })
    }

    fn history<'a>(
        &'a self,
        _: &'a str,
        _: u64,
    ) -> workshop_sync::ticket_chat::Fut<'a, factory_api::History> {
        Box::pin(async { Err("not read here".to_owned()) })
    }

    fn skills<'a>(
        &'a self,
        factory: &'a str,
        chat: factory_api::ChatHost,
    ) -> workshop_sync::ticket_chat::Fut<'a, factory_api::PluginSkills> {
        Box::pin(async move {
            let reads = {
                let mut n = self.0.lock().unwrap();
                let reads = n.entry(factory.to_owned()).or_default();
                *reads += 1;
                *reads
            };
            match factory {
                "acme-web" => {
                    let sample = SKILLS.replace(
                        r#""chat": "wizard""#,
                        &format!(r#""chat": "{}""#, chat.word()),
                    );
                    factory_api::PluginSkills::from_exit(0, &sample, chat)
                }
                "acme-old" if reads == 1 => Err("the gate's factory plugin-skills exited 1".into()),
                _ => factory_api::PluginSkills::from_exit(78, "", chat),
            }
        })
    }
}

/// `/wizard/skills?<query>`: its status and body.
async fn skills_of(s: &Server, query: &str, headers: &[(&str, &str)]) -> (u16, String) {
    let path = format!("/wizard/skills?{query}");
    let (status, _, body) = raw(s, "GET", &path, headers, None).await;
    (status, body)
}

#[tokio::test]
async fn the_wizard_reads_a_served_factory_s_skills_for_its_two_hosts() {
    let s = server().await;
    s.app.sign_in_with(Arc::new(Auth::new(Sites {
        origin: format!("http://{LANDING}"),
    })));
    s.app.wizard_with(
        WizardAccess::new(WIZARD.into(), WIZARD_KEY.into())
            .with_factories(["acme-web", "acme-api", "acme-old"].map(str::to_owned)),
    );
    let floor = Arc::new(SkillsFloor::default());
    s.app
        .keep_floor(Arc::clone(&floor) as Arc<dyn workshop_sync::Floor>);
    let key = &[("x-industry-wizard", WIZARD_KEY)];

    let (status, body) = skills_of(&s, "factory=acme-web&chat=wizard", &[]).await;
    assert_eq!(status, 401, "{body}");
    for chat in ["wizard", "assistant"] {
        let (status, body) = skills_of(&s, &format!("factory=acme-web&chat={chat}"), key).await;
        assert_eq!(status, 200, "{body}");
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["chat"], chat);
        assert_eq!(v["skills"].as_array().unwrap().len(), 2, "{v}");
    }
    // Read once per host, then served from what was read.
    let (status, _) = skills_of(&s, "factory=acme-web&chat=wizard", key).await;
    assert_eq!(status, 200);
    assert_eq!(floor.0.lock().unwrap()["acme-web"], 2);

    let (status, body) = skills_of(&s, "factory=acme-api&chat=wizard", key).await;
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v, json!({"api": 1, "chat": "wizard", "skills": []}));

    // A failed read is a 503, and is read again on the next ask.
    let (status, body) = skills_of(&s, "factory=acme-old&chat=wizard", key).await;
    assert_eq!(status, 503, "{body}");
    assert!(!body.contains('\n'), "{body}");
    let (status, body) = skills_of(&s, "factory=acme-old&chat=wizard", key).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(floor.0.lock().unwrap()["acme-old"], 2);

    for (query, want) in [
        ("factory=acme-off&chat=wizard", 404),
        ("chat=wizard", 404),
        ("factory=acme-web&chat=obeya", 400),
        ("factory=acme-web&chat=landing", 400),
        ("factory=acme-web", 400),
    ] {
        let (status, body) = skills_of(&s, query, key).await;
        assert_eq!(status, want, "{query}: {body}");
    }
    assert!(!floor.0.lock().unwrap().contains_key("acme-off"));
}

// --- The ticket page in the wizard's frame (spec 2026-11-06-ticket-wizard.md,
// "The conversation", step 7, and "Walking back") ------------------------------

/// Where `FACTORY`'s dashboard is, as `init` puts it beside the landing site.
const DASHBOARD: &str = "http://acme-web.example.org";
const FRAME_TOKEN: &str = "gho_framed";
/// A teammate who did not file the tickets and may not triage.
const MATE_TOKEN: &str = "gho_mate";

/// The labels of each issue, which both GitHub fakes below read.
type Labels = Arc<Mutex<BTreeMap<u64, Vec<String>>>>;

fn graph_issue(n: u64, labels: &[String]) -> Value {
    json!({
        "__typename": "Issue",
        "number": n,
        "title": format!("Issue {n}"),
        "state": "OPEN",
        "url": format!("https://github.com/{REPO}/issues/{n}"),
        "createdAt": "2026-11-04T08:40:00Z",
        "body": format!("Shaped with the ticket wizard.\n\nWhat issue {n} asks for."),
        "author": {"login": "jules"},
        "labels": {"nodes": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>()},
        "comments": {"nodes": []},
        "timelineItems": {"nodes": []},
    })
}

/// The ticket page's site: tehas's fake World, each read taking `slow`,
/// and each ticket filed into it as `labels` holds it when it is read, so
/// what the wizard's routes wrote is what the page reads.
fn framed_site(labels: Labels, slow: Duration) -> (Arc<dyn tehas_ports::Site>, World) {
    let mut world = World::new();
    for login in FRAMED {
        world = world
            .with_account(login, AccountKind::Person, Standing::Write)
            .person(workshop::web::person_key(login).as_str(), login);
    }
    let site = crate::ports_fake::Counted::new(&world);
    site.set_slow(slow);
    let filed = Mutex::new(BTreeSet::new());
    site.before_read(move |world, n| {
        let Some(l) = labels.lock().unwrap().get(&n).cloned() else {
            return;
        };
        if filed.lock().unwrap().insert(n) {
            crate::ports_fake::put(world, &graph_issue(n, &l));
        }
        crate::ports_fake::set_labels(world, n, &l);
    });
    // GitHub says the people may read the repository, and triage nothing.
    let person = crate::ports_fake::PersonSite::new(site.site());
    person.set_standing(Some(Standing::Read));
    (person.site(), world)
}

/// The people the framed pages sign in.
const FRAMED: [&str; 2] = ["jules", "teammate"];

/// What a write through the World was: its kind.
fn write_kind(w: &tehas_ports::Write) -> &'static str {
    match w {
        tehas_ports::Write::TicketNote { .. } => "note",
        tehas_ports::Write::Close { .. } => "close",
        tehas_ports::Write::EditTicket { .. } => "edit",
        tehas_ports::Write::FileTicket(_) => "file",
        _ => "other",
    }
}

/// The ticket page's assistant: asked anything, it proposes a new title and
/// text, then says so.
struct Proposer;

impl workshop_sync::assistant::Ask for Proposer {
    fn ask<'a>(
        &'a self,
        messages: &'a [workshop_sync::assistant::Message],
        _tools: &'a [workshop_sync::assistant::Tool],
    ) -> workshop_sync::ticket_chat::Fut<'a, workshop_sync::assistant::Answer> {
        let answered = messages
            .last()
            .is_some_and(|m| matches!(m, workshop_sync::assistant::Message::ToolResult { .. }));
        Box::pin(async move {
            Ok(workshop_sync::assistant::Answer {
                text: answered.then(|| "Here is the new title and text.".to_owned()),
                calls: if answered {
                    Vec::new()
                } else {
                    vec![workshop_sync::assistant::Call {
                        id: "c1".into(),
                        name: workshop_sync::assistant::PROPOSE_CHANGE.into(),
                        args: json!({"title": "A better title", "body": "Better text"}),
                    }]
                },
                tokens: 10,
                cut: false,
            })
        })
    }
}

struct NoRuns;

impl workshop_sync::assistant::Runs for NoRuns {
    fn status(&self) -> workshop_sync::ticket_chat::Fut<'_, factory_api::mcp::StatusAnswer> {
        Box::pin(async { serde_json::from_value(json!({})).map_err(|e| e.to_string()) })
    }
}

struct Framed {
    s: Server,
    /// jules's landing cookie and frame session, both of the token
    /// `FRAME_TOKEN`.
    cookie: String,
    session: String,
    /// The teammate's landing cookie.
    mate: String,
    labels: Labels,
    /// The World the ticket pages and the wizard's routes reach.
    world: World,
}

/// `server` with the ticket pages, the sign-in, and the wizard on for
/// `FACTORY` when `wizard_on`. Issues #398 to #401 are open; #399 is being
/// planned, #400 worked on and #401 refreshed.
async fn framed(wizard_on: bool) -> Framed {
    framed_slow(wizard_on, Duration::ZERO).await
}

/// `framed`, with each read of an issue taking `issue`.
async fn framed_slow(wizard_on: bool, issue: Duration) -> Framed {
    let s = server().await;
    let labels: Labels = Arc::new(Mutex::new(BTreeMap::from([
        (398, Vec::new()),
        (
            399,
            vec!["tehas:ready".to_owned(), "tehas:planning".to_owned()],
        ),
        (
            400,
            vec!["tehas:ready".to_owned(), "tehas:running".to_owned()],
        ),
        (
            401,
            vec!["tehas:ready".to_owned(), "tehas:refreshing".to_owned()],
        ),
    ])));
    let (site, world) = framed_site(Arc::clone(&labels), issue);
    let auth = Arc::new(Auth::new(Sites {
        origin: format!("http://{LANDING}"),
    }));
    s.app.sign_in_with(Arc::clone(&auth));
    let on: Vec<String> = if wizard_on {
        vec![FACTORY.to_owned()]
    } else {
        Vec::new()
    };
    s.app
        .wizard_with(WizardAccess::new(WIZARD.into(), WIZARD_KEY.into()).with_factories(on));
    s.app.set_known(workshop_sync::Known {
        factories: [FACTORY.to_owned()].into(),
        repos: BTreeMap::from([(FACTORY.to_owned(), REPO.to_owned())]),
        endpoints: Vec::new(),
    });
    s.app.keep_tickets(
        vec![workshop_sync::ticket_chat::Setup {
            factory: FACTORY.into(),
            repo: REPO.into(),
            tickets: settings::Tickets::Managed,
            markers: ["jules".to_owned()].into(),
            machine: Default::default(),
        }],
        BTreeMap::from([(FACTORY.to_owned(), site)]),
        None,
    );
    s.app.keep_assistant(
        Arc::new(Proposer),
        [(
            FACTORY.to_owned(),
            Arc::new(NoRuns) as Arc<dyn workshop_sync::assistant::Runs>,
        )]
        .into(),
    );
    let jules = || Person::new("jules".into(), FRAME_TOKEN.into());
    let mate = auth
        .session_for(
            Person::new("teammate".into(), MATE_TOKEN.into()),
            net::now(),
        )
        .unwrap();
    let id = auth.session_for(jules(), net::now()).unwrap();
    let code = auth
        .frame_code(Seat::Wizard, &jules(), &challenge(VERIFIER), net::now())
        .unwrap();
    let session = auth
        .frame_take(Seat::Wizard, &code, VERIFIER, net::now())
        .unwrap();
    Framed {
        s,
        cookie: format!("industry_session={id}"),
        session,
        mate: format!("industry_session={mate}"),
        labels,
        world,
    }
}

impl Framed {
    /// A request to the chat site, as the page sends it from there.
    async fn chat(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> Response<Incoming> {
        let stream = TcpStream::connect(self.s.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", CHAT)
            .header("origin", format!("http://{CHAT}"));
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        tx.send_request(req.body(Full::new(Bytes::from(body))).unwrap())
            .await
            .unwrap()
    }

    async fn ask(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (u16, String) {
        let resp = self.chat(method, path, headers, body).await;
        let status = resp.status().as_u16();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    fn header(&self) -> [(&str, &str); 1] {
        [("x-industry-session", self.session.as_str())]
    }

    /// The framed view of `n`, with the frame's session.
    async fn view(&self, n: u64) -> Value {
        let (status, body) = self
            .ask(
                "GET",
                &format!("/api/{FACTORY}/ticket/{n}?frame=1"),
                &self.header(),
                None,
            )
            .await;
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    }

    /// What a person wrote through the World: each write's kind, and who.
    /// The labels the test sets are the factory's, and left out.
    fn writes(&self) -> Vec<(&'static str, String)> {
        self.world
            .wrote()
            .into_iter()
            .filter(|w| FRAMED.contains(&w.by.login.as_str()))
            .map(|w| (write_kind(&w.what), w.by.login.as_str().to_owned()))
            .collect()
    }

    /// How many calls went out as jules.
    fn as_jules(&self) -> u64 {
        self.world
            .sent_by(&tehas_ports::Actor::Person(workshop::web::person_key(
                "jules",
            )))
    }
}

fn csp(resp: &Response<Incoming>) -> String {
    resp.headers()["content-security-policy"]
        .to_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn only_the_frame_form_of_the_ticket_page_is_framable() {
    let f = framed(true).await;
    let cookie = [("cookie", f.cookie.as_str())];
    // The ticket page as people open it: never framed.
    let plain = f
        .chat("GET", &format!("/{FACTORY}/ticket/398"), &cookie, None)
        .await;
    assert_eq!(plain.status(), 200);
    assert!(
        csp(&plain).ends_with("frame-ancestors 'none'"),
        "{}",
        csp(&plain)
    );
    // The frame form: framed by the factory's dashboard, through the
    // wizard's page, and by nothing else.
    let resp = f
        .chat("GET", &format!("/{FACTORY}/ticket/398?frame=1"), &[], None)
        .await;
    assert_eq!(resp.status(), 200);
    let policy = csp(&resp);
    assert!(
        policy.ends_with(&format!("frame-ancestors {DASHBOARD} {WIZARD}")),
        "{policy}"
    );
    assert!(!policy.contains('*'), "{policy}");
    let page = String::from_utf8(
        resp.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    // It is told the one origin its session may come from, and holds no
    // sign-out form and no login: the frame signs in through the wizard.
    assert!(
        page.contains(&format!("data-parent=\"{WIZARD}\"")),
        "{page}"
    );
    assert!(page.contains("data-frame=\"1\""), "{page}");
    assert!(!page.contains("/auth/signout"), "{page}");
    assert!(page.contains("data-login=\"\""), "{page}");
    // Every other page keeps 'none'.
    for (host, path) in [
        (CHAT, "/".to_owned()),
        (CHAT, format!("/{FACTORY}/ticket/398?frame=0")),
    ] {
        let stream = TcpStream::connect(f.s.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let req = Request::builder()
            .uri(&path)
            .header("host", host)
            .header("cookie", &f.cookie)
            .body(Full::new(Bytes::new()))
            .unwrap();
        let resp = tx.send_request(req).await.unwrap();
        assert_eq!(resp.status(), 200, "{path}");
        assert!(csp(&resp).ends_with("frame-ancestors 'none'"), "{path}");
    }
    let (status, headers, _) = raw(&f.s, "GET", "/", &[("cookie", &f.cookie)], None).await;
    assert_eq!(status, 200);
    assert!(
        headers["content-security-policy"]
            .to_str()
            .unwrap()
            .ends_with("frame-ancestors 'none'")
    );

    // A factory the wizard is not on for has no frame form at all.
    let off = framed(false).await;
    let resp = off
        .chat("GET", &format!("/{FACTORY}/ticket/398?frame=1"), &[], None)
        .await;
    assert_eq!(resp.status(), 404);
    let (status, _) = off
        .ask(
            "GET",
            &format!("/api/{FACTORY}/ticket/398?frame=1"),
            &off.header(),
            None,
        )
        .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn the_framed_ticket_page_refuses_a_cookie_alone() {
    let f = framed(true).await;
    let cookie = [("cookie", f.cookie.as_str())];
    let api = format!("/api/{FACTORY}/ticket/398");
    // The cookie alone, or with a session that is not one, is no sign-in
    // in the frame form.
    for headers in [
        vec![("cookie", f.cookie.as_str())],
        vec![
            ("cookie", f.cookie.as_str()),
            ("x-industry-session", "nope"),
        ],
        vec![],
    ] {
        for (method, path, body) in [
            ("GET", format!("{api}?frame=1"), None),
            ("GET", format!("{api}/events?frame=1"), None),
            (
                "POST",
                format!("{api}/say?frame=1"),
                Some(json!({"text": "hi"})),
            ),
            (
                "POST",
                format!("{api}/act?frame=1"),
                Some(json!({"kind": "plan"})),
            ),
            (
                "POST",
                format!("{api}/withdraw?frame=1"),
                Some(json!({"reason": "no"})),
            ),
        ] {
            let (status, got) = f.ask(method, &path, &headers, body).await;
            assert_eq!(status, 401, "{method} {path} {headers:?}: {got}");
            assert!(!got.contains("jules"), "{got}");
        }
    }
    assert!(f.writes().is_empty());
    // The frame's session in its header is.
    let v = f.view(398).await;
    assert_eq!(v["you"], "jules");
    let (status, got) = f
        .ask(
            "POST",
            &format!("{api}/say?frame=1"),
            &f.header(),
            Some(json!({"text": "from the dock"})),
        )
        .await;
    assert_eq!(status, 200, "{got}");
    // Its live updates are a stream the page reads with `fetch`, with the
    // header, since EventSource sends none.
    let resp = f
        .chat("GET", &format!("{api}/events?frame=1"), &f.header(), None)
        .await;
    assert_eq!(resp.status(), 200);
    let mut stream = Stream {
        body: resp.into_body(),
        buf: String::new(),
    };
    assert!(
        stream
            .next_named("chat")
            .await
            .as_str()
            .unwrap()
            .contains("Your chat about #398")
    );
    // Outside the frame form the header is nothing and the cookie is all.
    let (status, _) = f.ask("GET", &api, &f.header(), None).await;
    assert_eq!(status, 401);
    let (status, got) = f.ask("GET", &api, &cookie, None).await;
    assert_eq!(status, 200, "{got}");
    assert!(f.writes().is_empty());
}

/// The factory as the gate reads it for the progress line, each read taking
/// the time given: nothing running, and no history.
struct SlowFloor(Duration);

impl workshop_sync::Floor for SlowFloor {
    fn status<'a>(
        &'a self,
        _: &'a str,
    ) -> workshop_sync::ticket_chat::Fut<'a, factory_api::Status> {
        let slow = self.0;
        Box::pin(async move {
            tokio::time::sleep(slow).await;
            let at = chrono::DateTime::from_timestamp(net::now(), 0)
                .unwrap()
                .to_rfc3339();
            factory_api::Status::parse(
                &json!({
                    "api": 1, "time": at, "age": 1, "stale": false, "state": "pass",
                    "reasons": [], "paused": {"local": false, "label": false},
                    "limit": {"state": "none"}, "running": [], "planning": [],
                })
                .to_string(),
            )
            .map_err(|e| e.to_string())
        })
    }

    fn history<'a>(
        &'a self,
        _: &'a str,
        _: u64,
    ) -> workshop_sync::ticket_chat::Fut<'a, factory_api::History> {
        let slow = self.0;
        Box::pin(async move {
            tokio::time::sleep(slow).await;
            factory_api::History::parse(&json!({"api": 1, "runs": []}).to_string())
                .map_err(|e| e.to_string())
        })
    }
    fn skills<'a>(
        &'a self,
        _: &'a str,
        _: factory_api::ChatHost,
    ) -> workshop_sync::ticket_chat::Fut<'a, factory_api::PluginSkills> {
        Box::pin(async { Err("not read here".to_owned()) })
    }
}

#[tokio::test]
async fn a_cold_open_waits_for_its_slowest_read_not_their_sum() {
    const SLOW: Duration = Duration::from_millis(800);
    // The issue's read and the factory's status and history each take
    // about SLOW; the person's standing is read beside them.
    let f = framed_slow(true, SLOW).await;
    f.s.app.keep_floor(Arc::new(SlowFloor(SLOW)));
    let start = tokio::time::Instant::now();
    let v = f.view(398).await;
    let took = start.elapsed();
    assert_eq!(v["walk"]["may_withdraw"], true, "{v}");
    assert!(took >= SLOW, "{took:?}");
    // One after another they would take at least twice SLOW.
    assert!(took < SLOW * 2, "a cold open took {took:?}");
}

#[tokio::test]
async fn withdraw_is_not_offered_while_a_turn_runs() {
    let f = framed(true).await;
    // A new ticket that nothing works on: both are offered to who filed it.
    let v = f.view(398).await;
    assert_eq!(v["walk"]["may_withdraw"], true, "{v}");
    assert_eq!(v["walk"]["may_change"], true, "{v}");
    // A planning turn, a cycle, a refresh: neither, and a press is refused
    // and writes nothing.
    for n in [399, 400, 401] {
        let v = f.view(n).await;
        assert_eq!(v["walk"]["may_withdraw"], false, "#{n}: {v}");
        assert_eq!(v["walk"]["may_change"], false, "#{n}: {v}");
        let (status, got) = f
            .ask(
                "POST",
                &format!("/api/{FACTORY}/ticket/{n}/withdraw?frame=1"),
                &f.header(),
                Some(json!({"reason": "not needed"})),
            )
            .await;
        assert_eq!(status, 409, "#{n}: {got}");
    }
    assert!(f.writes().is_empty(), "{:?}", f.writes());
    // A press reads GitHub again: a turn that starts after the page opened
    // refuses it too.
    f.labels
        .lock()
        .unwrap()
        .insert(398, vec!["tehas:ready".into(), "tehas:planning".into()]);
    let (status, got) = f
        .ask(
            "POST",
            &format!("/api/{FACTORY}/ticket/398/withdraw?frame=1"),
            &f.header(),
            Some(json!({"reason": "not needed"})),
        )
        .await;
    assert_eq!(status, 409, "{got}");
    assert!(f.writes().is_empty());
}

#[tokio::test]
async fn a_queue_change_reads_nothing_with_the_persons_token() {
    let f = framed(true).await;
    let resp = f
        .chat(
            "GET",
            &format!("/api/{FACTORY}/ticket/398/events?frame=1"),
            &f.header(),
            None,
        )
        .await;
    assert_eq!(resp.status(), 200);
    let mut stream = Stream {
        body: resp.into_body(),
        buf: String::new(),
    };
    let chat = stream.next_named("chat").await;
    let chat = chat.as_str().unwrap();
    assert!(chat.contains("data-open=\"withdraw\""), "{chat}");
    // Each queue change builds the view again. Nothing in it changed, so
    // nothing is sent; a message after them comes as the next view, once the
    // stream has built it for each change before.
    for i in 0..3 {
        f.s.app.board().paused(FACTORY, format!("pause {i}"));
    }
    let (status, got) = f
        .ask(
            "POST",
            &format!("/api/{FACTORY}/ticket/398/say?frame=1"),
            &f.header(),
            Some(json!({"text": "after the pauses"})),
        )
        .await;
    assert_eq!(status, 200, "{got}");
    let chat = stream.next_named("chat").await;
    let chat = chat.as_str().unwrap();
    assert!(chat.contains("after the pauses"), "{chat}");
    assert!(chat.contains("data-open=\"withdraw\""), "{chat}");
    // What the person may do with the repository is read once and kept
    // (its facts and who they are, as them); the issue is never read as
    // them for the page.
    assert_eq!(f.as_jules(), 2);
}

#[tokio::test]
async fn a_press_reads_the_issue_again_before_it_acts() {
    let f = framed(true).await;
    // GitHub has a planning turn the page's kept read does not hold yet:
    // the page still offers Withdraw, and the press, which reads the issue
    // afresh as the person, is refused and writes nothing.
    let v = f.view(398).await;
    assert_eq!(v["walk"]["may_withdraw"], true, "{v}");
    f.labels
        .lock()
        .unwrap()
        .insert(398, vec!["tehas:planning".into()]);
    let v = f.view(398).await;
    assert_eq!(v["walk"]["may_withdraw"], true, "{v}");
    let before = f.as_jules();
    let (status, got) = f
        .ask(
            "POST",
            &format!("/api/{FACTORY}/ticket/398/withdraw?frame=1"),
            &f.header(),
            Some(json!({"reason": "not needed"})),
        )
        .await;
    assert_eq!(status, 409, "{got}");
    assert!(f.writes().is_empty(), "{:?}", f.writes());
    assert!(
        f.as_jules() > before,
        "the press read the issue as the person"
    );
}

impl Framed {
    /// The framed view of #398 once the assistant has proposed a change in
    /// jules's chat, and the row of that change.
    async fn proposed(&self) -> (Value, Value) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let v = self.view(398).await;
            let edit = v["chat"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["kind"] == "edit")
                .cloned();
            if let Some(e) = edit
                && v["assistant"]["thinking"] == false
            {
                return (v, e);
            }
            assert!(tokio::time::Instant::now() < deadline, "no change proposed");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn say_framed(&self, text: &str) {
        let (status, got) = self
            .ask(
                "POST",
                &format!("/api/{FACTORY}/ticket/398/say?frame=1"),
                &self.header(),
                Some(json!({"text": text})),
            )
            .await;
        assert_eq!(status, 200, "{got}");
    }
}

#[tokio::test]
async fn change_it_saves_only_the_proposed_text_and_only_on_the_press() {
    let f = framed(true).await;
    let change = format!("/api/{FACTORY}/ticket/398/change?frame=1");
    // The person says what to change; the assistant proposes the whole new
    // title and text, which the page shows as they are.
    f.say_framed("Make the title clearer").await;
    let (v, edit) = f.proposed().await;
    assert_eq!(v["walk"]["may_change"], true, "{v}");
    assert_eq!(edit["title"], "A better title");
    assert_eq!(edit["body"], "Better text");
    assert_eq!(edit["saved"], false);
    // A typed yes saves nothing.
    f.say_framed("yes").await;
    let _ = f.proposed().await;
    assert!(f.writes().is_empty(), "{:?}", f.writes());
    // Text the page sends is no change, nor is a row that is not one.
    let (status, _) = f
        .ask(
            "POST",
            &change,
            &f.header(),
            Some(json!({"title": "Mine", "body": "Mine"})),
        )
        .await;
    assert_eq!(status, 400);
    let said = v["chat"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "say")
        .unwrap()["id"]
        .clone();
    let (status, _) = f
        .ask("POST", &change, &f.header(), Some(json!({"row": said})))
        .await;
    assert_eq!(status, 404);
    assert!(f.writes().is_empty(), "{:?}", f.writes());
    // The press on "Save to GitHub" saves the proposed text, as the person.
    let (status, got) = f
        .ask(
            "POST",
            &change,
            &f.header(),
            Some(json!({"row": edit["id"], "title": "Not this"})),
        )
        .await;
    assert_eq!(status, 200, "{got}");
    let v: Value = serde_json::from_str(&got).unwrap();
    assert_eq!(v["issue"], 398, "the answer is the page's view: {v}");
    let saved = v["chat"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "edit")
        .unwrap();
    assert_eq!(saved["saved"], true, "{saved}");
    let writes = f.writes();
    assert_eq!(writes, [("edit", "jules".to_owned())]);
    // Another person's change is not theirs to save.
    let (status, _) = f
        .ask(
            "POST",
            &format!("/api/{FACTORY}/ticket/398/change"),
            &[("cookie", f.mate.as_str())],
            Some(json!({"row": edit["id"]})),
        )
        .await;
    assert_eq!(status, 404);
    assert_eq!(f.writes().len(), 1);
}

#[tokio::test]
async fn the_plain_page_offers_withdraw_and_change_it_to_who_filed_it() {
    let f = framed(true).await;
    let api = format!("/api/{FACTORY}/ticket/398");
    let cookie = [("cookie", f.cookie.as_str())];
    let (status, got) = f.ask("GET", &api, &cookie, None).await;
    assert_eq!(status, 200, "{got}");
    let v: Value = serde_json::from_str(&got).unwrap();
    assert_eq!(v["walk"]["may_withdraw"], true, "{v}");
    assert_eq!(v["walk"]["may_change"], true, "{v}");
    // A teammate who did not file it and may not triage: neither is offered,
    // and a press is refused before GitHub is written to.
    let mate = [("cookie", f.mate.as_str())];
    let (status, got) = f.ask("GET", &api, &mate, None).await;
    assert_eq!(status, 200, "{got}");
    let v: Value = serde_json::from_str(&got).unwrap();
    assert_eq!(v["walk"]["may_withdraw"], false, "{v}");
    assert_eq!(v["walk"]["may_change"], false, "{v}");
    let (status, got) = f
        .ask(
            "POST",
            &format!("{api}/withdraw"),
            &mate,
            Some(json!({"reason": "not mine"})),
        )
        .await;
    assert_eq!(status, 403, "{got}");
    assert!(f.writes().is_empty(), "{:?}", f.writes());
    // Who filed it withdraws it from the plain page, as themself.
    let (status, got) = f
        .ask(
            "POST",
            &format!("{api}/withdraw"),
            &cookie,
            Some(json!({"reason": "Done another way"})),
        )
        .await;
    assert_eq!(status, 200, "{got}");
    assert_eq!(f.writes().len(), 2, "{:?}", f.writes());
    // Where the wizard is off, the page offers neither.
    let off = framed(false).await;
    let (_, got) = off
        .ask("GET", &api, &[("cookie", off.cookie.as_str())], None)
        .await;
    let v: Value = serde_json::from_str(&got).unwrap();
    assert!(v.get("walk").is_none(), "{v}");
}

#[tokio::test]
async fn withdraw_from_the_frame_writes_as_the_person() {
    let f = framed(true).await;
    let (status, got) = f
        .ask(
            "POST",
            &format!("/api/{FACTORY}/ticket/398/withdraw?frame=1"),
            &f.header(),
            Some(json!({"reason": "Done another way"})),
        )
        .await;
    assert_eq!(status, 200, "{got}");
    assert_eq!(
        f.writes(),
        [("note", "jules".to_owned()), ("close", "jules".to_owned())]
    );
    // From another site the press is refused before GitHub is asked.
    let before = f.writes().len();
    let stream = TcpStream::connect(f.s.addr).await.unwrap();
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(conn);
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/{FACTORY}/ticket/398/withdraw?frame=1"))
        .header("host", CHAT)
        .header("origin", WIZARD)
        .header("x-industry-session", &f.session)
        .body(Full::new(Bytes::from(json!({"reason": "x"}).to_string())))
        .unwrap();
    assert_eq!(tx.send_request(req).await.unwrap().status(), 403);
    assert_eq!(f.writes().len(), before);
}

#[tokio::test]
async fn a_landing_sign_out_ends_the_framed_stream() {
    let f = framed(true).await;
    let resp = f
        .chat(
            "GET",
            &format!("/api/{FACTORY}/ticket/398/events?frame=1"),
            &f.header(),
            None,
        )
        .await;
    assert_eq!(resp.status(), 200);
    let mut stream = Stream {
        body: resp.into_body(),
        buf: String::new(),
    };
    // The logbook is the last part of a view.
    assert!(
        stream
            .next_named("logbook")
            .await
            .as_str()
            .unwrap()
            .contains("data-part=\"logbook\"")
    );
    let (status, _, _) = raw(
        &f.s,
        "POST",
        "/auth/signout",
        &[
            ("cookie", &f.cookie),
            ("origin", &format!("http://{LANDING}")),
        ],
        None,
    )
    .await;
    assert_eq!(status, 303);
    // The next change sends the page to sign in, and nothing of the ticket.
    f.s.app.synced(FACTORY, view(), vec![2]).await.unwrap();
    let (name, v) = stream.next().await;
    assert_eq!(
        (name.as_str(), v),
        ("signed_out", json!({"error": "sign in first"}))
    );
    let (status, _) = f
        .ask(
            "GET",
            &format!("/api/{FACTORY}/ticket/398?frame=1"),
            &f.header(),
            None,
        )
        .await;
    assert_eq!(status, 401);
}

// --- Ticket links go to the ticket's page in the shell (#2098, spec 2026-12-01-ui-layer.md)

#[tokio::test]
async fn signed_in_the_chat_and_milestones_link_tickets_into_the_shell() {
    let (s, _, cookie) = signed_server().await;
    s.app
        .keep_milestones(vec![managed(true)], Default::default());
    let (status, _, page) = raw(
        &s,
        "GET",
        "/factory/acme-web/milestones",
        &[("cookie", &cookie)],
        None,
    )
    .await;
    assert_eq!(status, 200, "{page}");
    // Signed in, but the factory has no ticket pages: no address in the
    // shell, so the issues link to GitHub, as the chat's queue does
    // (the shell's address is pinned in ticket_page.rs).
    assert!(page.contains("data-tickets=\"\""), "{page}");
    assert!(!page.contains("/host/ticket"), "{page}");
    let js = include_str!("../../assets/milestones.js");
    assert!(js.contains("? tickets + n"), "{js}");
    assert!(
        js.contains(": \"https://github.com/\" + repo + \"/issues/\" + n"),
        "{js}"
    );
    let js = include_str!("../../assets/industry-chat-queue.model.js");
    assert!(js.contains("f.tickets ? f.tickets + n"));
    // Pull requests stay on GitHub.
    assert!(js.contains("\"https://github.com/\" + f.repo + \"/pull/\" + n"));
}

/// The landing site's `/auth/signin`: the state GitHub is sent, and the
/// nonce cookie as the browser sends it back.
async fn sign_in_started(s: &Server) -> (String, String) {
    let (status, headers, body) = raw(s, "GET", "/auth/signin?back=%2F", &[], None).await;
    assert_eq!(status, 303, "{body}");
    let to = headers["location"].to_str().unwrap();
    let state = to
        .split("state=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap();
    let nonce = headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    (state.to_owned(), nonce.to_owned())
}

/// As serve hands the sign-in sites over with no factory: none for any
/// origin. The workshop still serves, and the sign-in answers 503 in our
/// words, never a redirect to GitHub.
#[tokio::test]
async fn with_no_factory_s_sign_in_site_the_sign_in_answers_503_for_its_origin() {
    let (s, _, _) = signed_server().await;
    s.app
        .sign_in_sites(BTreeMap::new(), github_client::ports::People::new());
    let (status, headers, body) = raw(&s, "GET", "/auth/signin?back=%2F", &[], None).await;
    assert_eq!(status, 503, "{body}");
    assert!(
        body.contains(&format!("no one signs in on http://{LANDING}")),
        "{body}"
    );
    assert!(headers.get("location").is_none());
}

/// A sign-in GitHub could not finish says why in our words: the 400's body
/// never shows the port's own value.
#[tokio::test]
async fn a_sign_in_that_cannot_finish_says_why_in_our_words() {
    let (s, _, _) = signed_server().await;
    // The made-up sign-in site, its token exchange pointed at a closed
    // port: the code's trade reaches no one and the callback cannot
    // finish. The dirs must outlive the test.
    let origin = format!("http://{LANDING}");
    let (sites, people, _dirs) = made_up_sign_ins(&[&origin]);
    s.app.sign_in_sites(sites, people);
    let (state, nonce) = sign_in_started(&s).await;
    let (status, _, body) = raw(
        &s,
        "GET",
        &format!("/auth/callback?code=good&state={state}"),
        &[("cookie", nonce.as_str())],
        None,
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body.contains("did not finish: GitHub could not be reached"),
        "{body}"
    );
    for debug in ["Unavailable", "Passing", "Unreachable", "Sent::", "sent:"] {
        assert!(!body.contains(debug), "{debug} in {body}");
    }
}

// --- The shell's routes (#2098) ----------------------------------------------

/// The `(status, location, body)` of a GET of `path` on `host` with
/// `cookie`, for the shell's routes on either site.
async fn shell_get(s: &Server, host: &str, path: &str, cookie: &str) -> (u16, String, String) {
    let stream = TcpStream::connect(s.addr).await.unwrap();
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(conn);
    let mut req = Request::builder()
        .method("GET")
        .uri(path)
        .header("host", host);
    if !cookie.is_empty() {
        req = req.header("cookie", cookie);
    }
    let resp = tx
        .send_request(req.body(Full::new(Bytes::new())).unwrap())
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let location = resp
        .headers()
        .get("location")
        .map(|l| l.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        location,
        String::from_utf8_lossy(&body).into_owned(),
    )
}

/// The landing site's shell routes with no sign-in set up: the sign-in's
/// page and the room's stub answer with the bar, and `/chat` has no chat
/// site to lead to, so it is not found, as a deeper chat path is.
#[tokio::test]
async fn the_landing_site_serves_the_shells_pages() {
    let s = server().await;
    let (status, _, page) = shell_get(&s, LANDING, "/signin", "").await;
    assert_eq!(status, 200, "{page}");
    assert!(page.contains("class=\"signin-card\""), "{page}");
    assert!(page.contains("class=\"shell-bar\""), "{page}");
    assert!(
        page.contains("aria-current=\"page\" href=\"/signin\">Sign in</a>"),
        "{page}"
    );
    let (status, _, page) = shell_get(&s, LANDING, "/room", "").await;
    assert_eq!(status, 200, "{page}");
    assert!(page.contains("Obeya's room"), "{page}");
    assert!(
        page.contains("aria-current=\"page\" href=\"/room\">Room</a>"),
        "{page}"
    );
    for path in ["/chat", "/chat/acme-web", "/chat/a/b", "/chat/"] {
        let (status, location, _) = shell_get(&s, LANDING, path, "").await;
        assert_eq!((status, location.as_str()), (404, ""), "{path}");
    }
}

/// Signed in, `/chat` and a tab under it lead to the chat's own site as
/// the sign-in's sites name it, query and all; a deeper path is not one
/// of the shell's. The bar names the person and offers no Sign in.
#[tokio::test]
async fn signed_in_the_landing_site_leads_chat_to_the_chat_site() {
    let (s, _, cookie) = signed_server().await;
    let (status, location, _) = shell_get(&s, LANDING, "/chat", &cookie).await;
    assert_eq!(
        (status, location.as_str()),
        (303, "http://chat.example.org/chat")
    );
    let (status, location, _) = shell_get(&s, LANDING, "/chat/acme-web?x=1", &cookie).await;
    assert_eq!(
        (status, location.as_str()),
        (303, "http://chat.example.org/chat/acme-web?x=1")
    );
    let (status, location, _) = shell_get(&s, LANDING, "/chat/a/b", &cookie).await;
    assert_eq!((status, location.as_str()), (404, ""));
    for path in ["/signin", "/room"] {
        let (status, _, page) = shell_get(&s, LANDING, path, &cookie).await;
        assert_eq!(status, 200, "{path}: {page}");
        assert!(page.contains("<i>J</i>jules"), "{path}: {page}");
        assert!(!page.contains(">Sign in</a>"), "{path}: {page}");
    }
}

/// The chat site's address keeps the landing origin's port: it is the
/// settings', never guessed from the request's `Host`.
#[tokio::test]
async fn the_chat_site_a_redirect_names_keeps_the_settings_port() {
    let s = server().await;
    let auth = Arc::new(Auth::new(Sites {
        origin: "http://industry.example.org:8490".into(),
    }));
    s.app.sign_in_with(Arc::clone(&auth));
    let id = auth
        .session_for(
            Person::new("jules".into(), "gho_secret".into()),
            seconds_now(),
        )
        .unwrap();
    let cookie = format!("industry_session={id}");
    let (status, location, body) =
        shell_get(&s, "industry.example.org:8490", "/chat/acme-web", &cookie).await;
    assert_eq!(
        (status, location.as_str()),
        (303, "http://chat.example.org:8490/chat/acme-web"),
        "{body}"
    );
}

/// The chat site answers `/chat` and `/chat/<factory>` with the chat page,
/// its bar marking Chat; a tab no factory has is not found.
#[tokio::test]
async fn the_chat_site_answers_its_tab_addresses() {
    let s = server().await;
    for path in ["/", "/chat", "/chat/acme-web"] {
        let (status, _, page) = shell_get(&s, CHAT, path, "").await;
        assert_eq!(status, 200, "{path}: {page}");
        assert!(
            page.contains("aria-current=\"page\" href=\"/chat\">Chat</a>"),
            "{path}: {page}"
        );
    }
    let (status, _, _) = shell_get(&s, CHAT, "/chat/nope", "").await;
    assert_eq!(status, 404);
}
