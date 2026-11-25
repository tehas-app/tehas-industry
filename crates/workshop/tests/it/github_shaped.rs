//! A site over tehas's World shaped as GitHub answers the wizard's and
//! Obeya's writes, so Obeya's samples hold as 1.x's GitHub gave them (I4
//! slice 20b): a filing takes the next number GitHub would give, with
//! GitHub's address, an edit answers GitHub's address, a mark is named by
//! its label, and the debug output's read of a ticket can be set whole.

use std::collections::VecDeque;
use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

use tehas_ports::fake::World;
use tehas_ports::{
    AccountId, Actor, Applied, At, BlueprintWrites, Blueprints, Board, BoardAsk, Body, Bound,
    Caller, ChangeAsk, ChangeItem, ChangeToken, Cite, Cites, CloseReason, CodeHost, CodeHostWrites,
    Comment, CommentId, Cursor, Depth, Did, Edit, Filed, Filter, Got, HappenedKind, Identity, Item,
    Kind, Mark, MarkHeld, MarkSpec, Marker, MarkerEdit, MarkerKey, MarkerKind, MeterRow, NewTicket,
    OpenWork, Outcome, Part, Posted, Priority, Realm, Report, Reports, Revision, Site, Step,
    StepPart, Target, TargetEdit, TargetId, Ticket, TicketDelta, TicketDigest, TicketEvent,
    TicketKey, TicketWrites, Tickets, Took, Unprepared, WebLink, Whole, Window, WithCloser, Within,
    WorkItem,
};

/// What a shaped site and its handles share.
pub struct State {
    /// The numbers GitHub gives the next filings, in order.
    numbers: Mutex<VecDeque<u64>>,
    /// Each filing: its number, title, text and who filed it.
    pub filed: Mutex<Vec<(u64, String, String, String)>>,
    /// While it holds one, the next filing is answered with it.
    pub fail_file: Mutex<Option<Outcome>>,
    /// While it holds one, the debug output's read answers it.
    pub debug: Mutex<Option<WorkItem>>,
    /// GitHub's address of the project, `https://github.example/<repo>`.
    web: String,
}

impl State {
    fn link(&self, n: u64) -> WebLink {
        WebLink::new(format!("{}/issues/{n}", self.web)).unwrap()
    }
}

/// The shaped site over `inner`, whose World is `world`.
#[derive(Clone)]
pub struct Shaped {
    inner: Arc<dyn Site>,
    world: World,
    pub state: Arc<State>,
}

impl Shaped {
    /// `inner` over `world` of `repo`, filings numbered from `numbers`.
    pub fn new(inner: Arc<dyn Site>, world: &World, repo: &str, numbers: &[u64]) -> Shaped {
        Shaped {
            inner,
            world: world.clone(),
            state: Arc::new(State {
                numbers: Mutex::new(numbers.iter().copied().collect()),
                filed: Mutex::default(),
                fail_file: Mutex::default(),
                debug: Mutex::default(),
                web: format!("https://github.example/{repo}"),
            }),
        }
    }
}

/// The login a person's key names, as the workshop makes the key.
fn login_of(by: &Actor) -> Option<String> {
    match by {
        Actor::Person(k) => k.as_str().strip_prefix("workshop:").map(str::to_owned),
        _ => None,
    }
}

impl Site for Shaped {
    fn realms(&self) -> &[Realm] {
        self.inner.realms()
    }
    fn tickets(&self, by: &Actor, c: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.inner.tickets(by, c)
    }
    fn ticket_writes(&self, by: &Actor, c: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        Ok(Box::new(ShapedWrites {
            world: self.world.clone(),
            inner: self.inner.ticket_writes(by, c)?,
            state: Arc::clone(&self.state),
            who: login_of(by),
        }))
    }
    fn blueprints(&self, by: &Actor, c: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.inner.blueprints(by, c)
    }
    fn blueprint_writes(&self, by: &Actor, c: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.inner.blueprint_writes(by, c)
    }
    fn code_host(&self, by: &Actor, c: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.inner.code_host(by, c)
    }
    fn code_host_writes(&self, by: &Actor, c: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.inner.code_host_writes(by, c)
    }
    fn identity(&self, by: &Actor, c: Caller) -> Got<Box<dyn Identity + Send>> {
        self.inner.identity(by, c)
    }
    fn board(&self, by: &Actor, c: Caller) -> Got<Box<dyn Board + Send>> {
        let inner = self.inner.board(by, c)?;
        if c != github_client::ports::WORKSHOP_REPORT {
            return Ok(inner);
        }
        Ok(Box::new(DebugBoard {
            inner,
            state: Arc::clone(&self.state),
        }))
    }
    fn meter(&self) -> Vec<MeterRow> {
        self.inner.meter()
    }
    /// A mark by its label, as GitHub's adapter names it.
    fn mark_name(&self, mark: &Mark) -> String {
        github_client::ports::text::label_of(mark)
    }
    fn marker_text(&self, marker: &Marker) -> String {
        self.inner.marker_text(marker)
    }
    fn until(&self, _until: At) -> Arc<dyn Site> {
        Arc::new(self.clone())
    }
}

/// The debug output's board: its read of a ticket is the one set, where
/// one is.
struct DebugBoard {
    inner: Box<dyn Board + Send>,
    state: Arc<State>,
}

impl Reports for DebugBoard {
    fn take_reports(&mut self) -> Vec<Report> {
        self.inner.take_reports()
    }
}

impl Board for DebugBoard {
    fn open_work(&mut self, ask: &BoardAsk, bound: Bound) -> Got<OpenWork> {
        self.inner.open_work(ask, bound)
    }
    fn work_item(&mut self, key: &TicketKey, ask: &BoardAsk) -> Got<WorkItem> {
        let item = self.inner.work_item(key, ask)?;
        match self.state.debug.lock().unwrap().clone() {
            Some(set) if set.ticket.digest.key == *key => Ok(set),
            _ => Ok(item),
        }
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
        numbers: &[NonZeroU64],
    ) -> Vec<(NonZeroU64, Got<tehas_ports::Blocker>)> {
        self.inner.as_blockers(numbers)
    }
}

/// The writes of a shaped site: every call the World's but a filing's and
/// an edit's answer.
struct ShapedWrites {
    world: World,
    inner: Box<dyn TicketWrites + Send>,
    state: Arc<State>,
    who: Option<String>,
}

impl Reports for ShapedWrites {
    fn take_reports(&mut self) -> Vec<Report> {
        self.inner.take_reports()
    }
}

impl Cites for ShapedWrites {
    fn cite(&self, what: &Cite) -> String {
        self.inner.cite(what)
    }
    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.inner.link(what)
    }
}

impl Tickets for ShapedWrites {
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
    fn recent(&mut self, filter: &Filter, first: std::num::NonZeroU32) -> Got<Took<TicketDigest>> {
        self.inner.recent(filter, first)
    }
    fn recently_closed(
        &mut self,
        first: std::num::NonZeroU32,
    ) -> Got<Took<tehas_ports::ClosedTicket>> {
        self.inner.recently_closed(first)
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
    fn blockers(&mut self, key: &TicketKey) -> Got<Whole<tehas_ports::Blocker>> {
        self.inner.blockers(key)
    }
    fn parts(&mut self, key: &TicketKey) -> Got<Whole<Part>> {
        self.inner.parts(key)
    }
    fn closed_since(&mut self, since: At, bound: Bound) -> Got<Whole<tehas_ports::ClosedTicket>> {
        self.inner.closed_since(since, bound)
    }
    fn search(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        first: std::num::NonZeroU32,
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
    fn members(&mut self, target: &TargetId, bound: Bound) -> Got<Whole<TicketDigest>> {
        self.inner.members(target, bound)
    }
    fn changed(&mut self, since: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
        self.inner.changed(since)
    }
    fn delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<TicketDelta> {
        self.inner.delta(from, bound)
    }
    fn new_ticket_link(&self, title: &str, text: &str) -> WebLink {
        self.inner.new_ticket_link(title, text)
    }
}

impl TicketWrites for ShapedWrites {
    fn apply(
        &mut self,
        key: &TicketKey,
        step: &Step,
    ) -> (Applied<StepPart>, Option<Posted<CommentId>>) {
        self.inner.apply(key, step)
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
        self.inner.mark(key, mark)
    }
    fn unmark(&mut self, key: &TicketKey, mark: &Mark) -> Did {
        self.inner.unmark(key, mark)
    }
    fn close(&mut self, key: &TicketKey, reason: &CloseReason) -> Did {
        self.inner.close(key, reason)
    }
    fn note(&mut self, key: &TicketKey, body: &str, markers: &[Marker]) -> Got<Posted<CommentId>> {
        self.inner.note(key, body, markers)
    }
    /// The next number GitHub gives, with GitHub's address: the ticket
    /// the World holds under it takes the filing's title, text and author,
    /// with no request.
    fn file(&mut self, new: &NewTicket) -> Got<Posted<TicketKey>> {
        if let Some(o) = self.state.fail_file.lock().unwrap().take() {
            return Err(o);
        }
        let Some(n) = self.state.numbers.lock().unwrap().pop_front() else {
            return self.inner.file(new);
        };
        let text = match &new.text {
            Body::Text(t) => t.clone(),
            Body::Summed(_) => String::new(),
        };
        let who = self.who.clone().unwrap_or_else(|| "tehas".to_owned());
        self.world
            .clone()
            .ticket(n, |t| t.title(&new.title).text(&text).author(&who));
        self.state
            .filed
            .lock()
            .unwrap()
            .push((n, new.title.clone(), text, who));
        Ok(Posted::new(self.world.key(n), self.state.link(n)))
    }
    fn edit(
        &mut self,
        key: &TicketKey,
        title: Option<&str>,
        text: Option<&str>,
        markers: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink> {
        self.inner.edit(key, title, text, markers, since)?;
        match key {
            TicketKey::Number(n) => Ok(self.state.link(n.get())),
            _ => Err(Outcome::NotFound),
        }
    }
    fn reopen(&mut self, key: &TicketKey) -> Did {
        self.inner.reopen(key)
    }
    fn set_kind(&mut self, key: &TicketKey, kind: Option<&Kind>) -> Did {
        self.inner.set_kind(key, kind)
    }
    fn set_priority(&mut self, key: &TicketKey, p: Priority) -> Did {
        self.inner.set_priority(key, p)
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
    fn remove_part(&mut self, parent: &TicketKey, child: &TicketKey) -> Did {
        self.inner.remove_part(parent, child)
    }
    fn new_target(&mut self, title: &str, due: Option<At>) -> Got<TargetId> {
        self.inner.new_target(title, due)
    }
    fn edit_target(&mut self, id: &TargetId, edit: &TargetEdit) -> Did {
        self.inner.edit_target(id, edit)
    }
    fn set_target(&mut self, key: &TicketKey, target: Option<&TargetId>) -> Did {
        self.inner.set_target(key, target)
    }
}
