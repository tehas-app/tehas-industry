use mcp::FactoryTool;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use queue::ticket::{Source, Ticket};
use redact::Known;
use serde_json::{Value, json};
use settings::Tickets;
use tehas_ports::Pool;
use tehas_ports::fake::{BoardOp, FakeSite, Fault, Faulty, Op, World};
use testing::TestDir;
use tokio::sync::broadcast;
use workshop_sessions::{Input, Kind, Sink};

use workshop_sync::Store;
use workshop_sync::open_work::{self, QueueSite};
use workshop_sync::{Gate, NO_WATCH, Watched, noted_path, read_mark, write_mark};

use crate::reads::Host;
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
    let asked = Arc::default();
    (ordering_into(features, Arc::clone(&asked)), asked)
}

/// The same, which keeps what it is sent in `asked`.
pub fn ordering_into(
    features: Vec<&'static str>,
    asked: Arc<Mutex<Vec<Vec<u64>>>>,
) -> workshop_sync::Ordering {
    workshop_sync::Ordering::new(Arc::new(FakeOrders { features, asked }))
}

/// Every feature industry needs, as a tehas 2.0 factory lists them.
const NEEDED_FEATURES: [&str; factory_api::NEEDED.len()] = factory_api::NEEDED;

#[derive(Default)]
pub struct Double(pub Mutex<Vec<Input>>);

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
    _host: Host,
    /// The World the factory's tickets are read from through its queue site.
    world: World,
}

/// The number of a ticket the board read.
fn number(item: &tehas_ports::WorkItem) -> u64 {
    open_work::number_of(&item.ticket.digest.key).unwrap()
}

fn setup(script: fake_mcp::Script) -> Setup {
    let world = World::new();
    let d = dir();
    let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(64);
    let session = Arc::new(Double::default());
    let sink: Arc<dyn Sink> = session.clone();
    let app = Hubbed::new(store.clone(), notify, vec![(FACTORY.to_string(), sink)]);
    let fake = fake_mcp::start(script);
    let host = Host::over_mcp(FACTORY);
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
        factory: host.factory(&fake.url),
        queue: QueueSite::new(Arc::new(FakeSite::new(&world))),
        ordering: ordering(NEEDED_FEATURES.to_vec()).0,
    });
    Setup {
        _dir: d,
        store,
        app,
        session,
        watched,
        _fake: fake,
        _host: host,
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

pub async fn until(what: &str, done: impl Fn() -> bool) {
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
            me: workshop_sync::open_work::Me::known(),
            holders: Default::default(),
        },
    };
    let (ordering, asked) = ordering(features);
    let host = Host::over_mcp(FACTORY);
    let watched = Arc::new(Watched {
        name: FACTORY.into(),
        repo: "acme/acme-web".into(),
        project: FACTORY.into(),
        lanes: 2,
        reserved: Default::default(),
        markers: ["acme-owner".to_owned()].into(),
        tickets,
        milestones: settings::Milestones::Industry,
        login: APP_LOGIN.into(),
        factory: host.factory(&fake.url),
        queue,
        ordering,
    });
    let setup = Setup {
        _dir: d,
        store,
        app,
        session,
        watched,
        _fake: fake,
        _host: host,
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
    let place = || {
        let places = std::sync::Arc::new(workshop_sync::Places::default());
        places.take(&workshop_sync::By::Own, None).ok().unwrap()
    };
    let status = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vendor/tehas/api/status.busy.json"
    ))
    .unwrap();
    let floor = |code: i32| GateFloor {
        gate: Gate::new(
            "/bin/sh",
            vec![
                "-c".into(),
                format!("cat <<'EOF'\n{status}\nEOF\nexit {code}"),
                "sh".into(),
            ],
        ),
        projects: [("acme".to_owned(), "acme".to_owned())].into(),
    };
    assert!(floor(0).status("acme", place()).await.is_ok());
    assert!(
        floor(3).status("acme", place()).await.is_ok(),
        "exit 3 is a failing factory's status"
    );
    assert!(floor(1).status("acme", place()).await.is_err());
    assert!(floor(2).status("acme", place()).await.is_err());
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
        gate: Gate::new(
            "/bin/sh",
            vec![
                "-c".into(),
                r#"printf '{"api":1,"state":"ok","issues":[12,8],"only":true,"reason":"%s"}' "$*""#
                    .into(),
                "sh".into(),
            ],
        ),
        project: "acme".into(),
        factory: "acme-web".into(),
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
    Token, WebLink,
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
    open_work::PortOf,
    Arc<Mutex<Vec<String>>>,
) {
    let asks = Arc::new(Mutex::new(Vec::new()));
    let answers = Arc::new(Mutex::new(answers.into_iter().collect::<VecDeque<_>>()));
    let w = World::new();
    let sites: workshop_sync::SiteOf = Arc::new(move |_| Ok(Arc::new(FakeSite::new(&w))));
    let (a, o) = (Arc::clone(&asks), Arc::clone(&answers));
    let open: open_work::PortOf = Arc::new(move |repo: &str| {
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
/// lands as the two files git's credential helper reads, mode 0600 under
/// 0700, with the scrub knowing the token before it is written.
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
    let gh = d.path().join("pull-adapter");
    let pass = open_work::pull_pass(&sites, &open, &gh, &scrub, &want, None, net::now());
    assert!(matches!(pass, open_work::PullPass::Holds(ref t, _, _) if t.as_str() == PULL_TOKEN));
    assert_eq!(
        *asks.lock().unwrap(),
        [format!("open {SETTINGS}"), "mint Files".to_string()],
        "the files scope over the settings repository alone"
    );
    assert_eq!(
        std::fs::read_to_string(gh.join("token")).unwrap(),
        format!("{PULL_TOKEN}\n")
    );
    assert_eq!(
        std::fs::read_to_string(gh.join("user")).unwrap(),
        "x-access-token\n"
    );
    assert!(!gh.join("hosts.yml").exists(), "nothing of gh's");
    for f in ["user", "token"] {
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
    let gh = d.path().join("pull-adapter");
    let (sites, open, _) = pull_rig(vec![
        answered(PULL_TOKEN, Scope::Files, SETTINGS, 4e9 as i64),
        answered(PULL_TOKEN, Scope::Files, "acme/elsewhere", 4e9 as i64),
    ]);
    assert!(matches!(
        open_work::pull_pass(&sites, &open, &gh, &scrub, &want, None, 1_000),
        open_work::PullPass::Holds(..)
    ));
    let why = match open_work::pull_pass(&sites, &open, &gh, &scrub, &want, None, 1_000) {
        open_work::PullPass::Stands(why) => why,
        _ => panic!("an answer for another repository stands the pull"),
    };
    assert!(why.contains("another repository"), "{why}");
    assert!(!gh.join("token").exists() && !gh.join("user").exists());
    let (sites, open, _) = pull_rig(vec![answered(
        PULL_TOKEN,
        Scope::Session,
        SETTINGS,
        4e9 as i64,
    )]);
    let why = match open_work::pull_pass(&sites, &open, &gh, &scrub, &want, None, 1_000) {
        open_work::PullPass::Stands(why) => why,
        _ => panic!("a scope carrying a write stands the pull"),
    };
    assert!(why.contains("wider scope"), "{why}");
    assert!(
        !gh.join("token").exists(),
        "no file is written for a wider scope"
    );
}

/// A refused mint writes no file and says one line; a refusal that stands
/// is said once, not on every pass. No token stands in a line.
#[test]
fn a_refused_mint_says_one_line_and_writes_no_file() {
    let d = dir();
    let want = workshop_sync::pull_want(SETTINGS).unwrap();
    let gh = d.path().join("pull-adapter");
    let (sites, open, _) = pull_rig(vec![Err(Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::No,
    })]);
    let mut stood = open_work::Stood::default();
    let mut lines = Vec::new();
    for _ in 0..3 {
        match open_work::pull_pass(&sites, &open, &gh, &Known::default(), &want, None, 1_000) {
            open_work::PullPass::Stands(why) => lines.extend(stood.pass(Some(&why))),
            open_work::PullPass::Holds(..) => panic!("a refused mint writes no file"),
            open_work::PullPass::Passes(..) => panic!("nothing is held, nothing is kept"),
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
        !gh.join("token").exists(),
        "no file is written on a refusal"
    );
}

/// When the settings repository is taken away the written files GO, and
/// the pull says why it stands.
#[test]
fn the_written_pair_goes_when_the_settings_repository_is_taken_away() {
    let d = dir();
    let want = workshop_sync::pull_want(SETTINGS).unwrap();
    let gh = d.path().join("pull-adapter");
    let (sites, open, _) = pull_rig(vec![answered(
        PULL_TOKEN,
        Scope::Files,
        SETTINGS,
        4e9 as i64,
    )]);
    assert!(matches!(
        open_work::pull_pass(&sites, &open, &gh, &Known::default(), &want, None, 1_000),
        open_work::PullPass::Holds(..)
    ));
    let gone: workshop_sync::SiteOf = Arc::new(|repo| Err(format!("no row names {repo}")));
    let why = match open_work::pull_pass(&gone, &open, &gh, &Known::default(), &want, None, 1_000) {
        open_work::PullPass::Stands(why) => why,
        _ => panic!("a taken-away repository stands the pull"),
    };
    assert!(why.contains("gone"), "{why}");
    assert!(
        !gh.join("token").exists() && !gh.join("user").exists(),
        "no old token lies about"
    );
}

/// The renewal is asked while a good part of the answered life is left, by
/// the TRUE end from the mint's answer: one second above the half of an
/// answered hour the dir keeps the token and the port asks nothing; one
/// below it the keeper renews, with 29 minutes of the hour still left, and
/// the renewed answer reaches the pull's folder on the later pass.
#[test]
fn the_token_is_renewed_by_the_true_end_of_the_mints_answer() {
    let d = dir();
    let want = workshop_sync::pull_want(SETTINGS).unwrap();
    let gh = d.path().join("pull-adapter");
    let (sites, open, asks) = pull_rig(vec![answered(
        "ghs_law_pull_second",
        Scope::Files,
        SETTINGS,
        46_000,
    )]);
    let held = ("ghs_law_pull_first", At::new(10_000), 6_400);
    let pass = |now| {
        open_work::pull_pass(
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
        matches!(pass(8_199), open_work::PullPass::Holds(ref t, _, _) if t.as_str() == "ghs_law_pull_first")
    );
    assert!(
        asks.lock().unwrap().is_empty(),
        "a token with its life left asks the port nothing"
    );
    assert!(
        matches!(pass(8_201), open_work::PullPass::Holds(ref t, _, _) if t.as_str() == "ghs_law_pull_second")
    );
    assert_eq!(
        *asks.lock().unwrap(),
        [format!("open {SETTINGS}"), "mint Files".to_string()]
    );
    assert!(
        std::fs::read_to_string(gh.join("token"))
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
        let gh = d.path().join("pull-adapter");
        let (sites, open, _) = pull_rig(vec![answered(bad, Scope::Files, SETTINGS, 4e9 as i64)]);
        let why =
            match open_work::pull_pass(&sites, &open, &gh, &Known::default(), &want, None, 1_000) {
                open_work::PullPass::Stands(why) => why,
                _ => panic!("a token that is not one word is refused"),
            };
        assert!(why.contains("not one word"), "{why}");
        assert!(!gh.join("token").exists() && !gh.join("user").exists());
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
    open_work::PortOf,
) {
    answers.insert(0, answered(token, Scope::Files, SETTINGS, 10_000));
    let (sites, open, _) = pull_rig(answers);
    let d = dir();
    let gh = d.path().join("pull-adapter");
    let want = workshop_sync::pull_want(SETTINGS).unwrap();
    let seed = open_work::pull_pass(&sites, &open, &gh, &Known::default(), &want, None, 6_400);
    assert!(matches!(seed, open_work::PullPass::Holds(..)));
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
        open_work::pull_pass(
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
    let mut stood = open_work::Stood::default();
    let mut lines = Vec::new();
    for _ in 0..2 {
        match held_pass!(&sites, &open, &gh, "good1", 9_500) {
            open_work::PullPass::Passes(why) => lines.extend(stood.pass(Some(&why))),
            _ => panic!("a passing failure keeps the pair"),
        }
    }
    assert_eq!(lines.len(), 1, "said once: {lines:?}");
    assert!(
        std::fs::read_to_string(gh.join("token"))
            .unwrap()
            .contains("good1")
    );
}

/// The same failure at the true end goes: no keeping arm holds past it.
#[test]
fn the_same_passing_failure_at_the_true_end_takes_the_pair_away() {
    let (_d, gh, sites, open) = pull_seeded("end1", vec![unavailable(Passing::Unreachable)]);
    let pass = held_pass!(&sites, &open, &gh, "end1", 10_000);
    assert!(matches!(pass, open_work::PullPass::Stands(ref w) if w.contains("mint")));
    assert!(!gh.join("token").exists() && !gh.join("user").exists());
}

/// A word that is an answer goes at once: Forbidden takes the pair away.
#[test]
fn a_forbidden_answer_with_life_left_takes_the_pair_away() {
    let (_d, gh, sites, open) = pull_seeded("forbid1", vec![Err(Outcome::Forbidden)]);
    let pass = held_pass!(&sites, &open, &gh, "forbid1", 9_500);
    assert!(matches!(pass, open_work::PullPass::Stands(ref w) if w.contains("Forbidden")));
    assert!(!gh.join("token").exists() && !gh.join("user").exists());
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
    assert!(matches!(first, open_work::PullPass::Passes(..)));
    let next = held_pass!(&sites, &open, &gh, "good2", 9_501);
    assert!(matches!(next, open_work::PullPass::Holds(ref t, _, _) if t.as_str() == "new2"));
    assert!(
        std::fs::read_to_string(gh.join("token"))
            .unwrap()
            .contains("new2")
    );
}

/// The keeper's loop under a clock: the step walked minute by minute from
/// 1_000 to 4_600, keeping what each check handed back.
async fn walk(
    sites: workshop_sync::SiteOf,
    open: open_work::PortOf,
    gh: PathBuf,
    asks: Arc<Mutex<Vec<String>>>,
) -> Vec<(i64, Option<(String, At, i64)>, usize, Option<String>)> {
    let (mut stood, mut held, mut seen) = (open_work::Stood::default(), None, Vec::new());
    let keeper = PullKeeper {
        open,
        sites,
        dir: gh.clone(),
        scrub: Known::default(),
        repo: workshop_sync::pull_want(SETTINGS).unwrap(),
    };
    for m in 0..=60 {
        let now = 1_000 + 60 * m;
        let (next, _) = pull_keeper_step(&keeper, held, now, &mut stood).await;
        held = next;
        let record = asks.lock().unwrap();
        let n = record.iter().filter(|a| a.starts_with("mint")).count();
        let file = std::fs::read_to_string(gh.join("token")).ok();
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
    let gh = d.path().join("pull-adapter");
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
    let gh = d.path().join("pull-adapter");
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
    assert!(!gh.join("token").exists() && !gh.join("user").exists());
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

/// A read of the open tickets that failed whole, or was cut, stores nothing:
/// the order a person made stands as it was, to the letter.
#[tokio::test]
async fn a_failed_read_of_the_open_tickets_leaves_the_stored_order() {
    for fault in [Fault::Timeout, Fault::Cut, Fault::Malformed] {
        let (s, _) = setup_queue_faulty(
            Tickets::Managed,
            None,
            NEEDED_FEATURES.to_vec(),
            Some((fault, 1)),
        );
        let made = queue::Order {
            priority: vec![queue::Pin::Issue(2), queue::Pin::Epic(900)],
            epics: vec![900],
            loose: vec![8, 2, 5],
        };
        s.store.set_order(FACTORY, &made).unwrap();
        workshop_sync::queue_pass(&*s.app, &s.store, &s.watched)
            .await
            .unwrap_err();
        assert_eq!(s.store.order(FACTORY).unwrap(), made, "{fault:?}");
        queue_pass(&s).await;
        assert_ne!(s.store.order(FACTORY).unwrap(), made, "the next one stores");
    }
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
        allowed: Default::default(),
    };
    let got = workshop_sync::milestones::keep(&sites, &setup, &s.store, 1000)
        .await
        .unwrap();
    let (items, _) =
        open_work::split_work(&open_work::open_work(&s.watched.queue, 0).await.unwrap().0);
    let expected: Vec<u64> = items
        .iter()
        .filter(|i| open_work::is_epic(i))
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
            "web: #7 held out of the start order: the factory refused it on 2 syncs running while it was first and a lane was free: \"its question on record could not be read\""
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

/// A line of the gate's live stream that does not read whole is none: one with
/// nothing in it, a row that is not three hundred seconds, an end that is no time.
#[test]
fn a_live_line_that_does_not_read_is_refused() {
    let line = |end: &str, seconds: usize| {
        let row = serde_json::json!({"factory": "f", "person": "-", "pool": "main",
            "model": "m", "tokens": vec![7; seconds]});
        serde_json::json!({"at": "2026-11-01T12:00:07Z", "live_at": "2026-11-01T12:00:07Z",
            "seconds": {"end": end, "rows": [row]}})
    };
    let end = "2026-11-01T12:00:06Z";
    let whole = line(end, 300).to_string();
    let read = workshop_sync::read_live(&whole).unwrap();
    assert_eq!(read.seconds.unwrap().rows[0].tokens, [7; 300]);
    for bad in [
        "{}".to_owned(),
        whole[1..].to_owned(),
        line(end, 299).to_string(),
        line(end, 301).to_string(),
        line("noon", 300).to_string(),
    ] {
        assert!(workshop_sync::read_live(&bad).is_err(), "{bad}");
    }
}
