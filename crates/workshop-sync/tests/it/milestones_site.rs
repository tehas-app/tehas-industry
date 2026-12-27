//! The milestones' GitHub in the tests: tehas's fake `World`, through
//! [`Numbered`], a site that makes each new target as GitHub makes a
//! milestone, by the next number (the World names one `target-<n>`, which
//! no milestone number reads as), and [`Repo`], what the tests build and
//! read the World with. Everything else is the World's own: who may write,
//! the counts of a milestone, the bump's branch, commit and pull request,
//! the merge and the tag.

use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{
    AccountId, AccountKind, Actor, Applied, At, BlueprintWrites, Blueprints, Board, Bound, Caller,
    ChangeNo, Check, CheckStatus, Cite, Cites, CloseReason, CodeHost, CodeHostWrites, Comment,
    CommentId, Conclusion, Cursor, Depth, Did, Edit, Filed, Filter, Got, HappenedKind, Identity,
    Item, Kind, Mark, MarkHeld, MarkSpec, Marker, MarkerEdit, MarkerKey, MarkerKind, MeterRow,
    Named, NewTicket, Part, PersonKey, Posted, Realm, Report, Reports, Rev, Revision, Scope, Site,
    SitePage, Standing, Step, StepPart, Target, TargetEdit, TargetId, Ticket, TicketDelta,
    TicketDigest, TicketEvent, TicketKey, TicketWrites, Tickets, Took, Unprepared, WebLink, Whole,
    Window, WithCloser, Within, Write,
};
use workshop_sync::milestones::Sites;
use workshop_sync::open_work::QueueSite;

/// The account a pass writes as, in [`Wrote`].
pub const APP: &str = "app";
/// The person who presses.
pub const ALICE: &str = "alice";
/// The person who merges on GitHub.
pub const BOB: &str = "bob";

/// The key a person's user token is held under, as the workshop keys it.
pub fn key(login: &str) -> PersonKey {
    PersonKey::new(format!("workshop:{login}"))
}

/// A write the World took, in the milestones' words, and who made it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wrote {
    Made {
        who: String,
        title: String,
    },
    Edited {
        who: String,
        number: u64,
        title: Option<String>,
        open: Option<bool>,
    },
    Placed {
        who: String,
        issue: u64,
        milestone: u64,
    },
    Bumped {
        who: String,
        base: String,
        branch: String,
        title: String,
        body: String,
    },
    Tagged {
        tag: String,
        sha: String,
    },
    Merged {
        who: String,
        number: u64,
        head: String,
    },
    Closed {
        number: u64,
    },
}

/// The milestones a site made, by number, in the order made, each with
/// how many of the World's writes came before it, who made it and its
/// title.
type Made = Arc<Mutex<Vec<(usize, String, String)>>>;

/// A site over `inner` whose ticket writes make a target by the next
/// milestone number, as GitHub does, and pass every other call on.
#[derive(Clone)]
pub struct Numbered {
    world: World,
    inner: Arc<dyn Site>,
    made: Made,
    /// What runs as a handle of a port is made the nth time: a change made
    /// on GitHub between two of the workshop's calls.
    hooks: Hooks,
}

/// What runs as a port's handle is made: by port, the handles made so far
/// and the hooks waiting, each with the count it runs at.
#[derive(Default)]
pub struct HookSet {
    made: std::collections::BTreeMap<&'static str, usize>,
    /// When each read of the closed tickets started, oldest first.
    since: Vec<i64>,
    /// The code host tells who somebody is without the number of their account.
    no_number: bool,
    waiting: Vec<(&'static str, usize, Hook)>,
}

type Hooks = Arc<Mutex<HookSet>>;

/// A change a test makes between two of the workshop's calls.
type Hook = Box<dyn FnOnce() + Send>;

/// Counts a handle of `port` and runs the hooks due at it.
fn handle_of(hooks: &Hooks, port: &'static str) {
    let due = {
        let mut h = hooks.lock().unwrap();
        let n = {
            let c = h.made.entry(port).or_default();
            *c += 1;
            *c
        };
        let (due, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut h.waiting)
            .into_iter()
            .partition(|(p, at, _)| *p == port && *at == n);
        h.waiting = rest;
        due
    };
    for (_, _, f) in due {
        f();
    }
}

impl Numbered {
    pub fn new(world: &World, inner: Arc<dyn Site>, made: Made) -> Numbered {
        Numbered {
            world: world.clone(),
            inner,
            made,
            hooks: Arc::default(),
        }
    }
}

impl Site for Numbered {
    fn realms(&self) -> &[Realm] {
        self.inner.realms()
    }
    fn tickets(&self, by: &Actor, c: Caller) -> Got<Box<dyn Tickets + Send>> {
        handle_of(&self.hooks, "tickets");
        self.inner.tickets(by, c)
    }
    fn ticket_writes(&self, by: &Actor, c: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        handle_of(&self.hooks, "ticket_writes");
        let who = match by {
            Actor::Ours(_) => APP.to_owned(),
            Actor::Person(k) => k
                .as_str()
                .strip_prefix("workshop:")
                .unwrap_or("")
                .to_owned(),
            _ => String::new(),
        };
        Ok(Box::new(Writes {
            world: self.world.clone(),
            inner: self.inner.ticket_writes(by, c)?,
            made: Arc::clone(&self.made),
            who,
        }))
    }
    fn blueprints(&self, by: &Actor, c: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.inner.blueprints(by, c)
    }
    fn blueprint_writes(&self, by: &Actor, c: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.inner.blueprint_writes(by, c)
    }
    fn code_host(&self, by: &Actor, c: Caller) -> Got<Box<dyn CodeHost + Send>> {
        handle_of(&self.hooks, "code_host");
        self.inner.code_host(by, c)
    }
    fn code_host_writes(&self, by: &Actor, c: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        handle_of(&self.hooks, "code_host_writes");
        self.inner.code_host_writes(by, c)
    }
    fn identity(&self, by: &Actor, c: Caller) -> Got<Box<dyn Identity + Send>> {
        let inner = self.inner.identity(by, c)?;
        Ok(match self.hooks.lock().unwrap().no_number {
            true => Box::new(NoNumber(inner)),
            false => inner,
        })
    }
    fn board(&self, by: &Actor, c: Caller) -> Got<Box<dyn Board + Send>> {
        handle_of(&self.hooks, "board");
        Ok(Box::new(Since {
            inner: self.inner.board(by, c)?,
            hooks: Arc::clone(&self.hooks),
        }))
    }
    fn meter(&self) -> Vec<MeterRow> {
        self.inner.meter()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        self.inner.mark_name(mark)
    }
    fn marker_text(&self, marker: &Marker) -> String {
        self.inner.marker_text(marker)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        Arc::new(Numbered {
            world: self.world.clone(),
            inner: self.inner.until(until),
            made: Arc::clone(&self.made),
            hooks: Arc::clone(&self.hooks),
        })
    }
    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        self.inner.read_names(text)
    }
    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        self.inner.read_page(page)
    }
}

/// An identity whose own account has no number.
struct NoNumber(Box<dyn Identity + Send>);

impl Reports for NoNumber {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.0.take_reports()
    }
}

impl Identity for NoNumber {
    fn me(&mut self) -> Got<tehas_ports::Account> {
        let mut me = self.0.me()?;
        me.id = None;
        Ok(me)
    }
    fn standing(&mut self, who: &AccountId) -> Got<Standing> {
        self.0.standing(who)
    }
    fn account_by_login(&mut self, login: &tehas_ports::Login) -> Got<tehas_ports::Account> {
        self.0.account_by_login(login)
    }
    fn assignable(&mut self, who: &AccountId) -> Got<bool> {
        self.0.assignable(who)
    }
}

/// A board handle that keeps the time each read of the closed tickets
/// starts at.
struct Since {
    inner: Box<dyn Board + Send>,
    hooks: Hooks,
}

impl Reports for Since {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.inner.take_reports()
    }
}

impl Board for Since {
    fn open_work(
        &mut self,
        ask: &tehas_ports::BoardAsk,
        bound: Bound,
    ) -> Got<tehas_ports::OpenWork> {
        self.inner.open_work(ask, bound)
    }
    fn work_item(
        &mut self,
        key: &TicketKey,
        ask: &tehas_ports::BoardAsk,
    ) -> Got<tehas_ports::WorkItem> {
        self.inner.work_item(key, ask)
    }
    fn closed_work(
        &mut self,
        ask: &tehas_ports::BoardAsk,
        since: At,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<tehas_ports::WorkItem>)>> {
        self.hooks.lock().unwrap().since.push(since.secs());
        self.inner.closed_work(ask, since, bound)
    }
    fn target_work(
        &mut self,
        ask: &tehas_ports::BoardAsk,
        target: &TargetId,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<tehas_ports::WorkItem>)>> {
        self.inner.target_work(ask, target, bound)
    }
    fn open_changes(
        &mut self,
        ask: &tehas_ports::ChangeAsk,
        bound: Bound,
    ) -> Got<Whole<tehas_ports::ChangeItem>> {
        self.inner.open_changes(ask, bound)
    }
    fn as_blockers(
        &mut self,
        numbers: &[NonZeroU64],
    ) -> Vec<(NonZeroU64, Got<tehas_ports::Blocker>)> {
        self.inner.as_blockers(numbers)
    }
}

/// A ticket writes handle whose `new_target` makes the milestone of the
/// next number in the World, with no request: every other call is the
/// World's own.
struct Writes {
    world: World,
    inner: Box<dyn TicketWrites + Send>,
    made: Made,
    who: String,
}

impl Reports for Writes {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.inner.take_reports()
    }
}

impl Cites for Writes {
    fn cite(&self, what: &Cite) -> String {
        self.inner.cite(what)
    }
    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.inner.link(what)
    }
}

impl Tickets for Writes {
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

impl TicketWrites for Writes {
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
    /// The milestone of the next number, as GitHub numbers them: made in
    /// the World with no request, and kept for [`Repo::wrote`].
    fn new_target(&mut self, title: &str, due: Option<At>) -> Got<TargetId> {
        let next = numbers(&self.world).into_iter().max().unwrap_or(0) + 1;
        let id = next.to_string();
        self.world.clone().target(&id, title, due);
        let at = self.world.wrote().len();
        self.made
            .lock()
            .unwrap()
            .push((at, self.who.clone(), title.to_owned()));
        Ok(TargetId::new(id))
    }
    fn edit_target(&mut self, id: &TargetId, edit: &TargetEdit) -> Did {
        self.inner.edit_target(id, edit)
    }
    fn set_target(&mut self, key: &TicketKey, target: Option<&TargetId>) -> Did {
        self.inner.set_target(key, target)
    }
}

/// The numbers of the World's targets.
fn numbers(world: &World) -> Vec<u64> {
    let site = FakeSite::new(world);
    site.tickets(&Actor::Ours(Scope::Full), Caller::new("test"))
        .and_then(|mut t| t.targets(tehas_ports::ALL_MAX))
        .map(|w| {
            w.into_items()
                .iter()
                .filter_map(|t| t.id.as_str().parse().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// A project's GitHub as the tests build it: the World, the site the
/// workshop reaches it through, and what it made that the World does not
/// record.
#[derive(Clone)]
pub struct Repo {
    pub world: World,
    made: Made,
    hooks: Hooks,
    /// The ranges of the World's writes that are the test's own.
    ignored: Arc<Mutex<Vec<(usize, usize)>>>,
    site: Arc<dyn Site>,
}

impl Repo {
    /// A project with its default branch `main` holding `Cargo.toml` at
    /// version 0.0.0, alice who may write and bob who merges.
    pub fn new() -> Repo {
        Repo::of(World::new(), |w| Arc::new(FakeSite::new(w)))
    }

    /// A project whose site is `inner` over its World: a `Faulty` one, for
    /// a test of a failing GitHub.
    pub fn of(world: World, inner: impl FnOnce(&World) -> Arc<dyn Site>) -> Repo {
        let world = world
            .with_account(ALICE, AccountKind::Person, Standing::Write)
            .person(key(ALICE).as_str(), ALICE)
            .with_account(BOB, AccountKind::Person, Standing::Write)
            .person(key(BOB).as_str(), BOB);
        world.put_file("main", "Cargo.toml", b"[package]\nversion = \"0.0.0\"\n");
        let made: Made = Arc::default();
        let numbered = Numbered::new(&world, inner(&world), Arc::clone(&made));
        let hooks = Arc::clone(&numbered.hooks);
        let site: Arc<dyn Site> = Arc::new(numbered);
        Repo {
            world,
            made,
            hooks,
            ignored: Arc::default(),
            site,
        }
    }

    /// The sites the milestones reach this project through: the pass's
    /// queue and a person's press alike over this World.
    pub fn sites(&self) -> Sites {
        Sites {
            queue: QueueSite::new(Arc::clone(&self.site)),
            person: Some(Arc::clone(&self.site)),
        }
    }

    /// From now on the code host tells of nobody's account its number.
    pub fn tells_no_number(&self) {
        self.hooks.lock().unwrap().no_number = true;
    }

    /// The version file on `main` set to `text`.
    pub fn file(&self, path: &str, text: &str) {
        self.world.put_file("main", path, text.as_bytes());
    }

    /// The text of `path` on `branch`.
    pub fn file_at(&self, branch: &str, path: &str) -> String {
        let site = FakeSite::new(&self.world);
        let mut c = site
            .code_host(&Actor::Ours(Scope::Full), Caller::new("test"))
            .unwrap();
        let bytes = c
            .file(
                &tehas_ports::RepoPath::new(path).unwrap(),
                &Rev::Branch(tehas_ports::Branch::new(branch).unwrap()),
                1 << 20,
            )
            .unwrap();
        String::from_utf8(bytes).unwrap()
    }

    /// Tags on `main`'s head.
    pub fn tags(&self, names: &[&str]) {
        let head = self.world.head("main").unwrap();
        for n in names {
            self.world.clone().tag(n, &head);
        }
    }

    /// Milestone `number`, titled `title`, open or closed.
    pub fn milestone(&self, number: u64, title: &str, open: bool) {
        self.world.clone().target(&number.to_string(), title, None);
        if !open {
            self.edit(number, &TargetEdit::Close);
        }
    }

    /// Milestone `number` due at `due`.
    pub fn milestone_due(&self, number: u64, title: &str, due: i64) {
        self.world
            .clone()
            .target(&number.to_string(), title, Some(At::new(due)));
    }

    /// An edit of milestone `number` made on GitHub, as no one the tests
    /// name: its writes are not the workshop's.
    pub fn edit(&self, number: u64, edit: &TargetEdit) {
        let before = self.world.wrote().len();
        self.handles(|_, w| w.edit_target(&TargetId::new(number.to_string()), edit));
        self.forget(before);
    }

    /// Every milestone as the World holds it: (number, title, open).
    pub fn milestones(&self) -> Vec<(u64, String, bool)> {
        let site = FakeSite::new(&self.world);
        let mut out: Vec<(u64, String, bool)> = site
            .tickets(&Actor::Ours(Scope::Full), Caller::new("test"))
            .unwrap()
            .targets(tehas_ports::ALL_MAX)
            .unwrap()
            .into_items()
            .into_iter()
            .map(|t| (t.id.as_str().parse().unwrap(), t.title, t.open))
            .collect();
        out.sort();
        out
    }

    /// The title of milestone `number`.
    pub fn title(&self, number: u64) -> String {
        self.milestones()
            .into_iter()
            .find(|m| m.0 == number)
            .map(|m| m.1)
            .unwrap_or_else(|| panic!("no milestone {number}"))
    }

    /// Ticket `n` titled `title`, in milestone `m` when given, closed as
    /// done or as not planned when `closed` says, at the World's now.
    pub fn ticket(&self, n: u64, title: &str, m: Option<u64>, closed: Option<CloseReason>) {
        self.ticket_with(n, title, m, closed, |t| t);
    }

    /// [`Repo::ticket`], built further by `more`.
    pub fn ticket_with(
        &self,
        n: u64,
        title: &str,
        m: Option<u64>,
        closed: Option<CloseReason>,
        more: impl FnOnce(tehas_ports::fake::TicketSpec) -> tehas_ports::fake::TicketSpec,
    ) {
        self.world.clone().ticket(n, |t| {
            let mut t = more(t.title(title));
            if let Some(m) = m {
                t = t.target(&m.to_string());
            }
            if let Some(r) = closed {
                t = t.closed(r);
            }
            t
        });
    }

    /// Ticket `n` closed as done at `at`.
    pub fn closed_at(&self, n: u64, title: &str, m: Option<u64>, at: i64) {
        let then = self.world.now();
        self.world.set_now(At::new(at));
        self.ticket(n, title, m, Some(CloseReason::Done));
        self.world.set_now(then);
    }

    /// Open epic `n` with its parts, in milestone `m` when given.
    pub fn epic(&self, n: u64, title: &str, m: Option<u64>, parts: &[u64]) {
        for p in parts {
            self.ticket(*p, &format!("part {p}"), None, None);
        }
        let key = |n: u64| TicketKey::Number(NonZeroU64::new(n).unwrap());
        self.ticket_with(n, title, m, None, |mut t| {
            t = t.mark(Mark::Epic);
            for p in parts {
                t = t.part(key(*p));
            }
            t
        });
    }

    /// Ticket `n` closed now, by no one the tests name.
    pub fn close(&self, n: u64) {
        let before = self.world.wrote().len();
        self.handles(|_, w| w.close(&self.world.key(n), &CloseReason::Done));
        self.forget(before);
    }

    /// The pull requests the bumps opened, by number, oldest first.
    pub fn pulls(&self) -> Vec<u64> {
        self.world
            .wrote()
            .iter()
            .filter_map(|w| match &w.what {
                Write::Propose(p) => Some(p.branch.as_str().to_owned()),
                _ => None,
            })
            .filter_map(|b| self.change_of(&b))
            .collect::<std::collections::BTreeSet<u64>>()
            .into_iter()
            .collect()
    }

    /// The open or newest change from `branch`.
    fn change_of(&self, branch: &str) -> Option<u64> {
        let site = FakeSite::new(&self.world);
        let mut c = site
            .code_host(&Actor::Ours(Scope::Full), Caller::new("test"))
            .ok()?;
        let filter = tehas_ports::ChangeFilter {
            states: tehas_ports::ChangeStates::All,
            head: Some(tehas_ports::Branch::new(branch).ok()?),
            ..tehas_ports::ChangeFilter::default()
        };
        c.changes(&filter, tehas_ports::ALL_MAX)
            .ok()?
            .into_items()
            .iter()
            .map(|d| d.no.get())
            .max()
    }

    /// The head commit of pull request `no`.
    pub fn head_of(&self, no: u64) -> String {
        let site = FakeSite::new(&self.world);
        site.code_host(&Actor::Ours(Scope::Full), Caller::new("test"))
            .unwrap()
            .change(ChangeNo::new(no).unwrap(), tehas_ports::ALL_MAX)
            .unwrap()
            .digest
            .head_commit
            .as_str()
            .to_owned()
    }

    /// Pull request `no` merged on GitHub by bob, a merge commit; its
    /// merge commit.
    pub fn merge(&self, no: u64) -> String {
        let head = tehas_ports::CommitId::new(self.head_of(no)).unwrap();
        let before = self.world.wrote().len();
        let site = FakeSite::new(&self.world);
        site.code_host_writes(&Actor::Person(key(BOB)), Caller::new("test"))
            .unwrap()
            .merge(
                ChangeNo::new(no).unwrap(),
                &head,
                tehas_ports::MergeHow::Merge,
            )
            .unwrap();
        self.forget(before);
        self.merge_commit(no)
    }

    /// The commit pull request `no` merged as.
    pub fn merge_commit(&self, no: u64) -> String {
        let site = FakeSite::new(&self.world);
        let c = site
            .code_host(&Actor::Ours(Scope::Full), Caller::new("test"))
            .unwrap()
            .change(ChangeNo::new(no).unwrap(), tehas_ports::ALL_MAX)
            .unwrap();
        match c.digest.state {
            tehas_ports::ChangeState::Merged {
                commit: Some(c), ..
            } => c.as_str().to_owned(),
            other => panic!("#{no} is {other:?}"),
        }
    }

    /// Pull request `no` closed unmerged on GitHub, by bob.
    pub fn close_pull(&self, no: u64) {
        let before = self.world.wrote().len();
        let site = FakeSite::new(&self.world);
        site.code_host_writes(&Actor::Person(key(BOB)), Caller::new("test"))
            .unwrap()
            .close_change(ChangeNo::new(no).unwrap())
            .unwrap();
        self.forget(before);
    }

    /// A push to the branch of pull request `no` by bob.
    pub fn push_to(&self, branch: &str) -> String {
        self.world
            .push(branch, "a fix of bob's", BOB)
            .as_str()
            .to_owned()
    }

    /// When each read of the closed tickets started, oldest first.
    pub fn closed_since(&self) -> Vec<i64> {
        self.hooks.lock().unwrap().since.clone()
    }

    /// How many handles of each port the workshop made so far: one a call.
    pub fn handles_made(&self) -> std::collections::BTreeMap<&'static str, usize> {
        self.hooks.lock().unwrap().made.clone()
    }

    /// `f` runs once as the workshop's `nth` handle of `port` from now on
    /// is made (`"tickets"`, `"ticket_writes"`, `"board"`, `"code_host"`,
    /// `"code_host_writes"`): a change made on GitHub between two of the
    /// workshop's calls.
    pub fn before(&self, port: &'static str, nth: usize, f: impl FnOnce() + Send + 'static) {
        let mut h = self.hooks.lock().unwrap();
        let at = h.made.get(port).copied().unwrap_or(0) + nth;
        h.waiting.push((port, at, Box::new(f)));
    }

    /// A check on `head`, by the World's App, done as `conclusion`, or
    /// still running.
    pub fn check(&self, head: &str, done: Option<Conclusion>) {
        let at = tehas_ports::CommitId::new(head).unwrap();
        let status = done.map_or(CheckStatus::Running, CheckStatus::Done);
        self.world
            .clone()
            .check(&at, Check::new("ci".to_owned(), status));
    }

    /// `f` with the World's ticket writes, as the factory, outside any
    /// count the workshop's writes are read from.
    fn handles(&self, f: impl FnOnce(&World, &mut dyn TicketWrites) -> Did) {
        let site = FakeSite::new(&self.world);
        let mut w = site
            .ticket_writes(&Actor::Ours(Scope::Full), Caller::new("test"))
            .unwrap();
        f(&self.world, &mut *w).unwrap();
    }

    /// The World's writes from `before` on are the test's own, not the
    /// workshop's: [`Repo::wrote`] leaves them out.
    fn forget(&self, before: usize) {
        let after = self.world.wrote().len();
        self.ignored.lock().unwrap().push((before, after));
    }

    /// Every write of the workshop's the World took, in order, in the
    /// milestones' words.
    pub fn wrote(&self) -> Vec<Wrote> {
        let made = self.made.lock().unwrap().clone();
        let mut out = Vec::new();
        let mut m = made.iter().peekable();
        for (i, w) in self.world.wrote().into_iter().enumerate() {
            while let Some((_, who, title)) = m.next_if(|e| e.0 <= i) {
                out.push(Wrote::Made {
                    who: who.clone(),
                    title: title.clone(),
                });
            }
            if self.is_ignored(i) {
                continue;
            }
            let who = match w.by.kind {
                AccountKind::Ours => APP.to_owned(),
                _ => w.by.login.as_str().to_owned(),
            };
            let number = |id: &TargetId| id.as_str().parse::<u64>().unwrap();
            let issue = |k: &TicketKey| match k {
                TicketKey::Number(n) => n.get(),
                _ => 0,
            };
            out.push(match w.what {
                Write::EditTarget { id, edit } => {
                    let (title, open) = match edit {
                        TargetEdit::Retitle(t) => (Some(t), None),
                        TargetEdit::Close => (None, Some(false)),
                        TargetEdit::Reopen => (None, Some(true)),
                        other => panic!("{other:?}"),
                    };
                    Wrote::Edited {
                        who,
                        number: number(&id),
                        title,
                        open,
                    }
                }
                Write::SetTarget {
                    ticket,
                    target: Some(t),
                } => Wrote::Placed {
                    who,
                    issue: issue(&ticket),
                    milestone: number(&t),
                },
                Write::Propose(p) => Wrote::Bumped {
                    who,
                    base: p.base.as_str().to_owned(),
                    branch: p.branch.as_str().to_owned(),
                    title: p.change.title.clone(),
                    body: match &p.change.body {
                        tehas_ports::Body::Text(t) => t.clone(),
                        _ => String::new(),
                    },
                },
                Write::Tag { name, at } => Wrote::Tagged {
                    tag: name.as_str().to_owned(),
                    sha: at.as_str().to_owned(),
                },
                Write::Merge { no, head, .. } => Wrote::Merged {
                    who,
                    number: no.get(),
                    head: head.as_str().to_owned(),
                },
                Write::CloseChange { no } => Wrote::Closed { number: no.get() },
                other => panic!("a write the milestones make none of: {other:?}"),
            });
        }
        for (_, who, title) in m {
            out.push(Wrote::Made {
                who: who.clone(),
                title: title.clone(),
            });
        }
        out
    }

    fn is_ignored(&self, i: usize) -> bool {
        self.ignored
            .lock()
            .unwrap()
            .iter()
            .any(|(from, to)| (*from..*to).contains(&i))
    }

    /// Forgets every write so far: [`Repo::wrote`] gives what follows.
    pub fn clear(&self) {
        let n = self.world.wrote().len();
        self.ignored.lock().unwrap().push((0, n));
        self.made.lock().unwrap().clear();
    }

    /// The bumps opened: (who, branch, title, body).
    pub fn bumps(&self) -> Vec<(String, String, String, String)> {
        self.wrote()
            .into_iter()
            .filter_map(|w| match w {
                Wrote::Bumped {
                    who,
                    branch,
                    title,
                    body,
                    ..
                } => Some((who, branch, title, body)),
                _ => None,
            })
            .collect()
    }
}
