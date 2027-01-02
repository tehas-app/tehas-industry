//! The workshop's queue on tehas's ports (I4 slice 18), on tehas's fake
//! World: what the lead's rulings of the slice name. A label history
//! whose window holds more keeps the ticket's kept state (ruling 3); the
//! `epic` mark goes on after `prepare_one` of that mark, never a
//! preparation of the project's whole set (ruling 4, as amended); the
//! changed files of a refreshed pull request are read only for a
//! held ticket, and the requests of a sync are pinned (ruling 5); one
//! ticket that does not read fails alone, never clears the start order
//! and holds every ticket that names a path; a spent budget is one
//! failed sync with the store as it was; a failed or cut read is never an
//! empty queue; a mark written in a pass comes only from a read of that
//! pass; and one pass asks the board's open work once, at ten and at two
//! hundred open tickets.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

use mcp::FactoryTool;
use queue::ticket::Ticket;
use serde_json::{Value, json};
use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, TicketsOp, World};
use tehas_ports::{
    At, ChangeNo, Happened, Mark, OpenWork, Outcome, Refusal, Site, TicketKey, Unread, Whole,
};
use testing::fake_mcp;
use workshop_sync::Store;
use workshop_sync::open_work::{self, QueueSite, Speaker};

use crate::reads::Host;
use crate::support::{REPO, queue_item};

const APP: &str = "acme-workshop[bot]";

/// A start order the factory takes as sent.
#[derive(Default)]
struct Orders {
    asked: Mutex<Vec<String>>,
}

impl workshop_sync::Orders for Orders {
    fn api(&self) -> workshop_sync::ticket_chat::Fut<'_, factory_api::Api> {
        Box::pin(async move {
            let json = json!({"api": 1, "repo": REPO, "features": ["start-order"]}).to_string();
            factory_api::Api::parse(&json).map_err(|e| e.to_string())
        })
    }
    fn set<'a>(
        &'a self,
        issues: &'a [u64],
    ) -> workshop_sync::ticket_chat::Fut<'a, factory_api::OrderShow> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(format!("set {issues:?}"));
            factory_api::OrderShow::parse(
                &json!({"api": 1, "state": "ok", "issues": issues, "only": true,
                        "reason": "industry queue"})
                .to_string(),
            )
            .map_err(|e| e.to_string())
        })
    }
    fn clear(&self) -> workshop_sync::ticket_chat::Fut<'_, factory_api::OrderShow> {
        Box::pin(async move {
            self.asked.lock().unwrap().push("clear".to_owned());
            factory_api::OrderShow::parse(&json!({"api": 1, "state": "none"}).to_string())
                .map_err(|e| e.to_string())
        })
    }
}

fn status() -> Value {
    json!({
        "status": "pass", "stale": false, "repo": REPO, "paused": false,
        "queue": {"inLine": 1, "building": 0},
        "cycles": [],
    })
}

/// One sync of `REPO` over `site`, managed, with `refreshes` asked.
async fn sync_over(
    site: Arc<dyn Site>,
    refreshes: &BTreeSet<u64>,
) -> Result<open_work::SyncReport, String> {
    sync_ordering(site, refreshes, &Orders::default()).await
}

/// [`sync_over`], the start order sent to `orders`.
async fn sync_ordering(
    site: Arc<dyn Site>,
    refreshes: &BTreeSet<u64>,
    orders: &Orders,
) -> Result<open_work::SyncReport, String> {
    let mcp_fake =
        fake_mcp::start(fake_mcp::Script::default().tool(FactoryTool::Status.name(), status()));
    let host = Host::over_mcp("acme-web");
    let factory = host.factory(&mcp_fake.url);
    let q = QueueSite::new(site);
    let markers: BTreeSet<String> = ["acme-owner".to_owned()].into();
    open_work::sync(
        &q,
        &factory,
        REPO,
        &queue::Order {
            priority: Vec::new(),
            epics: Vec::new(),
            loose: Vec::new(),
        },
        &open_work::Rules {
            lanes: 2,
            known_running: 0,
            reserved: &BTreeSet::new(),
            markers: &markers,
            managed: Some(APP),
            orders,
            refreshes,
            milestones: settings::Milestones::None,
            stalls: &Default::default(),
            holds: &Default::default(),
        },
    )
    .await
}

fn store() -> (testing::TestDir, Store) {
    let d = testing::TestDir::new("queue-ports");
    let s = Store::open(&d.path().join("chat.db")).unwrap();
    (d, s)
}

fn ready() -> Mark {
    Mark::Act(tehas_ports::Act::Approve)
}

/// Ticket #7, approved long ago, then marked and unmarked 101 times each
/// since: both windows of the queue's history are full, and the approval
/// is older than either.
fn busy_world() -> World {
    let world = World::new();
    world.clone().ticket(7, |t| {
        t.title("Busy")
            .mark(ready())
            .event(
                Happened::Marked(ready()),
                Some("acme-owner"),
                Some(At::new(100)),
            )
            .events(202, At::new(1_000))
    });
    world
}

/// Ruling 3: a window with `more` is no failure. A fact older than it
/// reads unknown for that ticket: the ticket keeps the state kept for it,
/// with no history row, and is never closed; the sync goes on.
#[tokio::test]
async fn a_history_whose_deciding_event_is_past_the_window_keeps_the_kept_state() {
    let world = busy_world();
    let item = queue_item(&world, 7).unwrap();
    assert!(item.ticket.history.more, "the windows hold more");
    assert!(open_work::history_cut(&item));
    assert!(
        !open_work::label_events(&item)
            .iter()
            .any(|e| e.label == queue::ticket::READY),
        "the approval is past the window"
    );

    let (_d, store) = store();
    // What an earlier sync kept: queued, its newest event long before the
    // window read now.
    store
        .set_ticket("acme", 7, &Ticket::Queued, Some(50), &[], 40)
        .unwrap();
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let report = sync_over(site, &BTreeSet::new())
        .await
        .expect("the sync goes on");
    assert!(report.unread.is_empty(), "{:?}", report.unread);
    let read = report.tickets.iter().find(|r| r.issue == 7).unwrap();
    assert!(!read.cut.is_empty());
    let unknown =
        workshop_sync::record(&store, "acme", &report.tickets, &BTreeSet::new(), 2_000).unwrap();
    assert_eq!(unknown, [7]);
    let (state, rows) = store.ticket("acme", 7).unwrap().unwrap();
    assert_eq!(state, Ticket::Queued, "the kept state stands");
    assert!(rows.is_empty(), "no transition is written: {rows:?}");
    // Said once: the next sync's line is the same, so the log says nothing
    // more of it.
    let unsure = workshop_sync::unsure(&report.unread, &unknown);
    let mut said = Default::default();
    assert_eq!(
        workshop_sync::unsure_lines("acme", &mut said, &unsure).len(),
        1
    );
    assert!(workshop_sync::unsure_lines("acme", &mut said, &unsure).is_empty());
}

/// Ruling 3: with what was kept inside the window, the events since are
/// all read, and the history is written as before.
#[test]
fn a_full_window_that_holds_every_event_since_the_last_sync_is_read() {
    let world = busy_world();
    let item = queue_item(&world, 7).unwrap();
    let view = queue::View::default();
    let reads = open_work::ticket_reads(std::slice::from_ref(&item), &view);
    // The newest of the full windows' oldest events: each window is
    // taken alone.
    let from = reads[0].cut.iter().copied().max().unwrap();
    assert_eq!(reads[0].cut.len(), 2, "both windows are full");
    assert!(reads[0].unknown_since(None), "nothing kept: unknown");
    assert!(reads[0].unknown_since(Some(from - 1)));
    assert!(!reads[0].unknown_since(Some(from)));
}

/// Ruling 3, each window alone: the marks put on fill their window with
/// events newer than what was kept, while the marks taken off reach back
/// further. The window taken off says nothing of the marks put on that the
/// full window lost, so the ticket reads unknown until what was kept is
/// inside the newest of the full windows' reach.
#[test]
fn a_full_window_newer_than_what_was_kept_is_unknown_whatever_the_other_reaches() {
    let world = World::new();
    world.clone().ticket(8, |t| {
        let mut t = t.title("Lopsided").mark(ready());
        // Taken off: 101 events from 100 on, its window reaching back to
        // 101.
        for i in 0..101 {
            t = t.event(
                Happened::Unmarked(ready()),
                Some("acme-owner"),
                Some(At::new(100 + i)),
            );
        }
        // Put on: 101 events from 1_000 on, its window reaching back to
        // 1_001 only.
        for i in 0..101 {
            t = t.event(
                Happened::Marked(ready()),
                Some("acme-owner"),
                Some(At::new(1_000 + i)),
            );
        }
        t
    });
    let item = queue_item(&world, 8).unwrap();
    let reads = open_work::ticket_reads(std::slice::from_ref(&item), &queue::View::default());
    let read = &reads[0];
    let mut cut = read.cut.clone();
    cut.sort_unstable();
    assert_eq!(cut, [101, 1_001], "each full window's oldest event");
    assert!(
        read.events.iter().any(|e| e.at < 500),
        "the window taken off reaches past what was kept"
    );
    assert!(
        read.unknown_since(Some(500)),
        "marks put on between 500 and 1_001 may be missing"
    );
    assert!(read.unknown_since(Some(1_000)));
    assert!(!read.unknown_since(Some(1_001)));
}

/// Ruling 3: never a closed ticket for a ticket that did not read. One
/// the board answers `Unread` for is left out of the view alone and keeps
/// what was kept.
#[tokio::test]
async fn a_ticket_that_does_not_read_is_never_closed() {
    let world = World::new();
    world.clone().ticket(3, |t| t.title("Fine").mark(ready()));
    world
        .clone()
        .ticket(4, |t| t.title("Too many closers").mark(ready()));
    for no in 10..16 {
        world
            .clone()
            .change(no, &format!("work-{no}"), |c| c.closes(4));
    }
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let report = sync_over(site, &BTreeSet::new()).await.unwrap();
    assert!(report.unread.contains_key(&4), "{:?}", report.unread);
    assert!(report.view.state(4).is_none());
    assert!(report.view.state(3).is_some());
    let (_d, store) = store();
    store
        .set_ticket("acme", 4, &Ticket::Queued, Some(50), &[], 40)
        .unwrap();
    let unread: BTreeSet<u64> = report.unread.keys().copied().collect();
    workshop_sync::record(&store, "acme", &report.tickets, &unread, 2_000).unwrap();
    let (state, _) = store.ticket("acme", 4).unwrap().unwrap();
    assert_eq!(state, Ticket::Queued, "not closed");
}

/// A world where #4, ready, has six open pull requests closing it, so it
/// does not read (`Unread(Cut)`): the read cannot say what it changes.
fn unread_four(world: &World) {
    world.clone().ticket(4, |t| {
        t.title("Too many closers")
            .text("Changes `src/a.rs`.")
            .mark(ready())
    });
    for no in 10..16 {
        world
            .clone()
            .change(no, &format!("work-{no}"), |c| c.closes(4));
    }
}

/// While a ticket does not read, the start order is never cleared: the
/// ranking goes with `--only`, empty here, so the factory does not start
/// #4, which the queue might hold, by its labels.
#[tokio::test]
async fn the_start_order_is_never_cleared_while_a_ticket_does_not_read() {
    let world = World::new();
    unread_four(&world);
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let orders = Orders::default();
    let report = sync_ordering(site, &BTreeSet::new(), &orders)
        .await
        .unwrap();
    assert!(report.unread.contains_key(&4), "{:?}", report.unread);
    assert!(report.ranked.is_empty() && report.held.is_empty());
    assert_eq!(*orders.asked.lock().unwrap(), ["set []"]);
}

/// While a ticket does not read, each ticket that names a path is held:
/// the one that did not read may change the same file, or have a refresh
/// running on it. One that names no path still starts.
#[tokio::test]
async fn a_ticket_that_does_not_read_holds_every_ticket_that_names_a_path() {
    let world = World::new();
    unread_four(&world);
    world.clone().ticket(6, |t| {
        t.title("Same file")
            .text("Changes `src/a.rs`.")
            .mark(ready())
    });
    world
        .clone()
        .ticket(7, |t| t.title("No path").mark(ready()));
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let orders = Orders::default();
    let report = sync_ordering(site, &BTreeSet::new(), &orders)
        .await
        .unwrap();
    assert!(report.unread.contains_key(&4), "{:?}", report.unread);
    assert_eq!(report.ranked, [7]);
    let held = &report.held[&6];
    assert_eq!((held.with, held.unread), (4, true), "{held:?}");
    assert_eq!(
        open_work::overlap_says(held),
        "it changes src/a.rs, and #4 did not read: the queue cannot say whether #4 changes them too or has work running on them"
    );
    assert_eq!(*orders.asked.lock().unwrap(), ["set [7]"]);
}

/// The `epic` mark on the sync's path makes sure of that one mark alone
/// (`prepare_one`, the lead's ruling 4 of slice 18 as amended): the World
/// never sees a preparation of the project's whole set, and a mark already
/// right sends nothing but the mark.
#[tokio::test]
async fn the_sync_never_prepares_the_whole_set() {
    let world = World::new();
    world
        .clone()
        .ticket(40, |t| t.title("Epic: search").text("- #41"));
    world.clone().ticket(41, |t| t.title("Index").mark(ready()));
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let report = sync_over(site, &BTreeSet::new()).await.unwrap();
    assert_eq!(report.labelled, [40], "{:?}", report.unlabelled);
    let wrote: Vec<_> = world.wrote().into_iter().map(|w| w.what).collect();
    assert!(
        !wrote.contains(&tehas_ports::Write::Prepare),
        "the whole set is never prepared: {wrote:?}"
    );
    assert_eq!(
        wrote,
        [tehas_ports::Write::Mark {
            ticket: world.key(40),
            mark: Mark::Epic,
        }]
    );
}

/// Ruling 4: the `epic` mark goes on with that one mark made sure of
/// (`prepare_one`, Decided 127), never the project's whole set. A mark that
/// cannot be made sure of still goes on, and the whole set is never asked.
#[tokio::test]
async fn a_mark_that_cannot_be_prepared_still_goes_on() {
    let world = World::new();
    world
        .clone()
        .ticket(40, |t| t.title("Epic: search").text("- #41"));
    world.clone().ticket(41, |t| t.title("Index").mark(ready()));
    let faulty = Arc::new(
        Faulty::new(FakeSite::new(&world))
            .on(
                Op::Tickets(TicketsOp::PrepareOne),
                Fault::Refused(Refusal::Invalid),
            )
            .on(
                Op::Tickets(TicketsOp::Prepare),
                Fault::Refused(Refusal::Invalid),
            ),
    );
    let site: Arc<dyn Site> = faulty.clone();
    let report = sync_over(site, &BTreeSet::new()).await.unwrap();
    assert_eq!(report.labelled, [40], "{:?}", report.unlabelled);
    let item = queue_item(&world, 40).unwrap();
    assert!(item.ticket.digest.marks.contains(&Mark::Epic));
}

/// Ruling 5: the files of a refreshed pull request are read for the held
/// ticket's change alone, and a sync's requests are pinned: the list of
/// open work, its items, and with a refresh asked one read of the change's
/// files more.
#[tokio::test]
async fn a_sync_reads_files_only_for_a_held_tickets_change() {
    let world = World::new();
    world
        .clone()
        .ticket(5, |t| t.title("Under review").text("Changes `src/a.rs`."));
    world.clone().ticket(6, |t| {
        t.title("Next").text("Changes `src/a.rs`.").mark(ready())
    });
    world
        .clone()
        .change(20, "work-5", |c| c.closes(5).file("src/a.rs", 1, 1));

    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let before = world.sent();
    let plain = sync_over(Arc::clone(&site), &BTreeSet::new())
        .await
        .unwrap();
    let plain_sent = world.sent() - before;
    assert!(plain.files_unread.is_none());

    let before = world.sent();
    let held = sync_over(site, &BTreeSet::from([20])).await.unwrap();
    let held_sent = world.sent() - before;
    assert!(held.files_unread.is_none(), "{:?}", held.files_unread);
    assert!(held.held.contains_key(&6), "{:?}", held.held);
    assert_eq!(
        (plain_sent, held_sent - plain_sent),
        (PLAIN_SENT, FILES_SENT),
        "the requests of a sync"
    );
}

/// #1736, failing closed: a site that will not list a change's files
/// (`Refused(Unsupported)`) leaves that change changing every path, so the
/// ticket that names one is held, and the files' read never fails. Read, the
/// same change holds nothing.
#[tokio::test]
async fn a_refused_files_read_holds_as_if_the_change_changes_every_path() {
    let world = World::new();
    world
        .clone()
        .ticket(5, |t| t.title("Under review").text("Nothing named."));
    world.clone().ticket(6, |t| {
        t.title("Next").text("Changes `src/a.rs`.").mark(ready())
    });
    world
        .clone()
        .change(20, "work-5", |c| c.closes(5).file("src/b.rs", 1, 1));
    let over = |refused: bool| {
        let faulty = Faulty::new(FakeSite::new(&world));
        let faulty = match refused {
            true => faulty.on(
                Op::CodeHost(tehas_ports::fake::CodeHostOp::ChangedFiles),
                Fault::Refused(Refusal::Unsupported),
            ),
            false => faulty,
        };
        let site: Arc<dyn Site> = Arc::new(faulty);
        site
    };

    let read = sync_over(over(false), &BTreeSet::from([20])).await.unwrap();
    assert!(read.files_unread.is_none(), "{:?}", read.files_unread);
    assert!(read.held.is_empty(), "{:?}", read.held);
    assert!(read.ranked.contains(&6), "{:?}", read.ranked);

    let refused = sync_over(over(true), &BTreeSet::from([20])).await.unwrap();
    assert!(refused.files_unread.is_none(), "{:?}", refused.files_unread);
    assert_eq!(refused.held[&6].with, 5, "{:?}", refused.held);
}

/// The files of each refreshed change are read by themselves, over a site
/// that holds the board's ask of changes by their numbers and sends nothing
/// (tehas-app/tehas-industry#3113). Two that read hold the tickets that meet
/// them and no other. One past the bound, or one whose files do not read,
/// counts as changing every path, alone: the two that read still say what
/// they change.
#[tokio::test]
async fn each_refreshed_changes_files_hold_by_themselves() {
    let world = World::new();
    for (n, path) in [(11, "src/a.rs"), (12, "src/b.rs"), (13, "src/c.rs")] {
        world.clone().ticket(n, |t| {
            t.title("Next")
                .text(&format!("Changes `{path}`."))
                .mark(ready())
        });
    }
    for n in 5..=9 {
        world
            .clone()
            .ticket(n, |t| t.title("Under review").text("Nothing named."));
    }
    let change = |n: u64, files: &[String]| {
        world.clone().change(15 + n, &format!("work-{n}"), |c| {
            files.iter().fold(c.closes(n), |c, f| c.file(f, 1, 1))
        });
    };
    change(5, &["src/a.rs".to_owned()]);
    change(6, &["src/b.rs".to_owned()]);
    let past: Vec<String> = (0..=open_work::FILES_MAX)
        .map(|n| format!("gen/{n}.rs"))
        .collect();
    change(7, &past);
    change(8, &["docs/x.md".to_owned()]);
    change(9, &["docs/y.md".to_owned()]);
    let unread = |no: u64| tehas_ports::Item::Change(ChangeNo::new(no).unwrap());
    let files = Op::CodeHost(tehas_ports::fake::CodeHostOp::ChangedFiles);
    let site: Arc<dyn Site> = Arc::new(
        Faulty::new(FakeSite::new(&world))
            .on(
                Op::Board(tehas_ports::fake::BoardOp::OpenChanges),
                Fault::Refused(Refusal::Unsupported),
            )
            .on(files, Fault::Refused(Refusal::Unsupported))
            .only(unread(23))
            .on(files, Fault::Malformed)
            .only(unread(24)),
    );

    // Each held ticket, with the one it would meet and that one's change.
    let two = [(11, 5, Some(20)), (12, 6, Some(21))];
    for (third, says) in [
        (None, None),
        (Some(22), Some((13, 7, Some(22)))),
        (Some(23), Some((13, 8, Some(23)))),
        (Some(24), Some((13, 9, Some(24)))),
    ] {
        let asked: BTreeSet<u64> = [20, 21].into_iter().chain(third).collect();
        let report = sync_over(Arc::clone(&site), &asked).await.unwrap();
        assert_eq!(report.files_unread, None, "{third:?}");
        let held: Vec<_> = report
            .held
            .iter()
            .map(|(n, o)| (*n, o.with, o.refresh))
            .collect();
        let want: Vec<_> = two.into_iter().chain(says).collect();
        assert_eq!(held, want, "{third:?}");
        assert_eq!(report.ranked.contains(&13), says.is_none(), "{third:?}");
    }
}

/// What a sync of two open tickets sends on tehas's fake World, whose board
/// is the join over its ports (each ticket's read, its kinds' windows,
/// notes and changes apart): pinned so a change to what a sync asks is
/// seen. On GitHub the list is one question a page (the adapter's
/// `open_work_is_one_question_a_page_each_item_whole`).
const PLAIN_SENT: u64 = 17;
/// What reading one refreshed change's files adds: the read of its files,
/// and nothing for a ticket no refresh holds.
const FILES_SENT: u64 = 1;

/// A spent budget fails the read whole, with no order sent and nothing
/// kept, as a failed 1.x read did; said in our words with its time.
#[tokio::test]
async fn a_spent_budget_is_one_failed_sync() {
    let world = World::new();
    world.clone().ticket(3, |t| t.title("Fine").mark(ready()));
    let faulty = Arc::new(Faulty::new(FakeSite::new(&world)).on(
        Op::Board(tehas_ports::fake::BoardOp::OpenWork),
        Fault::Spent {
            pool: tehas_ports::Pool::Priced,
            until: At::new(4_000_000_000),
        },
    ));
    let site: Arc<dyn Site> = faulty.clone();
    let err = sync_over(site, &BTreeSet::new()).await.unwrap_err();
    assert!(queue::is_spent(&err), "{err}");
}

/// Two Worlds as one site, the way a split setup is one (`Setup::Split`):
/// the tickets from one World, the blueprints and the changes from another,
/// each realm behind a fake of its own, joined by tehas's `Join` over the
/// same numbers (`SameItem`). Each fake serves its realm alone, so a read
/// of the wrong realm is refused.
struct TwoFakes(tehas_ports::Setup);

impl TwoFakes {
    fn new(tickets: &World, code_host: &World) -> TwoFakes {
        use tehas_ports::Realm;
        TwoFakes(tehas_ports::Setup::Split(tehas_ports::Split {
            code_host: Arc::new(FakeSite::realm(code_host, Realm::CodeHost)),
            issues: Arc::new(FakeSite::realm(code_host, Realm::Issues)),
            tickets: Arc::new(FakeSite::realm(tickets, Realm::Tickets)),
            links: Arc::new(tehas_ports::SameItem),
        }))
    }
}

impl TwoFakes {
    /// The site of the ticket realm, the one whose words `mark_name`
    /// answers: it reads the names of a text and the pages too.
    fn tickets_site(&self) -> &dyn Site {
        match &self.0 {
            tehas_ports::Setup::One(site) => &**site,
            tehas_ports::Setup::Split(split) => &*split.tickets,
        }
    }
}

impl Site for TwoFakes {
    fn realms(&self) -> &[tehas_ports::Realm] {
        &[tehas_ports::Realm::CodeHost, tehas_ports::Realm::Tickets]
    }
    fn tickets(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Tickets + Send>> {
        self.0.tickets(by, caller)
    }
    fn ticket_writes(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::TicketWrites + Send>> {
        self.0.ticket_writes(by, caller)
    }
    fn blueprints(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Blueprints + Send>> {
        self.0.blueprints(by, caller)
    }
    fn blueprint_writes(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::BlueprintWrites + Send>> {
        self.0.blueprint_writes(by, caller)
    }
    fn code_host(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::CodeHost + Send>> {
        self.0.code_host(by, caller)
    }
    fn code_host_writes(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::CodeHostWrites + Send>> {
        self.0.code_host_writes(by, caller)
    }
    fn identity(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Identity + Send>> {
        self.0.identity(tehas_ports::Realm::Tickets, by, caller)
    }
    fn board(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Board + Send>> {
        self.0.board(by, caller)
    }
    fn meter(&self) -> Vec<tehas_ports::MeterRow> {
        Vec::new()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        self.0.mark_name(tehas_ports::Realm::Tickets, mark)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        Arc::new(TwoFakes(self.0.until(until)))
    }
    fn read_names(&self, text: &str) -> tehas_ports::Got<Vec<tehas_ports::Named>> {
        self.tickets_site().read_names(text)
    }
    fn read_page(
        &self,
        page: &tehas_ports::SitePage,
    ) -> tehas_ports::Got<Option<tehas_ports::WebLink>> {
        self.tickets_site().read_page(page)
    }
}

/// I4's done test (c): the queue runs with its tickets from one fake and
/// the blueprints and changes from another. The marks and the order come
/// from the tickets' World alone (its #6 is `tehas:ready`, the other
/// World's #6 is not); the change that closes #5 and its files come from
/// the code host's World alone, and with its refresh asked it holds #6,
/// whose text names the same path. Both Worlds are asked, and the sync is
/// the one a single site gives (`a_sync_reads_files_only_for_a_held_tickets_change`).
#[tokio::test]
async fn the_queue_runs_with_tickets_from_one_fake_and_changes_from_another() {
    let tickets = World::new();
    tickets
        .clone()
        .ticket(5, |t| t.title("Under review").text("Changes `src/a.rs`."));
    tickets.clone().ticket(6, |t| {
        t.title("Next").text("Changes `src/a.rs`.").mark(ready())
    });
    let code_host = World::new();
    code_host.clone().blueprint(5, |b| b);
    code_host.clone().blueprint(6, |b| b);
    code_host
        .clone()
        .change(20, "work-5", |c| c.closes(5).file("src/a.rs", 1, 1));

    let site: Arc<dyn Site> = Arc::new(TwoFakes::new(&tickets, &code_host));
    let (t0, c0) = (tickets.sent(), code_host.sent());
    let plain = sync_over(Arc::clone(&site), &BTreeSet::new())
        .await
        .unwrap();
    assert!(plain.ranked.contains(&6), "{:?}", plain.ranked);
    let held = sync_over(site, &BTreeSet::from([20])).await.unwrap();
    assert!(held.files_unread.is_none(), "{:?}", held.files_unread);
    assert_eq!(held.held[&6].with, 5, "{:?}", held.held);
    assert!(tickets.sent() > t0, "the tickets' World was asked");
    assert!(code_host.sent() > c0, "the code host's World was asked");
}

/// A ticket with more than five open closing changes does not read
/// (`Unread(Cut)`): the sync keeps it in `unread` with how, and the words a
/// person reads of it are the sync's own.
#[tokio::test]
async fn a_ticket_with_six_closers_is_unread_with_the_words_of_a_cut_read() {
    let world = World::new();
    unread_four(&world);
    world.clone().ticket(3, |t| t.title("Fine").mark(ready()));
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let report = sync_over(site, &BTreeSet::new()).await.unwrap();
    assert_eq!(
        report.unread.get(&4),
        Some(&Outcome::Unread(Unread::Cut)),
        "{:?}",
        report.unread
    );
    assert!(!report.unread.contains_key(&3), "{:?}", report.unread);
    assert!(!report.open.contains_key(&4), "no row for it either");
    assert_eq!(
        open_work::outcome_clause(&report.unread[&4], Speaker::Plain),
        "more than the read takes"
    );
}

/// A ticket whose read fails another way is unread too, with its own
/// words; one gone between the list and its read is not open at all.
#[test]
fn a_ticket_that_fails_another_way_is_unread_and_a_gone_one_is_not() {
    let mut work = OpenWork::default();
    let key = |n: u64| TicketKey::Number(NonZeroU64::new(n).unwrap());
    work.items = Whole::new(vec![
        (key(5), Err(Outcome::Forbidden)),
        (key(6), Err(Outcome::NotFound)),
        (key(7), Err(Outcome::Unread(Unread::Malformed))),
    ]);
    let (read, unread) = open_work::split_work(&work);
    assert!(read.is_empty());
    let words: Vec<(u64, String)> = unread
        .iter()
        .map(|(n, o)| (*n, open_work::outcome_clause(o, Speaker::Plain)))
        .collect();
    assert_eq!(
        words,
        [
            (5, "the code host does not allow it".to_owned()),
            (7, "the code host's answer could not be read".to_owned()),
        ]
    );
}

/// Every way a read can fail, each variant once.
fn every_outcome() -> Vec<Outcome> {
    use tehas_ports::{Lost, Passing, Pool, Sent};
    let mut every = vec![
        Outcome::NotFound,
        Outcome::Forbidden,
        Outcome::SignedOut,
        Outcome::Spent {
            pool: Pool::Calls,
            until: At::new(1_764_000_000),
        },
    ];
    for why in [
        Passing::Timeout,
        Passing::Unreachable,
        Passing::Server,
        Passing::Broken,
    ] {
        for sent in [Sent::No, Sent::Maybe] {
            every.push(Outcome::Unavailable { why, sent });
        }
    }
    for lost in [Lost::Changed, Lost::Gone, Lost::HeadMoved, Lost::Elsewhere] {
        every.push(Outcome::Conflict(lost));
    }
    for r in [
        Refusal::Invalid,
        Refusal::Cycle,
        Refusal::NotMergeable,
        Refusal::Exists,
        Refusal::Unsupported,
        Refusal::ReadOnly,
        Refusal::Unknown,
    ] {
        every.push(Outcome::Refused(r));
    }
    for u in [
        Unread::Cut,
        Unread::Inconsistent,
        Unread::TooLarge,
        Unread::Malformed,
        Unread::Unknown,
    ] {
        every.push(Outcome::Unread(u));
    }
    every
}

/// The words a person reads of a ticket left out (`open_work::outcome_clause`
/// with `Speaker::Plain`, Obeya's `left_out[].why`) are plain: for every way
/// a read can fail, no path, no link, nothing a token could hide in, and
/// never the code host's product, since Obeya's words are the tracker's
/// whatever it is.
#[test]
fn the_words_of_a_failed_read_carry_no_token_path_or_link() {
    for o in &every_outcome() {
        let words = open_work::outcome_clause(o, Speaker::Plain);
        assert!(!words.to_lowercase().contains("github"), "{o:?}: {words}");
        assert!(!words.is_empty(), "{o:?}");
        assert!(
            !words.contains('/') && !words.contains('\\'),
            "{o:?}: {words}"
        );
        assert!(!words.to_lowercase().contains("http"), "{o:?}: {words}");
        assert!(
            !words.contains('`') && !words.contains('{'),
            "{o:?}: {words}"
        );
        for prefix in ["ghp_", "ghs_", "gho_", "ghu_", "github_pat_", "Bearer"] {
            assert!(!words.contains(prefix), "{o:?}: {words}");
        }
        let longest = words
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .map(str::len)
            .max()
            .unwrap_or(0);
        assert!(longest < 20, "nothing token-like: {o:?}: {words}");
    }
}

/// Industry's own pages, logs and debug output (`Speaker::Operator`) say
/// these words, each variant's pinned: a signed-out read names the
/// adapter's app, and every other variant says what it said before
/// `Speaker` was.
#[test]
fn the_operator_words_of_a_failed_read_are_pinned() {
    let said: Vec<String> = every_outcome()
        .iter()
        .map(|o| open_work::outcome_clause(o, Speaker::Operator))
        .collect();
    let mut want = vec![
        "GitHub has no such project",
        "GitHub does not allow it",
        "GitHub no longer takes the adapter's app's token",
        "GitHub's rate limit for this app is spent until 16:00 UTC",
    ];
    want.extend(["GitHub could not be reached"; 8]);
    want.extend(["it changed meanwhile"; 4]);
    want.extend(["GitHub refused it"; 4]);
    want.extend(["the adapter does not do it, and GitHub was not asked"; 2]);
    want.push("GitHub refused it");
    want.push("more than the read takes");
    want.extend(["GitHub's answer could not be read"; 4]);
    assert_eq!(said, want);
}

/// A failed or cut read of the open tickets is never an empty queue: the
/// pass ends with its reason, sends no order, and writes no mark, as if
/// the sync had not run at all. An empty view would read as "nothing
/// waits, nothing starts", and a clear of the order would let the factory
/// start what the queue never saw.
#[tokio::test]
async fn a_failed_or_cut_read_is_never_an_empty_queue() {
    for (fault, why) in [
        (Fault::Cut, "more than the read takes"),
        (Fault::Unreachable, "GitHub could not be reached"),
        (Fault::Malformed, "GitHub's answer could not be read"),
    ] {
        let world = World::new();
        world.clone().ticket(3, |t| t.title("Fine").mark(ready()));
        let orders = Orders::default();
        let site: Arc<dyn Site> = Arc::new(
            Faulty::new(FakeSite::new(&world))
                .on(Op::Board(tehas_ports::fake::BoardOp::OpenWork), fault),
        );
        let err = sync_ordering(site, &BTreeSet::new(), &orders)
            .await
            .expect_err("the pass ends with its reason, not an empty queue");
        assert_eq!(err, format!("the open tickets' read: {why}"));
        assert!(orders.asked.lock().unwrap().is_empty(), "no order is sent");
        assert!(world.wrote().is_empty(), "no mark is written");
    }
}

/// Nothing is kept between passes, so no mark is written from a read of
/// the pass before: a mark written in a pass comes only from a read made
/// in that same pass. The first pass reads two epics and its marks are
/// refused; both titles then lose their marker and a third epic appears.
/// The next pass marks only the ticket its own read calls an epic: the two
/// the earlier pass had read as needing the mark stay unmarked for good.
#[tokio::test]
async fn a_mark_written_in_a_pass_comes_only_from_a_read_of_that_pass() {
    let world = World::new();
    world
        .clone()
        .ticket(40, |t| t.title("Epic: search").text("- #41"));
    world
        .clone()
        .ticket(50, |t| t.title("Epic: extra").text("- #41"));
    world.clone().ticket(41, |t| t.title("Index").mark(ready()));

    // The pass reads both epics as needing the mark, and the write is
    // refused: nothing goes on, and the read of this pass is the only one.
    let refused: Arc<dyn Site> = Arc::new(Faulty::new(FakeSite::new(&world)).on(
        Op::Tickets(TicketsOp::Mark),
        Fault::Refused(Refusal::ReadOnly),
    ));
    let report = sync_over(refused, &BTreeSet::new()).await.unwrap();
    assert!(report.labelled.is_empty(), "{:?}", report.labelled);
    assert_eq!(report.unlabelled.len(), 2, "{:?}", report.unlabelled);

    // Both lose their markers, and a new epic appears. What the next pass
    // marks can only come from what it reads now.
    world.clone().ticket(40, |t| t.title("Search"));
    world.clone().ticket(50, |t| t.title("Extra"));
    world
        .clone()
        .ticket(60, |t| t.title("Epic: more").text("- #41"));
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let report = sync_over(site, &BTreeSet::new()).await.unwrap();
    assert_eq!(report.labelled, [60], "{:?}", report.unlabelled);
    let marked: Vec<_> = world
        .wrote()
        .into_iter()
        .filter(|w| matches!(w.what, tehas_ports::Write::Mark { .. }))
        .map(|w| w.what)
        .collect();
    assert_eq!(
        marked,
        [tehas_ports::Write::Mark {
            ticket: world.key(60),
            mark: Mark::Epic,
        }],
        "no mark comes from the read of the pass before"
    );
}

/// The open tickets of a factory, `n` of them, ready and naming no path:
/// nothing to hold, nothing to mark, the whole ranking sent.
fn line(n: u64) -> World {
    let world = World::new();
    for i in 1..=n {
        world
            .clone()
            .ticket(i, |t| t.title(&format!("Ticket {i}")).mark(ready()));
    }
    world
}

/// One pass asks the board's open work once, over the fake, for a queue
/// of ten items and for one of two hundred: pinned so a pass that starts
/// asking the list again, once per ticket or twice over, is seen on the
/// pull request. A sync asks its list once and reads each ticket from
/// it, never a second time from a read of the pass before. What a pass
/// costs on GitHub is the queue document's pages, not the fake's counts
/// inside one ticket's read: the page holds twenty-five open issues
/// whole, so ten tickets ride one request and two hundred ride eight.
#[tokio::test]
async fn one_pass_asks_the_board_open_work_once_at_ten_and_two_hundred() {
    for n in [10u64, 200u64] {
        let world = line(n);
        let faulty = Arc::new(Faulty::new(FakeSite::new(&world)));
        let site: Arc<dyn Site> = faulty.clone();
        let report = sync_over(site, &BTreeSet::new()).await.unwrap();
        let asked = faulty.calls(Op::Board(tehas_ports::fake::BoardOp::OpenWork));
        assert_eq!(
            asked, 1,
            "the board open work asks of a pass over {n} tickets"
        );
        assert_eq!(report.ranked.len(), n as usize, "{n} rank");
        assert!(report.labelled.is_empty(), "nothing to mark");
    }
}
