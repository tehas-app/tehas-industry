//! The factory's events, status and decisions by the one road that its record
//! names. Beside each read interface here stands an MCP server with a health
//! page that would answer.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use factory_read::Reader;
use mcp::FactoryTool;
use queue::{Order, Stalls};
use serde_json::{Value, json};
use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, TicketsOp};
use tehas_ports::{TicketKey, Write};
use testing::{FakeRead, Port, ReadScript, ReadSeen, fake_mcp};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;
use workshop_sessions::{Input, Sink};
use workshop_sync::open_work::{self, SyncReport};
use workshop_sync::{Store, Watched};

use crate::reads::{Host, refusal, sampled};
use crate::support::{self, Hubbed, REPO};
use crate::watch::{Double, ordering_into, until};

mod hostile;

const FACTORY: &str = "acme-web";
const OTHER: &str = "acme-shop";
const STATUS: &str = "/v1/status";
const EVENTS: &str = "/v1/events";
const DECISIONS: &str = "/v1/decisions";
/// A marker of an earlier read.
const MARKER: &str = "1.7.0.0.0000000000000000.0.0.0.0000000000000000";

/// The sample of a status, as the factory of [`REPO`] gives it by each road,
/// of now: a stale one says nothing of a free slot.
fn status() -> (Value, Value) {
    let (mut https, mut mcp) = sampled("status.full");
    for answer in [&mut https, &mut mcp] {
        answer["repo"] = json!(REPO);
        answer["stale"] = json!(false);
    }
    (https, mcp)
}

/// A read interface with the answers of the samples.
fn interface() -> ReadScript {
    ReadScript::default()
        .answer(STATUS, 200, status().0)
        .answer(EVENTS, 200, sampled("events.full").0)
        .answer(DECISIONS, 200, sampled("decisions.full").0)
}

/// An MCP server with the same facts, and a health page.
fn server() -> fake_mcp::Script {
    let mut script = fake_mcp::Script::default()
        .tool(FactoryTool::Status.name(), status().1)
        .tool(FactoryTool::Events.name(), sampled("events.full").1)
        .tool(FactoryTool::Decisions.name(), sampled("decisions.full").1);
    script.health = Some((200, json!({"status": "pass"})));
    script
}

/// The open tickets that the queue is made of.
fn issues() -> Vec<Value> {
    let pages: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/ticket-pages.json")).unwrap();
    support::issues_of_pages(&pages)
}

/// A workshop of `names`, each read as its host has it, with an MCP server of
/// its own.
struct Workshop {
    dir: testing::TestDir,
    store: Arc<Store>,
    app: Arc<Hubbed>,
    session: Arc<Double>,
    asked: Arc<Mutex<Vec<Vec<u64>>>>,
    mcp: fake_mcp::Fake,
}

impl Workshop {
    fn new(names: &[&str]) -> Workshop {
        let dir = testing::TestDir::new("workshop-roads");
        let store = Arc::new(Store::open(&dir.join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(64);
        let session = Arc::new(Double::default());
        let tab = |name: &&str| ((*name).to_owned(), session.clone() as Arc<dyn Sink>);
        let app = Hubbed::new(store.clone(), notify, names.iter().map(tab).collect());
        for name in names {
            store.set_cursor(name, MARKER).unwrap();
        }
        Workshop {
            dir,
            store,
            app,
            session,
            asked: Arc::default(),
            mcp: fake_mcp::start(server()),
        }
    }

    fn watched(&self, name: &str, host: &Host) -> Arc<Watched> {
        let ordering = ordering_into(factory_api::NEEDED.to_vec(), Arc::clone(&self.asked));
        Arc::new(Watched {
            name: name.to_owned(),
            repo: REPO.to_owned(),
            project: name.to_owned(),
            lanes: 2,
            reserved: Default::default(),
            markers: ["acme-owner".to_owned()].into(),
            tickets: settings::Tickets::Labels,
            milestones: settings::Milestones::None,
            login: "acme-workshop[bot]".into(),
            factory: host.factory(&self.mcp.url),
            queue: support::queue_of(&issues()).0,
            ordering,
        })
    }

    /// The watch and the queue of `f`, as the workshop runs them.
    fn start(&self, f: &Arc<Watched>) -> Running {
        let sink: Arc<dyn Sink> = self.session.clone();
        let (app, store) = (self.app.clone(), self.store.clone());
        let watch = workshop_sync::watch(app.clone(), store.clone(), f.clone(), sink);
        let queue = workshop_sync::keep_queue(app, store, f.clone(), self.state());
        Running([tokio::spawn(watch), tokio::spawn(queue)])
    }

    /// Where the workshop keeps its state.
    fn state(&self) -> std::path::PathBuf {
        self.dir.path().to_path_buf()
    }

    fn cursor(&self, name: &str) -> String {
        self.store.cursor(name).unwrap().unwrap()
    }

    /// Why the page says that the queue of `name` is paused, and whether it has
    /// one to show.
    fn page(&self, name: &str) -> (Option<String>, bool) {
        let tab = &workshop_sync::Hub::board(&*self.app).tabs[name];
        let synced = tab.synced.lock().unwrap();
        (synced.paused.clone(), synced.view.is_some())
    }
}

impl Workshop {
    /// The report on the queue of `name` that lies in the workshop's state, as
    /// another program reads it, and the one on the page.
    fn reports(&self, name: &str) -> Option<(queue::Report, queue::Report)> {
        let at = self.state().join(queue::report_file(name));
        let text = std::fs::read_to_string(at).ok()?;
        let now = queue::checked(name, Some(&text), net::now());
        let tab = &workshop_sync::Hub::board(&*self.app).tabs[name];
        Some((now, tab.synced.lock().unwrap().report.clone()?))
    }
}

/// Each sync leaves its report for another program, for its owner alone.
#[tokio::test]
async fn a_sync_leaves_its_report_on_the_queue() {
    use std::os::unix::fs::PermissionsExt;
    let w = Workshop::new(&[FACTORY]);
    let host = Host::over_mcp(FACTORY);
    let running = w.start(&w.watched(FACTORY, &host));
    until("a report", || w.reports(FACTORY).is_some()).await;
    drop(running);
    let (kept, shown) = w.reports(FACTORY).unwrap();
    assert_eq!(kept, shown);
    assert_eq!((&*kept.factory, &kept.not_read), (FACTORY, &None));
    let at = w.state().join(queue::report_file(FACTORY));
    let mode = std::fs::metadata(at).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

/// The harm: a paused factory starts nothing, and the report of its queue calls it one
/// that moves.
#[tokio::test]
async fn the_report_says_that_the_factory_is_paused() {
    let mut plain = issues().into_iter().find(|i| i["number"] == 5).unwrap();
    plain["labels"] = json!({"nodes": []});
    for paused in [false, true] {
        let w = Workshop::new(&[FACTORY]);
        let host = Host::over_mcp(FACTORY);
        let mut status = status().0;
        status["paused"] = json!(paused);
        let script = ReadScript::default()
            .answer(STATUS, 200, status)
            .answer(EVENTS, 200, sampled("events.full").0)
            .answer(DECISIONS, 200, sampled("decisions.full").0);
        let read = FakeRead::start(script);
        host.goes_over_https(&read);
        let (queue, _world) = support::queue_of(&[plain.clone()]);
        let mut f = w.watched(FACTORY, &host);
        Arc::get_mut(&mut f).unwrap().queue = queue;
        let running = w.start(&f);
        until("a report", || w.reports(FACTORY).is_some()).await;
        drop(running);
        let (kept, _) = w.reports(FACTORY).unwrap();
        assert_eq!(kept.verdict, queue::Verdict::NoDeadEnds, "{kept:?}");
        assert_eq!(kept.paused, Some(paused));
        assert_eq!(queue::text(&kept).contains("is paused"), paused);
    }
}

/// The harm: a graph too large to look through is a queue that was not read,
/// and its report said beside it the factory's pause, what holds its starts and
/// what waits for a path, all read with the graph, where
/// api/queue-check.schema.json says they are null and empty.
#[tokio::test]
async fn a_graph_too_large_to_read_says_no_pause_hold_or_wait_beside_it() {
    let schema: Value =
        serde_json::from_str(include_str!("../../../../api/queue-check.schema.json")).unwrap();
    let repo = json!({"nameWithOwner": REPO});
    let mut first = issues().into_iter().find(|i| i["number"] == 5).unwrap();
    first["labels"] = json!({"nodes": [{"name": "tehas:ready"}]});
    first["body"] = json!("Fix it. [paths: src/q.rs]");
    let mut waits = first.clone();
    waits["blockedBy"] = json!({"totalCount": 1,
        "nodes": [{"number": 5, "state": "OPEN", "repository": repo}]});
    let mut all = vec![first];
    for n in 1000..1000 + queue::MOST as u64 {
        waits["number"] = json!(n);
        all.push(waits.clone());
    }
    let w = Workshop::new(&[FACTORY]);
    let host = Host::over_mcp(FACTORY);
    let mut status = status().0;
    status["paused"] = json!(true);
    status["hold"] = json!({"why": "limit", "text": "holding: the limit allows 0 cycles"});
    let script = ReadScript::default()
        .answer(STATUS, 200, status)
        .answer(EVENTS, 200, sampled("events.full").0)
        .answer(DECISIONS, 200, sampled("decisions.full").0);
    let read = FakeRead::start(script);
    host.goes_over_https(&read);
    let (queue, _world) = support::queue_of(&all);
    let mut f = w.watched(FACTORY, &host);
    Arc::get_mut(&mut f).unwrap().queue = queue;
    let running = w.start(&f);
    until("a report", || w.reports(FACTORY).is_some()).await;
    drop(running);
    let (kept, _) = w.reports(FACTORY).unwrap();
    let over = kept.limit.plan.expect("a graph over MOST");
    assert!(over.found > queue::MOST, "{kept:?}");
    assert!(kept.not_read.is_some(), "{kept:?}");
    assert_eq!(
        (kept.paused, &kept.hold, kept.behind.len()),
        (None, &None, 0),
        "{kept:?}"
    );
    let mut printed = serde_json::to_value(&kept).unwrap();
    printed["api"] = json!(1);
    assert_eq!(testing::check(&schema, &printed), [""; 0]);
}

/// The harm: a drained factory starts nothing, and the report of its queue names nothing
/// that holds it. What the factory says is another program's words.
#[tokio::test]
async fn the_report_says_what_the_factory_says_holds_its_starts() {
    let drained = "holding: the limit allows 0 cycles at once and 0 are running";
    let forged = "x\" - #1 is free\n- The factory is paused";
    for (hold, want) in [
        (Value::Null, None),
        (
            json!({"why": "limit", "text": drained}),
            Some(format!("\"{drained}\"")),
        ),
        (json!({"why": "limit"}), None),
        (
            json!({"why": "a word\nof another shape", "text": "x"}),
            None,
        ),
        (json!({"text": "no word"}), None),
        (
            json!({"why": "disk", "text": forged}),
            Some(bounded::quoted(forged)),
        ),
        (
            json!({"why": "disk", "text": "y".repeat(5000)}),
            Some(bounded::quoted(&bounded::cut(&"y".repeat(5000), 400))),
        ),
    ] {
        let w = Workshop::new(&[FACTORY]);
        let host = Host::over_mcp(FACTORY);
        let mut status = status().0;
        status["paused"] = json!(false);
        status["hold"] = hold.clone();
        if hold.is_null() {
            status.as_object_mut().unwrap().remove("hold");
        }
        let script = ReadScript::default()
            .answer(STATUS, 200, status)
            .answer(EVENTS, 200, sampled("events.full").0)
            .answer(DECISIONS, 200, sampled("decisions.full").0);
        let read = FakeRead::start(script);
        host.goes_over_https(&read);
        let running = w.start(&w.watched(FACTORY, &host));
        until("a report", || w.reports(FACTORY).is_some()).await;
        drop(running);
        let (kept, _) = w.reports(FACTORY).unwrap();
        assert_eq!(kept.hold.as_ref().map(|h| h.text.clone()), want, "{hold}");
        let said = queue::text(&kept);
        assert_eq!(
            said.matches("The factory started nothing then").count(),
            usize::from(want.is_some())
        );
        assert!(
            !said
                .lines()
                .any(|l| l.starts_with("- The factory is paused")),
            "{said}"
        );
    }
}

/// The harm: two issues name the same file, one waits for the other, and the report of
/// the queue names neither.
#[tokio::test]
async fn the_report_names_an_issue_that_waits_for_a_path() {
    let mut first = issues().into_iter().find(|i| i["number"] == 5).unwrap();
    first["labels"] = json!({"nodes": [{"name": "tehas:ready"}]});
    first["body"] = json!("Fix it. [paths: src/q.rs]");
    let mut second = first.clone();
    second["number"] = json!(6);
    let mut apart = first.clone();
    (apart["number"], apart["body"]) = (json!(7), json!("Fix it. [paths: docs/x.md]"));
    let w = Workshop::new(&[FACTORY]);
    let host = Host::over_mcp(FACTORY);
    let (queue, _world) = support::queue_of(&[first, second, apart]);
    let mut f = w.watched(FACTORY, &host);
    Arc::get_mut(&mut f).unwrap().queue = queue;
    let running = w.start(&f);
    until("a report", || w.reports(FACTORY).is_some()).await;
    drop(running);
    let (kept, _) = w.reports(FACTORY).unwrap();
    let [b] = &kept.behind[..] else {
        panic!("{kept:?}")
    };
    assert_eq!(
        (b.at, &b.paths),
        (queue::At::First, &vec!["src/q.rs".to_owned()])
    );
    let pair: BTreeSet<u64> = b.holds.iter().copied().chain([b.issue]).collect();
    assert_eq!((b.holds.len(), pair), (1, BTreeSet::from([5, 6])));
}

/// More tickets than one pass writes to, each with a link that the App alone
/// wrote. The report comes after the pass: it says of no link that the next
/// sync takes it back when this one has, and of none after a pass that failed.
#[tokio::test]
async fn the_report_names_the_links_that_the_next_sync_takes_back_and_no_other() {
    let mut issues = issues();
    let two = issues.iter().position(|i| i["number"] == 2).unwrap();
    let mut linked = issues.remove(two);
    let repo = json!({"nameWithOwner": REPO});
    linked["blockedBy"] = json!({"totalCount": 1,
        "nodes": [{"number": 5, "state": "OPEN", "repository": repo}]});
    linked["linkEvents"] = json!({"nodes": [{"__typename": "BlockedByAddedEvent",
        "actor": {"__typename": "Bot", "login": "acme-app", "ours": true},
        "createdAt": "2026-11-19T07:00:00Z",
        "blockingIssue": {"number": 5, "repository": repo}}]});
    let all: BTreeSet<u64> = (100..105 + queue::WRITES_PER_PASS as u64).collect();
    for n in &all {
        linked["number"] = json!(n);
        issues.push(linked.clone());
    }
    let managed = settings::Tickets::Managed;
    for (tickets, fault) in [
        (managed, None),
        (managed, Some((Fault::Unreachable, 1))),
        (settings::Tickets::Labels, None),
    ] {
        let w = Workshop::new(&[FACTORY]);
        let host = Host::over_mcp(FACTORY);
        let (mut queue, world) = support::queue_of(&issues);
        let failed = fault.is_some();
        if let Some((fault, times)) = fault {
            let site = Faulty::new(FakeSite::new(&world));
            let site = site.on(Op::Tickets(TicketsOp::StopWaiting), fault);
            queue.site = Arc::new(site.times(times));
        }
        let mut f = w.watched(FACTORY, &host);
        let of = Arc::get_mut(&mut f).unwrap();
        (of.tickets, of.queue) = (tickets, queue);
        let running = w.start(&f);
        until("a report", || w.reports(FACTORY).is_some()).await;
        drop(running);
        let (report, _) = w.reports(FACTORY).unwrap();
        assert_eq!(report.not_read, None);
        let gone: BTreeSet<u64> = world
            .wrote()
            .iter()
            .filter_map(|wrote| match &wrote.what {
                Write::StopWaiting {
                    ticket: TicketKey::Number(n),
                    ..
                } => Some(n.get()),
                _ => None,
            })
            .collect();
        let next: BTreeSet<u64> = report.take_back.iter().map(|p| p.from).collect();
        if tickets == managed && !failed {
            assert!(!gone.is_empty() && !next.is_empty(), "{gone:?} {next:?}");
            assert!(gone.is_disjoint(&next), "{gone:?} {next:?}");
            assert_eq!(&gone | &next, all);
        } else {
            assert!(gone.is_empty() && next.is_empty(), "{gone:?} {next:?}");
        }
    }
}

/// The tasks of one factory, ended with the test.
struct Running([JoinHandle<()>; 2]);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.iter().for_each(JoinHandle::abort);
    }
}

/// The marker that the sample's events end with.
fn next() -> String {
    sampled("events.full").0["next"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn the_same_events_give_the_same_page_by_either_road() {
    let mut pages = Vec::new();
    for https in [false, true] {
        let w = Workshop::new(&[FACTORY]);
        let host = Host::over_mcp(FACTORY);
        let read = FakeRead::start(interface());
        if https {
            host.goes_over_https(&read);
        }
        let running = w.start(&w.watched(FACTORY, &host));
        until("the cursor to move", || w.cursor(FACTORY) != MARKER).await;
        drop(running);
        let asked = read.seen().iter().any(|s| s.path.starts_with(EVENTS));
        assert_eq!(asked, https);
        assert_eq!(w.mcp.seen().is_empty(), https);
        pages.push((w.session.0.lock().unwrap().clone(), w.cursor(FACTORY)));
    }
    assert_eq!(format!("{:?}", pages[0]), format!("{:?}", pages[1]));
    let (inputs, cursor) = &pages[0];
    assert_eq!(*cursor, next());
    assert_eq!(inputs.len(), 4, "{inputs:?}");
    assert!(matches!(inputs[3], Input::Done(_)), "{inputs:?}");
}

/// A sync of the tickets of [`issues`] with `factory`, after one that learnt
/// `stalls`, and the start orders it sent.
async fn sync(factory: &factory_read::Factory, stalls: &Stalls) -> (SyncReport, Vec<Vec<u64>>) {
    let asked: Arc<Mutex<Vec<Vec<u64>>>> = Arc::default();
    let ordering = ordering_into(factory_api::NEEDED.to_vec(), Arc::clone(&asked));
    let order = Order {
        priority: Vec::new(),
        epics: Vec::new(),
        loose: vec![5, 2, 8, 10],
    };
    let rules = open_work::Rules {
        lanes: 9,
        known_running: 0,
        reserved: &BTreeSet::new(),
        markers: &["acme-owner".to_owned()].into(),
        managed: None,
        orders: ordering.orders(),
        refreshes: &BTreeSet::new(),
        milestones: settings::Milestones::None,
        stalls,
        holds: &Default::default(),
    };
    let queue = support::queue_of(&issues()).0;
    let mut report = open_work::sync(&queue, factory, REPO, &order, &rules)
        .await
        .unwrap();
    // The clock's, and no facts of the factory's.
    report.read_at = 0;
    report.judged.at = 0;
    let asked = asked.lock().unwrap().clone();
    (report, asked)
}

/// The decision that the dispatcher skipped the issue `n` at `minute`.
fn skipped(n: u64, minute: u32) -> Value {
    json!({"api": 1, "whole": true, "decisions": [
        {"time": format!("2026-11-19T10:{minute:02}:00Z"), "decision": "skip", "issue": n,
         "reason": "its question on record could not be read"},
    ]})
}

/// Two syncs, so that an issue which the factory skips on both is left out.
#[tokio::test]
async fn the_same_facts_give_the_same_queue_by_either_road() {
    let (host, mcp) = (Host::over_mcp(FACTORY), fake_mcp::start(server()));
    let first = sync(&host.factory(&mcp.url), &Stalls::default()).await;
    let first = first.0.ranked[0];
    let mut queues = Vec::new();
    for https in [false, true] {
        let host = Host::over_mcp(FACTORY);
        let mcp = fake_mcp::start(server());
        let read = FakeRead::start(interface());
        if https {
            host.goes_over_https(&read);
        }
        let factory = host.factory(&mcp.url);
        let mut stalls = Stalls::default();
        let mut both = Vec::new();
        for minute in [1, 2] {
            let decisions = skipped(first, minute);
            mcp.set(server().tool(FactoryTool::Decisions.name(), decisions.clone()));
            read.set(interface().answer(DECISIONS, 200, decisions));
            let (report, asked) = sync(&factory, &stalls).await;
            stalls = report.stalls.clone();
            both.push((report, asked));
        }
        assert_eq!(read.seen().is_empty(), !https);
        assert_eq!(mcp.seen().is_empty(), https);
        queues.push(both);
    }
    assert_eq!(queues[0], queues[1]);
    let (report, asked) = &queues[0][1];
    assert!(report.skipped.contains_key(&first), "{:?}", report.skipped);
    assert!(!asked[0].contains(&first), "{asked:?}");
    assert_eq!(report.decisions_unread, None);
    assert_eq!(report.running, 1, "the cycle of the sample");
}

/// The one known difference: a factory whose dispatcher has no log yet has no
/// decisions over HTTPS, and MCP's tool gives an error.
#[tokio::test]
async fn without_a_dispatchers_log_the_queue_is_the_same_but_for_what_it_says() {
    let mut queues = Vec::new();
    for https in [false, true] {
        let host = Host::over_mcp(FACTORY);
        let mut script = server();
        script.tools.remove(FactoryTool::Decisions.name());
        script.listed_only = vec![FactoryTool::Decisions.name().to_owned()];
        let mcp = fake_mcp::start(script);
        let none = sampled("decisions.empty").0;
        let read = FakeRead::start(interface().answer(DECISIONS, 200, none));
        if https {
            host.goes_over_https(&read);
        }
        queues.push(sync(&host.factory(&mcp.url), &Stalls::default()).await);
    }
    let said = queues[0].0.decisions_unread.take().unwrap();
    let start = "the factory's decisions could not be read: ";
    assert!(said.starts_with(start), "{said}");
    assert_eq!(queues[1].0.decisions_unread, None);
    assert_eq!(queues[0], queues[1]);
}

/// What is wrong with a factory over HTTPS.
#[derive(Clone, Copy, Debug)]
enum Wrong {
    Pin,
    Ended,
    Status(u16, &'static str),
    Closed,
    NoRecord,
    Damaged,
    /// The status leaves out this fact.
    Lacks(&'static str),
}

/// The queue is paused and says so, no order goes out, no event is handed over,
/// and neither the MCP server nor the health page is asked.
#[tokio::test]
async fn a_factory_whose_read_fails_is_read_by_no_other_door() {
    let cases = [
        (Wrong::Pin, "is not one pinned for this factory"),
        (Wrong::Ended, "has passed its end"),
        (
            Wrong::Status(401, "no-key"),
            "it does not know the key [401 no-key]. Next, on the host: sudo industry read keys acme-web",
        ),
        (
            Wrong::Status(401, "key-ended"),
            "[401 key-ended]. Next, on the host: sudo industry read keys acme-web",
        ),
        (
            Wrong::Status(403, "no-right"),
            "[403 no-right]. Next, on the host: sudo industry read keys acme-web",
        ),
        (Wrong::Closed, "the factory was not reached"),
        (
            Wrong::NoRecord,
            "was lost or never written. Next, on the host: sudo industry read first acme-web",
        ),
        (
            Wrong::Damaged,
            "it does not read. Next, on the host: sudo industry doctor",
        ),
        (Wrong::Lacks("cycles"), "leaves out a fact"),
        (Wrong::Lacks("queue"), "leaves out a fact"),
        (Wrong::Lacks("paused"), "leaves out a fact"),
    ];
    for (wrong, why) in cases {
        let w = Workshop::new(&[FACTORY]);
        let host = Host::over_mcp(FACTORY);
        let read = FakeRead::start(interface());
        let closed = Port::hold();
        host.goes_over_https(&read);
        match wrong {
            Wrong::Pin => host.trusts(read.at, &"0a".repeat(32)),
            Wrong::Ended => host.trusted(&read),
            Wrong::Status(status, kind) => {
                let body = refusal(kind);
                let script = ReadScript::default();
                read.set(
                    script
                        .answer(STATUS, status, body.clone())
                        .answer(EVENTS, status, body),
                );
            }
            Wrong::Closed => host.trusts(closed.at(), &read.pin),
            Wrong::NoRecord => std::fs::remove_file(host.record()).unwrap(),
            Wrong::Damaged => std::fs::write(host.record(), "{").unwrap(),
            Wrong::Lacks(fact) => {
                let mut status = status().0;
                status.as_object_mut().unwrap().remove(fact).unwrap();
                read.set(ReadScript::default().answer(STATUS, 200, status));
            }
        }
        let running = w.start(&w.watched(FACTORY, &host));
        until("the page to say it", || w.page(FACTORY).0.is_some()).await;
        // The status and the events were each tried where there is a door.
        let tried = match wrong {
            Wrong::NoRecord | Wrong::Damaged | Wrong::Closed => 0,
            _ => 2,
        };
        until("both reads", || read.connections() >= tried).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(running);
        let (said, has_view) = w.page(FACTORY);
        let said = said.unwrap();
        // Its report never says that the queue moves.
        let (kept, shown) = w.reports(FACTORY).expect("a report");
        assert_eq!((&kept, queue::code(&kept)), (&shown, 2), "{wrong:?}");
        let not_read = kept.not_read.unwrap();
        assert!(not_read.contains(why), "{wrong:?}: {not_read}");
        let start = "the factory's status could not be read: ";
        assert!(
            said.starts_with(start) && said.contains(why),
            "{wrong:?}: {said}"
        );
        // Only the host can tell whether another certificate is the factory's own.
        let is_of_the_cert = matches!(wrong, Wrong::Pin | Wrong::Ended);
        assert!(
            !is_of_the_cert
                || said.ends_with(
                    "Next, on the host: sudo industry doctor, which says the step for it"
                ),
            "{said}"
        );
        assert!(!has_view, "{wrong:?}");
        assert!(w.asked.lock().unwrap().is_empty(), "{wrong:?}");
        assert!(w.session.0.lock().unwrap().is_empty(), "{wrong:?}");
        assert_eq!(w.cursor(FACTORY), MARKER, "{wrong:?}");
        let seen = w.mcp.seen();
        assert!(seen.is_empty(), "{wrong:?}: MCP was asked: {seen:?}");
    }
}

/// The next round of the watch is due.
async fn a_round_later() {
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(30)).await;
    tokio::time::resume();
}

#[tokio::test]
async fn a_record_that_changes_counts_at_the_next_read_and_the_marker_goes_on() {
    let w = Workshop::new(&[FACTORY]);
    let host = Host::over_mcp(FACTORY);
    let answer = |next: &str| json!({"api": 1, "events": [], "next": next, "more": false});
    let read = FakeRead::start(interface().answer(EVENTS, 200, answer("1.2")));
    let tool = |next| server().tool(FactoryTool::Events.name(), answer(next));
    w.mcp.set(tool("1.1"));
    let f = w.watched(FACTORY, &host);
    let sink: Arc<dyn Sink> = w.session.clone();
    let watch = workshop_sync::watch(w.app.clone(), w.store.clone(), f.clone(), sink);
    let watch = tokio::spawn(watch);
    let pass = async || workshop_sync::queue_pass(&*w.app, &w.store, &f).await;

    until("the first marker", || w.cursor(FACTORY) == "1.1").await;
    pass().await.unwrap();
    assert_eq!(read.connections(), 0);

    host.goes_over_https(&read);
    let over_mcp = w.mcp.seen().len();
    a_round_later().await;
    until("the marker over HTTPS", || w.cursor(FACTORY) == "1.2").await;
    assert_eq!(read.seen()[0].path, format!("{EVENTS}?after=1.1&limit=100"));
    pass().await.unwrap();
    assert_eq!(w.mcp.seen().len(), over_mcp, "MCP was asked");

    // One that is lost meanwhile stops both, until it is there again.
    let over_https = read.connections();
    let aside = host.record().with_extension("aside");
    std::fs::rename(host.record(), &aside).unwrap();
    assert!(pass().await.is_err());
    std::fs::rename(&aside, host.record()).unwrap();
    assert_eq!(read.connections(), over_https);

    host.goes_back_to_mcp();
    w.mcp.set(tool("1.3"));
    a_round_later().await;
    until("the marker over MCP", || w.cursor(FACTORY) == "1.3").await;
    let last = w.mcp.seen().pop().unwrap();
    assert!(last.body.to_string().contains("\"1.2\""), "{}", last.body);
    pass().await.unwrap();
    assert_eq!(read.connections(), over_https);
    watch.abort();
}

/// The cycles that a pass saw count at the next one, where the factory's status is stale: it says
/// nothing of what runs now.
#[tokio::test]
async fn a_stale_status_leaves_the_cycles_of_the_last_pass() {
    let w = Workshop::new(&[FACTORY]);
    let host = Host::over_mcp(FACTORY);
    let f = w.watched(FACTORY, &host);
    let runs = |cycles: &[u64], stale: bool| {
        let mut status = status().1;
        status["stale"] = json!(stale);
        status["queue"]["building"] = json!(0);
        status["cycles"] = cycles
            .iter()
            .map(|n| json!({"issue": n, "running": true}))
            .collect();
        server().tool(FactoryTool::Status.name(), status)
    };
    for (cycles, stale, counted) in [
        (&[1, 2][..], false, 2),
        (&[], true, 2),
        (&[], true, 2),
        (&[3], false, 1),
    ] {
        w.mcp.set(runs(cycles, stale));
        workshop_sync::queue_pass(&*w.app, &w.store, &f)
            .await
            .unwrap();
        assert_eq!(
            workshop_sync::Hub::board(&*w.app).running(FACTORY),
            counted,
            "{cycles:?}"
        );
        assert_eq!(unsure(&w), stale, "{cycles:?}");
        // Whoever is told that the queue was read finds the doubt with it.
        let told = w.app.told_unsure.lock().unwrap().last().copied();
        assert_eq!(told, Some(stale), "{cycles:?}");
    }
    // A workshop that starts anew knows no last count, and says that it is not sure.
    let again = Workshop::new(&[FACTORY]);
    again.mcp.set(runs(&[], true));
    let host = Host::over_mcp(FACTORY);
    let f = again.watched(FACTORY, &host);
    workshop_sync::queue_pass(&*again.app, &again.store, &f)
        .await
        .unwrap();
    assert!(unsure(&again));
}

/// Over HTTPS too: the read interface gives a status that may be old, and says so.
#[tokio::test]
async fn a_stale_status_over_https_shows_no_next_start() {
    for stale in [false, true] {
        let host = Host::over_mcp(FACTORY);
        let mut old = status().0;
        old["stale"] = json!(stale);
        let read = FakeRead::start(interface().answer(STATUS, 200, old));
        host.goes_over_https(&read);
        let mcp = fake_mcp::start(server());
        let (report, _) = sync(&host.factory(&mcp.url), &Stalls::default()).await;
        assert_eq!(report.next.is_empty(), stale);
        assert_eq!(report.runs_whole, !stale);
        assert!(!report.ranked.is_empty() && mcp.seen().is_empty());
    }
}

/// Whether the count of the last pass is said as not sure.
fn unsure(w: &Workshop) -> bool {
    let tab = &workshop_sync::Hub::board(&*w.app).tabs[FACTORY];
    tab.synced.lock().unwrap().runs_unsure
}

/// Without its own key the watch asks nothing, whichever others are there.
#[tokio::test]
async fn the_watch_has_its_own_key_alone_and_asks_for_no_log_and_no_run() {
    let w = Workshop::new(&[FACTORY]);
    let host = Host::over_mcp(FACTORY);
    let read = FakeRead::start(interface());
    host.goes_over_https(&read);
    host.place(Reader::Console);
    host.place(Reader::Session);
    let running = w.start(&w.watched(FACTORY, &host));
    until("the queue", || w.page(FACTORY).1).await;
    until("the cursor to move", || w.cursor(FACTORY) != MARKER).await;
    drop(running);
    let seen = read.seen();
    let routes = |s: &ReadSeen| s.path.split('?').next().unwrap().to_owned();
    let routes: BTreeSet<String> = seen.iter().map(routes).collect();
    let want = [STATUS, EVENTS, DECISIONS].map(str::to_owned);
    assert_eq!(routes, want.into());
    let own = crate::reads::key(Reader::Watch);
    assert!(seen.iter().all(|s| s.key == own), "another key was sent");

    std::fs::remove_file(host.key_file(Reader::Watch)).unwrap();
    let connections = read.connections();
    let f = w.watched(FACTORY, &host);
    let why = workshop_sync::queue_pass(&*w.app, &w.store, &f).await;
    let why = why.unwrap_err();
    let next = "cannot be read. Next, on the host: sudo industry read keys acme-web";
    assert!(
        why.contains("the key for the factory's reads") && why.ends_with(next),
        "{why}"
    );
    assert_eq!(read.connections(), connections);
}

/// A factory that takes the request and says nothing costs one read's bound.
/// Meanwhile another is read, and the page of the first says nothing of it that
/// was not read.
#[tokio::test]
async fn a_silent_factory_holds_up_no_other() {
    let w = Workshop::new(&[FACTORY, OTHER]);
    let (silent, good) = (Host::over_mcp(FACTORY), Host::over_mcp(OTHER));
    let nobody = FakeRead::start(ReadScript {
        silent: true,
        ..Default::default()
    });
    let read = FakeRead::start(interface());
    silent.goes_over_https(&nobody);
    good.goes_over_https(&read);
    let began = Instant::now();
    let _silent = w.start(&w.watched(FACTORY, &silent));
    until("both reads to begin", || nobody.seen().len() == 2).await;
    let _good = w.start(&w.watched(OTHER, &good));
    until("the other's queue", || w.page(OTHER).1).await;
    until("the other's events", || w.cursor(OTHER) != MARKER).await;
    assert!(began.elapsed() < Duration::from_secs(10), "it waited");
    assert_eq!(w.page(FACTORY), (None, false), "still under way");

    let bound = Duration::from_secs(25);
    while w.page(FACTORY).0.is_none() && began.elapsed() < bound {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let said = w.page(FACTORY).0.expect("it ends at one read's bound");
    assert!(said.ends_with("took too long"), "{said}");
    // The decisions are not asked of a factory whose status did not come.
    assert_eq!(nobody.seen().len(), 2, "{:?}", nobody.seen());
    assert_eq!(w.page(OTHER), (None, true));
    assert!(w.mcp.seen().is_empty());
}
