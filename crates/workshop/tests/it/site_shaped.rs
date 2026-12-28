//! A site over tehas's World shaped as GitHub answers Obeya's writes, so
//! Obeya's samples hold as 1.x's GitHub gave them (I4
//! slice 20b): a filing takes the next number GitHub would give, with
//! GitHub's address, an edit answers GitHub's address, a mark is named by
//! its label, and the debug output's read of a ticket can be set whole.

use std::collections::{HashMap, VecDeque};
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tehas_ports::fake::World;
use tehas_ports::{
    AccountId, Actor, Applied, At, Body, Bound, Cite, Cites, CloseReason, Comment, CommentId,
    Cursor, Depth, Did, Edit, Filed, Filter, Got, HappenedKind, Item, KeyText, Kind, Mark,
    MarkHeld, MarkSpec, Marker, MarkerEdit, MarkerKey, MarkerKind, NewTicket, Outcome, Part,
    Passing, Posted, Report, Reports, Revision, Sent, Site, Step, StepPart, Target, TargetEdit,
    TargetId, Ticket, TicketDelta, TicketDigest, TicketEvent, TicketKey, TicketWrites, Tickets,
    Took, Unprepared, WebLink, Whole, Window, WithCloser, Within, WorkItem,
};

/// What GitHub did with a press's note whose answer says nothing, once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    /// The note was posted, and the answer never came back.
    Posted,
    /// The note was posted, and the answer does not read.
    PostedUnread,
    /// The note was not posted, and the answer does not read.
    Unread,
}

/// What a shaped site and its handles share.
pub struct State {
    /// The numbers GitHub gives the next filings, in order.
    pub numbers: Mutex<VecDeque<u64>>,
    /// Each filing: its number, title, text and who filed it.
    pub filed: Mutex<Vec<(u64, String, String, String)>>,
    /// While it holds one, the next filing is answered with it.
    pub fail_file: Mutex<Option<Outcome>>,
    /// While it holds one, the next filing is made and answered with it:
    /// The code host took the ticket, and its answer was lost or did not read.
    pub lose_file: Mutex<Option<Outcome>>,
    /// While it is set, a filing made is answered with a key that is no
    /// number, as another tracker's tickets have.
    pub key_file: AtomicBool,
    /// While it holds one, the next read of tickets for a page, which the
    /// look for a lost filing is, is answered with it.
    pub fail_look: Mutex<Option<Outcome>>,
    /// While it holds one, the next read of the board for a page is answered
    /// with it.
    pub fail_board: Mutex<Option<Outcome>>,
    /// Runs once as that read fails, before its answer.
    pub as_failed: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// While it holds one, the debug output's read answers it.
    pub debug: Mutex<Option<WorkItem>>,
    /// While it is set, a ticket reads with no author, as one of a deleted
    /// account does.
    pub no_author: AtomicBool,
    /// While it is set, no comment's author reads with a number.
    pub no_numbers: AtomicBool,
    /// GitHub's address of the project, `https://github.example/<repo>`.
    web: String,
    /// While it holds one, the next press of a note is answered as GitHub
    /// taking it only part of, or not answering it at all.
    pub lose: Mutex<Option<Loss>>,
    /// While it is set, a person's next write sets `unread`.
    pub unread_once_written: AtomicBool,
    /// While it is set, no ticket reads for the workshop's pages.
    pub unread: AtomicBool,
    /// While it is set, every press's apply waits there: the test releases
    /// it once the presses it wants interleaved have all arrived.
    pub holding: AtomicBool,
    /// How many press applies have arrived at `holding`.
    pub arrived: AtomicUsize,
    /// While it names a login, that one's presses wait at the site, the others'
    /// go on.
    pub slow: Mutex<Option<String>>,
    /// Each session key the rig signed a person in under, with their login:
    /// the key is a random word, so the login is known only here.
    pub people: Mutex<HashMap<String, String>>,
}

impl State {
    fn link(&self, n: u64) -> WebLink {
        WebLink::new(format!("{}/issues/{n}", self.web)).unwrap()
    }
}

/// The shaped site over `inner`, whose World is `world`: the pass under it
/// answers as `inner` does, except the filings, an edit's answer, the debug
/// board and the mark names, which these tests shape, and `until`, which
/// gives a copy of this site and drops the deadline.
#[derive(Clone)]
pub struct Shaped {
    pub state: Arc<State>,
    pass: Arc<crate::ports_forward::PassSite>,
}

impl Shaped {
    /// `inner` over `world` of `repo`, filings numbered from `numbers`.
    pub fn new(inner: Arc<dyn Site>, world: &World, repo: &str, numbers: &[u64]) -> Shaped {
        let state = Arc::new(State {
            numbers: Mutex::new(numbers.iter().copied().collect()),
            filed: Mutex::default(),
            fail_file: Mutex::default(),
            lose_file: Mutex::default(),
            key_file: AtomicBool::new(false),
            fail_look: Mutex::default(),
            fail_board: Mutex::default(),
            as_failed: Mutex::default(),
            debug: Mutex::default(),
            no_author: AtomicBool::new(false),
            no_numbers: AtomicBool::new(false),
            web: format!("https://github.example/{repo}"),
            lose: Mutex::default(),
            unread_once_written: AtomicBool::new(false),
            unread: AtomicBool::new(false),
            holding: AtomicBool::new(false),
            arrived: AtomicUsize::new(0),
            slow: Mutex::default(),
            people: Mutex::default(),
        });
        let mut hooks = crate::ports_forward::Hooks::default();
        {
            let state = Arc::clone(&state);
            let world = world.clone();
            hooks.ticket_writes = Some(Arc::new(move |site: &dyn Site, by, c| {
                // The session's key is a random word, so the login is the
                // one the rig paired with it; the old name-shaped keys
                // still read from their own shape.
                let who = match by {
                    Actor::Person(k) => state
                        .people
                        .lock()
                        .unwrap()
                        .get(k.as_str())
                        .cloned()
                        .or_else(|| login_of(by)),
                    _ => login_of(by),
                };
                Ok(Box::new(ShapedWrites {
                    world: world.clone(),
                    inner: site.ticket_writes(by, c)?,
                    state: Arc::clone(&state),
                    who,
                }))
            }));
        }
        {
            let state = Arc::clone(&state);
            hooks.board = Some(Arc::new(move |site: &dyn Site, by, c| {
                if c == port_site::callers::WORKSHOP_PAGE {
                    let fails = state.fail_board.lock().unwrap().take();
                    if let Some(o) = fails {
                        let once = state.as_failed.lock().unwrap().take();
                        if let Some(f) = once {
                            f();
                        }
                        return Err(o);
                    }
                }
                let inner = site.board(by, c)?;
                if state.unread.load(Ordering::SeqCst) {
                    return Err(Outcome::Unavailable {
                        why: Passing::Server,
                        sent: Sent::Maybe,
                    });
                }
                let report = c == port_site::callers::WORKSHOP_REPORT;
                let bare = state.no_numbers.load(Ordering::SeqCst);
                if !report && !bare && !state.no_author.load(Ordering::SeqCst) {
                    return Ok(inner);
                }
                let state = Arc::clone(&state);
                Ok(Box::new(crate::ports_forward::PassBoard::new(
                    inner,
                    move |inner, key, ask| {
                        let mut item = inner.work_item(key, ask)?;
                        if !report && bare {
                            let both = item.blueprints.iter_mut().map(|b| &mut b.comments);
                            for c in both.chain([&mut item.notes]).flat_map(|t| &mut t.items) {
                                if let Some(a) = &mut c.author {
                                    a.id = None;
                                }
                            }
                            return Ok(item);
                        }
                        if !report {
                            item.ticket.digest.author = None;
                            return Ok(item);
                        }
                        match state.debug.lock().unwrap().clone() {
                            Some(set) if set.ticket.digest.key == *key => Ok(set),
                            _ => Ok(item),
                        }
                    },
                )))
            }));
        }
        {
            let state = Arc::clone(&state);
            hooks.tickets = Some(Arc::new(move |site, by, c| {
                if c == port_site::callers::WORKSHOP_PAGE
                    && let Some(o) = state.fail_look.lock().unwrap().take()
                {
                    return Err(o);
                }
                site.tickets(by, c)
            }));
        }
        hooks.mark_name = Some(Arc::new(|_site: &dyn Site, mark: &Mark| {
            // A mark by its label, as GitHub's adapter names it.
            queue::ticket::label_of(mark)
        }));
        hooks.until = Some(Arc::new(|pass, _until| Arc::new(pass.clone())));
        Shaped {
            state,
            pass: Arc::new(crate::ports_forward::PassSite::with(inner, hooks)),
        }
    }

    /// This site as the tests hold it.
    pub fn site(&self) -> Arc<dyn Site> {
        self.pass.clone()
    }

    /// A person with `login` is signed in under session `key`: filings as
    /// that key name this login.
    pub fn as_person(&self, key: &str, login: &str) {
        self.state
            .people
            .lock()
            .unwrap()
            .insert(key.to_owned(), login.to_owned());
    }
}

/// What a press hears of its note after `loss`: no part applied, the note's
/// part stopped on an answer that is lost or does not read.
fn no_answer(loss: Loss) -> (Applied<StepPart>, Option<Posted<CommentId>>) {
    let mut applied = Applied::default();
    let why = match loss {
        Loss::Posted => Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe,
        },
        Loss::PostedUnread | Loss::Unread => Outcome::Unread(tehas_ports::Unread::Malformed),
    };
    applied.stopped = Some((StepPart::Note, why));
    (applied, None)
}

/// The login a person's key names, as the workshop makes the key.
fn login_of(by: &Actor) -> Option<String> {
    match by {
        Actor::Person(k) => k.as_str().strip_prefix("workshop:").map(str::to_owned),
        _ => None,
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
    fn take_reports(&mut self) -> Got<Vec<Report>> {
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
    fn closed_since(
        &mut self,
        filter: &Filter,
        since: At,
        bound: Bound,
    ) -> Got<Whole<tehas_ports::ClosedTicket>> {
        self.inner.closed_since(filter, since, bound)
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
        self.state.arrived.fetch_add(1, Ordering::SeqCst);
        while self.state.holding.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        while self.who.is_some() && *self.state.slow.lock().unwrap() == self.who {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let loss = self.state.lose.lock().unwrap().take();
        let unread = &self.state.unread_once_written;
        if unread.swap(false, Ordering::SeqCst) {
            self.state.unread.store(true, Ordering::SeqCst);
        }
        match loss {
            // The note alone: no part after it is tried without its answer.
            Some(loss) if step.note.is_some() => {
                if loss != Loss::Unread {
                    let mut note = Step::default();
                    note.note.clone_from(&step.note);
                    note.markers.clone_from(&step.markers);
                    self.inner.apply(key, &note);
                }
                no_answer(loss)
            }
            _ => self.inner.apply(key, step),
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
        if let Some(o) = self.state.lose_file.lock().unwrap().take() {
            return Err(o);
        }
        let key = if self.state.key_file.load(Ordering::SeqCst) {
            TicketKey::Key(KeyText::new(format!("OBEYA-{n}")).unwrap())
        } else {
            self.world.key(n)
        };
        Ok(Posted::new(key, self.state.link(n)))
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
        self.inner.set_target(key, target)
    }
}
