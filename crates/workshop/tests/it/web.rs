use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use queue::{Epic, Item, Order, Pin, State, Unnamed, View};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::web::{App, BODY_MAX, MESSAGE_MAX, MESSAGES_PER_HOUR, Sender, TAIL_MAX};
use workshop::{KIT_JS, MILESTONES_JS};
use workshop_sessions::{Input, Keep, Kind, Line, Sink};
use workshop_sync::Store;

use crate::support::{
    Double, FACTORY, LANDING, OBEYA, OBEYA_KEY, frame_path, item, padded, page_file, seconds_now,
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
pub fn view() -> View {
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

/// Where nobody signs in, a message under a key is said once, and its row
/// names nobody.
#[tokio::test]
async fn without_sign_in_a_message_under_a_key_is_said_once() {
    let s = server().await;
    let path = format!("/api/{FACTORY}/say");
    for (key, said) in [("k-1", 1), ("k-1", 1), ("k-2", 2)] {
        let body = json!({"text": "start epic 1", "key": key});
        let (status, v) = s.ask("POST", &path, Some("w1"), Some(body)).await;
        assert_eq!(status, 200, "{v}");
        let lines = s.lines().into_iter().filter(|l| l.kind == Kind::Admin);
        let from: Vec<_> = lines.map(|l| l.from).collect();
        assert_eq!(from, vec![None; said], "{key}");
    }
    let db = rusqlite::Connection::open(&s.db).unwrap();
    let mut q = db.prepare("SELECT login FROM said_keys").unwrap();
    let rows = q.query_map([], |row| row.get::<_, String>(0)).unwrap();
    let whose: Vec<_> = rows.map(Result::unwrap).collect();
    assert_eq!(whose, ["", ""]);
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
pub(crate) fn report() -> &'static str {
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

/// A press that names the question its row showed takes that row alone: one
/// that asks something else by now stays, and nobody takes control.
#[tokio::test]
async fn the_press_of_a_row_that_asks_something_else_is_refused() {
    let s = crate::web::server().await;
    feed(&s, report());
    let path = format!("/api/{FACTORY}/waits");
    let rows = async || {
        let (_, body) = s.ask("GET", &path, Some("v1"), None).await;
        serde_json::from_str::<Value>(&body).unwrap()
    };
    let shown = rows().await[0]["question"].clone();
    for (question, status) in [(json!("Merge it now?"), 409), (json!(7), 400), (shown, 200)] {
        let body = json!({"issue": 1260, "question": question});
        let (got, body) = s.ask("POST", &path, Some("v1"), Some(body)).await;
        assert_eq!(got, status, "{question}: {body}");
        let left = if status == 200 { 1 } else { 2 };
        assert_eq!(rows().await.as_array().unwrap().len(), left, "{question}");
    }
    // A row that is gone is answered as before.
    let body = json!({"issue": 1260, "question": "Merge it now?"});
    let (got, _) = s.ask("POST", &path, Some("v1"), Some(body)).await;
    assert_eq!(got, 200);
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

/// The chat page's move, between a sync that could not read #9 and the next
/// that could: #9 keeps its place.
#[tokio::test]
async fn a_move_in_the_chat_keeps_the_place_of_a_ticket_that_did_not_read() {
    let s = server().await;
    let made = Order {
        priority: vec![Pin::Issue(9)],
        epics: vec![1],
        loose: vec![9, 10, 11],
    };
    s.store.set_order(FACTORY, &made).unwrap();
    let mut read = view();
    read.loose.insert(11, item(11, State::CanStart));
    let mut v = read.clone();
    v.loose.remove(&9);
    v.unread.insert(9, None);
    s.app.synced(FACTORY, v, vec![10]).await.unwrap();
    let m = json!({"kind": "loose", "issue": 11, "at": 0});
    let (status, said) = s.queue("w1", m).await;
    assert_eq!(status, 200, "{said}");
    let want = Order {
        loose: vec![11, 9, 10],
        ..made
    };
    assert_eq!(s.store.order(FACTORY).unwrap(), want);
    s.app.synced(FACTORY, read, vec![9]).await.unwrap();
    assert_eq!(s.store.order(FACTORY).unwrap(), want);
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
    if crate::program::no_sandbox() {
        return;
    }
    let s = server().await;
    let session = crate::program::Session::new();
    let socket = session.socket(FACTORY);
    tokio::spawn(workshop::serve_mill(Arc::clone(&s.app), socket));
    let out = session
        .queue()
        .args([FACTORY, &pin9(0).to_string()])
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
    let out = session
        .queue()
        .args([FACTORY, r#"{"kind":"loose","issue":2,"at":0}"#])
        .output()
        .await
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("keeps its chain order"));

    // With no move, the queue as it stands.
    let out = session.queue().arg(FACTORY).output().await.unwrap();
    assert!(out.status.success());
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(printed["next"], json!([2]));
}

/// A refused move is told in the refusal's title, the one error shape's
/// sentence (#2093): the subcommand reads no other member.
#[tokio::test]
async fn queue_cli_says_a_refusal_s_title() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    if crate::program::no_sandbox() {
        return;
    }
    let session = crate::program::Session::new();
    let listener = session.socket(FACTORY).listener;
    listener.set_nonblocking(true).unwrap();
    let listener = tokio::net::UnixListener::from_std(listener).unwrap();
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
    let out = session
        .queue()
        .args([FACTORY, &pin9(0).to_string()])
        .output()
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(out.status.code(), Some(1));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("Held back by its chain."), "{said}");
}

/// Without its socket the command asks nobody, also where a workshop's address is
/// said and somebody listens there: another program could have taken that port.
#[tokio::test]
async fn queue_cli_fails_closed() {
    let home = testing::TestDir::new("workshop-home");
    let listens = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listens.set_nonblocking(true).unwrap();
    let at = listens.local_addr().unwrap().to_string();
    let run = |args: &[&str]| {
        let mut c = crate::program::queue(&home);
        c.args(args).env("INDUSTRY_WORKSHOP_LISTEN", &at);
        c.output().unwrap()
    };
    let pin = pin9(0).to_string();
    for args in [&["queue", FACTORY][..], &["queue", FACTORY, &pin]] {
        let out = run(args);
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(78), "{said}");
        assert!(said.contains("is not there"), "{said}");
        assert!(out.stdout.is_empty());
        let asked = listens.accept().map(|(_, from)| from);
        assert_eq!(asked.unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    }
    for args in [
        &["queue", FACTORY, "not json"][..],
        &["queue"],
        &["nonsense"],
    ] {
        assert_eq!(run(args).status.code(), Some(64), "{args:?}");
    }
}

/// A move without a window's name is nobody's, from loopback too: with a person's
/// session it is refused for the name, and without one for the sign-in.
#[tokio::test]
async fn a_move_from_loopback_that_names_no_window_moves_nothing() {
    let (s, _auth, landing, jules) = signed_server().await;
    pulls_of(&s, read_by(&jules));
    let cookie = chat_cookie(&s, &landing).await;
    let path = format!("/api/{FACTORY}/queue");
    for (cookie, want) in [(cookie.as_str(), 400), ("", 401)] {
        let origin = format!("http://{CHAT}");
        let mut with = vec![("host", CHAT), ("origin", origin.as_str())];
        with.push(("cookie", cookie));
        let (status, _, body) = raw(&s, "POST", &path, &with, Some(pin9(0))).await;
        assert_eq!(status, want, "{body}");
        assert_eq!(body.contains("X-Viewer is missing"), want == 400, "{body}");
    }
    assert_eq!(s.store.order(FACTORY).unwrap().priority, Vec::<Pin>::new());
    assert!(s.notes().is_empty(), "{:?}", s.notes());
}

// --- Sign-in inside a frame (tehas-obeya's spec 2026-11-18-obeya.md) ----------

use testing::TestDir;
use workshop_auth::{Auth, Person, Seat, Sites, challenge};
use workshop_sync::obeya::ObeyaAccess;

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

/// `server` with the sign-in and Obeya's access, and jules's landing
/// cookie.
async fn signed_server() -> (Server, Arc<Auth>, String, Person) {
    let s = server().await;
    let auth = Arc::new(
        Auth::new(Sites {
            origin: format!("http://{LANDING}"),
        })
        .with_factories([FACTORY.to_owned()]),
    );
    s.app.sign_in_with(Arc::clone(&auth));
    s.app.obeya_with(
        ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into()).with_factories([FACTORY.to_owned()]),
    );
    s.app.annex_keys_with(crate::support::obeya_keys());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let jules = Person::new("jules".into(), "gho_secret".into());
    let id = auth.session_for(jules.clone(), now).unwrap();
    (s, auth, format!("industry_session={id}"), jules)
}

/// The site of a private repository that `person` may read.
fn read_by(person: &Person) -> Arc<dyn tehas_ports::Site> {
    let world = tehas_ports::fake::World::new()
        .with_account(
            &person.login,
            tehas_ports::AccountKind::Person,
            tehas_ports::Standing::Read,
        )
        .person(person.key(), &person.login)
        .private();
    Arc::new(tehas_ports::fake::FakeSite::new(&world))
}

/// Makes `site` the one that says who may read the factory's repository. The
/// factory has no ticket pages.
fn reads_of(s: &Server, site: Arc<dyn tehas_ports::Site>) {
    listed_with(s, Vec::new(), site);
}

/// [`reads_of`], the factory taking work from jules, as a pull asks.
fn pulls_of(s: &Server, site: Arc<dyn tehas_ports::Site>) {
    listed_with(s, vec![setup_of(&["jules"])], site);
}

/// The setup of a factory that takes work from `listed`.
fn setup_of(listed: &[&str]) -> workshop_sync::ticket_chat::Setup {
    workshop_sync::ticket_chat::Setup {
        factory: FACTORY.into(),
        repo: "acme/acme-web".into(),
        tickets: settings::Tickets::Managed,
        markers: listed.iter().map(|n| (*n).to_owned()).collect(),
        machine: Default::default(),
    }
}

fn listed_with(
    s: &Server,
    setups: Vec<workshop_sync::ticket_chat::Setup>,
    site: Arc<dyn tehas_ports::Site>,
) {
    s.app.set_known(workshop_sync::Known {
        factories: [FACTORY.to_string()].into(),
        repos: BTreeMap::from([(FACTORY.to_string(), "acme/acme-web".to_string())]),
        endpoints: Vec::new(),
    });
    s.app
        .keep_tickets(setups, BTreeMap::from([(FACTORY.to_owned(), site)]));
}

/// Nobody who is not signed in learns by a page or a press which factories
/// there are: a name the workshop knows, whose repository is private, and one
/// it does not know are answered alike.
#[tokio::test]
async fn signed_out_a_name_that_is_known_is_answered_as_one_that_is_not() {
    let (s, _, _, jules) = signed_server().await;
    let site = read_by(&jules);
    reads_of(&s, Arc::clone(&site));
    let sites = BTreeMap::from([(FACTORY.to_owned(), site)]);
    s.app.read_public_words(&sites).await;
    let pages = [
        (LANDING, "/factory/{f}"),
        (LANDING, "/factory/{f}/milestones"),
        (LANDING, "/factory/{f}/milestones.json"),
        (LANDING, "/factory/{f}/releases"),
        (LANDING, "/factory/{f}/releases.json"),
        (LANDING, "/factory/{f}/usage.json"),
        (LANDING, "/factory/{f}/live"),
        (LANDING, "/f/{f}/t/9"),
        (LANDING, "/chat/{f}"),
        (LANDING, "/api/{f}/ticket/9"),
        (LANDING, "/v/obeya/board?factory={f}"),
        (CHAT, "/{f}/ticket/9"),
        (CHAT, "/chat/{f}"),
        (CHAT, "/api/{f}/ticket/9"),
        (CHAT, "/api/{f}/lines"),
        (CHAT, "/api/{f}/events"),
        (CHAT, "/api/{f}/queue"),
        (CHAT, "/api/{f}/waits"),
    ];
    let presses = workshop::web::App::presses().filter_map(|(site, shape)| match site {
        "landing" => Some((LANDING, shape)),
        "chat" => Some((CHAT, shape)),
        // A host site names its factory by its own address.
        _ => None,
    });
    let asks = pages.map(|(host, shape)| ("GET", host, shape));
    let asks = asks.into_iter().chain(presses.map(|(h, p)| ("POST", h, p)));
    let mut wrong = Vec::new();
    for (method, host, shape) in asks {
        let mut answers = Vec::new();
        for name in [FACTORY, "nowhere"] {
            let path = shape.replace("{f}", name).replace("{n}", "9");
            let (status, body) = unsigned(&s, method, host, &path).await;
            answers.push((status, body.replace(name, "{f}")));
        }
        if answers[0] != answers[1] || (method == "POST" && answers[0].0 != 401) {
            let says = [answers[0].0, answers[1].0];
            wrong.push(format!("{method} {host} {shape}: {says:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The chat's page and its calls, each on the sites that have it.
const CHAT_ASKS: [(&str, &str); 6] = [
    (LANDING, "/chat/acme-web"),
    (CHAT, "/chat/acme-web"),
    (CHAT, "/api/acme-web/lines"),
    (CHAT, "/api/acme-web/events?viewer=w1"),
    (CHAT, "/api/acme-web/queue"),
    (CHAT, "/api/acme-web/waits"),
];

/// The chat of a public repository asks for a sign-in as the chat of a
/// private one does: its page leads to the sign-in and its calls answer 401.
/// The other pages of the public one answer.
#[tokio::test]
async fn signed_out_the_chat_of_a_public_repository_answers_as_of_a_private_one() {
    let mut said = Vec::new();
    for public in [true, false] {
        let (s, _, _, jules) = signed_server().await;
        if public {
            in_public(&s, &jules).await;
        } else {
            in_private(&s, &jules).await;
        }
        let status = raw(&s, "GET", "/factory/acme-web", &[], None).await;
        assert_eq!(!status.2.contains("/auth/signin?back="), public);
        let mut answers = Vec::new();
        for (host, path) in CHAT_ASKS {
            let window = [("host", host), ("x-viewer", "w1")];
            let (status, headers, body) = raw(&s, "GET", path, &window, None).await;
            let to = headers.get("location").map(|l| l.to_str().unwrap());
            let to = to.unwrap_or_default().to_owned();
            // The state of a hand-off is a new one each time.
            let to = to
                .split_once("state=")
                .map_or(to.clone(), |(at, _)| at.to_owned());
            match (host, path.starts_with("/api/")) {
                (_, true) => assert_eq!(status, 401, "{path}: {body}"),
                (LANDING, _) => assert!(body.contains("/auth/signin?back="), "{path}: {body}"),
                _ => assert_eq!(
                    (status, to.as_str()),
                    (303, "http://industry.example.org/auth/pass?")
                ),
            }
            answers.push((path, status, to, body));
        }
        // No other spelling, method or name of the site leads past it.
        for (method, host, path) in [
            ("HEAD", CHAT, "/chat/acme-web"),
            ("HEAD", CHAT, "/api/acme-web/lines"),
            ("POST", CHAT, "/api/acme-web/lines"),
            ("PUT", CHAT, "/api/acme-web/queue"),
            ("OPTIONS", CHAT, "/api/acme-web/waits"),
            ("GET", CHAT, "/api/acme-web/lines/"),
            ("GET", CHAT, "/api/acme-web//lines"),
            ("GET", CHAT, "//api/acme-web/lines"),
            ("GET", CHAT, "/api/acme%2Dweb/lines"),
            ("GET", CHAT, "/api/acme-web/line%73"),
            ("GET", CHAT, "/api/acme-web/x/../lines"),
            ("GET", CHAT, "/api/acme-web%2Flines"),
            ("GET", CHAT, "/chat/acme-web/"),
            ("GET", CHAT, "/chat/acme%2Dweb"),
            ("GET", CHAT, "/chat"),
            ("GET", CHAT, "/"),
            ("GET", CHAT, "/api/factories"),
            ("GET", CHAT, "/api/acme-web/messages/1"),
            ("GET", LANDING, "/chat"),
            ("GET", LANDING, "/chat/acme-web/"),
            ("GET", LANDING, "/api/acme-web/lines"),
            ("GET", "acme-web.example.org", "/chat/acme-web"),
            ("GET", "acme-web.example.org", "/api/acme-web/lines"),
            ("GET", "acme-web-host.example.org", "/api/acme-web/lines"),
            ("GET", "chat.example.com", "/api/acme-web/lines"),
            ("GET", "nowhere", "/api/acme-web/lines"),
        ] {
            let (status, headers, body) = raw(
                &s,
                method,
                path,
                &[("host", host), ("x-viewer", "w1")],
                None,
            )
            .await;
            let page = status == 200 && body.contains("/auth/signin");
            let hand_off = status == 303
                && headers["location"]
                    .to_str()
                    .unwrap()
                    .contains("/auth/pass?");
            let refused = page || hand_off || [400, 401, 404].contains(&status);
            assert!(refused, "{method} {host}{path}: {status} {body}");
        }
        said.push(answers);
    }
    assert_eq!(said[0], said[1]);
}

/// Somebody signed in who may read the repository gets the chat's page and
/// each of its calls, of a public repository and of a private one.
#[tokio::test]
async fn signed_in_a_reader_gets_the_chat_of_a_public_repository() {
    for public in [true, false] {
        let (s, _, cookie, jules) = signed_server().await;
        if public {
            in_public(&s, &jules).await;
        } else {
            in_private(&s, &jules).await;
        }
        for (host, path) in CHAT_ASKS {
            if path.contains("/events") {
                let mut body = open_as(&s, host, path, &cookie).await;
                let first = body.frame().await.expect("its first block").unwrap();
                assert!(first.is_data(), "{path}");
                continue;
            }
            let (status, to, body) = shell_get(&s, host, path, &cookie).await;
            if host == LANDING {
                assert_eq!(
                    (status, to.as_str()),
                    (303, "http://chat.example.org/chat/acme-web")
                );
            } else {
                assert_eq!(status, 200, "{path}: {body}");
            }
        }
    }
}

/// The stream at `path`, asked for with `cookie`.
async fn open_as(s: &Server, host: &str, path: &str, cookie: &str) -> hyper::body::Incoming {
    let stream = TcpStream::connect(s.addr).await.unwrap();
    let io = TokioIo::new(stream);
    let (mut tx, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
    tokio::spawn(conn);
    let req = Request::get(path).header("host", host);
    let req = req.header("cookie", cookie);
    let req = req.body(Full::new(Bytes::new())).unwrap();
    let resp = tx.send_request(req).await.unwrap();
    assert_eq!(resp.status(), 200, "{path}");
    assert_eq!(resp.headers()["content-type"], "text/event-stream");
    resp.into_body()
}

/// What nobody in particular is answered, from the site itself.
async fn unsigned(s: &Server, method: &str, host: &str, path: &str) -> (u16, String) {
    let stream = TcpStream::connect(s.addr).await.unwrap();
    let io = TokioIo::new(stream);
    let (mut tx, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
    tokio::spawn(conn);
    let req = Request::builder().method(method).uri(path);
    let req = req.header("host", host).header("x-viewer", "window-1");
    let req = req.header("origin", format!("http://{host}"));
    let req = req.body(Full::new(Bytes::from_static(b"{}"))).unwrap();
    let resp = tx.send_request(req).await.unwrap();
    let status = resp.status().as_u16();
    // A page that sends to the sign-in says it in its head alone.
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned())
}

/// A workshop that was never told its gateway and client id signs no one
/// in: the landing site answers its sign-in with 503, in our words, and
/// sends no one to GitHub (I-P15b).
#[tokio::test]
async fn with_no_sign_in_site_a_sign_in_answers_503() {
    let (s, _auth, _, _) = signed_server().await;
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
    let mut req = Request::builder().method(method).uri(path);
    if headers.iter().all(|(k, _)| *k != "host") {
        req = req.header("host", LANDING);
    }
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
async fn the_frame_page_is_not_framable() {
    let (s, _, cookie, _) = signed_server().await;
    let path = frame_path(OBEYA, &challenge(VERIFIER));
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
    let (s, _, _, _) = signed_server().await;
    let path = frame_path(OBEYA, &challenge(VERIFIER));
    let resp = s.send("GET", &path, CHAT, None, None).await;
    assert_ne!(resp.status(), 200);
}

/// A pass that guessed a verb (`queue next`) is told its argument was read as
/// a move and shown what a move looks like; JSON of another shape is told
/// apart from text that is not JSON at all.
#[test]
fn queue_cli_names_a_bad_move() {
    let home = testing::TestDir::new("workshop-home");
    let stderr = |m: &str| {
        let out = crate::program::queue(&home)
            .args(["queue", FACTORY, m])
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

pub(crate) fn managed(release: bool) -> workshop_sync::milestones::Setup {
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
        allowed: Default::default(),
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

pub(crate) fn milestone_view(release: bool) -> workshop_sync::milestones::View {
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

/// The rule of tehas-app/tehas-industry#2943 reads the repository: the
/// workshop knows acme-web, and GitHub says its repository is public.
async fn in_public(s: &Server, jules: &Person) {
    in_public_with(s, jules, Some(&["jules"])).await;
}

/// The same for a private repository, which jules may read.
async fn in_private(s: &Server, jules: &Person) {
    let world = tehas_ports::fake::World::new().private();
    in_world(s, jules, world, Some(&["jules"])).await;
}

/// [`in_public`], the factory taking work from `listed`, or its list not kept.
async fn in_public_with(s: &Server, jules: &Person, listed: Option<&[&str]>) {
    in_world(s, jules, tehas_ports::fake::World::new(), listed).await;
}

async fn in_world(
    s: &Server,
    jules: &Person,
    world: tehas_ports::fake::World,
    listed: Option<&[&str]>,
) {
    let world = world
        .with_account(
            "jules",
            tehas_ports::AccountKind::Person,
            tehas_ports::Standing::Read,
        )
        .person(jules.key(), "jules");
    s.app.set_known(workshop_sync::Known {
        factories: [FACTORY.to_string()].into(),
        repos: BTreeMap::from([(FACTORY.to_string(), "acme/acme-web".to_string())]),
        endpoints: Vec::new(),
    });
    let sites = BTreeMap::from([(
        FACTORY.to_owned(),
        Arc::new(tehas_ports::fake::FakeSite::new(&world)) as Arc<dyn tehas_ports::Site>,
    )]);
    let setup = listed.map(setup_of);
    s.app
        .keep_tickets(setup.into_iter().collect(), sites.clone());
    // The word that opens the pages to anybody is read ahead of them.
    s.app.read_public_words(&sites).await;
}

#[tokio::test]
async fn the_releases_view_is_read_only_and_framed_by_the_dashboard_alone() {
    let (s, _, cookie, jules) = signed_server().await;
    s.app
        .keep_milestones(vec![managed(true)], Default::default());
    s.app.milestones_read(FACTORY, Ok(pressed_view()));
    in_public(&s, &jules).await;
    // Public stays public: no cookie, and the framed view answers.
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
    // The full view follows its repository too: a public one answers it
    // with no sign-in (#2943). Every press keeps the sign-in's gate.
    for path in [
        "/factory/acme-web/milestones",
        "/factory/acme-web/milestones.json",
    ] {
        let (status, _, _) = raw(&s, "GET", path, &[], None).await;
        assert_eq!(status, 200, "{path}");
    }
    for (method, path) in [
        ("POST", "/factory/acme-web/milestones"),
        ("POST", "/factory/acme-web/releases"),
    ] {
        let (status, _, body) = raw(&s, method, path, &[], Some(json!({"action": "plan"}))).await;
        // A press without the sign-in is the sign-in page.
        let gated = status != 200 || !body.contains("data-factory");
        assert!(gated, "{method} {path}: {status} {body}");
    }
    // A factory without milestones has no Releases view: signed in, its
    // name reaches the arm, which has nothing to answer (#2943).
    for path in ["/factory/other/releases", "/factory/other/releases.json"] {
        let (status, _, _) = raw(&s, "GET", path, &[("cookie", &cookie)], None).await;
        assert_eq!(status, 404, "{path}");
    }
}

/// The factories are signed-in content: a signed-out visitor, at the
/// gate's sign-in page or at `/signin`, is told no factory's name. The
/// Releases view follows its repository too (#2943, the owner's ruling):
/// of a factory the workshop holds no repository for, a signed-out
/// visitor meets the sign-in's page, which tells no name, and the framed
/// view answers the signed-in person alone.
#[tokio::test]
async fn signed_out_no_page_names_a_factory() {
    let (s, _, cookie, jules) = signed_server().await;
    reads_of(&s, read_by(&jules));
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
    // Releases of a private repository: the sign-in's gate answers the
    // signed-out visitor, page and JSON both, and tells no name; the frame
    // answers the signed-in person.
    let (status, _, page) = shell_get(&s, LANDING, "/factory/acme-web/releases", "").await;
    assert_eq!(status, 200, "{page}");
    assert!(page.contains("/auth/signin?back="), "{page}");
    assert!(!page.contains(&named), "{page}");
    assert!(!page.contains("jules"), "{page}");
    let (status, _, page) = shell_get(&s, LANDING, "/factory/acme-web/releases", &cookie).await;
    assert_eq!(status, 200, "{page}");
    assert!(page.contains("data-frame=\"1\""), "{page}");
    assert!(!page.contains("class=\"shell-bar\""), "{page}");
    assert!(!page.contains(&named), "{page}");
    assert!(!page.contains("jules"), "{page}");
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
pub(crate) fn milestones_world(
    jules: &Person,
    inner: impl FnOnce(&tehas_ports::fake::World) -> Arc<dyn tehas_ports::Site>,
) -> (tehas_ports::fake::World, workshop_sync::milestones::Sites) {
    use tehas_ports::{AccountKind, Standing, TicketKey};
    // jules is known to the World by the key of their own session.
    let world = tehas_ports::fake::World::new()
        .with_account(&jules.login, AccountKind::Person, Standing::Write)
        .person(jules.key(), &jules.login);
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
            .mark(queue::ticket::mark_of(queue::ticket::EPIC))
            .part(key(41))
            .part(key(42))
    });
    let site = inner(&world);
    let sites = workshop_sync::milestones::Sites {
        queue: workshop_sync::open_work::QueueSite::new(Arc::clone(&site)),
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
    let (s, _auth, cookie, jules) = signed_server().await;
    let (world, sites) = milestones_world(&jules, |w| {
        Arc::new(tehas_ports::fake::FakeSite::new(w)) as _
    });
    pulls_of(&s, sites.person.clone().unwrap());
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

/// A release pressed in the Milestones view is of a person who may write to
/// the repository. Another one's is refused with that, writes nothing and
/// asks for no pass, as a press that was made does.
#[tokio::test]
async fn a_release_pressed_by_a_person_who_may_not_write_asks_for_no_pass() {
    use tehas_ports::{AccountKind, Standing};
    let (s, _auth, cookie, jules) = signed_server().await;
    let (world, sites) = milestones_world(&jules, |w| {
        Arc::new(tehas_ports::fake::FakeSite::new(w)) as _
    });
    pulls_of(&s, sites.person.clone().unwrap());
    s.app.keep_milestones(
        vec![managed(true)],
        BTreeMap::from([(FACTORY.to_owned(), sites)]),
    );
    let pass = s.app.milestones_wanted(FACTORY).unwrap();
    let wanted = || async {
        let asked = tokio::time::timeout(Duration::ZERO, pass.notified());
        asked.await.is_ok()
    };
    let pull = json!({"action": "pull", "epic": 40, "into": "next"});
    let (status, body) = milestones_press(&s, &cookie, pull).await;
    assert_eq!(status, 200, "{body}");
    assert!(wanted().await);
    let wrote = world.wrote().len();
    for (standing, action) in [
        (Standing::Read, "patch"),
        (Standing::Read, "release"),
        (Standing::Triage, "patch"),
        (Standing::Triage, "release"),
    ] {
        let known = world.clone();
        known.with_account(&jules.login, AccountKind::Person, standing);
        let (status, body) = milestones_press(&s, &cookie, json!({"action": action})).await;
        assert_eq!(status, 409, "{action}: {body}");
        let why = "Your account cannot merge in this repository.";
        assert!(body.contains(why), "{action}: {body}");
        assert_eq!(world.wrote().len(), wrote, "{action}");
        assert!(!wanted().await, "{action}");
    }
}

/// Every way to name the release an epic is pulled into or moved to.
fn pulls() -> [Value; 3] {
    [
        json!({"action": "pull", "epic": 40, "into": "next"}),
        json!({"action": "pull", "epic": 40, "into": "current"}),
        json!({"action": "pull", "epic": 40, "into": {"milestone": 3}}),
    ]
}

/// An epic is pulled into a release by a person the factory takes work from
/// who may write to the repository. Without either, nothing is written, no
/// pass is asked for, the answer names what is missing and the person stays
/// signed in.
#[tokio::test]
async fn a_pull_is_of_a_person_on_the_list_who_may_write() {
    use tehas_ports::{AccountKind, Standing};
    let list = "Only the people this factory takes work from may change the order of its work. \
                Ask someone who may assign work here.";
    let write = "Your account cannot write to this repository.";
    for (listed, standing, want, why) in [
        (false, Standing::Write, 403, list),
        (true, Standing::Read, 409, write),
        (false, Standing::Read, 403, list),
        (true, Standing::Write, 200, "are in"),
    ] {
        let (s, _auth, cookie, jules) = signed_server().await;
        let (world, sites) = milestones_world(&jules, |w| {
            Arc::new(tehas_ports::fake::FakeSite::new(w)) as _
        });
        world
            .clone()
            .with_account(&jules.login, AccountKind::Person, standing);
        let names: &[&str] = if listed {
            &["mona", "Jules"]
        } else {
            &["mona"]
        };
        in_public_with(&s, &jules, Some(names)).await;
        s.app.keep_milestones(
            vec![managed(false)],
            BTreeMap::from([(FACTORY.to_owned(), sites)]),
        );
        let pass = s.app.milestones_wanted(FACTORY).unwrap();
        for pull in pulls() {
            let what = format!("{pull}, listed {listed}, {standing:?}");
            let before = world.wrote().len();
            let (status, body) = milestones_press(&s, &cookie, pull).await;
            assert_eq!(status, want, "{what}: {body}");
            assert!(body.contains(why), "{what}: {body}");
            assert_eq!(world.wrote().len() > before, want == 200, "{what}");
            let asked = tokio::time::timeout(Duration::ZERO, pass.notified());
            assert_eq!(asked.await.is_ok(), want == 200, "{what}");
        }
    }
}

/// While the factory's list is not known, a pull is refused with that, never
/// as one the person may not make, and nothing is written.
#[tokio::test]
async fn a_pull_says_when_the_list_could_not_be_read() {
    let (s, _auth, cookie, jules) = signed_server().await;
    let (world, sites) = milestones_world(&jules, |w| {
        Arc::new(tehas_ports::fake::FakeSite::new(w)) as _
    });
    in_public_with(&s, &jules, None).await;
    s.app.keep_milestones(
        vec![managed(false)],
        BTreeMap::from([(FACTORY.to_owned(), sites)]),
    );
    for pull in pulls() {
        let (status, body) = milestones_press(&s, &cookie, pull).await;
        assert_eq!(status, 502, "{body}");
        assert!(body.contains("could not be read"), "{body}");
        assert!(!body.contains("Only the people"), "{body}");
        assert!(world.wrote().is_empty());
    }
}

/// While the code host does not tell whether the person may write, a pull is
/// refused with that and nothing is written. The host refusing the factory's
/// app there is no word on the person's sign-in: their next pull is taken.
#[tokio::test]
async fn a_pull_says_when_the_right_to_write_could_not_be_read() {
    use tehas_ports::fake::{Fault, Faulty, IdentityOp, Op};
    for fault in [Fault::SignedOut, Fault::Unreachable, Fault::Malformed] {
        let (s, _auth, cookie, jules) = signed_server().await;
        let (world, sites) = milestones_world(&jules, |w| {
            Arc::new(
                Faulty::new(tehas_ports::fake::FakeSite::new(w))
                    .on(Op::Identity(IdentityOp::Standing), fault)
                    .times(1),
            ) as _
        });
        in_public(&s, &jules).await;
        s.app.keep_milestones(
            vec![managed(false)],
            BTreeMap::from([(FACTORY.to_owned(), sites)]),
        );
        let [pull, ..] = pulls();
        let (status, body) = milestones_press(&s, &cookie, pull.clone()).await;
        assert_eq!(status, 502, "{fault:?}: {body}");
        assert!(body.contains("could not be read"), "{fault:?}: {body}");
        assert!(world.wrote().is_empty(), "{fault:?}");
        let (status, body) = milestones_press(&s, &cookie, pull).await;
        assert_eq!(status, 200, "{fault:?}: {body}");
    }
}

/// GitHub no longer taking jules's sign-in on a Milestones press is read
/// from the outcome: 401 `sign in first`, and the session ends.
#[tokio::test]
async fn a_signed_out_milestones_press_ends_the_session() {
    use tehas_ports::fake::{Fault, Faulty, Op, TicketsOp};
    let (s, _auth, cookie, jules) = signed_server().await;
    let (world, sites) = milestones_world(&jules, |w| {
        Arc::new(
            Faulty::new(tehas_ports::fake::FakeSite::new(w))
                .on(Op::Tickets(TicketsOp::SetTarget), Fault::SignedOut),
        ) as _
    });
    pulls_of(&s, sites.person.clone().unwrap());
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

/// The code host refusing the factory's app on a Milestones press is no word
/// on jules's sign-in: 502 with a sentence, nothing written, and the same
/// session's next press is taken.
#[tokio::test]
async fn a_milestones_press_whose_app_is_refused_leaves_the_person_signed_in() {
    use tehas_ports::fake::{CodeHostOp, Fault, Faulty, Op};
    let (s, _auth, cookie, jules) = signed_server().await;
    let (world, sites) = milestones_world(&jules, |w| {
        Arc::new(
            Faulty::new(tehas_ports::fake::FakeSite::new(w))
                .on(Op::CodeHost(CodeHostOp::Tags), Fault::SignedOut)
                .times(1),
        ) as _
    });
    pulls_of(&s, sites.person.clone().unwrap());
    s.app.keep_milestones(
        vec![managed(false)],
        BTreeMap::from([(FACTORY.to_owned(), sites)]),
    );
    let press = json!({"action": "pull", "epic": 40, "into": "next"});
    let (status, body) = milestones_press(&s, &cookie, press.clone()).await;
    assert_eq!(status, 502, "{body}");
    let says = "no longer takes the adapter's app's token";
    assert!(body.contains(says), "{body}");
    assert!(world.wrote().is_empty());
    let (status, body) = milestones_press(&s, &cookie, press).await;
    assert_eq!(status, 200, "{body}");
}

/// A Milestones press that fails once it has begun, or whose write may have
/// been made, is a 502 that says so and where to look: never a refusal. A
/// sign-in that ended on the way ends the session, which the next press says.
#[tokio::test]
async fn a_milestones_press_that_began_is_no_refusal() {
    use tehas_ports::Refusal;
    use tehas_ports::fake::{Fault, Faulty, Op, TicketsOp};
    // The fault, after how many writes it comes, and how many were made.
    for (fault, after, made) in [
        (Fault::SignedOut, 1, 1),
        (Fault::Forbidden, 2, 2),
        (Fault::Refused(Refusal::Invalid), 1, 1),
        (Fault::Timeout, 1, 1),
        (Fault::TimeoutMaybe { applied: true }, 0, 1),
        (Fault::Malformed, 0, 0),
    ] {
        let (s, auth, cookie, jules) = signed_server().await;
        let (world, sites) = milestones_world(&jules, |w| {
            Arc::new(
                Faulty::new(tehas_ports::fake::FakeSite::new(w))
                    .on(Op::Tickets(TicketsOp::SetTarget), fault)
                    .after(after),
            ) as _
        });
        pulls_of(&s, sites.person.clone().unwrap());
        s.app.keep_milestones(
            vec![managed(false)],
            BTreeMap::from([(FACTORY.to_owned(), sites)]),
        );
        let press = json!({"action": "pull", "epic": 40, "into": "next"});
        let (status, body) = milestones_press(&s, &cookie, press).await;
        assert_eq!(status, 502, "{fault:?}: {body}");
        for says in ["It is not known how much", "Look at the milestones"] {
            assert!(body.contains(says), "{fault:?}: {body}");
        }
        assert_eq!(world.wrote().len(), made, "{fault:?}");
        let ended = auth.person(Some(&cookie), net::now()).is_none();
        assert_eq!(ended, fault == Fault::SignedOut, "{fault:?}");
    }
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
        unread: Default::default(),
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
    let js = page_file("industry-chat-queue.model.js");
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
/// the interface, as Obeya's POST door's 413 does (#2189).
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
    let (s, _, cookie, _) = signed_server().await;
    for path in [
        "/api/acme-web/messages/..%2F..%2Fannex%2Fa",
        "/annex/obeya/../api/acme-web/messages",
        "/annex/obeya/./who",
        "/annex/obeya/%2e%2e/auth/x",
        "/annex/obeya/%2E%2E/auth/x",
        "/a%2fb",
        "/a%252fb",
        "/annex/obeya/who%25",
        "/.",
        "/..",
    ] {
        let (status, _, body) = raw(
            &s,
            "GET",
            path,
            &[
                ("cookie", &cookie),
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
            ],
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

// --- Ticket links go to the ticket's page in the shell (#2098, spec 2026-12-01-ui-layer.md)

#[tokio::test]
async fn signed_in_the_chat_and_milestones_link_tickets_into_the_shell() {
    let (s, _, cookie, jules) = signed_server().await;
    reads_of(&s, read_by(&jules));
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
    let js = page_file("milestones.js");
    assert!(js.contains("? tickets + n"), "{js}");
    assert!(
        js.contains(": \"https://github.com/\" + repo + \"/issues/\" + n"),
        "{js}"
    );
    let js = page_file("industry-chat-queue.model.js");
    assert!(js.contains("f.tickets ? f.tickets + n"));
    // Pull requests stay on GitHub.
    assert!(js.contains("\"https://github.com/\" + f.repo + \"/pull/\" + n"));
}

// --- The sign-in itself (I-P15b) ----------------------------------------------

/// The person's session token the credential port answers for the good
/// code.
const SIGNIN_TOKEN: &str = "gho_jules_signin_session";

/// The fake of the credential port for the sign-in's tests: it takes a
/// finished sign-in's code once, under the https back the port is given,
/// and answers the person's account, its id, and their token with its
/// true end. Never a web stub: nothing listens, no request rides, and a
/// code it was not given is refused before anything is answered.
#[derive(Clone, Default)]
pub(crate) struct CredPort {
    /// Each call the port took: the code, and the back it was traded
    /// under.
    asked: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    /// The login and the token of who signs in, where it is not jules.
    who: Option<(&'static str, &'static str)>,
}

impl CredPort {
    pub(crate) fn of(login: &'static str, token: &'static str) -> CredPort {
        CredPort {
            who: Some((login, token)),
            ..CredPort::default()
        }
    }

    fn asked(&self) -> Vec<(String, String)> {
        self.asked.lock().unwrap().clone()
    }
}

impl tehas_ports::Reports for CredPort {
    fn take_reports(&mut self) -> tehas_ports::Got<Vec<tehas_ports::Report>> {
        Err(tehas_ports::Outcome::Forbidden)
    }
}

impl tehas_ports::Credentials for CredPort {
    fn app(&mut self) -> tehas_ports::Got<tehas_ports::AppFacts> {
        Err(tehas_ports::Outcome::Forbidden)
    }
    fn is_group(&mut self, _name: &tehas_ports::Login) -> tehas_ports::Got<bool> {
        Err(tehas_ports::Outcome::Forbidden)
    }
    fn mint(&mut self, _scope: tehas_ports::Scope) -> tehas_ports::Got<tehas_ports::Minted> {
        Err(tehas_ports::Outcome::Forbidden)
    }
    fn signed_in(
        &mut self,
        code: &tehas_ports::SignInCode,
        back: &tehas_ports::WebLink,
    ) -> tehas_ports::Got<tehas_ports::SignedIn> {
        self.asked
            .lock()
            .unwrap()
            .push((code.as_str().to_owned(), back.as_str().to_owned()));
        if code.as_str() != "good" {
            // A code the port was never given: refused, as the host's
            // `signin/exchange` refuses it.
            return Err(tehas_ports::Outcome::Forbidden);
        }
        let (login, token) = self.who.unwrap_or(("jules", SIGNIN_TOKEN));
        let mut account = tehas_ports::Account::new(
            tehas_ports::Realm::CodeHost,
            tehas_ports::Login::new(login),
            tehas_ports::AccountKind::Person,
        );
        account.id = Some(tehas_ports::AccountId::new("7"));
        Ok(tehas_ports::SignedIn::new(
            account,
            tehas_ports::Token::new(
                tehas_ports::Secret::new(token),
                tehas_ports::At::new(4_000_000_000),
            ),
        ))
    }
    fn app_made(
        &mut self,
        _code: &tehas_ports::SetupCode,
    ) -> tehas_ports::Got<tehas_ports::AppMade> {
        Err(tehas_ports::Outcome::Forbidden)
    }
}

/// Opens that port again for each trade: one instance per call, as the
/// row's console socket is one connection per call.
pub(crate) struct CredOpener(pub(crate) CredPort);

impl workshop::web::CredentialOpener for CredOpener {
    fn open(&self) -> Result<Box<dyn tehas_ports::Credentials>, String> {
        Ok(Box::new(self.0.clone()))
    }

    fn home_row(&self) -> workshop::web::HomeRow {
        workshop::web::HomeRow::Takes
    }
}

/// `server` that signs in: the credential port answers the codes, and the
/// sign-in names the client id and that port.
async fn signin_server() -> (Server, Arc<Auth>, CredPort) {
    let s = server().await;
    let auth = Arc::new(
        Auth::new(Sites {
            origin: format!("http://{LANDING}"),
        })
        .with_factories([FACTORY.to_owned()]),
    );
    s.app.sign_in_with(Arc::clone(&auth));
    s.app.sign_in_via("client-id".into());
    let cred = CredPort::default();
    s.app.credential_via(Arc::new(CredOpener(cred.clone())));
    (s, auth, cred)
}

/// The button's link, the code traded once on the row's credential port,
/// and the session opened (I-P15b).
#[tokio::test]
async fn a_sign_in_trades_the_code_on_the_rows_credential_port_and_opens_the_session() {
    let (s, auth, cred) = signin_server().await;
    // The button: the vetted entry's link, the client id named, the
    // callback at the site's own address, which is the one the App has
    // registered and the one the browser comes back to, and a nonce cookie
    // for this browser alone.
    let (status, headers, _) = raw(&s, "GET", "/auth/signin?back=%2F", &[], None).await;
    assert_eq!(status, 303);
    let to = headers["location"].to_str().unwrap().to_owned();
    assert!(
        to.starts_with("https://github.com/login/oauth/authorize?"),
        "{to}"
    );
    assert!(to.contains("client_id=client-id"), "{to}");
    assert!(
        to.contains("redirect_uri=http%3A%2F%2Findustry.example.org%2Fauth%2Fcallback"),
        "{to}"
    );
    let state = to
        .split("state=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_owned();
    let nonce = headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    assert!(nonce.starts_with("industry_signin="), "{nonce}");
    // The answer, once, from the browser that began the flow.
    let (status, headers, _) = raw(
        &s,
        "GET",
        &format!("/auth/callback?code=good&state={state}"),
        &[("cookie", nonce.as_str())],
        None,
    )
    .await;
    assert_eq!(status, 303);
    let set = headers
        .get_all("set-cookie")
        .iter()
        .map(|c| c.to_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(set.contains("industry_session="), "{set}");
    // The port took one trade: the code, under the https spelling of the
    // callback the port is given. The token is its answer, never a
    // question: it appears in nothing handed to the port.
    assert_eq!(
        cred.asked(),
        vec![(
            "good".to_owned(),
            format!("https://{LANDING}/auth/callback")
        )]
    );
    // The session holds the person the port named, and their token.
    let id = set
        .split("industry_session=")
        .nth(1)
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let person = auth
        .person_at(
            LANDING,
            Some(&format!("industry_session={id}")),
            seconds_now(),
        )
        .expect("the session holds its person");
    assert_eq!(person.login, "jules");
    assert_eq!(person.account(), "7");
    assert_eq!(person.token(), SIGNIN_TOKEN);
    assert!(
        !person.ended(seconds_now()),
        "the end is the port's: the token's true end, not the workshop's guess"
    );
}

/// The credential port of [`CredPort`] behind a gate: a trade is held until
/// the gate opens, or ends in a panic where `breaks` says so.
struct GatedOpener {
    port: CredPort,
    held: Arc<std::sync::atomic::AtomicUsize>,
    open: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    breaks: Arc<std::sync::atomic::AtomicBool>,
}

impl workshop::web::CredentialOpener for GatedOpener {
    fn open(&self) -> Result<Box<dyn tehas_ports::Credentials>, String> {
        use std::sync::atomic::Ordering::SeqCst;
        self.held.fetch_add(1, SeqCst);
        let open = self.open.0.lock().unwrap();
        drop(self.open.1.wait_while(open, |open| !*open).unwrap());
        self.held.fetch_sub(1, SeqCst);
        assert!(!self.breaks.load(SeqCst), "the test's own panic");
        Ok(Box::new(self.port.clone()))
    }

    fn home_row(&self) -> workshop::web::HomeRow {
        workshop::web::HomeRow::Takes
    }
}

/// [`signin_server`] whose trades wait at a gate.
struct Gated {
    s: Server,
    held: Arc<std::sync::atomic::AtomicUsize>,
    open: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    breaks: Arc<std::sync::atomic::AtomicBool>,
}

impl Gated {
    async fn new() -> Gated {
        let s = server().await;
        let sites = Sites {
            origin: format!("http://{LANDING}"),
        };
        s.app.sign_in_with(Arc::new(
            Auth::new(sites).with_factories([FACTORY.to_owned()]),
        ));
        s.app.sign_in_via("client-id".into());
        let opener = GatedOpener {
            port: CredPort::default(),
            held: Arc::default(),
            open: Arc::default(),
            breaks: Arc::default(),
        };
        let (held, open) = (Arc::clone(&opener.held), Arc::clone(&opener.open));
        let breaks = Arc::clone(&opener.breaks);
        s.app.credential_via(Arc::new(opener));
        Gated {
            s,
            held,
            open,
            breaks,
        }
    }

    fn gate(&self, open: bool) {
        *self.open.0.lock().unwrap() = open;
        self.open.1.notify_all();
    }

    fn held(&self) -> usize {
        self.held.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// A sign-in started: the path GitHub sends the browser back to, and its
    /// cookie.
    async fn start(&self) -> (String, String) {
        let (status, headers, _) = raw(&self.s, "GET", "/auth/signin?back=%2F", &[], None).await;
        assert_eq!(status, 303);
        let to = headers["location"].to_str().unwrap();
        let state = to.split("state=").nth(1).unwrap().split('&').next();
        let set = headers["set-cookie"].to_str().unwrap();
        (
            format!("/auth/callback?code=good&state={}", state.unwrap()),
            set.split(';').next().unwrap().to_owned(),
        )
    }

    /// The browser comes back and is gone before its answer.
    async fn leaves(&self) {
        use tokio::io::AsyncWriteExt as _;
        let (path, cookie) = self.start().await;
        let mut stream = TcpStream::connect(self.s.addr).await.unwrap();
        let ask = format!("GET {path} HTTP/1.1\r\nhost: {LANDING}\r\ncookie: {cookie}\r\n\r\n");
        stream.write_all(ask.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(2)).await;
    }

    /// Until `many` trades wait at the gate.
    async fn waits_for(&self, many: usize) {
        for _ in 0..500 {
            if self.held() == many {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{} trades wait, not {many}", self.held());
    }

    async fn comes_back(&self, path: &str, cookie: &str) -> (u16, String) {
        let (status, _, body) = raw(&self.s, "GET", path, &[("cookie", cookie)], None).await;
        (status, body)
    }
}

/// The gate opens when a law ends in a panic too: a thread that waits would
/// hold the test's runtime open for ever.
impl Drop for Gated {
    fn drop(&mut self) {
        self.gate(true);
    }
}

/// Whether the pool that the passes to the code host run on takes one more.
async fn a_pass_runs() -> bool {
    let pass = tokio::task::spawn_blocking(|| ());
    tokio::time::timeout(Duration::from_secs(2), pass)
        .await
        .is_ok()
}

/// The browsers are gone, so no connection counts their trades.
#[tokio::test]
async fn the_rest_of_the_workshop_answers_while_many_sign_ins_wait() {
    let g = Gated::new().await;
    for _ in 0..600 {
        g.leaves().await;
    }
    assert!(a_pass_runs().await, "{} trades wait", g.held());
    assert_eq!(g.held(), workshop_auth::TRADES_MAX);
    let (status, _, _) = raw(&g.s, "GET", "/health", &[], None).await;
    assert_eq!(status, 200);
}

/// Every place taken, a sign-in is refused at once in the words the page
/// has, and the same page asked again finishes it once a place is free.
#[tokio::test]
async fn a_sign_in_past_the_places_is_refused_at_once_and_served_when_one_is_free() {
    let g = Gated::new().await;
    for _ in 0..workshop_auth::TRADES_MAX {
        g.leaves().await;
    }
    g.waits_for(workshop_auth::TRADES_MAX).await;
    let (path, cookie) = g.start().await;
    let asked = tokio::time::timeout(Duration::from_secs(2), g.comes_back(&path, &cookie));
    let (status, body) = asked.await.expect("no wait for a place");
    assert_eq!(status, 400, "{body}");
    assert!(
        body.contains("The sign-in did not finish. Try again."),
        "{body}"
    );
    g.gate(true);
    g.waits_for(0).await;
    // The last thread may still hold its place for a moment.
    let mut last = g.comes_back(&path, &cookie).await;
    for _ in 0..100 {
        if last.0 == 303 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        last = g.comes_back(&path, &cookie).await;
    }
    assert_eq!(last.0, 303, "{}", last.1);
}

/// More sign-ins than there are places, one after another, for each end a
/// trade has.
#[tokio::test]
async fn a_place_comes_back_however_the_trade_ends() {
    use std::sync::atomic::Ordering::SeqCst;
    let g = Gated::new().await;
    g.gate(true);
    let more = 2 * workshop_auth::TRADES_MAX;
    for (end, panics, code, want) in [
        ("served", false, "good", 303),
        ("refused", false, "bad", 400),
        ("a panic", true, "good", 400),
        ("no code", false, "", 400),
    ] {
        g.breaks.store(panics, SeqCst);
        for _ in 0..more {
            let (path, cookie) = g.start().await;
            let path = path.replace("code=good", &format!("code={code}"));
            assert_eq!(g.comes_back(&path, &cookie).await.0, want, "{end}");
        }
        g.breaks.store(false, SeqCst);
        let (path, cookie) = g.start().await;
        assert_eq!(g.comes_back(&path, &cookie).await.0, 303, "after {end}");
    }
}

/// The header the host's proxy names a request's address in.
const CALLER: &str = settings::bridge::CALLER_HEADER;
/// The header of the proxy's word, and the word of these tests.
const CALLER_WORD: &str = settings::bridge::CALLER_WORD;
const WORD: &str = "5ecre7";
/// Two people's addresses.
const ONE: &str = "203.0.113.7";
const TWO: &str = "203.0.113.8";
const TRADES_EACH: usize = workshop_auth::TRADES_EACH;
const TRADES_MAX: usize = workshop_auth::TRADES_MAX;

impl Gated {
    /// The workshop behind a proxy at the address these requests come from.
    async fn behind_a_proxy() -> Gated {
        let g = Gated::new().await;
        let word = redact::Secret::new(WORD);
        g.s.app.behind(std::net::Ipv4Addr::LOCALHOST, word);
        g
    }

    /// A browser comes back on a connection from the address `peer`, its
    /// request holding the proxy's word and `named` lines of [`CALLER`]: the
    /// answer's status, or None when its trade waits at the gate.
    async fn returns(&self, peer: &str, named: &[&[u8]]) -> Option<u16> {
        self.returns_with(&[WORD], peer, named).await
    }

    /// The same with these lines of [`CALLER_WORD`].
    async fn returns_with(&self, words: &[&str], peer: &str, named: &[&[u8]]) -> Option<u16> {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let (path, cookie) = self.start().await;
        let held = self.held();
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind(format!("{peer}:0").parse().unwrap()).unwrap();
        let mut stream = socket.connect(self.s.addr).await.unwrap();
        let mut ask =
            format!("GET {path} HTTP/1.1\r\nhost: {LANDING}\r\ncookie: {cookie}\r\n").into_bytes();
        for value in named {
            ask.extend_from_slice(format!("{CALLER}: ").as_bytes());
            ask.extend_from_slice(value);
            ask.extend_from_slice(b"\r\n");
        }
        for word in words {
            ask.extend_from_slice(format!("{CALLER_WORD}: {word}\r\n").as_bytes());
        }
        ask.extend_from_slice(b"\r\n");
        stream.write_all(&ask).await.unwrap();
        let mut head = [0; 12];
        tokio::select! {
            read = stream.read_exact(&mut head) => {
                read.unwrap();
                Some(std::str::from_utf8(&head[9..]).unwrap().parse().unwrap())
            }
            () = self.waits_for(held + 1) => None,
        }
    }

    /// How many of ten such sign-ins get a place.
    async fn places(&self, peer: &str, named: &[&[u8]]) -> usize {
        let mut places = 0;
        for _ in 0..10 {
            match self.returns(peer, named).await {
                None => places += 1,
                status => assert_eq!(status, Some(400)),
            }
        }
        places
    }
}

/// The share of one address is taken: its next sign-in is refused at once in
/// the page's own words and finishes later, and another address is served.
#[tokio::test]
async fn an_address_has_its_share_of_the_sign_ins_under_way() {
    let g = Gated::behind_a_proxy().await;
    assert_eq!(g.places("127.0.0.1", &[ONE.as_bytes()]).await, TRADES_EACH);
    let (path, cookie) = g.start().await;
    let cookie = ("cookie", cookie.as_str());
    let named = [cookie, (CALLER, ONE), (CALLER_WORD, WORD)];
    let asked = raw(&g.s, "GET", &path, &named, None);
    let asked = tokio::time::timeout(Duration::from_secs(2), asked).await;
    let (status, _, body) = asked.expect("no wait for a place");
    assert_eq!(status, 400, "{body}");
    assert!(
        body.contains("The sign-in did not finish. Try again."),
        "{body}"
    );
    assert_eq!(g.returns("127.0.0.1", &[TWO.as_bytes()]).await, None);
    g.gate(true);
    g.waits_for(0).await;
    // The last thread may still hold its place for a moment.
    let mut last = 0;
    for _ in 0..100 {
        last = raw(&g.s, "GET", &path, &named, None).await.0;
        if last == 303 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(last, 303);
}

/// A connection that is not the proxy's counts under its own address,
/// whatever address its request names.
#[tokio::test]
async fn a_caller_past_the_proxy_counts_under_its_own_address() {
    let g = Gated::behind_a_proxy().await;
    for n in 0..TRADES_EACH {
        let named = format!("203.0.113.{n}");
        let got = g.returns("127.0.0.2", &[named.as_bytes()]).await;
        assert_eq!(got, None, "{n}");
    }
    for named in [ONE, "127.0.0.1", "127.0.0.2"] {
        let got = g.returns("127.0.0.2", &[named.as_bytes()]).await;
        assert_eq!(got, Some(400), "{named}");
    }
    assert_eq!(g.returns("127.0.0.2", &[]).await, Some(400));
    assert_eq!(g.returns("127.0.0.1", &[ONE.as_bytes()]).await, None);
}

/// The proxy's header is one value that is one address. Any other counts
/// under the proxy's own address, all of them together.
#[tokio::test]
async fn a_header_that_is_not_one_address_counts_under_the_connection() {
    let g = Gated::behind_a_proxy().await;
    let both = [ONE.as_bytes(), TWO.as_bytes()];
    assert_eq!(g.places("127.0.0.1", &both).await, TRADES_EACH);
    for named in [
        "",
        "someone",
        "203.0.113.7, 203.0.113.8",
        "203.0.113.7:80",
        "[2001:db8::7]",
        "fe80::1%eth0",
    ] {
        let got = g.returns("127.0.0.1", &[named.as_bytes()]).await;
        assert_eq!(got, Some(400), "{named}");
    }
    assert_eq!(g.returns("127.0.0.1", &[b"\xff"]).await, Some(400));
    assert_eq!(g.returns("127.0.0.1", &[ONE.as_bytes()]).await, None);
}

/// Without the proxy's word, given once, a connection from its address is
/// not the proxy's. All of them count together as one address, whomever each
/// names, and take nobody's share.
#[tokio::test]
async fn connections_without_the_proxys_word_count_as_one_address() {
    let g = Gated::behind_a_proxy().await;
    let words: [&[&str]; 7] = [
        &[],
        &["5ecre8"],
        &["5ecre"],
        &[WORD, WORD],
        &["5ecre8", WORD],
        &["5ecre7, 5ecre7"],
        &[""],
    ];
    let mut places = 0;
    for words in words {
        let got = g.returns_with(words, "127.0.0.1", &[ONE.as_bytes()]).await;
        places += usize::from(got.is_none());
    }
    assert_eq!(places, TRADES_EACH);
    assert_eq!(g.returns_with(&[], "127.0.0.1", &[]).await, Some(400));
    assert_eq!(g.places("127.0.0.1", &[ONE.as_bytes()]).await, TRADES_EACH);
}

/// A workshop that was given no word, as between the two halves of an
/// upgrade, tells nobody apart, whatever its proxy sends. So it is with a
/// proxy before Caddy on the same host, which makes Caddy name itself.
/// Everyone then has one address, and the common bound alone holds them.
#[tokio::test]
async fn people_the_proxy_does_not_tell_apart_have_every_place() {
    let g = Gated::new().await;
    assert_eq!(g.returns_with(&[], "127.0.0.1", &[]).await, None);
    assert_eq!(
        g.places("127.0.0.1", &[ONE.as_bytes()]).await,
        TRADES_MAX - 1
    );
    let g = Gated::behind_a_proxy().await;
    assert_eq!(g.places("127.0.0.1", &[b"127.0.0.1"]).await, TRADES_MAX);
}

/// The table of begun sign-ins counts by address over HTTP too: those of
/// the sign-in's page and those a page of the chat asks for.
#[tokio::test]
async fn a_begun_sign_in_stays_while_another_address_begins_many() {
    let g = Gated::behind_a_proxy().await;
    g.gate(true);
    let begin = async |host: &str, path: &str, who: &str| {
        let headers = [("host", host), (CALLER, who), (CALLER_WORD, WORD)];
        let (status, headers, _) = raw(&g.s, "GET", path, &headers, None).await;
        assert_eq!(status, 303);
        let to = headers["location"].to_str().unwrap();
        let state = to.split("state=").nth(1).unwrap();
        let state = state.split('&').next().unwrap().to_owned();
        let set = headers["set-cookie"].to_str().unwrap();
        (state, set.split(';').next().unwrap().to_owned())
    };
    for (host, path) in [(LANDING, "/auth/signin?back=%2F"), (CHAT, "/")] {
        let (state, cookie) = begin(LANDING, "/auth/signin?back=%2F", ONE).await;
        // The table counts whole seconds: the first is the older.
        tokio::time::sleep(Duration::from_millis(1100)).await;
        for _ in 0..workshop_auth::STATES_MAX {
            begin(host, path, TWO).await;
        }
        let back = format!("/auth/callback?code=good&state={state}");
        let headers = [("host", LANDING), ("cookie", &cookie)];
        assert_eq!(
            raw(&g.s, "GET", &back, &headers, None).await.0,
            303,
            "{host}"
        );
    }
}

/// The trade has a thread of its own: with the pool of the passes full, a
/// sign-in is served.
#[tokio::test]
async fn a_sign_in_is_served_while_the_passes_wait() {
    let g = Gated::new().await;
    g.gate(true);
    let (path, cookie) = g.start().await;
    let (free, wait) = std::sync::mpsc::channel::<()>();
    let wait = Arc::new(std::sync::Mutex::new(wait));
    for _ in 0..600 {
        let wait = Arc::clone(&wait);
        tokio::task::spawn_blocking(move || {
            let _ = wait.lock().unwrap().recv();
        });
    }
    assert!(!a_pass_runs().await, "the pool is full");
    let asked = tokio::time::timeout(Duration::from_secs(5), g.comes_back(&path, &cookie)).await;
    drop(free);
    assert_eq!(asked.expect("the sign-in is served").0, 303);
}

/// A code the port refuses answers the plain sentence, in our words, and
/// opens no session.
#[tokio::test]
async fn a_sign_in_that_cannot_finish_says_why_in_our_words() {
    let (s, _auth, cred) = signin_server().await;
    let (status, headers, _) = raw(&s, "GET", "/auth/signin?back=%2F", &[], None).await;
    assert_eq!(status, 303);
    let to = headers["location"].to_str().unwrap().to_owned();
    let state = to
        .split("state=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_owned();
    let nonce = headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let (status, headers, body) = raw(
        &s,
        "GET",
        &format!("/auth/callback?code=bad&state={state}"),
        &[("cookie", nonce.as_str())],
        None,
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("The sign-in did not finish"), "{body}");
    assert!(headers.get("set-cookie").is_none(), "{headers:?}");
    // The port took the trade and refused it: one call, the code it was
    // given, and no session opened of it.
    assert_eq!(
        cred.asked(),
        vec![("bad".to_owned(), format!("https://{LANDING}/auth/callback"))]
    );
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
    assert!(page.contains("An annex keeps the room."), "{page}");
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
    let (s, _, cookie, jules) = signed_server().await;
    reads_of(&s, read_by(&jules));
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
    let jules = Person::new("jules".into(), "gho_secret".into());
    reads_of(&s, read_by(&jules));
    let id = auth.session_for(jules, seconds_now()).unwrap();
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

/// The web server serves within the limits of `net::serve`: a head has its
/// time, on the first request and on a later one of a connection that
/// somebody signed in keeps open, and the chat's stream has none.
#[tokio::test(start_paused = true)]
async fn the_web_server_serves_within_its_limits() {
    use net::{HEAD_TIME, IDLE_TIME};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (s, _, cookie, jules) = signed_server().await;
    in_public(&s, &jules).await;
    let soon = Duration::from_secs(3);
    let mut stream = TcpStream::connect(s.addr).await.unwrap();
    let ask = format!(
        "GET /api/{FACTORY}/events?viewer=v HTTP/1.1\r\nhost: {CHAT}\r\ncookie: {cookie}\r\n\r\n"
    );
    stream.write_all(ask.as_bytes()).await.unwrap();
    let mut buf = [0; 4096];
    let n = stream.read(&mut buf).await.unwrap();
    let head = String::from_utf8_lossy(&buf[..n]).into_owned();
    assert!(head.contains("text/event-stream"), "{head}");
    let one = format!("GET /health HTTP/1.1\r\nhost: {LANDING}\r\ncookie: {cookie}\r\n\r\n");
    for (before, time) in [("", HEAD_TIME), (&*one, IDLE_TIME)] {
        let mut c = TcpStream::connect(s.addr).await.unwrap();
        c.write_all(before.as_bytes()).await.unwrap();
        c.write_all(b"GET / HTTP/1.1\r\n").await.unwrap();
        let mut got = Vec::new();
        let end = tokio::time::timeout(time + soon, c.read_to_end(&mut got)).await;
        assert!(end.is_ok(), "open past its time");
        assert_eq!(got.is_empty(), before.is_empty());
    }
    // The stream is older than each time by now, and still open.
    tokio::time::sleep(10 * IDLE_TIME).await;
    loop {
        match tokio::time::timeout(soon, stream.read(&mut buf)).await {
            Err(_) => break,
            Ok(n) => assert!(n.unwrap() > 0, "the stream was ended"),
        }
    }
}

/// A stream that `path` of `host` answers, asked with `cookie`: the
/// connection and the start of the answer.
async fn stream(s: &Server, host: &str, path: &str, cookie: &str) -> (TcpStream, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut c = TcpStream::connect(s.addr).await.unwrap();
    let ask = format!("GET {path} HTTP/1.1\r\nhost: {host}\r\ncookie: {cookie}\r\n\r\n");
    c.write_all(ask.as_bytes()).await.unwrap();
    let mut buf = [0; 1024];
    let n = c.read(&mut buf).await.unwrap();
    (c, String::from_utf8_lossy(&buf[..n]).into_owned())
}

const OK: &str = "HTTP/1.1 200 OK\r\n";

/// Streams of callers with no session have a number of their own. With as
/// many asked for as the web server takes connections, the pages, the
/// sign-in and the health go on, and somebody signed in has a stream.
#[tokio::test]
async fn streams_with_no_session_leave_the_others_their_places() {
    testing::needs_files(2048);
    let (s, auth, cookie, jules) = signed_server().await;
    in_public(&s, &jules).await;
    s.app.sign_in_via("client-id".into());
    let live = format!("/factory/{FACTORY}/live");
    let events = format!("/api/{FACTORY}/events?viewer=v");
    let mut held = Vec::new();
    let mut past = String::new();
    for _ in 0..net::WORKSHOP_MOST {
        let (c, got) = stream(&s, LANDING, &live, "").await;
        if got.starts_with(OK) {
            held.push(c);
        } else {
            past = got;
        }
    }
    assert_eq!(held.len(), 64, "{past}");
    assert!(past.starts_with("HTTP/1.1 503 "), "{past}");
    assert!(past.contains("\r\nretry-after: 5\r\n"), "{past}");
    // The page opens, and what it reads again every half minute.
    let page = format!("/factory/{FACTORY}");
    let usage = format!("/factory/{FACTORY}/usage.json");
    for (path, status) in [
        ("/health", 200),
        ("/", 200),
        ("/auth/signin", 303),
        (&page, 200),
        (&usage, 200),
    ] {
        assert_eq!(raw(&s, "GET", path, &[], None).await.0, status, "{path}");
    }
    // A session that is made up or over is none.
    let over = format!("industry_session={}", auth.session_for(jules, 0).unwrap());
    for none in ["industry_session=made-up", &over] {
        let got = stream(&s, LANDING, &live, none).await.1;
        assert!(got.starts_with("HTTP/1.1 503 "), "{got}");
    }
    // The chat's stream asks for a sign-in before it asks for a place.
    let got = stream(&s, CHAT, &events, "").await.1;
    assert!(got.starts_with("HTTP/1.1 401 "), "{got}");
    let mut signed_in = Vec::new();
    for (host, path) in [
        (LANDING, live.as_str()),
        (LANDING, "/live"),
        (CHAT, &events),
    ] {
        let (c, got) = stream(&s, host, path, &cookie).await;
        assert!(got.starts_with(OK), "{path}: {got}");
        signed_in.push(c);
    }
    // Each stream that ends gives its place back.
    drop(held);
    let mut again = Vec::new();
    for _ in 0..1000 {
        let (c, got) = stream(&s, LANDING, &live, "").await;
        if got.starts_with(OK) {
            again.push(c);
        } else {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        if again.len() == 64 {
            return;
        }
    }
    panic!("only {} places came back", again.len());
}

/// The streams of one account have a number of their own, however many browsers
/// it is signed in with. With as many asked for as the web server takes
/// connections, the sign-in and the pages answer the others, and each of them
/// has streams.
#[tokio::test]
async fn the_streams_of_one_account_leave_the_others_their_places() {
    testing::needs_files(2048);
    let (s, auth, _, jules) = signed_server().await;
    let person = |login: &str, account: &str| {
        Person::signed_in(login.into(), account.into(), "made-up".into(), i64::MAX)
    };
    // Two browsers of one account, whose login was changed between the two, and
    // another account.
    let people = [
        person("person-1", "101"),
        person("person-one", "101"),
        person("person-2", "102"),
    ];
    // The code host knows them all, so none of their sign-ins ends.
    let mut world = tehas_ports::fake::World::new();
    for p in &people {
        let (kind, may) = (
            tehas_ports::AccountKind::Person,
            tehas_ports::Standing::Read,
        );
        world = world
            .with_account(&p.login, kind, may)
            .person(p.key(), &p.login);
    }
    in_world(&s, &jules, world, Some(&["jules"])).await;
    s.app.sign_in_via("client-id".into());
    let [one, again, other] = people.map(|p| {
        let id = auth.open_session(p, net::now()).unwrap();
        format!("industry_session={id}")
    });
    let browsers = [one, again];
    let live = format!("/factory/{FACTORY}/live");
    let paths = ["/live", &live];
    let (mut held, mut past) = (Vec::new(), String::new());
    for n in 0..net::WORKSHOP_MOST {
        let (c, got) = stream(&s, LANDING, paths[n % 2], &browsers[n / 2 % 2]).await;
        match got.starts_with(OK) {
            true => held.push(c),
            false => past = got,
        }
    }
    let got = stream(&s, LANDING, "/auth/signin", "").await.1;
    assert!(
        got.starts_with("HTTP/1.1 303 "),
        "one account has {} streams open, and the sign-in answers: {got}",
        held.len()
    );
    assert_eq!(held.len(), 24, "{past}");
    assert!(past.starts_with("HTTP/1.1 503 "), "{past}");
    assert!(past.contains("\r\nretry-after: 5\r\n"), "{past}");
    for path in paths {
        let (c, got) = stream(&s, LANDING, path, &other).await;
        assert!(got.starts_with(OK), "{path}: {got}");
        held.push(c);
    }
}

/// Where the web server may open 1024 files, as one started by hand, it takes 256
/// connections and one account has 16 streams of them.
#[tokio::test]
async fn a_server_with_fewer_descriptors_has_smaller_shares_of_streams() {
    let me = "web::a_server_with_fewer_descriptors_has_smaller_shares_of_streams";
    if !testing::again_with_files(1024, me) {
        return;
    }
    let (s, _, mina, _) = signed_server().await;
    let mut held = Vec::new();
    for n in 0..16 {
        let (c, got) = stream(&s, LANDING, "/live", &mina).await;
        assert!(got.starts_with(OK), "{n}: {got}");
        held.push(c);
    }
    let got = stream(&s, LANDING, "/live", &mina).await.1;
    assert!(got.starts_with("HTTP/1.1 503 "), "{got}");
}

/// A script of the pages, about as large as their files get.
fn script() -> (&'static str, Vec<u8>) {
    let at = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vendor/tehas/host/fun/kit/vendor/solid.js"
    );
    (workshop::SOLID_JS, std::fs::read(at).unwrap())
}

/// More callers than there are places ask for a file and read nothing. Each
/// answer is written whole and its connection ended, so the health answers
/// throughout.
#[tokio::test]
async fn answers_nobody_reads_hold_no_place() {
    let (s, _, _, _) = signed_server().await;
    let mut unread = Vec::new();
    for n in 0..net::WORKSHOP_MOST + 16 {
        // A made-up cookie is no session.
        let (c, got) = stream(&s, LANDING, script().0, "industry_session=made-up").await;
        assert!(got.starts_with(OK), "{n}: {got}");
        unread.push(c);
        if n % 20 == 0 || n >= net::WORKSHOP_MOST {
            assert_eq!(raw(&s, "GET", "/health", &[], None).await.0, 200, "{n}");
        }
    }
}

/// A slow reader has the whole file after the connection was ended.
#[tokio::test]
async fn a_slow_reader_with_no_session_has_the_whole_file() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (s, _, _, _) = signed_server().await;
    let (path, want) = script();
    let mut c = TcpStream::connect(s.addr).await.unwrap();
    let ask = format!("GET {path} HTTP/1.1\r\nhost: {LANDING}\r\n\r\n");
    c.write_all(ask.as_bytes()).await.unwrap();
    let (mut got, mut buf) = (Vec::new(), [0; 4096]);
    loop {
        tokio::time::sleep(Duration::from_millis(20)).await;
        match c.read(&mut buf).await.expect("a plain end") {
            0 => break,
            n => got.extend(&buf[..n]),
        }
    }
    let head = got.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    let said = String::from_utf8_lossy(&got[..head]).to_lowercase();
    assert!(said.contains("\r\nconnection: close\r\n"), "{said}");
    assert!(got[head..] == want, "{} bytes", got.len() - head);
}

/// Somebody signed in keeps the connection for the next request.
#[tokio::test]
async fn the_connections_of_a_session_are_kept() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (s, _, cookie, _) = signed_server().await;
    let (host, path) = (LANDING, "/health");
    let (mut c, first) = stream(&s, host, path, &cookie).await;
    let ask = format!("GET {path} HTTP/1.1\r\nhost: {host}\r\ncookie: {cookie}\r\n\r\n");
    c.write_all(ask.as_bytes()).await.unwrap();
    let mut buf = [0; 4096];
    let n = c.read(&mut buf).await.unwrap();
    for got in [first, String::from_utf8_lossy(&buf[..n]).into_owned()] {
        assert!(got.starts_with(OK), "{path}: {got}");
        assert!(!got.contains("connection: close"), "{path}: {got}");
    }
}

// --- What a sign-out and a cookie cover ----------------------------------------

/// The factory's host site.
const HOST_SITE: &str = "acme-web-host.example.org";

/// [`signin_server`] on `scheme`, with the host sites on.
async fn sites_server(scheme: &str) -> (Server, Arc<Auth>) {
    let s = server().await;
    let sites = Sites {
        origin: format!("{scheme}://{LANDING}"),
    };
    let auth = Arc::new(
        Auth::new(sites)
            .with_factories([FACTORY.to_owned()])
            .with_host_sites(true),
    );
    s.app.sign_in_with(Arc::clone(&auth));
    s.app.sign_in_via("client-id".into());
    s.app
        .credential_via(Arc::new(CredOpener(CredPort::default())));
    (s, auth)
}

/// An answer as a browser meets it: its status, where it leads, the
/// cookies it sets as `name=value`, and its body.
struct Met {
    status: u16,
    location: String,
    set: Vec<String>,
    body: String,
}

/// A request to `host` with the `Cookie` header's bytes as they are, and
/// the site's own origin on a POST.
async fn meet(s: &Server, method: &str, host: &str, path: &str, cookie: &[u8]) -> Met {
    let stream = TcpStream::connect(s.addr).await.unwrap();
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(conn);
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", host);
    if !cookie.is_empty() {
        let bytes = hyper::header::HeaderValue::from_bytes(cookie).unwrap();
        req = req.header("cookie", bytes);
    }
    if method == "POST" {
        // The site is on https where its cookies carry the prefix.
        let https = cookie.windows(7).any(|w| w == b"__Host-");
        let scheme = if https { "https" } else { "http" };
        req = req.header("origin", format!("{scheme}://{host}"));
    }
    let resp = tx
        .send_request(req.body(Full::new(Bytes::new())).unwrap())
        .await
        .unwrap();
    let text = |name: &str| -> Vec<String> {
        resp.headers()
            .get_all(name)
            .iter()
            .map(|v| v.to_str().unwrap().to_owned())
            .collect()
    };
    let location = text("location").concat();
    let set = text("set-cookie")
        .iter()
        .map(|c| c.split(';').next().unwrap().to_owned())
        .collect();
    let status = resp.status().as_u16();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    Met {
        status,
        location,
        set,
        body: String::from_utf8_lossy(&body).into_owned(),
    }
}

/// The path and query of a link to one of the sites.
fn path_in(link: &str) -> &str {
    let rest = link.split_once("://").unwrap().1;
    &rest[rest.find('/').unwrap()..]
}

/// A sign-in on the landing site in a browser that holds `held`: what the
/// callback answered.
async fn signs_in(s: &Server, held: &str) -> Met {
    let began = meet(s, "GET", LANDING, "/auth/signin?back=%2F", held.as_bytes()).await;
    assert_eq!(began.status, 303, "{}", began.body);
    let state = began.location.split("state=").nth(1).unwrap();
    let state = state.split('&').next().unwrap();
    let cookie = format!("{held}; {}", began.set[0]);
    let path = format!("/auth/callback?code=good&state={state}");
    let done = meet(s, "GET", LANDING, &path, cookie.as_bytes()).await;
    assert_eq!(done.status, 303, "{}", done.body);
    done
}

/// The chat's page asked for by the browser signed in with `landing`, up
/// to the take: its path with the code, and the nonce's cookie.
async fn handed(s: &Server, landing: &str) -> (String, String) {
    let asked = meet(s, "GET", CHAT, "/", b"").await;
    assert_eq!(asked.status, 303, "{}", asked.body);
    let path = path_in(&asked.location);
    let passed = meet(s, "GET", LANDING, path, landing.as_bytes()).await;
    assert_eq!(passed.status, 303, "{}", passed.body);
    (path_in(&passed.location).to_owned(), asked.set[0].clone())
}

/// The chat's cookie of the browser signed in with `landing`.
async fn chat_cookie(s: &Server, landing: &str) -> String {
    let (path, nonce) = handed(s, landing).await;
    let took = meet(s, "GET", CHAT, &path, nonce.as_bytes()).await;
    assert_eq!(took.status, 303, "{}", took.body);
    took.set[0].clone()
}

/// What the chat answers the holder of `cookie`: 200 signed in, 401 not.
async fn chat_status(s: &Server, cookie: &str) -> u16 {
    meet(s, "GET", CHAT, "/api/factories", cookie.as_bytes())
        .await
        .status
}

/// A page on its way to the chat when its person signs out opens nothing.
#[tokio::test]
async fn a_sign_out_ends_the_hand_offs_under_way() {
    let (s, _auth) = sites_server("http").await;
    let landing = signs_in(&s, "a=1").await.set[0].clone();
    let (path, nonce) = handed(&s, &landing).await;
    let out = meet(&s, "POST", LANDING, "/auth/signout", landing.as_bytes()).await;
    assert_eq!(out.status, 303, "{}", out.body);
    let took = meet(&s, "GET", CHAT, &path, nonce.as_bytes()).await;
    assert_eq!(took.status, 400, "sets {} cookies", took.set.len());
}

/// The same where the code host no longer takes the token: in every browser
/// the person is signed in with.
#[tokio::test]
async fn a_refused_token_ends_its_persons_hand_offs_under_way() {
    let (s, auth) = sites_server("http").await;
    let mut ways = Vec::new();
    let mut jules = None;
    for _ in 0..2 {
        let landing = signs_in(&s, "a=1").await.set[0].clone();
        ways.push(handed(&s, &landing).await);
        jules = auth.person(Some(&landing), seconds_now());
    }
    auth.end_sign_in(&jules.unwrap(), seconds_now());
    for (path, nonce) in ways {
        let took = meet(&s, "GET", CHAT, &path, nonce.as_bytes()).await;
        assert_eq!(took.status, 400, "sets {} cookies", took.set.len());
    }
}

/// A browser that signs in again has one sign-in, the later: the sign-out
/// then ends each site's session, the chat's from before among them.
#[tokio::test]
async fn a_sign_out_covers_each_sign_in_of_its_browser() {
    let (s, _auth) = sites_server("http").await;
    let first = signs_in(&s, "a=1").await.set[0].clone();
    let chat = chat_cookie(&s, &first).await;
    assert_eq!(chat_status(&s, &chat).await, 200);
    let second = signs_in(&s, &first).await.set[0].clone();
    assert_ne!(first, second);
    let out = meet(&s, "POST", LANDING, "/auth/signout", second.as_bytes()).await;
    assert_eq!(out.status, 303, "{}", out.body);
    assert_eq!(chat_status(&s, &second).await, 401);
    assert_eq!(chat_status(&s, &chat).await, 401, "the chat's session");
    assert_eq!(chat_status(&s, &first).await, 401, "the first session");
}

/// A frame session of `person`, as Obeya's page takes one.
fn framed(auth: &Auth, person: &Person) -> String {
    let at = seconds_now();
    let code = auth.frame_code(Seat::Obeya, person, &challenge(VERIFIER), at);
    auth.frame_take(Seat::Obeya, &code.unwrap(), VERIFIER, at)
        .unwrap()
}

/// Another person's sign-in in a browser ends the one before, its frames
/// too. The same person's again leaves their frames open.
#[tokio::test]
async fn a_browser_is_one_persons_at_a_time() {
    let (s, auth) = sites_server("http").await;
    let mate = Person::new("teammate".into(), "gho_other".into());
    let landing = auth.session_for(mate.clone(), seconds_now()).unwrap();
    let landing = format!("industry_session={landing}");
    let chat = chat_cookie(&s, &landing).await;
    let theirs = framed(&auth, &mate);
    let first = signs_in(&s, &landing).await.set[0].clone();
    assert_eq!(chat_status(&s, &landing).await, 401);
    assert_eq!(chat_status(&s, &chat).await, 401, "the chat's session");
    let alive = |frame: &str| auth.frame_alive(Seat::Obeya, frame, seconds_now());
    assert!(!alive(&theirs), "the other person's frame");
    let jules = auth.person(Some(&first), seconds_now()).unwrap();
    let ours = framed(&auth, &jules);
    signs_in(&s, &first).await;
    assert!(alive(&ours), "the same person's frame");
}

/// The chat's cookie of an older sign-in, met when the chat takes a new
/// one: the older ends, also where the landing site's cookie was gone.
#[tokio::test]
async fn a_hand_off_ends_the_older_sign_in_its_site_held() {
    let (s, _auth) = sites_server("http").await;
    let first = signs_in(&s, "a=1").await.set[0].clone();
    let old = chat_cookie(&s, &first).await;
    let second = signs_in(&s, "a=1").await.set[0].clone();
    let (path, nonce) = handed(&s, &second).await;
    let both = format!("{old}; {nonce}");
    let took = meet(&s, "GET", CHAT, &path, both.as_bytes()).await;
    assert_eq!(took.status, 303, "{}", took.body);
    assert_eq!(chat_status(&s, &old).await, 401, "the older");
    assert_eq!(
        chat_status(&s, &first).await,
        401,
        "and its landing session"
    );
    assert_eq!(chat_status(&s, &took.set[0]).await, 200, "the new one");
}

/// The guide says how many calls the workshop answers at once for all who come
/// through the proxy, and what the next one reads.
#[test]
fn the_guide_names_the_bound_of_everybody_behind_the_proxy() {
    let guide = concat!(env!("CARGO_MANIFEST_DIR"), "/../../deploy/README.md");
    let guide = std::fs::read_to_string(guide).unwrap();
    let guide = guide.split_whitespace().collect::<Vec<_>>().join(" ");
    let most = net::WORKSHOP_MOST;
    let says = format!("{most} calls at once are the limit for everybody together");
    assert!(guide.contains(&says), "{says}");
    assert!(guide.contains(&format!("reads 503 and `{}`", net::TOO_MANY)));
}

/// Our cookie is read beside one whose value is not plain ASCII, by the
/// pages and by the sign-out alike.
#[tokio::test]
async fn our_cookie_is_read_beside_one_in_another_script() {
    let (s, _auth) = sites_server("http").await;
    let ours = signs_in(&s, "a=1").await.set[0].clone();
    let both = format!("{ours}; a=\u{e9}");
    let out = meet(&s, "POST", LANDING, "/auth/signout", both.as_bytes()).await;
    assert_eq!(out.status, 303, "{}", out.body);
    assert_eq!(chat_status(&s, &ours).await, 401, "signed out");
    let ours = signs_in(&s, "a=1").await.set[0].clone();
    let both = format!("{ours}; a=\u{e9}");
    assert_eq!(chat_status(&s, &both).await, 200, "signed in");
}

/// A cookie's name is ours to the byte: only a space or a tab may stand
/// before it, never another blank.
#[tokio::test]
async fn a_name_after_another_blank_is_not_our_cookie() {
    let (s, auth) = sites_server("https").await;
    let jules = Person::new("jules".into(), "gho_secret".into());
    let id = auth.session_for(jules, seconds_now()).unwrap();
    let path = "/api/ticket/1";
    let ours = format!("__Host-industry_session={id}");
    let good = meet(&s, "GET", HOST_SITE, path, ours.as_bytes()).await;
    assert_eq!(good.status, 404, "past the sign-in: {}", good.body);
    for blank in ["\u{2000}", "\u{a0}", "\u{3000}", "\u{85}"] {
        let near = format!("a=1; {blank}{ours}");
        let met = meet(&s, "GET", HOST_SITE, path, near.as_bytes()).await;
        assert_eq!(met.status, 401, "{blank:?}: {}", met.body);
    }
}

/// On https the landing site goes by the cookie it set itself, by its full
/// name, wherever it stands in the header.
#[tokio::test]
async fn on_https_the_landing_site_goes_by_its_own_session_cookie() {
    let (s, auth) = sites_server("https").await;
    let other = Person::new("teammate".into(), "gho_other".into());
    let other = auth.session_for(other, seconds_now()).unwrap();
    let ours = signs_in(&s, "a=1").await.set[0].clone();
    let both = format!("industry_session={other}; {ours}");
    let page = meet(&s, "GET", LANDING, "/", both.as_bytes()).await;
    assert_eq!(page.status, 200);
    assert!(!page.body.contains("teammate"), "another's session");
    assert!(page.body.contains("jules"), "its own session");
}

/// And a sign-in is finished by the nonce's cookie of its full name.
#[tokio::test]
async fn on_https_a_sign_in_goes_by_its_own_nonce_cookie() {
    let (s, _auth) = sites_server("https").await;
    let began = meet(&s, "GET", LANDING, "/auth/signin?back=%2F", b"").await;
    let state = began.location.split("state=").nth(1).unwrap();
    let state = state.split('&').next().unwrap();
    let nonce = began.set[0].split_once('=').unwrap().1;
    let path = format!("/auth/callback?code=good&state={state}");
    let plain = format!("industry_signin={nonce}");
    let done = meet(&s, "GET", LANDING, &path, plain.as_bytes()).await;
    assert_eq!(done.status, 400, "sets {} cookies", done.set.len());
}

/// What a person reads whose message did not arrive in time.
const LATE: &str =
    "This did not arrive whole in time, and nothing was done with it. Send it again.";

/// A request whose body stops coming is given up, and its connection with
/// it: the body has a time as the head has.
#[tokio::test(start_paused = true)]
async fn a_body_that_stops_coming_is_given_up() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let s = server().await;
    let mut c = TcpStream::connect(s.addr).await.unwrap();
    let head = format!(
        "POST /api/{FACTORY}/messages HTTP/1.1\r\nhost: {CHAT}\r\n\
         authorization: Bearer {KEY}\r\ncontent-type: application/json\r\n\
         content-length: 100\r\n\r\n{{\"text\": "
    );
    c.write_all(head.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    let ten_minutes = Duration::from_secs(600);
    let end = tokio::time::timeout(ten_minutes, c.read_to_end(&mut got)).await;
    assert!(end.is_ok(), "held for ten minutes");
    let said = String::from_utf8_lossy(&got);
    assert!(said.starts_with("HTTP/1.1 400 "), "{said}");
    assert!(said.contains(LATE), "{said}");
}

/// The same for a person who is signed in: nothing of the press is done, and
/// the connection closes, so what came of the body is no request of its own.
#[tokio::test]
async fn a_late_body_closes_its_connection_and_does_nothing() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (s, auth) = sites_server("http").await;
    let landing = signs_in(&s, "a=1").await.set[0].clone();
    let cookie = chat_cookie(&s, &landing).await;
    let jules = auth.person(Some(&landing), net::now()).unwrap();
    let world = tehas_ports::fake::World::new().person(jules.key(), "jules");
    let site: Arc<dyn tehas_ports::Site> = Arc::new(tehas_ports::fake::FakeSite::new(&world));
    s.app.set_known(workshop_sync::Known {
        factories: [FACTORY.to_string()].into(),
        repos: BTreeMap::from([(FACTORY.to_string(), "acme/acme-web".to_string())]),
        endpoints: Vec::new(),
    });
    s.app.keep_tickets(
        vec![workshop_sync::ticket_chat::Setup {
            factory: FACTORY.into(),
            repo: "acme/acme-web".into(),
            tickets: settings::Tickets::Managed,
            markers: ["jules".to_owned()].into(),
            machine: Default::default(),
        }],
        BTreeMap::from([(FACTORY.to_owned(), site)]),
    );
    let press = |length: usize| {
        format!(
            "POST /api/{FACTORY}/say HTTP/1.1\r\nhost: {CHAT}\r\n\
             origin: http://{CHAT}\r\ncookie: {cookie}\r\nx-viewer: wa\r\n\
             content-type: application/json\r\ncontent-length: {length}\r\n\r\n"
        )
    };
    let whole = r#"{"text": "hi"}"#;
    let inner = format!("{}{whole}", press(whole.len()));
    tokio::time::pause();
    let mut c = TcpStream::connect(s.addr).await.unwrap();
    let sent = format!("{}{inner}", press(5000));
    c.write_all(sent.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    c.read_to_end(&mut got).await.unwrap();
    let said = String::from_utf8_lossy(&got).to_lowercase();
    assert!(said.starts_with("http/1.1 400 "), "{said}");
    assert!(said.contains("\r\nconnection: close\r\n"), "{said}");
    assert!(said.contains(&LATE.to_lowercase()), "{said}");
    assert_eq!(said.matches("http/1.1 ").count(), 1, "{said}");
    assert!(s.session.got().is_empty(), "nothing was said");
    tokio::time::resume();
    // The press itself is a good one.
    let mut c = TcpStream::connect(s.addr).await.unwrap();
    c.write_all(inner.as_bytes()).await.unwrap();
    let mut first = [0; 12];
    c.read_exact(&mut first).await.unwrap();
    assert_eq!(&first, b"HTTP/1.1 200");
    assert!(!s.session.got().is_empty(), "it was said");
}

/// The head of a message of `length` bytes, and `body` after it in single
/// bytes `every` so often: what the workshop answers.
async fn slowly(length: usize, body: &str, every: Duration) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let s = server().await;
    let c = TcpStream::connect(s.addr).await.unwrap();
    let (mut from, mut to) = c.into_split();
    let head = format!(
        "POST /api/{FACTORY}/messages HTTP/1.1\r\nhost: {CHAT}\r\n\
         authorization: Bearer {KEY}\r\ncontent-type: application/json\r\n\
         connection: close\r\ncontent-length: {length}\r\n\r\n"
    );
    to.write_all(head.as_bytes()).await.unwrap();
    let body = body.to_owned();
    let sends = tokio::spawn(async move {
        for b in body.bytes() {
            tokio::time::sleep(every).await;
            if to.write_all(&[b]).await.is_err() {
                return;
            }
        }
        std::future::pending::<()>().await;
    });
    let mut got = Vec::new();
    let _ = from.read_to_end(&mut got).await;
    sends.abort();
    String::from_utf8_lossy(&got).into_owned()
}

/// A body that is slow and keeps coming is read to its end, and one that
/// goes on for longer than ten minutes is not.
#[tokio::test(start_paused = true)]
async fn a_slow_body_is_read_for_ten_minutes_at_most() {
    let body = r#"{"text": "hi"}"#;
    let rests = Duration::from_secs(29);
    let said = slowly(body.len(), body, rests).await;
    assert!(!said.contains(LATE), "{said}");
    assert!(said.starts_with("HTTP/1.1 "), "{said}");
    let said = slowly(1000, &" ".repeat(1000), rests).await;
    assert!(said.starts_with("HTTP/1.1 400 "), "{said}");
    assert!(said.contains(LATE), "{said}");
}

/// A site is its whole name: the first label under another suffix is none
/// of ours.
#[tokio::test]
async fn a_site_goes_by_its_whole_name() {
    let (s, _auth) = sites_server("http").await;
    for first in ["industry", "chat", "acme-web-host"] {
        let path = match first {
            "acme-web-host" => "/ticket/1",
            _ => "/",
        };
        let ours = format!("{first}.example.org");
        assert_ne!(meet(&s, "GET", &ours, path, b"").await.status, 404);
        let near = format!("{first}.example.net");
        let met = meet(&s, "GET", &near, path, b"").await;
        assert_eq!(met.status, 404, "{near}");
    }
}

/// Under a name of none of its sites the landing site's cookie is nobody's:
/// the connection is not kept, as it is for somebody signed in.
#[tokio::test]
async fn a_name_of_no_site_knows_nobody() {
    let (s, _auth) = sites_server("http").await;
    let ours = signs_in(&s, "a=1").await.set[0].clone();
    for (host, kept) in [(LANDING, true), ("industry.example.net", false)] {
        let headers = [("host", host), ("cookie", ours.as_str())];
        let (_, h, _) = raw(&s, "GET", "/", &headers, None).await;
        let closes = h.get("connection").is_some_and(|v| v == "close");
        assert_eq!(closes, !kept, "{host}");
    }
}

/// The answer to a GET of `path` as `host`, with these words of the proxy's:
/// its status, where it leads and all its text.
async fn through(s: &Server, host: &str, path: &str, words: &[&str]) -> (u16, String, String) {
    let mut headers = vec![("host", host)];
    headers.extend(words.iter().map(|w| (CALLER_WORD, *w)));
    let (status, h, body) = raw(s, "GET", path, &headers, None).await;
    let to = h.get("location").map(|v| v.to_str().unwrap().to_owned());
    (status, to.unwrap_or_default(), format!("{h:?}\n{body}"))
}

/// The three sites that hold a session, under the suffix the host's proxy
/// serves, which is not that of the workshop's own address.
const PROXYS: [(&str, &str); 3] = [
    ("industry.tehas", "/auth/signin?back=%2F"),
    ("chat.tehas", "/"),
    ("acme-web-host.tehas", "/ticket/1"),
];

/// A site answers under a name the host's proxy serves too, when the request
/// comes through it. What it says leads by the workshop's own address.
#[tokio::test]
async fn a_site_answers_under_a_name_its_proxy_serves() {
    let (s, _auth) = sites_server("https").await;
    let word = redact::Secret::new(WORD);
    s.app.behind(std::net::Ipv4Addr::LOCALHOST, word);
    let (status, _, said) = through(&s, "industry.tehas", "/", &[WORD]).await;
    assert_eq!(status, 200, "{said}");
    for (host, path) in PROXYS {
        let (status, to, said) = through(&s, host, path, &[WORD]).await;
        assert_eq!(status, 303, "{host}: {said}");
        let back = match host {
            "industry.tehas" => "redirect_uri=https%3A%2F%2Findustry.example.org%2F",
            _ => "https://industry.example.org/auth/pass?state=",
        };
        assert!(to.contains(back), "{host}: {to}");
        assert!(!said.contains(".tehas"), "{host}: {said}");
        let nonce = "\"__Host-industry_signin=";
        assert!(said.contains(nonce), "{host}: {said}");
    }
    // The gate reads the same site as the table behind it.
    let lines = format!("/api/{FACTORY}/lines");
    let (status, _, said) = through(&s, "chat.tehas", &lines, &[WORD]).await;
    assert_eq!(status, 401, "{said}");
    // A name of none of the sites is none with the word either.
    for host in ["other.tehas", "other-host.tehas", "tehas"] {
        let (status, _, said) = through(&s, host, "/", &[WORD]).await;
        assert_eq!(status, 404, "{host}: {said}");
    }
}

/// A browser is at the workshop's own address, and a proxy before Caddy sends
/// each request on under the other suffix: a sign-in is finished there, and
/// the press that ends it is taken.
#[tokio::test]
async fn a_sign_in_begins_and_ends_under_a_name_its_proxy_serves() {
    let (s, _auth) = sites_server("https").await;
    let word = redact::Secret::new(WORD);
    s.app.behind(std::net::Ipv4Addr::LOCALHOST, word);
    let ask = async |method: &str, host: &str, path: &str, cookie: &str| {
        let mut headers = vec![("host", host), (CALLER_WORD, WORD), ("cookie", cookie)];
        if method == "POST" {
            headers.push(("origin", "https://industry.example.org"));
        }
        let (status, h, body) = raw(&s, method, path, &headers, None).await;
        let text = |name: &str| h.get(name).map_or("", |v| v.to_str().unwrap()).to_owned();
        let cookie = text("set-cookie").split(';').next().unwrap().to_owned();
        (status, text("location"), cookie, body)
    };
    let landing = "industry.tehas";
    let (_, to, nonce, _) = ask("GET", landing, "/auth/signin?back=%2F", "a=1").await;
    let state = to.split("state=").nth(1).unwrap();
    let state = state.split('&').next().unwrap();
    let path = format!("/auth/callback?code=good&state={state}");
    let (status, _, ours, body) = ask("GET", landing, &path, &nonce).await;
    assert_eq!(status, 303, "{body:?}");
    let factories = async || ask("GET", "chat.tehas", "/api/factories", &ours).await.0;
    assert_eq!(factories().await, 200, "signed in");
    let (status, _, _, body) = ask("POST", landing, "/auth/signout", &ours).await;
    assert_eq!(status, 303, "{body:?}");
    assert_eq!(factories().await, 401, "signed out");
}

/// Without the proxy's word, with another or with two, and from another
/// address than the proxy's, a site is under the workshop's own suffix alone.
#[tokio::test]
async fn a_name_of_the_proxys_needs_the_proxy() {
    let (s, _auth) = sites_server("https").await;
    let (far, _auth) = sites_server("https").await;
    let (alone, _auth) = sites_server("https").await;
    let word = || redact::Secret::new(WORD);
    s.app.behind(std::net::Ipv4Addr::LOCALHOST, word());
    far.app
        .behind(std::net::Ipv4Addr::new(127, 0, 0, 2), word());
    for (host, path) in PROXYS {
        let none: [(&Server, &[&str]); 6] = [
            (&s, &[]),
            (&s, &[""]),
            (&s, &["another"]),
            (&s, &[WORD, WORD]),
            (&far, &[WORD]),
            (&alone, &[WORD]),
        ];
        for (at, words) in none {
            let (status, _, said) = through(at, host, path, words).await;
            assert_eq!(status, 404, "{host} {words:?}: {said}");
        }
    }
}

/// The port and the case of a name are set aside, and a closing dot. A name of
/// the machine itself is no site's.
#[tokio::test]
async fn a_site_s_name_has_one_meaning_however_it_is_written() {
    let (s, _auth) = sites_server("http").await;
    for host in [
        "INDUSTRY.Example.org",
        "industry.example.org:8490",
        "industry.example.org.",
    ] {
        assert_eq!(meet(&s, "GET", host, "/", b"").await.status, 200, "{host}");
    }
    for (host, path) in [
        ("chat.localhost", "/api/factories"),
        ("industry.localhost", "/"),
    ] {
        let got = meet(&s, "GET", host, path, b"").await;
        assert_eq!(got.status, 404, "{host}: {}", got.body);
    }
}

/// A cookie of the shorter name, which an older or a newer workshop set,
/// changes nothing on https: not for who is signed in, nor for who is not,
/// nor at a sign-out.
#[tokio::test]
async fn on_https_a_cookie_of_the_shorter_name_is_nothing() {
    let (s, _auth) = sites_server("https").await;
    let old = format!("industry_session={}", "a".repeat(64));
    let ours = signs_in(&s, &old).await.set[0].clone();
    assert!(ours.starts_with("__Host-industry_session="), "{ours}");
    let id = ours.split_once('=').unwrap().1;
    let shorter = format!("industry_session={id}");
    assert_eq!(chat_status(&s, &shorter).await, 401);
    for both in [format!("{old}; {ours}"), format!("{ours}; {old}")] {
        assert_eq!(chat_status(&s, &both).await, 200, "{both}");
    }
    let both = format!("{old}; {ours}");
    let out = meet(&s, "POST", LANDING, "/auth/signout", both.as_bytes()).await;
    assert_eq!(out.status, 303, "{}", out.body);
    assert_eq!(chat_status(&s, &ours).await, 401, "signed out");
}
