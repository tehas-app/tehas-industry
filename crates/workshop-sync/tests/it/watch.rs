use mcp::FactoryTool;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use queue::ticket::{Source, Ticket};
use redact::Known;
use serde_json::{Value, json};
use settings::Tickets;
use tehas_ports::fake::{BoardOp, FakeSite, Fault, Faulty, Op, World};
use tehas_ports::{Pool, Site};
use testing::TestDir;
use tokio::sync::broadcast;
use workshop_sessions::{Input, Kind, Sink};

use workshop_sync::Store;
use workshop_sync::github::{self, QueueSite};
use workshop_sync::{Gate, Hub as _, NO_WATCH, Watched, noted_path, read_mark, write_mark};

use crate::support::{self, Hubbed};

use testing::fake_mcp;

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
fn ordering(features: Vec<&'static str>) -> (workshop_sync::Ordering, Arc<Mutex<Vec<Vec<u64>>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let orders = FakeOrders {
        features,
        asked: Arc::clone(&asked),
    };
    (workshop_sync::Ordering::new(Arc::new(orders)), asked)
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
    QueueSite::new(site)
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
    workshop_sync::achievements_pass(
        &*s.app,
        Some(&gate),
        &s.watched,
        &Known::default(),
        &mut Default::default(),
    )
    .await;
    let kept = s.app.board().achievements_view(FACTORY).unwrap();
    assert_eq!(kept.closed.as_ref().unwrap().issues().len(), 4);
    assert_eq!(kept.closed.as_ref().unwrap().failure(), None);

    workshop_sync::achievements_pass(
        &*s.app,
        Some(&gate),
        &s.watched,
        &Known::default(),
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
    workshop_sync::achievements_pass(
        &*s.app,
        None,
        &s.watched,
        &Known::default(),
        &mut Default::default(),
    )
    .await;
    let kept = s.app.board().achievements_view(FACTORY).unwrap();
    assert_eq!(kept.closed.as_ref().unwrap().issues().len(), 4);
    assert_eq!(kept.closed.as_ref().unwrap().failure(), None);
    assert_eq!(kept.history, None);
    assert_eq!(kept.history_at, None);
}

/// A history read that fails reaches the board with what looks secret
/// hidden, not only the secrets the workshop knows (G10 A3). The gate is a
/// program that cannot start, named by each sample: its name is the one
/// text of a gate's failure that the reason carries. A known secret is
/// still taken out, and a plain line stays.
///
/// The closed issues' read has no such text: its reasons are fixed words
/// and a number (`github::outcome_says`), so no sample can reach that exit
/// through the queue site.
#[tokio::test]
async fn a_failed_history_read_hides_every_sample_on_the_board() {
    let s = setup_with(fake_mcp::Script::default(), Some(closed_pages_this_week()));
    let scrub = Known::default();
    let known = "known-to-the-workshop-only";
    scrub.add(known);
    for sample in redact::secret_samples() {
        let why = history_failure(&s, &scrub, &sample.text).await;
        assert!(
            !why.contains(&sample.value),
            "{:?} reached the board: {why}",
            sample.shape
        );
    }
    let why = history_failure(&s, &scrub, &format!("found {known} here")).await;
    assert!(!why.contains(known), "{why}");
    for line in redact::plain_lines() {
        let why = history_failure(&s, &scrub, &line).await;
        assert!(why.contains(&line), "{line:?} was changed: {why}");
    }
}

/// The reason the board keeps after one pass whose gate is a program named
/// `name` that does not exist.
async fn history_failure(s: &Setup, scrub: &Known, name: &str) -> String {
    let gate = Gate {
        program: PathBuf::from(name),
        args: Vec::new(),
    };
    workshop_sync::achievements_pass(
        &*s.app,
        Some(&gate),
        &s.watched,
        scrub,
        &mut Default::default(),
    )
    .await;
    let kept = s.app.board().achievements_view(FACTORY).unwrap();
    let (why, _) = kept.history.as_ref().unwrap().failure().cloned().unwrap();
    why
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
        tokio::spawn(workshop_sync::watch(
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
        .map(workshop_sync::AchievementsLines::of);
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
    let task = tokio::spawn(workshop_sync::keep_achievements(
        s.app.clone(),
        Some(gate_running(&format!("cat {}", fixture.display()))),
        s.watched.clone(),
        Known::default(),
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
        Some(workshop_sync::since(kept.closed_at.unwrap()))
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
    let task = tokio::spawn(workshop_sync::keep_achievements(
        s.app.clone(),
        Some(gate_running("exit 77")),
        s.watched.clone(),
        Known::default(),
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
/// second layer of that rule is `Known`: what a pass logs and what the panel
/// keeps both have every known secret taken out of them, as a chat line does.
#[tokio::test]
async fn a_failed_read_records_its_reason_scrubbed() {
    let s = setup(fake_mcp::Script::default());
    let secret = "ghs_the_gate_printed_one_of_these";
    let scrub = Known::default();
    scrub.add(secret);
    // A gate that echoes a token in its own error line: the pass must keep the
    // reason of the read, not what the gate printed.
    let task = tokio::spawn(workshop_sync::keep_achievements(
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
        workshop_sync::Closed::read(vec![kept_item(9)], 50),
        100,
    );
    let task = tokio::spawn(workshop_sync::keep_achievements(
        s.app.clone(),
        Some(gate_running(r#"echo '{"api":1,"lines":[]}'"#)),
        s.watched.clone(),
        Known::default(),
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
async fn closed_read_kept_after_a_pass(s: &Setup, github_ran: bool) -> workshop_sync::Closed {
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
        workshop_sync::Closed::read(vec![kept_item(1)], 0),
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
        workshop_sync::Closed::read(vec![kept_item(1)], 0),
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
    workshop_sync::queue_pass(&*s.app, &s.store, &s.watched)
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
    let err = workshop_sync::queue_pass(&*s.app, &s.store, &s.watched)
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
    use workshop_sync::Floor;
    use workshop_sync::GateFloor;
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
    use workshop_sync::GateOrders;
    use workshop_sync::Orders;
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

// --- the workshop's tokens ---------------------------------------------------

/// The want's words are said before anything else is asked of a name, so a
/// name that is not a repository is refused by the want itself.
#[test]
fn pull_want_refuses_a_name_that_is_not_a_repository() {
    assert!(workshop_sync::pull_want("not a repo").is_err());
}

// --- the settings pull's own token (tehas-app/tehas-industry#2925) -------

use std::collections::VecDeque;
use std::os::unix::fs::PermissionsExt as _;

use redact::REMOVED;
use tehas_ports::{
    AppFacts, AppMade, At, Credentials, Got, Login, Minted, Outcome, Passing, ProjectId,
    ProjectName, Refusal, Report, Reports, Scope, Secret, Sent, SetupCode, SignInCode, SignedIn,
    Token, Unread, WebLink,
};
use workshop_sync::{PullKeeper, pull_keeper_step};

const SETTINGS: &str = "acme/industry-settings";
const PULL_TOKEN: &str = "ghs_law_pull_token";

/// The pull keeper's credential port of the laws: every ask lands in one
/// record, in the order it came, and the mint answers the script; its last
/// answer stands for every later pass.
struct Port {
    asks: Arc<Mutex<Vec<String>>>,
    answers: Arc<Mutex<VecDeque<Result<Minted, Outcome>>>>,
}

impl Credentials for Port {
    fn mint(&mut self, scope: Scope) -> Got<Minted> {
        self.asks.lock().unwrap().push(format!("mint {scope:?}"));
        let mut answers = self.answers.lock().unwrap();
        let got = answers.front().cloned();
        if answers.len() > 1 {
            answers.pop_front();
        }
        got.unwrap_or(Err(Outcome::Refused(Refusal::Unsupported)))
    }
    fn app(&mut self) -> Got<AppFacts> {
        unreachable!("the pull keeper asks no facts")
    }
    fn is_group(&mut self, _: &Login) -> Got<bool> {
        unreachable!("the pull keeper asks no groups")
    }
    fn signed_in(&mut self, _: &SignInCode, _: &WebLink) -> Got<SignedIn> {
        unreachable!("the pull keeper signs in no one")
    }
    fn app_made(&mut self, _: &SetupCode) -> Got<AppMade> {
        unreachable!("the pull keeper makes no App")
    }
}

impl Reports for Port {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        unreachable!("the pull keeper takes no reports")
    }
}

/// The sites and the port of a pull law: every ask of both lands in one
/// record, and the mint answers `answers`.
fn pull_rig(
    answers: Vec<Result<Minted, Outcome>>,
) -> (
    workshop_sync::SiteOf,
    github::PortOf,
    Arc<Mutex<Vec<String>>>,
) {
    let asks = Arc::new(Mutex::new(Vec::new()));
    let answers = Arc::new(Mutex::new(answers.into_iter().collect::<VecDeque<_>>()));
    let w = World::new();
    let sites: workshop_sync::SiteOf = Arc::new(move |_| Ok(Arc::new(FakeSite::new(&w))));
    let (a, o) = (Arc::clone(&asks), Arc::clone(&answers));
    let open: github::PortOf = Arc::new(move |repo: &str| {
        a.lock().unwrap().push(format!("open {repo}"));
        Ok(Box::new(Port {
            asks: Arc::clone(&a),
            answers: Arc::clone(&o),
        }))
    });
    (sites, open, asks)
}

/// A mint's answer: `token` under `scope` over `project`, ending at `until`.
fn answered(token: &str, scope: Scope, project: &str, until: i64) -> Result<Minted, Outcome> {
    Ok(Minted::new(
        Token::new(Secret::new(token), At::new(until)),
        scope,
        ProjectName::new(project),
        ProjectId::new("7"),
    ))
}

/// The mint of the pull's token is back: one check asks the credential
/// port the files token over the settings repository ALONE, and the answer
/// lands as the two `gh` files with their contents, mode 0600 under 0700,
/// with the scrub knowing the token before it is written. pi's own agent
/// token has its keeper and its laws of its own.
#[test]
fn the_settings_pull_gets_a_token_of_its_own_that_reads_the_settings() {
    let d = dir();
    let (sites, open, asks) = pull_rig(vec![answered(
        PULL_TOKEN,
        Scope::Files,
        SETTINGS,
        4e9 as i64,
    )]);
    let want = workshop_sync::pull_want(SETTINGS).unwrap();
    let scrub = Known::default();
    let gh = d.path().join("pull-gh");
    let pass = github::pull_pass(&sites, &open, &gh, &scrub, &want, None, net::now());
    assert!(matches!(pass, github::PullPass::Holds(ref t, _, _) if t.as_str() == PULL_TOKEN));
    assert_eq!(
        *asks.lock().unwrap(),
        [format!("open {SETTINGS}"), "mint Files".to_string()],
        "the files scope over the settings repository alone"
    );
    assert_eq!(
        std::fs::read_to_string(gh.join("hosts.yml")).unwrap(),
        format!("github.com:\n    oauth_token: {PULL_TOKEN}\n    git_protocol: https\n")
    );
    assert_eq!(
        std::fs::read_to_string(gh.join("config.yml")).unwrap(),
        "version: \"1\"\n"
    );
    for f in ["config.yml", "hosts.yml"] {
        let mode = std::fs::metadata(gh.join(f)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{f}");
    }
    assert_eq!(
        std::fs::metadata(&gh).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        scrub.clean(PULL_TOKEN),
        REMOVED,
        "the scrub knows the token before the write"
    );
}

/// A token the keeper did not ask for lands nowhere: an answer for another
/// repository, or one under a scope carrying writes, stands the pull, and
/// a written pair goes with it, so no token lies about in `dir`.
#[test]
fn an_answer_for_another_repository_or_a_wider_scope_lands_no_file() {
    let d = dir();
    let want = workshop_sync::pull_want(SETTINGS).unwrap();
    let scrub = Known::default();
    let gh = d.path().join("pull-gh");
    let (sites, open, _) = pull_rig(vec![
        answered(PULL_TOKEN, Scope::Files, SETTINGS, 4e9 as i64),
        answered(PULL_TOKEN, Scope::Files, "acme/elsewhere", 4e9 as i64),
    ]);
    assert!(matches!(
        github::pull_pass(&sites, &open, &gh, &scrub, &want, None, 1_000),
        github::PullPass::Holds(..)
    ));
    let why = match github::pull_pass(&sites, &open, &gh, &scrub, &want, None, 1_000) {
        github::PullPass::Stands(why) => why,
        _ => panic!("an answer for another repository stands the pull"),
    };
    assert!(why.contains("another repository"), "{why}");
    assert!(!gh.join("hosts.yml").exists() && !gh.join("config.yml").exists());
    let (sites, open, _) = pull_rig(vec![answered(
        PULL_TOKEN,
        Scope::Session,
        SETTINGS,
        4e9 as i64,
    )]);
    let why = match github::pull_pass(&sites, &open, &gh, &scrub, &want, None, 1_000) {
        github::PullPass::Stands(why) => why,
        _ => panic!("a scope carrying a write stands the pull"),
    };
    assert!(why.contains("wider scope"), "{why}");
    assert!(
        !gh.join("hosts.yml").exists(),
        "no file is written for a wider scope"
    );
}

/// A refused mint writes no file and says one line; a refusal that stands
/// is said once, not on every pass. No token stands in a line.
#[test]
fn a_refused_mint_says_one_line_and_writes_no_file() {
    let d = dir();
    let want = workshop_sync::pull_want(SETTINGS).unwrap();
    let gh = d.path().join("pull-gh");
    let (sites, open, _) = pull_rig(vec![Err(Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::No,
    })]);
    let mut stood = github::Stood::default();
    let mut lines = Vec::new();
    for _ in 0..3 {
        match github::pull_pass(&sites, &open, &gh, &Known::default(), &want, None, 1_000) {
            github::PullPass::Stands(why) => lines.extend(stood.pass(Some(&why))),
            github::PullPass::Holds(..) => panic!("a refused mint writes no file"),
            github::PullPass::Passes(..) => panic!("nothing is held, nothing is kept"),
        }
    }
    assert_eq!(
        lines.len(),
        1,
        "the standing refusal is said once: {lines:?}"
    );
    assert!(
        lines[0].contains(SETTINGS) && lines[0].contains("the mint"),
        "{lines:?}"
    );
    assert!(lines.iter().all(|l| !l.contains(PULL_TOKEN)), "{lines:?}");
    assert!(
        !gh.join("hosts.yml").exists(),
        "no file is written on a refusal"
    );
}

/// When the settings repository is taken away the written files GO, and
/// the pull says why it stands.
#[test]
fn the_written_pair_goes_when_the_settings_repository_is_taken_away() {
    let d = dir();
    let want = workshop_sync::pull_want(SETTINGS).unwrap();
    let gh = d.path().join("pull-gh");
    let (sites, open, _) = pull_rig(vec![answered(
        PULL_TOKEN,
        Scope::Files,
        SETTINGS,
        4e9 as i64,
    )]);
    assert!(matches!(
        github::pull_pass(&sites, &open, &gh, &Known::default(), &want, None, 1_000),
        github::PullPass::Holds(..)
    ));
    let gone: workshop_sync::SiteOf = Arc::new(|repo| Err(format!("no row names {repo}")));
    let why = match github::pull_pass(&gone, &open, &gh, &Known::default(), &want, None, 1_000) {
        github::PullPass::Stands(why) => why,
        _ => panic!("a taken-away repository stands the pull"),
    };
    assert!(why.contains("gone"), "{why}");
    assert!(
        !gh.join("hosts.yml").exists() && !gh.join("config.yml").exists(),
        "no old token lies about"
    );
}

/// The renewal is asked while a good part of the answered life is left, by
/// the TRUE end from the mint's answer: one second above the half of an
/// answered hour the dir keeps the token and the port asks nothing; one
/// below it the keeper renews, with 29 minutes of the hour still left, and
/// the renewed answer reaches the pull's `gh` on the later pass.
#[test]
fn the_token_is_renewed_by_the_true_end_of_the_mints_answer() {
    let d = dir();
    let want = workshop_sync::pull_want(SETTINGS).unwrap();
    let gh = d.path().join("pull-gh");
    let (sites, open, asks) = pull_rig(vec![answered(
        "ghs_law_pull_second",
        Scope::Files,
        SETTINGS,
        46_000,
    )]);
    let held = ("ghs_law_pull_first", At::new(10_000), 6_400);
    let pass = |now| {
        github::pull_pass(
            &sites,
            &open,
            &gh,
            &Known::default(),
            &want,
            Some(held),
            now,
        )
    };
    assert!(
        matches!(pass(8_199), github::PullPass::Holds(ref t, _, _) if t.as_str() == "ghs_law_pull_first")
    );
    assert!(
        asks.lock().unwrap().is_empty(),
        "a token with its life left asks the port nothing"
    );
    assert!(
        matches!(pass(8_201), github::PullPass::Holds(ref t, _, _) if t.as_str() == "ghs_law_pull_second")
    );
    assert_eq!(
        *asks.lock().unwrap(),
        [format!("open {SETTINGS}"), "mint Files".to_string()]
    );
    assert!(
        std::fs::read_to_string(gh.join("hosts.yml"))
            .unwrap()
            .contains("ghs_law_pull_second")
    );
}

/// A token that is empty or not one word is refused and nothing is
/// written; the pull says why it stands.
#[test]
fn a_token_that_is_not_one_word_is_refused_and_nothing_is_written() {
    let want = workshop_sync::pull_want(SETTINGS).unwrap();
    for bad in ["", "ghs two words"] {
        let d = dir();
        let gh = d.path().join("pull-gh");
        let (sites, open, _) = pull_rig(vec![answered(bad, Scope::Files, SETTINGS, 4e9 as i64)]);
        let why = match github::pull_pass(&sites, &open, &gh, &Known::default(), &want, None, 1_000)
        {
            github::PullPass::Stands(why) => why,
            _ => panic!("a token that is not one word is refused"),
        };
        assert!(why.contains("not one word"), "{why}");
        assert!(!gh.join("hosts.yml").exists() && !gh.join("config.yml").exists());
    }
}

/// The seed of the passing laws: the pair on disk by the keeper's own
/// hand; `answers` then script the mint, the token held to 10_000 at 6_400.
fn pull_seeded(
    token: &'static str,
    mut answers: Vec<Result<Minted, Outcome>>,
) -> (
    testing::TestDir,
    PathBuf,
    workshop_sync::SiteOf,
    github::PortOf,
) {
    answers.insert(0, answered(token, Scope::Files, SETTINGS, 10_000));
    let (sites, open, _) = pull_rig(answers);
    let d = dir();
    let gh = d.path().join("pull-gh");
    let want = workshop_sync::pull_want(SETTINGS).unwrap();
    let seed = github::pull_pass(&sites, &open, &gh, &Known::default(), &want, None, 6_400);
    assert!(matches!(seed, github::PullPass::Holds(..)));
    (d, gh, sites, open)
}

fn unavailable(why: Passing) -> Result<Minted, Outcome> {
    Err(Outcome::Unavailable {
        why,
        sent: Sent::No,
    })
}

/// One held check of the passing laws: the want and scrub it brings, and
/// the token held to the true end 10_000, asked at 6_400.
macro_rules! held_pass {
    ($sites:expr, $open:expr, $gh:expr, $token:expr, $now:expr) => {{
        let want = workshop_sync::pull_want(SETTINGS).unwrap();
        let held = ($token, At::new(10_000), 6_400);
        github::pull_pass(
            $sites,
            $open,
            $gh,
            &Known::default(),
            &want,
            Some(held),
            $now,
        )
    }};
}

/// A failure that passes keeps a good token on disk and says its line once.
#[test]
fn a_passing_failure_keeps_a_held_token_with_life_left_and_says_its_line_once() {
    let (_d, gh, sites, open) = pull_seeded("good1", vec![unavailable(Passing::Unreachable)]);
    let mut stood = github::Stood::default();
    let mut lines = Vec::new();
    for _ in 0..2 {
        match held_pass!(&sites, &open, &gh, "good1", 9_500) {
            github::PullPass::Passes(why) => lines.extend(stood.pass(Some(&why))),
            _ => panic!("a passing failure keeps the pair"),
        }
    }
    assert_eq!(lines.len(), 1, "said once: {lines:?}");
    assert!(
        std::fs::read_to_string(gh.join("hosts.yml"))
            .unwrap()
            .contains("good1")
    );
}

/// The same failure at the true end goes: no keeping arm holds past it.
#[test]
fn the_same_passing_failure_at_the_true_end_takes_the_pair_away() {
    let (_d, gh, sites, open) = pull_seeded("end1", vec![unavailable(Passing::Unreachable)]);
    let pass = held_pass!(&sites, &open, &gh, "end1", 10_000);
    assert!(matches!(pass, github::PullPass::Stands(ref w) if w.contains("mint")));
    assert!(!gh.join("hosts.yml").exists() && !gh.join("config.yml").exists());
}

/// A word that is an answer goes at once: Forbidden takes the pair away.
#[test]
fn a_forbidden_answer_with_life_left_takes_the_pair_away() {
    let (_d, gh, sites, open) = pull_seeded("forbid1", vec![Err(Outcome::Forbidden)]);
    let pass = held_pass!(&sites, &open, &gh, "forbid1", 9_500);
    assert!(matches!(pass, github::PullPass::Stands(ref w) if w.contains("Forbidden")));
    assert!(!gh.join("hosts.yml").exists() && !gh.join("config.yml").exists());
}

/// After a passing failure the next check mints and writes the new token.
#[test]
fn the_next_check_after_a_passing_failure_mints_and_writes_the_new_token() {
    let answers = vec![
        unavailable(Passing::Timeout),
        answered("new2", Scope::Files, SETTINGS, 20_000),
    ];
    let (_d, gh, sites, open) = pull_seeded("good2", answers);
    let first = held_pass!(&sites, &open, &gh, "good2", 9_500);
    assert!(matches!(first, github::PullPass::Passes(..)));
    let next = held_pass!(&sites, &open, &gh, "good2", 9_501);
    assert!(matches!(next, github::PullPass::Holds(ref t, _, _) if t.as_str() == "new2"));
    assert!(
        std::fs::read_to_string(gh.join("hosts.yml"))
            .unwrap()
            .contains("new2")
    );
}

/// The keeper's loop under a clock: the step walked minute by minute from
/// 1_000 to 4_600, keeping what each check handed back.
async fn walk(
    sites: workshop_sync::SiteOf,
    open: github::PortOf,
    gh: PathBuf,
    asks: Arc<Mutex<Vec<String>>>,
) -> Vec<(i64, Option<(String, At, i64)>, usize, Option<String>)> {
    let (mut stood, mut held, mut seen) = (github::Stood::default(), None, Vec::new());
    let keeper = PullKeeper {
        open,
        sites,
        dir: gh.clone(),
        scrub: Known::default(),
        want: workshop_sync::pull_want(SETTINGS).unwrap(),
    };
    for m in 0..=60 {
        let now = 1_000 + 60 * m;
        let (next, _) = pull_keeper_step(&keeper, held, now, &mut stood).await;
        held = next;
        let record = asks.lock().unwrap();
        let n = record.iter().filter(|a| a.starts_with("mint")).count();
        let file = std::fs::read_to_string(gh.join("hosts.yml")).ok();
        seen.push((now, held.clone(), n, file));
    }
    seen
}

/// The wiring that the hand built held triples above can not see: one
/// hour of the keeper's loop under a port that counts its asks. One ask
/// at the start, none before half the answered life is gone, the next ask
/// at the half, and no third ask while the renewed token still has life.
#[tokio::test]
async fn the_keeper_asks_again_at_half_the_answered_life_and_not_before() {
    let d = dir();
    let gh = d.path().join("pull-gh");
    let (sites, open, asks) = pull_rig(vec![
        answered("half1", Scope::Files, SETTINGS, 4_600),
        answered("half2", Scope::Files, SETTINGS, 8_200),
    ]);
    for (now, held, m, _) in walk(sites, open, gh.clone(), asks).await {
        if now < 2_860 {
            assert_eq!(m, 1, "one ask at the start, none before the half: {now}");
            let pair = Some(("half1".to_owned(), At::new(4_600), 1_000));
            assert_eq!(held, pair, "the asked second at {now}");
        } else {
            assert_eq!(m, 2, "the next ask came at the half of the answered life");
            let pair = Some(("half2".to_owned(), At::new(8_200), 2_860));
            assert_eq!(held, pair, "the asked second at {now}");
        }
    }
}

/// The outage the keeper's words promise to ride out: the port answers
/// Unavailable, a passing failure, from the half of the answered life on.
/// Every check past the half asks again, the pair stands until the true
/// end, and the check at the end takes it away and no token lies about.
#[tokio::test]
async fn a_passing_outage_from_the_half_leaves_the_pair_until_the_true_end() {
    let d = dir();
    let gh = d.path().join("pull-gh");
    let (sites, open, asks) = pull_rig(vec![
        answered("ride1", Scope::Files, SETTINGS, 4_600),
        unavailable(Passing::Unreachable),
    ]);
    for (now, held, m, file) in walk(sites, open, gh.clone(), asks).await {
        if now < 2_860 {
            assert_eq!(m, 1, "one ask at the start, none before the half: {now}");
        } else {
            let want_m = 2 + (now - 2_860) / 60;
            assert_eq!(m as i64, want_m, "asked at every check past the half");
        }
        if now < 4_600 {
            assert!(file.is_some_and(|f| f.contains("ride1")), "pair at {now}");
        } else {
            assert_eq!(held, None, "the end takes the pair");
        }
    }
    assert!(!gh.join("hosts.yml").exists() && !gh.join("config.yml").exists());
}

// --- pi's own token (tehas-app/tehas-industry#2904) ------------------------

const PI_HOME: &str = "acme/acme-web";
const PI_OTHER: &str = "acme/acme-api";
const PI_TOKEN: &str = "ghs_law_pi_token";

/// The keeper of pi's laws over `gh`, serving the home with its sibling
/// factory beside it.
fn pi_keeper(gh: PathBuf, sites: workshop_sync::SiteOf, open: github::PortOf) -> PullKeeper {
    PullKeeper {
        open,
        sites,
        dir: gh,
        scrub: Known::default(),
        want: workshop_sync::pi_want(&[PI_HOME.into(), PI_OTHER.into()]).unwrap(),
    }
}

/// The seed of the laws that need a live pair: the first check at 6_400
/// mints `token` and writes the pair, held to the true end 10_000;
/// `answers` then script the mint past that first check.
async fn pi_seeded(
    token: &'static str,
    mut answers: Vec<Result<Minted, Outcome>>,
) -> (testing::TestDir, PullKeeper) {
    answers.insert(0, answered(token, Scope::Agent, PI_HOME, 10_000));
    let (sites, open, _) = pull_rig(answers);
    let d = dir();
    let keeper = pi_keeper(d.path().join("gh"), sites, open);
    let mut stood = github::Stood::default();
    let (held, _) = pull_keeper_step(&keeper, None, 6_400, &mut stood).await;
    assert!(held.is_some(), "the first check mints and writes");
    (d, keeper)
}

/// The mint of pi's token is back through the port: one check asks the
/// home's credential port the agent scope over the home FIRST, and the
/// answer lands in the written hosts.yml with the scrub knowing the token
/// before the write. A mint that answers a wider scope or another project
/// stands the pair down, and the written pair goes with it.
#[test]
fn the_pi_ask_names_the_agent_scope_and_the_home_first() {
    let d = dir();
    let gh = d.path().join("gh");
    let want = workshop_sync::pi_want(&[PI_HOME.into(), PI_OTHER.into()]).unwrap();
    let scrub = Known::default();
    let (sites, open, asks) = pull_rig(vec![answered(PI_TOKEN, Scope::Agent, PI_HOME, 4e9 as i64)]);
    assert_eq!(
        workshop_sync::token_once(&sites, &open, &gh, &scrub, &want).unwrap(),
        PI_TOKEN
    );
    assert_eq!(
        *asks.lock().unwrap(),
        [format!("open {PI_HOME}"), "mint Agent".to_owned()],
        "the agent scope, over the home and the home first"
    );
    assert_eq!(
        std::fs::read_to_string(gh.join("hosts.yml")).unwrap(),
        format!("github.com:\n    oauth_token: {PI_TOKEN}\n    git_protocol: https\n")
    );
    assert_eq!(
        scrub.clean(PI_TOKEN),
        REMOVED,
        "the scrub knows the token before the write"
    );
    for (tok, scope, project, why) in [
        ("pi-wide", Scope::Full, PI_HOME, "wider scope"),
        ("pi-stray", Scope::Agent, PI_OTHER, "another project"),
    ] {
        let (sites, open, _) = pull_rig(vec![answered(tok, scope, project, 4e9 as i64)]);
        let err =
            workshop_sync::token_once(&sites, &open, &gh, &Known::default(), &want).unwrap_err();
        assert!(err.contains(why), "{why} stands pi down: {err}");
        assert!(
            !gh.join("hosts.yml").exists() && !gh.join("config.yml").exists(),
            "{why} writes nothing"
        );
    }
}

/// The pi keeper walked for an hour through its own timestamps, as the
/// pull keeper's laws walk theirs: the first check mints and writes, a
/// check inside half the answered life asks nothing, a check past the half
/// renews and the NEW answered end decides the next time, and the minted
/// token reaches the written hosts.yml while no line ever holds it.
#[tokio::test]
async fn the_pi_keeper_walks_the_hour_through_its_own_timestamps() {
    let d = dir();
    let gh = d.path().join("gh");
    let (sites, open, asks) = pull_rig(vec![
        answered("pi-1", Scope::Agent, PI_HOME, 4_600),
        answered("pi-2", Scope::Agent, PI_HOME, 8_200),
    ]);
    let keeper = pi_keeper(gh.clone(), sites, open);
    let (mut stood, mut held, mut lines) = (github::Stood::default(), None, Vec::new());
    for m in 0..=60 {
        let now = 1_000 + 60 * m;
        let (next, line) = pull_keeper_step(&keeper, held, now, &mut stood).await;
        held = next;
        if let Some(l) = line {
            assert!(
                !l.contains("pi-1") && !l.contains("pi-2"),
                "a line holds a token: {l}"
            );
            lines.push(l);
        }
        let asked = asks
            .lock()
            .unwrap()
            .iter()
            .filter(|a| a.starts_with("mint"))
            .count();
        let file = std::fs::read_to_string(gh.join("hosts.yml")).unwrap_or_default();
        if now < 2_860 {
            assert_eq!(
                asked, 1,
                "no ask before the half of the answered life: {now}"
            );
            assert_eq!(
                held,
                Some(("pi-1".to_owned(), At::new(4_600), 1_000)),
                "the asked second at {now}"
            );
            assert!(
                file.contains("pi-1"),
                "the minted token is written at {now}"
            );
        } else {
            assert_eq!(
                asked, 2,
                "the next ask came at the half of the answered life"
            );
            assert_eq!(
                held,
                Some(("pi-2".to_owned(), At::new(8_200), 2_860)),
                "the new end decides at {now}"
            );
            assert!(
                file.contains("pi-2"),
                "the renewed token reaches hosts.yml at {now}"
            );
        }
    }
    assert!(lines.is_empty(), "the whole walk held its token: {lines:?}");
}

/// The pi leg keeps pair and token over a failure that passes: a check
/// past the half asks again, the mint is Unavailable, and the pair on
/// disk stands on its held token; its line is said once, with no token
/// in it.
#[tokio::test]
async fn a_passing_mint_failure_keeps_pis_live_token_and_says_its_line_once() {
    let (_d, keeper) = pi_seeded("pi-good", vec![unavailable(Passing::Timeout)]).await;
    let (mut stood, mut lines) = (github::Stood::default(), Vec::new());
    let mut held = Some(("pi-good".to_owned(), At::new(10_000), 6_400));
    for _ in 0..2 {
        let (next, line) = pull_keeper_step(&keeper, held, 9_500, &mut stood).await;
        held = next;
        lines.extend(line);
    }
    assert_eq!(
        held.as_ref().map(|(t, ..)| t.as_str()),
        Some("pi-good"),
        "the pair stands on its held token"
    );
    assert_eq!(lines.len(), 1, "said once: {lines:?}");
    let line = &lines[0];
    assert!(
        line.contains("held token") && line.contains(PI_HOME) && !line.contains("pi-good"),
        "{line}"
    );
    assert!(
        std::fs::read_to_string(keeper.dir.join("hosts.yml"))
            .unwrap()
            .contains("pi-good")
    );
}

/// A word that is an answer goes at once, and in the want's own words:
/// the mint answers Forbidden, the pair goes, and the one line says
/// plainly which App right is missing, with no token in it.
#[tokio::test]
async fn a_hard_mint_failure_takes_pis_pair_away_in_the_wants_words() {
    let (_d, keeper) = pi_seeded("pi-forbid", vec![Err(Outcome::Forbidden)]).await;
    let mut stood = github::Stood::default();
    let held = Some(("pi-forbid".to_owned(), At::new(10_000), 6_400));
    let (held, line) = pull_keeper_step(&keeper, held, 9_500, &mut stood).await;
    assert_eq!(held, None, "the hard failure takes the pair away");
    let line = line.expect("the stand is said");
    assert!(
        line.contains(PI_HOME) && line.contains("agent right"),
        "one line names what the App lacks: {line}"
    );
    assert!(!line.contains("pi-forbid"), "{line}");
    assert!(!keeper.dir.join("hosts.yml").exists() && !keeper.dir.join("config.yml").exists());
}

/// While the mint is unreachable forever the pi leg says the outcome's
/// own line once, the clause of the silent host with it and no sentence
/// of the App right, and writes nothing; when the mint answers, the
/// working again is said once after.
#[tokio::test]
async fn the_pi_standing_refusal_is_said_once_and_the_working_again_once_after() {
    let d = dir();
    let gh = d.path().join("gh");
    let (sites, open, _) = pull_rig(vec![
        unavailable(Passing::Unreachable),
        unavailable(Passing::Unreachable),
        answered("pi-back", Scope::Agent, PI_HOME, 90_000),
    ]);
    let keeper = pi_keeper(gh.clone(), sites, open);
    let (mut stood, mut held, mut lines) = (github::Stood::default(), None, Vec::new());
    for at in [1_000, 1_060, 1_120, 1_180] {
        let (next, line) = pull_keeper_step(&keeper, held, at, &mut stood).await;
        held = next;
        lines.extend(line);
        if at < 1_120 {
            assert!(!gh.join("hosts.yml").exists(), "the refusal writes nothing");
        }
    }
    assert_eq!(
        held,
        Some(("pi-back".to_owned(), At::new(90_000), 1_120)),
        "the third check mints: {lines:?}"
    );
    assert_eq!(
        lines.len(),
        2,
        "the refusal once, the working again once: {lines:?}"
    );
    assert!(
        lines[0].contains(PI_HOME)
            && lines[0].contains("the host answers nothing")
            && !lines[0].contains("agent right"),
        "the refusal says itself, not the right: {}",
        lines[0]
    );
    assert!(!lines[1].contains("pi-back"), "{lines:?}");
}

/// With nothing held each kind of refusal says itself, and only a
/// Forbidden says the right: every line names the home and the kind's own
/// word, the Spent names its time too, the Unavailable carries the clause
/// of reachability, and no other line speaks the App right. A refusal
/// writes nothing.
#[tokio::test]
async fn each_kind_of_refusal_says_itself_and_only_a_forbidden_says_the_right() {
    let spent_at = 4_000_000_000i64;
    let kinds = [
        (Outcome::SignedOut, "SignedOut"),
        (Outcome::NotFound, "NotFound"),
        (Outcome::Unread(Unread::Inconsistent), "Inconsistent"),
        (
            Outcome::Spent {
                pool: Pool::Calls,
                until: At::new(spent_at),
            },
            "Spent",
        ),
        (
            Outcome::Unavailable {
                why: Passing::Unreachable,
                sent: Sent::No,
            },
            "Unavailable",
        ),
        (Outcome::Forbidden, "Forbidden"),
    ];
    for (o, word) in kinds {
        let d = dir();
        let gh = d.path().join("gh");
        let (sites, open, _) = pull_rig(vec![Err(o)]);
        let keeper = pi_keeper(gh.clone(), sites, open);
        let mut stood = github::Stood::default();
        let (held, line) = pull_keeper_step(&keeper, None, 1_000, &mut stood).await;
        assert_eq!(held, None, "{word} holds nothing");
        let line = line.expect("the refusal is said");
        assert!(line.contains(PI_HOME), "{word} names the home: {line}");
        if word == "Forbidden" {
            assert!(line.contains("agent right"), "the right is named: {line}");
        } else {
            assert!(line.contains(word), "{word} says itself: {line}");
            assert!(
                !line.contains("agent right"),
                "{word} speaks no right: {line}"
            );
        }
        if word == "Spent" {
            assert!(
                line.contains(&spent_at.to_string()),
                "the Spent names its time: {line}"
            );
        }
        if word == "Unavailable" {
            assert!(
                line.contains("the host answers nothing") && line.contains(queue::UNREACHABLE),
                "the clause of reachability stands: {line}"
            );
        }
        assert!(
            !gh.join("hosts.yml").exists() && !gh.join("config.yml").exists(),
            "{word} writes nothing"
        );
    }
}

/// The standing before the first write says why: a start whose first
/// open fails has never written a pair, so its one line names the port
/// road that does not read and says pi holds no token, said once while
/// the reason stands, and the next step asks the port again at the
/// loop's own pace. No file is written by it.
#[tokio::test]
async fn a_start_whose_first_open_fails_says_why_it_holds_no_token_and_asks_again() {
    let d = dir();
    let gh = d.path().join("gh");
    let (sites, _, asks) = pull_rig(vec![]);
    let record = Arc::clone(&asks);
    let open: github::PortOf = Arc::new(move |repo: &str| {
        record.lock().unwrap().push(format!("open {repo}"));
        Err("the rows file /laws/road/rows.json does not read: No such file".to_owned())
    });
    let keeper = pi_keeper(gh.clone(), sites, open);
    let (mut stood, mut held, mut lines) = (github::Stood::default(), None, Vec::new());
    for at in [1_000, 1_060, 1_120] {
        let (next, line) = pull_keeper_step(&keeper, held, at, &mut stood).await;
        held = next;
        lines.extend(line);
    }
    assert_eq!(held, None, "a failed open holds nothing");
    assert_eq!(
        lines.len(),
        1,
        "said once while the reason stands: {lines:?}"
    );
    let line = &lines[0];
    assert!(
        line.contains(PI_HOME) && line.contains("holds no token"),
        "the line says why there is no token: {line}"
    );
    assert!(
        line.contains("the rows file /laws/road/rows.json"),
        "the line names the port road that does not read: {line}"
    );
    assert_eq!(
        asks.lock()
            .unwrap()
            .iter()
            .filter(|a| a.starts_with("open"))
            .count(),
        3,
        "the next step asks the port again"
    );
    assert!(!gh.join("hosts.yml").exists() && !gh.join("config.yml").exists());
}

// --- GitHub's rate limit ---

/// A spent budget fails the sync in words a loop's notice reads as a hold,
/// so the log hears of it once when it starts and once when it ends, and
/// after the reset the sync reads again. Holding the requests themselves
/// until the reset is the adapter's; over tehas's fake site each pass asks,
/// and the fault answers.
#[tokio::test]
async fn a_spent_budget_fails_the_sync_in_words_said_once() {
    use queue::{Notice, RENEWED, is_spent};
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
        let why = workshop_sync::queue_pass(&*s.app, &s.store, &s.watched)
            .await
            .unwrap_err();
        assert!(is_spent(&why), "{why}");
        lines.extend(notice.failed(&why));
    }
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("the open tickets' read: "), "{lines:?}");
    // No count of the requests here: the fake site counts none. That a spent
    // pool sends no request until its reset, and then reads again, is the
    // plugin's to keep when it answers the limit, not this loop's.
    queue_pass(&s).await;
    assert_eq!(notice.worked(), Some(RENEWED));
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
    use queue::{Notice, WORKS_AGAIN};
    let (s, asked) = setup_queue_faulty(
        Tickets::Labels,
        None,
        NEEDED_FEATURES.to_vec(),
        Some((Fault::Timeout, 3)),
    );
    let mut notice = Notice::default();
    let mut lines = Vec::new();
    for _ in 0..3 {
        let why = workshop_sync::queue_pass(&*s.app, &s.store, &s.watched)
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
/// The seam keeps no reads, so each pass asks a read of its own.
#[tokio::test]
async fn the_milestones_read_the_epics_through_the_queue_site() {
    let (s, _) = setup_queue_of(Tickets::Labels, None, NEEDED_FEATURES.to_vec());
    s.world.clone().ticket(900, |t| {
        t.title("An epic")
            .mark(queue::ticket::mark_of(queue::ticket::EPIC))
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
    let status: wire::View = serde_json::from_value(json!({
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
        workshop_sync::refreshes_asked(Some(&status), "web", now),
        [1, 5].into()
    );
    assert!(workshop_sync::refreshes_asked(None, "web", now).is_empty());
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
    let held = workshop_sync::held_says(&[(5, o(4, Some(104)))].into(), &none);
    assert_eq!(
        workshop_sync::held_lines("web", &mut said, &held),
        [
            "web: #5 held out of the start order: it changes src/q.rs too, and a refresh of #104, the pull request of #4, is asked or running"
        ]
    );
    assert!(workshop_sync::held_lines("web", &mut said, &held).is_empty());
    let held = workshop_sync::held_says(&[(5, o(4, None))].into(), &none);
    assert_eq!(workshop_sync::held_lines("web", &mut said, &held).len(), 1);
    assert!(workshop_sync::held_lines("web", &mut said, &Default::default()).is_empty());
    assert!(said.is_empty());
}

/// A stalled issue is said with the dispatcher's reason, beside the
/// overlap hold's.
#[test]
fn a_stalled_issue_is_said_with_its_reason() {
    let held = workshop_sync::held_says(
        &Default::default(),
        &[(7, "its question on record could not be read".to_owned())].into(),
    );
    let mut said = std::collections::BTreeMap::new();
    assert_eq!(
        workshop_sync::held_lines("web", &mut said, &held),
        [
            "web: #7 held out of the start order: the factory refused it on 2 syncs running while it was first and a lane was free: its question on record could not be read"
        ]
    );
}

/// The status pass's mark survives a restart, and a first start begins at
/// now: moved with the mark io into the watch shell at IND-G10 S3.
#[test]
fn the_mark_survives_a_restart_and_starts_at_now() {
    const T: i64 = 1_763_000_000;
    let d = TestDir::new("workshop-liveness");
    let path = noted_path(d.path());
    assert_eq!(read_mark(&path, T), T, "a first start says nothing old");
    write_mark(&path, T - 300).unwrap();
    assert_eq!(read_mark(&path, T + 3600), T - 300);
}
