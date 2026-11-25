use mcp::FactoryTool;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use queue::ticket::{Source, Ticket};
use serde_json::{Value, json};
use settings::Tickets;
use tehas_ports::fake::{BoardOp, FakeSite, Fault, Faulty, Op, World};
use tehas_ports::{Pool, Site};
use testing::TestDir;
use tokio::sync::broadcast;
use workshop_sessions::line::Kind;
use workshop_sessions::pacer::Input;
use workshop_sessions::scrub::Scrub;
use workshop_sessions::session::Sink;
use workshop_sync::achievements;
use workshop_sync::github::{self, QueueSite};
use workshop_sync::store::Store;
use workshop_sync::watch::{self, Gate, Hub as _, NO_WATCH, Watched};

use crate::support::{self, Hubbed};

use github_client::fake;
use testing::fake_mcp;

/// A well-formed App key for the fake GitHub API: it checks the JWT's shape,
/// not its signature.
const FAKE_PEM: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");

const FACTORY: &str = "acme-web";
/// Workshop's App login as the settings name it; GitHub's events name it
/// `acme-workshop`.
const APP_LOGIN: &str = "acme-workshop[bot]";

fn dir() -> TestDir {
    TestDir::new("chat-watch")
}

/// A factory's start order as the gate would answer: its features, and an
/// order that holds what it was sent, which it keeps.
struct FakeOrders {
    features: Vec<&'static str>,
    asked: Arc<Mutex<Vec<Vec<u64>>>>,
}

impl workshop_sync::ports::Orders for FakeOrders {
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
        // A clear is recorded as no issues sent: what these tests ask is which
        // issues the watch handed the factory, not which verb did it.
        Box::pin(async move {
            self.asked.lock().unwrap().push(Vec::new());
            let json = json!({"api": 1, "state": "none"});
            factory_api::OrderShow::parse(&json.to_string()).map_err(|e| e.to_string())
        })
    }
}

/// The start order of a factory with `features`, and what it was sent.
fn ordering(features: Vec<&'static str>) -> (watch::Ordering, Arc<Mutex<Vec<Vec<u64>>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let orders = FakeOrders {
        features,
        asked: Arc::clone(&asked),
    };
    (watch::Ordering::new(Arc::new(orders)), asked)
}

/// Every feature industry needs, as a tehas 2.0 factory lists them.
const NEEDED_FEATURES: [&str; factory_api::NEEDED.len()] = factory_api::NEEDED;

#[derive(Default)]
struct Double(Mutex<Vec<Input>>);

impl Sink for Double {
    fn input(&self, i: Input) {
        self.0.lock().unwrap().push(i);
    }
}

struct Setup {
    _dir: TestDir,
    store: Arc<Store>,
    app: Arc<Hubbed>,
    session: Arc<Double>,
    watched: Arc<Watched>,
    _fake: fake_mcp::Fake,
    /// The World the factory's tickets are read from through its queue site.
    world: World,
}

/// The number of a ticket the board read.
fn number(item: &tehas_ports::WorkItem) -> u64 {
    github::number_of(&item.ticket.digest.key).unwrap()
}

/// A ticket as the board reads it, with only its number: what a pass kept.
fn kept_item(n: u64) -> tehas_ports::WorkItem {
    support::item(&json!({"number": n, "title": "kept", "state": "CLOSED"}))
}

/// A World of the closed issues of 1.x closed-issues `pages`, each closed at
/// its `closedAt`, as the board's `closed_work` reads them.
fn closed_world(pages: &[Value]) -> World {
    let world = World::new();
    let then = world.now();
    for v in support::issues_of_pages(pages) {
        if let Some(at) = support::at_of(&v["closedAt"]) {
            world.set_now(at);
        }
        support::put(&world, &v);
    }
    world.set_now(then);
    world
}

/// The queue site of `world`, its closed tickets' read answering `fault`
/// once `after` reads went through.
fn site_of(world: &World, fault: Option<(Fault, u32)>) -> QueueSite {
    let site: Arc<dyn Site> = match fault {
        None => Arc::new(FakeSite::new(world)),
        Some((f, after)) => Arc::new(
            Faulty::new(FakeSite::new(world))
                .on(Op::Board(BoardOp::ClosedWork), f)
                .after(after),
        ),
    };
    QueueSite::new(site, None)
}

/// A closed-issue read that fails keeps the issues of the pass before, and
/// says the read failed and when, rather than showing nothing.
#[tokio::test]
async fn a_closed_issue_read_that_fails_keeps_the_issues_of_the_pass_before() {
    // GitHub answers the first read and fails the second.
    let s = setup_on(
        fake_mcp::Script::default(),
        closed_world(&closed_pages_this_week()),
        Some((Fault::Unreachable, 1)),
    );
    let gate = gate_running(r#"echo '{"api":1,"lines":[]}'"#);
    watch::achievements_pass(
        &*s.app,
        Some(&gate),
        &s.watched,
        &Scrub::default(),
        &mut Default::default(),
    )
    .await;
    let kept = s.app.board().achievements_view(FACTORY).unwrap();
    assert_eq!(kept.closed.as_ref().unwrap().issues().len(), 4);
    assert_eq!(kept.closed.as_ref().unwrap().failure(), None);

    watch::achievements_pass(
        &*s.app,
        Some(&gate),
        &s.watched,
        &Scrub::default(),
        &mut Default::default(),
    )
    .await;
    let kept = s.app.board().achievements_view(FACTORY).unwrap();
    let closed = kept.closed.as_ref().unwrap();
    assert_eq!(
        closed.issues().len(),
        4,
        "the issues of the pass before are kept"
    );
    let (why, at) = closed.failure().cloned().unwrap();
    assert!(why.contains("could not be reached"), "{why}");
    assert!(at >= kept.history_at.unwrap().max(0), "{at}");
    // The history of the same pass still reads: the panel keeps its hours.
    assert_eq!(kept.history.as_ref().unwrap().failure(), None);
}

/// Without `[archive]` the pass has no gate to read the history through: it
/// reads the closed issues alone and keeps no history, read or failed, so
/// the panel never says a history read failed.
#[tokio::test]
async fn a_pass_with_the_history_off_reads_the_closed_issues_alone() {
    let s = setup_with(fake_mcp::Script::default(), Some(closed_pages_this_week()));
    watch::achievements_pass(
        &*s.app,
        None,
        &s.watched,
        &Scrub::default(),
        &mut Default::default(),
    )
    .await;
    let kept = s.app.board().achievements_view(FACTORY).unwrap();
    assert_eq!(kept.closed.as_ref().unwrap().issues().len(), 4);
    assert_eq!(kept.closed.as_ref().unwrap().failure(), None);
    assert_eq!(kept.history, None);
    assert_eq!(kept.history_at, None);
}

fn setup(script: fake_mcp::Script) -> Setup {
    setup_with(script, None)
}

/// The same, with the board answering `closed`, 1.x closed-issues pages,
/// for the closed tickets' read; with none, that read fails as GitHub
/// unreachable.
fn setup_with(script: fake_mcp::Script, closed: Option<Vec<Value>>) -> Setup {
    match closed {
        Some(pages) => setup_on(script, closed_world(&pages), None),
        None => setup_on(script, World::new(), Some((Fault::Unreachable, 0))),
    }
}

/// The same, over `world`, with the closed tickets' read answering `fault`
/// once its reads let through went.
fn setup_on(script: fake_mcp::Script, world: World, fault: Option<(Fault, u32)>) -> Setup {
    let d = dir();
    let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(64);
    let session = Arc::new(Double::default());
    let sink: Arc<dyn Sink> = session.clone();
    let app = Hubbed::new(store.clone(), notify, vec![(FACTORY.to_string(), sink)]);
    let fake = fake_mcp::start(script);
    let watched = Arc::new(Watched {
        name: FACTORY.into(),
        repo: "acme/acme-web".into(),
        project: FACTORY.into(),
        lanes: 1,
        reserved: Default::default(),
        markers: Default::default(),
        tickets: Tickets::Labels,
        milestones: settings::Milestones::Industry,
        login: APP_LOGIN.into(),
        mcp: Arc::new(mcp::Client::new(&fake.url, fake_mcp::KEY.into()).unwrap()),
        queue: site_of(&world, fault),
        ordering: ordering(NEEDED_FEATURES.to_vec()).0,
        // One factory of one: the achievements spread is not what these tests
        // read, and the pass itself is called directly.
        index: 0,
        of: 1,
    });
    Setup {
        _dir: d,
        store,
        app,
        session,
        watched,
        _fake: fake,
        world,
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

/// The closed issues fixture with each close moved into the last few days.
/// The read keeps only the closes in its window, and a pass reads its window
/// off the real clock, so the fixture's fixed dates would age out of it.
fn closed_pages_this_week() -> Vec<Value> {
    let mut pages: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/closed-issues-pages.json")).unwrap();
    let now = chrono::Utc::now();
    let mut hours = 0;
    for page in &mut pages {
        let nodes = page["data"]["repository"]["issues"]["nodes"]
            .as_array_mut()
            .unwrap();
        for node in nodes {
            hours += 6;
            let at = now - chrono::Duration::hours(hours);
            node["closedAt"] = json!(at.format("%Y-%m-%dT%H:%M:%SZ").to_string());
        }
    }
    pages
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
        FactoryTool::Events.name(),
        json!({"events": [{"cursor": "c2", "kind": "cycle.ended", "issue": 7}], "next": "c2"}),
    )
}

#[tokio::test]
async fn a_repeated_routine_line_reaches_the_session_once() {
    let held = json!({"kind": "skip", "text": "skip #5: parked"});
    let done = json!({"kind": "done", "text": "done #7"});
    let s = setup(fake_mcp::Script::default().tool(
        FactoryTool::Events.name(),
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
        FactoryTool::Events.name(),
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
    let s = setup(
        fake_mcp::Script::default().tool(FactoryTool::Status.name(), json!({"status": "pass"})),
    );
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

fn gate_running(script: &str) -> Gate {
    Gate {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.to_owned(), "sh".into()],
    }
}

/// One pass of the achievements reads with the gate printing `answer`: the
/// reason the read failed, or `None` when the gate's answer read. A test that
/// needs what was kept reads it back from the panel, which is what the pass
/// itself keeps - there is no second reading of the body here. The answer is
/// written to a file of the test's own and printed from there: the gate is a
/// shell, and a shell would take `{"a":1,"b":2}` apart as brace expansion
/// before it reached workshop.
async fn pass_of(s: &Setup, answer: &str) -> Result<(), String> {
    let dir = testing::TestDir::new("workshop-history");
    let path = dir.join("answer.json");
    std::fs::write(&path, answer).expect("the answer is written");
    let gate = gate_running(&format!("cat {}", shell_quote(&path.display().to_string())));
    // The read of a pass, so what a test asserts is what the pass keeps.
    let got = gate_client::factory_history(&gate, &s.watched.project)
        .await
        .map(achievements::Lines::of);
    match got {
        Ok(lines) => {
            s.app.board().history_read(&s.watched.name, lines, 0);
            Ok(())
        }
        Err(e) => {
            s.app.board().history_failed(&s.watched.name, e.clone(), 0);
            Err(e)
        }
    }
}

/// `s` quoted for the shell, so a path is one word whatever it holds.
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r#"'\''"#))
}

// --- the achievements reads ---------------------------------------------------

/// The same read through a pass: what the panel keeps is the failure, and the
/// `none` flag stays false, so the page never says "no history" for a factory
/// whose read broke.
#[tokio::test]
async fn a_history_answer_of_another_api_version_is_kept_as_a_failure() {
    let s = setup(fake_mcp::Script::default());
    s.app.board().history_read(
        FACTORY,
        crate::support::history_lines(vec![json!({"kind": "work", "issue": 7})], false),
        100,
    );
    pass_of(&s, r#"{"api":2,"lines":null}"#).await.unwrap_err();
    let kept = s.app.board().achievements_view(FACTORY).unwrap();
    let history = kept.history.as_ref().unwrap();
    let (why, _) = history.failure().cloned().expect("the read failed");
    assert!(why.contains("workshop reads"), "{why}");
    assert!(
        !history.none(),
        "a read that broke is not a factory with no history"
    );
    assert_eq!(history.lines().len(), 1, "and the last lines are kept");
    assert_eq!(history.lines()[0].issue, 7);
}

#[tokio::test]
async fn keep_achievements_keeps_what_github_and_the_gate_gave() {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/history.json");
    let s = setup_with(fake_mcp::Script::default(), Some(closed_pages_this_week()));
    let task = tokio::spawn(watch::keep_achievements(
        s.app.clone(),
        Some(gate_running(&format!("cat {}", fixture.display()))),
        s.watched.clone(),
        Scrub::default(),
    ));
    until("the closed issues", || {
        s.app
            .board()
            .achievements_view(FACTORY)
            .is_some_and(|f| f.closed.as_ref().is_some_and(|c| c.issues().len() == 4))
    })
    .await;
    until("the history lines", || {
        s.app
            .board()
            .achievements_view(FACTORY)
            .is_some_and(|f| f.history.as_ref().is_some_and(|l| l.lines().len() == 5))
    })
    .await;
    task.abort();
    let kept = s.app.board().achievements_view(FACTORY).unwrap();
    assert_eq!(kept.closed.as_ref().unwrap().failure(), None);
    assert_eq!(kept.history.as_ref().unwrap().failure(), None);
    assert!(!kept.history.as_ref().unwrap().none());
    assert!(kept.closed_at.is_some() && kept.history_at.is_some());
    // The closed issues are those of the window, with what a card reads, and
    // the lines are those the gate printed.
    let numbers: Vec<u64> = kept
        .closed
        .as_ref()
        .unwrap()
        .issues()
        .iter()
        .map(number)
        .collect();
    assert!(numbers.contains(&20), "{numbers:?}");
    assert_eq!(
        kept.closed.as_ref().unwrap().since(),
        Some(achievements::since(kept.closed_at.unwrap()))
    );
    assert_eq!(kept.history.as_ref().unwrap().lines()[0].issue, 21);
    // The reads of every factory are what the landing page's panel is drawn
    // from, so they reach it as well as the per-factory view.
    assert_eq!(s.app.board().achievements_kept().factories[FACTORY], kept);
}

/// A read that fails keeps the last cards and records the failure and its
/// time: the panel says the read failed and when, not that nothing was done.
#[tokio::test]
async fn a_failed_history_read_keeps_the_last_lines() {
    let s = setup(fake_mcp::Script::default());
    s.app.board().history_read(
        FACTORY,
        crate::support::history_lines(vec![json!({"kind": "work", "issue": 7})], false),
        100,
    );
    let task = tokio::spawn(watch::keep_achievements(
        s.app.clone(),
        Some(gate_running("exit 77")),
        s.watched.clone(),
        Scrub::default(),
    ));
    until("the failure", || {
        s.app
            .board()
            .achievements_view(FACTORY)
            .is_some_and(|f| f.history.as_ref().and_then(|l| l.failure()).is_some())
    })
    .await;
    task.abort();
    let kept = s.app.board().achievements_view(FACTORY).unwrap();
    let history = kept.history.as_ref().unwrap();
    assert_eq!(history.lines().len(), 1, "the last lines are kept");
    assert_eq!(history.lines()[0].issue, 7);
    let (why, at) = history.failure().cloned().unwrap();
    assert!(why.contains("exited 77"), "{why}");
    assert!(at >= 100, "{at}");
}

/// The readers' reasons name a verb or a status and never a request, and the
/// second layer of that rule is `Scrub`: what a pass logs and what the panel
/// keeps both have every known secret taken out of them, as a chat line does.
#[tokio::test]
async fn a_failed_read_records_its_reason_scrubbed() {
    let s = setup(fake_mcp::Script::default());
    let secret = "ghs_the_gate_printed_one_of_these";
    let scrub = Scrub::default();
    scrub.add(secret);
    // A gate that echoes a token in its own error line: the pass must keep the
    // reason of the read, not what the gate printed.
    let task = tokio::spawn(watch::keep_achievements(
        s.app.clone(),
        Some(gate_running(&format!(
            "echo 'the gate said {secret}'; exit 77"
        ))),
        s.watched.clone(),
        scrub,
    ));
    until("the failure", || {
        s.app
            .board()
            .achievements_view(FACTORY)
            .is_some_and(|f| f.history.as_ref().and_then(|l| l.failure()).is_some())
    })
    .await;
    task.abort();
    let why = s
        .app
        .board()
        .achievements_view(FACTORY)
        .unwrap()
        .history
        .unwrap()
        .failure()
        .unwrap()
        .0
        .clone();
    assert!(why.contains("exited 77"), "{why}");
    assert!(!why.contains(secret), "{why}");
}

/// The same for GitHub: a closed-issue read that fails keeps the last issues,
/// and the history of the same pass is untouched.
#[tokio::test]
async fn a_failed_closed_issue_read_keeps_the_last_issues() {
    let s = setup(fake_mcp::Script::default());
    s.app.board().closed_read(
        FACTORY,
        achievements::Closed::read(vec![kept_item(9)], 50),
        100,
    );
    let task = tokio::spawn(watch::keep_achievements(
        s.app.clone(),
        Some(gate_running(r#"echo '{"api":1,"lines":[]}'"#)),
        s.watched.clone(),
        Scrub::default(),
    ));
    until("the failure", || {
        s.app
            .board()
            .achievements_view(FACTORY)
            .is_some_and(|f| f.closed.as_ref().and_then(|c| c.failure()).is_some())
    })
    .await;
    task.abort();
    let kept = s.app.board().achievements_view(FACTORY).unwrap();
    let closed = kept.closed.as_ref().unwrap();
    assert_eq!(closed.issues().len(), 1, "the last issues are kept");
    assert_eq!(number(&closed.issues()[0]), 9);
    assert_eq!(closed.since(), Some(50));
    assert!(
        closed
            .failure()
            .unwrap()
            .0
            .contains("the closed tickets' read"),
        "{:?}",
        closed.failure()
    );
    // The other read of the same pass went through.
    assert_eq!(kept.history.as_ref().unwrap().failure(), None);
}

/// What the panel keeps of one factory's closed issues after a pass in which
/// the gate answered and GitHub did not: the closed-issue read fails in its own
/// way (these tests give it no GitHub to ask) and keeps what it had, so the two
/// reads never meet. `github_ran` says whether the pass reached that read.
async fn closed_read_kept_after_a_pass(s: &Setup, github_ran: bool) -> achievements::Closed {
    let kept = s.app.board().achievements_view(FACTORY).unwrap();
    let closed = kept.closed.clone().unwrap();
    if github_ran {
        assert!(closed.failure().unwrap().0.contains("could not be reached"));
    }
    closed
}

#[tokio::test]
async fn a_history_answer_with_no_lines_at_all_is_a_failed_read() {
    // One pass whose answer is `{"api":1}`, with no `lines` at all: not an
    // answer, so nothing is kept and the read is recorded as a failure. The
    // gate exits 0 for it, so the exit code alone would have read as success.
    let s = setup(fake_mcp::Script::default());
    s.app.board().closed_read(
        FACTORY,
        achievements::Closed::read(vec![kept_item(1)], 0),
        1000,
    );
    let err = pass_of(&s, r#"{"api":1}"#).await.unwrap_err();
    assert!(err.contains("workshop reads"), "{err}");
    let kept = s.app.board().achievements_view(FACTORY).unwrap();
    let history = kept.history.clone().unwrap();
    let (why, _) = history.failure().cloned().unwrap();
    assert!(why.contains("workshop reads"), "{why}");
    assert!(history.lines().is_empty());
    assert!(
        !history.none(),
        "a broken answer is not a factory with no history"
    );
    // The other read of the pass fails in its own way (this test gives it no
    // GitHub to ask) and keeps what it had: the two reads never meet.
    let closed = closed_read_kept_after_a_pass(&s, false).await;
    assert_eq!(
        closed.issues().len(),
        1,
        "the issues of the pass before are kept"
    );
}

/// A good answer of one pass stays when a later pass fails: the cards the
/// panel showed are the ones it keeps, with the failure beside them.
#[tokio::test]
async fn a_good_answer_of_one_pass_stays_when_the_next_fails() {
    let s = setup(fake_mcp::Script::default());
    s.app.board().closed_read(
        FACTORY,
        achievements::Closed::read(vec![kept_item(1)], 0),
        1000,
    );
    pass_of(&s, r#"{"api":1,"lines":[{"kind":"work","issue":3}]}"#)
        .await
        .expect("the gate's own answer reads");
    let kept = s.app.board().achievements_view(FACTORY).unwrap();
    assert_eq!(
        kept.history.as_ref().unwrap().failure(),
        None,
        "the answer of the first pass reads"
    );
    assert_eq!(kept.history.as_ref().unwrap().lines().len(), 1);
    pass_of(&s, r#"{"api":1}"#).await.unwrap_err();
    let history = s
        .app
        .board()
        .achievements_view(FACTORY)
        .unwrap()
        .history
        .clone()
        .unwrap();
    assert!(history.failure().unwrap().0.contains("workshop reads"));
    assert_eq!(
        history.lines().len(),
        1,
        "the lines of the pass before are kept"
    );
}

// --- ticket state ---

/// A watch of one factory whose queue is synced against the fake GitHub's
/// `ticket-pages.json`, its tickets kept as `tickets` says, with the store
/// at `db` so a test can open a second one.
fn setup_queue(tickets: Tickets, db: Option<PathBuf>) -> Setup {
    setup_queue_of(tickets, db, NEEDED_FEATURES.to_vec()).0
}

/// [`setup_queue`] of a factory with `features`, and the start orders it was
/// sent.
fn setup_queue_of(
    tickets: Tickets,
    db: Option<PathBuf>,
    features: Vec<&'static str>,
) -> (Setup, Arc<Mutex<Vec<Vec<u64>>>>) {
    setup_queue_faulty(tickets, db, features, None)
}

/// [`setup_queue_of`] whose reads of the open tickets answer `fault` for
/// the first `times` of them.
fn setup_queue_faulty(
    tickets: Tickets,
    db: Option<PathBuf>,
    features: Vec<&'static str>,
    fault: Option<(Fault, u32)>,
) -> (Setup, Arc<Mutex<Vec<Vec<u64>>>>) {
    let d = dir();
    let path = db.unwrap_or_else(|| d.path().join("chat.db"));
    let store = Arc::new(Store::open(&path).unwrap());
    let (notify, _) = broadcast::channel(64);
    let session = Arc::new(Double::default());
    let sink: Arc<dyn Sink> = session.clone();
    let app = Hubbed::new(store.clone(), notify, vec![(FACTORY.to_string(), sink)]);
    let fake = fake_mcp::start(fake_mcp::Script::default().tool(
        FactoryTool::Status.name(),
        json!({"status": "pass", "repo": "acme/acme-web", "cycles": [{"issue": 6, "running": true}]}),
    ));
    let pages: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/ticket-pages.json")).unwrap();
    let (queue, world) = support::queue_of(&support::issues_of_pages(&pages));
    let queue = match fault {
        None => queue,
        Some((f, times)) => QueueSite {
            site: Arc::new(
                Faulty::new(FakeSite::new(&world))
                    .on(Op::Board(BoardOp::OpenWork), f)
                    .times(times),
            ),
            kept: None,
            me: workshop_sync::github::Me::known(),
        },
    };
    let (ordering, asked) = ordering(features);
    let watched = Arc::new(Watched {
        name: FACTORY.into(),
        repo: "acme/acme-web".into(),
        project: FACTORY.into(),
        lanes: 2,
        reserved: Default::default(),
        markers: Default::default(),
        tickets,
        milestones: settings::Milestones::Industry,
        login: APP_LOGIN.into(),
        mcp: Arc::new(mcp::Client::new(&fake.url, fake_mcp::KEY.into()).unwrap()),
        queue,
        ordering,
        index: 0,
        of: 1,
    });
    let setup = Setup {
        _dir: d,
        store,
        app,
        session,
        watched,
        _fake: fake,
        world,
    };
    (setup, asked)
}

async fn queue_pass(s: &Setup) {
    watch::queue_pass(&*s.app, &s.store, &s.watched)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_labels_factory_gets_no_rows() {
    let (s, asked) = setup_queue_of(Tickets::Labels, None, NEEDED_FEATURES.to_vec());
    queue_pass(&s).await;
    for n in [2, 5, 7, 8] {
        assert_eq!(s.store.ticket(FACTORY, n).unwrap(), None, "#{n}");
    }
    assert!(s.store.tickets(FACTORY).unwrap().is_empty());
    // The queue still ran: the factory got its start order.
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_sync_records_who_set_a_label() {
    let s = setup_queue(Tickets::Managed, None);
    queue_pass(&s).await;
    let (state, history) = s.store.ticket(FACTORY, 2).unwrap().unwrap();
    assert_eq!(state, Ticket::Queued);
    assert_eq!(history.len(), 1, "{history:?}");
    let row = &history[0];
    assert_eq!(row.source, Source::Person("acme-owner".into()));
    assert_eq!(row.what, "acme-owner assigned this to be worked on");
    assert_eq!(row.before, "Not assigned");
    assert_eq!(row.after, "Assigned to be worked on");
    assert_eq!(row.at, 1_793_872_800, "2026-11-05T10:00:00Z");

    // A second sync of the same events adds no row.
    queue_pass(&s).await;
    let (_, again) = s.store.ticket(FACTORY, 2).unwrap().unwrap();
    assert_eq!(again, history);
}

/// The ranking goes to the factory as its start order, and no label of
/// order is written.
#[tokio::test]
async fn a_queue_pass_sends_the_start_order_and_writes_no_label() {
    let (s, asked) = setup_queue_of(Tickets::Managed, None, NEEDED_FEATURES.to_vec());
    queue_pass(&s).await;
    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains(&2), "{asked:?}");
    let writes = s.world.wrote();
    assert!(writes.is_empty(), "{writes:?}");
}

/// A factory whose tehas lacks a feature industry needs, `start-order` or
/// another, is older than industry manages: its queue waits and says why,
/// and nothing is sent or written.
#[tokio::test]
async fn a_factory_without_start_order_is_not_synced() {
    let features = NEEDED_FEATURES
        .into_iter()
        .filter(|f| *f != factory_api::START_ORDER)
        .collect();
    let (s, asked) = setup_queue_of(Tickets::Managed, None, features);
    let err = watch::queue_pass(&*s.app, &s.store, &s.watched)
        .await
        .unwrap_err();
    assert!(err.contains("start-order"), "{err}");
    assert!(err.contains(factory_api::LOWEST), "{err}");
    assert!(asked.lock().unwrap().is_empty());
    assert!(s.world.wrote().is_empty());
    assert!(s.store.tickets(FACTORY).unwrap().is_empty());
}

#[tokio::test]
async fn a_lost_store_is_rebuilt_from_github() {
    let s = setup_queue(Tickets::Managed, None);
    queue_pass(&s).await;
    let first = s.store.tickets(FACTORY).unwrap();

    // A new store, as after the old one was lost: one sync rebuilds it.
    let lost = dir();
    let again = setup_queue(Tickets::Managed, Some(lost.path().join("chat.db")));
    queue_pass(&again).await;
    let rebuilt = again.store.tickets(FACTORY).unwrap();
    assert_eq!(rebuilt, first);

    let (state, history) = again.store.ticket(FACTORY, 7).unwrap().unwrap();
    let Ticket::Held(hold) = &state else {
        panic!("{state:?}");
    };
    assert_eq!(hold.by, "acme-owner");
    assert_eq!(hold.reason, "waits for the design review");
    assert_eq!(again.store.hold(FACTORY, 7).unwrap().as_ref(), Some(hold));
    let last = history.last().unwrap();
    assert_eq!(last.what, "acme-owner held this");
    assert_eq!(last.before, "Assigned to be worked on");
    assert_eq!(last.source, Source::Person("acme-owner".into()));
}

#[tokio::test]
async fn a_kept_ticket_that_is_no_longer_open_is_done() {
    let s = setup_queue(Tickets::Managed, None);
    s.store
        .set_ticket(FACTORY, 40, &Ticket::Queued, None, &[], 1)
        .unwrap();
    queue_pass(&s).await;
    let (state, history) = s.store.ticket(FACTORY, 40).unwrap().unwrap();
    assert_eq!(state, Ticket::Done);
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].what, "this was closed");
    // Once done, a later sync adds nothing.
    queue_pass(&s).await;
    assert_eq!(s.store.ticket(FACTORY, 40).unwrap().unwrap().1.len(), 1);
}

/// `tehas status --json` exits 3 on a failing factory and prints the status
/// all the same; the progress line reads it. Any other code is a failure,
/// 1 too: tehas 1.x exits 1 for a command that failed.
#[tokio::test]
async fn the_floor_reads_a_failing_factorys_status() {
    use workshop_sync::ports::Floor;
    use workshop_sync::watch::GateFloor;
    let status = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vendor/tehas/api/status.busy.json"
    ))
    .unwrap();
    let floor = |code: i32| GateFloor {
        gate: Gate {
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                format!("cat <<'EOF'\n{status}\nEOF\nexit {code}"),
                "sh".into(),
            ],
        },
        projects: [("acme".to_owned(), "acme".to_owned())].into(),
    };
    assert!(floor(0).status("acme").await.is_ok());
    assert!(
        floor(3).status("acme").await.is_ok(),
        "exit 3 is a failing factory's status"
    );
    assert!(floor(1).status("acme").await.is_err());
    assert!(floor(2).status("acme").await.is_err());
}

/// The start order goes through the gate as one request the gate matches
/// whole: the words it is sent are echoed back inside the answer.
#[tokio::test]
async fn the_start_order_goes_through_the_gate_in_its_own_words() {
    use workshop_sync::ports::Orders;
    use workshop_sync::watch::GateOrders;
    // The fake gate answers an order holding what it was asked, and names
    // the words it got in the reason.
    let orders = GateOrders {
        gate: Gate {
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                r#"printf '{"api":1,"state":"ok","issues":[12,8],"only":true,"reason":"%s"}' "$*""#
                    .into(),
                "sh".into(),
            ],
        },
        project: "acme".into(),
    };
    let shown = orders.set(&[12, 8]).await.unwrap();
    assert_eq!(
        shown.order.reason.as_deref(),
        Some("factory order acme --issues 12,8 --only")
    );
    // A list tehas would refuse is not sent; the empty list is an order.
    assert!(orders.set(&[]).await.is_ok());
    assert!(orders.set(&[4, 4]).await.is_err());
    // A clear goes as its own verb, which the gate matches whole.
    let cleared = orders.clear().await.unwrap();
    assert_eq!(
        cleared.order.reason.as_deref(),
        Some("factory order acme clear")
    );
}

// --- pi's gh token ---

/// The App's sites of the fake, one per repository, as the workshop builds
/// them on its program: what the token keepers mint through (I4 slice 20a).
fn app_sites(fake: &fake::Fake) -> watch::SiteOf {
    let api = fake.url.clone();
    Arc::new(move |repo: &str| {
        github_client::ports::app_site(
            "industry-test",
            repo,
            github_client::app::App {
                id: 1,
                pem: FAKE_PEM.to_owned(),
            },
            Some(&api),
            None,
        )
    })
}

/// Waits until the fake has minted `n` tokens.
async fn minted(fake: &fake::Fake, n: u32) {
    for _ in 0..200 {
        if fake.mints() >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("fewer than {n} tokens were minted: {:?}", fake.requests());
}

#[tokio::test]
async fn chat_agent_token_is_scoped() {
    // One check, awaited: no timer and no abort to race the write.
    let fake = fake::start(fake::Script::default());
    let d = dir();
    let want = watch::pi_want(&["acme/acme-web".into(), "acme/acme-api".into()]).unwrap();
    let t = watch::token_once(
        &app_sites(&fake),
        &d.path().join("gh"),
        &Scrub::default(),
        &want,
        "",
    )
    .await
    .unwrap();
    assert_eq!(t.token, fake::TOKEN);
    let want = github_client::app::Scope::agents(&["acme-api".to_owned(), "acme-web".to_owned()]);
    let bodies = fake.record.lock().unwrap().mint_bodies.clone();
    assert_eq!(bodies, vec![(77, want.json())]);
    // The scoped token is what pi's gh holds.
    let hosts = std::fs::read_to_string(d.path().join("gh/hosts.yml")).unwrap();
    assert!(hosts.contains(fake::TOKEN), "{hosts}");
}

#[tokio::test]
async fn the_settings_pull_gets_a_token_of_its_own_that_reads_the_settings() {
    let fake = fake::start(fake::Script::default());
    let d = dir();
    let sites = app_sites(&fake);
    let scrub = Scrub::default();
    let want = watch::pi_want(&["acme/acme-web".into()]).unwrap();
    watch::token_once(&sites, &d.path().join("gh"), &scrub, &want, "")
        .await
        .unwrap();
    let want = watch::pull_want("acme/industry-settings").unwrap();
    watch::token_once(&sites, &d.path().join("pull-gh"), &scrub, &want, "")
        .await
        .unwrap();
    let bodies = fake.record.lock().unwrap().mint_bodies.clone();
    // pi's directory has the agents' token over the factory alone; the
    // pull's reads the settings repository and nothing else.
    assert_eq!(
        bodies,
        vec![
            (
                77,
                github_client::app::Scope::agents(&["acme-web".to_owned()]).json()
            ),
            (
                77,
                json!({"repositories": ["industry-settings"],
                       "permissions": {"contents": "read"}})
            ),
        ]
    );
    for sub in ["gh", "pull-gh"] {
        let hosts = std::fs::read_to_string(d.path().join(sub).join("hosts.yml")).unwrap();
        assert!(hosts.contains(fake::TOKEN), "{sub}: {hosts}");
    }
    assert!(watch::pull_want("not a repo").is_err());
}

/// The patrol clones its targets with a token of its own: code read over
/// the targets of the installation pi's token is minted on, so a private
/// target that is no factory can be read without pi's token reaching it.
#[tokio::test]
async fn the_patrol_gets_a_token_of_its_own_that_reads_its_targets() {
    let fake = fake::start(fake::Script::default());
    let d = dir();
    let want = watch::Want::Patrol {
        home: "acme/acme-web".into(),
        targets: vec![
            "acme/acme-web".into(),
            "acme/acme-store".into(),
            "acme/acme-store".into(),
        ],
    };
    watch::token_once(
        &app_sites(&fake),
        &d.path().join("patrol-gh"),
        &Scrub::default(),
        &want,
        "",
    )
    .await
    .unwrap();
    let bodies = fake.record.lock().unwrap().mint_bodies.clone();
    // Read only, over the targets of acme, each once.
    assert_eq!(
        bodies,
        vec![(
            77,
            json!({"repositories": ["acme-store", "acme-web"],
                   "permissions": {"contents": "read"}})
        )]
    );
    let hosts = std::fs::read_to_string(d.path().join("patrol-gh").join("hosts.yml")).unwrap();
    assert!(hosts.contains(fake::TOKEN), "{hosts}");
}

/// The patrol's targets on tehas's fake sites: `acme-store` in the App's
/// grant; `acme-lib` and `acme-secret` of the same owner but outside it,
/// one public, one private; and two of another owner, one public, one
/// private.
fn patrol_sites() -> watch::SiteOf {
    use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, IdentityOp, Op, World};
    use tehas_ports::{At, Pool};
    Arc::new(|repo: &str| {
        let world = World::new().named(repo);
        let site: Arc<dyn tehas_ports::Site> = match repo {
            "acme/acme-store" => Arc::new(FakeSite::new(&world)),
            // Outside the grant: a token of its own is refused, as GitHub
            // refuses a mint over a repository the App is not installed on.
            "acme/acme-lib" | "elsewhere/public-lib" => Arc::new(
                Faulty::new(FakeSite::new(&world))
                    .on(Op::Identity(IdentityOp::Token), Fault::Forbidden)
                    .on(Op::Identity(IdentityOp::TokenOver), Fault::Forbidden),
            ),
            // Public, but the anonymous budget is spent just now.
            "elsewhere/spent-lib" => Arc::new(Faulty::new(FakeSite::new(&world)).on(
                Op::CodeHost(CodeHostOp::Facts),
                Fault::Spent {
                    pool: Pool::Calls,
                    until: At::new(4_000_000_000),
                },
            )),
            "acme/acme-secret" | "elsewhere/private-lib" => {
                let world = world.private();
                Arc::new(
                    Faulty::new(FakeSite::new(&world))
                        .on(Op::Identity(IdentityOp::Token), Fault::Forbidden)
                        .on(Op::Identity(IdentityOp::TokenOver), Fault::Forbidden),
                )
            }
            other => return Err(format!("no site of {other}")),
        };
        Ok(site)
    })
}

/// A target outside the App's grant is read anonymously when GitHub says
/// it is public, and is `Forbidden` when it is private: the token covers
/// the targets in the grant alone, never a wider set (I4 slice 20a).
#[tokio::test]
async fn a_patrol_target_outside_the_grant_is_public_and_read_anonymously_or_private_and_forbidden()
{
    let targets: Vec<String> = [
        "acme/acme-store",
        "acme/acme-lib",
        "acme/acme-secret",
        "elsewhere/public-lib",
        "elsewhere/private-lib",
    ]
    .map(String::from)
    .to_vec();
    let grant = watch::patrol_grant(
        &patrol_sites(),
        "acme/acme-web",
        &targets,
        &mut watch::PatrolSeen::default(),
    )
    .await
    .unwrap();
    assert!(grant.token.is_some(), "{grant:?}");
    assert_eq!(grant.covered, ["acme/acme-store"]);
    assert_eq!(grant.anonymous, ["acme/acme-lib", "elsewhere/public-lib"]);
    assert_eq!(
        grant.forbidden,
        ["acme/acme-secret", "elsewhere/private-lib"]
    );
}

/// With no target in the grant the patrol has no token, and says why.
#[tokio::test]
async fn a_patrol_with_no_target_in_the_grant_gets_no_token() {
    let targets = vec![
        "elsewhere/public-lib".to_owned(),
        "acme/acme-secret".to_owned(),
    ];
    let grant = watch::patrol_grant(
        &patrol_sites(),
        "acme/acme-web",
        &targets,
        &mut watch::PatrolSeen::default(),
    )
    .await
    .unwrap();
    assert!(grant.token.is_none());
    assert_eq!(grant.anonymous, ["elsewhere/public-lib"]);
    assert_eq!(grant.forbidden, ["acme/acme-secret"]);
    let d = dir();
    let e = watch::token_once(
        &patrol_sites(),
        &d.path().join("patrol-gh"),
        &Scrub::default(),
        &watch::Want::Patrol {
            home: "acme/acme-web".into(),
            targets,
        },
        "",
    )
    .await
    .unwrap_err();
    assert!(e.contains("no target is in the App's grant"), "{e}");
    assert!(
        watch::patrol_grant(
            &patrol_sites(),
            "not a repo",
            &[],
            &mut watch::PatrolSeen::default(),
        )
        .await
        .is_err()
    );
}

/// A target outside the grant is read anonymously with a new token alone:
/// with the token unchanged, what the patrol learned stands, so it spends
/// no anonymous budget every minute.
#[tokio::test]
async fn a_patrol_target_outside_the_grant_is_read_again_only_with_a_new_token() {
    let targets: Vec<String> = ["acme/acme-store", "elsewhere/public-lib"]
        .map(String::from)
        .to_vec();
    let mut seen = watch::PatrolSeen::default();
    let grant = watch::patrol_grant(&patrol_sites(), "acme/acme-web", &targets, &mut seen)
        .await
        .unwrap();
    assert_eq!(grant.anonymous, ["elsewhere/public-lib"]);
    assert_eq!(seen.token, grant.token);
    // Marked private as if learned so: the same token reads nothing again.
    seen.public.insert("elsewhere/public-lib".into(), false);
    let again = watch::patrol_grant(&patrol_sites(), "acme/acme-web", &targets, &mut seen)
        .await
        .unwrap();
    assert!(again.anonymous.is_empty(), "{again:?}");
    assert_eq!(again.forbidden, ["elsewhere/public-lib"]);
    // A new token reads it again.
    seen.token = Some("an older token".into());
    let fresh = watch::patrol_grant(&patrol_sites(), "acme/acme-web", &targets, &mut seen)
        .await
        .unwrap();
    assert_eq!(fresh.anonymous, ["elsewhere/public-lib"]);
}

/// A spent budget for the anonymous read keeps what the patrol learned
/// last, and the grant stands; a target never read is left out until a
/// read answers.
#[tokio::test]
async fn a_spent_read_of_an_outside_target_keeps_the_last_word() {
    let targets: Vec<String> = ["acme/acme-store", "elsewhere/spent-lib"]
        .map(String::from)
        .to_vec();
    let mut seen = watch::PatrolSeen::default();
    let grant = watch::patrol_grant(&patrol_sites(), "acme/acme-web", &targets, &mut seen)
        .await
        .unwrap();
    assert!(grant.token.is_some(), "{grant:?}");
    assert!(
        grant.anonymous.is_empty() && grant.forbidden.is_empty(),
        "{grant:?}"
    );
    assert!(seen.public.is_empty());
    let mut seen = watch::PatrolSeen {
        token: Some("an older token".into()),
        public: [("elsewhere/spent-lib".to_owned(), true)].into(),
    };
    let grant = watch::patrol_grant(&patrol_sites(), "acme/acme-web", &targets, &mut seen)
        .await
        .unwrap();
    assert!(grant.token.is_some(), "{grant:?}");
    assert_eq!(grant.anonymous, ["elsewhere/spent-lib"]);
    assert_eq!(seen.public.get("elsewhere/spent-lib"), Some(&true));
}

/// Over the adapter: GitHub has no installation for a repository the
/// App's installation does not select (404), and refuses a mint over it.
/// That target is outside the grant, and the token over the others is
/// still minted, never the whole grant lost.
#[tokio::test]
async fn a_target_github_has_no_installation_for_leaves_the_others_their_token() {
    let fake = fake::start(fake::Script::default());
    let targets: Vec<String> = ["acme/acme-store", "acme/acme-web", "acme/unlisted"]
        .map(String::from)
        .to_vec();
    // The shared fake answers no anonymous read, so the target's word is
    // the one learned with this token before: private.
    let mut seen = watch::PatrolSeen {
        token: Some(fake::TOKEN.to_owned()),
        public: [("acme/unlisted".to_owned(), false)].into(),
    };
    let grant = watch::patrol_grant(&app_sites(&fake), "acme/acme-web", &targets, &mut seen)
        .await
        .unwrap();
    assert_eq!(grant.token.as_deref(), Some(fake::TOKEN), "{grant:?}");
    assert_eq!(grant.covered, ["acme/acme-store", "acme/acme-web"]);
    assert_eq!(grant.forbidden, ["acme/unlisted"]);
    let bodies = fake.record.lock().unwrap().mint_bodies.clone();
    assert_eq!(
        bodies.last(),
        Some(&(
            77,
            json!({"repositories": ["acme-store", "acme-web"],
                   "permissions": {"contents": "read"}})
        )),
        "{bodies:?}"
    );
}

#[tokio::test]
async fn chat_agent_token_keeps_to_the_installation_of_the_first_repository() {
    // A repository of another owner is another installation, which a scope
    // naming it here would be refused for.
    let fake = fake::start(fake::Script::default());
    let d = dir();
    let task = tokio::spawn(watch::keep_token(
        app_sites(&fake),
        d.path().join("gh"),
        Scrub::default(),
        vec!["acme/acme-web".into(), "other-owner/x".into()],
        Duration::from_millis(10),
    ));
    minted(&fake, 1).await;
    task.abort();
    let bodies = fake.record.lock().unwrap().mint_bodies.clone();
    let want = github_client::app::Scope::agents(&["acme-web".to_owned()]).json();
    assert_eq!(bodies[0], (77, want));
}

#[tokio::test]
async fn keep_token_refreshes_the_scoped_token() {
    // A token that is past its time is minted again, with the same scope:
    // never an unscoped one, which pi's gh must not hold.
    let fake = fake::start(fake::Script {
        expires_at: "2000-01-01T00:00:00Z".into(),
        ..Default::default()
    });
    let d = dir();
    let task = tokio::spawn(watch::keep_token(
        app_sites(&fake),
        d.path().join("gh"),
        Scrub::default(),
        vec!["acme/acme-web".into()],
        Duration::from_millis(10),
    ));
    minted(&fake, 3).await;
    task.abort();
    let want = github_client::app::Scope::agents(&["acme-web".to_owned()]).json();
    let bodies = fake.record.lock().unwrap().mint_bodies.clone();
    assert!(bodies.len() >= 3, "{bodies:?}");
    assert!(bodies.iter().all(|(_, b)| *b == want), "{bodies:?}");
}

// --- GitHub's rate limit ---

/// A spent budget fails the sync in words a loop's notice reads as a hold,
/// so the log hears of it once when it starts and once when it ends, and
/// after the reset the sync reads again. Holding the requests themselves
/// until the reset is the adapter's (github-client's health and ledger
/// tests); over tehas's fake site each pass asks, and the fault answers.
#[tokio::test]
async fn a_spent_budget_fails_the_sync_in_words_said_once() {
    use github_client::limit::{self, Notice};
    let reset = net::now() + 2;
    let (s, _) = setup_queue_faulty(
        Tickets::Labels,
        None,
        NEEDED_FEATURES.to_vec(),
        Some((
            Fault::Spent {
                pool: Pool::Priced,
                until: tehas_ports::At::new(reset),
            },
            4,
        )),
    );
    let mut notice = Notice::default();
    let mut lines = Vec::new();
    for _ in 0..4 {
        let why = watch::queue_pass(&*s.app, &s.store, &s.watched)
            .await
            .unwrap_err();
        assert!(limit::is_spent(&why), "{why}");
        lines.extend(notice.failed(&why));
    }
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("the open tickets' read: "), "{lines:?}");
    queue_pass(&s).await;
    assert_eq!(notice.worked(), Some(limit::RENEWED));
    assert_eq!(notice.worked(), None);
}

/// I4's done test (b), the outage half: a code host that times out (tehas's
/// `Faulty`, `Fault::Timeout` on the open tickets' read) fails each pass
/// whole, with nothing ordered and nothing kept, and the loop's notice says
/// it once, not on every pass. The queue keeps running: once the host
/// answers, the next pass orders the factory and the notice says it works
/// again. The rate limit half is `a_spent_budget_fails_the_sync_in_words_said_once`
/// above; the workshop's own pages over a failing read are
/// workshop/tests/it/web.rs's.
#[tokio::test]
async fn a_code_host_that_times_out_is_said_once_and_the_queue_runs_on() {
    use github_client::limit::{Notice, WORKS_AGAIN};
    let (s, asked) = setup_queue_faulty(
        Tickets::Labels,
        None,
        NEEDED_FEATURES.to_vec(),
        Some((Fault::Timeout, 3)),
    );
    let mut notice = Notice::default();
    let mut lines = Vec::new();
    for _ in 0..3 {
        let why = watch::queue_pass(&*s.app, &s.store, &s.watched)
            .await
            .unwrap_err();
        assert!(why.contains("GitHub could not be reached"), "{why}");
        lines.extend(notice.failed(&why));
    }
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("the open tickets' read: "), "{lines:?}");
    assert!(
        asked.lock().unwrap().is_empty(),
        "nothing is ordered on a failed read"
    );
    queue_pass(&s).await;
    assert_eq!(asked.lock().unwrap().len(), 1, "the queue runs on");
    assert_eq!(notice.worked(), Some(WORKS_AGAIN));
    assert_eq!(notice.worked(), None);
}

/// The milestones read the epics through the factory's queue site (I4
/// slices 18 and 19): the pass's view holds the epics of the open tickets.
/// Taking a recent read of the sync's in place of a read of their own is
/// the GitHub site's `KeptReads` (github-client's board cache tests);
/// tehas's fake site keeps nothing, so each reads.
#[tokio::test]
async fn the_milestones_read_the_epics_through_the_queue_site() {
    let (s, _) = setup_queue_of(Tickets::Labels, None, NEEDED_FEATURES.to_vec());
    s.world.clone().ticket(900, |t| {
        t.title("An epic").mark(github_client::ports::text::mark_of(
            queue::ticket::label::EPIC,
        ))
    });
    let sites = workshop_sync::milestones::Sites {
        queue: s.watched.queue.clone(),
        person: None,
    };
    let setup = workshop_sync::milestones::Setup {
        factory: "acme-web".to_owned(),
        repo: "acme/acme-web".to_owned(),
        release: None,
        mode: settings::Milestones::Hand,
        control: None,
    };
    let got = workshop_sync::milestones::keep(&sites, &setup, &s.store, 1000)
        .await
        .unwrap();
    let (items, _) = github::split_work(&github::open_work(&s.watched.queue, 0).await.unwrap().0);
    let expected: Vec<u64> = items
        .iter()
        .filter(|i| github::is_epic(i))
        .map(number)
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(
        got.epics.iter().map(|e| e.number).collect::<Vec<_>>(),
        expected
    );
}

/// #824: the refreshes the loop asked for and the factory took, as its last
/// snapshot says, for the overlap hold; a decline, a failed ask, an old ask
/// and another factory's are not.
#[test]
fn refreshes_asked_are_the_pending_asks_of_the_factory() {
    let now = 1_800_000_000;
    let ask = |pr: u64, at: i64, outcome: &str| json!({"pr": pr, "head_sha": "abc1234", "since": at, "at": at, "outcome": outcome});
    let status: wire::status::View = serde_json::from_value(json!({
        "api": 2,
        "at": now,
        "pools": [{"name": "main", "ceiling": 4, "max_wait": 86400, "factories": [
            {"name": "web", "priority": "high", "tag": "v0.30.0", "running": 0, "held": 0,
             "refreshes": {"asks": [
                ask(1, now - 60, "asked"),
                ask(2, now - 60, "declined"),
                ask(3, now - 60, "retry"),
                ask(4, now - wire::refreshes::ASKED_HOLDS, "asked"),
                ask(5, now + 60, "asked"),
             ]}},
            {"name": "api", "priority": "high", "tag": "v0.30.0", "running": 0, "held": 0,
             "refreshes": {"asks": [ask(9, now, "asked")]}}
        ]}]
    }))
    .unwrap();
    assert_eq!(
        watch::refreshes_asked(Some(&status), "web", now),
        [1, 5].into()
    );
    assert!(watch::refreshes_asked(None, "web", now).is_empty());
}

/// A held issue is logged once while its reason stands, and again when the
/// reason changes.
#[test]
fn a_held_issue_is_said_once() {
    let o = |with: u64, refresh: Option<u64>| queue::Overlap {
        with,
        busy: true,
        shared: vec!["src/q.rs".to_owned()],
        refresh,
        unread: false,
    };
    let none = std::collections::BTreeMap::new();
    let mut said = std::collections::BTreeMap::new();
    let held = watch::held_says(&[(5, o(4, Some(104)))].into(), &none);
    assert_eq!(
        watch::held_lines("web", &mut said, &held),
        [
            "web: #5 held out of the start order: it changes src/q.rs too, and a refresh of #104, the pull request of #4, is asked or running"
        ]
    );
    assert!(watch::held_lines("web", &mut said, &held).is_empty());
    let held = watch::held_says(&[(5, o(4, None))].into(), &none);
    assert_eq!(watch::held_lines("web", &mut said, &held).len(), 1);
    assert!(watch::held_lines("web", &mut said, &Default::default()).is_empty());
    assert!(said.is_empty());
}

/// A stalled issue is said with the dispatcher's reason, beside the
/// overlap hold's.
#[test]
fn a_stalled_issue_is_said_with_its_reason() {
    let held = watch::held_says(
        &Default::default(),
        &[(7, "its question on record could not be read".to_owned())].into(),
    );
    let mut said = std::collections::BTreeMap::new();
    assert_eq!(
        watch::held_lines("web", &mut said, &held),
        [
            "web: #7 held out of the start order: the factory refused it on 2 syncs running while it was first and a lane was free: its question on record could not be read"
        ]
    );
}
