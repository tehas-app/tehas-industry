use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use foreman::line::Kind;
use foreman::pacer::Input;
use foreman::store::Store;
use foreman::watch::{self, Gate, NO_WATCH, Watched};
use foreman::web::{App, Sink};
use serde_json::json;
use tokio::sync::broadcast;

#[path = "../../mcp/tests/fake/mod.rs"]
mod fake_mcp;

const FACTORY: &str = "acme-web";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "chat-watch-{}-{}",
        process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

#[derive(Default)]
struct Double(Mutex<Vec<Input>>);

impl Sink for Double {
    fn input(&self, i: Input) {
        self.0.lock().unwrap().push(i);
    }
}

struct Setup {
    _dir: Dir,
    store: Arc<Store>,
    app: Arc<App>,
    session: Arc<Double>,
    watched: Arc<Watched>,
    _fake: fake_mcp::Fake,
}

fn setup(script: fake_mcp::Script) -> Setup {
    let d = dir();
    let store = Arc::new(Store::open(&d.0.join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(64);
    let session = Arc::new(Double::default());
    let sink: Arc<dyn Sink> = session.clone();
    let app = App::new(store.clone(), notify, vec![(FACTORY.to_string(), sink)]);
    let fake = fake_mcp::start(script);
    let watched = Arc::new(Watched {
        name: FACTORY.into(),
        repo: "acme/acme-web".into(),
        lanes: 1,
        reserved: Default::default(),
        markers: Default::default(),
        mcp: Arc::new(mcp::Client::new(&fake.url, fake_mcp::KEY.into()).unwrap()),
    });
    Setup {
        _dir: d,
        store,
        app,
        session,
        watched,
        _fake: fake,
    }
}

impl Setup {
    fn start(&self) -> tokio::task::JoinHandle<()> {
        let sink: Arc<dyn Sink> = self.session.clone();
        tokio::spawn(watch::watch(
            self.app.clone(),
            self.store.clone(),
            self.watched.clone(),
            sink,
        ))
    }
}

async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
}

fn events() -> fake_mcp::Script {
    fake_mcp::Script::default().tool(
        "factory_events",
        json!({"events": [{"cursor": "c2", "kind": "cycle.ended", "issue": 7}], "next": "c2"}),
    )
}

#[tokio::test]
async fn a_repeated_routine_line_reaches_the_session_once() {
    let held = json!({"kind": "skip", "text": "skip #5: parked"});
    let done = json!({"kind": "done", "text": "done #7"});
    let s = setup(fake_mcp::Script::default().tool(
        "factory_events",
        json!({"events": [held, held, done], "next": "c2"}),
    ));
    s.store.set_cursor(FACTORY, "c1").unwrap();
    let task = s.start();
    until("the cursor to move", || {
        s.store.cursor(FACTORY).unwrap().as_deref() == Some("c2")
    })
    .await;
    task.abort();
    let got = s.session.0.lock().unwrap().clone();
    assert_eq!(got.len(), 2, "{got:?}");
}

#[tokio::test]
async fn events_after_the_cursor_reach_the_session() {
    let s = setup(events());
    s.store.set_cursor(FACTORY, "c1").unwrap();
    let task = s.start();
    until("the cursor to move", || {
        s.store.cursor(FACTORY).unwrap().as_deref() == Some("c2")
    })
    .await;
    task.abort();
    let got = s.session.0.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    let Input::Event(e) = &got[0] else {
        panic!("{got:?}")
    };
    let e: serde_json::Value = serde_json::from_str(e).unwrap();
    assert_eq!(e["issue"], 7);
}

#[tokio::test]
async fn a_done_reaches_the_session_as_done() {
    let s = setup(fake_mcp::Script::default().tool(
        "factory_events",
        json!({"events": [
            {"cursor": "c2", "kind": "start", "issue": 8},
            {"cursor": "c3", "kind": "done", "issue": 7},
        ], "next": "c3"}),
    ));
    s.store.set_cursor(FACTORY, "c1").unwrap();
    let task = s.start();
    until("the cursor to move", || {
        s.store.cursor(FACTORY).unwrap().as_deref() == Some("c3")
    })
    .await;
    task.abort();
    let got = s.session.0.lock().unwrap().clone();
    assert!(
        matches!(&got[..], [Input::Event(_), Input::Done(_)]),
        "{got:?}"
    );
    let Input::Done(e) = &got[1] else {
        unreachable!()
    };
    let e: serde_json::Value = serde_json::from_str(e).unwrap();
    assert_eq!(e["issue"], 7);
}

#[tokio::test]
async fn first_read_only_takes_the_cursor() {
    let s = setup(events());
    let task = s.start();
    until("the cursor to be kept", || {
        s.store.cursor(FACTORY).unwrap().is_some()
    })
    .await;
    task.abort();
    assert!(s.session.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn no_events_tool_is_one_note_and_no_event() {
    let s = setup(fake_mcp::Script::default().tool("factory_status", json!({"status": "pass"})));
    let task = s.start();
    until("the note", || {
        s.store
            .since(FACTORY, 0, 10)
            .unwrap()
            .iter()
            .any(|(_, l)| l.kind == Kind::Note && l.text == NO_WATCH)
    })
    .await;
    task.abort();
    assert_eq!(s.store.since(FACTORY, 0, 10).unwrap().len(), 1);
    assert!(s.session.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn gate_status_is_asked_for_as_json() {
    let gate = Gate {
        program: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            r#"printf '{"asked":"%s %s"}' "$1" "$2""#.into(),
            "sh".into(),
        ],
    };
    let v = watch::status_once(&gate).await.unwrap();
    assert_eq!(v, json!({"asked": "status --json"}));

    let refused = Gate {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), "exit 77".into(), "sh".into()],
    };
    assert!(watch::status_once(&refused).await.is_err());
    let not_json = Gate {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), "echo hello".into(), "sh".into()],
    };
    assert!(watch::status_once(&not_json).await.is_err());
}

#[tokio::test]
async fn gate_usage_is_asked_for_as_json() {
    let gate = Gate {
        program: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            r#"printf '{"asked":"%s %s"}' "$1" "$2""#.into(),
            "sh".into(),
        ],
    };
    let v = watch::usage_once(&gate).await.unwrap();
    assert_eq!(v, json!({"asked": "usage --json"}));
}

fn gate_running(script: &str) -> Gate {
    Gate {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.to_owned(), "sh".into()],
    }
}

async fn panel_says(s: &Setup, gate: Gate, words: &'static str) {
    let task = tokio::spawn(watch::keep_usage(s.app.clone(), gate));
    let app = s.app.clone();
    until(words, move || {
        app.usage_json()["panel"]
            .as_str()
            .is_some_and(|p| p.contains(words))
    })
    .await;
    task.abort();
}

#[tokio::test]
async fn a_gate_that_refuses_usage_reads_as_not_available() {
    let s = setup(fake_mcp::Script::default());
    panel_says(&s, gate_running("exit 77"), "Token use is not available.").await;
}

#[tokio::test]
async fn a_gate_that_prints_something_else_reads_as_not_available() {
    let s = setup(fake_mcp::Script::default());
    let gate = gate_running(r#"echo '{"at":1}'"#);
    panel_says(&s, gate, "Token use is not available.").await;
}

#[tokio::test]
async fn keep_usage_keeps_what_the_gate_printed() {
    let s = setup(fake_mcp::Script::default());
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/usage.json");
    let gate = gate_running(&format!("cat {}", fixture.display()));
    panel_says(&s, gate, "Through the gateway").await;
    assert_eq!(s.app.usage_json()["unreadable"], 0);
}
