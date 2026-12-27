//! `World`: the in-memory site the fakes share, its builders, its clock and
//! what was written to it.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use super::spec::{BlueprintSpec, ChangeSpec, TicketSpec};
use super::state::{
    lock, nz, split_key, AccountRec, ChangeRec, CommitRec, Layout, ReleaseRec, State,
};

/// The rows the credential port reads, and the port over them. Beside
/// this file, named for the port it answers.
#[path = "credential.rs"]
mod credential;
pub use credential::{FAKE_APP, FAKE_CLIENT, FAKE_KEY};

use serde::{Deserialize, Serialize};

use crate::{
    Account, AccountId, AccountKind, Actor, At, BlueprintNo, Branch, ChangeEvent, ChangeHappened,
    ChangeNo, ChangeState, Check, CommentId, CommitId, DeployCredential, Edit, Got, Keyring, Kind,
    Links, Mark, MarkId, Mergeable, PersonKey, ProjectId, ProjectName, Realm, Release, RepoPath,
    Run, Scope, Secret, SetupCode, SignInCode, Standing, Tag, TagName, Target, TargetId, TicketKey,
    Token, Write,
};

/// A status tehas posts on a commit, as a plugin's hook does. The fake's
/// own: the ports no longer carry a status write. `link` is the one
/// `web-link` a port takes: shown beside the status, never called.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Status {
    /// Its name. The newest status of a name on a commit wins.
    pub name: String,
    /// Its state.
    pub state: StatusState,
    /// One line about it.
    pub about: String,
    /// A link shown beside it, never called.
    pub link: Option<crate::WebLink>,
}

/// The state of a status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StatusState {
    /// Not finished.
    Pending,
    /// Passed.
    Passed,
    /// Failed.
    Failed,
    /// Ended in error.
    Errored,
}

/// The login of the factory's own account in a `World`.
pub const FACTORY: &str = "factory";
/// The id of the factory's own account in every realm of a `World`, a
/// decimal as a code host's bot id is, so a host that knows the bot id
/// can tell the account from a component's word.
pub const FACTORY_ID: u64 = 4242;
/// The login of the operator's own account in a `World`.
pub const OPERATOR: &str = "operator";
/// The prefix of a ticket's key in a split world: `PROJ-7`.
pub const KEY_PREFIX: &str = "PROJ-";

/// A clock the test sets and moves, or one that follows a clock the test
/// gives. The fakes read it; nothing reads the system's.
#[derive(Debug, Clone)]
pub struct Clock(Arc<Mutex<Time>>);

/// Where a clock's time comes from.
#[derive(Debug, Clone, Copy)]
enum Time {
    Still(At),
    Follows(fn() -> At),
}

impl Time {
    fn now(self) -> At {
        match self {
            Time::Still(at) => at,
            Time::Follows(clock) => clock(),
        }
    }
}

impl Clock {
    /// A clock that reads `at` until moved.
    pub fn new(at: At) -> Self {
        Self(Arc::new(Mutex::new(Time::Still(at))))
    }

    /// A clock that reads `clock` at each read. Set or moved, it stands
    /// still from there.
    pub fn following(clock: fn() -> At) -> Self {
        Self(Arc::new(Mutex::new(Time::Follows(clock))))
    }

    /// The time it reads.
    pub fn now(&self) -> At {
        lock(&self.0).now()
    }

    /// Set it to `at`.
    pub fn set(&self, at: At) {
        *lock(&self.0) = Time::Still(at);
    }

    /// Move it on by `secs` seconds.
    pub fn advance(&self, secs: i64) {
        let mut time = lock(&self.0);
        *time = Time::Still(At::new(time.now().secs() + secs));
    }
}

/// One write the fake applied, in our words, and the account it was made
/// as: what a test asserts in place of a site's request.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Wrote {
    /// The account the write was made as.
    pub by: Account,
    /// The write.
    pub what: Write,
}

/// An in-memory site: tickets, blueprints, changes, comments with editors,
/// tags, releases, accounts with ids and standing, targets, kinds, links,
/// and a clock the test moves. Cloned, it is the same world.
#[derive(Debug, Clone)]
pub struct World {
    pub(crate) state: Arc<Mutex<State>>,
    /// The rows of the credential port: the App, its installations,
    /// its codes and its minted tokens, made with the world and empty.
    pub(crate) credential: Arc<Mutex<credential::CredRows>>,
    /// How many times a site of this world has been asked to name items in
    /// a text, and to answer a page: the pure readings a caller owes the
    /// site, counted so a law can say the site was asked once for a list.
    pub(crate) names_asks: Arc<AtomicU32>,
    pub(crate) page_asks: Arc<AtomicU32>,
    clock: Clock,
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

/// The accounts of items, of their events and of their edits.
fn on_items(items: &mut [super::state::ItemRec]) -> impl Iterator<Item = &mut Option<Account>> {
    items.iter_mut().flat_map(|i| {
        let events = i.history.iter_mut().map(|e| &mut e.by);
        let edits = i.body_edits.iter_mut().map(|e| &mut e.by);
        [&mut i.author, &mut i.editor]
            .into_iter()
            .chain(events)
            .chain(edits)
    })
}

/// The accounts of changes and of their events.
fn on_changes(
    changes: &mut [super::state::ChangeRec],
) -> impl Iterator<Item = &mut Option<Account>> {
    changes.iter_mut().flat_map(|c| {
        [&mut c.author]
            .into_iter()
            .chain(c.events.iter_mut().map(|e| &mut e.by))
    })
}

impl World {
    /// A world where every ticket is its own blueprint: `same_item`.
    pub fn new() -> Self {
        Self::same_item()
    }

    /// Every ticket its own blueprint, one number space for tickets,
    /// blueprints and changes.
    pub fn same_item() -> Self {
        Self::of(Layout::SameItem)
    }

    /// Tickets keyed `PROJ-n`, blueprints numbered apart from them from
    /// 101, changes apart from blueprints from 501, and links between
    /// tickets and blueprints kept by the world.
    pub fn split() -> Self {
        Self::of(Layout::Split)
    }

    fn of(layout: Layout) -> Self {
        Self {
            state: Arc::new(Mutex::new(State::new(layout))),
            credential: Arc::new(Mutex::new(credential::CredRows::default())),
            names_asks: Arc::new(AtomicU32::new(0)),
            page_asks: Arc::new(AtomicU32::new(0)),
            clock: Clock::new(At::new(1_000_000)),
        }
    }

    /// How many times a site of this world has named items in a text.
    pub fn names_asks(&self) -> u32 {
        self.names_asks.load(Ordering::Relaxed)
    }

    /// How many times a site of this world has answered a page.
    pub fn page_asks(&self) -> u32 {
        self.page_asks.load(Ordering::Relaxed)
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// The world's clock.
    pub fn clock(&self) -> Clock {
        self.clock.clone()
    }

    /// The time the world's clock reads.
    pub fn now(&self) -> At {
        self.clock.now()
    }

    /// Set the world's clock.
    pub fn set_now(&self, at: At) {
        self.clock.set(at);
    }

    /// Move the world's clock on by `secs` seconds.
    pub fn advance(&self, secs: i64) {
        self.clock.advance(secs);
    }

    /// `CodeHost::delta` holds back what is made from now on: it stops
    /// before the first such change or comment with `more`, and gives none
    /// where nothing came before it, until `give_changes`.
    pub fn hold_changes(&self) {
        let mut s = self.lock();
        s.held_from = Some(s.seq + 1);
    }

    /// `CodeHost::delta` holds nothing back any more.
    pub fn give_changes(&self) {
        self.lock().held_from = None;
    }

    /// The three deltas hold back what is touched from now on, as a site does
    /// in the seconds after it, until `minute_over`.
    pub fn hold_touched(&self) {
        let mut s = self.lock();
        s.touched_from = Some(s.seq + 1);
    }

    /// The minute after the last touch is over: the deltas give it.
    pub fn minute_over(&self) {
        self.lock().touched_from = None;
    }

    /// `CodeHost::delta` goes on past change `no` where it meets it: that read
    /// and the next `reads - 1` that get to the end of the list say `more`
    /// and do not give it, its number stands in the cursor, and the read after
    /// them gives it.
    pub fn give_change_late(&self, no: u64, reads: u32) {
        self.lock().late.push((no, reads));
    }

    /// The cursors of the deltas are `len` bytes long from now on. One that
    /// lost a byte on its way names no place: the read is refused.
    pub fn long_cursors(&self, len: usize) {
        self.lock().cursor_len = len;
    }

    /// Every write applied so far, oldest first.
    pub fn wrote(&self) -> Vec<Wrote> {
        self.lock().wrote.clone()
    }

    /// How many requests its sites have sent: every call that reached
    /// the world and every mint. An answer a site made with no request
    /// (a kept or given token, a token refused before any mint) is not
    /// one.
    pub fn sent(&self) -> u64 {
        self.lock().sent.len() as u64
    }

    /// How many of those requests `actor`'s handles sent.
    pub fn sent_by(&self, actor: &Actor) -> u64 {
        self.lock().sent.iter().filter(|a| *a == actor).count() as u64
    }

    /// What the world holds, as text, without its record of writes and
    /// requests: two worlds that hold the same read the same.
    pub fn held(&self) -> String {
        let mut s = self.lock();
        let wrote = std::mem::take(&mut s.wrote);
        let sent = std::mem::take(&mut s.sent);
        let text = format!("{:?}", *s);
        s.wrote = wrote;
        s.sent = sent;
        text
    }

    /// The project's name, as the world's sites name it.
    pub fn project(&self) -> ProjectName {
        self.lock().project.clone()
    }

    /// The project's own id, as `CodeHost::facts` gives it.
    pub fn project_id(&self) -> ProjectId {
        self.lock().project_id.clone()
    }

    /// The project deleted and made again under its name: the name stays
    /// and its id is new, so a site pinned to the old id writes nothing.
    pub fn made_again(&self) {
        let mut s = self.lock();
        let next = format!("{}+", s.project_id.as_str());
        s.project_id = ProjectId::new(next);
    }

    /// The key of ticket `n`: its number where ticket and blueprint are one
    /// item, `PROJ-n` in a split world.
    pub fn key(&self, n: u64) -> TicketKey {
        match self.lock().layout {
            Layout::SameItem => TicketKey::Number(nz(n)),
            Layout::Split => split_key(n),
        }
    }

    /// The same world where each of `logins` is an app's bot, as the site says
    /// of one, in all it has and takes. An account a test gave another id
    /// stays what the test made it.
    pub fn apps(self, logins: &[&str]) -> Self {
        {
            let mut s = self.lock();
            for login in logins {
                let had = s.accounts.iter_mut().find(|a| a.login == *login);
                match had {
                    Some(a) => a.kind = AccountKind::Bot,
                    None => s.add_account(login, AccountKind::Bot, Standing::None),
                }
            }
            let s = &mut *s;
            let ids: Vec<_> = (logins.iter())
                .map(|l| s.id_of(l, Realm::CodeHost))
                .collect();
            let own = |a: &Account| {
                let at = logins.iter().position(|l| *l == a.login.as_str());
                at.is_some_and(|i| {
                    let word = super::state::account_id(logins[i], Realm::CodeHost);
                    a.id.as_ref().is_some_and(|id| *id == word || *id == ids[i])
                })
            };
            for a in (on_items(&mut s.items)
                .chain(on_changes(&mut s.changes))
                .flatten())
            .filter(|a| own(a))
            {
                a.kind = AccountKind::Bot;
            }
        }
        self
    }

    /// The same world whose accounts of the code host carry the user number
    /// `of` gives a login, as a host's do, in every comment, ticket and
    /// change it already has and in all it takes. An id a test gave an account stays.
    pub fn user_ids(self, of: fn(&str) -> u64) -> Self {
        {
            let mut s = self.lock();
            s.user_ids = Some(of);
            let s = &mut *s;
            let given = s
                .comments
                .iter_mut()
                .flat_map(|c| [&mut c.author, &mut c.editor])
                .chain(on_items(&mut s.items))
                .chain(on_changes(&mut s.changes))
                .flatten();
            for a in given.filter(|a| a.login.as_str() != FACTORY) {
                let own = super::state::account_id(a.login.as_str(), Realm::CodeHost);
                if a.id == Some(own) {
                    a.id = Some(crate::AccountId::new(of(a.login.as_str()).to_string()));
                }
            }
        }
        self
    }

    /// An account of the world in a realm, by login.
    pub fn account(&self, login: &str, realm: Realm) -> Account {
        self.lock().account(login, realm)
    }

    /// The commit a branch points at.
    pub fn head(&self, branch: &str) -> Option<CommitId> {
        let name = Branch::new(branch).ok()?;
        self.lock().branch_at(&name)
    }

    /// Tell the keyring of a given token's sign-out the first time it is
    /// seen, never again for the same key.
    pub(crate) fn given_signed_out(&self, key: &PersonKey) {
        if !self.lock().signed_out.contains(key) {
            Keyring::signed_out(self, key);
        }
    }

    /// The keys the world's keyring was told were signed out, in order.
    pub fn signed_out_keys(&self) -> Vec<PersonKey> {
        self.lock().signed_out.clone()
    }

    /// Add or change an account: its kind and standing on the project.
    pub fn with_account(self, login: &str, kind: AccountKind, standing: Standing) -> Self {
        self.lock().add_account(login, kind, standing);
        self
    }

    /// Whether an account can be assigned tickets.
    pub fn assignable(self, login: &str, yes: bool) -> Self {
        self.edit_account(login, |a| a.assignable = yes)
    }

    /// How an account stands to the project, as the items it writes record
    /// it.
    pub fn relation(self, login: &str, relation: crate::Relation) -> Self {
        self.edit_account(login, |a| a.relation = relation)
    }

    /// Make a name an organisation.
    pub fn organisation(self, login: &str) -> Self {
        self.lock()
            .add_account(login, AccountKind::Unknown, Standing::None);
        self.edit_account(login, |a| a.organisation = true)
    }

    fn edit_account(self, login: &str, f: impl FnOnce(&mut AccountRec)) -> Self {
        {
            let mut s = self.lock();
            if !s.accounts.iter().any(|a| a.login == login) {
                s.add_account(login, AccountKind::Person, Standing::Read);
            }
            if let Some(a) = s.accounts.iter_mut().find(|a| a.login == login) {
                f(a);
            }
        }
        self
    }

    /// A signed-in person: the keyring holds a credential under `key`.
    pub fn person(self, key: &str, login: &str) -> Self {
        {
            let mut s = self.lock();
            if !s.accounts.iter().any(|a| a.login == login) {
                s.add_account(login, AccountKind::Person, Standing::Read);
            }
            s.persons.push((PersonKey::new(key), login.to_string()));
        }
        self
    }

    /// A deploy credential under `key`.
    pub fn deploy(self, key: &str, credential: DeployCredential) -> Self {
        self.lock().deploys.push((PersonKey::new(key), credential));
        self
    }

    /// A token of `scope` handed in under `key`, for `Actor::Given`: its
    /// handles may do what `Actor::Ours(scope)` may.
    pub fn given(self, key: &str, scope: Scope, token: Token) -> Self {
        self.lock().given.push((PersonKey::new(key), scope, token));
        self
    }

    /// The site forgets the credential under `key`, a person's, a deploy
    /// one or a given token: every call of its handles answers `SignedOut`.
    pub fn sign_out(&self, key: &PersonKey) {
        let mut s = self.lock();
        s.persons.retain(|(k, _)| k != key);
        s.deploys.retain(|(k, _)| k != key);
        s.given.retain(|(k, _, _)| k != key);
    }

    /// The scope of the token handed in under `key`.
    pub(crate) fn given_scope(&self, key: &PersonKey) -> Option<Scope> {
        let s = self.lock();
        s.given
            .iter()
            .find(|(k, _, _)| k == key)
            .map(|(_, s, _)| *s)
    }

    /// The account id of the person signed in under `key`, in `realm`.
    pub fn person_account(&self, key: &PersonKey, realm: Realm) -> Option<AccountId> {
        let s = self.lock();
        let login = s.persons.iter().find(|(k, _)| k == key)?.1.clone();
        s.account(&login, realm).id
    }

    /// The same world, its project named `project`.
    pub fn named(self, project: &str) -> Self {
        {
            let mut s = self.lock();
            let name = ProjectName::new(project);
            let old = std::mem::replace(&mut s.project, name.clone());
            s.grant_projects.retain(|p| *p != old);
            s.grant_projects.push(name);
        }
        self
    }

    /// The same world, on `clock`, so several worlds read one time.
    pub fn on_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// The same world, private: an anonymous read answers `NotFound`.
    pub fn private(self) -> Self {
        self.lock().public = false;
        self
    }

    /// The same world with the code host's own tracker off: its tickets
    /// answer `NotFound`.
    pub fn tracker_off(self) -> Self {
        self.lock().tracker_on = false;
        self
    }

    /// The same world, archived: every write answers `Refused(ReadOnly)`.
    pub fn archived(self) -> Self {
        self.lock().archived = true;
        self
    }

    /// The same world whose same-item tickets answer their notes as the
    /// item's comments, as the site that wires both faces of one issue
    /// does: the tail window then gives the newest of them.
    pub fn same_item_notes(self) -> Self {
        self.lock().same_item_notes = true;
        self
    }

    /// The same world with `name` as its default branch, at the old
    /// default's head.
    pub fn default_branch(self, name: &str) -> Self {
        {
            let mut s = self.lock();
            if let Ok(branch) = Branch::new(name) {
                let old = s.default_branch.clone();
                if let Some(head) = s.branch_at(&old) {
                    s.set_branch(&branch, head);
                }
                s.default_branch = branch;
            }
        }
        self
    }

    /// A finished sign-in that hands back `code` for `login`, good once.
    pub fn sign_in(self, code: &str, login: &str) -> Self {
        {
            let mut s = self.lock();
            if !s.accounts.iter().any(|a| a.login == login) {
                s.add_account(login, AccountKind::Person, Standing::Read);
            }
            s.sign_ins
                .push((SignInCode::new(code), login.to_string(), false));
        }
        self
    }

    /// A site with no way for a person to sign in: `sign_in_link` is
    /// `Refused(Unsupported)`.
    pub fn without_sign_in(self) -> Self {
        self.lock().sign_in_on = false;
        self
    }

    /// A site whose count cannot express `Filter::carrying_any`: a count
    /// of a filter that names one is `Refused(Unsupported)`.
    pub fn count_without_carrying_any(self) -> Self {
        self.lock().count_any_on = false;
        self
    }

    /// A site whose count cannot express `Filter::carrying_any` and says
    /// `Unavailable` instead of refusing: what the plugin answers until
    /// tehas-app/tehas-factory#4539 lands the host's persisted operation
    /// gate.
    pub fn count_unavailable_for_carrying_any(self) -> Self {
        {
            let mut s = self.lock();
            s.count_any_on = false;
            s.count_any_unavailable = true;
        }
        self
    }

    /// A site whose checks keep only the newest run of each name across
    /// Apps, against Decided 115: a broken site for the laws to catch.
    pub fn checks_collapsing_apps(self) -> Self {
        self.lock().checks_collapse_apps = true;
        self
    }

    /// The ways the project lets a change merge, as `merge-ways` reads
    /// them; every way by default.
    pub fn merge_ways(self, ways: crate::MergeWays) -> Self {
        self.lock().merge_ways = ways;
        self
    }

    /// The projects the factory's grant covers, this world's among them.
    pub fn grant(self, projects: &[&str]) -> Self {
        {
            let mut s = self.lock();
            let own = s.project.clone();
            s.grant_projects = projects.iter().map(|p| ProjectName::new(*p)).collect();
            if !s.grant_projects.contains(&own) {
                s.grant_projects.push(own);
            }
        }
        self
    }

    /// Add a type of ticket the site has.
    pub fn kind(self, kind: Kind) -> Self {
        {
            let mut s = self.lock();
            if !s.kinds.contains(&kind) {
                s.kinds.push(kind);
            }
        }
        self
    }

    /// A target, open, made now.
    pub fn target(self, id: &str, title: &str, due: Option<At>) -> Self {
        let now = self.now();
        self.lock().targets.push(Target {
            id: TargetId::new(id),
            title: title.to_string(),
            due,
            created: now,
            open: true,
            open_count: 0,
            closed_count: 0,
        });
        self
    }

    /// Ticket `n`, built by `f`. Where ticket and blueprint are one item it
    /// is blueprint `n` too.
    pub fn ticket(self, n: u64, f: impl FnOnce(TicketSpec) -> TicketSpec) -> Self {
        let key = self.key(n);
        let spec = f(TicketSpec::new());
        {
            let mut s = self.lock();
            let at = match s.ticket_at(&key) {
                Some(at) => at,
                None => {
                    let blueprint = key.same_item();
                    let author = Some(s.account(FACTORY, s.ticket_realm()));
                    let now = self.clock.now();
                    let at = s.new_item(Some(key.clone()), blueprint, author, now);
                    s.next_ticket = s.next_ticket.max(n + 1);
                    at
                }
            };
            let marks: Vec<Mark> = spec.marks.iter().map(|(m, _)| m.clone()).collect();
            let now = self.clock.now();
            spec.apply(&mut s, at, now);
            // A mark the builder puts is made at the world's time: the
            // making times sit beside the names, so a held mark can read
            // its own back.
            for mark in &marks {
                s.make_mark(mark, now);
            }
        }
        self
    }

    /// Blueprint `n`, built by `f`. Where ticket and blueprint are one item
    /// it is ticket `n` too.
    pub fn blueprint(self, n: u64, f: impl FnOnce(BlueprintSpec) -> BlueprintSpec) -> Self {
        let no = BlueprintNo::from(nz(n));
        let spec = f(BlueprintSpec::default());
        {
            let mut s = self.lock();
            let at = match s.blueprint_at(no) {
                Some(at) => at,
                None => {
                    let ticket = match s.layout {
                        Layout::SameItem => Some(TicketKey::Number(nz(n))),
                        Layout::Split => None,
                    };
                    let author = Some(s.account(FACTORY, Realm::CodeHost));
                    let at = s.new_item(ticket, Some(no), author, self.clock.now());
                    match s.layout {
                        Layout::SameItem => s.next_ticket = s.next_ticket.max(n + 1),
                        Layout::Split => s.next_blueprint = s.next_blueprint.max(n + 1),
                    }
                    at
                }
            };
            spec.apply(&mut s, at, self.clock.now());
        }
        self
    }

    /// Link ticket `ticket` to blueprint `blueprint`, as the store records
    /// it on a split setup.
    pub fn link(self, ticket: u64, blueprint: u64) -> Self {
        let key = self.key(ticket);
        self.lock()
            .links
            .push((key, BlueprintNo::from(nz(blueprint))));
        self
    }

    /// Change `n`, from branch `head` into the default branch, built by `f`.
    /// The branch is made at a new commit if it is not there.
    pub fn change(self, n: u64, head: &str, f: impl FnOnce(ChangeSpec) -> ChangeSpec) -> Self {
        let spec = f(ChangeSpec::default());
        {
            let mut s = self.lock();
            let now = self.clock.now();
            let head = Branch::new(head).expect("a branch");
            let base = s.default_branch.clone();
            let head_commit = match s.branch_at(&head) {
                Some(c) => c,
                None => {
                    let parent = s.branch_at(&base).into_iter().collect();
                    let by = spec.author.clone().unwrap_or_else(|| FACTORY.into());
                    let c = s.new_commit(parent, "work", &by, Vec::new());
                    s.set_branch(&head, c.clone());
                    c
                }
            };
            let author = if spec.authorless {
                None
            } else {
                Some(s.account(spec.author.as_deref().unwrap_or(FACTORY), Realm::CodeHost))
            };
            let base_commit = s.branch_at(&base).unwrap_or_else(|| head_commit.clone());
            let seq = s.bump();
            let no = ChangeNo::from(nz(n));
            s.changes.push(ChangeRec {
                no,
                title: spec.title.clone(),
                body: spec.body.clone(),
                markers: Vec::new(),
                state: ChangeState::Open,
                head,
                head_commit,
                base,
                base_commit,
                author,
                draft: false,
                merge_state: Mergeable::Yes,
                marks: spec.marks.clone(),
                closes: spec.closes.clone(),
                files: spec.files.clone(),
                reviews: Vec::new(),
                given_reviews: spec.reviews.clone(),
                given_notes: spec.notes.clone(),
                comments: Vec::new(),
                events: Vec::new(),
                created: now,
                edited: None,
                editor: None,
                seq,
                fork: spec.fork,
            });
            match s.layout {
                Layout::SameItem => s.next_ticket = s.next_ticket.max(n + 1),
                Layout::Split => s.next_change = s.next_change.max(n + 1),
            }
            let at = s.changes.len() - 1;
            for (login, body) in &spec.comments {
                let author = Some(s.account(login, Realm::CodeHost));
                let id = s.new_comment(author, body, Vec::new(), Some(body.to_string()), now);
                s.changes[at].comments.push(id);
            }
            for (id, login, created, body) in &spec.talks {
                let author = Some(s.account(login, Realm::CodeHost));
                let id = s.new_comment_at(
                    author,
                    crate::CommentId::new(id.to_string()),
                    body,
                    *created,
                    None,
                );
                s.changes[at].comments.push(id);
            }
            for (login, what) in &spec.events {
                let by = Some(s.account(login, Realm::CodeHost));
                s.changes[at].events.push(ChangeEvent {
                    what: what.clone(),
                    by,
                    at: now,
                    committed: None,
                });
            }
            if let Some(state) = &spec.state {
                s.changes[at].state = state.clone();
            }
            if let Some(m) = spec.merge_state {
                s.changes[at].merge_state = m;
            }
        }
        self
    }

    /// A new commit on `branch` by `by`, over the branch's head or, for a
    /// branch not there, over the default branch's; the branch moves to it.
    /// What a push does.
    pub fn push(&self, branch: &str, message: &str, by: &str) -> CommitId {
        let name = Branch::new(branch).expect("a branch");
        let mut s = self.lock();
        let parent = s
            .branch_at(&name)
            .or_else(|| s.branch_at(&s.default_branch.clone()));
        let c = s.new_commit(parent.into_iter().collect(), message, by, Vec::new());
        s.set_branch(&name, c.clone());
        c
    }

    /// A new commit of two parents on `branch`, a merge of `other` into it.
    pub fn push_merge(&self, branch: &str, other: &CommitId, message: &str, by: &str) -> CommitId {
        let name = Branch::new(branch).expect("a branch");
        let mut s = self.lock();
        let parent = s
            .branch_at(&name)
            .or_else(|| s.branch_at(&s.default_branch.clone()));
        let mut parents: Vec<CommitId> = parent.into_iter().collect();
        parents.push(other.clone());
        let c = s.new_commit(parents, message, by, Vec::new());
        s.set_branch(&name, c.clone());
        c
    }

    /// End change `no` as a person does on the site, between two reads:
    /// an open change becomes closed now and its events say so. It writes
    /// nothing to the record of writes. No such change, or one already
    /// ended: nothing changes.
    pub fn close_change(&self, no: u64) {
        let no = ChangeNo::from(nz(no));
        let mut s = self.lock();
        let Some(at) = s.change_at(no) else {
            return;
        };
        if s.changes[at].state != ChangeState::Open {
            return;
        }
        let now = self.now();
        let seq = s.bump();
        let by = Some(s.account(OPERATOR, Realm::CodeHost));
        s.changes[at].state = ChangeState::Closed { at: now };
        s.changes[at].seq = seq;
        s.changes[at].events.push(ChangeEvent {
            what: ChangeHappened::Closed,
            by,
            at: now,
            committed: None,
        });
    }

    /// Give change `no` another base as a person does on the site, between
    /// two reads: its head stays, and it merges into `base` from now on. It
    /// writes nothing to the record of writes. No such change, or one not
    /// open: nothing changes.
    pub fn move_base(&self, no: u64, base: &str) {
        let no = ChangeNo::from(nz(no));
        let base = Branch::new(base).expect("a branch");
        let mut s = self.lock();
        let Some(at) = s.change_at(no) else {
            return;
        };
        if s.changes[at].state != ChangeState::Open {
            return;
        }
        let seq = s.bump();
        s.changes[at].base = base;
        s.changes[at].seq = seq;
    }

    /// Merge change `no` as a person does on the site, between two reads:
    /// its base branch gains a merge commit of its head made by `by`, and
    /// the change becomes merged. It closes nothing it closes and writes
    /// nothing to the record of writes: the law it serves is the change's
    /// state between reads. No such change, or one not open: nothing
    /// changes.
    pub fn merge_change(&self, no: u64, by: &str) {
        let no = ChangeNo::from(nz(no));
        let mut s = self.lock();
        let Some(at) = s.change_at(no) else {
            return;
        };
        if s.changes[at].state != ChangeState::Open {
            return;
        }
        let (head, base, title) = (
            s.changes[at].head_commit.clone(),
            s.changes[at].base.clone(),
            s.changes[at].title.clone(),
        );
        let Some(base_tip) = s.branch_at(&base) else {
            return;
        };
        let files = s.commit(&head).map(|k| k.files.clone()).unwrap_or_default();
        let commit = s.new_commit(vec![base_tip, head], &title, by, files);
        s.set_branch(&base, commit.clone());
        let now = self.now();
        let seq = s.bump();
        let account = Some(s.account(by, Realm::CodeHost));
        s.changes[at].state = ChangeState::Merged {
            at: now,
            by: account.clone(),
            commit: Some(commit),
        };
        s.changes[at].seq = seq;
        s.changes[at].events.push(ChangeEvent {
            what: ChangeHappened::Merged,
            by: account,
            at: now,
            committed: None,
        });
    }

    /// Open change `no` again, as a person does on the site between two
    /// reads: the list and the question answer it open now, and its
    /// activity says so. The test side twin of `close_change`: it writes
    /// nothing to the record of writes. No such change, or one already
    /// open: nothing changes.
    pub fn reopen_change(&self, no: u64) {
        let no = ChangeNo::from(nz(no));
        let mut s = self.lock();
        let Some(at) = s.change_at(no) else {
            return;
        };
        if s.changes[at].state == ChangeState::Open {
            return;
        }
        let now = self.now();
        let seq = s.bump();
        let by = Some(s.account(OPERATOR, Realm::CodeHost));
        s.changes[at].state = ChangeState::Open;
        s.changes[at].seq = seq;
        s.changes[at].events.push(ChangeEvent {
            what: ChangeHappened::Reopened,
            by,
            at: now,
            committed: None,
        });
    }

    /// The site forgets change `no`: lists and questions about it answer
    /// as they do for a number it knows nothing of. The test side move a
    /// person's deletion leaves behind, which no method of the port has.
    pub fn remove_change(&self, no: u64) {
        let no = ChangeNo::from(nz(no));
        let mut s = self.lock();
        s.changes.retain(|c| c.no != no);
    }

    /// Put a commit with exactly the id `sha` on `branch` and move the
    /// branch to it: the law's way to answer a read with the very commit
    /// id its own git made, so the head the host answers and the head of
    /// the checkout are one and the same commit. An open change from the
    /// branch follows the head, as `push` moves it.
    pub fn head_at(&self, branch: &str, sha: &str) -> CommitId {
        let name = Branch::new(branch).expect("a branch");
        let id = CommitId::new(sha).expect("forty hex digits");
        let mut s = self.lock();
        if !s.commits.iter().any(|c| c.id == id) {
            let parent = s.branch_at(&name).into_iter().collect();
            let made = s.commits.len();
            s.commits.push(CommitRec {
                id: id.clone(),
                parents: parent,
                message: "as the host made it".to_string(),
                by: FACTORY.to_string(),
                files: Vec::new(),
                made,
            });
        }
        s.set_branch(&name, id.clone());
        id
    }

    /// Edit change `no` as a person does on the site between two reads:
    /// its title, its description, and the time the site gives for the
    /// edit, taken from the clock. A title alone is what the fixtures of
    /// a rename held: the time stays where it was. It writes nothing to
    /// the record of writes: this is the site's own edit, not the caller's.
    /// No such change: nothing changes.
    pub fn edit_change(&self, no: u64, title: Option<&str>, body: Option<&str>) {
        let no = ChangeNo::from(nz(no));
        let mut s = self.lock();
        let Some(at) = s.change_at(no) else {
            return;
        };
        if let Some(t) = title {
            s.changes[at].title = t.to_string();
        }
        if let Some(b) = body {
            s.changes[at].body = b.to_string();
            let now = self.now();
            s.changes[at].edited = Some(now);
            let seq = s.bump();
            s.changes[at].seq = seq;
        }
    }

    /// The site loses the author of a change: its answer carries none, as
    /// a host does for an account it no longer names.
    pub fn unauthor_change(&self, no: u64) {
        let no = ChangeNo::from(nz(no));
        let mut s = self.lock();
        if let Some(at) = s.change_at(no) {
            s.changes[at].author = None;
        }
    }

    /// The site loses `branch`: reads of it answer the `None` they give
    /// for a branch there is no more, whatever the default branch is
    /// called. The test side move behind the answer already in the port's
    /// shape.
    pub fn forget_branch(&self, branch: &str) {
        let name = Branch::new(branch).expect("a branch");
        let mut s = self.lock();
        s.branches.retain(|(b, _)| *b != name);
    }

    /// Write a file at a new commit on `branch`.
    pub fn put_file(&self, branch: &str, path: &str, bytes: &[u8]) -> CommitId {
        let name = Branch::new(branch).expect("a branch");
        let path = RepoPath::new(path).expect("a path");
        let mut s = self.lock();
        let parent = s.branch_at(&name);
        let c = s.new_commit(
            parent.into_iter().collect(),
            "a file",
            FACTORY,
            vec![(path, bytes.to_vec())],
        );
        s.set_branch(&name, c.clone());
        c
    }

    /// A check run on a commit, by the world's one App.
    pub fn check(self, at: &CommitId, check: Check) -> Self {
        self.check_by("ci", at, check)
    }

    /// A check run on a commit, by this App. Runs of different Apps are
    /// kept apart.
    pub fn check_by(self, app: &str, at: &CommitId, check: Check) -> Self {
        self.lock().checks.push((at.clone(), app.into(), check));
        self
    }

    /// A check run on a commit, by this App in this suite (for example, a
    /// workflow). Runs of one App in different suites are kept apart, as
    /// runs of different Apps are (Decided 129).
    pub fn check_in(self, app: &str, suite: &str, at: &CommitId, check: Check) -> Self {
        self.lock()
            .checks
            .push((at.clone(), format!("{app}\u{0}{suite}"), check));
        self
    }

    /// A run of the code host's automation, newer than every run given
    /// before. A run of a number held already takes its place, where it
    /// stood: the run moved on.
    pub fn workflow_run(self, run: Run) -> Self {
        let mut s = self.lock();
        match s.runs.iter_mut().find(|r| r.id == run.id) {
            Some(held) => *held = run,
            None => s.runs.push(run),
        }
        drop(s);
        self
    }

    /// A status on a commit, as some other poster sets one. The newest of a
    /// context wins.
    pub fn status(self, at: &CommitId, status: Status) -> Self {
        let mut s = self.lock();
        s.statuses
            .retain(|(c, x)| !(c == at && x.name == status.name));
        s.statuses.push((at.clone(), status));
        drop(s);
        self
    }

    /// The notes of the release of `tag`, as a person edits them on the
    /// site. No such release: nothing changes.
    pub fn release_notes(self, tag: &str, notes: &str) -> Self {
        let tag = TagName::new(tag).expect("a tag");
        if let Some(r) = self
            .lock()
            .releases
            .iter_mut()
            .find(|r| r.release.tag == tag)
        {
            r.release.notes = notes.to_string();
        }
        self
    }

    /// A tag on a commit.
    pub fn tag(self, name: &str, at: &CommitId) -> Self {
        let now = self.now();
        self.lock().tags.push(Tag {
            name: TagName::new(name).expect("a tag"),
            commit: at.clone(),
            at: Some(now),
            annotated: false,
        });
        self
    }

    /// A published release of a tag, with its files.
    pub fn release(self, tag: &str, files: &[(&str, &[u8])]) -> Self {
        self.release_as(tag, false, false, files)
    }

    /// A release of a tag the site holds as a draft or a prerelease, with
    /// its files. A draft is not published; a prerelease is.
    pub fn release_as(
        self,
        tag: &str,
        draft: bool,
        prerelease: bool,
        files: &[(&str, &[u8])],
    ) -> Self {
        let now = self.now();
        {
            let mut s = self.lock();
            let tag = TagName::new(tag).expect("a tag");
            let id = crate::ReleaseId::new(s.fresh_id("release"));
            let link = s.release_link(&tag);
            let mut release = Release {
                id,
                tag: tag.clone(),
                title: tag.as_str().to_string(),
                draft,
                prerelease,
                published: (!draft).then_some(now),
                notes: String::new(),
                files: Vec::new(),
                link,
            };
            let mut bytes = Vec::new();
            for (name, b) in files {
                release.files.push(crate::ReleaseFile {
                    name: crate::FileName::new(*name).expect("a file name"),
                    size: b.len() as u64,
                });
                bytes.push(b.to_vec());
            }
            s.releases.push(ReleaseRec { release, bytes });
        }
        self
    }

    /// Mark the release of `tag` latest, as a person may mark an older one
    /// on the site.
    pub fn mark_latest(self, tag: &str) -> Self {
        self.lock().marked_latest = Some(TagName::new(tag).expect("a tag"));
        self
    }

    /// Rename a mark as a person with the site's settings does: it keeps
    /// its id, and every ticket and event that named it names `to`.
    pub fn rename_mark(&self, from: &Mark, to: &Mark) {
        self.lock().rename_mark(from, to);
    }

    /// Seed the time the marks read answers for when a mark was made, as
    /// a site that says when its labels were made. The first making of a
    /// name stands: a prepare, an `ensure_mark` or a spec that makes the
    /// mark again later keeps the time already recorded, and so does a
    /// rename.
    pub fn mark_made(&self, mark: &Mark, at: At) {
        self.lock().make_mark(mark, at);
    }

    /// Say what id the board's read carries for a mark, as a site's
    /// label id: the digest of a ticket carrying the mark names it in
    /// `marks_held` (#4020). It seeds the board's answer alone: the
    /// repository's marks read goes on making ids at first sight, so the
    /// two can differ where a test plays a label recreated between the
    /// reads.
    pub fn board_id(&self, mark: &Mark, id: &str) {
        self.lock().seed_board_id(mark, MarkId::new(id));
    }

    /// Say that the board's read answers a mark's label with no id: the
    /// board's own read refuses an item carrying it, as the site's board
    /// read refuses an answer whose label node carries no id; the digest
    /// reads take the label and hold no id for it (#4050). Other marks
    /// go on carrying the default id named from their label.
    pub fn unseed_board_id(&self, mark: &Mark) {
        self.lock().unseed_board_id(mark);
    }

    /// Put a label on a ticket by the site's own name, one no mark need
    /// give, such as `won't fix`, as a person does on the site. It stands
    /// after the marks the ticket carries now, and before any put on
    /// later. Names are one whatever their case, as on the site: a name
    /// the ticket holds already, by a mark or by name, is held once, and
    /// a mark of that name put on later takes its place. An empty name
    /// is no label. Only `TicketDigest.labels` shows it: `marks` leaves
    /// it out, and no write, event or revision follows (Decided 130).
    pub fn label(&self, key: &TicketKey, name: &str) {
        let mut s = self.lock();
        if let Some(at) = s.ticket_at(key) {
            s.items[at].label(name);
        }
    }

    /// Move the ticket `from` to the key `to`, as a move moves an item on
    /// the site: the key changes, what named it names the new key, and the
    /// item's own stable id keeps. Where ticket and blueprint are one
    /// item the blueprint moves with it. False where there is no ticket at
    /// `from`, an item already holds `to` or its blueprint number, or
    /// ticket and blueprint are one item and `to` is a key, not a number.
    /// A ticket filed after the move never gets the moved one's key.
    pub fn move_ticket(&self, from: &TicketKey, to: TicketKey) -> bool {
        self.lock().move_ticket(from, to)
    }

    /// The bytes the store holds for a file it lists as the item's: the
    /// answer to the attachments question named the link, and the fetch of
    /// its id now hands out what the store keeps under it. Whether an
    /// attachment of that link stands at all.
    pub fn give_store_bytes(&self, link: &str, bytes: Vec<u8>) -> bool {
        self.lock().give_file_bytes(link, bytes)
    }

    /// A file the site holds on an item, named from outside the text: the
    /// law hands the link and the item lists it as its own store's, with
    /// no name and no size until `give_store_bytes` brings the bytes. As
    /// the site knows a pasted reply image by the address it hands out.
    /// Whether the ticket stands.
    pub fn list_file(&self, key: &TicketKey, link: &str) -> bool {
        let mut s = self.lock();
        match s.ticket_at(key) {
            Some(at) => {
                s.list_file(at, link);
                true
            }
            None => false,
        }
    }

    /// A listed file the store cannot hand out: its fetch ends with the
    /// host's word of an unreachable site, and no byte is written.
    /// Whether an attachment of that link stands at all.
    pub fn fail_store_file(&self, link: &str) -> bool {
        self.lock().fail_file(link)
    }

    /// Edit an item's text as another account does, between a caller's
    /// read and its write: a new revision.
    pub fn edit_elsewhere(&self, key: &TicketKey, text: &str, by: &str) {
        let now = self.now();
        let mut s = self.lock();
        if let Some(at) = s.ticket_at(key) {
            let realm = s.ticket_realm();
            let editor = s.account(by, realm);
            s.items[at].text = text.to_string();
            s.items[at].text_changed();
            s.items[at].editor = Some(editor);
            s.items[at].edited = Some(now);
            s.touch(at, now);
        }
    }

    /// `edit_elsewhere` by the account `editor` itself, with the history of the
    /// edit that `Blueprints::body_edits_together` answers.
    pub fn edit_as(&self, key: &TicketKey, text: &str, editor: Account) {
        let at = self.now();
        self.edit_elsewhere(key, text, editor.login.as_str());
        let mut s = self.lock();
        if let Some(i) = s.ticket_at(key) {
            s.items[i].editor = Some(editor.clone());
            let markers = s.items[i].markers.clone();
            s.items[i].body_edits.push(crate::Edit {
                by: Some(editor),
                at,
                after: text.to_string(),
                markers,
            });
        }
    }

    /// The account that wrote a ticket, in the place of the one its spec names.
    pub fn written_by(&self, key: &TicketKey, author: Account) {
        let mut s = self.lock();
        if let Some(i) = s.ticket_at(key) {
            s.items[i].author = Some(author);
        }
    }

    /// Edit a comment as another account does, outside the ports: its
    /// text, its last editor and the history `Blueprints::comment_edits`
    /// and `Tickets::note_edits` answer. The text is kept as given: the
    /// world strips no markers.
    pub fn edit_comment_elsewhere(&self, id: &CommentId, text: &str, by: &str) {
        let editor = {
            let s = self.lock();
            s.account(by, s.ticket_realm())
        };
        self.edit_comment_as(id, text, editor);
    }

    /// The same edit by an account given whole, its id and its kind as a test
    /// wants them, or by one the site does not name.
    pub fn edit_comment_as(&self, id: &CommentId, text: &str, editor: impl Into<Option<Account>>) {
        let editor = editor.into();
        let now = self.now();
        let mut s = self.lock();
        if let Some(at) = s.comment_at(id) {
            let seq = s.bump();
            let c = &mut s.comments[at];
            c.body = text.to_string();
            c.raw = Some(text.to_string());
            c.editor.clone_from(&editor);
            c.edited = Some(now);
            c.revision += 1;
            c.seq = seq;
            c.edits.push(Edit {
                by: editor,
                at: now,
                after: text.to_string(),
                markers: Vec::new(),
            });
        }
    }

    /// Add a comment as `login` to the ticket of number `number`, as a case
    /// seeds one: the text is kept as given, the world strips no markers.
    /// Its id, so a case can edit it. The comment is the ticket's: on the
    /// blueprint as well, where the two are one item.
    pub fn add_comment(&self, number: u64, login: &str, text: &str) -> Option<CommentId> {
        let now = self.now();
        let mut s = self.lock();
        let key = TicketKey::Number(nz(number));
        let at = s.ticket_at(&key)?;
        let realm = if s.layout == Layout::SameItem || s.items[at].blueprint.is_some() {
            Realm::CodeHost
        } else {
            s.ticket_realm()
        };
        let author = Some(s.account(login, realm));
        let id = s.new_comment(author, text, Vec::new(), Some(text.to_string()), now);
        s.items[at].comments.push(id.clone());
        Some(id)
    }

    /// Take every comment off the ticket of number `number`, as a case
    /// reseeding it. The comment ids are spent: they name nothing again.
    pub fn clear_comments(&self, number: u64) {
        let mut s = self.lock();
        let key = TicketKey::Number(nz(number));
        if let Some(at) = s.ticket_at(&key) {
            s.items[at].comments.clear();
        }
    }

    /// Refuse the comments of the ticket of number `number`: the reads of
    /// its notes and of its blueprint's comments fail, as a refused read of
    /// one issue fails. A case's way to make one issue's comment read fail.
    pub fn fail_comments(&self, number: u64) {
        self.lock().broken_comments.push(number);
    }

    /// What is asked of the item of number `number` alone cannot be read: its
    /// comments, the edits of its body, and the change it is. A question of
    /// several edit histories with it among them cannot be read whole.
    pub fn unread_item(self, number: u64) -> Self {
        self.lock().unread_items.push(number);
        self
    }

    /// Stand down every refused read: a case that seeds twice must not hold
    /// the first run's refusals into the second.
    pub fn clear_broken_comments(&self) {
        self.lock().broken_comments.clear();
    }

    /// A list of changes gives their bodies only where its filter names the
    /// changes: any other list asked with bodies is `Unread(Malformed)`.
    pub fn bodies_by_number(self) -> Self {
        self.lock().bodies_by_number = true;
        self
    }

    /// A list of changes without bodies gives no size and says of no change
    /// whether it can merge, as a site's smaller pages do. A change asked
    /// for by its number has both.
    pub fn lean_lists(self) -> Self {
        self.lock().lean_lists = true;
        self
    }

    /// The App installed on `project`, the site recording its id as `id`:
    /// a mint of that project answers its `id`, and `Credentials::app`
    /// counts it among the installed.
    pub fn install(self, project: &str, id: &str) -> Self {
        let name = ProjectName::new(project);
        {
            let mut rows = lock(&self.credential);
            rows.installs.retain(|(p, _)| *p != name);
            rows.installs.push((name, ProjectId::new(id)));
        }
        self
    }

    /// The App of the world: its account, and each permission it holds
    /// with its level, in the site's words. Without it the site knows
    /// no App.
    pub fn with_app(self, login: &str, grants: &[(&str, &str)]) -> Self {
        self.lock()
            .add_account(login, AccountKind::Bot, Standing::None);
        {
            let mut rows = lock(&self.credential);
            rows.app = Some((
                login.to_string(),
                grants
                    .iter()
                    .map(|(permission, level)| (permission.to_string(), level.to_string()))
                    .collect(),
            ));
        }
        self
    }

    /// A finished sign-in that hands back `account` for `code`, good
    /// once: the credential port's exchange, `Credentials::signed_in`.
    pub fn with_code(self, code: &str, account: &str) -> Self {
        {
            let mut s = self.lock();
            if !s.accounts.iter().any(|a| a.login == account) {
                s.add_account(account, AccountKind::Person, Standing::Read);
            }
        }
        {
            let mut rows = lock(&self.credential);
            rows.codes
                .push((SignInCode::new(code), account.to_string(), false));
        }
        self
    }

    /// A setup code the page handed out, good once: what
    /// `Credentials::app_made` is asked for.
    pub fn with_setup_code(self, code: &str) -> Self {
        {
            let mut rows = lock(&self.credential);
            rows.setup.push((SetupCode::new(code), false));
        }
        self
    }

    /// Spend `code`, an exchange's or a setup's, away from the port:
    /// the next exchange answers as one that may already be spent.
    pub fn spend_code(&self, code: &str) {
        let sign_in = SignInCode::new(code);
        let setup = SetupCode::new(code);
        let mut rows = lock(&self.credential);
        for (c, _, spent) in &mut rows.codes {
            if *c == sign_in {
                *spent = true;
            }
        }
        for (c, spent) in &mut rows.setup {
            if *c == setup {
                *spent = true;
            }
        }
    }

    /// Take the App's grant for `scope` away: its mint answers
    /// `Forbidden`, every other scope whole.
    pub fn lose_grant(&self, scope: Scope) {
        let mut rows = lock(&self.credential);
        if !rows.lost_grants.contains(&scope) {
            rows.lost_grants.push(scope);
        }
    }

    /// Take the permission `name` away from the App: its facts no longer
    /// hold it. A `full` mint still answers: a full token may lack what
    /// the caller's need does not name.
    pub fn lose_permission(&self, name: &str) {
        let mut rows = lock(&self.credential);
        if !rows.lost_permissions.contains(&name.to_string()) {
            rows.lost_permissions.push(name.to_string());
        }
    }

    /// Every token the world's sites minted, by scope and project,
    /// oldest first.
    pub fn minted(&self) -> Vec<(Scope, ProjectName)> {
        lock(&self.credential).minted.clone()
    }
}

impl Links for World {
    fn blueprints_of(&self, ticket: &TicketKey) -> Got<Vec<BlueprintNo>> {
        let s = self.lock();
        Ok(match s.layout {
            Layout::SameItem => ticket.same_item().into_iter().collect(),
            Layout::Split => s
                .links
                .iter()
                .filter(|(k, _)| k == ticket)
                .map(|(_, b)| *b)
                .collect(),
        })
    }

    fn ticket_of(&self, blueprint: BlueprintNo) -> Got<Option<TicketKey>> {
        let s = self.lock();
        Ok(match s.layout {
            Layout::SameItem => Some(TicketKey::Number(nz(blueprint.get()))),
            Layout::Split => s
                .links
                .iter()
                .find(|(_, b)| *b == blueprint)
                .map(|(k, _)| k.clone()),
        })
    }
}

/// The world is its own keyring: the persons, deploy credentials and given
/// tokens its builders added, and the keys it was told were signed out.
impl Keyring for World {
    fn secret(&self, key: &PersonKey) -> Option<Token> {
        let s = self.lock();
        let login = s.persons.iter().find(|(k, _)| k == key)?.1.clone();
        drop(s);
        let now = self.now();
        Some(Token::new(
            Secret::new(format!("secret-{login}")),
            At::new(now.secs() + super::site::TOKEN_LIFE),
        ))
    }

    fn deploy(&self, key: &PersonKey) -> Option<DeployCredential> {
        let s = self.lock();
        s.deploys
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, c)| c.clone())
    }

    fn given(&self, key: &PersonKey) -> Option<Token> {
        let s = self.lock();
        s.given
            .iter()
            .find(|(k, _, _)| k == key)
            .map(|(_, _, t)| t.clone())
    }

    fn signed_out(&self, key: &PersonKey) {
        self.lock().signed_out.push(key.clone());
    }
}
