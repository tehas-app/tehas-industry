//! What the passes' tests share: [`Hubbed`], a `Hub` with a real board and
//! store and nothing of the App's pages, so a pass runs without a route;
//! and [`work_item`], a ticket as the board reads it for its page, from
//! tehas's fake World.

use std::sync::Arc;

use queue::View;
use tokio::sync::broadcast;
use wire::status::View as Status;
use workshop_sessions::session::Sink;
use workshop_sync::achievements::Lines;
use workshop_sync::board::{Board, Change, Usage};
use workshop_sync::milestones;
use workshop_sync::store::Store;
use workshop_sync::ticket_chat::Fut;
use workshop_sync::watch::Hub;

/// The App as a pass's test needs it: its notes and syncs are the board's
/// and the store's, as the App's are. What is the App's own is kept
/// plainly: the status as read (the App also notes its alerts) and the usage
/// answer (the App also keeps the panel's colours). The tests of what the
/// App adds run on the App, in the workshop.
pub struct Hubbed {
    store: Arc<Store>,
    board: Board,
}

impl Hubbed {
    /// A hub of `tabs`, each with its session's sink, keeping its lines in
    /// `store` and telling `notify` of each.
    pub fn new(
        store: Arc<Store>,
        notify: broadcast::Sender<(String, i64)>,
        tabs: Vec<(String, Arc<dyn Sink>)>,
    ) -> Arc<Hubbed> {
        Arc::new(Hubbed {
            store,
            board: Board::new(notify, tabs, Default::default()),
        })
    }
}

impl Hub for Hubbed {
    fn board(&self) -> &Board {
        &self.board
    }

    fn note(&self, factory: &str, text: &str) {
        self.board.note(&self.store, factory, text);
    }

    fn synced<'a>(&'a self, factory: &'a str, view: View, next: Vec<u64>) -> Fut<'a, ()> {
        Box::pin(self.board.synced(&self.store, factory, view, next))
    }

    fn set_status(&self, status: Status) {
        *self.board.status.lock().unwrap() = Some(status);
    }

    fn set_usage(&self, answer: wire::usage::Answer, at: i64) -> Result<(), String> {
        let read = Usage::read(answer)?;
        let mut k = self.board.usage.lock().unwrap();
        k.last = Some((read, at));
        k.failed = false;
        drop(k);
        let _ = self.board.changes.send(Change::Usage);
        Ok(())
    }

    // No factory here has a milestones pass: these tests run the sync, the
    // events and the achievements reads.
    fn milestones_wanted(&self, _factory: &str) -> Option<Arc<tokio::sync::Notify>> {
        None
    }

    fn milestones_read(&self, _factory: &str, _read: Result<milestones::View, String>) {}

    fn lineup(&self, _f: &str) -> Option<milestones::Lineup> {
        None
    }

    fn refilled(&self, _f: &str, _r: milestones::Refilled) {}
}

/// The gate's history of `lines`, lines of tehas history as the gate prints
/// them, kept as a pass keeps it (`Lines::of`). A line that does not read as
/// a cycle is counted, as gate-client counts it.
pub(crate) fn history_lines(lines: Vec<serde_json::Value>, none: bool) -> Lines {
    let all = lines.len();
    let cycles: Vec<factory_api::Cycle> = lines
        .into_iter()
        .filter_map(|l| serde_json::from_value(l).ok())
        .collect();
    Lines::of(gate_client::GateHistory {
        unreadable: all - cycles.len(),
        cycles,
        none,
    })
}

/// Ticket `n` of `world` as the board reads it for the ticket page: its
/// newest notes, its approvals and closes, and the changes that close it.
pub fn work_item(world: &tehas_ports::fake::World, n: u64) -> tehas_ports::WorkItem {
    use std::num::NonZeroU32;
    use tehas_ports::{
        Actor, BoardAsk, Caller, ChangeStates, Depth, HappenedKind, Scope, Site, Window,
    };
    let last = NonZeroU32::new(100).unwrap();
    let mut ask = BoardAsk::new(Depth::Last { notes: last });
    ask.history_by_kind = vec![
        (HappenedKind::Marked, Window::Last(last)),
        (HappenedKind::Closed, Window::Last(last)),
    ];
    ask.changes = Some((ChangeStates::All, Window::Last(NonZeroU32::new(5).unwrap())));
    let site = tehas_ports::fake::FakeSite::new(world);
    let mut board = site
        .board(&Actor::Ours(Scope::Read), Caller::new("workshop-sync.test"))
        .unwrap();
    board.work_item(&world.key(n), &ask).unwrap()
}
