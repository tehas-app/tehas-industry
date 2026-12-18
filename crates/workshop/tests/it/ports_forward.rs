//! The forwarding half of the sites and boards these tests wrap (IND-B65
//! rank 2): one [`PassSite`] and one [`PassBoard`], each answering every
//! method of its port as the site or board under it does, with a hook
//! slot for each method a wrapper answers differently. A wrapper keeps its
//! state, hands the pass the hooks it needs, and writes only what it
//! changes; what it hooks nothing for stays the inner one's, written once
//! here rather than once per wrapper.

use std::sync::Arc;

use tehas_ports::{
    Actor, At, Blocker, BlueprintWrites, Blueprints, Board, BoardAsk, Bound, Caller, ChangeAsk,
    ChangeItem, CodeHost, CodeHostWrites, Got, Identity, Mark, Marker, MeterRow, OpenWork, Realm,
    Report, Reports, Site, TargetId, TicketKey, TicketWrites, Tickets, Whole, WorkItem,
};

/// A hook for one of the handle methods: it gets the inner site to make
/// its handles from, and the call's own arguments.
#[allow(dead_code)] // held with the modules the test binary keeps out, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
type WritesHook =
    Arc<dyn Fn(&dyn Site, &Actor, Caller) -> Got<Box<dyn TicketWrites + Send>> + Send + Sync>;
#[allow(dead_code)] // held with the modules the test binary keeps out, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
type CodeHostHook =
    Arc<dyn Fn(&dyn Site, &Actor, Caller) -> Got<Box<dyn CodeHost + Send>> + Send + Sync>;
#[allow(dead_code)] // held with the modules the test binary keeps out, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
type CodeHostWritesHook =
    Arc<dyn Fn(&dyn Site, &Actor, Caller) -> Got<Box<dyn CodeHostWrites + Send>> + Send + Sync>;
#[allow(dead_code)] // held with the modules the test binary keeps out, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
type IdentityHook =
    Arc<dyn Fn(&dyn Site, &Actor, Caller) -> Got<Box<dyn Identity + Send>> + Send + Sync>;
#[allow(dead_code)] // held with the modules the test binary keeps out, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
type BoardHook = Arc<dyn Fn(&dyn Site, &Actor, Caller) -> Got<Box<dyn Board + Send>> + Send + Sync>;
#[allow(dead_code)] // held with the modules the test binary keeps out, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
type MarkNameHook = Arc<dyn Fn(&dyn Site, &Mark) -> String + Send + Sync>;
#[allow(dead_code)] // held with the modules the test binary keeps out, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
type UntilHook = Arc<dyn Fn(&PassSite, At) -> Arc<dyn Site> + Send + Sync>;
/// The read of one ticket, with the inner board to read through.
#[allow(dead_code)] // held with the modules the test binary keeps out, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
type WorkHook =
    Box<dyn FnMut(&mut (dyn Board + Send), &TicketKey, &BoardAsk) -> Got<WorkItem> + Send>;

/// What a [`PassSite`] may answer differently from its inner site: a
/// method's hook gets that inner site and the call's own arguments. The
/// `until` hook gets the [`PassSite`] itself instead of the inner site.
/// None, and the method is the inner site's.
#[derive(Clone, Default)]
#[allow(dead_code)] // held with the modules the test binary keeps out, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
pub(crate) struct Hooks {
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
#[allow(dead_code)] // held with the modules the test binary keeps out, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
pub(crate) struct PassSite {
    inner: Arc<dyn Site>,
    hooks: Hooks,
}

#[allow(dead_code)] // held with the modules the test binary keeps out, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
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
        self.inner.tickets(by, caller)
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
        match &self.hooks.board {
            Some(f) => f(&*self.inner, by, caller),
            None => self.inner.board(by, caller),
        }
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
}

/// A board answering every method as the board under it does, except
/// `work_item`, which every wrapper of these tests answered its own way:
/// the hook gets that inner board to read through.
#[allow(dead_code)] // held with the modules the test binary keeps out, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
pub(crate) struct PassBoard {
    inner: Box<dyn Board + Send>,
    work: WorkHook,
}

#[allow(dead_code)] // held with the modules the test binary keeps out, until tehas-app/tehas-industry#2921 and tehas-app/tehas-industry#2934 fold them back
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
