use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use queue::{Epic, Item, Order, Pin, State, Unnamed, View};
use serde_json::{Value, json};
use testing::TestDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::web::{App, BODY_MAX, MESSAGE_MAX, MESSAGES_PER_HOUR, Sender, TAIL_MAX};
use workshop_auth::{Auth, Person, Seat, Sites, challenge};
use workshop_sessions::{Input, Keep, Kind, Line, Sink};
use workshop_sync::Store;

use crate::doors::{self, Doors};
use crate::support::{
    Double, FACTORY, LANDING, REPO, item, padded, page_file, person, seconds_now,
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

/// A workshop with [`view`], kept in `dir`, and its senders.
async fn made(dir: &TestDir) -> (PathBuf, Arc<Store>, Arc<Double>, Arc<App>) {
    let db = dir.path().join("chat.db");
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
    (db, store, session, app)
}

/// The site of a private repository that `person` may read.
fn read_by(person: &Person) -> Arc<dyn tehas_ports::Site> {
    site_of(tehas_ports::fake::World::new().private(), person)
}

/// The site of the repository of `world`, which `person` may read.
fn site_of(world: tehas_ports::fake::World, person: &Person) -> Arc<dyn tehas_ports::Site> {
    let world = world
        .with_account(
            &person.login,
            tehas_ports::AccountKind::Person,
            tehas_ports::Standing::Read,
        )
        .person(person.key(), &person.login);
    Arc::new(tehas_ports::fake::FakeSite::new(&world))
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

/// A workshop at its doors, where jules is signed in.
struct Rig {
    doors: Doors,
    /// The handle of jules's sign-in.
    jules: String,
    /// The database file, for a test that plants a row under the store.
    db: PathBuf,
    store: Arc<Store>,
    session: Arc<Double>,
    app: Arc<App>,
    _dir: TestDir,
}

fn jules() -> Person {
    person("jules", "gho_secret")
}

fn known() -> workshop_sync::Known {
    workshop_sync::Known {
        factories: [FACTORY.to_string()].into(),
        repos: BTreeMap::from([(FACTORY.to_string(), REPO.to_string())]),
        endpoints: Vec::new(),
    }
}

/// jules reads the private repository of the factory, which takes work from
/// them.
async fn rig() -> Rig {
    let jules = jules();
    let site = read_by(&jules);
    rig_of(jules, Some(&["jules"]), site).await
}

/// The same with the repository of `site`, where the factory takes work from
/// `listed`, or its list is not kept.
async fn rig_of(jules: Person, listed: Option<&[&str]>, site: Arc<dyn tehas_ports::Site>) -> Rig {
    let dir = dir();
    let (db, store, session, app) = made(&dir).await;
    app.sign_in_with(Arc::new(
        Auth::new(Sites {
            origin: format!("http://{LANDING}"),
        })
        .with_factories([FACTORY.to_owned()]),
    ));
    app.set_known(known());
    app.keep_tickets(
        listed.map(setup_of).into_iter().collect(),
        BTreeMap::from([(FACTORY.to_owned(), site)]),
    );
    let doors = Doors::of(&app, dir.path());
    let jules = doors.handle(jules);
    Rig {
        doors,
        jules,
        db,
        store,
        session,
        app,
        _dir: dir,
    }
}

/// [`rig_of`] a public repository, which is known to be that.
async fn public_rig(jules: Person, listed: Option<&[&str]>) -> Rig {
    let site = site_of(tehas_ports::fake::World::new(), &jules);
    let r = rig_of(jules, listed, Arc::clone(&site)).await;
    let sites = BTreeMap::from([(FACTORY.to_owned(), site)]);
    r.app.read_public_words(&sites).await;
    r
}

impl Rig {
    fn lines(&self) -> Vec<Line> {
        let lines = self.store.since(FACTORY, 0, 1000).unwrap();
        lines.into_iter().map(|(_, l)| l).collect()
    }

    fn notes(&self) -> Vec<String> {
        let notes = self.lines().into_iter().filter(|l| l.kind == Kind::Note);
        notes.map(|l| l.text).collect()
    }

    /// What jules is answered at an address of the chat, from the window
    /// `viewer`.
    async fn ask(
        &self,
        method: &str,
        path: &str,
        viewer: Option<&str>,
        body: Option<Value>,
    ) -> (u16, String) {
        let window: Vec<_> = viewer.map(|v| ("x-viewer", v)).into_iter().collect();
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let ask = (method, CHAT, path);
        let got = self.doors.ask(ask, Some(&self.jules), &window, &body).await;
        (got.status, String::from_utf8_lossy(&got.body).into_owned())
    }

    async fn say(&self, viewer: &str, text: &str) -> (u16, String) {
        let path = format!("/api/{FACTORY}/say");
        let body = json!({"text": text});
        self.ask("POST", &path, Some(viewer), Some(body)).await
    }

    async fn queue(&self, viewer: &str, m: Value) -> (u16, String) {
        let path = format!("/api/{FACTORY}/queue");
        self.ask("POST", &path, Some(viewer), Some(m)).await
    }

    async fn stream(&self, viewer: &str) -> Stream {
        self.stream_from(viewer, "").await
    }

    /// The stream of `viewer` whose query goes on with `rest`.
    async fn stream_from(&self, viewer: &str, rest: &str) -> Stream {
        let path = format!("/api/{FACTORY}/events?viewer={viewer}{rest}");
        let ask = ("GET", CHAT, path.as_str());
        let none = Full::new(Bytes::new());
        let resp = self.doors.open(ask, Some(&self.jules), &[], none).await;
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers()["content-type"], "text/event-stream");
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
fn feed(s: &Rig, text: &str) {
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
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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
async fn empty_say_is_400_and_not_sent() {
    let s = rig().await;
    let (status, _) = s.say("w1", "   ").await;
    assert_eq!(status, 400);
    assert!(s.session.got().is_empty());
}

#[tokio::test]
async fn move_is_noted_in_chat_and_stored() {
    let s = rig().await;
    let (status, body) = s.queue("w1", pin9(0)).await;
    assert_eq!(status, 200, "{body}");
    let order = s.store.order(FACTORY).unwrap();
    assert_eq!(order.priority, vec![Pin::Issue(9)]);
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(answer["order"]["priority"], json!([{"issue": 9}]));
    let note = "Viewer 1 (jules) moved #9 to Priority: it goes next";
    assert!(s.notes().iter().any(|n| n == note), "{:?}", s.notes());
    assert!(s.session.got().contains(&Input::Moved(note.into())));
}

#[tokio::test]
async fn refused_move_is_409_with_reason() {
    let s = rig().await;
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
    let s = rig().await;
    let (status, _) = s.queue("w1", json!({"kind": "close", "issue": 9})).await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn racing_moves_last_wins_both_noted() {
    let s = rig().await;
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
        .filter(|n| n.starts_with("Viewer 1 (jules) moved #9"))
        .collect();
    assert_eq!(
        moved,
        vec![
            "Viewer 1 (jules) moved #9 to Priority: it goes next".to_string(),
            "Viewer 1 (jules) moved #9 to place 2 in Bugs and chores".to_string(),
        ]
    );
}

#[tokio::test]
async fn first_act_notes_control() {
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
    assert_eq!(s.say("w1", "first").await.0, 200);
    let before = s.store.order(FACTORY).unwrap();
    let (status, _) = s.queue("w2", pin9(0)).await;
    assert_eq!(status, 423);
    assert_eq!(s.store.order(FACTORY).unwrap(), before);
    assert!(!s.session.got().iter().any(|i| matches!(i, Input::Moved(_))));
}

#[tokio::test]
async fn take_control_is_noted_for_everyone() {
    let s = rig().await;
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
    let s = rig().await;
    let (status, _) = s
        .ask("POST", &format!("/api/{FACTORY}/control"), Some("w1"), None)
        .await;
    assert_eq!(status, 200);
    assert!(!s.notes().iter().any(|n| n.ends_with("took control")));
}

#[tokio::test]
async fn stream_sends_presence_on_connect_and_change() {
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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
    let mut a = s.stream_from("wa", &format!("&after={}", seq - 1)).await;
    assert_eq!(a.next_named("line").await["line"]["text"], "missed");
}

#[tokio::test]
async fn stream_tail_sends_only_the_last_lines() {
    let s = rig().await;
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
    let mut a = s.stream_from("wa", "&tail=2").await;
    let first = a.next_named("line").await;
    assert_eq!(first["seq"], seqs[3]);
    assert_eq!(a.next_named("line").await["seq"], seqs[4]);
}

#[tokio::test]
async fn stream_tail_is_at_most_tail_max() {
    let s = rig().await;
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
    let tail = format!("&tail={}", u64::from(TAIL_MAX) * 2);
    let mut a = s.stream_from("wa", &tail).await;
    assert_eq!(a.next_named("line").await["seq"], first + 1);
}

#[tokio::test]
async fn stream_with_a_bad_tail_is_400() {
    let s = rig().await;
    let path = format!("/api/{FACTORY}/events?viewer=wa&tail=lots");
    let (status, body) = s.ask("GET", &path, None, None).await;
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("tail is not a number"), "{body}");
}

#[tokio::test]
async fn stream_sends_the_queue() {
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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
    let s = rig().await;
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

/// The tabs of the chat, each with where its repository, its dashboard and the
/// pages of its tickets are. A factory with no such pages has no address there.
#[tokio::test]
async fn factories_lists_tabs_and_who_waits() {
    let tabs = async |s: &Rig, waiting: bool, tickets: Option<&str>| {
        let (status, body) = s.ask("GET", "/api/factories", None, None).await;
        assert_eq!(status, 200);
        let origin = "http://acme-web.example.org";
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap(),
            json!([{"name": FACTORY, "waiting": waiting, "repo": REPO,
                "origin": origin, "tickets": tickets}])
        );
    };
    let s = rig().await;
    let tickets = Some("http://industry.example.org/f/acme-web/t/");
    tabs(&s, false, tickets).await;
    let question = Line {
        kind: Kind::Question,
        text: "Can you approve #3?".into(),
        links: vec!["https://github.com/acme/acme-web/issues/3".into()],
        at: 2,
        from: None,
    };
    s.store.append(FACTORY, &question).unwrap();
    tabs(&s, true, tickets).await;
    let jules = jules();
    let site = read_by(&jules);
    tabs(&rig_of(jules, None, site).await, false, None).await;
}

#[tokio::test]
async fn unknown_factory_is_404() {
    let s = rig().await;
    // Before it is known what jules may read, a press on any name is told that.
    let own = format!("/api/{FACTORY}/queue");
    assert_eq!(s.ask("GET", &own, None, None).await.0, 200);
    for (what, body) in [("say", json!({"text": "hi"})), ("queue", pin9(0))] {
        let path = format!("/api/other/{what}");
        let (status, said) = s.ask("POST", &path, Some("w1"), Some(body)).await;
        let said: Value = serde_json::from_str(&said).unwrap();
        let kind = said["type"].as_str().unwrap();
        assert_eq!(status, 404, "{said}");
        assert!(kind.ends_with(":not-found"), "{said}");
    }
    assert!(s.session.got().is_empty());
}

#[tokio::test]
async fn queue_cli_posts_move() {
    if crate::program::no_sandbox() {
        return;
    }
    let s = rig().await;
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

/// Somebody signed in who may read the repository gets each call of the chat,
/// of a public repository and of a private one, also when the factory takes no
/// work from them.
#[tokio::test]
async fn signed_in_a_reader_gets_the_chat_of_a_public_repository() {
    for public in [true, false] {
        let jules = jules();
        let r = match public {
            true => public_rig(jules, Some(&["mona"])).await,
            false => {
                let site = read_by(&jules);
                rig_of(jules, Some(&["mona"]), site).await
            }
        };
        for what in ["lines", "queue", "waits"] {
            let path = format!("/api/{FACTORY}/{what}");
            let (status, body) = r.ask("GET", &path, None, None).await;
            assert_eq!(status, 200, "{path}, public {public}: {body}");
        }
        let mut stream = r.stream("w1").await;
        assert_eq!(stream.next_named("presence").await["here"], 1);
    }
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

/// A factory whose milestones are industry's, with nothing read of them.
async fn managed_rig(release: bool) -> Rig {
    let r = rig().await;
    r.app
        .keep_milestones(vec![managed(release)], Default::default());
    r
}

/// The milestones that `r` answers of `f`, as jules reads them.
async fn milestones_of(r: &Rig, f: &str) -> doors::Answer {
    let path = format!("/factory/{f}/milestones.json");
    let ask = ("GET", LANDING, path.as_str());
    r.doors.ask(ask, Some(&r.jules), &[], "").await
}

#[tokio::test]
async fn the_milestones_view_is_served_for_a_managed_factory() {
    let r = managed_rig(true).await;
    let got = milestones_of(&r, FACTORY).await;
    assert_eq!(got.status, 200);
    let v = got.json();
    let error = v["error"].as_str().unwrap();
    assert!(error.contains("not been read yet"), "{v}");
    r.app.milestones_read(FACTORY, Ok(milestone_view(true)));
    let v = milestones_of(&r, FACTORY).await.json();
    assert_eq!(v["view"]["current"]["title"], "0.9 Ripeä Ilves");
    assert_eq!(v["view"]["buttons"]["patch"], "0.9.2");
    let got = milestones_of(&r, "other").await;
    assert_eq!(got.refusal(), (404, "not-found".to_owned()));
}

#[tokio::test]
async fn a_factory_without_release_settings_shows_no_buttons() {
    let r = managed_rig(false).await;
    r.app.milestones_read(FACTORY, Ok(milestone_view(false)));
    let v = milestones_of(&r, FACTORY).await.json();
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

/// What `r` answers `who` of its factory's releases.
async fn releases_of(r: &Rig, who: Option<&str>) -> doors::Answer {
    let path = format!("/factory/{FACTORY}/releases.json");
    let ask = ("GET", LANDING, path.as_str());
    r.doors.ask(ask, who, &[], "").await
}

/// The releases of a public repository are for anybody: they have no button,
/// and say nothing of a press or of who made it. A press there is no call.
#[tokio::test]
async fn the_releases_are_read_only_and_name_nobody() {
    let r = public_rig(jules(), Some(&["jules"])).await;
    r.app
        .keep_milestones(vec![managed(true)], Default::default());
    r.app.milestones_read(FACTORY, Ok(pressed_view()));
    for who in [None, Some(r.jules.as_str())] {
        let got = releases_of(&r, who).await;
        assert_eq!(got.status, 200, "{got:?}");
        let v = got.json();
        assert_eq!(v["view"]["current"]["title"], "0.9 Ripeä Ilves");
        assert_eq!(v["view"]["next"]["title"], "0.10 Rohkea Karhu");
        assert_eq!(v["view"]["buttons"], json!({"patch": null, "minor": null}));
        assert_eq!(v["view"]["pending"], Value::Null, "{v}");
        assert!(!v.to_string().contains("jules"), "no login: {v}");
    }
    let none = Full::new(Bytes::new());
    let ask = ("POST", "ui.sock", "/v1/f/acme-web/releases");
    let who = [(doors::PERSON, r.jules.as_str())];
    let got = doors::send(r.doors.socket_line().await, ask, &who, none).await;
    assert_eq!(got.status(), 405);
}

/// Without a sign-in no site is named that could frame the releases, so there
/// are none, also of a public repository.
#[tokio::test]
async fn without_a_sign_in_there_is_no_releases_view() {
    let dir = dir();
    let (_, _, _, app) = made(&dir).await;
    let site = site_of(tehas_ports::fake::World::new(), &jules());
    app.set_known(known());
    let sites = BTreeMap::from([(FACTORY.to_owned(), site)]);
    app.read_public_words(&sites).await;
    app.keep_milestones(vec![managed(true)], Default::default());
    app.milestones_read(FACTORY, Ok(milestone_view(true)));
    let doors = Doors::of(&app, dir.path());
    let path = |view: &str| format!("/v1/f/{FACTORY}/{view}");
    let got = doors.get(&path("releases"), None).await;
    assert_eq!(got.refusal(), (404, "not-found".to_owned()));
    // Their milestones are there, and open to anybody.
    assert_eq!(doors.get(&path("milestones"), None).await.status, 200);
}

#[tokio::test]
async fn a_labels_factory_has_no_milestones_view() {
    let r = rig().await;
    let none = (404, "not-found".to_owned());
    assert_eq!(milestones_of(&r, FACTORY).await.refusal(), none);
    let got = r.milestone(json!({"action": "patch"})).await;
    assert_eq!(got.refusal(), none);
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

/// Where a test's site of [`milestones_world`] is asked for the person's right
/// to read too, or a sound one beside it.
enum Reads {
    Same,
    Beside,
}

/// A factory with the milestones of [`milestones_world`] over `inner`, which
/// takes work from `listed`, or whose list is not kept.
async fn world_rig(
    release: bool,
    listed: Option<&[&str]>,
    reads: Reads,
    inner: impl FnOnce(&tehas_ports::fake::World) -> Arc<dyn tehas_ports::Site>,
) -> (Rig, tehas_ports::fake::World) {
    let jules = jules();
    let (world, sites) = milestones_world(&jules, inner);
    let r = match reads {
        Reads::Same => rig_of(jules, listed, sites.person.clone().unwrap()).await,
        Reads::Beside => public_rig(jules, listed).await,
    };
    r.app.keep_milestones(
        vec![managed(release)],
        BTreeMap::from([(FACTORY.to_owned(), sites)]),
    );
    (r, world)
}

/// The site of `world` as it is.
fn sound(world: &tehas_ports::fake::World) -> Arc<dyn tehas_ports::Site> {
    Arc::new(tehas_ports::fake::FakeSite::new(world))
}

impl Rig {
    /// A press of jules's on the milestones.
    async fn milestone(&self, press: Value) -> doors::Answer {
        let path = format!("/factory/{FACTORY}/milestones");
        let ask = ("POST", LANDING, path.as_str());
        let press = press.to_string();
        self.doors.ask(ask, Some(&self.jules), &[], &press).await
    }

    /// Whether jules's sign-in still stands.
    fn is_in(&self) -> bool {
        let people = self.app.people();
        people
            .person(&self.jules, workshop::Moment::now())
            .is_some()
    }
}

/// The sentence of an answer: of a press that was made, or of a refusal.
fn said(got: &doors::Answer) -> String {
    let v = got.json();
    let said = v["said"].as_str().or(v["title"].as_str());
    said.unwrap_or_default().to_owned()
}

/// The Milestones view's press is written through tehas's ports as the
/// person who pressed (I4 slice 19): an epic and its parts pulled into the
/// next release, each a target set as jules.
#[tokio::test]
async fn a_milestones_press_is_written_as_the_person_on_the_ports() {
    let (r, world) = world_rig(false, Some(&["jules"]), Reads::Same, sound).await;
    let pull = json!({"action": "pull", "epic": 40, "into": "next"});
    let got = r.milestone(pull).await;
    assert_eq!(got.status, 200, "{got:?}");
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
    let (r, world) = world_rig(true, Some(&["jules"]), Reads::Same, sound).await;
    let pass = r.app.milestones_wanted(FACTORY).unwrap();
    let wanted = || async {
        let asked = tokio::time::timeout(Duration::ZERO, pass.notified());
        asked.await.is_ok()
    };
    let pull = json!({"action": "pull", "epic": 40, "into": "next"});
    let got = r.milestone(pull).await;
    assert_eq!(got.status, 200, "{got:?}");
    assert!(wanted().await);
    let wrote = world.wrote().len();
    for (standing, action) in [
        (Standing::Read, "patch"),
        (Standing::Read, "release"),
        (Standing::Triage, "patch"),
        (Standing::Triage, "release"),
        (Standing::Write, "patch"),
    ] {
        let known = world.clone();
        known.with_account("jules", AccountKind::Person, standing);
        let version = match action {
            "patch" => "0.9.2",
            _ => "0.10.0",
        };
        let press = json!({"action": action, "version": version});
        let got = r.milestone(press).await;
        if standing == Standing::Write {
            assert_eq!(got.status, 200, "{action}: {got:?}");
            assert!(wanted().await, "{action}");
            continue;
        }
        assert_eq!(got.status, 409, "{action}: {got:?}");
        let why = "Your account cannot merge in this repository.";
        assert!(said(&got).contains(why), "{action}: {got:?}");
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
        let names: &[&str] = if listed {
            &["mona", "Jules"]
        } else {
            &["mona"]
        };
        let (r, world) = world_rig(false, Some(names), Reads::Beside, sound).await;
        let known = world.clone();
        known.with_account("jules", AccountKind::Person, standing);
        let pass = r.app.milestones_wanted(FACTORY).unwrap();
        for pull in pulls() {
            let what = format!("{pull}, listed {listed}, {standing:?}");
            let before = world.wrote().len();
            let got = r.milestone(pull).await;
            assert_eq!(got.status, want, "{what}: {got:?}");
            assert!(said(&got).contains(why), "{what}: {got:?}");
            assert!(r.is_in(), "{what}");
            assert_eq!(world.wrote().len() > before, want == 200, "{what}");
            let asked = tokio::time::timeout(Duration::ZERO, pass.notified());
            assert_eq!(asked.await.is_ok(), want == 200, "{what}");
        }
    }
}

/// While the factory's list is not known, a pull is refused with that, never
/// as one the person may not make, and nothing is written. So it is a 503, by
/// which the page knows that the press did nothing.
#[tokio::test]
async fn a_pull_says_when_the_list_could_not_be_read() {
    let (r, world) = world_rig(false, None, Reads::Beside, sound).await;
    for pull in pulls() {
        let got = r.milestone(pull).await;
        assert_eq!(got.status, 503, "{got:?}");
        let says = "The list of people this factory takes work from could not be read. \
                    Nothing was moved.";
        assert_eq!(said(&got), says, "{got:?}");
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
        let (r, world) = world_rig(false, Some(&["jules"]), Reads::Beside, |w| {
            let site = Faulty::new(tehas_ports::fake::FakeSite::new(w));
            Arc::new(site.on(Op::Identity(IdentityOp::Standing), fault).times(1))
        })
        .await;
        let [pull, ..] = pulls();
        let got = r.milestone(pull.clone()).await;
        assert_eq!(got.status, 503, "{fault:?}: {got:?}");
        assert!(
            said(&got).contains("could not be read"),
            "{fault:?}: {got:?}"
        );
        assert!(world.wrote().is_empty(), "{fault:?}");
        let got = r.milestone(pull).await;
        assert_eq!(got.status, 200, "{fault:?}: {got:?}");
    }
}

/// GitHub no longer taking jules's sign-in on a press on the milestones is
/// read from the outcome: 401, and the sign-in ends.
#[tokio::test]
async fn a_signed_out_milestones_press_ends_the_session() {
    use tehas_ports::fake::{Fault, Faulty, Op, TicketsOp};
    let (r, world) = world_rig(false, Some(&["jules"]), Reads::Same, |w| {
        let site = Faulty::new(tehas_ports::fake::FakeSite::new(w));
        Arc::new(site.on(Op::Tickets(TicketsOp::SetTarget), Fault::SignedOut))
    })
    .await;
    let press = json!({"action": "pull", "epic": 40, "into": "next"});
    let ended = (401, "signed-out".to_owned());
    assert!(r.is_in());
    assert_eq!(r.milestone(press.clone()).await.refusal(), ended);
    assert!(!r.is_in());
    assert_eq!(r.milestone(press).await.refusal(), ended);
    assert!(world.wrote().is_empty());
}

/// The code host refusing the factory's app on a press on the milestones is no
/// word on jules's sign-in: 503 with a sentence, nothing written, and the next
/// press of the same sign-in is taken.
#[tokio::test]
async fn a_milestones_press_whose_app_is_refused_leaves_the_person_signed_in() {
    use tehas_ports::fake::{CodeHostOp, Fault, Faulty, Op};
    let (r, world) = world_rig(false, Some(&["jules"]), Reads::Same, |w| {
        let site = Faulty::new(tehas_ports::fake::FakeSite::new(w));
        let tags = Op::CodeHost(CodeHostOp::Tags);
        Arc::new(site.on(tags, Fault::SignedOut).times(1))
    })
    .await;
    let press = json!({"action": "pull", "epic": 40, "into": "next"});
    let got = r.milestone(press.clone()).await;
    assert_eq!(got.status, 503, "{got:?}");
    let says = "no longer takes the adapter's app's token";
    assert!(said(&got).contains(says), "{got:?}");
    assert!(world.wrote().is_empty());
    let got = r.milestone(press).await;
    assert_eq!(got.status, 200, "{got:?}");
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
        let (r, world) = world_rig(false, Some(&["jules"]), Reads::Same, |w| {
            let site = Faulty::new(tehas_ports::fake::FakeSite::new(w));
            let set = Op::Tickets(TicketsOp::SetTarget);
            Arc::new(site.on(set, fault).after(after))
        })
        .await;
        let press = json!({"action": "pull", "epic": 40, "into": "next"});
        let got = r.milestone(press).await;
        assert_eq!(got.status, 502, "{fault:?}: {got:?}");
        for says in ["It is not known how much", "Look at the milestones"] {
            assert!(said(&got).contains(says), "{fault:?}: {got:?}");
        }
        assert_eq!(world.wrote().len(), made, "{fault:?}");
        assert_eq!(!r.is_in(), fault == Fault::SignedOut, "{fault:?}");
    }
}

/// A pass that failed (a spent budget, an outage) leaves the last view it
/// read standing (I4 slice 19): the page and Obeya keep it, the failure is
/// the log's.
#[tokio::test]
async fn a_failed_milestones_pass_leaves_the_last_view_standing() {
    let r = managed_rig(true).await;
    let failed = || Err("the tags' read: GitHub could not be reached".into());
    // With no view read yet, the failure is what there is.
    r.app.milestones_read(FACTORY, failed());
    let v = milestones_of(&r, FACTORY).await.json();
    let error = v["error"].as_str().unwrap();
    assert!(error.contains("could not be reached"), "{v}");
    r.app.milestones_read(FACTORY, Ok(milestone_view(true)));
    r.app.milestones_read(FACTORY, failed());
    let v = milestones_of(&r, FACTORY).await.json();
    assert_eq!(v["view"]["current"]["title"], "0.9 Ripeä Ilves", "{v}");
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

// --- the messages of the senders, at the port ---

impl Rig {
    /// What the sender of `key` is answered at `path` of the messages of `f`.
    async fn sender(
        &self,
        method: &str,
        (f, path): (&str, &str),
        key: Option<&str>,
        body: &str,
    ) -> (u16, Value) {
        let got = self.sender_told(method, (f, path), key, body).await;
        (got.status, got.json())
    }

    /// The same with its headers.
    async fn sender_told(
        &self,
        method: &str,
        (f, path): (&str, &str),
        key: Option<&str>,
        body: &str,
    ) -> doors::Answer {
        let path = format!("/api/{f}/messages{path}");
        let key = key.map(|k| format!("Bearer {k}"));
        let with: Vec<_> = key.iter().map(|k| ("authorization", k.as_str())).collect();
        let ask = (method, CHAT, path.as_str());
        self.doors.ask(ask, None, &with, body).await
    }

    /// The message `text` from the sender of `key`.
    async fn message(&self, key: Option<&str>, text: &str) -> (u16, Value) {
        let body = json!({ "text": text }).to_string();
        self.sender("POST", (FACTORY, ""), key, &body).await
    }

    /// What the sender of `key` is told of the message `id`.
    async fn answer(&self, key: Option<&str>, id: &str) -> (u16, Value) {
        let path = format!("/{id}");
        self.sender("GET", (FACTORY, &path), key, "").await
    }
}

fn sent(s: &Rig) -> Vec<Input> {
    s.session
        .got()
        .into_iter()
        .filter(|i| matches!(i, Input::Sender { .. }))
        .collect()
}

#[tokio::test]
async fn a_message_needs_its_senders_key_for_that_factory() {
    let s = rig().await;
    assert_eq!(s.message(None, "hold #12").await.0, 401);
    assert_eq!(s.message(Some("not-a-key"), "hold #12").await.0, 401);
    // One byte off, at either end, is no key.
    assert_eq!(s.message(Some("key-of-work-sessio"), "x").await.0, 401);
    assert_eq!(s.message(Some("key-of-work-session!"), "x").await.0, 401);
    assert_eq!(s.message(Some(ELSEWHERE_KEY), "hold #12").await.0, 403);
    assert!(s.session.got().is_empty());
    assert!(s.lines().is_empty());
    // Without a good key nobody learns which factories there are, and with one
    // no more than that it is not for this one: neither by a message nor by
    // asking for the answer to one that is there, and by no header.
    let (_, kept) = s.message(Some(KEY), "hold #12").await;
    let answer = format!("/{}", kept["id"]);
    const REFUSED: [&str; 5] = [
        "cache-control",
        "content-length",
        "content-type",
        "x-content-type-options",
        "x-industry-apis",
    ];
    for (key, status) in [
        (None, 401),
        (Some("not-a-key"), 401),
        (Some(ELSEWHERE_KEY), 403),
    ] {
        for (method, path, body) in [
            ("POST", "", r#"{"text":"x"}"#),
            ("GET", answer.as_str(), ""),
            ("GET", "/no-number", ""),
        ] {
            let mut told = Vec::new();
            for f in [FACTORY, "no-such"] {
                let mut got = s.sender_told(method, (f, path), key, body).await;
                got.headers.remove("date");
                assert_eq!(got.status, status, "{method} {f} {key:?}: {got:?}");
                let mut names: Vec<_> = got.headers.keys().map(|n| n.as_str()).collect();
                names.sort_unstable();
                // The port closes the connection of a sender it knows.
                let of_a_sender = names.contains(&"connection");
                assert_eq!(of_a_sender, status == 403, "{method} {f} {key:?}");
                names.retain(|n| *n != "connection");
                assert_eq!(names, REFUSED, "{method} {f} {key:?}");
                told.push((got.headers, got.body));
            }
            assert_eq!(told[0], told[1], "{method} {path} {key:?}");
        }
    }
    assert_eq!(sent(&s).len(), 1);
}

#[tokio::test]
async fn a_message_is_at_most_8_kib() {
    let s = rig().await;
    let (status, _) = s.message(Some(KEY), &"x".repeat(MESSAGE_MAX + 1)).await;
    assert_eq!(status, 413);
    assert!(s.session.got().is_empty());
    let (status, _) = s.message(Some(KEY), &"x".repeat(MESSAGE_MAX)).await;
    assert_eq!(status, 202);
    assert_eq!(s.message(Some(KEY), "  ").await.0, 400);
}

#[tokio::test]
async fn a_good_message_is_202_with_its_id_a_sender_line_and_a_sender_input() {
    let s = rig().await;
    let (status, body) = s.message(Some(KEY), "hold #12 for the release").await;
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
    let s = rig().await;
    for i in 0..MESSAGES_PER_HOUR {
        assert_eq!(s.message(Some(KEY), &format!("m{i}")).await.0, 202, "{i}");
    }
    assert_eq!(s.message(Some(KEY), "one more").await.0, 429);
    assert_eq!(sent(&s).len(), MESSAGES_PER_HOUR);
}

#[tokio::test]
async fn a_message_while_a_person_holds_control_is_taken_and_they_keep_it() {
    let s = rig().await;
    assert_eq!(s.say("w1", "first").await.0, 200);
    let (status, _) = s.message(Some(KEY), "hold #12").await;
    assert_eq!(status, 202);
    assert_eq!(sent(&s).len(), 1);
    // Viewer 1 still has control: another window is refused, they are not.
    let (status, body) = s.say("w2", "second").await;
    assert_eq!(status, 423);
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(answer["holder"], "Viewer 1");
    assert_eq!(s.say("w1", "third").await.0, 200);
}

/// A sender signs nobody in: its key opens its messages, with no person, and
/// a call of the chat with no person is refused.
#[tokio::test]
async fn the_message_route_stands_outside_the_sign_in_and_nothing_else_does() {
    let s = rig().await;
    let (status, body) = s.message(Some(KEY), "hold #12").await;
    assert_eq!(status, 202);
    assert_eq!(s.message(None, "hold #12").await.0, 401);
    // Its answer is read the same way.
    let id = body["id"].as_i64().unwrap().to_string();
    assert_eq!(s.answer(Some(KEY), &id).await.0, 200);
    assert_eq!(s.answer(None, &id).await.0, 401);
    let bearer = format!("Bearer {KEY}");
    let with = [("x-viewer", "w1"), ("authorization", bearer.as_str())];
    let path = format!("/api/{FACTORY}/say");
    let say = r#"{"text":"hello"}"#;
    let got = s.doors.ask(("POST", CHAT, &path), None, &with, say).await;
    assert_eq!(got.refusal(), (401, "sign-in".to_owned()));
    assert_eq!(sent(&s).len(), 1);
    assert!(!s.session.got().iter().any(|i| matches!(i, Input::Admin(_))));
}

#[tokio::test]
async fn a_message_is_waiting_until_its_turn_ends_and_then_answered() {
    let s = rig().await;
    let (_, body) = s.message(Some(KEY), "is #12 held?").await;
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
    let s = rig().await;
    let (_, body) = s.message(Some(KEY), "is #12 held?").await;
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
    let s = rig().await;
    let base = json!({ "text": "a message at the cap" });
    let of = async |size: usize| {
        let body = padded(base.clone(), size).to_string();
        s.sender("POST", (FACTORY, ""), Some(KEY), &body).await
    };
    let (status, v) = of(BODY_MAX + 1).await;
    assert_eq!(status, 413, "one byte past the cap: {v}");
    assert_eq!(v["title"], "the request is too big");
    let (status, v) = of(BODY_MAX).await;
    assert_ne!(status, 413, "the cap itself passes: {v}");
}

/// At the port a path that climbs, or that hides a slash or a dot, is refused
/// before its key is looked at. Caddy, in front of it, reads the cleaned one.
#[tokio::test]
async fn a_raw_path_that_climbs_or_hides_a_slash_is_400_before_any_route() {
    let s = rig().await;
    let bearer = format!("Bearer {KEY}");
    for (host, path) in [
        (CHAT, "/api/acme-web/messages/..%2F..%2Fannex%2Fa"),
        (CHAT, "/api/acme-web/messages/%2e%2E"),
        (CHAT, "/api/acme-web/messages/a%252fb"),
        (LANDING, "/annex/obeya/../api/acme-web/messages"),
        (LANDING, "/annex/obeya/./who"),
        (LANDING, "/annex/obeya/%2e%2e/auth/x"),
        (LANDING, "/annex/obeya/%2E%2E/auth/x"),
        (LANDING, "/annex/obeya/a%2fb"),
        (LANDING, "/annex/obeya/who%25"),
        (LANDING, "/annex/obeya/."),
        (LANDING, "/annex/obeya/.."),
    ] {
        for with in [&[][..], &[("authorization", bearer.as_str())]] {
            let got = s.doors.at_the_port(("GET", host, path), with, "").await;
            assert_eq!(got.status, 400, "{path}: {got:?}");
        }
    }
    // A dot inside a segment is a name, not a climb.
    assert_eq!(s.answer(Some(KEY), "a.b").await.0, 404);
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

/// What a person reads whose message did not arrive in time.
const LATE: &str =
    "This did not arrive whole in time, and nothing was done with it. Send it again.";

/// A sender's message whose body stops coming is given up, and its connection
/// with it: the body has a time as the head has.
#[tokio::test(start_paused = true)]
async fn a_body_that_stops_coming_is_given_up() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let s = rig().await;
    let mut c = s.doors.port_line().await;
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

/// A press of a person whose body does not come whole is given up: nothing of
/// it is done, and the connection closes, so what came of the body is no
/// request of its own.
#[tokio::test]
async fn a_late_body_closes_its_connection_and_does_nothing() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let s = rig().await;
    let jules = &s.jules;
    let press = |length: usize| {
        format!(
            "POST /v1/f/{FACTORY}/say HTTP/1.1\r\nhost: ui.sock\r\n\
             x-industry-person: {jules}\r\nx-industry-viewer: wa\r\n\
             content-type: application/json\r\ncontent-length: {length}\r\n\r\n"
        )
    };
    let whole = r#"{"text": "hi"}"#;
    let inner = format!("{}{whole}", press(whole.len()));
    let mut c = s.doors.socket_line().await;
    let sent = format!("{}{inner}", press(5000));
    c.write_all(sent.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    let end = tokio::time::timeout(Duration::from_secs(30), c.read_to_end(&mut got));
    end.await.expect("the connection closes").unwrap();
    let said = String::from_utf8_lossy(&got);
    assert!(said.starts_with("HTTP/1.1 408 "), "{said}");
    assert!(said.contains("The press took too long."), "{said}");
    assert_eq!(said.matches("HTTP/1.1 ").count(), 1, "{said}");
    assert!(s.session.got().is_empty(), "nothing was said");
    // The press itself is a good one.
    let mut c = s.doors.socket_line().await;
    c.write_all(inner.as_bytes()).await.unwrap();
    let mut first = [0; 12];
    c.read_exact(&mut first).await.unwrap();
    assert_eq!(&first, b"HTTP/1.1 200");
    assert!(!s.session.got().is_empty(), "it was said");
}

/// The head of a sender's message of `length` bytes, and `body` after it in
/// single bytes `every` so often: what the port answers.
async fn slowly(length: usize, body: &str, every: Duration) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let s = rig().await;
    let c = s.doors.port_line().await;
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
    assert!(said.starts_with("HTTP/1.1 202 "), "{said}");
    let said = slowly(1000, &" ".repeat(1000), rests).await;
    assert!(said.starts_with("HTTP/1.1 400 "), "{said}");
    assert!(said.contains(LATE), "{said}");
}

// --- What still asks the old web server ---------------------------------------

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

/// The person's session token the credential port answers for the good
/// code.
const SIGNIN_TOKEN: &str = "gho_jules_signin_session";

/// The fake of the credential port for the sign-in's tests: it takes a
/// finished sign-in's code and answers the person's account, its id, and
/// their token with its true end. Never a web stub: nothing listens, no
/// request rides, and a code it was not given is refused before anything is
/// answered.
#[derive(Clone, Default)]
pub(crate) struct CredPort {
    /// The login and the token of who signs in, where it is not jules.
    who: Option<(&'static str, &'static str)>,
}

impl CredPort {
    pub(crate) fn of(login: &'static str, token: &'static str) -> CredPort {
        CredPort {
            who: Some((login, token)),
        }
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
        _back: &tehas_ports::WebLink,
    ) -> tehas_ports::Got<tehas_ports::SignedIn> {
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

/// The old web server, whose people sign in on `http`.
struct Server {
    addr: SocketAddr,
    _dir: TestDir,
}

async fn server() -> (Server, Arc<Auth>) {
    let dir = dir();
    let (_, _, _, app) = made(&dir).await;
    let sites = Sites {
        origin: format!("http://{LANDING}"),
    };
    let auth = Arc::new(Auth::new(sites).with_factories([FACTORY.to_owned()]));
    app.sign_in_with(Arc::clone(&auth));
    app.sign_in_via("client-id".into());
    app.credential_via(Arc::new(CredOpener(CredPort::default())));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(app.serve(listener));
    (Server { addr, _dir: dir }, auth)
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
        req = req.header("origin", format!("http://{host}"));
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
    let (s, auth) = server().await;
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

/// The port and the case of a name are set aside, and a closing dot. A name of
/// the machine itself is no site's.
#[tokio::test]
async fn a_site_s_name_has_one_meaning_however_it_is_written() {
    let (s, _auth) = server().await;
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
