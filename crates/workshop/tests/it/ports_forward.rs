//! The forwarding half of the sites and boards these tests wrap (IND-B65
//! rank 2): one [`PassSite`], one [`PassBoard`] and one [`PassWrites`],
//! each answering every method of its port as the one under it does, with
//! a hook slot for each method a wrapper answers differently. A wrapper
//! keeps its state, hands the pass the hooks it needs, and writes only what
//! it changes; what it hooks nothing for stays the inner one's, written
//! once here rather than once per wrapper.
//!
//! The sites tell the host's truth: three reads are refused to a person,
//! whole, as the real host refuses them ([`PersonBoard`] and
//! [`PersonTickets`]). Everything else a person asks is the inner
//! handle's, and the App's handles answer all of it.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use tehas_ports::{
    AccountId, Actor, Applied, At, Blocker, BlueprintWrites, Blueprints, Board, BoardAsk, Bound,
    Caller, ChangeAsk, ChangeItem, Cite, Cites, CloseReason, Closed, ClosedTicket, CodeHost,
    CodeHostWrites, Comment, CommentId, Cursor, Depth, Did, Edit, Filed, Filter, Got, HappenedKind,
    Identity, Item, Kind, Mark, MarkHeld, MarkSpec, Marker, MarkerEdit, MarkerKey, MarkerKind,
    MeterRow, Named, NewTicket, OpenWork, Outcome, Part, Posted, Realm, Report, Reports, Revision,
    Site, SitePage, Step, StepPart, Target, TargetEdit, TargetId, Ticket, TicketDelta,
    TicketDigest, TicketEvent, TicketKey, TicketWrites, Tickets, Took, Unprepared, WebLink, Whole,
    Window, WithCloser, Within, WorkItem,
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
    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        self.inner.read_names(text)
    }
    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        self.inner.read_page(page)
    }
    fn project_of(&self, remote: &tehas_ports::GitRemote) -> Option<tehas_ports::ProjectName> {
        self.inner.project_of(remote)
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
    fn take_reports(&mut self) -> Got<Vec<Report>> {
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

/// A writes handle answering every method as the handle under it does,
/// except `mark`, and `set_target` where it is told so, which it answers
/// with one outcome: as the adapter host refuses a person's mark, as GitHub
/// sets nothing for a person below triage, and as a test makes the App's
/// mark fail. One that names answers these too, and gives a note's id as
/// the site reads it.
pub(crate) struct PassWrites {
    inner: Box<dyn TicketWrites + Send>,
    said: Option<Outcome>,
    target_too: bool,
    names: Option<NoteName>,
    stops: Stops,
}

/// The most writes the adapter takes in one step: `ticket-writes.apply` in the
/// `routes.json` of the pinned program, which the gateway's bench reads. A step of
/// more is refused with nothing sent.
pub(crate) const WRITES_MAX: usize = 4;

/// Where the writes of steps end, for the test that sets it.
pub(crate) type Stops = std::sync::Arc<std::sync::Mutex<Option<Stop>>>;

/// After `writes` more writes the next one is answered with `why`, once; it is
/// made all the same where it `lands`.
#[derive(Clone, Debug)]
pub(crate) struct Stop {
    pub writes: usize,
    pub why: Outcome,
    pub lands: bool,
}

/// The first `n` writes of `step`, in the adapter's order.
fn first_of(step: &Step, n: usize) -> Step {
    let noted = usize::from(step.note.is_some() || !step.markers.is_empty());
    let mut left = n;
    let mut take = |all: usize| {
        let some = all.min(left);
        left -= some;
        some
    };
    let mut out = Step::default();
    if take(noted) == 1 {
        out.note.clone_from(&step.note);
        out.markers.clone_from(&step.markers);
    }
    out.unmark = step.unmark[..take(step.unmark.len())].to_vec();
    out.mark = step.mark[..take(step.mark.len())].to_vec();
    if take(usize::from(step.close.is_some())) == 1 {
        out.close.clone_from(&step.close);
    }
    out
}

/// The writes of `step`, in the adapter's order.
fn parts_of(step: &Step) -> Vec<StepPart> {
    let noted = step.note.is_some() || !step.markers.is_empty();
    noted
        .then_some(StepPart::Note)
        .into_iter()
        .chain(step.unmark.iter().cloned().map(StepPart::Unmark))
        .chain(step.mark.iter().cloned().map(StepPart::Mark))
        .chain(step.close.iter().map(|_| StepPart::Close))
        .collect()
}

/// The id a note the World wrote is read by.
pub(crate) type NoteName = Box<dyn Fn(CommentId) -> CommentId + Send>;

impl PassWrites {
    /// Over `inner`, with every `mark` answered by `said`.
    pub(crate) fn marking(inner: Box<dyn TicketWrites + Send>, said: Outcome) -> PassWrites {
        PassWrites {
            inner,
            said: Some(said),
            target_too: false,
            names: None,
            stops: Stops::default(),
        }
    }

    /// Over `inner`, with the id of each note it writes given by `names`.
    /// `stops` ends a step before its end.
    pub(crate) fn naming(
        inner: Box<dyn TicketWrites + Send>,
        names: NoteName,
        stops: Stops,
    ) -> PassWrites {
        PassWrites {
            inner,
            said: None,
            target_too: false,
            names: Some(names),
            stops,
        }
    }

    fn named(&self, mut posted: Posted<CommentId>) -> Posted<CommentId> {
        if let Some(names) = &self.names {
            posted.id = names(posted.id);
        }
        posted
    }

    /// Over `inner`, as for a person below triage: GitHub drops the label
    /// and the milestone in silence, and the adapter, which reads the answer
    /// back, says `Forbidden` of each.
    pub(crate) fn below_triage(inner: Box<dyn TicketWrites + Send>) -> PassWrites {
        PassWrites {
            inner,
            said: Some(Outcome::Forbidden),
            target_too: true,
            names: None,
            stops: Stops::default(),
        }
    }
}

impl Reports for PassWrites {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.inner.take_reports()
    }
}

impl Cites for PassWrites {
    fn cite(&self, what: &Cite) -> String {
        self.inner.cite(what)
    }
    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.inner.link(what)
    }
}

impl Tickets for PassWrites {
    fn ticket(&mut self, key: &TicketKey, depth: Depth, history: Option<Window>) -> Got<Ticket> {
        self.inner.ticket(key, depth, history)
    }
    fn what_is(&mut self, number: NonZeroU64) -> Got<Item> {
        self.inner.what_is(number)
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
    fn filed_by(&mut self, by: &AccountId, since: At, bound: Bound) -> Got<Whole<Filed>> {
        self.inner.filed_by(by, since, bound)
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

impl TicketWrites for PassWrites {
    fn apply(
        &mut self,
        key: &TicketKey,
        step: &Step,
    ) -> (Applied<StepPart>, Option<Posted<CommentId>>) {
        let parts = parts_of(step);
        let stopped = |done: Vec<StepPart>, at: usize, why| {
            let mut applied = Applied::default();
            applied.done = done;
            applied.stopped = Some((parts[at].clone(), why));
            applied
        };
        if parts.len() > WRITES_MAX {
            let why = Outcome::Refused(tehas_ports::Refusal::Unsupported);
            return (stopped(Vec::new(), 0, why), None);
        }
        let mut stops = self.stops.lock().unwrap();
        let stop = match &mut *stops {
            Some(stop) if stop.writes >= parts.len() => {
                stop.writes -= parts.len();
                None
            }
            stop => stop.take(),
        };
        drop(stops);
        let made = stop
            .as_ref()
            .map_or(parts.len(), |s| s.writes + usize::from(s.lands));
        let (applied, posted) = match made {
            0 => (Applied::default(), None),
            made => self.inner.apply(key, &first_of(step, made)),
        };
        let posted = posted.map(|p| self.named(p));
        match stop {
            Some(stop) if applied.stopped.is_none() => {
                let done = applied.done.into_iter().take(stop.writes).collect();
                let posted = posted.filter(|_| stop.writes > 0);
                (stopped(done, stop.writes, stop.why), posted)
            }
            _ => (applied, posted),
        }
    }
    fn prepare(&mut self) -> Result<(), Unprepared> {
        self.inner.prepare()
    }
    fn prepare_one(&mut self, mark: &Mark) -> Did {
        self.inner.prepare_one(mark)
    }
    fn ensure_mark(&mut self, spec: &MarkSpec) -> Did {
        self.inner.ensure_mark(spec)
    }
    fn mark(&mut self, key: &TicketKey, mark: &Mark) -> Did {
        match &self.said {
            Some(o) => Err(o.clone()),
            None => self.inner.mark(key, mark),
        }
    }
    fn unmark(&mut self, key: &TicketKey, mark: &Mark) -> Did {
        self.inner.unmark(key, mark)
    }
    fn close(&mut self, key: &TicketKey, reason: &CloseReason) -> Did {
        self.inner.close(key, reason)
    }
    fn close_at(&mut self, key: &TicketKey, reason: &CloseReason) -> Closed {
        self.inner.close_at(key, reason)
    }
    fn note(&mut self, key: &TicketKey, body: &str, markers: &[Marker]) -> Got<Posted<CommentId>> {
        let posted = self.inner.note(key, body, markers)?;
        Ok(self.named(posted))
    }
    fn file(&mut self, new: &NewTicket) -> Got<Posted<TicketKey>> {
        self.inner.file(new)
    }
    fn edit(
        &mut self,
        key: &TicketKey,
        title: Option<&str>,
        text: Option<&str>,
        markers: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink> {
        self.inner.edit(key, title, text, markers, since)
    }
    fn set_kind(&mut self, key: &TicketKey, kind: Option<&Kind>) -> Did {
        self.inner.set_kind(key, kind)
    }
    fn wait_on(&mut self, key: &TicketKey, on: &Item) -> Did {
        self.inner.wait_on(key, on)
    }
    fn stop_waiting(&mut self, key: &TicketKey, on: &Item) -> Did {
        self.inner.stop_waiting(key, on)
    }
    fn assign(&mut self, key: &TicketKey, who: &AccountId) -> Did {
        self.inner.assign(key, who)
    }
    fn add_part(&mut self, parent: &TicketKey, child: &TicketKey) -> Did {
        self.inner.add_part(parent, child)
    }
    fn new_target(&mut self, title: &str, due: Option<At>) -> Got<TargetId> {
        self.inner.new_target(title, due)
    }
    fn edit_target(&mut self, id: &TargetId, edit: &TargetEdit) -> Did {
        self.inner.edit_target(id, edit)
    }
    fn set_target(&mut self, key: &TicketKey, target: Option<&TargetId>) -> Did {
        if let Some(o) = self.said.as_ref().filter(|_| self.target_too) {
            return Err(o.clone());
        }
        self.inner.set_target(key, target)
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
    fn take_reports(&mut self) -> Got<Vec<Report>> {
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
    fn take_reports(&mut self) -> Got<Vec<Report>> {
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
