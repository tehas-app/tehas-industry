//! The passes of workshop-sync's watch that need the App itself: the token
//! panel the usage pass keeps, drawn by the App, and a queue pass for the
//! tests of the pages to press on after. The passes' own tests run on
//! workshop-sync's in-memory `Hub`.

use mcp::FactoryTool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use settings::Tickets;
use testing::TestDir;
use testing::fake_mcp;
use tokio::sync::broadcast;
use workshop::web::App;
use workshop_sync::Store;
use workshop_sync::{Gate, Watched};

use crate::support::FACTORY;

/// Workshop's App login as the settings name it; GitHub's events name it
/// `acme-workshop`.
const APP_LOGIN: &str = "acme-workshop[bot]";

/// A factory's start order as the gate would answer: its features, and an
/// order that holds what it was sent, which it keeps.
struct FakeOrders {
    features: Vec<&'static str>,
    asked: Arc<Mutex<Vec<Vec<u64>>>>,
}

impl workshop_sync::Orders for FakeOrders {
    fn api(&self) -> workshop_sync::ticket_chat::Fut<'_, factory_api::Api> {
        let json = json!({"api": 1, "repo": "acme/acme-web", "features": self.features});
        Box::pin(
            async move { factory_api::Api::parse(&json.to_string()).map_err(|e| e.to_string()) },
        )
    }
    fn set<'a>(
        &'a self,
        issues: &'a [u64],
    ) -> workshop_sync::ticket_chat::Fut<'a, factory_api::OrderShow> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(issues.to_vec());
            let json = json!({"api": 1, "state": "ok", "issues": issues, "only": true,
                              "reason": "industry queue"});
            factory_api::OrderShow::parse(&json.to_string()).map_err(|e| e.to_string())
        })
    }
    fn clear(&self) -> workshop_sync::ticket_chat::Fut<'_, factory_api::OrderShow> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(Vec::new());
            let json = json!({"api": 1, "state": "none"});
            factory_api::OrderShow::parse(&json.to_string()).map_err(|e| e.to_string())
        })
    }
}

/// The start order of a factory with `features`, and what it was sent.
fn ordering(features: Vec<&'static str>) -> (workshop_sync::Ordering, Arc<Mutex<Vec<Vec<u64>>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let orders = FakeOrders {
        features,
        asked: Arc::clone(&asked),
    };
    (workshop_sync::Ordering::new(Arc::new(orders)), asked)
}

struct Setup {
    _dir: TestDir,
    app: Arc<App>,
}

/// An App of one factory with no session, its store in a directory of its
/// own.
fn setup() -> Setup {
    let d = TestDir::new("chat-watch");
    let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(64);
    let app = App::new(store, notify, Vec::new());
    Setup { _dir: d, app }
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

fn gate_running(script: &str) -> Gate {
    Gate {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.to_owned(), "sh".into()],
    }
}

async fn panel_says(s: &Setup, gate: Gate, words: &'static str) {
    let task = tokio::spawn(workshop_sync::keep_usage(
        s.app.clone(),
        gate,
        FACTORY.to_owned(),
    ));
    let said = async {
        while !s.app.usage_json().await["panel"]
            .as_str()
            .is_some_and(|p| p.contains(words))
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let said = tokio::time::timeout(Duration::from_secs(10), said).await;
    said.expect(words);
    task.abort();
}

#[tokio::test]
async fn a_gate_that_refuses_usage_reads_as_not_available() {
    let s = setup();
    panel_says(&s, gate_running("exit 77"), "Token use is not available.").await;
}

#[tokio::test]
async fn a_gate_that_prints_something_else_reads_as_not_available() {
    let s = setup();
    let gate = gate_running(r#"echo '{"at":1}'"#);
    panel_says(&s, gate, "Token use is not available.").await;
}

/// An answer of the right form with a time that is none was an answer: the
/// page may not say that the gate gave none.
#[tokio::test]
async fn an_answer_the_pages_cannot_read_is_kept_as_unreadable() {
    let s = setup();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/usage.json");
    let mut used: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    used["at"] = json!("no time");
    let gate = gate_running(&format!("cat <<'END'\n{used}\nEND"));
    panel_says(&s, gate, "Token use is not available.").await;
    let failed = s.app.board().usage.lock().unwrap().failed;
    let kind = failed.expect("it failed").kind;
    assert_eq!(kind, workshop_sync::FailureKind::Unreadable);
}

/// The time a pass keeps, of a good read and of a failed one, is the one the
/// read began at: the pages count the age from there.
#[tokio::test]
async fn a_pass_keeps_the_time_of_its_read() {
    let s = setup();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/usage.json");
    let missing = s._dir.path().join("no-memory.db");
    let folder = s._dir.path().to_owned();
    for (gate, memory, good) in [
        (
            gate_running(&format!("cat {}", path.display())),
            missing,
            true,
        ),
        (gate_running("exit 1"), folder, false),
    ] {
        let before = net::now();
        let usage = workshop_sync::keep_usage(s.app.clone(), gate, FACTORY.to_owned());
        let activity = workshop_sync::keep_activity(s.app.clone(), memory);
        let passes = [tokio::spawn(usage), tokio::spawn(activity)];
        let times = || {
            let usage = s.app.board().usage.lock().unwrap();
            let activity = s.app.board().activity.lock().unwrap();
            if good {
                let used = usage.last.as_ref().map(|(_, at)| *at);
                [used, activity.last.as_ref().map(|(_, at)| *at)]
            } else {
                [usage.failed.map(|f| f.at), activity.failed.map(|f| f.at)]
            }
        };
        until("both reads", || times().iter().all(Option::is_some)).await;
        passes.iter().for_each(tokio::task::JoinHandle::abort);
        let during = before..=net::now();
        for at in times().into_iter().flatten() {
            assert!(during.contains(&at), "good {good}: {at} not in {during:?}");
        }
    }
}

#[tokio::test]
async fn keep_usage_keeps_what_the_gate_printed() {
    let s = setup();
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/usage.json");
    let gate = gate_running(&format!("cat {}", fixture.display()));
    panel_says(&s, gate, "Through the gateway").await;
    assert_eq!(s.app.usage_json().await["unreadable"], 0);
}

/// One queue pass of `acme-web` on `app` and `store`, a managed factory
/// whose `tehas api --json` lists `features`, synced against the fake
/// GitHub's `ticket-pages.json`: what the pass tells the App, for a test of
/// another module to press on after it, and whether the pass went through.
pub(crate) async fn pass_on(
    app: &App,
    store: &Store,
    features: Vec<&'static str>,
) -> Result<(), String> {
    let pages: Vec<Value> = serde_json::from_str(include_str!(
        "../../../workshop-sync/tests/fixtures/ticket-pages.json"
    ))
    .unwrap();
    let world = tehas_ports::fake::World::new();
    for page in &pages {
        for issue in page["data"]["repository"]["issues"]["nodes"]
            .as_array()
            .unwrap()
        {
            crate::ports_fake::put(&world, issue);
        }
    }
    pass_over(app, store, features, &world).await
}

/// [`pass_on`] synced against `world`.
pub(crate) async fn pass_over(
    app: &App,
    store: &Store,
    features: Vec<&'static str>,
    world: &tehas_ports::fake::World,
) -> Result<(), String> {
    let fake = fake_mcp::start(fake_mcp::Script::default().tool(
        FactoryTool::Status.name(),
        json!({"status": "pass", "repo": "acme/acme-web", "cycles": []}),
    ));
    let queue = workshop_sync::open_work::QueueSite {
        site: Arc::new(tehas_ports::fake::FakeSite::new(world)),
        me: workshop_sync::open_work::Me::known(),
        holders: Default::default(),
    };
    let (ordering, _) = ordering(features);
    let watched = Watched {
        name: FACTORY.into(),
        repo: "acme/acme-web".into(),
        project: FACTORY.into(),
        lanes: 2,
        reserved: Default::default(),
        markers: ["acme-owner".to_owned()].into(),
        tickets: Tickets::Managed,
        milestones: settings::Milestones::Industry,
        login: APP_LOGIN.into(),
        mcp: Arc::new(mcp::Client::new(&fake.url, fake_mcp::KEY.into()).unwrap()),
        queue,
        ordering,
    };
    workshop_sync::queue_pass(app, store, &watched)
        .await
        .map(|_| ())
}
