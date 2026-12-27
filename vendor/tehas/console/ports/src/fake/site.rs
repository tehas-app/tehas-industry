//! `FakeSite`: a `Site` over a `World`. Every write is checked as a site
//! would check it, applied, and recorded as a `Wrote` naming the handle's
//! account. Its handles count their calls in the site's meter, and log
//! each request they send in the world: every call that reaches it and
//! every mint. An answer made with no request logs nothing.

use std::num::NonZeroU64;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use super::faulty::{IdentityOp, Op};
use super::state::{lock, AccountRec, CommentRec, ItemRec, State};
use super::world::{World, FACTORY, OPERATOR};
use super::MemoryTokens;
use crate::{
    Account, AccountKind, Actor, At, Blocker, Blueprint, BlueprintNo, BlueprintWrites, Blueprints,
    Board, BoardAsk, Bound, Caller, ChangeAsk, ChangeItem, ChangeNo, Cite, Cites, CodeHost,
    CodeHostWrites, Comment, CommentId, Depth, Filter, GitRemote, Got, Identity, Item, Join,
    KeyText, Login, MarkHeld, Marker, MarkerEdit, MeterRow, Named, OpenWork, Outcome, Pool,
    PortName, ProjectId, ProjectName, Realm, Ref, Refusal, Report, Reports, Revision, Runs, Scope,
    Site, SitePage, Standing, TargetId, TicketDigest, TicketKey, TicketWrites, Tickets, TokenStore,
    Took, Unread, WebLink, Whole, Window, WorkItem, Write, ALL_MAX,
};

/// How long a token the fake mints is good for, in seconds.
pub const TOKEN_LIFE: i64 = 3600;
/// How many seconds a kept token must still run to be used: ten minutes.
pub const TOKEN_LEFT: u32 = 600;
/// How many characters of a text `Depth::Cut` keeps.
pub const CUT_TEXT: usize = 200;

/// A `Site` over a `World`. Its handles answer from the world and write to
/// it; a read handle has no write method to call. Minted tokens are kept in
/// its `TokenStore`.
#[derive(Clone)]
pub struct FakeSite {
    world: World,
    realms: Vec<Realm>,
    meter: Arc<Mutex<Vec<MeterRow>>>,
    tokens: Arc<dyn TokenStore>,
    keyless: bool,
    deadline: Option<At>,
    pin: Option<ProjectId>,
}

impl FakeSite {
    /// A site of every realm of the world: the one site of a same-item
    /// setup.
    pub fn new(world: &World) -> Self {
        Self::of(world, vec![Realm::CodeHost, Realm::Issues, Realm::Tickets])
    }

    /// A site of one realm of the world: one of a split setup's three
    /// sites.
    pub fn realm(world: &World, realm: Realm) -> Self {
        Self::of(world, vec![realm])
    }

    fn of(world: &World, realms: Vec<Realm>) -> Self {
        Self {
            world: world.clone(),
            realms,
            meter: Arc::new(Mutex::new(Vec::new())),
            tokens: Arc::new(MemoryTokens::new(world.clock())),
            keyless: false,
            deadline: None,
            pin: None,
        }
    }

    /// The same site, keeping its tokens in `tokens`.
    pub fn with_tokens(mut self, tokens: Arc<dyn TokenStore>) -> Self {
        self.tokens = tokens;
        self
    }

    /// The same site built without the factory's key: it mints nothing and
    /// answers the factory's tokens from its `TokenStore` alone.
    pub fn keyless(mut self) -> Self {
        self.keyless = true;
        self
    }

    /// The same site pinned to `id`, the project's id setup recorded: a
    /// write handle asks the project's id before its first write, and
    /// refuses the write with nothing sent where it is not `id`
    /// (`laws::pin`).
    pub fn pinned(mut self, id: ProjectId) -> Self {
        self.pin = Some(id);
        self
    }

    /// The world it answers from.
    pub fn world(&self) -> &World {
        &self.world
    }

    /// The realm of its identity: the code host's where it serves the
    /// code host or the issues, which the world's code host holds.
    fn own_realm(&self) -> Realm {
        if self.realms.contains(&Realm::CodeHost) || self.realms.contains(&Realm::Issues) {
            Realm::CodeHost
        } else {
            Realm::Tickets
        }
    }

    fn handle(&self, by: &Actor, caller: Caller, port: PortName, write: bool) -> Got<Handle> {
        let needs = match port {
            PortName::Tickets => Some(Realm::Tickets),
            PortName::Blueprints => Some(Realm::Issues),
            PortName::Identity => None,
            _ => Some(Realm::CodeHost),
        };
        if let Some(realm) = needs {
            if !self.realms.contains(&realm) {
                return Err(Outcome::Refused(Refusal::Unsupported));
            }
        }
        let me = self.me(by)?;
        let scope = match by {
            Actor::Ours(scope) => Some(*scope),
            Actor::Given(key) => self.world.given_scope(key),
            _ => None,
        };
        may_make(by, scope, port, write)?;
        let realm = match port {
            PortName::Tickets => self.world.lock().ticket_realm(),
            PortName::Identity => self.own_realm(),
            _ => Realm::CodeHost,
        };
        Ok(Handle {
            world: self.world.clone(),
            realm,
            port,
            caller,
            actor: by.clone(),
            me,
            meter: Arc::clone(&self.meter),
            reports: Vec::new(),
            scope,
            told_signed_out: false,
            deadline: self.deadline,
            pin: self.pin.clone(),
            confirmed: false,
        })
    }

    /// The login a handle acts as, or the outcome that stops its making.
    fn me(&self, by: &Actor) -> Got<Option<String>> {
        let world = &self.world;
        match by {
            Actor::Ours(_) => Ok(Some(FACTORY.to_string())),
            Actor::Operator => Ok(Some(OPERATOR.to_string())),
            Actor::Person(key) => {
                let s = world.lock();
                s.persons
                    .iter()
                    .find(|(k, _)| k == key)
                    .map(|(_, login)| Some(login.clone()))
                    .ok_or(Outcome::SignedOut)
            }
            Actor::Given(key) => {
                let token = crate::Keyring::given(world, key);
                match token {
                    Some(t) if t.until > world.now() => Ok(Some(FACTORY.to_string())),
                    _ => {
                        world.given_signed_out(key);
                        Err(Outcome::SignedOut)
                    }
                }
            }
            Actor::Deploy(key) => match crate::Keyring::deploy(world, key) {
                Some(_) => Ok(None),
                None => Err(Outcome::SignedOut),
            },
            Actor::Anonymous => Ok(None),
        }
    }
}

/// What an actor may make a handle for, before any request. A given
/// token may do what the factory's of its scope may.
fn may_make(by: &Actor, scope: Option<Scope>, port: PortName, write: bool) -> Got<()> {
    let ok = match by {
        Actor::Anonymous => !write,
        Actor::Deploy(_) => !write && port != PortName::Identity,
        Actor::Ours(_) | Actor::Given(_) => scope.is_some_and(|scope| {
            matches!(
                (scope, port, write),
                (Scope::Full | Scope::Agent, _, _)
                    | (
                        Scope::Cycle | Scope::CycleMerge,
                        PortName::CodeHost | PortName::Tickets | PortName::Blueprints,
                        _
                    )
                    | (Scope::Session, PortName::CodeHost, _)
                    | (
                        Scope::Cycle | Scope::CycleMerge | Scope::Session | Scope::Read,
                        _,
                        false
                    )
                    | (Scope::Files, PortName::CodeHost | PortName::Identity, false)
            )
        }),
        Actor::Operator | Actor::Person(_) => true,
    };
    if ok {
        Ok(())
    } else {
        Err(Outcome::Forbidden)
    }
}

/// May `by`, acting with `scope`, call `op`: `Forbidden` where not. An
/// agent's token writes tickets, blueprints and a change's talk and draft,
/// never a file, a merge, a tag or a release. A cycle's or a session's
/// proposes, opens, edits, comments on and drafts a change, and merges,
/// tags and releases nothing; a cycle's with the product's merge grant
/// also merges a change its own account opened (checked in the merge). A cycle's also files, notes and edits a
/// ticket and opens, comments on and edits a blueprint, as its relay does,
/// with text alone (`Ctx::text_alone`); a session's writes no ticket or
/// blueprint. Anonymous asks identity only about others. A person's
/// standing is checked over the world, in `Handle::write`.
pub(crate) fn allowed(by: &Actor, scope: Option<Scope>, op: Op) -> Got<()> {
    use super::faulty::{BlueprintsOp as B, CodeHostOp as C, IdentityOp as I, TicketsOp as T};
    let scoped = matches!(by, Actor::Ours(_) | Actor::Given(_));
    let ok = match op {
        Op::Identity(I::Me | I::Standing | I::Assignable) => !matches!(by, Actor::Anonymous),
        Op::CodeHost(c) if scoped && op.is_write() => match scope {
            Some(Scope::Full) => true,
            Some(Scope::Agent) => matches!(
                c,
                C::OpenChange
                    | C::EditChange
                    | C::MarkChange
                    | C::UnmarkChange
                    | C::CommentChange
                    | C::CloseChange
                    | C::SetDraft
            ),
            Some(Scope::Cycle | Scope::Session) => matches!(
                c,
                C::Propose | C::OpenChange | C::EditChange | C::CommentChange | C::SetDraft
            ),
            Some(Scope::CycleMerge) => matches!(
                c,
                C::Propose
                    | C::OpenChange
                    | C::EditChange
                    | C::CommentChange
                    | C::SetDraft
                    | C::Merge
                    | C::MergeAs
            ),
            _ => false,
        },
        _ if scoped && op.is_write() => match scope {
            Some(Scope::Full | Scope::Agent) => true,
            Some(Scope::Cycle | Scope::CycleMerge) => matches!(
                op,
                Op::Tickets(T::File | T::Note | T::Edit)
                    | Op::Blueprints(B::Open | B::Comment | B::Edit)
            ),
            _ => false,
        },
        _ => true,
    };
    if ok {
        Ok(())
    } else {
        Err(Outcome::Forbidden)
    }
}

/// May a person below `Write` standing make this write: a note, a
/// comment, a new ticket or blueprint, or an edit of their own.
fn below_write_may(op: Op) -> bool {
    use super::faulty::{BlueprintsOp as B, CodeHostOp as C, TicketsOp as T};
    matches!(
        op,
        Op::Tickets(T::Note | T::File | T::Edit)
            | Op::Blueprints(B::Open | B::Edit | B::Comment | B::EditComment)
            | Op::CodeHost(C::CommentChange)
    )
}

impl Site for FakeSite {
    fn realms(&self) -> &[Realm] {
        &self.realms
    }

    fn mark_name(&self, mark: &crate::Mark) -> String {
        mark_name(mark)
    }

    fn marker_text(&self, marker: &crate::Marker) -> String {
        marker_text(marker)
    }

    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        self.world.names_asks.fetch_add(1, Ordering::Relaxed);
        Ok(names_in(&self.world.project(), text))
    }

    fn project_of(&self, remote: &GitRemote) -> Option<ProjectName> {
        let project = self.world.project();
        (remote.as_str() == format!("https://fake.test/{}.git", project.as_str()))
            .then_some(project)
    }

    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        self.world.page_asks.fetch_add(1, Ordering::Relaxed);
        let project = self.world.project();
        Ok(match page {
            SitePage::Project => Some(web(project.as_str())),
            SitePage::Tickets(filter) => Some(web(&format!(
                "{}/t?{}",
                project.as_str(),
                filter_words(filter)
            ))),
            SitePage::Unknown => None,
        })
    }

    fn holds_marker(&self, text: &str) -> bool {
        holds_marker(text)
    }

    /// `<login>@fake.test`, and None for an account with no id: the
    /// fake's own noreply form.
    fn commit_email(&self, who: &Account) -> Option<String> {
        who.id.as_ref()?;
        Some(format!("{}@fake.test", who.login.as_str()))
    }

    /// A clone that shares the meter, the tokens and the world. A view of
    /// a view keeps the earlier deadline.
    fn until(&self, until: At) -> Arc<dyn Site> {
        let mut site = self.clone();
        site.deadline = Some(self.deadline.map_or(until, |d| d.min(until)));
        Arc::new(site)
    }

    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        Ok(Box::new(self.handle(
            by,
            caller,
            PortName::Tickets,
            false,
        )?))
    }

    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        Ok(Box::new(self.handle(
            by,
            caller,
            PortName::Tickets,
            true,
        )?))
    }

    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        Ok(Box::new(self.handle(
            by,
            caller,
            PortName::Blueprints,
            false,
        )?))
    }

    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        Ok(Box::new(self.handle(
            by,
            caller,
            PortName::Blueprints,
            true,
        )?))
    }

    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        Ok(Box::new(self.handle(
            by,
            caller,
            PortName::CodeHost,
            false,
        )?))
    }

    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        Ok(Box::new(self.handle(
            by,
            caller,
            PortName::CodeHost,
            true,
        )?))
    }

    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        Ok(Box::new(self.handle(
            by,
            caller,
            PortName::Identity,
            false,
        )?))
    }

    /// The default join over this site's own handles and the world's
    /// links. A site of one realm cannot join: `Refused(Unsupported)`.
    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        if self.realms.len() < 2 {
            return Err(Outcome::Refused(Refusal::Unsupported));
        }
        Ok(Box::new(FakeBoard {
            join: Join {
                tickets: self.tickets(by, caller)?,
                blueprints: self.blueprints(by, caller)?,
                code_host: self.code_host(by, caller)?,
                links: Arc::new(self.world.clone()),
            },
            world: self.world.clone(),
        }))
    }

    /// The world's runs, read only. A site that does not serve the code
    /// host's realm has none to read: `Refused(Unsupported)`.
    fn runs(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Runs + Send>> {
        Ok(Box::new(self.handle(by, caller, PortName::Runs, false)?))
    }

    fn meter(&self) -> Vec<MeterRow> {
        lock(&self.meter).clone()
    }
}

/// The site's board read: the default join over the site's handles,
/// with its own `open_work`. A ticket whose board answer names a mark
/// with no id is refused for its own key, as the site's board read
/// refuses it (`digest_from_board`), and the rest of the page stands.
/// The other reads are the join's: they take the label, as the site's
/// other digest reads do (#4050).
struct FakeBoard {
    join: Join,
    world: World,
}

impl FakeBoard {
    /// Whether the item carries a named mark the board answers with no
    /// id: the board read's own refusal, asked the way the site's board
    /// read asks it (#4050).
    fn board_refused(&self, key: &TicketKey) -> bool {
        let s = self.world.lock();
        s.ticket_at(key).is_some_and(|at| {
            s.items[at].marks.iter().any(|m| {
                let name = mark_name(m);
                !name.is_empty() && s.board_id_of(&name).is_none()
            })
        })
    }
}

impl Board for FakeBoard {
    fn open_work(&mut self, ask: &BoardAsk, bound: Bound) -> Got<OpenWork> {
        let filter = Filter {
            open: Some(true),
            ..ask.filter.clone()
        };
        let listed = self.join.tickets.list(&filter, bound)?;
        let keys: Vec<TicketKey> = listed.items().iter().map(|d| d.key.clone()).collect();
        let items = keys
            .into_iter()
            .map(|key| {
                let answer = if self.board_refused(&key) {
                    Err(Outcome::Unread(Unread::Malformed))
                } else {
                    self.join.work_item(&key, ask)
                };
                (key, answer)
            })
            .collect();
        let control = ask
            .control
            .as_ref()
            .map(|key| self.join.tickets.ticket(key, Depth::All, None));
        Ok(OpenWork {
            items: Whole::new(items),
            control,
        })
    }

    fn work_item(&mut self, key: &TicketKey, ask: &BoardAsk) -> Got<WorkItem> {
        self.join.work_item(key, ask)
    }

    fn closed_work(
        &mut self,
        ask: &BoardAsk,
        since: At,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        self.join.closed_work(ask, since, bound)
    }

    fn target_work(
        &mut self,
        ask: &BoardAsk,
        target: &TargetId,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        self.join.target_work(ask, target, bound)
    }

    fn open_changes(&mut self, ask: &ChangeAsk, bound: Bound) -> Got<Whole<ChangeItem>> {
        self.join.open_changes(ask, bound)
    }

    fn as_blockers(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Blocker>)> {
        self.join.as_blockers(numbers)
    }
}

impl Reports for FakeBoard {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.join.take_reports()
    }
}

/// One handle of a `FakeSite`, of any port. The site boxes it as the
/// trait it asked for, so a read handle has no write method to call.
pub(crate) struct Handle {
    pub world: World,
    pub realm: Realm,
    pub port: PortName,
    pub caller: Caller,
    pub actor: Actor,
    pub me: Option<String>,
    meter: Arc<Mutex<Vec<MeterRow>>>,
    reports: Vec<Report>,
    /// The scope it acts with: its own for `Ours`, its token's for `Given`.
    pub scope: Option<Scope>,
    told_signed_out: bool,
    /// At or past it, a call answers a timeout with no request.
    deadline: Option<At>,
    /// The project's id its site is pinned to, if pinned.
    pin: Option<ProjectId>,
    /// A write of it found the project's id to be the pinned one, so its
    /// later writes ask no more.
    confirmed: bool,
}

/// What a call of a handle knows besides the world's state.
pub(crate) struct Ctx {
    pub now: At,
    pub realm: Realm,
    pub me: Option<String>,
    /// A person's handle below `Write` standing: it edits its own alone.
    pub below_write: bool,
    /// The scope the handle acts with, if the factory's.
    pub scope: Option<Scope>,
    /// The handle is the factory's own (`Actor::Ours`): the one handle
    /// `BlueprintWrites::edit_comment` edits through.
    pub ours: bool,
    /// What the blueprint and code host reads do not tell this handle.
    pub untold: Vec<crate::Untold>,
}

impl Ctx {
    /// `Forbidden` where a person below `Write` standing edits what
    /// another account wrote.
    pub fn own(&self, s: &State, author: Option<&Account>) -> Got<()> {
        if self.below_write && author.map(|a| &a.login) != Some(&self.me(s).login) {
            return Err(Outcome::Forbidden);
        }
        Ok(())
    }

    /// `Forbidden` unless the handle is the factory's own (`Actor::Ours`)
    /// and the factory's account wrote it, known by its id, at every
    /// standing: what `BlueprintWrites::edit_comment` edits. No author, or
    /// one with no id, is `Forbidden` too, and so is every comment through
    /// any other handle (the operator's, a person's, a given token's), the
    /// factory's comment as well.
    pub fn authored(&self, s: &State, author: Option<&Account>) -> Got<()> {
        if !self.ours {
            return Err(Outcome::Forbidden);
        }
        let ours = self.me(s).id;
        match author.and_then(|a| a.id.as_ref()) {
            Some(id) if ours.as_ref() == Some(id) => Ok(()),
            _ => Err(Outcome::Forbidden),
        }
    }

    /// `Forbidden` where a cycle's ticket or blueprint write carries more
    /// than text (`bare` false): a marker, a mark, a kind, a priority, a
    /// target or a parent. Its relay passes a title, a body and an item
    /// alone.
    pub fn text_alone(&self, bare: bool) -> Got<()> {
        if !bare && matches!(self.scope, Some(Scope::Cycle | Scope::CycleMerge)) {
            return Err(Outcome::Forbidden);
        }
        Ok(())
    }

    /// The handle's account in its realm. A handle with none writes
    /// nothing, so a write asks for it after `allowed` let it be made.
    pub fn me(&self, s: &State) -> Account {
        s.account(self.me.as_deref().unwrap_or(FACTORY), self.realm)
    }

    /// Record a write the world applied.
    pub fn wrote(&self, s: &mut State, what: Write) {
        let by = self.me(s);
        s.wrote.push(super::Wrote { by, what });
    }
}

impl Handle {
    /// Count one call in the meter, run it over the world, and keep its
    /// outcome for the reports.
    pub fn run<T>(&mut self, pool: Pool, f: impl FnOnce(&mut State, &Ctx) -> Got<T>) -> Got<T> {
        if let Some(o) = self.past_deadline() {
            self.report(o.clone());
            return Err(o);
        }
        self.meter_call(pool);
        let answer = {
            let mut s = self.world.lock();
            s.sent.push(self.actor.clone());
            let ctx = self.ctx(&s);
            match self.stopped(&s) {
                Some(o) => Err(o),
                None => f(&mut s, &ctx),
            }
        };
        self.signed_out_once(&answer);
        if let Err(o) = &answer {
            self.report(o.clone());
        }
        answer
    }

    /// A write, checked as the site checks it: by the actor's scope and
    /// standing, then by an archived project's `Refused(ReadOnly)`.
    pub fn write<T>(&mut self, op: Op, f: impl FnOnce(&mut State, &Ctx) -> Got<T>) -> Got<T> {
        self.confirm_pin()?;
        let actor = self.actor.clone();
        let scope = self.scope;
        self.run(Pool::Writes, move |s, ctx| {
            allowed(&actor, scope, op)?;
            if ctx.below_write && !below_write_may(op) {
                return Err(Outcome::Forbidden);
            }
            if s.archived {
                return Err(Outcome::Refused(Refusal::ReadOnly));
            }
            f(s, ctx)
        })
    }

    /// A pinned handle's first write asks the project's id, one read, and
    /// goes on only where it is the pinned one; where it is not, the write
    /// is `Unread(Inconsistent)` and nothing is sent, and the next write
    /// asks again. A failed question is its own outcome. A push remote
    /// asks it too.
    pub(crate) fn confirm_pin(&mut self) -> Got<()> {
        let Some(pin) = self.pin.clone() else {
            return Ok(());
        };
        if self.confirmed {
            return Ok(());
        }
        let id = self.run(Pool::Calls, |s, _| Ok(s.project_id.clone()))?;
        if id != pin {
            let refused = Outcome::Unread(Unread::Inconsistent);
            self.report(refused.clone());
            return Err(refused);
        }
        self.confirmed = true;
        Ok(())
    }

    fn ctx(&self, s: &State) -> Ctx {
        let below_write = matches!(self.actor, Actor::Person(_))
            && self.me.as_deref().is_some_and(|login| {
                s.accounts
                    .iter()
                    .find(|a| a.login == login)
                    .is_none_or(|a| a.standing < Standing::Write)
            });
        Ctx {
            now: self.world.now(),
            realm: self.realm,
            me: self.me.clone(),
            below_write,
            scope: self.scope,
            ours: matches!(self.actor, Actor::Ours(_)),
            untold: s.untold_of(&self.actor),
        }
    }

    /// What the site answers every call of this handle, whatever it asks:
    /// a credential the site forgot is `SignedOut`, an anonymous read of a
    /// private project or a ticket of a tracker turned off `NotFound`.
    fn stopped(&self, s: &State) -> Option<Outcome> {
        let gone = match &self.actor {
            Actor::Person(key) => !s.persons.iter().any(|(k, _)| k == key),
            Actor::Deploy(key) => !s.deploys.iter().any(|(k, _)| k == key),
            Actor::Given(key) => !s.given.iter().any(|(k, _, _)| k == key),
            _ => false,
        };
        if gone {
            Some(Outcome::SignedOut)
        } else if (matches!(self.actor, Actor::Anonymous) && !s.public)
            || (self.port == PortName::Tickets && !s.tracker_on)
        {
            Some(Outcome::NotFound)
        } else {
            None
        }
    }

    /// `Forbidden` with no request where an anonymous handle asks identity
    /// about itself or the project: it has no account to ask about.
    fn anonymous_may(&mut self, op: IdentityOp) -> Got<()> {
        let answer = allowed(&self.actor, self.scope, Op::Identity(op));
        if let Err(o) = &answer {
            self.report(o.clone());
        }
        answer
    }

    /// A person's handle signed out tells the keyring once.
    fn signed_out_once<T>(&mut self, answer: &Got<T>) {
        if let (Err(Outcome::SignedOut), Actor::Person(key)) = (answer, &self.actor) {
            if !self.told_signed_out {
                self.told_signed_out = true;
                crate::Keyring::signed_out(&self.world, key);
            }
        }
    }

    /// A read of several things, each with its own answer.
    pub fn each<K: Clone, T>(
        &mut self,
        keys: &[K],
        mut f: impl FnMut(&mut State, &Ctx, &K) -> Got<T>,
    ) -> Vec<(K, Got<T>)> {
        if let Some(o) = self.past_deadline() {
            self.report(o.clone());
            return keys.iter().map(|k| (k.clone(), Err(o.clone()))).collect();
        }
        self.meter_call(Pool::Calls);
        let answers: Vec<(K, Got<T>)> = {
            let mut s = self.world.lock();
            s.sent.push(self.actor.clone());
            let ctx = self.ctx(&s);
            let stopped = self.stopped(&s);
            keys.iter()
                .map(|k| match &stopped {
                    Some(o) => (k.clone(), Err(o.clone())),
                    None => (k.clone(), f(&mut s, &ctx, k)),
                })
                .collect()
        };
        for (_, a) in &answers {
            if let Err(o) = a {
                self.report(o.clone());
            }
        }
        answers
    }

    /// The timeout a call past the handle's deadline answers, with no
    /// request and nothing metered.
    fn past_deadline(&self) -> Option<Outcome> {
        self.deadline
            .is_some_and(|d| self.world.now() >= d)
            .then_some(Outcome::Unavailable {
                why: crate::Passing::Timeout,
                sent: crate::Sent::No,
            })
    }

    fn meter_call(&self, pool: Pool) {
        let mut meter = lock(&self.meter);
        match meter
            .iter_mut()
            .find(|r| r.caller == self.caller && r.port == self.port && r.pool == pool)
        {
            Some(row) => {
                row.calls += 1;
                row.points += 1;
            }
            None => meter.push(MeterRow {
                caller: self.caller,
                port: self.port,
                pool,
                calls: 1,
                points: 1,
            }),
        }
    }

    fn report(&mut self, outcome: Outcome) {
        match self.reports.iter_mut().find(|r| r.outcome == outcome) {
            Some(r) => r.calls += 1,
            None => self.reports.push(Report {
                port: self.port,
                outcome,
                calls: 1,
            }),
        }
    }

    pub fn project(&self) -> ProjectName {
        self.world.project()
    }
}

/// Whether `spelling` names the account, folded as the fake's site folds
/// a login: case, and for an app `x[bot]` and `app/x` as well as `x`.
fn same_login(a: &AccountRec, spelling: &str) -> bool {
    let lower = spelling.to_ascii_lowercase();
    let name = match a.kind {
        AccountKind::Bot | AccountKind::Ours => {
            let bare = lower.strip_suffix("[bot]").unwrap_or(&lower);
            bare.strip_prefix("app/").unwrap_or(bare).to_string()
        }
        _ => lower,
    };
    a.login.eq_ignore_ascii_case(&name)
}

impl Reports for Handle {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        Ok(std::mem::take(&mut self.reports))
    }
}

impl Cites for Handle {
    fn cite(&self, what: &Cite) -> String {
        fn named<T>(word: &str, r: &Ref<T>, here: impl Fn(&T) -> String) -> String {
            match r {
                Ref::Here(t) => format!("{word} {}", here(t)),
                Ref::Elsewhere { project, item } => {
                    format!("{word} {} of {}", item.as_str(), project.as_str())
                }
            }
        }
        match what {
            Cite::Ticket(r) => named("ticket", r, key_text),
            Cite::Blueprint(r) => named("blueprint", r, |n| n.get().to_string()),
            Cite::Change(r) => named("change", r, |n| n.get().to_string()),
            Cite::Account(login) => format!("account {}", login.as_str()),
            Cite::Marker(m) => match marker_text(m) {
                text if text.is_empty() => text,
                text => format!("`{text}`"),
            },
            Cite::Mark(m) => match mark_name(m) {
                name if name.is_empty() => name,
                name => format!("`{name}`"),
            },
        }
    }

    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.link_of(what)
    }
}

impl Handle {
    /// Where a person opens what a cite names: an item of this project
    /// whether or not the world holds it, as its own read gives it.
    pub(crate) fn link_of(&self, what: &Cite) -> Option<WebLink> {
        let s = self.world.lock();
        match what {
            Cite::Ticket(Ref::Here(k)) => Some(s.ticket_link(k)),
            Cite::Blueprint(Ref::Here(no)) => Some(s.blueprint_link(*no)),
            Cite::Change(Ref::Here(no)) => Some(s.change_link(*no)),
            Cite::Account(login) => Some(web(&format!("u/{}", escaped(login.as_str())))),
            _ => None,
        }
    }
}

/// The text a person types to make a marker on the fake: the marker as
/// Rust writes it for debugging, such as `HoldCleared`; `""` for one that is
/// not writable. The fake reads no marker from text, so it is never live.
pub fn marker_text(marker: &crate::Marker) -> String {
    if marker.writable() {
        format!("{marker:?}")
    } else {
        String::new()
    }
}

/// The fake's word for a mark: its group and its name, lower case, such as
/// `act:approve` or `mark:epic`; a project's own mark by its name; `""` for a word this
/// copy does not know.
pub(crate) fn mark_name(mark: &crate::Mark) -> String {
    use crate::{Act, Choice, Mark, State};
    let word = |group: &str, w: String| format!("{group}:{}", w.to_ascii_lowercase());
    match mark {
        Mark::Act(Act::Unknown)
        | Mark::State(State::Unknown)
        | Mark::Choice(Choice::Unknown)
        | Mark::Unknown => String::new(),
        Mark::Act(a) => word("act", format!("{a:?}")),
        Mark::State(s) => word("state", format!("{s:?}")),
        Mark::Choice(c) => word("choice", format!("{c:?}")),
        Mark::Epic => word("mark", "Epic".into()),
        Mark::Project(name) => name.as_str().into(),
    }
}

/// The host of every link the fake gives.
const FAKE_HOST: &str = "https://fake.test/";

/// The items the fake's own words name: links in its own form,
/// `https://fake.test/<project>/{t,c}/<key>`, and the fake's own cites,
/// `ticket <key>` and `change <n>`, each naming another project where
/// ` of <project>` follows it. A name inside a code span names nothing:
/// the text is read whole, and what stands between two backticks is
/// code.
pub(crate) fn names_in(project: &ProjectName, text: &str) -> Vec<Named> {
    let mut found: Vec<Named> = Vec::new();
    let mut base = 0usize;
    let mut outside = true;
    for part in text.split('`') {
        if outside {
            links(project, part, base, &mut found);
            cites(project, part, base, &mut found);
        }
        base += part.len() + 1;
        outside = !outside;
    }
    found.sort_by_key(|n| n.at);
    found
}

/// The bytes of a key, a project name or a token: ASCII letters, digits
/// and `.` `_` `:` `/` `-`, what a fake link or cite carries.
fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'/' | b'-')
}

/// The length of the token that stands at the start of `text`.
fn token_end(text: &str) -> usize {
    text.bytes().take_while(|b| name_byte(*b)).count()
}

/// An item number as the fake writes it: digits with no leading zero.
fn number(s: &str) -> Option<NonZeroU64> {
    if s.is_empty() || s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// A ticket key as the fake writes it: a number, or a key of `KeyText`'s
/// rule.
fn ticket_key(s: &str) -> Option<TicketKey> {
    if let Some(n) = number(s) {
        return Some(TicketKey::Number(n));
    }
    KeyText::new(s).ok().map(TicketKey::Key)
}

/// The links of `part`, each found in `part` at `base` bytes from the
/// start of the text.
fn links(project: &ProjectName, part: &str, base: usize, found: &mut Vec<Named>) {
    let mut at = 0usize;
    while let Some(i) = part[at..].find(FAKE_HOST) {
        let start = at + i;
        let rest = &part[start + FAKE_HOST.len()..];
        let end = token_end(rest);
        let whole = &rest[..end];
        let mut segs = whole.splitn(4, '/');
        let (Some(owner), Some(repo), Some(kind), Some(key)) =
            (segs.next(), segs.next(), segs.next(), segs.next())
        else {
            at = start + 1;
            continue;
        };
        let item = match kind {
            "t" => ticket_key(key).map(Item::Ticket),
            "c" => number(key).map(|n| Item::Change(ChangeNo::from(n))),
            _ => None,
        };
        match (item, WebLink::new(format!("{FAKE_HOST}{whole}")).ok()) {
            (Some(item), Some(link)) => {
                let name = ProjectName::new(format!("{owner}/{repo}"));
                let here = name == *project;
                found.push(Named::new(
                    name,
                    here,
                    item,
                    link,
                    (base + start) as u32,
                    (FAKE_HOST.len() + end) as u32,
                ));
                at = start + FAKE_HOST.len() + end;
            }
            _ => at = start + 1,
        }
    }
}

/// The cites of `part`, each found in `part` at `base` bytes from the
/// start of the text.
fn cites(project: &ProjectName, part: &str, base: usize, found: &mut Vec<Named>) {
    for (word, kind) in [("ticket ", "t"), ("change ", "c")] {
        let mut at = 0usize;
        while let Some(i) = part[at..].find(word) {
            let start = at + i;
            let rest = &part[start + word.len()..];
            let end = token_end(rest);
            let token = &rest[..end];
            let item = match kind {
                "t" => ticket_key(token).map(Item::Ticket),
                _ => number(token).map(|n| Item::Change(ChangeNo::from(n))),
            };
            let (name, said) = match rest[end..].strip_prefix(" of ") {
                Some(tail) if token_end(tail) > 0 => {
                    let e = token_end(tail);
                    (ProjectName::new(&tail[..e]), 4 + e)
                }
                _ => (project.clone(), 0),
            };
            let link = WebLink::new(format!("{FAKE_HOST}{}/{kind}/{token}", name.as_str())).ok();
            match (item, link) {
                (Some(item), Some(link)) => {
                    let here = name == *project;
                    let len = word.len() + end + said;
                    found.push(Named::new(
                        name,
                        here,
                        item,
                        link,
                        (base + start) as u32,
                        len as u32,
                    ));
                    at = start + len;
                }
                _ => at = start + word.len(),
            }
        }
    }
}

/// A ticket list's filter as the fake's page words it: each field it
/// sets, in the field's order, and nothing else.
fn filter_words(filter: &Filter) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(open) = filter.open {
        parts.push(format!("open={open}"));
    }
    for mark in &filter.carrying {
        let word = mark_name(mark);
        if !word.is_empty() {
            parts.push(format!("carrying={}", escaped(&word)));
        }
    }
    for mark in &filter.carrying_any {
        let word = mark_name(mark);
        if !word.is_empty() {
            parts.push(format!("carrying-any={}", escaped(&word)));
        }
    }
    if let Some(kind) = &filter.kind {
        parts.push(format!("kind={}", escaped(&format!("{kind:?}"))));
    }
    if let Some(target) = &filter.target {
        parts.push(format!("target={}", escaped(target.as_str())));
    }
    for (word, key) in [
        ("blocker", &filter.blocker),
        ("part", &filter.part),
        ("mention", &filter.mention),
    ] {
        if let Some(key) = key {
            parts.push(format!("{word}={}", escaped(&key_text(key))));
        }
    }
    parts.join("&")
}

/// Each writable marker's own word, as `marker_text` begins its text.
const MARKER_FORMS: &[&str] = &[
    "Blocked {",
    "Declined {",
    "Finish(",
    "HoldCleared",
    "LastAttempt(",
    "Link {",
    "Millwright(",
    "Park(",
    "Project {",
    "Question {",
    "TicketOf(",
];

/// Whether a text holds a marker of ours: any text that holds the
/// marker's own form, in the fake's words for it. The fake reads no
/// marker back from a text, so this is a plain search; it says true more
/// than it must, which is the safe side of the check.
pub(crate) fn holds_marker(text: &str) -> bool {
    MARKER_FORMS.iter().any(|form| text.contains(form))
}

impl Identity for Handle {
    fn me(&mut self) -> Got<Account> {
        self.anonymous_may(IdentityOp::Me)?;
        self.run(Pool::Calls, |s, ctx| match &ctx.me {
            Some(login) => Ok(s.account(login, ctx.realm)),
            None => Err(Outcome::NotFound),
        })
    }

    fn standing(&mut self, who: &crate::AccountId) -> Got<Standing> {
        self.anonymous_may(IdentityOp::Standing)?;
        self.run(Pool::Calls, |s, ctx| {
            s.login_of(who, ctx.realm)
                .map(|a| a.standing)
                .ok_or(Outcome::NotFound)
        })
    }

    fn account_by_login(&mut self, login: &Login) -> Got<Account> {
        self.run(Pool::Calls, |s, ctx| {
            let found = s
                .accounts
                .iter()
                .find(|a| same_login(a, login.as_str()) && !a.organisation)
                .map(|a| a.login.clone())
                .ok_or(Outcome::NotFound)?;
            Ok(s.account(&found, ctx.realm))
        })
    }

    /// The code host's own fact, where this identity is the code host's.
    fn public(&mut self) -> Got<bool> {
        if self.realm != Realm::CodeHost {
            return Err(Outcome::Refused(Refusal::Unsupported));
        }
        self.run(Pool::Calls, |s, _| Ok(s.public))
    }

    fn assignable(&mut self, who: &crate::AccountId) -> Got<bool> {
        self.anonymous_may(IdentityOp::Assignable)?;
        self.run(Pool::Calls, |s, ctx| {
            s.login_of(who, ctx.realm)
                .map(|a| a.assignable)
                .ok_or(Outcome::NotFound)
        })
    }
}

/// A link on the fake's site.
pub(crate) fn web(path: &str) -> WebLink {
    WebLink::new(format!("https://fake.test/{path}"))
        .unwrap_or_else(|_| WebLink::new("https://fake.test/").expect("a fixed link"))
}

/// A text as a link may carry it: letters and digits as they are, every
/// other byte as `%` and two hex digits.
pub(crate) fn escaped(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// A ticket's key as text: its number, or its key.
pub(crate) fn key_text(key: &TicketKey) -> String {
    match key {
        TicketKey::Number(n) => n.to_string(),
        TicketKey::Key(k) => k.as_str().to_string(),
    }
}

/// The order of a ticket list's ties: numbers before keys, each in order.
pub(crate) fn key_order(key: &TicketKey) -> (u8, u64, String) {
    match key {
        TicketKey::Number(n) => (0, n.get(), String::new()),
        TicketKey::Key(k) => {
            let n = k
                .as_str()
                .rsplit('-')
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(u64::MAX);
            (1, n, k.as_str().to_string())
        }
    }
}

/// The list, whole up to its bound, or `Unread(Cut)` past it.
pub(crate) fn whole<T>(items: Vec<T>, bound: Bound) -> Got<Whole<T>> {
    if items.len() > bound.get() as usize {
        Err(Outcome::Unread(Unread::Cut))
    } else {
        Ok(Whole::new(items))
    }
}

/// A list a port gives whole with no bound of the caller's: whole up to
/// `ALL_MAX`, as an adapter pages it, or `Unread(Cut)` past it.
pub(crate) fn whole_kept<T>(items: Vec<T>) -> Got<Whole<T>> {
    whole(items, ALL_MAX)
}

/// As much of a list, oldest first, as a window takes.
pub(crate) fn window<T: Clone>(items: &[T], w: Window) -> Got<Took<T>> {
    match w {
        Window::Whole(bound) => Ok(Took {
            items: whole(items.to_vec(), bound)?.into_items(),
            more: false,
        }),
        Window::Last(n) => {
            let n = n.get() as usize;
            let skip = items.len().saturating_sub(n);
            Ok(Took {
                items: items[skip..].to_vec(),
                more: skip > 0,
            })
        }
    }
}

/// The first `n` of a list in its order, with `more`.
pub(crate) fn first<T>(mut items: Vec<T>, n: u32) -> Took<T> {
    let n = n as usize;
    let more = items.len() > n;
    items.truncate(n);
    Took { items, more }
}

/// A text cut to `CUT_TEXT` characters, as `Depth::Cut` reads it.
pub(crate) fn cut(text: &str) -> String {
    text.chars().take(CUT_TEXT).collect()
}

/// A revision as the ports carry it.
pub(crate) fn revision(n: u64) -> Revision {
    Revision::new(format!("r{n}"))
}

/// A comment as the ports read it, its text cut when `cut_text`.
pub(crate) fn comment(c: &CommentRec, cut_text: bool) -> Comment {
    Comment {
        id: c.id.clone(),
        author: c.author.clone(),
        editor: c.editor.clone(),
        created: c.created,
        edited: c.edited,
        body: if cut_text {
            cut(&c.body)
        } else {
            c.body.clone()
        },
        markers: c.markers.clone(),
        revision: revision(c.revision),
        raw: if cut_text { None } else { c.raw.clone() },
        link: c.link.clone(),
    }
}

/// The comments of an item, not deleted, oldest first.
pub(crate) fn comments_of(s: &State, ids: &[CommentId], cut_text: bool) -> Vec<Comment> {
    ids.iter()
        .filter_map(|id| s.comment_at(id))
        .map(|at| &s.comments[at])
        .filter(|c| !c.gone)
        .map(|c| comment(c, cut_text))
        .collect()
}

/// The comments a depth takes, oldest first.
pub(crate) fn comments_at_depth(s: &State, ids: &[CommentId], depth: Depth) -> Got<Took<Comment>> {
    match depth {
        Depth::Cut { notes } => {
            let all = comments_of(s, ids, true);
            let skip = all.len().saturating_sub(usize::from(notes));
            Ok(Took {
                more: skip > 0,
                items: all.into_iter().skip(skip).collect(),
            })
        }
        Depth::Last { notes } => window(&comments_of(s, ids, false), Window::Last(notes)),
        Depth::All => window(&comments_of(s, ids, false), Window::Whole(ALL_MAX)),
    }
}

/// A blueprint as the ports read it.
pub(crate) fn blueprint(s: &State, item: &ItemRec, depth: Depth) -> Got<Blueprint> {
    let no = item.blueprint.ok_or(Outcome::NotFound)?;
    Ok(Blueprint {
        no,
        title: item.title.clone(),
        body: item.text.clone(),
        raw: item.raw_text(true),
        open: item.open,
        author: item.author.clone(),
        author_relation: s.relation_of(item.author.as_ref()),
        editor: item.editor.clone(),
        created: item.created,
        edited: item.edited,
        revision: revision(item.revision),
        markers: item.markers.clone(),
        comments: comments_at_depth(s, &item.comments, depth)?,
        link: s.blueprint_link(no),
    })
}

/// A ticket's fields, None for an item that is not a ticket. A named
/// mark the board answers with no id: `need_ids` is the board's own
/// read asking, as the site's board read does and its other reads do
/// not (#4050). There the mark is refused, Err for the item; here the
/// read takes the label and holds no id for it, as the site's other
/// reads parse such an answer with the mark left out of `marks_held`.
pub(crate) fn digest(s: &State, item: &ItemRec, need_ids: bool) -> Got<Option<TicketDigest>> {
    let key = match item.ticket.clone() {
        Some(key) => key,
        None => return Ok(None),
    };
    let state = match (&item.open, &item.reason) {
        (true, _) => crate::TicketState::Open,
        (false, reason) => {
            crate::TicketState::Closed(reason.clone().unwrap_or(crate::CloseReason::Done))
        }
    };
    let target = item.target.as_ref().map(|id| {
        let held = s.targets.iter().find(|t| t.id == *id);
        crate::TargetName {
            id: id.clone(),
            title: held.map(|t| t.title.clone()).unwrap_or_default(),
            open: held.map(|t| t.open),
            due: held.and_then(|t| t.due),
        }
    });
    let holder = s.items.iter().find(|i| i.parts.contains(&key));
    let parent = holder.and_then(|i| i.ticket.clone()).map(Ref::Here);
    // The parent's own id where the holder has one: absent is allowed.
    let parent_stable_id = holder.and_then(|i| i.stable.clone());
    let mut marks_held: Vec<MarkHeld> = Vec::new();
    for m in &item.marks {
        let name = mark_name(m);
        if name.is_empty() {
            continue;
        }
        match s.board_id_of(&name) {
            Some(id) => marks_held.push(MarkHeld::new(m.clone(), id)),
            None if need_ids => return Err(Outcome::Unread(Unread::Malformed)),
            None => {}
        }
    }
    let link = s.ticket_link(&key);
    Ok(Some(TicketDigest {
        url: Some(link.clone()),
        stable_id: item.stable.clone(),
        link,
        parent,
        key,
        title: item.title.clone(),
        state,
        kind: item.kind.clone(),
        priority: item.priority,
        marks: item.marks.clone(),
        labels: labels(item),
        marks_held,
        target,
        author: item.author.clone(),
        author_relation: s.relation_of(item.author.as_ref()),
        parent_stable_id,
        created: item.created,
        updated: item.updated,
        revision: revision(item.revision),
    }))
}

/// A ticket's label names in the order they were put on: each mark by
/// its name (`mark_name`), and each name `World::label` put on among
/// them where it was put on. `ItemRec` holds a name once.
fn labels(item: &ItemRec) -> Vec<String> {
    let marks: Vec<String> = item.marks.iter().map(mark_name).collect();
    let raw = |n: usize| {
        (item.labels.iter())
            .filter(|(after, _)| *after == n)
            .map(|(_, name)| name.clone())
            .collect::<Vec<_>>()
    };
    let mut out = raw(0);
    for (n, name) in marks.iter().enumerate() {
        if !name.is_empty() {
            out.push(name.clone());
        }
        out.extend(raw(n + 1));
    }
    out
}

/// Tickets in list order: oldest filed first, ties broken by key.
pub(crate) fn list_order(digests: &mut [TicketDigest]) {
    digests.sort_by_key(|d| (d.created, key_order(&d.key)));
}

/// Do the words all stand in the text, ASCII case folded? No word matches
/// everything.
pub(crate) fn matches(words: &str, text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    let mut any = false;
    for w in words.split_whitespace() {
        any = true;
        if !text.contains(&w.to_ascii_lowercase()) {
            return false;
        }
    }
    any
}

/// A body as a port method takes it: the text, never a sum.
pub(crate) fn text_of(body: &crate::Body) -> Got<&str> {
    match body {
        crate::Body::Text(t) => Ok(t),
        crate::Body::Summed(_) => Err(Outcome::Refused(Refusal::Invalid)),
    }
}

/// `Refused(Invalid)` when a marker of a write may not be written.
pub(crate) fn writable(markers: &[Marker]) -> Got<()> {
    if markers.iter().all(Marker::writable) {
        Ok(())
    } else {
        Err(Outcome::Refused(Refusal::Invalid))
    }
}

/// `Refused(Invalid)` for a mark this copy does not know.
pub(crate) fn known_mark(mark: &crate::Mark) -> Got<()> {
    if *mark == crate::Mark::Unknown {
        Err(Outcome::Refused(Refusal::Invalid))
    } else {
        Ok(())
    }
}

/// Apply a `MarkerEdit`: a marker set replaces a readable one of its kind
/// and key, or is added at the end; one named in `drop` is taken off; an
/// unreadable or bare marker is kept where it stands.
pub(crate) fn edit_markers(markers: &mut Vec<Marker>, edit: &MarkerEdit) {
    let readable = |m: &Marker| !matches!(m, Marker::Unreadable { .. } | Marker::Bare { .. });
    markers.retain(|m| {
        !(readable(m)
            && edit
                .drop
                .iter()
                .any(|(k, key)| m.kind() == *k && m.key() == *key))
    });
    for set in &edit.set {
        match markers
            .iter()
            .position(|m| readable(m) && m.kind() == set.kind() && m.key() == set.key())
        {
            Some(at) => markers[at] = set.clone(),
            None => markers.push(set.clone()),
        }
    }
}

/// The world holds no blueprint of this number.
pub(crate) fn no_blueprint(s: &State, no: BlueprintNo) -> Got<usize> {
    s.blueprint_at(no).ok_or(Outcome::NotFound)
}
