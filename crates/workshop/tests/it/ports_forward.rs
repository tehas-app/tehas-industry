//! The forwarding half of the sites and boards these tests wrap (IND-B65
//! rank 2): one [`PassSite`] and one [`PassBoard`], each answering every
//! method of its port as the site or board under it does, with a hook
//! slot for each method a wrapper answers differently. A wrapper keeps its
//! state, hands the pass the hooks it needs, and writes only what it
//! changes; what it hooks nothing for stays the inner one's, written once
//! here rather than once per wrapper.
//!
//! The sites tell the host's truth: three reads are refused to a person,
//! whole, as the real host refuses them ([`PersonBoard`] and
//! [`PersonTickets`]). Everything else a person asks is the inner
//! handle's, and the App's handles answer all of it.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use tehas_ports::{
    AccountId, Actor, At, Blocker, BlueprintWrites, Blueprints, Board, BoardAsk, Bound, Caller,
    ChangeAsk, ChangeItem, Cite, Cites, ClosedTicket, CodeHost, CodeHostWrites, Comment, CommentId,
    Cursor, Depth, Edit, Filed, Filter, Got, HappenedKind, Identity, Item, Kind, Mark, MarkHeld,
    Marker, MarkerKey, MarkerKind, MeterRow, Named, OpenWork, Outcome, Part, Realm, Report,
    Reports, Site, SitePage,
    Target, TargetId, Ticket, TicketDelta, TicketDigest, TicketEvent, TicketKey, TicketWrites,
    Tickets, Took, WebLink, Whole, Window, WithCloser, Within, WorkItem,
};

/// A hook for one of the handle methods: it gets the inner site to make
/// its handles from, and the call's own arguments.
type WritesHook =
    Arc<dyn Fn(&dyn Site, &Actor, Caller) -> Got<Box<dyn TicketWrites + Send>> + Send + Sync>;
type TicketsHook =
    Arc<dyn Fn(&dyn Site, &Actor, Caller) -> Got<Box<dyn Tickets + Send>> + Send + Sync>;
type CodeHostHook =
    Arc<dyn Fn(&dyn Site, &Actor, Caller) -> Got<Box<dyn CodeHost + Send>> + Send + Sync>;
type CodeHostWritesHook =
    Arc<dyn Fn(&dyn Site, &Actor, Caller) -> Got<Box<dyn CodeHostWrites + Send>> + Send + Sync>;
type IdentityHook =
    Arc<dyn Fn(&dyn Site, &Actor, Caller) -> Got<Box<dyn Identity + Send>> + Send + Sync>;
type BoardHook = Arc<dyn Fn(&dyn Site, &Actor, Caller) -> Got<Box<dyn Board + Send>> + Send + Sync>;
type MarkNameHook = Arc<dyn Fn(&dyn Site, &Mark) -> String + Send + Sync>;
type UntilHook = Arc<dyn Fn(&PassSite, At) -> Arc<dyn Site> + Send + Sync>;
/// The read of one ticket, with the inner board to read through.
type WorkHook =
    Box<dyn FnMut(&mut (dyn Board + Send), &TicketKey, &BoardAsk) -> Got<WorkItem> + Send>;

/// What a [`PassSite`] may answer differently from its inner site: a
/// method's hook gets that inner site and the call's own arguments. The
/// `until` hook gets the [`PassSite`] itself instead of the inner site.
/// None, and the method is the inner site's.
#[derive(Clone, Default)]
pub(crate) struct Hooks {
    pub(crate) tickets: Option<TicketsHook>,
    pub(crate) ticket_writes: Option<WritesHook>,
    pub(crate) code_host: Option<CodeHostHook>,
    pub(crate) code_host_writes: Option<CodeHostWritesHook>,
    pub(crate) identity: Option<IdentityHook>,
    pub(crate) board: Option<BoardHook>,
    pub(crate) mark_name: Option<MarkNameHook>,
    pub(crate) until: Option<UntilHook>,
}

/// A site answering every method as the site under it does, except where
/// a [`Hooks`] slot says otherwise. The wrappers of these tests are sites
/// over a World's site that change a few answers; their forwarding was
/// near-copies of this.
#[derive(Clone)]
pub(crate) struct PassSite {
    inner: Arc<dyn Site>,
    hooks: Hooks,
}

impl PassSite {
    /// Over `inner`, with `hooks`: every method `inner` answers unless a
    /// slot says otherwise.
    pub(crate) fn with(inner: Arc<dyn Site>, hooks: Hooks) -> PassSite {
        PassSite { inner, hooks }
    }

    /// The site under this one: a hook makes its handles from it, and an
    /// `until` hook takes its view with a deadline.
    pub(crate) fn inner(&self) -> &dyn Site {
        &*self.inner
    }

    /// The same hooks over another site: the re-wrapping a wrapper's
    /// `until` did by hand.
    pub(crate) fn rebase(&self, inner: Arc<dyn Site>) -> PassSite {
        PassSite {
            inner,
            hooks: self.hooks.clone(),
        }
    }
}

impl Site for PassSite {
    fn realms(&self) -> &[Realm] {
        self.inner.realms()
    }
    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        let got = match &self.hooks.tickets {
            Some(h) => h(self.inner(), by, caller),
            None => self.inner.tickets(by, caller),
        };
        as_person(by, got, |t| Box::new(PersonTickets { inner: t }))
    }
    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        match &self.hooks.ticket_writes {
            Some(f) => f(&*self.inner, by, caller),
            None => self.inner.ticket_writes(by, caller),
        }
    }
    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.inner.blueprints(by, caller)
    }
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.inner.blueprint_writes(by, caller)
    }
    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        match &self.hooks.code_host {
            Some(f) => f(&*self.inner, by, caller),
            None => self.inner.code_host(by, caller),
        }
    }
    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        match &self.hooks.code_host_writes {
            Some(f) => f(&*self.inner, by, caller),
            None => self.inner.code_host_writes(by, caller),
        }
    }
    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        match &self.hooks.identity {
            Some(f) => f(&*self.inner, by, caller),
            None => self.inner.identity(by, caller),
        }
    }
    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        let got = match &self.hooks.board {
            Some(f) => f(&*self.inner, by, caller),
            None => self.inner.board(by, caller),
        };
        as_person(by, got, |b| Box::new(PersonBoard { inner: b }))
    }
    fn meter(&self) -> Vec<MeterRow> {
        self.inner.meter()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        match &self.hooks.mark_name {
            Some(f) => f(&*self.inner, mark),
            None => self.inner.mark_name(mark),
        }
    }
    fn marker_text(&self, marker: &Marker) -> String {
        self.inner.marker_text(marker)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        match &self.hooks.until {
            Some(f) => f(self, until),
            None => self.inner.until(until),
        }
    }
    fn read_names(&self, _text: &str) -> Got<Vec<Named>> {
        panic!("PassSite: read_names is never asked of this fake")
    }
    fn read_page(&self, _page: &SitePage) -> Got<Option<WebLink>> {
        panic!("PassSite: read_page is never asked of this fake")
    }
}

/// A board answering every method as the board under it does, except
/// `work_item`, which every wrapper of these tests answered its own way:
/// the hook gets that inner board to read through.
pub(crate) struct PassBoard {
    inner: Box<dyn Board + Send>,
    work: WorkHook,
}

impl PassBoard {
    pub(crate) fn new(
        inner: Box<dyn Board + Send>,
        work: impl FnMut(&mut (dyn Board + Send), &TicketKey, &BoardAsk) -> Got<WorkItem>
        + Send
        + 'static,
    ) -> PassBoard {
        PassBoard {
            inner,
            work: Box::new(work),
        }
    }
}

impl Reports for PassBoard {
    fn take_reports(&mut self) -> Vec<Report> {
        self.inner.take_reports()
    }
}

impl Board for PassBoard {
    fn open_work(&mut self, ask: &BoardAsk, bound: Bound) -> Got<OpenWork> {
        self.inner.open_work(ask, bound)
    }
    fn work_item(&mut self, key: &TicketKey, ask: &BoardAsk) -> Got<WorkItem> {
        (self.work)(&mut *self.inner, key, ask)
    }
    fn closed_work(
        &mut self,
        ask: &BoardAsk,
        since: At,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        self.inner.closed_work(ask, since, bound)
    }
    fn target_work(
        &mut self,
        ask: &BoardAsk,
        target: &TargetId,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        self.inner.target_work(ask, target, bound)
    }
    fn open_changes(&mut self, ask: &ChangeAsk, bound: Bound) -> Got<Whole<ChangeItem>> {
        self.inner.open_changes(ask, bound)
    }
    fn as_blockers(
        &mut self,
        numbers: &[std::num::NonZeroU64],
    ) -> Vec<(std::num::NonZeroU64, Got<Blocker>)> {
        self.inner.as_blockers(numbers)
    }
}

/// Wraps a handle for a person's call, as the host does: the refused
/// methods answer `forbidden` with nothing sent, every other method is
/// the inner handle's. The App's handles come through unwrapped.
fn as_person<T>(by: &Actor, got: Got<T>, wrap: impl FnOnce(T) -> T) -> Got<T> {
    match (by, got) {
        (Actor::Person(_), Ok(handle)) => Ok(wrap(handle)),
        (_, got) => got,
    }
}

/// A board answering as the one under it does, with the one read the
/// host refuses a person: the ticket as the board reads it.
struct PersonBoard {
    inner: Box<dyn Board + Send>,
}

impl Reports for PersonBoard {
    fn take_reports(&mut self) -> Vec<Report> {
        self.inner.take_reports()
    }
}

impl Board for PersonBoard {
    fn open_work(&mut self, ask: &BoardAsk, bound: Bound) -> Got<OpenWork> {
        self.inner.open_work(ask, bound)
    }
    fn work_item(&mut self, _key: &TicketKey, _ask: &BoardAsk) -> Got<WorkItem> {
        Err(Outcome::Forbidden)
    }
    fn closed_work(
        &mut self,
        ask: &BoardAsk,
        since: At,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        self.inner.closed_work(ask, since, bound)
    }
    fn target_work(
        &mut self,
        ask: &BoardAsk,
        target: &TargetId,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        self.inner.target_work(ask, target, bound)
    }
    fn open_changes(&mut self, ask: &ChangeAsk, bound: Bound) -> Got<Whole<ChangeItem>> {
        self.inner.open_changes(ask, bound)
    }
    fn as_blockers(
        &mut self,
        numbers: &[std::num::NonZeroU64],
    ) -> Vec<(std::num::NonZeroU64, Got<Blocker>)> {
        self.inner.as_blockers(numbers)
    }
}

/// A tickets handle answering as the one under it does, with the two
/// reads the host refuses a person: whether a number is a ticket, and a
/// person's own filings.
struct PersonTickets {
    inner: Box<dyn Tickets + Send>,
}

impl Reports for PersonTickets {
    fn take_reports(&mut self) -> Vec<Report> {
        self.inner.take_reports()
    }
}

impl Cites for PersonTickets {
    fn cite(&self, what: &Cite) -> String {
        self.inner.cite(what)
    }
    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.inner.link(what)
    }
}

impl Tickets for PersonTickets {
    fn ticket(&mut self, key: &TicketKey, depth: Depth, history: Option<Window>) -> Got<Ticket> {
        self.inner.ticket(key, depth, history)
    }
    fn what_is(&mut self, _number: NonZeroU64) -> Got<Item> {
        Err(Outcome::Forbidden)
    }
    fn what_are(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Item>)> {
        self.inner.what_are(numbers)
    }
    fn list(&mut self, filter: &Filter, bound: Bound) -> Got<Whole<TicketDigest>> {
        self.inner.list(filter, bound)
    }
    fn recent(&mut self, filter: &Filter, first: NonZeroU32) -> Got<Took<TicketDigest>> {
        self.inner.recent(filter, first)
    }
    fn count(&mut self, filter: &Filter) -> Got<u64> {
        self.inner.count(filter)
    }
    fn several(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<TicketDigest>)> {
        self.inner.several(keys)
    }
    fn several_with_closers(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<WithCloser>)> {
        self.inner.several_with_closers(keys)
    }
    fn history(
        &mut self,
        key: &TicketKey,
        window: Window,
        only: Option<&[HappenedKind]>,
    ) -> Got<Took<TicketEvent>> {
        self.inner.history(key, window, only)
    }
    fn notes(&mut self, key: &TicketKey, window: Window) -> Got<Took<Comment>> {
        self.inner.notes(key, window)
    }
    fn note_edits(&mut self, id: &CommentId, bound: Bound) -> Got<Whole<Edit>> {
        self.inner.note_edits(id, bound)
    }
    fn blockers(&mut self, key: &TicketKey) -> Got<Whole<Blocker>> {
        self.inner.blockers(key)
    }
    fn parts(&mut self, key: &TicketKey) -> Got<Whole<Part>> {
        self.inner.parts(key)
    }
    fn closed_since(
        &mut self,
        filter: &Filter,
        since: At,
        bound: Bound,
    ) -> Got<Whole<ClosedTicket>> {
        self.inner.closed_since(filter, since, bound)
    }
    fn search(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> Got<Took<TicketDigest>> {
        self.inner.search(words, within, open, first)
    }
    fn filed_by(&mut self, _by: &AccountId, _since: At, _bound: Bound) -> Got<Whole<Filed>> {
        Err(Outcome::Forbidden)
    }
    fn find_marked(
        &mut self,
        mark: &Mark,
        kind: &MarkerKind,
        key: &MarkerKey,
        open: Option<bool>,
    ) -> Got<Whole<TicketKey>> {
        self.inner.find_marked(mark, kind, key, open)
    }
    fn kinds(&mut self) -> Got<Whole<Kind>> {
        self.inner.kinds()
    }
    fn marks(&mut self, bound: Bound) -> Got<Whole<MarkHeld>> {
        self.inner.marks(bound)
    }
    fn targets(&mut self, bound: Bound) -> Got<Whole<Target>> {
        self.inner.targets(bound)
    }
    fn delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<TicketDelta> {
        self.inner.delta(from, bound)
    }
    fn new_ticket_link(&self, title: &str, text: &str) -> WebLink {
        self.inner.new_ticket_link(title, text)
    }
}
