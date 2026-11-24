//! The workshop's queue on tehas's ports (I4 slice 18), on tehas's fake
//! World: what the lead's rulings of the slice name. A label history
//! whose window holds more keeps the ticket's kept state (ruling 3); the
//! `epic` mark goes on with no preparation of the project's marks (ruling
//! 4); the changed files of a refreshed pull request are read only for a
//! held ticket, and the requests of a sync are pinned (ruling 5); one
//! ticket that does not read fails alone, and a spent budget is one
//! failed sync with the store as it was.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use mcp::FactoryTool;
use queue::ticket::Ticket;
use serde_json::{Value, json};
use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, TicketsOp, World};
use tehas_ports::{At, Happened, Mark, Refusal, Site};
use testing::fake_mcp;
use workshop_sync::github::{self, QueueSite};
use workshop_sync::store::Store;
use workshop_sync::tickets;

use crate::support::{REPO, queue_item};

const APP: &str = "acme-workshop[bot]";

/// A start order the factory takes as sent.
#[derive(Default)]
struct Orders {
    asked: Mutex<Vec<String>>,
}

impl workshop_sync::ports::Orders for Orders {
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
) -> Result<github::SyncReport, String> {
    let mcp_fake =
        fake_mcp::start(fake_mcp::Script::default().tool(FactoryTool::Status.name(), status()));
    let mcp = mcp::Client::new(&mcp_fake.url, fake_mcp::KEY.into()).unwrap();
    let orders = Orders::default();
    let q = QueueSite { site, kept: None };
    let markers: BTreeSet<String> = ["acme-owner".to_owned()].into();
    github::sync(
        &q,
        &mcp,
        REPO,
        &queue::Order {
            priority: Vec::new(),
            epics: Vec::new(),
            loose: Vec::new(),
        },
        &github::Rules {
            lanes: 2,
            reserved: &BTreeSet::new(),
            markers: &markers,
            managed: Some(APP),
            orders: &orders,
            refreshes,
            milestones: settings::Milestones::None,
            stalls: &Default::default(),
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
    github_client::legacy::mark_of(queue::ticket::label::READY)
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
    assert!(github::history_cut(&item));
    assert!(
        !github::label_events(&item)
            .iter()
            .any(|e| e.label == queue::ticket::label::READY),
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
    assert!(read.cut);
    let unknown = tickets::record(
        &store,
        "acme",
        &report.tickets,
        &BTreeSet::new(),
        APP,
        2_000,
    )
    .unwrap();
    assert_eq!(unknown, [7]);
    let (state, rows) = store.ticket("acme", 7).unwrap().unwrap();
    assert_eq!(state, Ticket::Queued, "the kept state stands");
    assert!(rows.is_empty(), "no transition is written: {rows:?}");
    // Said once: the next sync's line is the same, so the log says nothing
    // more of it.
    let unsure = tickets::unsure(&report.unread, &unknown);
    let mut said = Default::default();
    assert_eq!(
        workshop_sync::watch::unsure_lines("acme", &mut said, &unsure).len(),
        1
    );
    assert!(workshop_sync::watch::unsure_lines("acme", &mut said, &unsure).is_empty());
}

/// Ruling 3: with what was kept inside the window, the events since are
/// all read, and the history is written as before.
#[test]
fn a_full_window_that_holds_every_event_since_the_last_sync_is_read() {
    let world = busy_world();
    let item = queue_item(&world, 7).unwrap();
    let view = queue::View::default();
    let reads = github::ticket_reads(std::slice::from_ref(&item), &view);
    let oldest = reads[0].events.iter().map(|e| e.at).min().unwrap();
    assert!(reads[0].cut);
    assert!(reads[0].unknown_since(None), "nothing kept: unknown");
    assert!(reads[0].unknown_since(Some(oldest - 1)));
    assert!(!reads[0].unknown_since(Some(oldest)));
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
    tickets::record(&store, "acme", &report.tickets, &unread, APP, 2_000).unwrap();
    let (state, _) = store.ticket("acme", 4).unwrap().unwrap();
    assert_eq!(state, Ticket::Queued, "not closed");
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

/// What a sync of two open tickets sends on tehas's fake World, whose board
/// is the join over its ports (each ticket's read, its kinds' windows,
/// notes and changes apart): pinned so a change to what a sync asks is
/// seen. On GitHub the list is one question a page (the adapter's
/// `open_work_is_one_question_a_page_each_item_whole`).
const PLAIN_SENT: u64 = 17;
/// What reading one refreshed change's files adds: the change's read and
/// its files, and nothing for a ticket no refresh holds.
const FILES_SENT: u64 = 2;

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
    assert!(github_client::limit::is_spent(&err), "{err}");
}
