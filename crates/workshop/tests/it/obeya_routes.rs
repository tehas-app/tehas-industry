//! Obeya's routes on a factory, `/annex/obeya/f/<factory>/...` (tehas-obeya's
//! spec `2026-11-18-obeya.md`, "What Obeya asks industry"): the tickets,
//! the work order, the releases, one ticket, its presses and comments, a
//! filing and the live stream, with GitHub stood in for.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use factory_api::factory::{AnswerAsk, AnswerOutcome, Choice, Output};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use net::now;
use queue::milestone::{self as ms, Version};
use queue::ticket;
use queue::ticket::{label_of, mark_of};
use queue::{Epic, Pin, State, View};
use serde_json::{Value, json};
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{
    AccountKind, Actor, At, Caller, CloseReason, CodeHost, CodeHostWrites, Got, Lost, Mark, Marker,
    Outcome, Passing, Pool, Realm, Refusal, Scope, Sent, Site, Standing, TicketKey, Unread, Write,
};
use testing::TestDir;
use tokio::io::AsyncWrite;
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use workshop::web::App;
use workshop::web::{BODY_MAX, page_ask};
use workshop_auth::{Person, Sites, challenge};
use workshop_sessions::{Input, Sink};
use workshop_sync::AnswerFault;
use workshop_sync::Answering;
use workshop_sync::BoardChange as Change;
use workshop_sync::Known;
use workshop_sync::Store;
use workshop_sync::milestones::{Setup as MilestoneSetup, Shown, View as Milestones};
use workshop_sync::obeya::{AnnexKeys, Grant, Grants, ObeyaAccess};
use workshop_sync::open_work::Speaker;
use workshop_sync::ticket_chat::{Fut, Setup};
use workshop_sync::{By, Floor, GatePlace as Place, Places};

use crate::doors::{Ask, Doors, PERSON};
use crate::ports_forward::PassWrites;
use crate::samples;
use crate::support::{
    FACTORY, JULES, LANDING, OBEYA, OBEYA_KEY, OFF, REPO, cookie_of_a_handle, item, padded, person,
};

mod frames;
mod half_done;
mod held;
mod keep_place;
mod logbook;
pub(crate) mod moves;
mod named;
mod refiled;
mod refused;
mod socket_headers;
mod who;
mod whose;

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
/// A managed user of an enterprise, on the factory's list.
const MANAGED: &str = "person-1_acme";
const TOKEN: &str = crate::ports_fake::USER_TOKEN;

/// What the millwright's session heard.
#[derive(Default)]
struct Heard(Mutex<Vec<String>>);

impl Sink for Heard {
    fn input(&self, i: Input) {
        if let Input::Moved(note) = i {
            self.0.lock().unwrap().push(note);
        }
    }
}

/// What a test does once while a request is under way.
type Once = Box<dyn FnOnce() + Send>;

/// GitHub as the ticket pages reach it: tehas's fake World, read through a
/// counting site, the press of each person written there as them. While
/// `refuse` holds an outcome, every press's handle is refused with it.
struct Tracker {
    world: World,
    refuse: Arc<Mutex<Option<Outcome>>>,
    /// Runs once as a press's handle is refused.
    as_refused: Arc<Mutex<Option<Once>>>,
    /// While it is set, a person's handle marks nothing, as the adapter
    /// host refuses a person a mark.
    no_person_mark: Arc<AtomicBool>,
    /// While it holds one, the App's handle answers `mark` with it.
    app_mark_fail: Arc<Mutex<Option<Outcome>>>,
    /// Runs once as a person's next write begins.
    as_written: Arc<Mutex<Option<Once>>>,
    /// The site as GitHub answers a person's reads of the repository and
    /// Obeya's filings and edits.
    person: crate::ports_fake::PersonSite,
    shaped: crate::site_shaped::Shaped,
}

/// One press as the World took it: its note, the labels it took off and
/// put on, its close, and the login it was written as.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Written {
    comment: String,
    add: Vec<String>,
    remove: Vec<String>,
    close: Option<queue::ticket::Reason>,
}

impl Tracker {
    fn new() -> Tracker {
        let world =
            World::new()
                .private()
                .with_account("jules", AccountKind::Person, Standing::Write);
        for (_, v) in issues() {
            crate::ports_fake::put(&world, &v);
        }
        // The releases, numbered as the milestones pass reads them.
        for (n, minor) in [(2, 10), (3, 11), (4, 12)] {
            world
                .clone()
                .target(&n.to_string(), &shown(n, minor).title, None);
        }
        // What Obeya's filing makes on GitHub, which the World holds
        // too, so a filed ticket can be put in its release.
        for n in [42, 43, 44] {
            world.clone().ticket(n, |t| t.title(&format!("Filed {n}")));
        }
        let refuse: Arc<Mutex<Option<Outcome>>> = Arc::default();
        let as_refused: Arc<Mutex<Option<Once>>> = Arc::default();
        let no_person_mark: Arc<AtomicBool> = Arc::default();
        let app_mark_fail: Arc<Mutex<Option<Outcome>>> = Arc::default();
        let as_written: Arc<Mutex<Option<Once>>> = Arc::default();
        // A site whose press handles are refused with the outcome `refuse`
        // holds, while it holds one; everything else is the counted
        // site's. While `no_person_mark` is set a person's handle marks
        // nothing, as the adapter host refuses a person a mark; while
        // `app_mark_fail` holds one the App's handle answers `mark` with
        // it. What `as_written` holds runs as a person's handle is made.
        let r = Arc::clone(&refuse);
        let told = Arc::clone(&as_refused);
        let m = Arc::clone(&no_person_mark);
        let a = Arc::clone(&app_mark_fail);
        let once = Arc::clone(&as_written);
        let hooks = crate::ports_forward::Hooks {
            ticket_writes: Some(Arc::new(move |site: &dyn Site, by, c| {
                if let Some(o) = r.lock().unwrap().clone() {
                    let once = told.lock().unwrap().take();
                    if let Some(f) = once {
                        f();
                    }
                    return Err(o);
                }
                if matches!(by, Actor::Person(_)) {
                    let begun = once.lock().unwrap().take();
                    if let Some(f) = begun {
                        f();
                    }
                }
                let inner = site.ticket_writes(by, c)?;
                if matches!(by, Actor::Person(_)) && m.load(Ordering::SeqCst) {
                    let said = Outcome::Forbidden;
                    return Ok(Box::new(PassWrites::marking(inner, said)));
                }
                if !matches!(by, Actor::Person(_))
                    && let Some(o) = a.lock().unwrap().clone()
                {
                    return Ok(Box::new(PassWrites::marking(inner, o)));
                }
                Ok(inner)
            })),
            ..crate::ports_forward::Hooks::default()
        };
        let refusing: Arc<dyn Site> = Arc::new(crate::ports_forward::PassSite::with(
            crate::ports_fake::Counted::new(&world).site(),
            hooks,
        ));
        let shaped = crate::site_shaped::Shaped::new(refusing, &world, REPO, &[42, 43, 44]);
        let person = crate::ports_fake::PersonSite::new(shaped.site());
        Tracker {
            world,
            refuse,
            as_refused,
            no_person_mark,
            app_mark_fail,
            as_written,
            person,
            shaped,
        }
    }

    /// The site the workshop reads and presses through.
    fn site(&self) -> Arc<dyn Site> {
        self.person.site()
    }

    /// Issue 432 as a person reads it, filed by `author`: a filed text and
    /// the `bug` label.
    fn track(&self, author: &str) {
        self.world.clone().ticket(432, |t| {
            t.title("Issue 432")
                .text("Shaped with the ticket wizard.\n\nWhat issue 432 asks for.")
                .author(author)
        });
    }

    /// `login` may write to the repository, as GitHub says.
    fn writer(&self, login: &str) {
        self.world
            .clone()
            .with_account(login, AccountKind::Person, Standing::Write);
    }

    /// The person writes as (ticket, the write), the factory's left out.
    fn person_writes(&self) -> Vec<(u64, Write)> {
        self.world
            .wrote()
            .into_iter()
            .filter(|w| w.by.kind == AccountKind::Person)
            .map(|w| {
                let n = match &w.what {
                    Write::TicketNote { ticket, .. }
                    | Write::Close { ticket, .. }
                    | Write::Mark { ticket, .. }
                    | Write::EditTicket { ticket, .. } => ticket_no(ticket),
                    Write::AddPart { parent, .. } => ticket_no(parent),
                    _ => 0,
                };
                (n, w.what)
            })
            .collect()
    }

    /// The debug output's read of `n`: the World's, with these events and
    /// comments in place of its own.
    fn debug(
        &self,
        n: u64,
        events: Vec<tehas_ports::TicketEvent>,
        comments: Vec<tehas_ports::Comment>,
    ) {
        let mut item = FakeSite::new(&self.world)
            .board(&Actor::Ours(Scope::Full), Caller::new("test"))
            .unwrap()
            .work_item(&self.world.key(n), &page_ask())
            .unwrap();
        item.ticket.history.items = events;
        item.ticket.history.more = false;
        item.blueprints.clear();
        item.notes.items = comments;
        item.notes.more = false;
        *self.shaped.state.debug.lock().unwrap() = Some(item);
    }

    /// The text of ticket `n` as the World holds it now.
    fn text_of(&self, n: u64) -> String {
        FakeSite::new(&self.world)
            .tickets(&Actor::Ours(Scope::Full), Caller::new("test"))
            .unwrap()
            .ticket(&self.world.key(n), tehas_ports::Depth::All, None)
            .unwrap()
            .text
    }

    /// `person` signed in to the World, as a reader who may comment:
    /// registered under the key of their own session.
    fn sign_in(&self, person: &Person) {
        self.world
            .clone()
            .person(person.key(), person.login.as_str());
        self.shaped.as_person(person.key(), &person.login);
    }

    /// Files `v` as the 1.x read gave it.
    fn insert(&self, v: Value) {
        crate::ports_fake::put(&self.world, &v);
    }

    /// A comment on `n` by `login`, its markers read out of `body`.
    fn comment(&self, n: u64, login: &str, body: &str) {
        let (markers, body) = crate::ports_fake::read_markers(body);
        self.world
            .clone()
            .ticket(n, |t| t.comment_marked(login, &body, markers));
    }

    /// Closes `n`, as the factory's account.
    fn close(&self, n: u64) {
        let site = FakeSite::new(&self.world);
        site.ticket_writes(&Actor::Ours(Scope::Full), Caller::new("test"))
            .unwrap()
            .close(&self.world.key(n), &CloseReason::Done)
            .unwrap();
    }

    /// The numbers of `n`'s comments, oldest first, as the page names them.
    fn comment_ids(&self, n: u64) -> Vec<u64> {
        let site = crate::ports_fake::Counted::new(&self.world).site();
        let mut board = site
            .board(&Actor::Ours(Scope::Read), Caller::new("test"))
            .unwrap();
        let item = board.work_item(&self.world.key(n), &page_ask()).unwrap();
        item.ticket_comments()
            .items
            .iter()
            .map(|c| c.id.as_str().parse().unwrap())
            .collect()
    }

    /// Each press a person made, (ticket, what, login): a note starts one,
    /// and the marks and the close the same person wrote on the same
    /// ticket after it belong to it.
    fn writes(&self) -> Vec<(u64, Written, String)> {
        let mut out: Vec<(u64, Written, String)> = Vec::new();
        let n = |k: &TicketKey| match k {
            TicketKey::Number(n) => n.get(),
            _ => 0,
        };
        for w in self.world.wrote() {
            if w.by.kind != AccountKind::Person {
                continue;
            }
            let login = w.by.login.as_str().to_owned();
            match w.what {
                Write::TicketNote { ticket, body, .. } => out.push((
                    n(&ticket),
                    Written {
                        comment: match body {
                            tehas_ports::Body::Text(t) => t,
                            _ => String::new(),
                        },
                        ..Written::default()
                    },
                    login,
                )),
                Write::Mark { ticket, mark } => {
                    if let Some(last) = out.last_mut().filter(|l| l.0 == n(&ticket)) {
                        last.1.add.push(label_of(&mark));
                    }
                }
                Write::Unmark { ticket, mark } => {
                    if let Some(last) = out.last_mut().filter(|l| l.0 == n(&ticket)) {
                        last.1.remove.push(label_of(&mark));
                    }
                }
                Write::Close { ticket, reason } => {
                    if let Some(last) = out.last_mut().filter(|l| l.0 == n(&ticket)) {
                        last.1.close = Some(match reason {
                            CloseReason::NotPlanned => queue::ticket::Reason::NotPlanned,
                            CloseReason::Duplicate(_) => queue::ticket::Reason::Duplicate,
                            _ => queue::ticket::Reason::Completed,
                        });
                    }
                }
                _ => {}
            }
        }
        out
    }
}

fn ticket_no(k: &TicketKey) -> u64 {
    match k {
        TicketKey::Number(n) => n.get(),
        _ => 0,
    }
}

/// The bumps' pull requests as GitHub numbers them in these tests, from
/// #77 on, with GitHub's addresses: the World numbers a change after its
/// tickets, and Obeya's samples name #77. A change the World opened before
/// keeps its own number.
#[derive(Default)]
struct Bumps {
    /// (GitHub's number, the World's), in the order opened.
    pairs: Mutex<Vec<(u64, u64)>>,
    /// While it holds one, a merge is answered with it: GitHub refusing a
    /// person who may not merge.
    refuse_merge: Mutex<Option<Outcome>>,
    /// While it holds one, a bump is answered with it, nothing made.
    refuse_propose: Mutex<Option<Outcome>>,
    /// While it holds one, the next read of the tags or of a change, which
    /// the factory's app makes, is answered with it.
    refuse_read: Mutex<Option<Outcome>>,
    /// While it holds one, the next bump or merge says that it began and
    /// waits.
    hold: Mutex<
        Option<(
            tokio::sync::oneshot::Sender<()>,
            std::sync::mpsc::Receiver<()>,
        )>,
    >,
    /// While it holds one, a bump makes its branch and is answered with it
    /// at the commit.
    refuse_commit: Mutex<Option<Outcome>>,
}

/// The number the first bump of a test is given.
const FIRST_BUMP: u64 = 77;

impl Bumps {
    /// Says that a write began and waits, when the test holds one.
    fn held(&self) {
        let held = self.hold.lock().unwrap().take();
        if let Some((began, go)) = held {
            let _ = began.send(());
            let _ = go.recv();
        }
    }

    /// GitHub's number of the World's change `world`, given now if it has
    /// none.
    fn github(&self, world: u64) -> u64 {
        let mut pairs = self.pairs.lock().unwrap();
        if let Some((g, _)) = pairs.iter().find(|(_, w)| *w == world) {
            return *g;
        }
        let g = FIRST_BUMP + pairs.len() as u64;
        pairs.push((g, world));
        g
    }

    /// The World's number of GitHub's change `github`.
    fn world(&self, github: u64) -> u64 {
        self.pairs
            .lock()
            .unwrap()
            .iter()
            .find(|(g, _)| *g == github)
            .map_or(github, |(_, w)| *w)
    }

    fn of_world(&self, no: tehas_ports::ChangeNo) -> tehas_ports::ChangeNo {
        let known = self
            .pairs
            .lock()
            .unwrap()
            .iter()
            .any(|(_, w)| *w == no.get());
        if known {
            tehas_ports::ChangeNo::new(self.github(no.get())).unwrap()
        } else {
            no
        }
    }

    fn to_world(&self, no: tehas_ports::ChangeNo) -> tehas_ports::ChangeNo {
        tehas_ports::ChangeNo::new(self.world(no.get())).unwrap()
    }
}

/// Where a person opens pull request `n` on GitHub.
fn pull_link(n: u64) -> tehas_ports::WebLink {
    tehas_ports::WebLink::new(format!("https://github.com/{REPO}/pull/{n}")).unwrap()
}

/// A site whose code host numbers the bumps as [`Bumps`] does:
/// [`crate::ports_forward::PassSite`] with its code host handles wrapped
/// in [`Host`], and an `until` that re-wraps its own view.
fn bumped(inner: Arc<dyn Site>, bumps: Arc<Bumps>) -> Arc<dyn Site> {
    let mut hooks = crate::ports_forward::Hooks::default();
    {
        let bumps = Arc::clone(&bumps);
        hooks.code_host = Some(Arc::new(move |site: &dyn Site, by, c| {
            Ok(Box::new(Host {
                inner: site.code_host(by, c)?,
                bumps: Arc::clone(&bumps),
            }))
        }));
    }
    {
        let bumps = Arc::clone(&bumps);
        hooks.code_host_writes = Some(Arc::new(move |site: &dyn Site, by, c| {
            Ok(Box::new(Host {
                inner: site.code_host_writes(by, c)?,
                bumps: Arc::clone(&bumps),
            }))
        }));
    }
    hooks.until = Some(Arc::new(|pass, until| {
        Arc::new(pass.rebase(pass.inner().until(until)))
    }));
    Arc::new(crate::ports_forward::PassSite::with(inner, hooks))
}

/// A code host handle that answers in GitHub's numbers of the bumps.
struct Host<T: ?Sized> {
    inner: Box<T>,
    bumps: Arc<Bumps>,
}

impl<T: ?Sized + CodeHost> tehas_ports::Reports for Host<T> {
    fn take_reports(&mut self) -> Got<Vec<tehas_ports::Report>> {
        self.inner.take_reports()
    }
}

impl<T: ?Sized + CodeHost> tehas_ports::Cites for Host<T> {
    fn cite(&self, what: &tehas_ports::Cite) -> String {
        self.inner.cite(what)
    }
    fn link(&self, what: &tehas_ports::Cite) -> Option<tehas_ports::WebLink> {
        self.inner.link(what)
    }
}

impl<T: ?Sized + CodeHost> CodeHost for Host<T> {
    fn facts(&mut self) -> Got<tehas_ports::Facts> {
        self.inner.facts()
    }
    fn branch(&mut self, name: &tehas_ports::Branch) -> Got<Option<tehas_ports::CommitId>> {
        self.inner.branch(name)
    }
    fn file(
        &mut self,
        path: &tehas_ports::RepoPath,
        at: &tehas_ports::Rev,
        limit: u64,
    ) -> Got<Vec<u8>> {
        self.inner.file(path, at, limit)
    }
    fn changes(
        &mut self,
        filter: &tehas_ports::ChangeFilter,
        bound: tehas_ports::Bound,
    ) -> Got<tehas_ports::Whole<tehas_ports::ChangeDigest>> {
        if let Some(o) = self.bumps.refuse_read.lock().unwrap().take() {
            return Err(o);
        }
        let mut asked = filter.clone();
        asked.numbers = filter
            .numbers
            .iter()
            .map(|n| self.bumps.to_world(*n))
            .collect();
        let got = self.inner.changes(&asked, bound)?;
        Ok(tehas_ports::Whole::new(
            got.into_items()
                .into_iter()
                .map(|mut d| {
                    d.no = self.bumps.of_world(d.no);
                    if d.no != self.bumps.to_world(d.no) {
                        d.link = pull_link(d.no.get());
                    }
                    d
                })
                .collect(),
        ))
    }
    fn change(
        &mut self,
        no: tehas_ports::ChangeNo,
        bound: tehas_ports::Bound,
    ) -> Got<tehas_ports::Change> {
        let mut c = self.inner.change(self.bumps.to_world(no), bound)?;
        c.digest.no = self.bumps.of_world(c.digest.no);
        if c.digest.no != self.bumps.to_world(c.digest.no) {
            c.digest.link = pull_link(c.digest.no.get());
        }
        Ok(c)
    }
    fn changed_files(
        &mut self,
        no: tehas_ports::ChangeNo,
        bound: tehas_ports::Bound,
    ) -> Got<tehas_ports::Whole<tehas_ports::ChangedFile>> {
        self.inner.changed_files(self.bumps.to_world(no), bound)
    }
    fn activity(
        &mut self,
        no: tehas_ports::ChangeNo,
        window: tehas_ports::Window,
    ) -> Got<tehas_ports::Took<tehas_ports::ChangeEvent>> {
        self.inner.activity(self.bumps.to_world(no), window)
    }
    fn checks(
        &mut self,
        at: &tehas_ports::CommitId,
        name: Option<&str>,
    ) -> Got<tehas_ports::Checks> {
        self.inner.checks(at, name)
    }
    fn tags(&mut self, bound: tehas_ports::Bound) -> Got<tehas_ports::Whole<tehas_ports::Tag>> {
        if let Some(o) = self.bumps.refuse_read.lock().unwrap().take() {
            return Err(o);
        }
        self.inner.tags(bound)
    }
    fn recent_tags(
        &mut self,
        first: std::num::NonZeroU32,
    ) -> Got<tehas_ports::Took<tehas_ports::Tag>> {
        self.inner.recent_tags(first)
    }
    fn resolve_tag(&mut self, name: &tehas_ports::TagName) -> Got<tehas_ports::CommitId> {
        self.inner.resolve_tag(name)
    }
    fn releases(
        &mut self,
        bound: tehas_ports::Bound,
    ) -> Got<tehas_ports::Whole<tehas_ports::Release>> {
        self.inner.releases(bound)
    }
    fn recent_releases(
        &mut self,
        first: std::num::NonZeroU32,
    ) -> Got<tehas_ports::Took<tehas_ports::Release>> {
        self.inner.recent_releases(first)
    }
    fn latest_release(&mut self) -> Got<Option<tehas_ports::Release>> {
        self.inner.latest_release()
    }
    fn release(&mut self, tag: &tehas_ports::TagName) -> Got<tehas_ports::Release> {
        self.inner.release(tag)
    }
    fn download(
        &mut self,
        tag: &tehas_ports::TagName,
        file: &tehas_ports::FileName,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> tehas_ports::Did {
        self.inner.download(tag, file, limit, into)
    }
    fn archive(
        &mut self,
        at: &tehas_ports::CommitId,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> tehas_ports::Did {
        self.inner.archive(at, limit, into)
    }
    fn delta(
        &mut self,
        from: Option<&tehas_ports::Cursor>,
        bound: tehas_ports::Bound,
    ) -> Got<tehas_ports::ChangeDelta> {
        self.inner.delta(from, bound)
    }
    fn remote(&mut self, access: tehas_ports::Access) -> Got<tehas_ports::Remote> {
        self.inner.remote(access)
    }
}

impl<T: ?Sized + CodeHostWrites> CodeHostWrites for Host<T> {
    fn open_change(
        &mut self,
        new: &tehas_ports::NewChange,
    ) -> Got<tehas_ports::Posted<tehas_ports::ChangeNo>> {
        self.inner.open_change(new)
    }
    fn edit_change(
        &mut self,
        no: tehas_ports::ChangeNo,
        title: Option<&str>,
        body: Option<&str>,
        markers: &tehas_ports::MarkerEdit,
    ) -> Got<tehas_ports::WebLink> {
        self.inner
            .edit_change(self.bumps.to_world(no), title, body, markers)
    }
    fn mark_change(&mut self, no: tehas_ports::ChangeNo, mark: &Mark) -> tehas_ports::Did {
        self.inner.mark_change(self.bumps.to_world(no), mark)
    }
    fn unmark_change(&mut self, no: tehas_ports::ChangeNo, mark: &Mark) -> tehas_ports::Did {
        self.inner.unmark_change(self.bumps.to_world(no), mark)
    }
    fn comment_change(
        &mut self,
        no: tehas_ports::ChangeNo,
        body: &str,
        markers: &[Marker],
    ) -> Got<tehas_ports::Posted<tehas_ports::CommentId>> {
        self.inner
            .comment_change(self.bumps.to_world(no), body, markers)
    }
    fn close_change(&mut self, no: tehas_ports::ChangeNo) -> tehas_ports::Did {
        self.inner.close_change(self.bumps.to_world(no))
    }
    fn merge(
        &mut self,
        no: tehas_ports::ChangeNo,
        head: &tehas_ports::CommitId,
        how: tehas_ports::MergeHow,
    ) -> tehas_ports::Did {
        if let Some(o) = self.bumps.refuse_merge.lock().unwrap().clone() {
            return Err(o);
        }
        self.bumps.held();
        self.inner.merge(self.bumps.to_world(no), head, how)
    }
    fn propose(
        &mut self,
        p: &tehas_ports::Proposal,
        files: &dyn tehas_ports::Blobs,
    ) -> Result<tehas_ports::Proposed, tehas_ports::Applied<tehas_ports::ProposalPart>> {
        if let Some(o) = self.bumps.refuse_propose.lock().unwrap().clone() {
            let mut stopped = tehas_ports::Applied::default();
            stopped.stopped = Some((tehas_ports::ProposalPart::Branch, o));
            return Err(stopped);
        }
        self.bumps.held();
        if let Some(o) = self.bumps.refuse_commit.lock().unwrap().clone() {
            let mut stopped = tehas_ports::Applied::default();
            stopped.done.push(tehas_ports::ProposalPart::Branch);
            stopped.stopped = Some((tehas_ports::ProposalPart::Commit, o));
            return Err(stopped);
        }
        let mut done = self.inner.propose(p, files)?;
        let n = self.bumps.github(done.change.id.get());
        done.change.id = tehas_ports::ChangeNo::new(n).unwrap();
        done.change.link = pull_link(n);
        Ok(done)
    }
    fn tag(&mut self, name: &tehas_ports::TagName, at: &tehas_ports::CommitId) -> tehas_ports::Did {
        self.inner.tag(name, at)
    }
}

/// The factory's planning question on 434, turn 2, as tehas renders it.
const PLAN_Q: &str = "How should the ball be drawn?\n\n\
     Reply in a comment with the number of one of these, or answer in your own words:\n\n\
     1. Update this issue\n\
     2. End this planning session: the session ends, and nothing more is planned.\n\n\
     Only an answer from an account that may authorise work counts.\n\n\
     <!-- tehas:question kind=plan issue=434 turn=2 -->";

/// A comment on 434 by `who`. Its number is the World's.
fn comment_on_434(who: &str, body: &str) -> Value {
    json!({
        "createdAt": "2026-11-04T09:00:00Z",
        "author": {"login": who},
        "editor": null,
        "body": body,
    })
}

/// 434 in a planning session: the turn-1 question answered, then the
/// factory's turn-2 question waiting, the comment `tehas question` names.
fn planning() -> Value {
    let old = PLAN_Q.replace("turn=2", "turn=1");
    issue(
        434,
        &[ticket::QUESTION],
        vec![
            comment_on_434("acme-bot", &old),
            comment_on_434("acme-bot", PLAN_Q),
        ],
    )
}

/// Each sample with a waiting question has one `question` entry in its
/// logbook: the comment `tehas question` names. The answered turn-1
/// question is a plain comment.
#[test]
fn a_sample_with_a_waiting_question_marks_one_question_entry() {
    for name in [
        "act.answer.recorded.json",
        "act.answer.words.json",
        "act.reply.json",
    ] {
        let text = std::fs::read_to_string(format!("{}/{name}", samples::DIR)).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        let kinds: Vec<&str> = v["body"]["logbook"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] != "opened")
            .map(|e| e["kind"].as_str().unwrap())
            .collect();
        // The ids are the comments' numbers, the World's here. A press the
        // sample made after the question is a plain comment after it.
        assert_eq!(kinds[..2], ["", "question"], "{name}");
        assert!(kinds[2..].iter().all(|k| k.is_empty()), "{name}: {kinds:?}");
    }
}

fn comment(body: &str) -> Value {
    json!({
        "createdAt": "2026-11-04T09:00:00Z",
        "url": "https://github.com/acme/acme-web/issues/1#issuecomment-1",
        "author": {"login": "acme-bot"},
        "editor": null,
        "body": body,
    })
}

fn issue(n: u64, labels: &[&str], comments: Vec<Value>) -> Value {
    json!({
        "__typename": "Issue",
        "number": n,
        "title": format!("Issue {n}"),
        "state": "OPEN",
        "url": format!("https://github.com/acme/acme-web/issues/{n}"),
        "createdAt": "2026-11-04T08:40:00Z",
        "body": format!("Shaped with the ticket wizard.\n\nWhat issue {n} asks for."),
        "author": {"login": "jules"},
        "labels": {"nodes": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>()},
        "comments": {"nodes": comments},
        "timelineItems": {"nodes": []},
    })
}

/// The millwright's ask on 431.
const ASK: &str = "<!-- tehas:millwright issue=431 action=ask -->\n\
     _Millwright, read by the model `m`._\n\n\
     **Decision:** ask a person before going on.\n\n\
     Two readings fit.\n\n\
     **The question**\n\n\
     > Per account or per address?\n\n\
     **The answers I see**\n\n\
     - Per account\n\
     - Per address\n\n\
     Reply in a comment.";

fn v(minor: u64) -> Version {
    Version {
        major: 0,
        minor,
        patch: 0,
    }
}

fn shown(number: u64, minor: u64) -> Shown {
    Shown {
        number,
        title: ms::title(v(minor), &ms::next_name(&[], v(minor))),
        version: format!("0.{minor}"),
        open_issues: 0,
        closed_issues: 0,
        epics: Vec::new(),
    }
}

/// Live 0.9 (#1); current 0.10 (#2), next 0.11 (#3), backlog 0.12 (#4).
fn milestones() -> Milestones {
    Milestones {
        repo: REPO.into(),
        latest: Some("0.10.0".into()),
        current: Some(shown(2, 10)),
        next: Some(shown(3, 11)),
        backlog: Some(shown(4, 12)),
        ..Milestones::default()
    }
}

/// The milestones with release settings, as the pass reads them: the page
/// offers a patch of 0.10 and the minor 0.11.
fn offered() -> Milestones {
    Milestones {
        buttons: workshop_sync::milestones::Buttons {
            patch: Some("0.10.1".into()),
            minor: Some("0.11.0".into()),
        },
        ..milestones()
    }
}

/// 431 in current, waiting on the millwright's ask; 432 a bug in no
/// release; epic 405 in next, its part 406 being built and 407 after it.
fn view() -> View {
    View {
        epics: BTreeMap::from([(
            405,
            Epic {
                epic: 405,
                title: "The epic".into(),
                parts: vec![item(406, State::Running), item(407, State::CanStart)],
            },
        )]),
        loose: BTreeMap::from([
            (431, item(431, State::CanStart)),
            (432, item(432, State::NeedsApproval)),
        ]),
        releases: BTreeMap::from([(431, v(10)), (405, v(11)), (406, v(11)), (407, v(11))]),
        ..View::default()
    }
}

fn issues() -> BTreeMap<u64, Value> {
    BTreeMap::from([
        (431, issue(431, &[ticket::NEEDS_PERSON], vec![comment(ASK)])),
        (432, issue(432, &["bug"], vec![])),
        (405, issue(405, &[ticket::EPIC], vec![])),
        (406, issue(406, &[ticket::READY, ticket::RUNNING], vec![])),
        (407, issue(407, &[ticket::READY], vec![])),
        (433, ready_to_merge()),
    ])
}

/// 433, built: its pull request #512 waits for review and merge, and its
/// preview is up.
fn ready_to_merge() -> Value {
    let mut i = issue(433, &[ticket::AWAITING_MERGE], vec![]);
    i["closedByPullRequestsReferences"] = json!({"nodes": [{"number": 512}]});
    i
}

/// The address of #512's preview.
const PREVIEW: &str = "https://uat-512.acme.example/";

/// The factory's own reads through the gate: a status that lists #512's
/// preview up and #511's building, and a history that names #511 as the
/// pull request of 407's last cycle. Each answer asked of its `tehas answer`
/// is kept, and answered with `says`, or as tehas's samples record one.
#[derive(Default)]
struct Floors {
    answers: Mutex<Vec<AnswerAsk>>,
    says: Mutex<Option<Result<AnswerOutcome, AnswerFault>>>,
    /// Every question asked of its `tehas question`: the factory and the
    /// ticket.
    questions: Mutex<Vec<(String, u64)>>,
    /// What its next `tehas question` prints, in place of tehas's sample of
    /// a planning question; empty for exit 3, nothing waits.
    asks: Mutex<Option<&'static str>>,
    /// The number of the comment its planning question names, in place of
    /// the sample's: the World numbers comments itself.
    comment: Mutex<Option<u64>>,
    /// Places that are all taken once an answer is here, and who has them.
    fills: Mutex<Option<Arc<Places>>>,
    filled: Mutex<Vec<Place>>,
}

/// Every place of the annexes, taken by others.
fn all_places(places: &Arc<Places>) -> Vec<Place> {
    let one = |n: usize| {
        let by = By::annex(Some(format!("other-{n}")));
        places.take(&by, Some(&format!("f-{n}"))).ok()
    };
    (0..100).filter_map(one).collect()
}

/// tehas's samples of `tehas question --json`: a planning question and a
/// stop.
const QUESTION_PLAN: &str = include_str!("../../../../vendor/tehas/api/question.plan.json");
const QUESTION_PARK: &str = include_str!("../../../../vendor/tehas/api/question.sample.json");

/// tehas's samples of `tehas answer --json`: a stop's retry, and a planning
/// question's option 2.
const ANSWER_SAMPLE: &str = include_str!("../../../../vendor/tehas/api/answer.sample.json");
const ANSWER_OPTION: &str = include_str!("../../../../vendor/tehas/api/answer.option.json");

impl Floors {
    fn answers(&self) -> Vec<AnswerAsk> {
        self.answers.lock().unwrap().clone()
    }

    fn will_say(&self, says: Result<AnswerOutcome, AnswerFault>) {
        *self.says.lock().unwrap() = Some(says);
    }

    fn questions(&self) -> Vec<(String, u64)> {
        self.questions.lock().unwrap().clone()
    }

    /// What the next `tehas question` prints: a sample, or "" for nothing
    /// waiting.
    fn will_ask(&self, printed: &'static str) {
        *self.asks.lock().unwrap() = Some(printed);
    }
}

impl Floor for Floors {
    fn status<'a>(&'a self, _: &'a str, _: Place) -> Fut<'a, factory_api::Status> {
        Box::pin(async move {
            factory_api::Status::parse(
                &json!({
                    "api": 1, "time": "2026-11-18T12:00:00Z", "age": 1, "stale": false,
                    "state": "pass", "reasons": [], "paused": {"local": false, "label": false},
                    "limit": {"state": "none"}, "running": [],
                    "previews": [
                        {"number": 512, "state": "serving", "url": PREVIEW},
                        {"number": 511, "state": "building"},
                        {"number": 77, "state": "building"},
                    ],
                })
                .to_string(),
            )
            .map_err(|e| e.to_string())
        })
    }

    fn history<'a>(&'a self, _: &'a str, n: u64, _: Place) -> Fut<'a, factory_api::History> {
        Box::pin(async move {
            let cycles = if n == 407 {
                json!([{"kind": "work", "issue": 407,
                        "pr": "https://github.com/acme/acme-web/pull/511"}])
            } else {
                json!([])
            };
            factory_api::History::parse(&json!({"api": 1, "runs": cycles}).to_string())
                .map_err(|e| e.to_string())
        })
    }
    /// tehas's sample of the skills, for whichever host asks.
    fn skills<'a>(
        &'a self,
        _: &'a str,
        chat: factory_api::ChatHost,
        _: Place,
    ) -> Fut<'a, factory_api::PluginSkills> {
        Box::pin(async move {
            let sample = SKILLS.replace(
                r#""chat": "wizard""#,
                &format!(r#""chat": "{}""#, chat.word()),
            );
            factory_api::PluginSkills::from_exit(0, &sample, chat)
        })
    }

    /// tehas's sample of a planning question, or what the test set, as that
    /// issue's, read as the gate reads what tehas printed.
    fn question<'a>(
        &'a self,
        factory: &'a str,
        n: u64,
        _: Place,
    ) -> Fut<'a, factory_api::factory::QuestionOutcome> {
        self.questions.lock().unwrap().push((factory.to_owned(), n));
        let printed = self.asks.lock().unwrap().take().unwrap_or(QUESTION_PLAN);
        let comment = *self.comment.lock().unwrap();
        Box::pin(async move {
            let mut printed = printed.replace(r#""issue": 12"#, &format!(r#""issue": {n}"#));
            if let Some(c) = comment {
                printed = printed.replace(r#""comment": 4002"#, &format!(r#""comment": {c}"#));
            }
            let out = Output {
                status: Some(if printed.is_empty() { 3 } else { 0 }),
                stdout: printed.into_bytes(),
                stderr: String::new(),
                stderr_bytes: 0,
            };
            factory_api::factory::QuestionOutcome::read(n, &out)
        })
    }

    /// tehas's sample for the kind of question asked, as that issue's and
    /// that account's, read as the gate reads what tehas printed.
    fn answer<'a>(&'a self, _: &'a str, ask: &'a AnswerAsk, _: Place) -> Answering<'a> {
        Box::pin(async move {
            self.answers.lock().unwrap().push(ask.clone());
            if let Some(places) = self.fills.lock().unwrap().take() {
                *self.filled.lock().unwrap() = all_places(&places);
            }
            if let Some(says) = self.says.lock().unwrap().take() {
                return says;
            }
            let word = ask.choice().word().unwrap_or_default();
            let sample = match ask.choice() {
                Choice::Option(k) => {
                    ANSWER_OPTION.replace(r#""option": 2"#, &format!(r#""option": {k}"#))
                }
                Choice::Update => {
                    ANSWER_OPTION.replace(r#""choice": "option""#, r#""choice": "update""#)
                }
                Choice::Text(_) => ANSWER_OPTION
                    .replace(r#""choice": "option""#, r#""choice": "text""#)
                    .replace(r#""option": 2"#, r#""option": null"#),
                Choice::End => ANSWER_OPTION
                    .replace(r#""choice": "option""#, r#""choice": "end""#)
                    .replace(r#""option": 2"#, r#""option": null"#),
                _ => {
                    ANSWER_SAMPLE.replace(r#""choice": "retry""#, &format!(r#""choice": "{word}""#))
                }
            };
            let printed = sample
                .replace(r#""issue": 12"#, &format!(r#""issue": {}"#, ask.issue()))
                .replace(r#""by": "alice""#, &format!(r#""by": "{}""#, ask.by()));
            let out = Output {
                status: Some(0),
                stdout: printed.into_bytes(),
                stderr: String::new(),
                stderr_bytes: 0,
            };
            ask.outcome(&out).map_err(AnswerFault::Failed)
        })
    }
}

/// tehas's `api/plugin-skills.sample.json`, as factory-api's tests hold it.
pub(crate) const SKILLS: &str =
    include_str!("../../../factory-api/tests/fixtures/plugin-skills.json");

/// The factory's runs and consoles, as its MCP server gives them: 406 being
/// built in `work-406-2` after `work-406-1`, and no run of any other ticket.
/// A log read answers as tehas's `factory_log`, which its recorded answers
/// hold (`a_log_is_read_here_as_the_factories_answer_it`).
struct Runs {
    sessions: Mutex<BTreeMap<u64, Vec<Value>>>,
    logs: Mutex<BTreeMap<String, String>>,
    /// Whether every read of a log gives its size, as a factory may.
    sized: AtomicBool,
    /// Where each read of a log began; none is one that asked its size.
    reads: Mutex<Vec<Option<u64>>>,
    /// What `work-406-2`'s console becomes after each read, first to last.
    later: Mutex<VecDeque<String>>,
    /// What `factory_status` answers.
    status: Mutex<Value>,
    /// What is in doubt of each ticket's runs.
    doubts: Mutex<Vec<factory_read::Doubt>>,
    /// How many logs each run left that its list does not have.
    left_out: Mutex<BTreeMap<String, u64>>,
    /// Why the factory gives no run in full, where it gives none.
    refuses: Mutex<Option<String>>,
}

/// 406's console: colour, a progress line, and secrets.
const CONSOLE: &str = "\u{1b}[1mcargo test\u{1b}[0m\n\
     Compiling 10%\rCompiling 100%\n\
     GITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789\n\
     curl -H \"Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.e30.x\" https://api.example.org\n\
     test result: ok. 12 passed\n";

impl Default for Runs {
    fn default() -> Self {
        let run = |id: &str, ended: &str| {
            json!({"id": id, "kind": "work", "issue": 406, "started": "2026-11-21T09:00:00Z",
                   "ended": ended})
        };
        Runs {
            sessions: Mutex::new(BTreeMap::from([(
                406,
                vec![
                    run("work-406-2", ""),
                    run("work-406-1", "2026-11-20T10:00:00Z"),
                ],
            )])),
            logs: Mutex::new(BTreeMap::from([
                ("work-406-2".to_owned(), CONSOLE.to_owned()),
                ("work-406-1".to_owned(), "the first run\n".to_owned()),
            ])),
            sized: AtomicBool::new(false),
            reads: Mutex::default(),
            later: Mutex::default(),
            doubts: Mutex::default(),
            left_out: Mutex::default(),
            refuses: Mutex::default(),
            status: Mutex::new(
                json!({"api": 1, "status": "pass", "time": "2026-11-21T09:30:00Z",
                "cycles": [{"issue": 406, "running": true, "step": "implement",
                            "startedAt": "2026-11-21T09:00:00Z"}]}),
            ),
        }
    }
}

/// What a fake read gives, in the type the reader asks for.
fn typed<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}

impl Runs {
    fn page(&self, n: u64) -> Value {
        let s = self
            .sessions
            .lock()
            .unwrap()
            .get(&n)
            .cloned()
            .unwrap_or_default();
        json!({"api": 1, "sessions": s})
    }

    /// `factory_log`'s answer: `bytes` from `offset`, or the whole log
    /// gzipped, which here is its size alone.
    fn read_log(&self, id: &str, plain: Option<(u64, usize)>) -> Result<Value, String> {
        self.reads.lock().unwrap().push(plain.map(|(o, _)| o));
        let mut logs = self.logs.lock().unwrap();
        let text = logs.get(id).ok_or("no such log")?.clone();
        if let Some(next) = self.later.lock().unwrap().pop_front() {
            logs.insert("work-406-2".to_owned(), next);
        }
        let size = text.len();
        let mut out = json!({"api": 1, "id": id, "file": "console"});
        let Some((offset, bytes)) = plain else {
            out["size"] = json!(size);
            return Ok(out);
        };
        let offset = offset as usize;
        if offset > size {
            return Err(format!("offset is past the end; the size is {size}"));
        }
        let start = (offset..).find(|i| text.is_char_boundary(*i)).unwrap();
        let cut = (start + bytes).min(size);
        let mut end = (0..=cut).rfind(|i| text.is_char_boundary(*i)).unwrap();
        if end == start && start < size {
            end = (start + 1..).find(|i| text.is_char_boundary(*i)).unwrap();
        }
        // The factory knows the size where the line that ends its read, a
        // few bytes after the text, is the log's last.
        let seen = offset + bytes + 8;
        let last = text.trim_end_matches('\n').rfind('\n').map_or(0, |i| i + 1);
        if last <= seen || self.sized.load(Ordering::SeqCst) {
            out["size"] = json!(size);
        }
        if end < size {
            out["next"] = json!(end);
        }
        out["offset"] = json!(start);
        out["text"] = json!(&text[start..end]);
        Ok(out)
    }

    /// 406's console is `text` from now on, and its reads are counted anew.
    fn console(&self, text: &str) {
        let mut logs = self.logs.lock().unwrap();
        logs.insert("work-406-2".to_owned(), text.to_owned());
        self.reads.lock().unwrap().clear();
    }

    /// The reads made since the last look.
    fn reads(&self) -> Vec<Option<u64>> {
        std::mem::take(&mut self.reads.lock().unwrap())
    }
}

impl workshop::Consoles for Runs {
    /// The first run without an end is the one at work here.
    fn runs(&self, n: u64) -> Fut<'_, factory_read::TicketRuns> {
        Box::pin(async move {
            let lines: factory_api::mcp::SessionLines = typed(self.page(n))?;
            let ended = |run: &&Value| run["ended"].as_str().is_some_and(|e| !e.is_empty());
            let at_work = lines.sessions.iter().find(|run| !ended(run));
            let at_work = at_work.map(|run| run["id"].as_str().unwrap().to_owned());
            let doubts = self.doubts.lock().unwrap().clone();
            Ok(factory_read::TicketRuns::new(lines, at_work, doubts))
        })
    }

    fn session<'a>(&'a self, id: &'a str) -> Fut<'a, factory_api::mcp::SessionDetail> {
        Box::pin(async move {
            if let Some(why) = self.refuses.lock().unwrap().clone() {
                return Err(why);
            }
            let logs = if self.logs.lock().unwrap().contains_key(id) {
                json!([{"file": "console", "bytes": 1}])
            } else {
                json!([])
            };
            let left = self.left_out.lock().unwrap().get(id).copied();
            typed(json!({"id": id, "logs": logs, "logsLeftOut": left}))
        })
    }

    fn log<'a>(
        &'a self,
        id: &'a str,
        _: &'a str,
        offset: u64,
        bytes: usize,
    ) -> Fut<'a, factory_api::mcp::LogChunk> {
        Box::pin(async move { typed(self.read_log(id, Some((offset, bytes)))?) })
    }

    fn log_size<'a>(&'a self, id: &'a str, _: &'a str) -> Fut<'a, u64> {
        Box::pin(async move { typed(self.read_log(id, None)?["size"].take()) })
    }

    fn status(&self) -> Fut<'_, factory_api::mcp::StatusAnswer> {
        Box::pin(async move { typed(self.status.lock().unwrap().clone()) })
    }
}

/// Obeya's repository as a person reaches it: public, jules signed in,
/// the first filing numbered 1 as GitHub numbers it.
struct Report {
    world: World,
    person: crate::ports_fake::PersonSite,
    shaped: crate::site_shaped::Shaped,
    /// What happens as the first question of the repository is answered.
    first: Arc<Mutex<Option<Then>>>,
}

type Then = Box<dyn FnOnce() + Send>;

impl Report {
    fn new() -> Report {
        use tehas_ports::fake::{CodeHostOp, Faulty, Op};
        let world = World::new().named(workshop::report::REPO);
        let first: Arc<Mutex<Option<Then>>> = Arc::default();
        let then = Arc::clone(&first);
        let site = Faulty::new(FakeSite::new(&world)).when(
            Op::CodeHost(CodeHostOp::Facts),
            1,
            move |_| {
                let then = then.lock().unwrap().take();
                if let Some(then) = then {
                    then();
                }
            },
        );
        let shaped =
            crate::site_shaped::Shaped::new(Arc::new(site), &world, workshop::report::REPO, &[1]);
        let person = crate::ports_fake::PersonSite::new(shaped.site());
        Report {
            world,
            person,
            shaped,
            first,
        }
    }

    /// `person` may file and read the report's repository, known to the
    /// World by the key of their own session.
    fn register(&self, person: &Person) {
        self.world
            .clone()
            .person(person.key(), person.login.as_str());
        self.shaped.as_person(person.key(), &person.login);
    }

    /// The filings, (number, title, text, login).
    fn filed(&self) -> Vec<(u64, String, String, String)> {
        self.shaped.state.filed.lock().unwrap().clone()
    }
}

struct Rig {
    dir: TestDir,
    /// The person every rig session signs in as, with the key their
    /// sessions are known to the Worlds by.
    jules: Person,
    /// The bumps' pull requests, as GitHub numbers them.
    bumps: Arc<Bumps>,
    /// The factory's milestones and the sites they reach the World through.
    milestones: (MilestoneSetup, workshop_sync::milestones::Sites),
    floor: Arc<Floors>,
    /// The places of what is asked of the factories.
    places: Arc<Places>,
    runs: Arc<Runs>,
    /// Obeya's own repository, which a debug output is filed in.
    report: Report,
    doors: Doors,
    /// The handle of jules's sign-in.
    mine: String,
    app: Arc<App>,
    tracker: Arc<Tracker>,
    heard: Arc<Heard>,
    store: Arc<Store>,
}

/// The workshop with Obeya on for `FACTORY` alone, jules signed in; synced and
/// with its milestones read when `read` is set.
async fn rig_with(read: bool) -> Rig {
    rig_of(read, false).await
}

/// The workshop as [`rig_with`] makes it; with `release`, the factory has
/// release settings and GitHub to make releases with.
async fn rig_of(read: bool, release: bool) -> Rig {
    rig_rolling(read, release, settings::Roll::Off).await
}

/// [`rig_of`] with `roll` as the factory's `[release] roll`.
async fn rig_rolling(read: bool, release: bool, roll: settings::Roll) -> Rig {
    rig_kept(read, release, roll, settings::Milestones::Industry).await
}

/// [`rig_rolling`] with `mode` as the factory's milestones.
async fn rig_kept(
    read: bool,
    release: bool,
    roll: settings::Roll,
    mode: settings::Milestones,
) -> Rig {
    rig_keyed(read, release, roll, mode, crate::support::obeya_keys()).await
}

/// The read rig of [`rig`] with Obeya's key holding `grants` alone.
async fn rig_granted(grants: &[Grant]) -> Rig {
    let keys = AnnexKeys::new()
        .with_key("obeya".into(), OBEYA_KEY.into())
        .with_grants("obeya".into(), Grants::of(grants.iter().copied()));
    rig_keyed(
        true,
        false,
        settings::Roll::Off,
        settings::Milestones::Industry,
        keys,
    )
    .await
}

/// [`rig_kept`] with `keys` as the door's table.
async fn rig_keyed(
    read: bool,
    release: bool,
    roll: settings::Roll,
    mode: settings::Milestones,
    keys: AnnexKeys,
) -> Rig {
    rig_reporting(read, release, roll, mode, keys, true, true).await
}

/// [`rig_keyed`], with Obeya's repository given to the workshop as the
/// report site only when `report_site` is set: without it the workshop is
/// one whose settings set up no Obeya annex, which keeps none. Without
/// `listed` the workshop keeps no list of the factory's people.
async fn rig_reporting(
    read: bool,
    release: bool,
    roll: settings::Roll,
    mode: settings::Milestones,
    keys: AnnexKeys,
    report_site: bool,
    listed: bool,
) -> Rig {
    let dir = TestDir::new("obeya-routes");
    let store = Arc::new(Store::open(&dir.to_path_buf().join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(8);
    let heard = Arc::new(Heard::default());
    let sink: Arc<dyn Sink> = Arc::clone(&heard) as Arc<dyn Sink>;
    let app = App::new(
        Arc::clone(&store),
        notify,
        vec![(FACTORY.to_string(), sink)],
    );
    let sites = Sites::new(format!("http://{LANDING}"));
    app.sign_in_with(sites.with_factories([FACTORY.to_owned()]));
    app.obeya_with(
        ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into()).with_factories([FACTORY.to_string()]),
    );
    app.annex_keys_with(keys);
    app.set_known(Known {
        factories: [FACTORY.to_string(), OFF.to_string()].into(),
        repos: BTreeMap::from([
            (FACTORY.to_string(), REPO.to_string()),
            (OFF.to_string(), "acme/acme-api".to_string()),
        ]),
        endpoints: Vec::new(),
    });
    // The person of the rig: the World knows them, and the report's
    // World too, by the key their session holds.
    let jules = person("jules", TOKEN);
    let tracker = Arc::new(Tracker::new());
    tracker.sign_in(&jules);
    let setup = listed.then(|| Setup {
        factory: FACTORY.into(),
        repo: REPO.into(),
        tickets: settings::Tickets::Managed,
        markers: ["jules".to_owned(), MANAGED.to_owned()].into(),
        machine: workshop_sync::obeya::Machine {
            millwright: "acme-bot[bot]".into(),
            factory: "acme-bot".into(),
        },
    });
    app.keep_tickets(
        setup.into_iter().collect(),
        BTreeMap::from([(FACTORY.to_owned(), tracker.site())]),
    );
    let report = Report::new();
    report.register(&jules);
    if report_site {
        app.keep_report_site(report.person.site());
    }
    let floor = Arc::new(Floors::default());
    let places = Arc::<Places>::default();
    app.keep_floor(Arc::clone(&floor) as Arc<dyn Floor>, Arc::clone(&places));
    // A tehas 2.0 factory, as the sync reads its features.
    app.board().answer_read(FACTORY, true);
    let runs = Arc::new(Runs::default());
    app.keep_consoles(BTreeMap::from([(
        FACTORY.to_owned(),
        Arc::clone(&runs) as Arc<dyn workshop::Consoles>,
    )]));
    let bumps = Arc::new(Bumps::default());
    let site: Arc<dyn Site> = bumped(tracker.site(), Arc::clone(&bumps));
    let milestone_sites = workshop_sync::milestones::Sites {
        queue: workshop_sync::open_work::QueueSite::new(Arc::clone(&site)),
        person: Some(site),
    };
    let milestone_setup = MilestoneSetup {
        factory: FACTORY.into(),
        repo: REPO.into(),
        release: release.then(|| settings::Release {
            files: vec!["Cargo.toml".into()],
            pattern: "version = \"{version}\"".into(),
            roll,
        }),
        mode,
        control: Some(1),
        allowed: Default::default(),
    };
    app.keep_milestones(
        vec![milestone_setup.clone()],
        BTreeMap::from([(FACTORY.to_owned(), milestone_sites.clone())]),
    );
    if read {
        app.milestones_read(FACTORY, Ok(if release { offered() } else { milestones() }));
        app.synced(FACTORY, view(), vec![431]).await.unwrap();
        app.board().open_read(
            FACTORY,
            crate::ports_fake::open_items(issues()),
            BTreeMap::new(),
        );
    }
    let doors = Doors::of(&app, dir.path());
    let mine = doors.handle(jules.clone());
    Rig {
        dir,
        jules,
        bumps,
        milestones: (milestone_setup, milestone_sites),
        floor,
        places,
        runs,
        report,
        doors,
        mine,
        app,
        tracker,
        heard,
        store,
    }
}

async fn rig() -> Rig {
    rig_with(true).await
}

impl Rig {
    /// What an annex asks at the port, as far as the answer's head.
    async fn request(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> hyper::Response<Incoming> {
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let body = Full::new(Bytes::from(body));
        let ask = (method, LANDING, path);
        self.doors.open(ask, None, headers, body).await
    }

    /// The answer to `ask`, an address of the pages, for the sign-in of
    /// `handle`: the program asks it at its socket.
    async fn page(&self, ask: Ask<'_>, handle: &str, body: &str) -> (u16, Value) {
        let got = self.doors.ask(ask, Some(handle), &[], body).await;
        (got.status, got.json())
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (u16, Value) {
        let resp = self.request(method, path, headers, body).await;
        let status = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        (
            status,
            serde_json::from_str(&text).unwrap_or(Value::String(text)),
        )
    }

    /// `rest` under `/annex/obeya/f/<FACTORY>/` with Obeya's key and `session`.
    async fn obeya(
        &self,
        session: &str,
        method: &str,
        rest: &str,
        body: Option<Value>,
    ) -> (u16, Value) {
        self.send(
            method,
            &format!("/annex/obeya/f/{FACTORY}/{rest}"),
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
                ("x-industry-session", session),
            ],
            body,
        )
        .await
    }

    /// A frame session for jules, the way Obeya gets one.
    /// 434 in a planning session, the factory's question naming the
    /// comment that asks it.
    fn plan_434(&self) {
        self.tracker.insert(planning());
        let asked = self.tracker.comment_ids(434).last().copied();
        *self.floor.comment.lock().unwrap() = asked;
    }

    async fn session(&self) -> String {
        self.framed(&self.mine).await
    }

    /// A session of `login` beside the rig's own: opened, known to the
    /// World by the key of their own session, and handed to a frame.
    async fn signed_in(&self, login: &str, token: &str) -> String {
        let p = person(login, token);
        self.tracker.sign_in(&p);
        self.framed(&self.doors.handle(p)).await
    }

    /// The person's actor: the key their sessions are known by.
    fn jules_actor(&self) -> Actor {
        Actor::Person(tehas_ports::PersonKey::new(self.jules.key().to_owned()))
    }

    /// The milestone writes made as the person, as (issue, milestone).
    fn milestone_writes(&self) -> Vec<(u64, u64)> {
        self.tracker
            .world
            .wrote()
            .into_iter()
            .filter(|w| w.by.login.as_str() == "jules")
            .filter_map(|w| match w.what {
                Write::SetTarget {
                    ticket: TicketKey::Number(n),
                    target: Some(t),
                } => Some((n.get(), t.as_str().parse().unwrap())),
                _ => None,
            })
            .collect()
    }

    fn heard(&self) -> Vec<String> {
        self.heard.0.lock().unwrap().clone()
    }
}

fn units(board: &Value, slot: usize) -> Vec<Value> {
    board["slots"][slot]["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["pin"].clone())
        .collect()
}

#[tokio::test]
async fn every_route_wants_the_key_then_the_session() {
    let r = rig().await;
    let session = r.session().await;
    let path = format!("/annex/obeya/f/{FACTORY}/tickets");
    let (status, body) = r
        .send("GET", &path, &[("x-industry-session", &session)], None)
        .await;
    assert_eq!(status, 401);
    assert_eq!(body["title"], "Obeya's key is missing or wrong");
    let (status, body) = r
        .send(
            "GET",
            &path,
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
            ],
            None,
        )
        .await;
    assert_eq!(status, 401);
    assert_eq!(body["title"], "sign in first");
    let (status, _) = r.obeya("not-a-session", "GET", "tickets", None).await;
    assert_eq!(status, 401);
    // A cookie, or a person's handle, is no session here.
    let (status, _) = r
        .send(
            "GET",
            &path,
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
                ("cookie", &cookie_of_a_handle(&r.mine)),
                (PERSON, &r.mine),
            ],
            None,
        )
        .await;
    assert_eq!(status, 401);
}

/// Each `/annex/obeya/*` answer says the served APIs and their versions in
/// `x-industry-apis` (#2226): a refusal at the door, an answer and the
/// stream alike, from the one table industry says them from.
#[tokio::test]
async fn every_answer_says_the_served_apis() {
    let want = "obeya=2.4,view-list=2.0,a2ui=2.0,gateway=2.0,door=2.1";
    assert_eq!(
        wire::SERVED_APIS
            .iter()
            .map(|(api, v)| format!("{api}={v}"))
            .collect::<Vec<_>>()
            .join(","),
        want,
        "api/versions.toml names another set: change this test with it"
    );
    let r = rig().await;
    let session = r.session().await;
    let key = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
    ];
    let with_session = [key[0], key[1], ("x-industry-session", session.as_str())];
    for (path, headers, status) in [
        ("/annex/obeya/who".to_owned(), &[][..], 401),
        ("/annex/obeya/serves".to_owned(), &key[..], 200),
        (
            format!("/annex/obeya/f/{FACTORY}/tickets"),
            &with_session[..],
            200,
        ),
        (
            format!("/annex/obeya/f/{FACTORY}/events"),
            &with_session[..],
            200,
        ),
    ] {
        let resp = r.request("GET", &path, headers, None).await;
        assert_eq!(resp.status(), status, "{path}");
        assert_eq!(resp.headers()["x-industry-apis"], want, "{path}");
    }
}

/// The dispatcher's 400 for a path that is not plain is an answer under
/// the annex door too when the path is under `/annex/obeya/`, so it says
/// the served APIs like every other (#2457).
#[tokio::test]
async fn a_path_that_is_not_plain_under_the_door_says_the_served_apis() {
    let want = "obeya=2.4,view-list=2.0,a2ui=2.0,gateway=2.0,door=2.1";
    let r = rig().await;
    let key = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
    ];
    for path in [
        "/annex/obeya/../who",
        "/annex/obeya/./serves",
        &format!("/annex/obeya/f/{FACTORY}%2ftickets"),
        &format!("/annex/obeya/f/{FACTORY}%2Ftickets"),
    ] {
        for headers in [&[][..], &key[..]] {
            let resp = r.request("GET", path, headers, None).await;
            assert_eq!(resp.status(), 400, "{path}");
            assert_eq!(resp.headers()["x-industry-apis"], want, "{path}");
        }
    }
    for path in ["/a/../b", "/a/./b", "/a%2fb", "/annex/other/../who"] {
        // The port says them with every answer, so it tells no annex by them.
        let got = r.doors.at_the_port(("GET", LANDING, path), &key, "").await;
        assert_eq!(got.headers["x-industry-apis"], want, "{path}");
        assert!([400, 404].contains(&got.status), "{path}: {got:?}");
    }
}

#[tokio::test]
async fn a_factory_obeya_is_not_on_for_is_refused() {
    let r = rig().await;
    let session = r.session().await;
    for (method, rest) in [
        ("GET", "tickets"),
        ("GET", "queue"),
        ("GET", "releases"),
        ("GET", "skills"),
        ("GET", "ticket/431"),
        ("POST", "ticket/431/act"),
        ("POST", "ticket/431/withdraw"),
        ("POST", "ticket/431/change"),
        ("POST", "ticket/431/text"),
        ("GET", "activity?issue=431"),
        ("POST", "file"),
        ("GET", "events"),
    ] {
        let (status, body) = r
            .send(
                method,
                &format!("/annex/obeya/f/{OFF}/{rest}"),
                &[
                    ("x-industry-annex", "obeya"),
                    ("x-industry-annex-key", OBEYA_KEY),
                    ("x-industry-session", &session),
                ],
                Some(json!({})),
            )
            .await;
        assert_eq!(status, 404, "{rest}");
        assert_eq!(body["title"], "Obeya is not on for that factory", "{rest}");
    }
    let (status, body) = r.obeya(&session, "GET", "nothing", None).await;
    assert_eq!(status, 404);
    assert!(body["title"].is_string(), "a sentence, not a page: {body}");
}

/// The one sentence a route the annex's grants do not hold is refused
/// with, for every annex (#2271).
const GRANT_REFUSED: &str = "The annex holds no grant for this route.";

/// The refusal a route the grants do not hold answers, in the one error
/// shape (#2093).
fn grant_refused() -> Value {
    json!(site::problem_body(
        hyper::StatusCode::FORBIDDEN,
        "grant-refused",
        GRANT_REFUSED,
        &(),
    ))
}

impl Rig {
    /// `rest` under `/annex/obeya/` with Obeya's key and, when given,
    /// `session`: the annex asking as itself when there is none.
    async fn annex(&self, session: Option<&str>, method: &str, rest: &str) -> (u16, Value) {
        let mut headers = vec![
            ("x-industry-annex", "obeya"),
            ("x-industry-annex-key", OBEYA_KEY),
        ];
        if let Some(s) = session {
            headers.push(("x-industry-session", s));
        }
        let body = (method == "POST").then(|| json!({}));
        self.send(method, &format!("/annex/obeya/{rest}"), &headers, body)
            .await
    }
}

#[tokio::test]
async fn a_route_the_grants_do_not_hold_is_refused_with_the_one_sentence() {
    // #2271: Obeya's own grants (tehas-obeya #473 lists them; no queue).
    let r = rig_granted(&[
        Grant::Person,
        Grant::TicketsRead,
        Grant::TicketsWrite,
        Grant::ReleasesRead,
        Grant::ReleasesWrite,
        Grant::Events,
    ])
    .await;
    let session = r.session().await;
    let f = format!("f/{FACTORY}");
    let (status, body) = r
        .annex(Some(&session), "GET", &format!("{f}/tickets"))
        .await;
    assert_eq!(status, 200, "a granted route answers: {body}");
    for (method, rest) in [("GET", "queue"), ("POST", "queue")] {
        let (status, body) = r
            .annex(Some(&session), method, &format!("{f}/{rest}"))
            .await;
        assert_eq!(status, 403, "{method} {rest}: {body}");
        assert_eq!(body, grant_refused(), "{method} {rest}");
    }
    // The grant is asked before the factory is: a factory Obeya is not on
    // for answers the same refusal, so it says nothing of the factory.
    let (status, body) = r
        .annex(Some(&session), "GET", &format!("f/{OFF}/queue"))
        .await;
    assert_eq!((status, &body), (403, &grant_refused()));
}

#[tokio::test]
async fn each_route_asks_its_own_grant() {
    // #2271: with every grant but one, the routes of that one alone are
    // refused, with the session of a person who may read the factory.
    let routes: [(Grant, &[(&str, &str)]); 6] = [
        (
            Grant::TicketsRead,
            &[
                ("GET", "tickets"),
                ("GET", "ticket/431"),
                ("GET", "ticket/431/entry/1"),
                ("GET", "ticket/431/debug"),
                ("GET", "ticket/431/session"),
                ("GET", "activity"),
            ],
        ),
        (
            Grant::TicketsWrite,
            &[
                ("POST", "ticket/431/act"),
                ("POST", "ticket/431/comment"),
                ("POST", "ticket/431/withdraw"),
                ("POST", "ticket/431/change"),
                ("POST", "ticket/431/text"),
                ("POST", "file"),
            ],
        ),
        (Grant::QueueRead, &[("GET", "queue")]),
        (Grant::QueueWrite, &[("POST", "queue")]),
        (Grant::ReleasesRead, &[("GET", "releases")]),
        (
            Grant::ReleasesWrite,
            &[
                ("POST", "releases/plan"),
                ("POST", "releases/prepare"),
                ("POST", "releases/move"),
                ("POST", "releases/apply"),
                ("POST", "releases/release"),
            ],
        ),
    ];
    for (missing, rows) in routes {
        let held: Vec<Grant> = Grant::ALL
            .into_iter()
            .filter(|g| *g != missing && *g != Grant::FactoryRead)
            .collect();
        let r = rig_granted(&held).await;
        let session = r.session().await;
        for (method, rest) in rows {
            let path = format!("f/{FACTORY}/{rest}");
            let (status, body) = r.annex(Some(&session), method, &path).await;
            assert_eq!(
                (status, &body),
                (403, &grant_refused()),
                "{method} {rest} without {}",
                missing.word()
            );
        }
        // Every other route of the factory is not the grant's refusal.
        for (other, rows) in routes.iter().filter(|(g, _)| *g != missing) {
            for (method, rest) in rows.iter() {
                let path = format!("f/{FACTORY}/{rest}");
                let (_, body) = r.annex(Some(&session), method, &path).await;
                assert_ne!(
                    body["title"],
                    GRANT_REFUSED,
                    "{method} {rest} holds {} without {}",
                    other.word(),
                    missing.word()
                );
            }
        }
    }
}

#[tokio::test]
async fn without_person_the_annex_acts_for_no_one() {
    // #2271: every grant but `person`. Take, who and signout are refused,
    // and so is a factory's route with a session header: the grant is
    // asked before the session is read.
    let held: Vec<Grant> = Grant::ALL
        .into_iter()
        .filter(|g| *g != Grant::Person)
        .collect();
    let r = rig_granted(&held).await;
    for (method, rest) in [("POST", "take"), ("GET", "who"), ("POST", "signout")] {
        let (status, body) = r.annex(Some("any"), method, rest).await;
        assert_eq!((status, &body), (403, &grant_refused()), "{rest}");
    }
    let f = format!("f/{FACTORY}");
    for (method, rest) in [
        ("GET", "skills"),
        ("GET", "report"),
        ("POST", "report"),
        ("GET", "events"),
        ("GET", "ticket/431"),
        ("POST", "ticket/431/comment"),
        ("GET", "tickets"),
    ] {
        let (status, body) = r.annex(Some("any"), method, &format!("{f}/{rest}")).await;
        assert_eq!((status, &body), (403, &grant_refused()), "{rest}");
    }
    // The key's own route needs no grant: the recipe asks it.
    let (status, body) = r.annex(None, "GET", "serves").await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn an_annex_holding_no_grant_reaches_only_its_key_route() {
    let r = rig_granted(&[]).await;
    let (status, body) = r.annex(None, "GET", "serves").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["factories"], json!([FACTORY]));
    for (method, rest) in [
        ("POST", "take"),
        ("GET", "who"),
        ("GET", "f/acme-web/tickets"),
        ("GET", "f/acme-web/events"),
    ] {
        let (status, body) = r.annex(None, method, rest).await;
        assert_eq!((status, &body), (403, &grant_refused()), "{rest}");
    }
    // A wrong key is still the key's refusal: the grants are asked after it.
    let (status, body) = r
        .send(
            "GET",
            "/annex/obeya/who",
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", "wrong"),
            ],
            None,
        )
        .await;
    assert_eq!(status, 401);
    assert_eq!(body["title"], "Obeya's key is missing or wrong");
}

#[tokio::test]
async fn factory_read_reads_a_factory_as_the_annex_with_no_person() {
    // #2271: `factory.read` with the reads' own grants, and no `person`.
    let r = rig_granted(&[
        Grant::FactoryRead,
        Grant::TicketsRead,
        Grant::QueueRead,
        Grant::ReleasesRead,
    ])
    .await;
    let f = format!("f/{FACTORY}");
    let (status, body) = r.annex(None, "GET", &format!("{f}/tickets")).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["tickets"].as_array().map(Vec::len), Some(6), "{body}");
    let (status, body) = r.annex(None, "GET", &format!("{f}/queue")).await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = r.annex(None, "GET", &format!("{f}/releases")).await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = r
        .annex(None, "GET", &format!("{f}/activity?issue=431"))
        .await;
    assert_ne!(status, 401, "{body}");
    assert_ne!(status, 403, "{body}");
    // A factory it is not on for is not read.
    let (status, body) = r.annex(None, "GET", &format!("f/{OFF}/tickets")).await;
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["title"], "Obeya is not on for that factory");
    // What is one person's, and every write, is not the annex's to ask.
    for (method, rest) in [
        ("GET", "ticket/431"),
        ("GET", "events"),
        ("POST", "queue"),
        ("POST", "ticket/431/comment"),
        ("GET", "skills"),
    ] {
        let (status, body) = r.annex(None, method, &format!("{f}/{rest}")).await;
        assert_eq!((status, &body), (403, &grant_refused()), "{rest}");
    }
    // A session header is a person's ask, which the annex may not make.
    let (status, body) = r.annex(Some("any"), "GET", &format!("{f}/tickets")).await;
    assert_eq!((status, &body), (403, &grant_refused()));
}

#[tokio::test]
async fn factory_read_asks_the_route_s_own_grant_too() {
    let r = rig_granted(&[Grant::FactoryRead, Grant::TicketsRead]).await;
    let f = format!("f/{FACTORY}");
    let (status, _) = r.annex(None, "GET", &format!("{f}/tickets")).await;
    assert_eq!(status, 200);
    for rest in ["queue", "releases"] {
        let (status, body) = r.annex(None, "GET", &format!("{f}/{rest}")).await;
        assert_eq!((status, &body), (403, &grant_refused()), "{rest}");
    }
}

#[tokio::test]
async fn with_person_and_no_factory_read_a_read_still_wants_a_session() {
    // The reads an annex may make as itself still ask a person's session
    // of an annex without `factory.read`, as before grants.
    let r = rig_granted(&[Grant::Person, Grant::TicketsRead]).await;
    let (status, body) = r.annex(None, "GET", &format!("f/{FACTORY}/tickets")).await;
    assert_eq!(status, 401, "{body}");
    assert_eq!(body["title"], "sign in first");
}

#[tokio::test]
async fn the_skills_are_the_factory_s_for_obeya() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "skills", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["api"], 1);
    assert_eq!(body["chat"], "obeya");
    assert_eq!(body["skills"][0]["id"], "grill");
    assert_eq!(body["skills"].as_array().unwrap().len(), 2);
}

/// Without a place to read the factory a view and the skills are a 503 that
/// says so. A press that is done is no 503, which would say that it is not.
#[tokio::test]
async fn without_a_place_to_read_the_factory_obeya_is_told_so() {
    let r = rig().await;
    let session = r.session().await;
    let _full = all_places(&r.places);
    for path in ["ticket/432", "skills"] {
        let (status, body) = r.obeya(&session, "GET", path, None).await;
        assert_eq!(status, 503, "{path}: {body}");
        let said = body["title"].as_str().unwrap();
        assert!(
            said.contains("There is no place to read the factory just now"),
            "{path}: {said}"
        );
    }
    let start = Some(json!({"kind": "start"}));
    let (status, body) = r.obeya(&session, "POST", "ticket/432/act", start).await;
    assert_eq!(status, 502, "{body}");
    assert!(
        body["title"]
            .as_str()
            .unwrap()
            .starts_with("The press is done"),
        "{body}"
    );
    assert_eq!(r.tracker.writes().len(), 1);
}

/// An answer press of Obeya's has its place among the annexes': where they are
/// all taken nothing is sent, whatever the people's have left.
#[tokio::test]
async fn an_answer_from_obeya_has_its_place_among_the_annexes() {
    let r = rig().await;
    r.plan_434();
    let session = r.session().await;
    let full = all_places(&r.places);
    let press = Some(json!({"issue": 434, "choice": "option:2", "by": "jules"}));
    let act = "ticket/434/act";
    let (status, v) = r.obeya(&session, "POST", act, press.clone()).await;
    assert_eq!(status, 503, "{v}");
    let said = v["title"].as_str().unwrap();
    assert!(said.contains("Nothing was sent."), "{said}");
    assert!(r.floor.answers().is_empty());
    drop(full);
    let (status, v) = r.obeya(&session, "POST", act, press).await;
    assert_eq!(status, 200, "{v}");
}

/// Through an annex too, one account has one share under each of its logins, and
/// another account that has the same login has its own.
#[tokio::test]
async fn an_account_has_one_share_among_the_annexes_whatever_its_login() {
    let r = rig().await;
    r.plan_434();
    let session = r.session().await;
    let of = |login: &str, account: &str| {
        Person::signed_in(login.into(), account.into(), TOKEN.into(), i64::MAX)
    };
    // The account of jules, under a login it had before.
    let before = By::annex(Some(of("person-1", "id-jules").counted_as()));
    let one = |n: usize| r.places.take(&before, Some(&format!("f-{n}"))).ok();
    let full: Vec<_> = (0..100).map_while(one).collect();
    let press = Some(json!({"issue": 434, "choice": "option:2", "by": "jules"}));
    let all = [
        ("GET", "skills", None),
        ("GET", "ticket/434", None),
        ("POST", "ticket/434/act", press),
    ];
    for (method, path, body) in all.clone() {
        let (status, v) = r.obeya(&session, method, path, body).await;
        assert_eq!(status, 503, "{path}: {v}");
    }
    assert!(r.floor.answers().is_empty());

    let other = of("jules", "11");
    r.tracker.sign_in(&other);
    let other = r.framed(&r.doors.handle(other)).await;
    for (method, path, body) in all {
        let (status, v) = r.obeya(&other, method, path, body).await;
        assert_eq!(status, 200, "{path}: {v}");
    }

    drop(full);
    let (status, v) = r.obeya(&session, "GET", "ticket/434", None).await;
    assert_eq!(status, 200, "{v}");
}

/// So has the status that Obeya's releases show a bump's preview from.
#[tokio::test]
async fn the_releases_for_obeya_have_their_place_among_the_annexes() {
    let r = rig_of(true, true).await;
    release_github(&r);
    let session = r.session().await;
    let full = all_places(&r.places);
    let minor = Some(json!({"kind": "minor"}));
    r.obeya(&session, "POST", "releases/prepare", minor).await;
    assert_eq!(r.proposed(), ["jules"]);
    let (status, v) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(status, 503, "{v}");
    drop(full);
    let (status, v) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["release"]["minor"]["uat"]["state"], "building", "{v}");
}

/// An answer that was sent, and whose ticket then finds no place, is said to be
/// done: a 503 would say that nothing was sent.
#[tokio::test]
async fn an_answer_whose_ticket_finds_no_place_is_done() {
    let r = rig().await;
    r.plan_434();
    let session = r.session().await;
    *r.floor.fills.lock().unwrap() = Some(Arc::clone(&r.places));
    let press = Some(json!({"issue": 434, "choice": "option:2", "by": "jules"}));
    let (status, v) = r.obeya(&session, "POST", "ticket/434/act", press).await;
    assert_eq!(status, 502, "{v}");
    let said = v["title"].as_str().unwrap();
    assert!(said.starts_with("The press is done"), "{said}");
    assert_eq!(r.floor.answers().len(), 1);
}

/// Obeya's list is dated by the read the sync took, a kept one's own
/// time, not by the sync (#1736).
#[tokio::test]
async fn the_tickets_are_dated_by_the_read() {
    let r = rig().await;
    let session = r.session().await;
    let read_at = now() - 150;
    r.app
        .synced_at(FACTORY, view(), vec![431], read_at)
        .await
        .unwrap();
    let (status, body) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 200, "{body}");
    let at = chrono::DateTime::from_timestamp(read_at, 0)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert_eq!(body["generatedAt"], json!(at));
    let age = body["age"].as_i64().expect("an age in seconds");
    assert!((150..210).contains(&age), "{age}");
}

#[tokio::test]
async fn the_tickets_come_with_their_states_from_the_last_sync() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["managed"], true);
    assert!(body["generatedAt"].is_string());
    let by: BTreeMap<u64, Value> = body["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["issue"].as_u64().unwrap(), t.clone()))
        .collect();
    assert_eq!(by.len(), 6);
    assert_eq!(by[&431]["state"]["kind"], "needs_person");
    assert_eq!(by[&431]["asked"], true);
    assert_eq!(by[&433]["state"]["kind"], "in_review");
    assert_eq!(by[&431]["release"], "0.10.0");
    assert_eq!(by[&432]["urgent"], true);
    assert_eq!(by[&432]["state"]["kind"], "not_ready");
    assert_eq!(by[&406]["state"]["kind"], "running");
    assert_eq!(by[&405]["isEpic"], true);
    assert_eq!(by[&405]["parts"], json!([406, 407]));
    assert_eq!(by[&407]["epic"], json!({"epic": 405, "part": 2}));
    assert_eq!(by[&431]["place"], 1, "first in the start order");
    assert_eq!(by[&406]["place"], Value::Null, "running is not in line");
    // Nothing was read of the tickets as the person for the list.
    let before = r.tracker.world.sent_by(&r.jules_actor());
    r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(r.tracker.world.sent_by(&r.jules_actor()), before);
}

#[tokio::test]
async fn a_ticket_ready_to_merge_carries_its_pull_requests_preview() {
    let r = rig().await;
    let session = r.session().await;
    let (status, v) = r.obeya(&session, "GET", "ticket/433", None).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["state"]["kind"], "in_review");
    assert_eq!(v["preview"], json!({"url": PREVIEW, "state": "serving"}));
    // No pull request linked: the one its last cycle made, by its history.
    let (_, v) = r.obeya(&session, "GET", "ticket/407", None).await;
    assert_eq!(v["preview"], json!({"url": null, "state": "building"}));
}

#[tokio::test]
async fn the_list_reads_the_previews_behind_and_says_when_they_change() {
    let r = rig().await;
    let session = r.session().await;
    let resp = r
        .request(
            "GET",
            &format!("/annex/obeya/f/{FACTORY}/events"),
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
                ("x-industry-session", &session),
            ],
            None,
        )
        .await;
    let mut body = resp.into_body();
    let mut buf = String::new();
    next_event(&mut body, &mut buf, "queue").await;
    let preview = |tickets: &Value| {
        tickets["tickets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["issue"] == 433)
            .unwrap()["preview"]
            .clone()
    };
    // Not read yet: none is guessed, and the list asks no one first.
    let (status, list) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 200, "{list}");
    assert_eq!(preview(&list), Value::Null);
    // Read behind, the stream says to read the list again, and it has it.
    assert_eq!(next_event(&mut body, &mut buf, "tickets").await, json!({}));
    let (_, list) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(preview(&list), json!({"url": PREVIEW, "state": "serving"}));
    let open: Vec<&Value> = list["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["issue"] != 433)
        .collect();
    assert!(open.iter().all(|t| t["preview"].is_null()), "{list}");
}

#[tokio::test]
async fn before_the_first_sync_the_tickets_are_unread_not_guessed() {
    let r = rig_with(false).await;
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 200);
    assert_eq!(body["tickets"], json!([]));
    assert_eq!(body["generatedAt"], Value::Null);
    let (status, body) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(status, 200);
    assert_eq!(body["error"], "The releases have not been read yet.");
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "queue",
            Some(json!({"kind": "loose", "issue": 431, "at": 0})),
        )
        .await;
    assert_eq!(status, 409);
    assert_eq!(body["title"], "The work order has not been read yet.");
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/act",
            Some(json!({"kind": "top"})),
        )
        .await;
    assert_eq!(status, 409);
    assert_eq!(body["title"], "The work order has not been read yet.");
    assert!(r.tracker.writes().is_empty());
}

#[tokio::test]
async fn the_person_moves_the_work_order_under_their_own_name() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "queue", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["order"]["loose"], json!([431, 432]));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "queue",
            Some(json!({"kind": "loose", "issue": 432, "at": 0})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["order"]["loose"], json!([432, 431]));
    let heard = r.heard();
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert!(heard[0].starts_with("jules "), "{heard:?}");
    // Work under way moves too, its epic with it: a person may rank it.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "queue",
            Some(json!({"kind": "pin", "pin": {"issue": 406}, "at": 0})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "queue",
            Some(json!({"kind": "epic", "epic": 405, "at": 0})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["order"]["epics"][0], 405, "{body}");
    let (status, _) = r
        .obeya(&session, "POST", "queue", Some(json!({"kind": "sideways"})))
        .await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn the_releases_board_shows_current_next_and_the_backlog() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(status, 200, "{body}");
    assert!(body.get("live").is_none(), "{body}");
    assert_eq!(body["slots"][0]["slot"], "current");
    assert_eq!(body["slots"][0]["number"], 2);
    assert_eq!(body["slots"][0]["cap"], Value::Null);
    assert_eq!(body["slots"][1]["cap"], 10);
    assert_eq!(body["slots"][2]["cap"], Value::Null);
    assert_eq!(units(&body, 0), [json!({"issue": 431})]);
    assert_eq!(units(&body, 1), [json!({"epic": 405})]);
    assert_eq!(units(&body, 2), [json!({"issue": 432})]);
    assert_eq!(body["slots"][1]["units"][0]["frozen"], true);
    assert!(body["basis"].is_string());
    assert!(body["generatedAt"].is_string());
}

/// A rig whose last sync could not read two open tickets: #440, closed by
/// more than five open pull requests (`Unread(Cut)`), and #441, whose
/// answer did not parse. Each is kept with the sync's own words for it.
async fn rig_left_out() -> Rig {
    let r = rig().await;
    let says = |o: tehas_ports::Outcome| {
        workshop_sync::open_work::outcome_clause(&o, workshop_sync::open_work::Speaker::Plain)
    };
    r.app.board().open_read(
        FACTORY,
        crate::ports_fake::open_items(issues()),
        BTreeMap::from([
            (
                440,
                says(tehas_ports::Outcome::Unread(tehas_ports::Unread::Cut)),
            ),
            (
                441,
                says(tehas_ports::Outcome::Unread(tehas_ports::Unread::Malformed)),
            ),
        ]),
    );
    r
}

/// The issues an answer lists as `left_out`, checked: each once, ascending,
/// with words, and none of them also a row of the same answer.
fn left_out_of(body: &Value, rows: &BTreeSet<u64>) -> Vec<(u64, String)> {
    let listed: Vec<(u64, String)> = body["left_out"]
        .as_array()
        .unwrap_or_else(|| panic!("no left_out list: {body}"))
        .iter()
        .map(|u| {
            (
                u["issue"].as_u64().unwrap(),
                u["why"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let numbers: Vec<u64> = listed.iter().map(|(n, _)| *n).collect();
    assert!(numbers.windows(2).all(|w| w[0] < w[1]), "{body}");
    for (n, why) in &listed {
        assert!(!rows.contains(n), "#{n} is both a row and left out: {body}");
        assert!(!why.is_empty() && !why.contains('/'), "{why}");
    }
    listed
}

/// Every issue an answer of the releases board shows: its units' tickets
/// and pins.
fn board_rows(body: &Value) -> BTreeSet<u64> {
    let mut rows = BTreeSet::new();
    for slot in body["slots"].as_array().unwrap() {
        for unit in slot["units"].as_array().unwrap() {
            for t in unit["tickets"].as_array().unwrap() {
                rows.insert(t["issue"].as_u64().unwrap());
            }
            for key in ["epic", "issue"] {
                if let Some(n) = unit["pin"][key].as_u64() {
                    rows.insert(n);
                }
            }
        }
    }
    rows
}

/// A ticket the sync could not read never just vanishes: the tickets and
/// the releases answers list it under `left_out`, with the sync's words, and
/// never also as a row. A read that left nothing out has no `left_out`.
#[tokio::test]
async fn a_ticket_the_sync_could_not_read_is_listed_as_left_out_on_both_answers() {
    let r = rig().await;
    let session = r.session().await;
    let (_, tickets) = r.obeya(&session, "GET", "tickets", None).await;
    assert!(tickets.get("left_out").is_none(), "{tickets}");
    let (_, releases) = r.obeya(&session, "GET", "releases", None).await;
    assert!(releases.get("left_out").is_none(), "{releases}");

    let r = rig_left_out().await;
    let session = r.session().await;
    let want = [
        (440, "more than the read takes".to_owned()),
        (441, "the code host's answer could not be read".to_owned()),
    ];
    let (status, tickets) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 200, "{tickets}");
    let rows: BTreeSet<u64> = tickets["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["issue"].as_u64().unwrap())
        .collect();
    assert!(!rows.is_empty(), "{tickets}");
    assert_eq!(left_out_of(&tickets, &rows), want);
    let (status, releases) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(status, 200, "{releases}");
    let rows = board_rows(&releases);
    assert!(!rows.is_empty(), "{releases}");
    assert_eq!(left_out_of(&releases, &rows), want);

    // One that is a row is never also listed as left out.
    let mut left = BTreeMap::from(want.clone());
    left.insert(431, "more than the read takes".to_owned());
    r.app
        .board()
        .open_read(FACTORY, crate::ports_fake::open_items(issues()), left);
    let (_, tickets) = r.obeya(&session, "GET", "tickets", None).await;
    let rows: BTreeSet<u64> = tickets["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["issue"].as_u64().unwrap())
        .collect();
    assert!(rows.contains(&431), "{tickets}");
    assert_eq!(left_out_of(&tickets, &rows), want);
    let (_, releases) = r.obeya(&session, "GET", "releases", None).await;
    let rows = board_rows(&releases);
    assert!(rows.contains(&431), "{releases}");
    assert_eq!(left_out_of(&releases, &rows), want);
}

/// A World where #3 is ready, and #4, ready, has `closers` open pull
/// requests closing it.
fn closed_by(closers: u64) -> World {
    let ready = mark_of(ticket::READY);
    let world = World::new();
    world
        .clone()
        .ticket(3, |t| t.title("Fine").mark(ready.clone()));
    world
        .clone()
        .ticket(4, |t| t.title("Many closers").mark(ready));
    for no in 10..10 + closers {
        world
            .clone()
            .change(no, &format!("work-{no}"), |c| c.closes(4));
    }
    world
}

/// The wiring, through a real queue pass: a ticket with six open closers
/// does not read, and both answers list it in `left_out`. Once it is down
/// to five it reads, `left_out` is gone and it is a row again.
#[tokio::test]
async fn a_queue_pass_puts_a_ticket_that_did_not_read_in_left_out_and_takes_it_out() {
    let r = rig().await;
    let session = r.session().await;
    let tickets_rows = |body: &Value| -> BTreeSet<u64> {
        body["tickets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["issue"].as_u64().unwrap())
            .collect()
    };
    let cut = vec![(4, "more than the read takes".to_owned())];

    crate::watch::pass_over(
        &r.app,
        &r.store,
        factory_api::NEEDED.to_vec(),
        &closed_by(6),
    )
    .await
    .unwrap();
    let (status, tickets) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 200, "{tickets}");
    let rows = tickets_rows(&tickets);
    assert!(rows.contains(&3), "{tickets}");
    assert_eq!(left_out_of(&tickets, &rows), cut);
    let (status, releases) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(status, 200, "{releases}");
    assert_eq!(left_out_of(&releases, &board_rows(&releases)), cut);

    crate::watch::pass_over(
        &r.app,
        &r.store,
        factory_api::NEEDED.to_vec(),
        &closed_by(5),
    )
    .await
    .unwrap();
    let (_, tickets) = r.obeya(&session, "GET", "tickets", None).await;
    assert!(tickets.get("left_out").is_none(), "{tickets}");
    assert!(tickets_rows(&tickets).contains(&4), "{tickets}");
    let (_, releases) = r.obeya(&session, "GET", "releases", None).await;
    assert!(releases.get("left_out").is_none(), "{releases}");
    assert!(board_rows(&releases).contains(&4), "{releases}");
}

/// Tickets 3 and 4, ready, for the passes of IND-B82.
fn two_tickets() -> World {
    let ready = mark_of(ticket::READY);
    let world = World::new();
    world
        .clone()
        .ticket(3, |t| t.title("Fine").mark(ready.clone()));
    world.clone().ticket(4, |t| t.title("Quiet").mark(ready));
    world
}

/// A comment on `n` in `world` by `login`, its markers read out of `body`.
fn comment_in(world: &World, n: u64, login: &str, body: &str) {
    let (markers, body) = crate::ports_fake::read_markers(body);
    world
        .clone()
        .ticket(n, |t| t.comment_marked(login, &body, markers));
}

/// The tickets of `FACTORY` that `heard` was told changed since it was
/// last drained, in the order told.
fn tickets_heard(heard: &mut broadcast::Receiver<Change>) -> Vec<u64> {
    let mut told = Vec::new();
    while let Ok(c) = heard.try_recv() {
        if let Change::Ticket(f, n) = c
            && f == FACTORY
        {
            told.push(n);
        }
    }
    told
}

/// Through real queue passes: the first read of the tickets tells nothing;
/// a pass that reads #3's logbook changed tells #3 once, and the stream
/// hints `ticket` for it, while #4, unchanged, tells nothing; the same read
/// again, and a pass that fails, tell nothing (IND-B82).
#[tokio::test]
async fn a_queue_pass_that_reads_a_tickets_logbook_changed_hints_that_ticket_once() {
    let r = rig().await;
    let session = r.session().await;
    let world = two_tickets();
    let mut heard = r.app.board().changes.subscribe();
    let pass =
        |features: Vec<&'static str>| crate::watch::pass_over(&r.app, &r.store, features, &world);
    pass(factory_api::NEEDED.to_vec()).await.unwrap();
    assert!(
        tickets_heard(&mut heard).is_empty(),
        "the first read of a ticket tells nothing"
    );

    let resp = r
        .request(
            "GET",
            &format!("/annex/obeya/f/{FACTORY}/events"),
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
                ("x-industry-session", &session),
            ],
            None,
        )
        .await;
    assert_eq!(resp.status(), 200);
    let mut body = resp.into_body();
    let mut buf = String::new();
    next_event(&mut body, &mut buf, "queue").await;

    comment_in(&world, 3, "jules", "Per address, please.");
    pass(factory_api::NEEDED.to_vec()).await.unwrap();
    assert_eq!(
        tickets_heard(&mut heard),
        [3],
        "#3's new logbook entry tells #3 once, and #4 nothing"
    );
    assert_eq!(
        next_event(&mut body, &mut buf, "ticket").await,
        json!({"issue": 3})
    );

    pass(factory_api::NEEDED.to_vec()).await.unwrap();
    assert!(
        tickets_heard(&mut heard).is_empty(),
        "the same read again tells nothing"
    );

    comment_in(&world, 3, "jules", "And per account.");
    assert!(pass(Vec::new()).await.is_err(), "the pass fails");
    assert!(
        tickets_heard(&mut heard).is_empty(),
        "a failed pass tells nothing"
    );
}

/// A millwright act is a comment of its own, so it changes the ticket's
/// acts and its logbook at once: the pass tells the ticket once
/// (IND-B82).
#[tokio::test]
async fn a_millwright_act_that_changes_the_acts_and_the_logbook_hints_the_ticket_once() {
    let r = rig().await;
    let world = two_tickets();
    let mut heard = r.app.board().changes.subscribe();
    crate::watch::pass_over(&r.app, &r.store, factory_api::NEEDED.to_vec(), &world)
        .await
        .unwrap();
    assert!(tickets_heard(&mut heard).is_empty());

    comment_in(
        &world,
        3,
        "acme-bot[bot]",
        "<!-- tehas:millwright issue=3 action=retry -->\nTrying again.",
    );
    crate::watch::pass_over(&r.app, &r.store, factory_api::NEEDED.to_vec(), &world)
        .await
        .unwrap();
    assert_eq!(
        tickets_heard(&mut heard),
        [3],
        "both changed, and #3 is told once"
    );
    let open = r.app.board().tabs[FACTORY].synced.lock().unwrap().open[&3].clone();
    assert_eq!(
        workshop_sync::obeya::item_millwright_acts(&open, 3)[0]["what"],
        "The millwright asked the factory to try again.",
        "the act is read as one"
    );
}

/// A ticket whose logbook a sync reads changed is forgotten from the kept
/// issue reads before its hint, so the re-read the hint asks for shows the
/// new entry, though the page read it less than `ISSUE_FRESH` before and
/// a re-read without the sync is served the kept read (IND-B82).
#[tokio::test]
async fn a_ticket_a_sync_reads_changed_is_read_afresh_on_its_hint() {
    let r = rig().await;
    let session = r.session().await;
    let said = "Per address, please.";
    let shows = |v: &Value| {
        v["logbook"]
            .as_array()
            .unwrap_or_else(|| panic!("no logbook: {v}"))
            .iter()
            .any(|e| e["text"].as_str().unwrap_or("").contains(said))
    };
    let pass = || {
        crate::watch::pass_over(
            &r.app,
            &r.store,
            factory_api::NEEDED.to_vec(),
            &r.tracker.world,
        )
    };
    pass().await.unwrap();
    let (status, before) = r.obeya(&session, "GET", "ticket/431", None).await;
    assert_eq!(status, 200, "{before}");
    assert!(!shows(&before), "{before}");

    r.tracker.comment(431, "jules", said);
    let (_, kept) = r.obeya(&session, "GET", "ticket/431", None).await;
    assert!(
        !shows(&kept),
        "with no sync, the kept read is served: {kept}"
    );

    let mut heard = r.app.board().changes.subscribe();
    pass().await.unwrap();
    assert_eq!(tickets_heard(&mut heard), [431], "the sync tells #431 once");
    let (status, after) = r.obeya(&session, "GET", "ticket/431", None).await;
    assert_eq!(status, 200, "{after}");
    assert!(shows(&after), "the re-read is fresh: {after}");
}

#[tokio::test]
async fn auto_release_is_planned_then_applied_on_the_same_board_only() {
    let r = rig().await;
    let session = r.session().await;
    let (status, plan) = r
        .obeya(&session, "POST", "releases/plan", Some(json!({})))
        .await;
    assert_eq!(status, 200, "{plan}");
    // The urgent bug goes to next, after the epic under way that stays
    // there; Auto release puts nothing in current.
    assert_eq!(plan["moved"], 1);
    assert_eq!(plan["urgent"], 1);
    let moves = plan["plan"]["moves"].as_array().unwrap();
    assert_eq!(moves.len(), 1, "{plan}");
    assert_eq!(moves[0]["pin"], json!({"issue": 432}));
    assert_eq!(moves[0]["to"], "next");
    assert!(r.milestone_writes().is_empty(), "a plan writes nothing");

    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/apply",
            Some(json!({"basis": "0000"})),
        )
        .await;
    assert_eq!(status, 409);
    assert_eq!(
        body["title"],
        "The releases changed since the plan was made. Look at the new plan."
    );
    assert!(r.milestone_writes().is_empty());

    let basis = plan["plan"]["basis"].clone();
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/apply",
            Some(json!({"basis": basis})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["moved"], 1);
    assert_eq!(r.milestone_writes(), [(432, 3)]);
    let (_, board) = r.obeya(&session, "GET", "releases", None).await;
    // Current keeps what a person put there; the bug follows the epic.
    assert_eq!(units(&board, 0), [json!({"issue": 431})]);
    assert_eq!(
        units(&board, 1),
        [json!({"epic": 405}), json!({"issue": 432})]
    );
    assert_eq!(board["slots"][1]["units"][1]["tickets"][0]["chosen"], true);
    assert!(
        r.heard()
            .iter()
            .any(|h| h.starts_with("jules applied Auto release"))
    );
    // The same plan once more is on another board now.
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "releases/apply",
            Some(json!({"basis": basis})),
        )
        .await;
    assert_eq!(status, 409);
}

/// Auto release over a next release that holds more than its ten: what it moves back to
/// the backlog is kept with the code host's own event of the move and the release it was
/// planned out of. What it moves the other way is not.
#[tokio::test]
async fn what_auto_release_moves_back_is_kept_as_the_plan_s() {
    let r = rig().await;
    let session = r.session().await;
    let more = 501..509;
    for n in more.clone() {
        let title = format!("More work {n}");
        // As the code host has it, which tells when a ticket was filed in a milestone.
        let filed = tehas_ports::Happened::Targeted(Some(tehas_ports::TargetId::new("3")));
        let of = |t: tehas_ports::fake::TicketSpec| {
            let t = t.title(&title).target("3");
            t.event(filed, Some("jules"), Some(tehas_ports::At::new(500)))
        };
        r.tracker.world.clone().ticket(n, of);
    }
    {
        let mut synced = r.app.board().tabs[FACTORY].synced.lock().unwrap();
        let view = synced.view.as_mut().unwrap();
        for n in more {
            view.loose.insert(n, item(n, State::CanStart));
            view.releases.insert(n, v(11));
        }
    }
    let press = |to: &'static str, body: Value| r.obeya(&session, "POST", to, Some(body));
    let (status, plan) = press("releases/plan", json!({})).await;
    assert_eq!(status, 200, "{plan}");
    let basis = plan["plan"]["basis"].clone();
    let (status, body) = press("releases/apply", json!({"basis": basis})).await;
    assert_eq!(status, 200, "{body}");
    let wrote = r.milestone_writes();
    let back: Vec<u64> = wrote.iter().filter(|(_, m)| *m == 4).map(|w| w.0).collect();
    assert!(!back.is_empty() && wrote.contains(&(432, 3)), "{wrote:?}");
    let kept = r.store.releases(FACTORY).unwrap().planned;
    assert_eq!(kept.keys().copied().collect::<Vec<_>>(), back, "{kept:?}");
    for (n, p) in &kept {
        assert_eq!((p.out_of, p.event.by.as_str()), (3, "jules"), "{n}");
    }
    // Moved on by hand it is a person's again.
    let one = back[0];
    let to_next = json!({"pin": {"issue": one}, "to": "next", "at": 0});
    let (status, body) = press("releases/move", to_next).await;
    assert_eq!(status, 200, "{body}");
    let kept = r.store.releases(FACTORY).unwrap().planned;
    assert!(!kept.contains_key(&one), "{kept:?}");
}

#[tokio::test]
async fn a_person_moves_a_ticket_to_another_release() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/move",
            Some(json!({"pin": {"issue": 431}, "to": "next", "at": 0})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(
        body["said"]
            .as_str()
            .unwrap()
            .starts_with("#431 is in the next release"),
        "{body}"
    );
    assert_eq!(r.milestone_writes(), [(431, 3)]);
    let (_, board) = r.obeya(&session, "GET", "releases", None).await;
    // Within a release the work order keeps epics before loose tickets.
    assert_eq!(
        units(&board, 1),
        [json!({"epic": 405}), json!({"issue": 431})]
    );
    assert!(units(&board, 0).is_empty());
    assert!(
        r.heard()
            .iter()
            .any(|h| h == "jules moved #431 to the next release")
    );
    let (_, q) = r.obeya(&session, "GET", "queue", None).await;
    assert_eq!(
        q["order"]["loose"][0], 431,
        "the order follows the board: {q}"
    );
}

#[tokio::test]
async fn a_move_on_a_board_that_changed_is_not_made() {
    let r = rig().await;
    let session = r.session().await;
    let (_, board) = r.obeya(&session, "GET", "releases", None).await;
    let seen = board["basis"].clone();
    assert!(seen.is_string(), "{board}");
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/move",
            Some(json!({"pin": {"issue": 431}, "to": "next", "at": 0, "basis": "0000"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["title"],
        "The releases changed since you last looked. Look at them again, and move it once more."
    );
    assert!(r.milestone_writes().is_empty());
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/move",
            Some(json!({"pin": {"issue": 431}, "to": "next", "at": 0, "basis": seen})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(r.milestone_writes(), [(431, 3)]);
    // The same move once more was made on the board before it.
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "releases/move",
            Some(json!({"pin": {"issue": 431}, "to": "current", "at": 0, "basis": seen})),
        )
        .await;
    assert_eq!(status, 409);
}

#[tokio::test]
async fn work_under_way_and_its_epic_move_to_another_release() {
    let r = rig().await;
    let session = r.session().await;
    // #406 is running, so epic #405 is frozen; a person moves it anyway.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/move",
            Some(json!({"pin": {"issue": 406}, "to": "backlog", "at": 0})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let writes = r.milestone_writes();
    assert!(writes.contains(&(405, 4)), "{writes:?}");
    assert!(writes.contains(&(406, 4)), "{writes:?}");
    let (_, board) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(units(&board, 2)[0], json!({"epic": 405}), "{board}");
    assert_eq!(board["slots"][2]["units"][0]["frozen"], true, "{board}");
    // And back, named by the epic.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/move",
            Some(json!({"pin": {"epic": 405}, "to": "next"})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (_, board) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(units(&board, 1), [json!({"epic": 405})], "{board}");
    // An epic never joins current: it takes bugs and chores only.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/move",
            Some(json!({"pin": {"epic": 405}, "to": "current"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "releases/move",
            Some(json!({"pin": 431, "to": "later"})),
        )
        .await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn the_ticket_view_carries_its_kind_its_text_and_the_millwrights_ask() {
    let r = rig().await;
    let session = r.session().await;
    let (status, v) = r.obeya(&session, "GET", "ticket/431", None).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["state"]["kind"], "needs_person");
    assert_eq!(v["text"], "What issue 431 asks for.");
    assert_eq!(v["preview"], Value::Null, "no pull request");
    assert_eq!(v["you"], "jules");
    assert_eq!(
        v["millwright"]["ask"],
        json!({"question": "Per account or per address?", "options": ["Per account", "Per address"],
               "answers": true})
    );
    assert_eq!(
        v["millwright"]["acts"][0]["what"],
        "The millwright asks: Per account or per address?"
    );
    assert!(v["walk"]["may_withdraw"].is_boolean(), "{v}");
    let (status, v) = r.obeya(&session, "GET", "ticket/406", None).await;
    assert_eq!(status, 200);
    assert_eq!(v["state"]["kind"], "running");
    assert_eq!(
        v["walk"],
        json!({"may_withdraw": false, "may_change": false})
    );
    assert_eq!(v["millwright"]["ask"], Value::Null);
    let (status, body) = r.obeya(&session, "GET", "ticket/999", None).await;
    assert_eq!(status, 404);
    assert!(body["title"].is_string());
    let (status, _) = r.obeya(&session, "GET", "ticket/0431", None).await;
    assert_eq!(status, 400);
    let (status, e) = r
        .obeya(&session, "GET", "ticket/431/entry/opened", None)
        .await;
    assert_eq!(status, 200, "{e}");
    assert_eq!(e["kind"], "opened");
}

#[tokio::test]
async fn a_press_is_the_ticket_pages_own_and_written_as_the_person() {
    let r = rig().await;
    let session = r.session().await;
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/act",
            Some(json!({"kind": "start"})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert!(v["state"]["kind"].as_str().is_some());
    let writes = r.tracker.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].0, 432);
    assert_eq!(writes[0].1.add, vec![ticket::READY]);
    assert_eq!(writes[0].2, "jules", "written as the person");
    // The same refusals as the ticket page's.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/406/act",
            Some(json!({"kind": "hold", "reason": "wait"})),
        )
        .await;
    assert_eq!(status, 409);
    assert!(
        body["title"]
            .as_str()
            .unwrap()
            .starts_with("A cycle runs on it"),
        "{body}"
    );
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/act",
            Some(json!({"kind": "log", "text": "Noted."})),
        )
        .await;
    assert_eq!(status, 400);
    assert_eq!(body["title"], "A comment is posted with its own press.");
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/act",
            Some(json!({"kind": "dance"})),
        )
        .await;
    assert_eq!(status, 400);
    assert_eq!(r.tracker.writes().len(), 1);
}

/// The close posted on `n` and the reason it closed with.
fn closed(r: &Rig) -> Vec<(u64, Option<queue::ticket::Reason>, String)> {
    r.tracker
        .writes()
        .into_iter()
        .map(|(n, step, token)| {
            assert_eq!(token, "jules", "written as the person");
            (n, step.close, step.comment)
        })
        .collect()
}

#[tokio::test]
async fn a_ticket_is_closed_as_completed_as_the_person() {
    use queue::ticket::Reason;
    let r = rig().await;
    let session = r.session().await;
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/act",
            Some(json!({"kind": "close", "reason": "completed"})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["said"], "#432 is closed as completed.");
    assert_eq!(v["issue"], 432);
    assert_eq!(
        closed(&r),
        vec![(
            432,
            Some(Reason::Completed),
            "jules closed this as completed.".to_owned()
        )]
    );
    let step = &r.tracker.writes()[0].1;
    assert_eq!(step.remove, queue::ticket::CLOSE_REMOVES.to_vec());
    // The press is in the person's chat, in plain words.
    let chat = v["chat"].as_array().unwrap();
    assert!(
        chat.iter()
            .any(|c| c["text"] == "jules closed this as completed"),
        "{v}"
    );
}

#[tokio::test]
async fn a_ticket_in_review_is_closed_as_not_planned_with_a_note() {
    use queue::ticket::Reason;
    let r = rig().await;
    let session = r.session().await;
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/433/act",
            Some(json!({"kind": "close", "reason": "not_planned", "note": "  Not this year. "})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(
        v["said"],
        "#433 is closed as not planned. Its pull request #512 stays open."
    );
    assert_eq!(
        closed(&r),
        vec![(
            433,
            Some(Reason::NotPlanned),
            "Not this year.\n\njules closed this as not planned.".to_owned()
        )]
    );
    // A note longer than a close takes is refused, and nothing written.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/act",
            Some(json!({"kind": "close", "reason": "completed", "note": "a".repeat(2001)})),
        )
        .await;
    assert_eq!(status, 409);
    assert_eq!(body["title"], "A note is at most 2000 characters.");
    assert_eq!(r.tracker.writes().len(), 1);
}

#[tokio::test]
async fn a_duplicate_names_a_ticket_here() {
    use queue::ticket::Reason;
    let r = rig().await;
    let session = r.session().await;
    for (asked, why) in [
        (
            json!({"kind": "close", "reason": "duplicate"}),
            "Name the ticket it duplicates.",
        ),
        (
            json!({"kind": "close", "reason": "duplicate", "of": 432}),
            "#432 cannot duplicate itself.",
        ),
        (
            json!({"kind": "close", "reason": "duplicate", "of": 999}),
            "There is no ticket #999 here.",
        ),
        (
            json!({"kind": "close", "reason": "completed", "of": 431}),
            "Only a duplicate names another ticket.",
        ),
    ] {
        let (status, body) = r
            .obeya(&session, "POST", "ticket/432/act", Some(asked.clone()))
            .await;
        assert_eq!(status, 409, "{asked}: {body}");
        assert_eq!(body["title"], why, "{asked}");
    }
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/act",
            Some(json!({"kind": "close", "reason": "spam"})),
        )
        .await;
    assert_eq!(status, 400);
    assert!(r.tracker.writes().is_empty());
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/act",
            Some(json!({"kind": "close", "reason": "duplicate", "of": 431, "note": "Same."})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["said"], "#432 is closed as a duplicate of #431.");
    assert_eq!(
        closed(&r),
        vec![(
            432,
            Some(Reason::Duplicate),
            "Duplicate of #431.\n\nSame.\n\njules closed this as a duplicate of #431.".to_owned()
        )]
    );
}

#[tokio::test]
async fn a_ticket_being_built_or_an_epic_with_open_parts_is_not_closed() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/406/act",
            Some(json!({"kind": "close", "reason": "completed"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["title"],
        "#406 is being worked on. It can be closed once that ends."
    );
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/405/act",
            Some(json!({"kind": "close", "reason": "not_planned"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["title"],
        "Epic #405 has 2 open tickets. Close them first."
    );
    // A closed ticket is closed already.
    r.tracker.close(432);
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/act",
            Some(json!({"kind": "close", "reason": "completed"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["title"], "It is closed already.");
    assert!(r.tracker.writes().is_empty());
    // Before the queue is read, whether it is worked on cannot be told.
    let r = rig_with(false).await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/act",
            Some(json!({"kind": "close", "reason": "completed"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["title"], "The work order has not been read yet.");
    assert!(r.tracker.writes().is_empty());
}

#[tokio::test]
async fn a_reader_without_access_closes_nothing() {
    let r = rig().await;
    let session = r.session().await;
    r.tracker.person.hide(true);
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/act",
            Some(json!({"kind": "close", "reason": "completed"})),
        )
        .await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(
        body["title"],
        "Your account cannot read this factory's repository."
    );
    assert!(r.tracker.writes().is_empty());
}

#[tokio::test]
async fn the_ticket_view_offers_close_with_its_reasons() {
    let r = rig().await;
    let session = r.session().await;
    let close = |v: &Value| {
        v["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["kind"] == "close")
            .cloned()
            .unwrap()
    };
    let (status, v) = r.obeya(&session, "GET", "ticket/432", None).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(
        close(&v),
        json!({"kind": "close", "text": "Close", "enabled": true, "why": null,
               "reasons": ["completed", "not_planned", "duplicate"]})
    );
    let (_, v) = r.obeya(&session, "GET", "ticket/406", None).await;
    assert_eq!(close(&v)["enabled"], false);
    assert_eq!(
        close(&v)["why"],
        "#406 is being worked on. It can be closed once that ends."
    );
    let (_, v) = r.obeya(&session, "GET", "ticket/405", None).await;
    assert_eq!(
        close(&v)["why"],
        "Epic #405 has 2 open tickets. Close them first."
    );
}

#[tokio::test]
async fn a_press_needs_an_account_the_factory_takes_work_from() {
    let r = rig().await;
    // A second person, not among the factory's markers.
    let session = r.signed_in("teammate", TOKEN).await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/act",
            Some(json!({"kind": "start"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["title"], workshop_sync::ticket_chat::NOT_ALLOWED);
    assert!(r.tracker.writes().is_empty());
}

#[tokio::test]
async fn a_comment_where_the_millwright_asks_is_held_until_it_answers() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(json!({"text": "Per account."})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["title"],
        "The millwright waits for an answer here. This comment will be taken as your answer."
    );
    assert_eq!(
        body["ask"]["options"],
        json!(["Per account", "Per address"])
    );
    assert!(r.tracker.writes().is_empty(), "nothing posted");

    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(json!({"text": "Per account.", "answers_ask": true})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    // The note's address, as the site gives it.
    assert!(!body["url"].as_str().unwrap().is_empty(), "{body}");
    let writes = r.tracker.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].1.comment, "Per account.");
    assert!(writes[0].1.add.is_empty() && writes[0].1.remove.is_empty());
    assert_eq!(writes[0].2, "jules", "written as the person");
}

/// A comment on 431 by `login`, after the millwright's ask.
fn after_the_ask(r: &Rig, login: &str) {
    r.tracker.comment(431, login, "Per address.");
}

#[tokio::test]
async fn only_a_comment_of_someone_who_may_write_answers_the_ask() {
    let r = rig().await;
    r.tracker.writer("teammate");
    let session = r.session().await;
    // A reader's comment: the millwright passes over it, so the ask is open.
    after_the_ask(&r, "passer-by");
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(json!({"text": "Per account."})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert!(body["ask"].is_object());
    let (_, view) = r.obeya(&session, "GET", "ticket/431", None).await;
    assert!(view["millwright"]["ask"].is_object(), "{view}");
    // A writer's comment answered it: a new comment is a plain one.
    after_the_ask(&r, "Teammate");
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(json!({"text": "Per account."})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (_, view) = r.obeya(&session, "GET", "ticket/431", None).await;
    assert_eq!(view["millwright"]["ask"], Value::Null, "{view}");
    assert_eq!(
        r.tracker.person.logins_asked(),
        3,
        "each login asked once, then kept"
    );
}

/// A managed user of an enterprise who may write is taken as one: their
/// comment answers the ask, and they press and hold as themselves.
#[tokio::test]
async fn a_managed_user_who_may_write_answers_presses_and_holds() {
    let r = rig().await;
    r.tracker.writer(MANAGED);
    let session = r.signed_in(MANAGED, TOKEN).await;
    let (status, view) = r.obeya(&session, "GET", "ticket/431", None).await;
    assert_eq!(status, 200, "{view}");
    assert_eq!(view["millwright"]["ask"]["answers"], true, "{view}");
    for press in [
        json!({"kind": "start"}),
        json!({"kind": "hold", "reason": "not yet"}),
    ] {
        let (status, v) = r
            .obeya(&session, "POST", "ticket/432/act", Some(press))
            .await;
        assert_eq!(status, 200, "{v}");
    }
    let writes = r.tracker.writes();
    assert!(writes.iter().all(|w| w.2 == MANAGED), "{writes:?}");
    let held = "Held by person-1_acme: not yet";
    assert!(
        writes.iter().any(|w| w.1.comment.starts_with(held)),
        "{writes:?}"
    );
    // The factory takes no answer under this login, and the press says so.
    r.plan_434();
    let answer = json!({"issue": 434, "choice": "retry", "by": MANAGED});
    let (status, v) = r
        .obeya(&session, "POST", "ticket/434/act", Some(answer))
        .await;
    let says = Some(workshop_sync::ticket_chat::ANSWER_LOGIN);
    assert_eq!((status, v["title"].as_str()), (400, says), "{v}");
}

#[tokio::test]
async fn a_comment_of_someone_who_may_not_write_is_an_ordinary_one() {
    let r = rig().await;
    // A second person who may read the repository but not write to it.
    let session = r.signed_in("passer-by", TOKEN).await;
    let (status, view) = r.obeya(&session, "GET", "ticket/431", None).await;
    assert_eq!(status, 200, "{view}");
    assert_eq!(view["millwright"]["ask"]["answers"], false, "{view}");
    // The millwright would pass over it, so it is posted with no question.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(json!({"text": "Per address, I think."})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(r.tracker.writes()[0].1.comment, "Per address, I think.");
    // For jules, who may write, the same ask waits on an answer.
    let jules = r.session().await;
    let (_, view) = r.obeya(&jules, "GET", "ticket/431", None).await;
    assert_eq!(view["millwright"]["ask"]["answers"], true, "{view}");
}

#[tokio::test]
async fn where_write_access_cannot_be_told_a_comment_is_held_as_an_answer() {
    let r = rig().await;
    let session = r.session().await;
    // Whether jules may read the repository is kept; whether they may
    // write to it cannot be told.
    assert_eq!(r.obeya(&session, "GET", "tickets", None).await.0, 200);
    r.tracker.person.standing_fails(Some(Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    }));
    let (status, view) = r.obeya(&session, "GET", "ticket/431", None).await;
    assert_eq!(status, 200, "{view}");
    assert_eq!(view["millwright"]["ask"]["answers"], true, "{view}");
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(json!({"text": "Per account."})),
        )
        .await;
    assert_eq!(status, 409);
    assert!(r.tracker.writes().is_empty());
}

/// The body of `POST .../ticket/<n>/comment` with a key: the person's
/// words, an answer to the millwright's ask, and the key Obeya gives the
/// press so a repeat is not posted twice.
fn asked_with_key(text: &str, key: &str) -> Value {
    json!({"text": text, "answers_ask": true, "key": key})
}

/// How many comments of `text` jules's presses have put on ticket 431.
fn note_posts(r: &Rig, text: &str) -> usize {
    r.tracker
        .writes()
        .iter()
        .filter(|(n, w, l)| *n == 431 && w.comment == text && l == "jules")
        .count()
}

/// Refine was removed: Obeya's press of it is told so and what to ask for
/// instead, and nothing is written.
#[tokio::test]
async fn a_refine_press_from_obeya_is_refused_with_what_to_ask_instead() {
    let r = rig().await;
    let session = r.session().await;
    for body in [
        json!({"kind": "refine"}),
        json!({"kind": "refine", "by": "jules"}),
    ] {
        let (status, why) = r
            .obeya(&session, "POST", "ticket/432/act", Some(body.clone()))
            .await;
        assert_eq!(status, 400, "{body}: {why}");
        assert!(
            why.to_string()
                .contains(workshop_sync::ticket_chat::REFINE_REMOVED),
            "{why}"
        );
    }
    assert!(r.tracker.writes().is_empty());
}

/// A press GitHub answered nothing has left a cut: its note is at GitHub
/// and its end is not. One repeat is finishing that cut; a second repeat
/// of the same key must not become a fresh press of the same comment once
/// the cut is taken. The read that lets the second repeat through is the
/// read it acts on, and the cut is taken once.
#[tokio::test]
async fn a_keyed_comment_repeated_while_one_is_finishing_its_cut_posts_once() {
    let r = rig().await;
    let session = r.session().await;
    // The first press: GitHub posted the note and its answer was lost.
    *r.tracker.shaped.state.lose.lock().unwrap() = Some(crate::site_shaped::Loss::Posted);
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_ne!(status, 200, "the press with no answer: {body}");
    assert!(
        r.store.cut(FACTORY, 431, JULES).unwrap().is_some(),
        "the press left a cut"
    );
    assert_eq!(note_posts(&r, "One word."), 1, "the note is at GitHub once");
    // Another repeat takes the cut and is finishing it while this press
    // stands between its two reads: the cut is gone when it comes to act.
    let fired = Arc::new(AtomicUsize::new(0));
    let f = Arc::clone(&fired);
    let person = r.tracker.person.clone();
    let p = person.clone();
    let store = Arc::clone(&r.store);
    person.after_read(move || {
        if f.fetch_add(1, Ordering::SeqCst) == 0 {
            let s = Arc::clone(&store);
            p.after_read(move || {
                s.clear_cut(FACTORY, 431, JULES).unwrap();
            });
        }
    });
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 409, "the repeat whose cut was taken: {body}");
    assert_eq!(body["title"], workshop::web::CUT_TAKEN, "{body}");
    assert_eq!(
        note_posts(&r, "One word."),
        1,
        "the comment went out once: {:?}",
        r.tracker.writes()
    );
    // A further repeat posts nothing more either.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 409, "the next repeat: {body}");
    assert_eq!(note_posts(&r, "One word."), 1);
}

#[tokio::test]
async fn a_comment_with_a_key_repeated_posts_once_and_answers_the_first_url() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let first = body["url"].as_str().unwrap().to_owned();
    assert!(!first.is_empty(), "{body}");
    let writes = r.tracker.writes();
    assert_eq!(writes.len(), 1, "the key pressed once");
    assert_eq!(writes[0].1.comment, "One word.");
    assert_eq!(writes[0].2, "jules", "written as the person");
    // The same person, ticket and key again: the first press answers, and
    // GitHub is not pressed a second time.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["url"], first, "the first press's url");
    let writes = r.tracker.writes();
    assert_eq!(writes.len(), 1, "one press in all: {writes:?}");
}

#[tokio::test]
async fn a_comment_with_a_key_repeated_after_an_unfinished_press_posts_once() {
    let r = rig().await;
    let session = r.session().await;
    // The first press does not come back: GitHub did not say whether it
    // took the note, so the press ended without a url.
    *r.tracker.refuse.lock().unwrap() = Some(Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    });
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_ne!(status, 200, "the unfinished press: {body}");
    assert_eq!(body["url"], Value::Null, "{body}");
    assert_eq!(note_posts(&r, "One word."), 0);
    // GitHub answers again; the same person presses the same key again:
    // the comment is not on the ticket, so this press finishes the first.
    *r.tracker.refuse.lock().unwrap() = None;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "the repeat: {body}");
    assert_eq!(note_posts(&r, "One word."), 1, "{:?}", r.tracker.writes());
}

/// A press the handler's own checks refuse before GitHub is pressed must
/// leave no key behind: the same person with their own sign-in may press
/// the key at once, as no press of it ever went.
#[tokio::test]
async fn a_comment_key_refused_without_the_persons_own_sign_in_leaves_no_claim() {
    let r = rig().await;
    // jules's access is read once with their token and kept; a sign-in
    // that holds no token of theirs then reaches the press.
    let _ = r.obeya(&r.session().await, "GET", "ticket/431", None).await;
    let notoken = r.signed_in("jules", "").await;
    let (status, body) = r
        .obeya(
            &notoken,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["title"], workshop_sync::ticket_chat::NO_OWN_SIGN_IN);
    // The refusal took no press and left no claim: the key presses now.
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(
        status, 200,
        "the key after the refused press: {status} {body}"
    );
    assert_ne!(body["url"], Value::Null, "{body}");
    assert_eq!(r.tracker.writes().len(), 1, "one comment in all");
}

/// A `key` the handler will not take is a bad request before anything
/// else: empty once trimmed, longer than the cap, or not a word at all.
/// None of them reaches the claim or GitHub.
#[tokio::test]
async fn a_comment_key_said_wrong_is_a_bad_request() {
    let r = rig().await;
    let session = r.session().await;
    for (key, says) in [
        (json!(""), "the empty key"),
        (json!("x".repeat(201)), "the key over the cap"),
        (json!(7), "the key that is not a word"),
    ] {
        let (status, body) = r
            .obeya(
                &session,
                "POST",
                "ticket/431/comment",
                Some(json!({"text": "One word.", "answers_ask": true, "key": key})),
            )
            .await;
        assert_eq!(status, 400, "{says}: {body}");
    }
    assert!(r.tracker.writes().is_empty(), "nothing posted");
}

/// The ask's guard is asked of the issue before any claim: a keyed
/// comment held by the ask leaves no key behind, so the press after it is
/// held by the ask again, not by a claim that never pressed.
#[tokio::test]
async fn a_comment_with_a_key_held_by_the_ask_is_held_by_the_ask_again() {
    let r = rig().await;
    let session = r.session().await;
    let asked = json!({"text": "Per account.", "key": "chat-9"});
    let (status, body) = r
        .obeya(&session, "POST", "ticket/431/comment", Some(asked.clone()))
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["title"],
        "The millwright waits for an answer here. This comment will be taken as your answer."
    );
    let (status, body) = r
        .obeya(&session, "POST", "ticket/431/comment", Some(asked))
        .await;
    assert_eq!(status, 409, "the press after the held one: {body}");
    assert_eq!(
        body["title"],
        "The millwright waits for an answer here. This comment will be taken as your answer.",
        "the ask holds it again: no claim was ever taken"
    );
    assert!(r.tracker.writes().is_empty(), "nothing posted");
    // The held key is not spent: the same press that says it answers goes.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(json!({"text": "Per account.", "answers_ask": true, "key": "chat-9"})),
        )
        .await;
    assert_eq!(status, 200, "the key after the ask: {body}");
    assert_eq!(r.tracker.writes().len(), 1, "one comment in all");
}

/// A key that already posted answers its own address whatever the ticket
/// and the sign-in have become since: the row is read first, before any
/// guard or wall, so the lost 200 is answered at once and nothing is
/// posted again.
#[tokio::test]
async fn a_comment_key_that_posted_answers_its_url_after_the_ticket_locks() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let first = body["url"].as_str().unwrap().to_owned();
    // A cycle begins on the ticket: it is locked now.
    r.tracker.world.clone().ticket(432, |t| {
        t.mark(mark_of(ticket::READY))
            .mark(mark_of(ticket::RUNNING))
    });
    // The press whose 200 was lost comes back: the comment is on GitHub,
    // so the key answers its url and nothing is posted again.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "the retry of the posted key: {body}");
    assert_eq!(body["url"], first, "the first press's url");
    assert_eq!(r.tracker.writes().len(), 1, "one comment in all");
}

/// The same for the sign-in: a key that already posted answers its url to
/// a session that holds no token of its own, as its comment is on GitHub
/// already and the press is over.
#[tokio::test]
async fn a_comment_key_that_posted_answers_its_url_without_a_token() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let first = body["url"].as_str().unwrap().to_owned();
    let notoken = r.signed_in("jules", "").await;
    let (status, body) = r
        .obeya(
            &notoken,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "the retry without a token: {body}");
    assert_eq!(body["url"], first, "the first press's url");
    assert_eq!(r.tracker.writes().len(), 1, "one comment in all");
}

#[tokio::test]
async fn a_comment_key_from_another_person_is_a_different_entry() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let first = body["url"].as_str().unwrap().to_owned();
    // Another person with the same key on the same ticket: their own
    // press, not an answer from the first entry.
    let other = r.signed_in("teammate", TOKEN).await;
    let (status, body) = r
        .obeya(
            &other,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_ne!(body["url"], first, "the other person pressed");
    let theirs = body["url"].as_str().unwrap().to_owned();
    let writes = r.tracker.writes();
    assert_eq!(
        writes.len(),
        2,
        "each person's key pressed once: {writes:?}"
    );
    assert_eq!(writes[1].1.comment, "One word.");
    assert_eq!(writes[1].2, "teammate", "written as the person");
    // Each person repeating their own key answers their own entry: the
    // entries are kept apart by the login as well as the key.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["url"], first, "jules's own entry");
    let (status, body) = r
        .obeya(
            &other,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["url"], theirs, "the teammate's own entry");
    let writes = r.tracker.writes();
    assert_eq!(
        writes.len(),
        2,
        "each entry pressed once in all: {writes:?}"
    );
}

#[tokio::test]
async fn a_comment_key_on_another_ticket_is_a_different_entry() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let first = body["url"].as_str().unwrap().to_owned();
    // The same key on another ticket: its own press.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_ne!(body["url"], first, "the other ticket pressed");
    let on_432 = body["url"].as_str().unwrap().to_owned();
    let writes = r.tracker.writes();
    assert_eq!(
        writes.len(),
        2,
        "each ticket's key pressed once: {writes:?}"
    );
    assert_eq!(writes[1].0, 432);
    // Repeating the key answers each ticket's own entry: the entries are
    // kept apart by the ticket as well as the key.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["url"], first, "431's own entry");
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/comment",
            Some(asked_with_key("One word.", "chat-9")),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["url"], on_432, "432's own entry");
    let writes = r.tracker.writes();
    assert_eq!(
        writes.len(),
        2,
        "each entry pressed once in all: {writes:?}"
    );
}

#[tokio::test]
async fn a_comment_without_a_key_presses_as_today() {
    let r = rig().await;
    let session = r.session().await;
    let asked = json!({"text": "One word.", "answers_ask": true});
    let (status, body) = r
        .obeya(&session, "POST", "ticket/431/comment", Some(asked.clone()))
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = r
        .obeya(&session, "POST", "ticket/431/comment", Some(asked))
        .await;
    assert_eq!(status, 200, "{body}");
    let writes = r.tracker.writes();
    assert_eq!(
        writes.len(),
        2,
        "a keyless comment presses each time: {writes:?}"
    );
    assert!(
        writes
            .iter()
            .all(|w| w.1.comment == "One word." && w.2 == "jules"),
        "{writes:?}"
    );
}

#[tokio::test]
async fn every_route_wants_a_person_who_may_read_the_repository() {
    let r = rig().await;
    let session = r.session().await;
    r.tracker.person.hide(true);
    for (method, rest) in [
        ("GET", "tickets"),
        ("GET", "queue"),
        ("POST", "queue"),
        ("GET", "releases"),
        ("POST", "releases/plan"),
        ("POST", "releases/apply"),
        ("POST", "releases/move"),
        ("POST", "releases/prepare"),
        ("POST", "releases/release"),
        ("GET", "ticket/431"),
        ("GET", "ticket/431/entry/opened"),
        ("GET", "ticket/406/session"),
        ("POST", "ticket/431/act"),
        ("POST", "ticket/431/comment"),
        ("POST", "ticket/431/withdraw"),
        ("POST", "ticket/431/change"),
        ("POST", "ticket/431/text"),
        ("GET", "activity?issue=431"),
        ("POST", "file"),
        ("GET", "events"),
    ] {
        let (status, body) = r.obeya(&session, method, rest, Some(json!({}))).await;
        assert_eq!(status, 403, "{method} {rest}: {body}");
        assert_eq!(
            body["title"], "Your account cannot read this factory's repository.",
            "{method} {rest}"
        );
    }
    assert!(r.tracker.writes().is_empty());
}

#[tokio::test]
async fn a_sign_in_github_no_longer_takes_is_refused_and_ended() {
    let r = rig().await;
    let revoked = person("jules", "gho_revoked");
    let handle = r.doors.handle(revoked.clone());
    let session = r.framed(&handle).await;
    // GitHub no longer takes this session's token.
    r.tracker
        .world
        .sign_out(&tehas_ports::PersonKey::new(revoked.key().to_owned()));
    let (status, body) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 401, "{body}");
    assert!(body["title"].is_string());
    // The code host refuses each read, so the next 401 does not say that it ended.
    assert!(!r.lives(&handle), "the sign-in has ended");
    let (status, _) = r.obeya(&session, "GET", "queue", None).await;
    assert_eq!(status, 401, "every Obeya session of the login ended");
}

#[tokio::test]
async fn what_github_said_of_a_reader_is_kept_a_while() {
    let r = rig().await;
    let session = r.session().await;
    let jules = r.jules_actor();
    for _ in 0..3 {
        let (status, _) = r.obeya(&session, "GET", "tickets", None).await;
        assert_eq!(status, 200);
    }
    // The repository's facts and who jules is, asked once as them, then kept.
    assert_eq!(r.tracker.world.sent_by(&jules), 2, "asked once, then kept");
    // A repository GitHub cannot be asked about now: refused, not guessed.
    let r = rig().await;
    let session = r.session().await;
    r.tracker.person.facts_fail(Some(Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    }));
    let (status, body) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 502, "{body}");
    assert!(body["title"].is_string());
}

#[tokio::test]
async fn a_comment_with_no_ask_open_is_posted_and_an_empty_one_is_not() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/comment",
            Some(json!({"text": "  It fails on save.  "})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(r.tracker.writes()[0].1.comment, "It fails on save.");
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/comment",
            Some(json!({"text": "   "})),
        )
        .await;
    assert_eq!(status, 400);
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/406/comment",
            Some(json!({"text": "Hello"})),
        )
        .await;
    assert_eq!(status, 409, "work under way takes no comment: {body}");
    assert_eq!(r.tracker.writes().len(), 1);
}

/// The parts the tracker was asked to make, as (parent, child).
fn sub_links(r: &Rig) -> Vec<(u64, u64)> {
    r.tracker
        .person_writes()
        .into_iter()
        .filter_map(|(_, w)| match w {
            Write::AddPart { parent, child } => Some((ticket_no(&parent), ticket_no(&child))),
            _ => None,
        })
        .collect()
}

/// A part `child` of `parent`, as the tracker is asked for it.
fn link(parent: u64, child: u64) -> (u64, u64) {
    (parent, child)
}

/// The marks put on as a person, as (ticket, label).
fn labelled(r: &Rig) -> Vec<(u64, String)> {
    r.tracker
        .person_writes()
        .into_iter()
        .filter_map(|(n, w)| match w {
            Write::Mark { mark, .. } => Some((n, label_of(&mark))),
            _ => None,
        })
        .collect()
}

/// The marks put on as the App, as (ticket, label).
fn marked_by_app(r: &Rig) -> Vec<(u64, String)> {
    r.tracker
        .world
        .wrote()
        .into_iter()
        .filter(|w| w.by.kind == AccountKind::Ours)
        .filter_map(|w| match w.what {
            Write::Mark { ticket, mark } => Some((ticket_no(&ticket), label_of(&mark))),
            _ => None,
        })
        .collect()
}

/// The issues filed, each as {title, body}, every one as jules.
fn posted(r: &Rig) -> Vec<Value> {
    r.tracker
        .shaped
        .state
        .filed
        .lock()
        .unwrap()
        .iter()
        .map(|(_, title, text, login)| {
            assert_eq!(login, "jules");
            json!({"title": title, "body": text})
        })
        .collect()
}

#[tokio::test]
async fn sub_tickets_filed_into_an_epic_join_its_parts_in_its_release() {
    let r = rig().await;
    let session = r.session().await;
    let filing = json!({
        "draft": "d1", "kind": "idea", "title": "Export", "body": "Export the list.",
        "epic": 405,
        "subs": [{"title": "CSV", "body": "As CSV."}, {"title": "PDF", "body": "As PDF."}],
    });
    let (status, body) = r
        .obeya(&session, "POST", "file", Some(filing.clone()))
        .await;
    assert_eq!(status, 200, "{body}");
    // No parent of their own: the answer names the epic they joined.
    assert_eq!(body["number"], 405);
    assert_eq!(
        body["url"],
        "https://github.example/acme/acme-web/issues/405"
    );
    assert_eq!(body["epic"], 405);
    assert_eq!(
        body["subs"],
        json!([
            {"number": 42, "url": "https://github.example/acme/acme-web/issues/42"},
            {"number": 43, "url": "https://github.example/acme/acme-web/issues/43"},
        ])
    );
    assert_eq!(body["release"]["slot"], "next");
    assert_eq!(sub_links(&r), [link(405, 42), link(405, 43)]);
    assert_eq!(r.milestone_writes(), [(42, 3), (43, 3)]);
    let filed = posted(&r);
    assert_eq!(filed.len(), 2);
    assert_eq!(filed[0]["title"], "CSV");
    assert!(labelled(&r).is_empty(), "an idea gets no label");
    assert!(
        filed[0]["body"]
            .as_str()
            .unwrap()
            .starts_with("Shaped with the ticket wizard.")
    );
    // Pressed again, nothing is filed twice.
    let (status, again) = r.obeya(&session, "POST", "file", Some(filing)).await;
    assert_eq!(status, 200, "{again}");
    assert_eq!(again["subs"], body["subs"]);
    assert_eq!(posted(&r).len(), 2);
}

#[tokio::test]
async fn one_ticket_filed_into_an_epic_is_one_sub_issue_of_it() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "file",
            Some(
                json!({"draft": "d2", "kind": "idea", "title": "Export", "body": "B",
                "epic": 405, "subs": []}),
            ),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["number"], 42);
    assert_eq!(body["epic"], 405);
    assert_eq!(body["subs"], json!([]));
    assert_eq!(sub_links(&r), [link(405, 42)]);
    assert_eq!(r.milestone_writes(), [(42, 3)]);
    assert_eq!(posted(&r).len(), 1);
}

#[tokio::test]
async fn a_new_idea_with_sub_tickets_is_a_parent_with_its_sub_issues() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "file",
            Some(json!({"draft": "d3", "kind": "idea", "title": "Export", "body": "B",
                "subs": [{"title": "CSV", "body": "As CSV."}, {"title": "PDF", "body": "As PDF."}]})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["number"], 42);
    assert_eq!(body["epic"], Value::Null);
    assert_eq!(body["subs"].as_array().unwrap().len(), 2);
    assert_eq!(body["release"]["slot"], "backlog");
    assert_eq!(sub_links(&r), [link(42, 43), link(42, 44)]);
    assert_eq!(r.milestone_writes(), [(42, 4), (43, 4), (44, 4)]);
    assert_eq!(posted(&r)[0]["title"], "Export");
}

#[tokio::test]
async fn a_filing_with_no_epic_goes_to_the_backlog() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "file",
            Some(json!({"draft": "p1", "kind": "problem", "title": "Save fails", "body": "It fails."})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["release"]["slot"], "backlog");
    assert_eq!(body["subs"], json!([]));
    assert_eq!(r.milestone_writes(), [(42, 4)]);
    assert!(sub_links(&r).is_empty());
    // A problem carries the project's bug mark, put on as the App since
    // the adapter host lets no person set a mark, so it is urgent: the
    // label `bug`, as 1.x put it on (tehas-app/tehas-industry#3115).
    assert_eq!(marked_by_app(&r), [(42, "bug".to_owned())]);
    assert!(labelled(&r).is_empty());
}

/// The adapter host lets no person set a mark: the App puts the `bug`
/// mark on, so the ticket is urgent and reaches its release all the same
/// (tehas-app/tehas-industry#3115).
#[tokio::test]
async fn a_problem_filed_where_a_person_may_not_mark_is_marked_by_the_app() {
    let r = rig().await;
    let session = r.session().await;
    r.tracker.no_person_mark.store(true, Ordering::SeqCst);
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "file",
            Some(json!({"draft": "p1", "kind": "problem", "title": "Save fails", "body": "It fails."})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    // The mark is on the ticket, set by the App: nothing of the person's
    // chose it.
    assert_eq!(marked_by_app(&r), [(42, "bug".to_owned())]);
    assert!(labelled(&r).is_empty());
    // And it is in its release.
    assert_eq!(r.milestone_writes(), [(42, 4)]);
}

/// Files a problem whose mark does not go on: it is refused with the words
/// of a lost mark, nobody marked anything, and the ticket is in its release
/// all the same.
async fn refused_mark_yet_placed(r: &Rig, session: &str) {
    let (status, body) = r
        .obeya(
            session,
            "POST",
            "file",
            Some(json!({"draft": "p1", "kind": "problem", "title": "Save fails", "body": "It fails."})),
        )
        .await;
    assert!(marked_by_app(r).is_empty(), "{:?}", marked_by_app(r));
    assert!(labelled(r).is_empty(), "{:?}", labelled(r));
    assert_eq!(status, 502, "{body}");
    assert_eq!(
        body["title"],
        "#42 was filed, but could not be marked as a problem."
    );
    assert_eq!(r.milestone_writes(), [(42, 4)]);
}

/// The App marks for a person who may triage alone, as GitHub held the
/// person's own write to it. One who may only read gets no release either,
/// since it is set as them: the one answer says both, and the filed ticket
/// shows on the next sync (tehas-app/tehas-industry#3115).
#[tokio::test]
async fn a_person_who_may_not_triage_is_told_of_the_mark_and_the_release() {
    let r = rig().await;
    let session = r.session().await;
    r.tracker.person.set_standing(Some(Standing::Read));
    let wanted = quiet_sync(&r).await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "file",
            Some(json!({"draft": "p1", "kind": "problem", "title": "Save fails", "body": "It fails."})),
        )
        .await;
    assert_eq!(posted(&r).len(), 1, "it is filed");
    assert!(marked_by_app(&r).is_empty(), "{:?}", marked_by_app(&r));
    assert!(labelled(&r).is_empty(), "{:?}", labelled(&r));
    assert!(r.milestone_writes().is_empty());
    let said = format!(
        "#42 was filed, but could not be marked as a problem, and could not be put in {}.",
        shown(4, 12).title
    );
    assert_eq!(
        (status, body["title"].as_str()),
        (502, Some(said.as_str())),
        "{body}"
    );
    assert!(sync_woken(&wanted).await, "a sync is asked for");
}

/// The factory's wake, with no sync asked for yet.
async fn quiet_sync(r: &Rig) -> Arc<tokio::sync::Notify> {
    let wanted = r.app.board().sync_wanted(FACTORY).unwrap();
    // A sync asked for before the filing is not the filing's.
    let _ = tokio::time::timeout(Duration::from_millis(10), wanted.notified()).await;
    wanted
}

/// Whether the next sync was asked for, so that what is filed shows at once.
async fn sync_woken(wanted: &tokio::sync::Notify) -> bool {
    tokio::time::timeout(Duration::from_secs(5), wanted.notified())
        .await
        .is_ok()
}

/// Whatever fails after a ticket was filed, the sync is woken, so the ticket
/// shows: a release that does not take it, a part that is not linked, and a
/// later ticket of the filing that is not made
/// (tehas-app/tehas-industry#3115).
#[tokio::test]
async fn a_filing_that_fails_after_its_first_ticket_wakes_the_sync() {
    let title = shown(4, 12).title;
    let mut asleep = Vec::new();
    for (what, epic, subs, says) in [
        (
            "the release",
            json!(null),
            json!([]),
            Some(format!("#42 was filed, but could not be put in {title}.")),
        ),
        (
            "the part",
            json!(405),
            json!([]),
            Some("#42 was filed, but could not be made a part of #405.".to_owned()),
        ),
        (
            "the second ticket",
            json!(null),
            json!([{"title": "CSV", "body": "As CSV."}]),
            None,
        ),
    ] {
        let r = rig().await;
        let session = r.session().await;
        let wanted = quiet_sync(&r).await;
        // The first ticket is filed, and every later write is refused.
        let refuse = Arc::clone(&r.tracker.refuse);
        *r.tracker.as_written.lock().unwrap() = Some(Box::new(move || {
            *refuse.lock().unwrap() = Some(Outcome::Forbidden);
        }));
        let (status, body) = r
            .obeya(
                &session,
                "POST",
                "file",
                Some(
                    json!({"draft": "d1", "kind": "idea", "title": "Export", "body": "As CSV.",
                    "epic": epic, "subs": subs}),
                ),
            )
            .await;
        assert_eq!(posted(&r).len(), 1, "{what}: {body}");
        assert_ne!(status, 200, "{what}: {body}");
        if let Some(says) = says {
            assert_eq!(body["title"], says, "{what}");
        }
        if !sync_woken(&wanted).await {
            asleep.push(what);
        }
    }
    assert!(asleep.is_empty(), "no sync is asked for: {asleep:?}");
}

/// A standing that cannot be read is no triage: here the factory's
/// repository leaves what the workshop knows while the ticket is filed
/// (tehas-app/tehas-industry#3115).
#[tokio::test]
async fn where_the_standing_does_not_read_the_app_marks_nothing() {
    let r = rig().await;
    let session = r.session().await;
    let app = Arc::clone(&r.app);
    *r.tracker.as_written.lock().unwrap() = Some(Box::new(move || app.set_known(Known::default())));
    refused_mark_yet_placed(&r, &session).await;
}

/// A mark the App cannot put on is refused as before, but never keeps the
/// ticket out of its release and never ends the person's sign-in
/// (tehas-app/tehas-industry#3115).
#[tokio::test]
async fn a_failing_app_mark_refuses_yet_places_the_ticket_and_keeps_the_sign_in() {
    let r = rig().await;
    let session = r.session().await;
    // The outcome that ends a sign-in where a person's own write meets it.
    *r.tracker.app_mark_fail.lock().unwrap() = Some(Outcome::SignedOut);
    let wanted = quiet_sync(&r).await;
    refused_mark_yet_placed(&r, &session).await;
    assert!(sync_woken(&wanted).await, "a sync is asked for");
    // The App's failed write is no person's sign-in failure: the session
    // still reads.
    let (status, _) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 200, "the person is still signed in");
}

/// Only the one fixed mark goes on, and only on a filing asked as a
/// problem: a ticket that is no problem gets no mark
/// (tehas-app/tehas-industry#3115).
#[tokio::test]
async fn a_ticket_that_is_no_problem_gets_no_mark() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "file",
            Some(json!({"draft": "d1", "kind": "idea", "title": "Export", "body": "As CSV."})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(labelled(&r).is_empty());
    assert!(marked_by_app(&r).is_empty());
}

#[tokio::test]
async fn a_filing_that_cannot_be_placed_files_nothing() {
    let r = rig().await;
    let session = r.session().await;
    for (filing, status) in [
        (
            json!({"draft": "p2", "kind": "problem", "title": "T", "body": "B",
                "subs": [{"title": "S", "body": "B"}]}),
            400,
        ),
        (
            json!({"draft": "p3", "kind": "idea", "title": "T", "body": "B", "epic": 431}),
            409,
        ),
    ] {
        let (got, body) = r.obeya(&session, "POST", "file", Some(filing)).await;
        assert_eq!(got, status, "{body}");
        assert!(body["title"].is_string());
    }
    assert!(posted(&r).is_empty());
    let r = rig_with(false).await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "file",
            Some(json!({"draft": "p4", "kind": "idea", "title": "T", "body": "B"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
}

/// A secret in a later sub-ticket is refused before the first is filed, so
/// no ticket is left filed and unlinked (IND-G10 N7.2 X11).
#[tokio::test]
async fn a_filing_with_a_secret_in_any_ticket_files_nothing() {
    let r = rig().await;
    let session = r.session().await;
    for s in redact::secret_samples() {
        let filing = json!({
            "draft": "d1", "kind": "idea", "title": "Export", "body": "Export the list.",
            "subs": [{"title": "CSV", "body": "As CSV."}, {"title": "PDF", "body": s.text}],
        });
        let (status, body) = r.obeya(&session, "POST", "file", Some(filing)).await;
        assert_eq!(status, 422, "{:?}: {body}", s.shape);
        let why = body["title"].as_str().unwrap();
        assert!(why.contains(&format!("{:?}", s.shape)), "{why}");
        assert!(!s.shows_in(why), "{why}");
    }
    assert!(posted(&r).is_empty());
    assert!(sub_links(&r).is_empty());
}

/// The next event named `name` on an open stream, as (name, data).
async fn next_event(body: &mut Incoming, buf: &mut String, name: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            while let Some(at) = buf.find("\n\n") {
                let block: String = buf.drain(..at + 2).collect();
                let mut event = None;
                let mut data = None;
                for line in block.lines() {
                    if let Some(e) = line.strip_prefix("event: ") {
                        event = Some(e.to_owned());
                    } else if let Some(d) = line.strip_prefix("data: ") {
                        data = Some(d.to_owned());
                    }
                }
                if event.as_deref() == Some(name) {
                    return serde_json::from_str(&data.unwrap_or_default()).unwrap();
                }
            }
            let frame = body.frame().await.expect("the stream ended").unwrap();
            if let Ok(d) = frame.into_data() {
                buf.push_str(&String::from_utf8_lossy(&d));
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no {name} event"))
}

#[tokio::test]
async fn the_stream_sends_the_queue_then_hints_of_what_changed() {
    let r = rig().await;
    let session = r.session().await;
    let resp = r
        .request(
            "GET",
            &format!("/annex/obeya/f/{FACTORY}/events"),
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
                ("x-industry-session", &session),
            ],
            None,
        )
        .await;
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers()["content-type"], "text/event-stream");
    let mut body = resp.into_body();
    let mut buf = String::new();
    let q = next_event(&mut body, &mut buf, "queue").await;
    assert_eq!(q["order"]["loose"], json!([431, 432]));
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/act",
            Some(json!({"kind": "start"})),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(
        next_event(&mut body, &mut buf, "ticket").await,
        json!({"issue": 432})
    );
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "queue",
            Some(json!({"kind": "loose", "issue": 432, "at": 0})),
        )
        .await;
    assert_eq!(status, 200);
    let q = next_event(&mut body, &mut buf, "queue").await;
    assert_eq!(q["order"]["loose"], json!([432, 431]));
    assert_eq!(next_event(&mut body, &mut buf, "tickets").await, json!({}));
    assert_eq!(next_event(&mut body, &mut buf, "releases").await, json!({}));
}

/// A milestones pass that reads other milestones hints `releases` alone,
/// so a page re-reads its releases and the basis its next move is checked
/// against; the same milestones read again, and a failed read, tell
/// nothing (IND-B80).
#[tokio::test]
async fn a_milestones_read_that_changes_the_releases_hints_releases_alone() {
    let r = rig().await;
    let session = r.session().await;
    let resp = r
        .request(
            "GET",
            &format!("/annex/obeya/f/{FACTORY}/events"),
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
                ("x-industry-session", &session),
            ],
            None,
        )
        .await;
    assert_eq!(resp.status(), 200);
    let mut body = resp.into_body();
    let mut buf = String::new();
    next_event(&mut body, &mut buf, "queue").await;
    let mut heard = r.app.board().changes.subscribe();
    let moved = Milestones {
        next: Some(shown(3, 11)),
        later: vec![shown(5, 12)],
        backlog: Some(shown(6, 13)),
        ..milestones()
    };
    r.app.milestones_read(FACTORY, Ok(moved.clone()));
    assert!(
        matches!(heard.try_recv(), Ok(Change::Releases(f)) if f == FACTORY),
        "a changed read says the releases changed"
    );
    assert!(heard.try_recv().is_err(), "and nothing else");
    assert_eq!(next_event(&mut body, &mut buf, "releases").await, json!({}));
    r.app.milestones_read(FACTORY, Ok(moved));
    assert!(
        heard.try_recv().is_err(),
        "the same read again tells nothing"
    );
    r.app
        .milestones_read(FACTORY, Err("GitHub could not be reached".into()));
    assert!(heard.try_recv().is_err(), "a failed read tells nothing");
}

/// The first milestones read, and the first good one after a failed read,
/// are releases the page has not seen: each hints them (IND-B80).
#[tokio::test]
async fn the_first_milestones_read_and_one_after_a_failure_hint_releases() {
    let r = rig_with(false).await;
    let mut heard = r.app.board().changes.subscribe();
    r.app.milestones_read(FACTORY, Ok(milestones()));
    assert!(
        matches!(heard.try_recv(), Ok(Change::Releases(f)) if f == FACTORY),
        "the first read, with nothing kept, says the releases changed"
    );
    assert!(heard.try_recv().is_err());

    let r = rig_with(false).await;
    let mut heard = r.app.board().changes.subscribe();
    r.app
        .milestones_read(FACTORY, Err("GitHub could not be reached".into()));
    assert!(
        heard.try_recv().is_err(),
        "a failed first read tells nothing"
    );
    r.app.milestones_read(FACTORY, Ok(milestones()));
    assert!(
        matches!(heard.try_recv(), Ok(Change::Releases(f)) if f == FACTORY),
        "a good read after a kept failure says the releases changed"
    );
    assert!(heard.try_recv().is_err());
}

#[tokio::test]
async fn the_stream_ends_when_the_session_does() {
    let r = rig().await;
    let session = r.session().await;
    let resp = r
        .request(
            "GET",
            &format!("/annex/obeya/f/{FACTORY}/events"),
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
                ("x-industry-session", &session),
            ],
            None,
        )
        .await;
    let mut body = resp.into_body();
    let mut buf = String::new();
    next_event(&mut body, &mut buf, "queue").await;
    let (status, _) = r
        .send(
            "POST",
            "/annex/obeya/signout",
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
                ("x-industry-session", &session),
            ],
            Some(json!({})),
        )
        .await;
    assert_eq!(status, 200);
    // The next change the stream hears finds the session gone.
    r.app.board().paused(FACTORY, "a test".into());
    let ended = next_event(&mut body, &mut buf, "signed_out").await;
    assert_eq!(ended, json!({"error": "sign in first"}));
}

/// The end of a sign-in's token ends its open stream. Another sign-in of the
/// login goes on.
#[tokio::test]
async fn the_stream_ends_when_its_sign_ins_token_does() {
    let r = rig().await;
    let ends = now() + 5;
    // A sign-in begins with a token that is good for a minute at the least.
    let mut then = frames::this_moment();
    then.wall -= 60;
    let p = Person::signed_in("jules".into(), "id-jules".into(), "gho_first".into(), ends);
    r.tracker.sign_in(&p);
    let first = r.app.people().open(p, then).unwrap();
    let first = r.framed(first.expose()).await;
    let second = r.session().await;
    let resp = r
        .request(
            "GET",
            &format!("/annex/obeya/f/{FACTORY}/events"),
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
                ("x-industry-session", &first),
            ],
            None,
        )
        .await;
    let mut body = resp.into_body();
    let mut buf = String::new();
    next_event(&mut body, &mut buf, "queue").await;
    while now() < ends {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // The next change the stream hears finds the token at its end.
    r.app.board().paused(FACTORY, "a test".into());
    let ended = next_event(&mut body, &mut buf, "signed_out").await;
    assert_eq!(ended, json!({"error": "sign in first"}));
    let (status, _) = r.obeya(&first, "GET", "report", None).await;
    assert_eq!(status, 401);
    let (status, body) = r.obeya(&second, "GET", "report", None).await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn a_filing_pressed_again_while_the_first_may_be_on_its_way_says_so_plainly() {
    let r = rig().await;
    let session = r.session().await;
    // GitHub's answer to the filing was lost: it may have made the issue.
    *r.tracker.shaped.state.fail_file.lock().unwrap() = Some(Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::Maybe,
    });
    let filing = json!({"draft": "d9", "kind": "idea", "title": "T", "body": "B"});
    let (status, _) = r
        .obeya(&session, "POST", "file", Some(filing.clone()))
        .await;
    assert_eq!(status, 502);
    let (status, body) = r.obeya(&session, "POST", "file", Some(filing)).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["title"],
        "The last press may still be filing this ticket. Look for it before pressing File again."
    );
}

/// The rig, its filings numbered from 52 and made now: the look for a lost
/// press asks for the person's tickets since it, and the World's own
/// tickets are older.
async fn rig_filing_now() -> Rig {
    let r = rig().await;
    r.tracker.world.set_now(At::new(now()));
    *r.tracker.shaped.state.numbers.lock().unwrap() = [52, 53, 54].into();
    r
}

/// An answer to the create that does not read may be of a ticket that was
/// made: the draft stays pending as after a lost answer, and the next press
/// finds the ticket and files no second one (tehas-app/tehas-industry#3192).
#[tokio::test]
async fn a_filing_whose_answer_does_not_read_is_looked_for_and_not_filed_twice() {
    for lost in [
        Outcome::Unread(Unread::Malformed),
        Outcome::Unread(Unread::Unknown),
        Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        },
    ] {
        let r = rig_filing_now().await;
        let session = r.session().await;
        *r.tracker.shaped.state.lose_file.lock().unwrap() = Some(lost.clone());
        let filing = json!({"draft": "d9", "kind": "idea", "title": "T", "body": "B"});
        let (status, body) = r
            .obeya(&session, "POST", "file", Some(filing.clone()))
            .await;
        assert_eq!(status, 502, "{lost:?}: {body}");
        let (status, body) = r.obeya(&session, "POST", "file", Some(filing)).await;
        assert_eq!((status, &body["number"]), (200, &json!(52)), "{lost:?}");
        assert_eq!(posted(&r).len(), 1, "{lost:?}");
    }
}

/// Where no ticket is found, a young press waits and one long past files:
/// an answer that did not read holds the draft no longer than a lost one.
#[tokio::test]
async fn a_filing_whose_answer_did_not_read_files_again_once_it_is_old() {
    let r = rig_filing_now().await;
    let session = r.session().await;
    *r.tracker.shaped.state.fail_file.lock().unwrap() = Some(Outcome::Unread(Unread::Malformed));
    let filing = json!({"draft": "d9", "kind": "idea", "title": "T", "body": "B"});
    let press = || r.obeya(&session, "POST", "file", Some(filing.clone()));
    assert_eq!(press().await.0, 502);
    let (status, body) = press().await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["title"],
        "The last press may still be filing this ticket. Look for it before pressing File again."
    );
    assert!(posted(&r).is_empty());
    let old = workshop_sync::Filed::Pending {
        at: Some(now() - 301),
    };
    r.store
        .set_filed(FACTORY, JULES, "obeya-p-d9", &old)
        .unwrap();
    let (status, body) = press().await;
    assert_eq!((status, &body["number"]), (200, &json!(52)), "{body}");
    assert_eq!(posted(&r).len(), 1);
}

/// The look for a lost press gets no answer either, or the App's own
/// credential is refused for it: nothing is filed, the person is told that
/// the look failed and stays signed in, and the draft still waits for one
/// that answers.
#[tokio::test]
async fn a_look_with_no_answer_files_nothing_and_says_so() {
    for silent in [
        Outcome::SignedOut,
        Outcome::Forbidden,
        Outcome::Unread(Unread::Malformed),
        Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        },
    ] {
        let r = rig_filing_now().await;
        let session = r.session().await;
        *r.tracker.shaped.state.lose_file.lock().unwrap() =
            Some(Outcome::Unread(Unread::Malformed));
        let filing = json!({"draft": "d9", "kind": "idea", "title": "T", "body": "B"});
        let press = || r.obeya(&session, "POST", "file", Some(filing.clone()));
        assert_eq!(press().await.0, 502);
        *r.tracker.shaped.state.fail_look.lock().unwrap() = Some(silent.clone());
        let (status, body) = press().await;
        assert_eq!(status, 502, "{silent:?}: {body}");
        let said = body["title"].as_str().unwrap();
        assert!(said.contains("look for the issue"), "{said}");
        assert_eq!(body["number"], Value::Null, "{silent:?}");
        assert_eq!(posted(&r).len(), 1, "{silent:?}");
        let (status, body) = press().await;
        assert_eq!((status, &body["number"]), (200, &json!(52)), "{silent:?}");
        assert_eq!(posted(&r).len(), 1, "{silent:?}");
    }
}

/// The factory's app is refused at a read made for a person: the ticket, what
/// a number names, and the look for a lost press. The person reads a sentence
/// and stays signed in: the same session's next call is answered.
#[tokio::test]
async fn a_read_the_app_is_refused_leaves_the_person_signed_in() {
    let mut wrong = Vec::new();
    for (what, does) in [
        ("the ticket", "read the issue"),
        ("the number", "read the issue"),
        ("the look", "look for the issue"),
    ] {
        let r = rig_filing_now().await;
        let session = r.session().await;
        let state = &r.tracker.shaped.state;
        let slot = match what {
            "the ticket" => &state.fail_board,
            _ => &state.fail_look,
        };
        let filing = json!({"draft": "d9", "kind": "idea", "title": "T", "body": "B"});
        let look = || r.obeya(&session, "POST", "file", Some(filing.clone()));
        if what == "the look" {
            *state.lose_file.lock().unwrap() = Some(Outcome::Unread(Unread::Malformed));
            assert_eq!(look().await.0, 502);
        }
        *slot.lock().unwrap() = Some(Outcome::SignedOut);
        let (status, body) = match what {
            "the look" => look().await,
            _ => {
                let n = if what == "the ticket" { 398 } else { 9999 };
                let who = format!("who?factory={FACTORY}&number={n}");
                r.annex(Some(&session), "GET", &who).await
            }
        };
        assert!(slot.lock().unwrap().is_none(), "{what} is read");
        let said = body["title"].as_str().unwrap_or_default();
        let says = "no longer takes the adapter's app's token";
        if status != 502 || !said.contains(does) || !said.contains(says) {
            wrong.push(format!("{what}: {status} {body}"));
        }
        let (status, _) = r.annex(Some(&session), "GET", "who").await;
        if status != 200 {
            wrong.push(format!("{what}: the session is gone, {status}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The outcomes of a create that may have made the ticket.
fn maybe_made() -> [Outcome; 2] {
    [
        Outcome::Unread(Unread::Malformed),
        Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        },
    ]
}

/// The filings the site took, as (number, the text's last line, login).
fn taken(r: &Rig) -> Vec<(u64, String, String)> {
    let filed = r.tracker.shaped.state.filed.lock().unwrap();
    filed
        .iter()
        .map(|(n, _, text, who)| (*n, text.lines().last().unwrap().to_owned(), who.clone()))
        .collect()
}

/// A press whose answer was lost, and which made no ticket, is never matched
/// to the ticket another draft of the same title filed: it waits, then files
/// its own text (tehas-app/tehas-industry#3193).
#[tokio::test]
async fn a_lost_press_is_never_matched_to_another_drafts_ticket() {
    for lost in maybe_made() {
        let r = rig_filing_now().await;
        let session = r.session().await;
        let of = |draft: &str, text: &str| json!({"draft": draft, "kind": "idea", "title": "Same", "body": text});
        let press = |v: Value| r.obeya(&session, "POST", "file", Some(v));
        *r.tracker.shaped.state.fail_file.lock().unwrap() = Some(lost.clone());
        assert_eq!(press(of("a", "Text A")).await.0, 502, "{lost:?}");
        let (status, body) = press(of("b", "Text B")).await;
        assert_eq!((status, &body["number"]), (200, &json!(52)), "{lost:?}");
        let (status, body) = press(of("a", "Text A")).await;
        assert_eq!(status, 409, "{lost:?}: {body}");
        assert_eq!(body["number"], Value::Null, "{lost:?}");
        let old = workshop_sync::Filed::Pending {
            at: Some(now() - 301),
        };
        r.store
            .set_filed(FACTORY, JULES, "obeya-p-a", &old)
            .unwrap();
        let (status, body) = press(of("a", "Text A")).await;
        assert_eq!((status, &body["number"]), (200, &json!(53)), "{lost:?}");
        assert_eq!(
            taken(&r),
            [
                (52, "Text B".to_owned(), "jules".to_owned()),
                (53, "Text A".to_owned(), "jules".to_owned()),
            ],
            "{lost:?}"
        );
    }
}

/// A part with its parent's title whose answer was lost is never taken for
/// the parent, filed a moment before by the same press.
#[tokio::test]
async fn a_lost_part_is_never_matched_to_its_parent_of_the_same_title() {
    let r = rig_filing_now().await;
    let session = r.session().await;
    let filing = json!({"draft": "a", "kind": "idea", "title": "Same", "body": "Parent",
        "subs": [{"title": "Same", "body": "Part"}]});
    let press = || r.obeya(&session, "POST", "file", Some(filing.clone()));
    // The parent is filed; the part's create gets an answer that does not
    // read, and makes nothing.
    let state = Arc::clone(&r.tracker.shaped.state);
    let fail = move || {
        *state.fail_file.lock().unwrap() = Some(Outcome::Unread(Unread::Malformed));
    };
    let once = Arc::clone(&r.tracker.as_written);
    *r.tracker.as_written.lock().unwrap() = Some(Box::new(move || {
        *once.lock().unwrap() = Some(Box::new(fail));
    }));
    assert_eq!(press().await.0, 502);
    assert_eq!(taken(&r), [(52, "Parent".to_owned(), "jules".to_owned())]);
    let (status, body) = press().await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(taken(&r).len(), 1);
}

/// A made ticket whose answer was lost is found, though a newer one of the
/// same title is another draft's; and another person's press of that title
/// files their own. Each text is filed once and each press names its own
/// ticket.
#[tokio::test]
async fn a_lost_press_finds_its_own_ticket_beside_others_of_the_title() {
    for lost in maybe_made() {
        let r = rig_filing_now().await;
        let session = r.session().await;
        r.tracker.writer("amy");
        let amy = r.signed_in("amy", "amy-token").await;
        let of = |draft: &str, text: &str| json!({"draft": draft, "kind": "idea", "title": "Same", "body": text});
        *r.tracker.shaped.state.lose_file.lock().unwrap() = Some(lost.clone());
        let mut said = Vec::new();
        for (who, draft, text) in [
            (&session, "a", "Text A"),
            (&session, "b", "Text B"),
            (&amy, "a", "Amy's text"),
            (&session, "a", "Text A"),
            (&session, "a", "Text A"),
            (&session, "b", "Text B"),
            (&amy, "a", "Amy's text"),
        ] {
            let (status, body) = r.obeya(who, "POST", "file", Some(of(draft, text))).await;
            said.push((status, body["number"].as_u64()));
        }
        assert_eq!(
            said,
            [
                (502, None),
                (200, Some(53)),
                (200, Some(54)),
                (200, Some(52)),
                (200, Some(52)),
                (200, Some(53)),
                (200, Some(54)),
            ],
            "{lost:?}"
        );
        assert_eq!(
            taken(&r),
            [
                (52, "Text A".to_owned(), "jules".to_owned()),
                (53, "Text B".to_owned(), "jules".to_owned()),
                (54, "Amy's text".to_owned(), "amy".to_owned()),
            ],
            "{lost:?}"
        );
    }
}

#[tokio::test]
async fn a_token_the_tracker_refuses_ends_the_session() {
    let r = rig().await;
    let session = r.session().await;
    *r.tracker.refuse.lock().unwrap() = Some(Outcome::SignedOut);
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/comment",
            Some(json!({"text": "It fails on save."})),
        )
        .await;
    assert_eq!(status, 401, "{body}");
    assert_eq!(body["title"], "sign in first");
    let (status, _) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 401, "the frame session ended with the token");
    // Signed in again: any other failure of the tracker is not a sign-in.
    let session = r.signed_in("jules", TOKEN).await;
    *r.tracker.refuse.lock().unwrap() = Some(Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::No,
    });
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/comment",
            Some(json!({"text": "It fails on save."})),
        )
        .await;
    assert_eq!(status, 502);
    let (status, _) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn a_milestone_write_the_tracker_refuses_ends_the_session() {
    let r = rig().await;
    // What GitHub said of jules as a reader is kept from an earlier sign-in,
    // so the move itself is what the tracker refuses.
    let earlier = r.session().await;
    assert_eq!(r.obeya(&earlier, "GET", "tickets", None).await.0, 200);
    let session = r.session().await;
    // The tracker no longer takes the person's sign-in: the outcome says
    // so (`SignedOut`), no text is read.
    *r.tracker.refuse.lock().unwrap() = Some(Outcome::SignedOut);
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/move",
            Some(json!({"pin": {"issue": 432}, "to": "next", "at": 0})),
        )
        .await;
    assert_eq!(status, 401, "{body}");
    assert_eq!(body["title"], "sign in first");
    assert!(r.milestone_writes().is_empty());
    let (status, _) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 401, "every Obeya session of the login ended");
    let (status, _) = r.obeya(&earlier, "GET", "tickets", None).await;
    assert_eq!(status, 401, "the earlier one too");
}

/// The writes made to the tracker as the person.
fn person_writes(r: &Rig) -> Vec<Write> {
    r.tracker
        .person_writes()
        .into_iter()
        .map(|(_, w)| w)
        .collect()
}

/// The text of an edit, if it is one.
fn edited(w: &Write) -> (Option<String>, Option<String>) {
    match w {
        Write::EditTicket { title, text, .. } => (
            title.clone(),
            text.as_ref().map(|t| match t {
                tehas_ports::Body::Text(t) => t.clone(),
                _ => String::new(),
            }),
        ),
        other => panic!("not an edit: {other:?}"),
    }
}

#[tokio::test]
async fn withdraw_is_the_person_acts_with_obeyas_access() {
    // Obeya's access alone lets it through.
    let r = rig().await;
    r.tracker.track("jules");
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/withdraw",
            Some(json!({"reason": "filed twice", "factory": "acme-api", "number": 7})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, json!({"number": 432, "closed": true}));
    let w = person_writes(&r);
    assert_eq!(w.len(), 2, "{w:?}");
    match (&w[0], &w[1]) {
        (
            Write::TicketNote {
                body: tehas_ports::Body::Text(t),
                ..
            },
            Write::Close { reason, .. },
        ) => {
            assert_eq!(t, "Withdrawn by jules: filed twice");
            assert_eq!(*reason, CloseReason::NotPlanned);
        }
        _ => panic!("{w:?}"),
    }
}

#[tokio::test]
async fn change_saves_the_pressed_text_as_the_person() {
    let r = rig().await;
    r.tracker.track("jules");
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/change",
            Some(json!({"title": "Save keeps the draft", "body": "Saving keeps it."})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, json!({"number": 432, "changed": true}));
    let w = person_writes(&r);
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!(
        edited(&w[0]),
        (
            Some("Save keeps the draft".to_owned()),
            Some("Shaped with the ticket wizard.\n\nSaving keeps it.".to_owned())
        )
    );
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/change",
            Some(json!({"title": "No text"})),
        )
        .await;
    assert_eq!(status, 400, "{body}");
}

#[tokio::test]
async fn only_the_filer_or_a_triager_walks_a_ticket_back() {
    let r = rig().await;
    r.tracker.track("someone-else");
    r.tracker.person.set_standing(Some(Standing::Read));
    let session = r.session().await;
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/withdraw",
            Some(json!({"reason": "x"})),
        )
        .await;
    assert_eq!(status, 403);
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/change",
            Some(json!({"title": "T", "body": "B"})),
        )
        .await;
    assert_eq!(status, 403);
    assert!(person_writes(&r).is_empty());
}

/// Who filed a ticket goes by the number of their account, on its page, in the
/// answer of who may do what and at each press. Nobody here may triage.
#[tokio::test]
async fn a_ticket_is_walked_back_by_the_account_that_filed_it() {
    // The login and the number of the sign-in, and the login it has by now.
    let rows = [
        ("filer", "id-filer", "filer", true),
        ("renamed", "id-filer", "renamed", true),
        ("filer", "id-person-2", "person-2", false),
    ];
    for (login, number, by_now, may) in rows {
        let r = rig().await;
        r.tracker.track("filer");
        // The World lets nobody close who may not write, not the filer either.
        r.tracker.writer(by_now);
        r.tracker.person.set_standing(Some(Standing::Read));
        let person = Person::signed_in(login.into(), number.into(), "gho_any".into(), i64::MAX);
        let _ = r.tracker.world.clone().person(person.key(), by_now);
        r.tracker.shaped.as_person(person.key(), by_now);
        let session = r.framed(&r.doors.handle(person)).await;
        let (_, page) = r.obeya(&session, "GET", "ticket/432", None).await;
        let walk = json!({"may_withdraw": may, "may_change": may});
        assert_eq!(page["walk"], walk, "{login} {number}: {page}");
        let who = format!("/annex/obeya/who?factory={FACTORY}&number=432");
        let headers = [
            ("x-industry-annex", "obeya"),
            ("x-industry-annex-key", OBEYA_KEY),
            ("x-industry-session", &session),
        ];
        let (_, who) = r.send("GET", &who, &headers, None).await;
        let both = [&who["may_withdraw"], &who["may_change"]];
        assert_eq!(both, [&json!(may); 2], "{login} {number}: {who}");
        for (rest, body) in [
            ("change", json!({"title": "T", "body": "B"})),
            ("text", json!({"append": "Totals round to whole cents."})),
            ("withdraw", json!({"reason": "filed twice"})),
        ] {
            let path = format!("ticket/432/{rest}");
            let (status, body) = r.obeya(&session, "POST", &path, Some(body)).await;
            let want = if may { 200 } else { 403 };
            assert_eq!(status, want, "{login} {number} {rest}: {body}");
        }
        assert_eq!(person_writes(&r).is_empty(), !may);
    }
}

/// A ticket with no author is nobody's own: the page offers to withdraw or
/// change it to who may triage, and to nobody else.
#[tokio::test]
async fn a_ticket_with_no_author_is_walked_back_by_who_may_triage() {
    let rows = [
        ("id-person-1", Standing::Read, false),
        ("", Standing::Read, false),
        ("id-person-1", Standing::Triage, true),
    ];
    for (number, standing, may) in rows {
        let r = rig().await;
        r.tracker.track("person-1");
        r.tracker
            .shaped
            .state
            .no_author
            .store(true, Ordering::SeqCst);
        r.tracker.person.set_standing(Some(standing));
        let person =
            Person::signed_in("person-1".into(), number.into(), "gho_any".into(), i64::MAX);
        let _ = r.tracker.world.clone().person(person.key(), "person-1");
        r.tracker.shaped.as_person(person.key(), "person-1");
        let session = r.framed(&r.doors.handle(person)).await;
        let (_, page) = r.obeya(&session, "GET", "ticket/432", None).await;
        let walk = json!({"may_withdraw": may, "may_change": may});
        assert_eq!(page["walk"], walk, "{number:?} {standing:?}: {page}");
    }
}

#[tokio::test]
async fn a_point_agreed_in_the_chat_is_added_to_the_text_as_the_person() {
    let r = rig().await;
    r.tracker.track("jules");
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/text",
            Some(json!({"append": "Totals round\n to whole cents.", "title": "Not this"})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!({"ok": true, "url": "https://github.example/acme/acme-web/issues/432"})
    );
    let w = person_writes(&r);
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!(
        edited(&w[0]),
        (
            Some("Issue 432".to_owned()),
            Some(
                "Shaped with the ticket wizard.\n\nWhat issue 432 asks for.\n\n\
                 ## Agreed in the chat\n\n- Totals round to whole cents.\n"
                    .to_owned()
            )
        ),
        "the title stays and the text before is untouched"
    );
    // The heading is there already: one more bullet under it.
    r.tracker.world.clone().ticket(432, |t| {
        t.text("What issue 432 asks for.\n\n## Agreed in the chat\n\n- First.\n")
    });
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/text",
            Some(json!({"append": "Second."})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        edited(&person_writes(&r)[1]).1.as_deref(),
        Some("What issue 432 asks for.\n\n## Agreed in the chat\n\n- First.\n- Second.\n")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_points_pressed_at_once_both_reach_the_text() {
    // Each press reads the text and writes it back: two at once must not
    // both start from the same text, or the second write drops the first
    // point.
    let r = rig().await;
    r.tracker.track("jules");
    let session = r.session().await;
    let (a, b) = tokio::join!(
        r.obeya(
            &session,
            "POST",
            "ticket/432/text",
            Some(json!({"append": "First."}))
        ),
        r.obeya(
            &session,
            "POST",
            "ticket/432/text",
            Some(json!({"append": "Second."}))
        ),
    );
    assert_eq!(a.0, 200, "{}", a.1);
    assert_eq!(b.0, 200, "{}", b.1);
    let body = r.tracker.text_of(432);
    assert!(body.starts_with("Shaped with the ticket wizard.\n\nWhat issue 432 asks for.\n\n## Agreed in the chat\n\n- "), "{body}");
    assert!(
        body.contains("- First.\n") && body.contains("- Second.\n"),
        "{body}"
    );
    assert_eq!(body.matches("## Agreed in the chat").count(), 1, "{body}");
}

#[tokio::test]
async fn a_point_is_not_added_while_the_ticket_or_its_epic_is_built() {
    let r = rig().await;
    let session = r.session().await;
    for (n, says) in [
        (406, "#406 is being blueprinted or built."),
        (
            407,
            "#406, a part of epic #405, is being blueprinted or built.",
        ),
        (
            405,
            "#406, a part of epic #405, is being blueprinted or built.",
        ),
    ] {
        let (status, body) = r
            .obeya(
                &session,
                "POST",
                &format!("ticket/{n}/text"),
                Some(json!({"append": "A point."})),
            )
            .await;
        assert_eq!(status, 409, "{n}: {body}");
        assert!(body["title"].as_str().unwrap().starts_with(says), "{body}");
    }
    // The tracker's labels are read again: a cycle that began since the
    // sync refuses too.
    r.tracker.track("jules");
    r.tracker.world.clone().ticket(432, |t| {
        t.mark(mark_of(ticket::READY))
            .mark(mark_of(ticket::RUNNING))
    });
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/text",
            Some(json!({"append": "A point."})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert!(person_writes(&r).is_empty());
}

/// `/change` and `/text` on ticket `n` of `r`: both refused with 409 and
/// the same sentence, and nothing written.
async fn change_refused_as_text_is(r: &Rig, n: u64, says: &str) {
    r.tracker.track("jules");
    let session = r.session().await;
    let text = r
        .obeya(
            &session,
            "POST",
            &format!("ticket/{n}/text"),
            Some(json!({"append": "A point."})),
        )
        .await;
    let change = r
        .obeya(
            &session,
            "POST",
            &format!("ticket/{n}/change"),
            Some(json!({"title": "T", "body": "B"})),
        )
        .await;
    assert_eq!(change.0, 409, "{n}: {}", change.1);
    assert!(
        change.1["title"].as_str().unwrap().starts_with(says),
        "{}",
        change.1
    );
    assert_eq!(change, text, "{n}");
    assert!(person_writes(r).is_empty());
}

#[tokio::test]
async fn a_change_to_an_epic_with_a_part_underway_is_refused_as_a_point_is() {
    change_refused_as_text_is(
        &rig().await,
        405,
        "#406, a part of epic #405, is being blueprinted or built.",
    )
    .await;
}

#[tokio::test]
async fn a_change_to_a_part_beside_one_underway_is_refused_as_a_point_is() {
    change_refused_as_text_is(
        &rig().await,
        407,
        "#406, a part of epic #405, is being blueprinted or built.",
    )
    .await;
}

#[tokio::test]
async fn a_change_to_a_ticket_in_no_busy_epic_reaches_the_person_acts() {
    let r = rig().await;
    r.tracker.track("jules");
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/change",
            Some(json!({"title": "T", "body": "B"})),
        )
        .await;
    assert_eq!(body, json!({"number": 432, "changed": true}), "{status}");
}

#[tokio::test]
async fn a_change_before_the_first_sync_is_refused_as_a_point_is() {
    change_refused_as_text_is(
        &rig_with(false).await,
        432,
        "The work order has not been read yet.",
    )
    .await;
}

#[tokio::test]
async fn an_empty_or_long_point_or_another_persons_ticket_adds_nothing() {
    let r = rig().await;
    r.tracker.track("someone-else");
    r.tracker.person.set_standing(Some(Standing::Read));
    let session = r.session().await;
    for (asked, says) in [
        (json!({}), "The press holds nothing to add."),
        (json!({"append": " \n "}), "There is nothing to add."),
        (
            json!({"append": "a".repeat(501)}),
            "That is too long to add. Keep it to 500 characters.",
        ),
    ] {
        let (status, body) = r
            .obeya(&session, "POST", "ticket/432/text", Some(asked))
            .await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(body["title"], says);
    }
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/text",
            Some(json!({"append": "A point."})),
        )
        .await;
    assert_eq!(status, 403, "{body}");
    assert!(person_writes(&r).is_empty());
    // Before the first sync, whether it is frozen cannot be told.
    let r = rig_with(false).await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/text",
            Some(json!({"append": "A point."})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["title"], "The work order has not been read yet.");
}

/// A point that holds what looks like a secret is refused before anything
/// is asked, as an Obeya filing is, naming the shape and never the value
/// (G10 A5). A plain line is added.
#[tokio::test]
async fn a_point_with_a_secret_adds_nothing() {
    let r = rig().await;
    r.tracker.track("jules");
    let session = r.session().await;
    for s in redact::secret_samples() {
        let (status, body) = r
            .obeya(
                &session,
                "POST",
                "ticket/432/text",
                Some(json!({"append": s.text})),
            )
            .await;
        assert_eq!(status, 422, "{:?}: {body}", s.shape);
        let why = body["title"].as_str().unwrap();
        assert!(why.contains(&format!("{:?}", s.shape)), "{why}");
        assert!(!s.shows_in(why), "{why}");
    }
    assert!(person_writes(&r).is_empty());
    let line = &redact::plain_lines()[0];
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/text",
            Some(json!({"append": line})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(person_writes(&r).len(), 1);
}

/// The person acts' refusals that Obeya's file and its "Add to the
/// ticket" pass on are the one error shape too (#2093): a problem, its
/// title the sentence, its status the answer's and its kind its status's.
#[tokio::test]
async fn the_person_acts_refusals_on_obeya_s_routes_are_problems() {
    let r = rig().await;
    r.tracker.track("jules");
    let session = r.session().await;
    let secret = &redact::secret_samples()[0];
    let headers = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
        ("x-industry-session", session.as_str()),
    ];
    for (rest, asked, status, kind) in [
        (
            "file",
            json!({"draft": "d1", "kind": "idea", "title": "Export", "body": "Export the list.",
                "subs": [{"title": "PDF", "body": secret.text}]}),
            422,
            "bad-request",
        ),
        (
            "ticket/432/text",
            json!({"append": secret.text}),
            422,
            "bad-request",
        ),
        (
            "file",
            json!({"draft": "p3", "kind": "idea", "title": "T", "body": "B", "epic": 431}),
            409,
            "conflict",
        ),
    ] {
        let path = format!("/annex/obeya/f/{FACTORY}/{rest}");
        let resp = r.request("POST", &path, &headers, Some(asked)).await;
        assert_eq!(resp.status().as_u16(), status, "{rest}");
        assert_eq!(
            resp.headers()[hyper::header::CONTENT_TYPE],
            "application/problem+json",
            "{rest}"
        );
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        let (title, named) = said(&body);
        assert!(!title.is_empty(), "{rest}: {body}");
        assert_eq!(body.get("error"), None, "{rest}");
        assert_eq!(body["status"], status, "{rest}");
        assert_eq!(named, kind, "{rest}: {body}");
    }
    assert!(posted(&r).is_empty());
    assert!(person_writes(&r).is_empty());
}

fn act(seq: i64, at: i64, factory: &str, issue: u64, verb: &str) -> workshop_sync::Act {
    workshop_sync::Act {
        seq,
        at,
        factory: factory.into(),
        issue,
        verb: verb.into(),
        detail: format!("{verb} on #{issue}"),
    }
}

#[tokio::test]
async fn the_millwrights_activity_on_one_ticket_newest_first() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "activity?issue=431", None).await;
    assert_eq!(status, 503, "unread, never an empty list: {body}");
    r.app.board().set_activity(
        vec![
            act(1, 100, FACTORY, 431, "label"),
            act(2, 200, FACTORY, 431, "note"),
            act(3, 300, FACTORY, 432, "comment"),
            act(4, 400, OFF, 431, "label"),
            act(5, 500, FACTORY, 431, "retry"),
        ],
        600,
    );
    let (status, body) = r.obeya(&session, "GET", "activity?issue=431", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!([
            {"at": 500, "issue": 431, "verb": "retry", "detail": "retry on #431"},
            {"at": 100, "issue": 431, "verb": "label", "detail": "label on #431"},
        ])
    );
    let (status, _) = r.obeya(&session, "GET", "activity?issue=x", None).await;
    assert_eq!(status, 400);
    let (status, _) = r.obeya(&session, "GET", "activity", None).await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn a_refill_reaches_the_stream_as_its_release_and_tickets() {
    let r = rig().await;
    let session = r.session().await;
    let resp = r
        .request(
            "GET",
            &format!("/annex/obeya/f/{FACTORY}/events"),
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
                ("x-industry-session", &session),
            ],
            None,
        )
        .await;
    let mut body = resp.into_body();
    let mut buf = String::new();
    next_event(&mut body, &mut buf, "queue").await;
    r.app.refilled(
        FACTORY,
        workshop_sync::milestones::Refilled {
            release: "0.11 Kirkas Kettu".into(),
            tickets: vec![450, 452],
            left: vec![],
            stuck: None,
        },
    );
    assert_eq!(
        next_event(&mut body, &mut buf, "refill").await,
        json!({"release": "0.11 Kirkas Kettu", "tickets": [450, 452]})
    );
}

/// The old answer press, `{"kind": "answer", "choice": "<box>"}`, is gone:
/// it names no word and is no press. Nothing is written, the factory is
/// asked nothing, and nothing waits. The reply press is offered as before.
#[tokio::test]
async fn the_old_answer_press_is_no_press() {
    let r = rig().await;
    r.plan_434();
    let session = r.session().await;
    let (status, v) = r.obeya(&session, "GET", "ticket/434", None).await;
    assert_eq!(status, 200, "{v}");
    let reply = v["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == "reply")
        .cloned();
    assert_eq!(
        reply,
        Some(
            json!({"kind": "reply", "text": "Reply to the planner", "enabled": true, "why": null})
        )
    );
    for label in ["End this planning session", "end", "option:1"] {
        let (status, v) = r
            .obeya(
                &session,
                "POST",
                "ticket/434/act",
                Some(json!({"kind": "answer", "choice": label})),
            )
            .await;
        assert_eq!(status, 400, "{label}: {v}");
        assert_eq!(v["title"], "the body is not a press", "{label}");
    }
    assert!(r.tracker.writes().is_empty());
    assert!(r.floor.answers().is_empty());
    assert_eq!(r.store.pending(FACTORY, 434).unwrap(), None);
}

/// The number of the question that waits is for the ticket's page, whose press
/// names it. Obeya's view of the same ticket has none.
#[tokio::test]
async fn obeya_is_not_given_the_number_of_a_question() {
    let r = rig().await;
    r.plan_434();
    r.tracker
        .insert(issue(435, &[ticket::NEEDS_PERSON], vec![]));
    let session = r.session().await;
    for (n, asked, sample) in [
        (434, "question", QUESTION_PLAN),
        (435, "stop", QUESTION_PARK),
    ] {
        r.floor.will_ask(sample);
        let page = format!("/api/{FACTORY}/ticket/{n}");
        let (status, v) = r.page(("GET", LANDING, &page), &r.mine, "").await;
        assert_eq!(status, 200, "{v}");
        assert!(v[asked]["id"].as_u64().is_some_and(|id| id > 0), "{v}");
        let (status, v) = r.obeya(&session, "GET", &format!("ticket/{n}"), None).await;
        assert_eq!(status, 200, "{v}");
        let has: Vec<_> = v[asked].as_object().unwrap().keys().collect();
        assert_eq!(has, ["answers", "why"], "{asked}");
    }
}

/// The ticket's question offers what the factory's `tehas question` says it
/// offers, each `{label, choice}` with the word the press sends, asked of
/// the ticket's own number. A stop offers its choices as `stop.answers`.
/// Nothing is offered that tehas did not list.
#[tokio::test]
async fn the_answers_are_the_choices_tehas_question_gives() {
    let r = rig().await;
    r.plan_434();
    r.tracker
        .insert(issue(435, &[ticket::NEEDS_PERSON], vec![]));
    let session = r.session().await;
    let (status, v) = r.obeya(&session, "GET", "ticket/434", None).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(
        v["question"],
        json!({"answers": [
            {"label": "Adopt all", "choice": "option:1"},
            {"label": "Update this issue", "choice": "update"},
            {"label": "End this planning session", "choice": "end"},
        ], "why": null})
    );
    assert_eq!(v["stop"], Value::Null);
    assert_eq!(r.floor.questions(), [(FACTORY.to_owned(), 434)]);
    r.floor.will_ask(QUESTION_PARK);
    let (status, v) = r.obeya(&session, "GET", "ticket/435", None).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["question"], Value::Null);
    assert_eq!(
        v["stop"],
        json!({"answers": [
            {"label": "Retry with the issue and all its comments", "choice": "retry"},
            {"label": "Retry with the issue text only", "choice": "retry-text"},
            {"label": "Leave it parked", "choice": "park"},
        ], "why": null})
    );
    // A question of the other kind, none, or one that does not read offers
    // nothing, and says why.
    r.floor.will_ask(QUESTION_PARK);
    let (_, v) = r.obeya(&session, "GET", "ticket/434", None).await;
    assert_eq!(
        v["question"],
        json!({"answers": [], "why": workshop_sync::ticket_chat::ANSWERED})
    );
    r.floor.will_ask("");
    let (_, v) = r.obeya(&session, "GET", "ticket/434", None).await;
    assert_eq!(
        v["question"],
        json!({"answers": [], "why": workshop_sync::ticket_chat::ANSWERED})
    );
    r.floor.will_ask("{}");
    let (_, v) = r.obeya(&session, "GET", "ticket/434", None).await;
    assert_eq!(
        v["question"],
        json!({"answers": [], "why": workshop_sync::ticket_chat::QUESTION_UNREAD})
    );
    // A ticket with no question asks the factory nothing.
    let asked = r.floor.questions().len();
    let (status, _) = r.obeya(&session, "GET", "ticket/407", None).await;
    assert_eq!(status, 200);
    assert_eq!(r.floor.questions().len(), asked);
}

/// A factory whose features lack one industry needs, `answer` or another,
/// is not tehas 2.0, which industry 2.0 answers alone: the sync refuses it,
/// and the press is refused before anything runs.
#[tokio::test]
async fn an_answer_to_a_tehas_1_factory_is_refused_before_anything_runs() {
    use workshop_sync::ticket_chat as tc;
    let r = rig().await;
    r.plan_434();
    r.app
        .board()
        .features_read(FACTORY, workshop_sync::Features::Lacks("answer"));
    let session = r.session().await;
    for press in [
        json!({"issue": 434, "choice": "end", "by": "jules"}),
        json!({"issue": 434, "choice": "text", "text": "Both.", "by": "jules"}),
    ] {
        let (status, v) = r
            .obeya(&session, "POST", "ticket/434/act", Some(press.clone()))
            .await;
        assert_eq!(status, 503, "{press}: {v}");
        assert_eq!(v["title"], tc::lacks("answer"), "{press}");
    }
    assert!(r.floor.answers().is_empty(), "no tehas answer runs");
    assert!(r.tracker.writes().is_empty());
    assert_eq!(r.store.pending(FACTORY, 434).unwrap(), None);
    // Other presses are not answers, and go on as before.
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/434/act",
            Some(json!({"kind": "reply", "text": "One more point."})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
}

/// The answer press of industry 2.0 (tehas-obeya#61): `{issue, choice,
/// text?, by}` goes to the factory's `tehas answer` as the person signed
/// in, and ticks nothing on GitHub. It waits as pending, and the chat says
/// it as every press.
#[tokio::test]
async fn the_answer_press_goes_to_tehas_answer_as_the_person() {
    let r = rig().await;
    r.plan_434();
    let session = r.session().await;
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/434/act",
            Some(json!({"issue": 434, "choice": "option:2", "by": "jules"})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["said"], workshop_sync::ticket_chat::ANSWER_SAID);
    assert_eq!(
        r.floor.answers(),
        [AnswerAsk::new(434, Choice::Option(2), "jules").unwrap()]
    );
    assert!(
        r.tracker.writes().is_empty(),
        "nothing is written as the person"
    );
    assert_eq!(v["pending"]["kind"], "answer");
    assert_eq!(v["pending"]["choice"], "option:2");
    assert_eq!(v["pending"]["by"], "jules");
    let said = v["chat"].as_array().unwrap().last().unwrap()["text"].clone();
    assert_eq!(said, "jules answered: option:2");
    // The same answer again while it waits is refused, as every press is;
    // another is sent, and tehas takes it in the first one's place.
    let again = json!({"issue": 434, "choice": "option:2", "by": "jules"});
    let (status, v) = r
        .obeya(&session, "POST", "ticket/434/act", Some(again))
        .await;
    assert_eq!(status, 409, "{v}");
    assert_eq!(v["title"], workshop_sync::ticket_chat::SENT);
    assert_eq!(
        r.floor.answers().len(),
        1,
        "a repeat asks the factory nothing"
    );
    let end = json!({"issue": 434, "choice": "end", "by": "jules"});
    let (status, v) = r.obeya(&session, "POST", "ticket/434/act", Some(end)).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["pending"]["choice"], "end");
    // An answer in words, its own answer: the words go to the factory whole.
    r.store.clear_pending(FACTORY, 434).unwrap();
    let words =
        json!({"issue": 434, "choice": "text", "text": "Yes, both.\nAnd round.", "by": "jules"});
    let (status, v) = r
        .obeya(&session, "POST", "ticket/434/act", Some(words))
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(
        r.floor.answers().last().unwrap(),
        &AnswerAsk::new(
            434,
            Choice::Text("Yes, both.\nAnd round.".to_owned()),
            "jules"
        )
        .unwrap()
    );
    assert_eq!(v["pending"]["choice"], "text");
    // A stop's choice, with the kind beside it, the same way.
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/act",
            Some(json!({"kind": "answer", "issue": 431, "choice": "retry-text", "by": "Jules"})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(
        r.floor.answers().last().unwrap(),
        &AnswerAsk::new(431, Choice::RetryText, "Jules").unwrap()
    );
}

/// What the answer press refuses before it asks the factory, and what it
/// says of each answer of `tehas answer` that recorded nothing.
#[tokio::test]
async fn the_answer_press_says_why_not() {
    use workshop_sync::ticket_chat as tc;
    let r = rig().await;
    let session = r.session().await;
    let press = |body: Value| async {
        r.obeya(&session, "POST", "ticket/434/act", Some(body))
            .await
    };
    for (body, status, says) in [
        (
            json!({"issue": 434, "choice": "retry", "by": "mallory"}),
            403,
            tc::ANSWER_NOT_YOURS,
        ),
        (
            json!({"issue": 435, "choice": "retry", "by": "jules"}),
            400,
            tc::ANSWER_OTHER_TICKET,
        ),
        (
            json!({"issue": 434, "choice": "Adopt", "by": "jules"}),
            400,
            tc::NOT_A_CHOICE,
        ),
        (
            json!({"issue": 434, "choice": "option:0", "by": "jules"}),
            400,
            tc::NOT_A_CHOICE,
        ),
        (
            json!({"issue": 434, "choice": "text", "text": "", "by": "jules"}),
            400,
            tc::WORDS_BOUND,
        ),
        (
            json!({"issue": 434, "choice": "text", "by": "jules"}),
            400,
            "the body is not a press",
        ),
        (
            json!({"issue": 434, "choice": "update", "text": "Yes.", "by": "jules"}),
            400,
            "the body is not a press",
        ),
        (
            json!({"issue": 434, "choice": "retry", "text": "Yes.", "by": "jules"}),
            400,
            "the body is not a press",
        ),
        (
            json!({"issue": 434, "choice": "retry", "by": "jules", "kind": "hold"}),
            400,
            "the body is not a press",
        ),
        (
            json!({"issue": "434", "choice": "retry", "by": "jules"}),
            400,
            "the body is not a press",
        ),
        (
            json!({"issue": 434, "choice": "retry", "by": "jules", "at": 1}),
            400,
            "the body is not a press",
        ),
    ] {
        let (got, v) = press(body.clone()).await;
        assert_eq!((got, v["title"].as_str()), (status, Some(says)), "{body}");
    }
    assert!(
        r.floor.answers().is_empty(),
        "nothing was asked of the factory"
    );
    let retry = json!({"issue": 434, "choice": "retry", "by": "jules"});
    for (outcome, status, says) in [
        (Ok(AnswerOutcome::NotAllowed), 409, tc::NOT_ALLOWED),
        (Ok(AnswerOutcome::NothingWaits), 409, tc::NOTHING_WAITS),
        (Ok(AnswerOutcome::BadArgument), 502, tc::NOT_KEPT),
        (Ok(AnswerOutcome::StoreFailed), 502, tc::NOT_KEPT),
        (
            Err(AnswerFault::Failed("exit 1".to_owned())),
            502,
            tc::MAYBE_KEPT,
        ),
        (Err(AnswerFault::Unknown), 504, tc::ANSWER_UNKNOWN),
    ] {
        r.floor.will_say(outcome.clone());
        let (got, v) = press(retry.clone()).await;
        assert_eq!(
            (got, v["title"].as_str()),
            (status, Some(says)),
            "{outcome:?}"
        );
    }
    assert_eq!(r.floor.answers().len(), 6);
    assert_eq!(
        r.store.pending(FACTORY, 434).unwrap(),
        None,
        "nothing waits"
    );
    assert!(r.tracker.writes().is_empty());
}

#[tokio::test]
async fn a_reply_posts_the_persons_words_to_the_planner() {
    let r = rig().await;
    r.plan_434();
    let session = r.session().await;
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/434/act",
            Some(json!({"kind": "reply", "text": "A look-and-confirm by eye."})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(
        v["said"],
        "Your reply is sent to the planner. It reads it on its next turn."
    );
    let writes = r.tracker.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].1.comment, "A look-and-confirm by eye.");
    assert!(writes[0].1.add.is_empty() && writes[0].1.remove.is_empty());
    assert_eq!(writes[0].2, "jules", "written as the person");
    assert_eq!(v["pending"]["kind"], "reply");
    assert_eq!(v["pending"]["choice"], Value::Null);
    // Only while a question of the planner waits, and with words in it.
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/act",
            Some(json!({"kind": "reply", "text": "Words."})),
        )
        .await;
    assert_eq!(status, 409);
    assert_eq!(v["title"], "No question of the planner waits for a reply.");
    let (_, v) = r.obeya(&session, "GET", "ticket/432", None).await;
    assert!(
        v["actions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["kind"] != "reply"),
        "{v}"
    );
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "ticket/434/act",
            Some(json!({"kind": "reply", "text": "x".repeat(4001)})),
        )
        .await;
    assert_eq!(status, 409);
    assert_eq!(r.tracker.writes().len(), 1);
}

#[tokio::test]
async fn a_press_waits_as_pending_and_a_repeat_is_refused_until_the_ticket_moves() {
    let r = rig().await;
    r.plan_434();
    let session = r.session().await;
    let end = json!({"issue": 434, "choice": "end", "by": "jules"});
    let (status, _) = r
        .obeya(&session, "POST", "ticket/434/act", Some(end.clone()))
        .await;
    assert_eq!(status, 200);
    // The factory has not looked: the same press again is refused.
    let (status, v) = r
        .obeya(&session, "POST", "ticket/434/act", Some(end.clone()))
        .await;
    assert_eq!(status, 409, "{v}");
    assert_eq!(
        v["title"],
        "That is sent already. The factory acts on it at its next look."
    );
    assert_eq!(r.floor.answers().len(), 1);
    // A different press is no repeat, and is what waits from then on.
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/434/act",
            Some(json!({"kind": "reply", "text": "One more point."})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["pending"]["kind"], "reply");
    // The sync sees the factory take the question label off: it acted.
    let at = now();
    let read = |labels: &[&str], events| {
        workshop_sync::Read::new(
            434,
            labels.iter().map(|l| (*l).to_owned()).collect(),
            events,
            Vec::new(),
            false,
            None,
        )
    };
    workshop_sync::record(
        &r.store,
        FACTORY,
        &[read(&[ticket::QUESTION], vec![])],
        &BTreeSet::new(),
        at - 5,
    )
    .unwrap();
    // The person's own label change is not the factory acting.
    let own = workshop_sync::LabelEvent {
        at: at + 1,
        label: ticket::LEAN.to_owned(),
        added: true,
        actor: Some(tehas_ports::Account::new(
            tehas_ports::Realm::Tickets,
            tehas_ports::Login::new("jules"),
            tehas_ports::AccountKind::Person,
        )),
    };
    workshop_sync::record(
        &r.store,
        FACTORY,
        &[read(&[ticket::QUESTION, ticket::LEAN], vec![own.clone()])],
        &BTreeSet::new(),
        at + 1,
    )
    .unwrap();
    assert!(r.store.pending(FACTORY, 434).unwrap().is_some());
    let gone = workshop_sync::LabelEvent {
        at: at + 2,
        label: ticket::QUESTION.to_owned(),
        added: false,
        actor: Some(tehas_ports::Account::new(
            tehas_ports::Realm::Tickets,
            tehas_ports::Login::new("acme-bot[bot]"),
            tehas_ports::AccountKind::Bot,
        )),
    };
    workshop_sync::record(
        &r.store,
        FACTORY,
        &[read(&[ticket::LEAN], vec![own, gone])],
        &BTreeSet::new(),
        at + 2,
    )
    .unwrap();
    assert_eq!(r.store.pending(FACTORY, 434).unwrap(), None);
    let (_, v) = r.obeya(&session, "GET", "ticket/434", None).await;
    assert_eq!(v["pending"], Value::Null);
}

#[tokio::test]
async fn a_pending_press_older_than_half_an_hour_is_stale_and_may_be_pressed_again() {
    let r = rig().await;
    r.plan_434();
    r.store
        .set_pending(
            FACTORY,
            434,
            &workshop_sync::ticket_chat::Pending {
                kind: "answer".into(),
                choice: Some("end".into()),
                by: "jules".into(),
                at: now() - 31 * 60,
            },
        )
        .unwrap();
    let session = r.session().await;
    let (_, v) = r.obeya(&session, "GET", "ticket/434", None).await;
    assert_eq!(v["pending"]["stale"], true, "{v}");
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/434/act",
            Some(json!({"issue": 434, "choice": "end", "by": "jules"})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["pending"]["stale"], false);
}

#[tokio::test]
async fn a_press_without_the_persons_own_sign_in_is_refused() {
    let r = rig().await;
    r.plan_434();
    // jules's access is read once with their token and kept; a sign-in
    // that holds no token of theirs then reaches the press.
    let _ = r.obeya(&r.session().await, "GET", "ticket/434", None).await;
    let session = r.signed_in("jules", "").await;
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/434/act",
            Some(json!({"kind": "reply", "text": "One more point."})),
        )
        .await;
    assert_eq!(status, 409, "{v}");
    assert_eq!(v["title"], workshop_sync::ticket_chat::NO_OWN_SIGN_IN);
    assert!(r.tracker.writes().is_empty());
}

fn answer(status: u16, body: Value) -> Value {
    json!({ "status": status, "body": body })
}

/// One server-sent event as the stream wrote it, its data steadied.
fn sse_block(event: &str, data: &Value) -> String {
    format!(
        "event: {event}\ndata: {}\n\n",
        serde_json::to_string(&samples::steady(data.clone())).unwrap()
    )
}

/// Every answer of Obeya's routes, as `tests/samples/obeya/` keeps it
/// (see `samples`). tehas-obeya parses each one through its own client.
#[tokio::test]
async fn the_samples_are_what_the_routes_answer() {
    let mut r = rig().await;
    // The number of the account that the samples name.
    let one = Person::signed_in("jules".into(), "1".into(), TOKEN.into(), i64::MAX);
    r.tracker.sign_in(&one);
    r.report.register(&one);
    r.mine = r.doors.handle(one);
    let key = ("x-industry-annex-key", OBEYA_KEY);

    // The gate.
    let (status, body) = r
        .send(
            "GET",
            &format!("/annex/obeya/f/{FACTORY}/tickets"),
            &[],
            None,
        )
        .await;
    samples::check("error.key.json", answer(status, body));
    let (status, body) = r
        .send(
            "GET",
            &format!("/annex/obeya/f/{FACTORY}/tickets"),
            &[("x-industry-annex", "obeya"), key],
            None,
        )
        .await;
    samples::check("error.session.json", answer(status, body));

    // Sign-in: the frame's code traded for a session.
    let asked = challenge(VERIFIER);
    let code = r.doors.frame(&r.mine, OBEYA, &asked).await;
    let (status, body) = r
        .send(
            "POST",
            "/annex/obeya/take",
            &[("x-industry-annex", "obeya"), key],
            Some(json!({"code": code, "verifier": VERIFIER})),
        )
        .await;
    let session = body["session"].as_str().unwrap().to_owned();
    samples::check("take.json", answer(status, body));
    let (status, body) = r
        .send(
            "POST",
            "/annex/obeya/take",
            &[("x-industry-annex", "obeya"), key],
            Some(json!({"code": code, "verifier": VERIFIER})),
        )
        .await;
    samples::check("take.refused.json", answer(status, body));
    let person = [
        ("x-industry-annex", "obeya"),
        key,
        ("x-industry-session", session.as_str()),
    ];
    let (status, body) = r.send("GET", "/annex/obeya/who", &person, None).await;
    samples::check("who.json", answer(status, body));
    let (status, body) = r
        .send(
            "GET",
            &format!("/annex/obeya/who?factory={FACTORY}"),
            &person,
            None,
        )
        .await;
    samples::check("who.factory.json", answer(status, body));
    let (status, body) = r
        .send(
            "GET",
            &format!("/annex/obeya/who?factory={OFF}"),
            &person,
            None,
        )
        .await;
    samples::check("who.not-on.json", answer(status, body));
    let (status, body) = r
        .send(
            "GET",
            "/annex/obeya/serves",
            &[("x-industry-annex", "obeya"), key],
            None,
        )
        .await;
    samples::check("serves.json", answer(status, body));
    let (status, body) = r
        .send(
            "GET",
            &format!("/annex/obeya/f/{OFF}/tickets"),
            &person,
            None,
        )
        .await;
    samples::check("error.not-on.json", answer(status, body));

    // The factory's status read once, as a ticket view reads it, so the
    // list carries the previews of a read already made.
    let (status, _) = r.obeya(&session, "GET", "ticket/433", None).await;
    assert_eq!(status, 200);

    // The live stream, open while the presses below are made.
    let resp = r
        .request(
            "GET",
            &format!("/annex/obeya/f/{FACTORY}/events"),
            &person,
            None,
        )
        .await;
    let mut stream = resp.into_body();
    let mut buf = String::new();
    let mut sse = sse_block("queue", &next_event(&mut stream, &mut buf, "queue").await);

    // Reads.
    for (name, rest) in [
        ("tickets.json", "tickets"),
        ("queue.json", "queue"),
        ("releases.json", "releases"),
        ("skills.json", "skills"),
        ("ticket.json", "ticket/431"),
        ("ticket.running.json", "ticket/406"),
        ("ticket.ready.json", "ticket/433"),
        ("ticket.missing.json", "ticket/999"),
        ("session.json", "ticket/406/session"),
    ] {
        let (status, body) = r.obeya(&session, "GET", rest, None).await;
        samples::check(name, answer(status, body));
    }
    let (status, plan) = r
        .obeya(&session, "POST", "releases/plan", Some(json!({})))
        .await;
    samples::check("plan.json", answer(status, plan.clone()));

    // Presses.
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/apply",
            Some(json!({"basis": "0000"})),
        )
        .await;
    samples::check("apply.stale.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/apply",
            Some(json!({"basis": plan["plan"]["basis"]})),
        )
        .await;
    samples::check("apply.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/move",
            Some(json!({"pin": {"issue": 431}, "to": "next", "at": 0})),
        )
        .await;
    samples::check("move.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/act",
            Some(json!({"kind": "start"})),
        )
        .await;
    samples::check("act.json", answer(status, body));
    let ticket = next_event(&mut stream, &mut buf, "ticket").await;
    sse.push_str(&sse_block("ticket", &ticket));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/406/act",
            Some(json!({"kind": "hold", "reason": "Wait for the copy."})),
        )
        .await;
    samples::check("act.refused.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/431/comment",
            Some(json!({"text": "Per account."})),
        )
        .await;
    samples::check("comment.ask.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/comment",
            Some(json!({"text": "It fails on save.", "answers_ask": false})),
        )
        .await;
    samples::check("comment.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "file",
            Some(json!({
                "draft": "d1", "kind": "idea", "title": "Export", "body": "Export the list.",
                "epic": 405,
                "subs": [{"title": "CSV", "body": "As CSV."}, {"title": "PDF", "body": "As PDF."}],
            })),
        )
        .await;
    samples::check("file.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "file",
            Some(
                json!({"draft": "p1", "kind": "problem", "title": "Save fails",
                        "body": "It fails.", "epic": null, "subs": []}),
            ),
        )
        .await;
    samples::check("file.problem.json", answer(status, body));

    // A queue move wakes every hint of the factory.
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "queue",
            Some(json!({"kind": "loose", "issue": 432, "at": 0})),
        )
        .await;
    assert_eq!(status, 200);
    for name in ["queue", "tickets", "releases"] {
        let data = next_event(&mut stream, &mut buf, name).await;
        sse.push_str(&sse_block(name, &data));
    }
    // The milestones pass filled the next release from the backlog.
    r.app.refilled(
        FACTORY,
        workshop_sync::milestones::Refilled {
            release: shown(3, 11).title,
            tickets: vec![432],
            left: vec![],
            stuck: None,
        },
    );
    let data = next_event(&mut stream, &mut buf, "refill").await;
    sse.push_str(&sse_block("refill", &data));

    // Walking a ticket back, and the millwright's actions on one.
    r.tracker.track("jules");
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/change",
            Some(json!({"title": "Save keeps the draft", "body": "Saving keeps it."})),
        )
        .await;
    samples::check("change.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/text",
            Some(json!({"append": "Totals round to whole cents."})),
        )
        .await;
    samples::check("text.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/407/text",
            Some(json!({"append": "Totals round to whole cents."})),
        )
        .await;
    samples::check("text.frozen.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/withdraw",
            Some(json!({"reason": "filed twice"})),
        )
        .await;
    samples::check("withdraw.json", answer(status, body));
    let (status, body) = r.obeya(&session, "GET", "activity?issue=431", None).await;
    samples::check("activity.unread.json", answer(status, body));
    r.app.board().set_activity(
        vec![act(1, 1_763_460_000, FACTORY, 431, "label")],
        1_763_460_060,
    );
    let (status, body) = r.obeya(&session, "GET", "activity?issue=431", None).await;
    samples::check("activity.json", answer(status, body));

    let (status, body) = r
        .send("POST", "/annex/obeya/signout", &person, Some(json!({})))
        .await;
    samples::check("signout.json", answer(status, body));
    r.app.board().paused(FACTORY, "a test".into());
    let ended = next_event(&mut stream, &mut buf, "signed_out").await;
    sse.push_str(&sse_block("signed_out", &ended));
    samples::check_text("events.sse", &sse);

    // A close of a ticket in review: its pull request stays open, and the
    // answer shows the ticket after the close, done. And one refused while
    // the ticket is being built.
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/433/act",
            Some(json!({"kind": "close", "reason": "not_planned",
                        "note": "The vendor's export covers it."})),
        )
        .await;
    samples::check("act.close.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/406/act",
            Some(json!({"kind": "close", "reason": "completed"})),
        )
        .await;
    samples::check("act.close.refused.json", answer(status, body));

    // A planning question: a reply sends words, and a press sent again
    // while it waits is refused.
    let r = rig().await;
    r.plan_434();
    let session = r.session().await;
    let end = json!({"issue": 434, "choice": "end", "by": "jules"});
    let (status, _) = r
        .obeya(&session, "POST", "ticket/434/act", Some(end.clone()))
        .await;
    assert_eq!(status, 200);
    let (status, body) = r.obeya(&session, "POST", "ticket/434/act", Some(end)).await;
    samples::check("act.pending.refused.json", answer(status, body));
    let r = rig().await;
    r.plan_434();
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/434/act",
            Some(json!({"kind": "reply", "text": "A look-and-confirm by eye."})),
        )
        .await;
    samples::check("act.reply.json", answer(status, body));
    // The answer press of industry 2.0, recorded by the factory's `tehas
    // answer`, and refused: by the factory, and for another account.
    let r = rig().await;
    r.plan_434();
    let session = r.session().await;
    let press = json!({"issue": 434, "choice": "option:1", "by": "jules"});
    let (status, body) = r
        .obeya(&session, "POST", "ticket/434/act", Some(press.clone()))
        .await;
    samples::check("act.answer.recorded.json", answer(status, body));
    r.store.clear_pending(FACTORY, 434).unwrap();
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/434/act",
            Some(json!({"issue": 434, "choice": "text",
                        "text": "Adopt both, and keep the ball round.", "by": "jules"})),
        )
        .await;
    samples::check("act.answer.words.json", answer(status, body));
    r.store.clear_pending(FACTORY, 434).unwrap();
    r.floor.will_say(Ok(AnswerOutcome::NotAllowed));
    let (status, body) = r
        .obeya(&session, "POST", "ticket/434/act", Some(press.clone()))
        .await;
    samples::check("act.answer.not-allowed.json", answer(status, body));
    r.floor.will_say(Ok(AnswerOutcome::NothingWaits));
    let (status, body) = r
        .obeya(&session, "POST", "ticket/434/act", Some(press))
        .await;
    samples::check("act.answer.nothing-waits.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "ticket/434/act",
            Some(json!({"issue": 434, "choice": "end", "by": "mallory"})),
        )
        .await;
    samples::check("act.answer.not-yours.json", answer(status, body));
    // A stopped ticket, with the choices its stop offers.
    let r = rig().await;
    r.tracker
        .insert(issue(435, &[ticket::NEEDS_PERSON], vec![]));
    r.floor.will_ask(QUESTION_PARK);
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "ticket/435", None).await;
    samples::check("ticket.stopped.json", answer(status, body));
    // A ticket closed by more open pull requests than the view reads (a
    // fork's can add them): none read, so none is drawn, and it says so.
    let r = rig().await;
    let mut many = issue(437, &[ticket::READY], vec![]);
    many["closedByPullRequestsReferences"] = json!({"nodes": (520..526)
        .map(|n| json!({"number": n, "state": "OPEN", "mergedAt": null}))
        .collect::<Vec<_>>()});
    r.tracker.insert(many);
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "ticket/437", None).await;
    assert_eq!(body["changes_unread"], true, "{body}");
    samples::check("ticket.changes-unread.json", answer(status, body));
    // A ticket in a plugin's phase, which Obeya reads by `state.phase`.
    let r = rig().await;
    r.tracker
        .insert(issue(436, &["tehas:p-audit-review"], vec![]));
    let mut phased = view();
    phased
        .loose
        .insert(436, item(436, State::Phase("tehas:p-audit-review".into())));
    let mut open = issues();
    open.insert(436, issue(436, &["tehas:p-audit-review"], vec![]));
    r.app.synced(FACTORY, phased, vec![431]).await.unwrap();
    r.app.board().open_read(
        FACTORY,
        crate::ports_fake::open_items(open),
        BTreeMap::new(),
    );
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "ticket/436", None).await;
    assert_eq!(body["state"]["phase"], "tehas:p-audit-review", "{body}");
    samples::check("ticket.phase.json", answer(status, body));
    let (status, body) = r.obeya(&session, "GET", "tickets", None).await;
    let row = body["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["issue"] == 436)
        .cloned()
        .unwrap_or_else(|| panic!("no row for 436: {body}"));
    assert_eq!(row["state"]["kind"], "phase", "{row}");
    assert_eq!(row["state"]["phase"], "tehas:p-audit-review", "{row}");
    samples::check("tickets.phase.json", answer(status, body));

    // Before the first sync, nothing is guessed.
    let r = rig_with(false).await;
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "tickets", None).await;
    samples::check("tickets.unread.json", answer(status, body));
    let (status, body) = r.obeya(&session, "GET", "releases", None).await;
    samples::check("releases.unread.json", answer(status, body));

    // The last sync could not read two open tickets: both answers say so.
    let r = rig_left_out().await;
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "tickets", None).await;
    samples::check("tickets.left-out.json", answer(status, body));
    let (status, body) = r.obeya(&session, "GET", "releases", None).await;
    samples::check("releases.left-out.json", answer(status, body));

    // A stale status: no next start is shown, and each answer with the queue says why.
    let r = rig().await;
    let session = r.session().await;
    r.app
        .board()
        .line_read(FACTORY, Default::default(), (0, false));
    // The doubt is there before the queue is told, and no start stands beside it then.
    let (_, body) = r.obeya(&session, "GET", "queue", None).await;
    assert_eq!(body["next"], json!([]), "{body}");
    r.app.synced(FACTORY, view(), Vec::new()).await.unwrap();
    let (status, body) = r.obeya(&session, "GET", "queue", None).await;
    let unsure = body["unsure"].clone();
    assert!(unsure.is_string(), "{body}");
    assert_eq!(body["next"], json!([]));
    samples::check("queue.unsure.json", answer(status, body));
    let moved = json!({"kind": "loose", "issue": 432, "at": 0});
    let (status, body) = r.obeya(&session, "POST", "queue", Some(moved)).await;
    assert_eq!((status, &body["unsure"]), (200, &unsure));
    assert_eq!(body["next"], json!([]));
    let resp = r
        .request(
            "GET",
            &format!("/annex/obeya/f/{FACTORY}/events"),
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
                ("x-industry-session", &session),
            ],
            None,
        )
        .await;
    let (mut stream, mut buf) = (resp.into_body(), String::new());
    let event = next_event(&mut stream, &mut buf, "queue").await;
    assert_eq!((&event["unsure"], &event["next"]), (&unsure, &json!([])));

    // A person who may not read the factory's repository.
    let r = rig().await;
    let session = r.session().await;
    r.tracker.person.hide(true);
    let (status, body) = r.obeya(&session, "GET", "tickets", None).await;
    samples::check("error.reader.json", answer(status, body));
}

/// GitHub as a release reads it, in the World: tagged 0.10.0, current
/// 0.10 (#2) and next 0.11 (#3) with nothing open, a feature closed in
/// next, and the version file.
fn release_github(r: &Rig) {
    let w = &r.tracker.world;
    w.put_file("main", "Cargo.toml", b"[package]\nversion = \"0.10.0\"\n");
    let head = w.head("main").unwrap();
    w.clone().tag("v0.10.0", &head);
    w.clone().ticket(440, |t| {
        t.title("feat: dark mode")
            .kind(tehas_ports::Kind::Feature)
            .target("3")
            .closed(CloseReason::Done)
    });
}

/// The pass's read after a prepare: the release pending, and its bump as
/// GitHub said of it, in 1.x's words: `clean`, `unstable` (its checks have
/// not passed) or `dirty` (a conflict).
fn read_prepared(r: &Rig, state: &str) {
    use tehas_ports::{Mergeable, NotMergeable, Overall};
    let mut v = offered();
    v.buttons = workshop_sync::milestones::Buttons::default();
    v.pending = r.app_pending();
    let (merge, checks) = match state {
        "clean" => (Mergeable::Yes, Some(Overall::Pass)),
        "unstable" => (Mergeable::Yes, Some(Overall::Fail)),
        "dirty" => (Mergeable::No(NotMergeable::Conflict), Some(Overall::Pass)),
        _ => (Mergeable::Unknown, None),
    };
    let (mergeable, words) = workshop_sync::milestones::bump_words(merge, checks);
    let pending = r.app_pending().expect("a prepared release");
    v.bump = Some(workshop_sync::milestones::BumpRead {
        number: pending.pull,
        open: true,
        head: pending.head.clone(),
        mergeable,
        mergeable_state: Some(words.into()),
        merge,
        checks,
    });
    r.app.milestones_read(FACTORY, Ok(v));
}

impl Rig {
    fn app_pending(&self) -> Option<workshop_sync::milestones::Pending> {
        self.store.releases(FACTORY).unwrap().pending
    }

    /// The merges the World took, as (who, pull request, head).
    fn merges(&self) -> Vec<(String, u64, String)> {
        self.tracker
            .world
            .wrote()
            .into_iter()
            .filter_map(|w| match w.what {
                Write::Merge { no, head, .. } => Some((
                    w.by.login.as_str().to_owned(),
                    self.bumps.github(no.get()),
                    head.as_str().to_owned(),
                )),
                _ => None,
            })
            .collect()
    }

    /// The bumps the World took, as who proposed each.
    fn proposed(&self) -> Vec<String> {
        self.tracker
            .world
            .wrote()
            .into_iter()
            .filter_map(|w| match w.what {
                Write::Propose(_) => Some(w.by.login.as_str().to_owned()),
                _ => None,
            })
            .collect()
    }

    /// One milestones pass over the World, as the workshop's runs it, its
    /// read given to the App.
    async fn pass(&self, at: i64) {
        let (setup, sites) = &self.milestones;
        let read = workshop_sync::milestones::keep(sites, setup, &self.store, at).await;
        self.app.milestones_read(FACTORY, read);
    }

    /// The head of the prepared release's bump, as the World has it.
    fn bump_head(&self) -> tehas_ports::CommitId {
        tehas_ports::CommitId::new(self.app_pending().unwrap().head.unwrap()).unwrap()
    }
}

#[tokio::test]
async fn without_release_settings_the_presses_are_shown_and_say_why_not() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(status, 200, "{body}");
    for kind in ["minor", "patch"] {
        let k = &body["release"][kind];
        assert_eq!(k["state"], "none", "{body}");
        assert_eq!(k["prepare"]["can"], false);
        assert_eq!(k["prepare"]["why"], "This factory has no release setting.");
        assert_eq!(k["release"]["can"], false);
        assert_eq!(k["release"]["why"], "Prepare the release first.");
        assert_eq!(k["pull"], Value::Null);
        assert_eq!(k["uat"], Value::Null);
    }
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/prepare",
            Some(json!({"kind": "minor"})),
        )
        .await;
    assert_eq!(
        (status, &body["title"]),
        (409, &json!("This factory has no release setting."))
    );
}

#[tokio::test]
async fn a_minor_with_open_tickets_cannot_be_prepared_and_says_how_many() {
    let r = rig_of(true, true).await;
    let mut v = offered();
    v.next.as_mut().unwrap().open_issues = 3;
    r.app.milestones_read(FACTORY, Ok(v));
    let session = r.session().await;
    let (_, body) = r.obeya(&session, "GET", "releases", None).await;
    let minor = &body["release"]["minor"];
    assert_eq!(minor["version"], "0.11.0", "{body}");
    assert_eq!(minor["prepare"]["can"], false);
    assert_eq!(minor["prepare"]["why"], "3 tickets in 0.11 are still open.");
    assert_eq!(body["release"]["patch"]["prepare"]["can"], true);
    assert_eq!(body["release"]["patch"]["version"], "0.10.1");
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/prepare",
            Some(json!({"kind": "minor"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["title"], "3 tickets in 0.11 are still open.");
    assert!(r.proposed().is_empty());
}

#[tokio::test]
async fn prepare_opens_the_bump_as_the_person_and_release_merges_it_as_them() {
    let r = rig_of(true, true).await;
    release_github(&r);
    let session = r.session().await;
    let (_, body) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(
        body["release"]["minor"]["prepare"],
        json!({"can": true, "why": null})
    );

    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/prepare",
            Some(json!({"kind": "minor"})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["version"], "0.11.0");
    assert_eq!(
        body["pull"],
        json!({"number": 77, "url": "https://github.com/acme/acme-web/pull/77"})
    );
    // The bump's pull request is the person's, and nothing is merged.
    assert_eq!(r.proposed(), ["jules"]);
    assert!(r.merges().is_empty());
    let p = r.app_pending().unwrap();
    let head = r
        .tracker
        .world
        .head("release-v0.11.0")
        .map(|c| c.as_str().to_owned());
    assert_eq!(
        (p.pull, p.head.clone(), p.pressed_by.as_str()),
        (77, head, "jules")
    );

    // Until the pass reads the bump, it is prepared, and whether it can be
    // merged is not known.
    let (_, body) = r.obeya(&session, "GET", "releases", None).await;
    let minor = &body["release"]["minor"];
    assert_eq!(minor["state"], "prepared", "{body}");
    assert_eq!(
        minor["prepare"]["why"],
        "A version bump waits to be released."
    );
    assert_eq!(minor["release"]["can"], false);
    assert_eq!(
        minor["changes"],
        json!([{"issue": 440, "title": "feat: dark mode", "kind": "feature"}])
    );
    assert_eq!(minor["notes"], Value::Null);
    assert_eq!(minor["uat"], json!({"url": null, "state": "building"}));
    assert_eq!(
        body["release"]["patch"]["prepare"]["why"],
        "A version bump waits to be released."
    );
    assert_eq!(
        body["release"]["patch"]["release"]["why"],
        "Another version bump waits to be released."
    );
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/prepare",
            Some(json!({"kind": "patch"})),
        )
        .await;
    assert_eq!(
        (status, &body["title"]),
        (409, &json!("A version bump waits to be released."))
    );

    read_prepared(&r, "clean");
    let (_, body) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(
        body["release"]["minor"]["release"],
        json!({"can": true, "why": null})
    );

    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/release",
            Some(json!({"kind": "minor"})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["version"], "0.11.0");
    assert_eq!(body["pull"]["number"], 77);
    let merges = r.merges();
    assert_eq!(merges.len(), 1, "{merges:?}");
    assert_eq!(merges[0], ("jules".to_owned(), 77, p.head.clone().unwrap()));
}

#[tokio::test]
async fn a_release_is_not_merged_before_it_is_prepared_or_while_its_checks_wait() {
    let r = rig_of(true, true).await;
    release_github(&r);
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/release",
            Some(json!({"kind": "patch"})),
        )
        .await;
    assert_eq!(
        (status, &body["title"]),
        (409, &json!("Prepare the release first."))
    );
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "releases/prepare",
            Some(json!({"kind": "patch"})),
        )
        .await;
    assert_eq!(status, 200);
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/release",
            Some(json!({"kind": "minor"})),
        )
        .await;
    assert_eq!(
        (status, &body["title"]),
        (409, &json!("Another version bump waits to be released."))
    );

    // GitHub says the checks have not passed: the gate reads them again
    // itself, whatever the pass read last.
    read_prepared(&r, "clean");
    let head = r.bump_head();
    r.tracker.world.clone().check(
        &head,
        tehas_ports::Check::new(
            "ci".to_owned(),
            tehas_ports::CheckStatus::Done(tehas_ports::Conclusion::Failed),
        ),
    );
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/release",
            Some(json!({"kind": "patch"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["title"],
        "The checks of the version bump have not passed yet."
    );

    // GitHub itself refuses a person who may not merge.
    r.tracker.world.clone().check(
        &head,
        tehas_ports::Check::new(
            "ci".to_owned(),
            tehas_ports::CheckStatus::Done(tehas_ports::Conclusion::Passed),
        ),
    );
    *r.bumps.refuse_merge.lock().unwrap() = Some(Outcome::Forbidden);
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/release",
            Some(json!({"kind": "patch"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["title"],
        "Your account cannot merge in this repository."
    );
    *r.bumps.refuse_merge.lock().unwrap() = None;

    // The branch moved since it was prepared.
    r.tracker
        .world
        .push("release-v0.10.1", "a push", "teammate");
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/release",
            Some(json!({"kind": "patch"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["title"],
        "The version bump has changed since it was prepared."
    );

    read_prepared(&r, "unstable");
    let (_, body) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(
        body["release"]["patch"]["release"],
        json!({"can": false, "why": "The checks of the version bump have not passed yet."})
    );
}

#[tokio::test]
async fn the_release_samples_are_what_the_routes_answer() {
    let r = rig_of(true, true).await;
    release_github(&r);
    let session = r.session().await;
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/release",
            Some(json!({"kind": "minor"})),
        )
        .await;
    samples::check("release.refused.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/prepare",
            Some(json!({"kind": "minor"})),
        )
        .await;
    samples::check("prepare.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/prepare",
            Some(json!({"kind": "patch"})),
        )
        .await;
    samples::check("prepare.refused.json", answer(status, body));
    read_prepared(&r, "clean");
    let (status, mut body) = r.obeya(&session, "GET", "releases", None).await;
    body["generatedAt"] = json!("2026-11-18T12:00:00Z");
    samples::check("releases.prepared.json", answer(status, body));
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/release",
            Some(json!({"kind": "minor"})),
        )
        .await;
    samples::check("release.json", answer(status, body));
}

/// The answers of real factories, a 2.2 and a 2.3, to reads of one made-up
/// log, against what the rig answers for the same.
#[test]
fn a_log_is_read_here_as_the_factories_answer_it() {
    let recorded: Value = serde_json::from_str(testing::fake_mcp::RECORDED_LOG).unwrap();
    let runs = Runs::default();
    runs.console(recorded["log"].as_str().unwrap());
    let mut plain = 0;
    for read in recorded["reads"].as_array().unwrap() {
        let args = &read["args"];
        let asked = match (args["offset"].as_u64(), args["bytes"].as_u64()) {
            (Some(offset), Some(bytes)) => Some((offset, bytes as usize)),
            (None, None) => None,
            _ => continue,
        };
        plain += usize::from(asked.is_some());
        let here = runs.read_log("work-406-2", asked);
        if let Some(why) = read["refused"].as_str() {
            assert_eq!(here, Err(why.to_owned()), "{read}");
            continue;
        }
        let here = here.unwrap();
        for key in ["offset", "next", "size", "text"] {
            assert_eq!(here.get(key), read["answer"].get(key), "{key}: {read}");
        }
    }
    assert_eq!(plain, 28);
}

/// `n` lines of a console, each 24 bytes, from line `from` on.
fn lines(from: usize, n: usize) -> String {
    (from..from + n)
        .map(|i| format!("line {i:05} of the build\n"))
        .collect()
}

/// Every place that shows a ticket's runs, the console and the debug output, says each doubt
/// there is of them. Where the last run is not known no older one is shown. A cycle at work
/// is shown with the age of the word on it. What follows a first look goes on as ever.
#[tokio::test]
async fn each_place_that_shows_the_runs_says_what_is_in_doubt() {
    use factory_read::Doubt;
    let r = rig().await;
    let session = r.session().await;
    let doubt = |doubts: &[Doubt]| *r.runs.doubts.lock().unwrap() = doubts.to_vec();
    let look = async |rest: &str| {
        r.obeya(&session, "GET", &format!("ticket/406/{rest}"), None)
            .await
    };
    let ends = |ended: &str| {
        r.runs.sessions.lock().unwrap().get_mut(&406).unwrap()[0]["ended"] = json!(ended);
    };
    let time = chrono::DateTime::from_timestamp(1_792_485_967, 0);
    // The doubt, whether it hides an ended run, whether it is said of a cycle at work.
    let doubts = [
        (Doubt::NoCycles, true, true),
        (Doubt::OldCycles(time), true, true),
        (Doubt::OldAtWork(time), false, true),
        (Doubt::MaybeUnread, false, true),
        (Doubt::OldList, false, false),
        (Doubt::CutList(3), false, false),
    ];
    for (live, ended) in [(true, ""), (false, "2026-11-21T10:00:00Z")] {
        ends(ended);
        r.runs.console("one\n");
        doubt(&[]);
        let (status, sure) = look("session").await;
        assert_eq!(
            (status, &sure["text"], &sure["live"]),
            (200, &json!("one\n"), &json!(live))
        );
        let (_, flow) = look("debug").await;
        assert_eq!(flow["unread"], json!([]));
        for (one, hides, of_live) in &doubts {
            let what = format!("live {live}: {one:?}");
            doubt(std::slice::from_ref(one));
            let (_, flow) = look("debug").await;
            assert_eq!(flow["unread"], json!(["factory_sessions"]), "{what}");
            assert!(flow.to_string().contains("work-406-2"), "{what}");
            let (status, body) = look("session").await;
            let words = one.to_string();
            if *hides {
                assert_eq!(status, 502, "{what}");
                let body = body.to_string();
                assert!(
                    body.contains("last run is not known") && body.contains(&words),
                    "{body}"
                );
                assert!(!body.contains("work-406"), "{body}");
                continue;
            }
            assert_eq!(status, 200, "{what}: {body}");
            let is_said = !live || *of_live;
            let before = if is_said {
                format!("[industry: {words}]\n\n")
            } else {
                String::new()
            };
            assert_eq!(body["text"], format!("{before}one\n"), "{what}");
            assert_eq!(
                (&body["offset"], &body["next"]),
                (&sure["offset"], &sure["next"])
            );
            // Further on there is no place to say it: a run at work is not followed then.
            let (status, body) = look("session?offset=0").await;
            if live && is_said {
                assert_eq!(status, 502, "{what}");
                assert!(body.to_string().contains(&words), "{body}");
                assert!(body.get("live").is_none(), "{body}");
            } else {
                assert_eq!((status, &body["text"]), (200, &json!("one\n")), "{what}");
            }
        }
    }
    // Two of them are both said, with the time and the number.
    doubt(&[Doubt::OldList, Doubt::CutList(3)]);
    let text = look("session").await.1["text"].as_str().unwrap().to_owned();
    assert!(
        text.contains("list of runs is old") && text.contains("left 3 damaged"),
        "{text}"
    );
    // A run without a console is no word that the ticket has none, while one may be missing.
    r.runs.logs.lock().unwrap().remove("work-406-2");
    assert_eq!(look("session").await.0, 502);
    doubt(&[]);
    assert_eq!(look("session").await.1, json!({"run": null}));
}

/// A status that grows old while a page follows the console: the next look says so in place
/// of a further piece, and the console opened again has the line before it.
#[tokio::test]
async fn a_console_is_not_followed_on_an_old_word() {
    let r = rig().await;
    let session = r.session().await;
    let look = async |query: String| {
        let path = format!("ticket/406/session{query}");
        r.obeya(&session, "GET", &path, None).await
    };
    r.runs.console("one\n");
    let (status, first) = look(String::new()).await;
    assert_eq!((status, &first["live"]), (200, &json!(true)));
    let further = format!("?offset={}", first["next"]);
    r.runs.console("one\ntwo\n");
    let (status, next) = look(further.clone()).await;
    assert_eq!((status, &next["text"]), (200, &json!("two\n")));
    let since = chrono::DateTime::from_timestamp(1_792_485_967, 0);
    let doubt = factory_read::Doubt::OldAtWork(since);
    *r.runs.doubts.lock().unwrap() = vec![doubt.clone()];
    let (status, body) = look(further).await;
    assert_eq!(status, 502, "{body}");
    assert!(body.to_string().contains(&doubt.to_string()), "{body}");
    let (status, again) = look(String::new()).await;
    assert_eq!((status, &again["live"]), (200, &json!(true)));
    let text = again["text"].as_str().unwrap();
    assert_eq!(text, format!("[industry: {doubt}]\n\none\ntwo\n"));
}

/// With words before it a full piece is no longer than one without, which is the most that
/// Obeya takes, and nothing of the log is lost from where the piece says that it starts.
/// One line alone that is longer than what the words leave is before that: a first look
/// never shows the line that it starts in the middle of, for a secret in it would be cut.
#[tokio::test]
async fn words_before_a_console_take_nothing_from_it() {
    let r = rig().await;
    let session = r.session().await;
    // A run that has ended: one at work is not followed while it is in doubt.
    r.runs.sessions.lock().unwrap().get_mut(&406).unwrap()[0]["ended"] =
        json!("2026-11-21T10:00:00Z");
    *r.runs.doubts.lock().unwrap() = vec![factory_read::Doubt::OldList];
    let look = async |query: String| {
        let path = format!("ticket/406/session{query}");
        r.obeya(&session, "GET", &path, None).await.1
    };
    let one_line = format!("{}\n", "x".repeat(workshop::CHUNK - 40));
    for (log, least) in [(lines(0, 9000), workshop::CHUNK / 2), (one_line, 0)] {
        r.runs.console(&log);
        let mut piece = look(String::new()).await;
        let text = piece["text"].as_str().unwrap();
        assert!(text.len() <= workshop::CHUNK, "{}", text.len());
        let mut shown = text.split_once("]\n\n").unwrap().1.to_owned();
        let from = usize::try_from(piece["offset"].as_u64().unwrap()).unwrap();
        while piece["next"].as_u64() < piece["size"].as_u64() {
            piece = look(format!("?offset={}", piece["next"])).await;
            shown.push_str(piece["text"].as_str().unwrap());
        }
        assert!(shown.len() >= least, "{}", shown.len());
        assert_eq!(shown, log[from..]);
    }
}

/// The size is asked once, as a long console is first shown, and only of a
/// factory that leaves it out; a short console takes one read, and so does
/// each look at what follows.
#[tokio::test]
async fn a_console_is_read_as_seldom_as_the_factory_lets() {
    let r = rig().await;
    let session = r.session().await;
    let long = lines(0, 9000);
    let size = long.len() as u64;
    let tail = size - workshop::CHUNK as u64;
    for sized in [false, true] {
        r.runs.sized.store(sized, Ordering::SeqCst);
        r.runs.console(&long);
        let (status, body) = r.obeya(&session, "GET", "ticket/406/session", None).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!((&body["size"], &body["next"]), (&json!(size), &json!(size)));
        assert!(long.ends_with(body["text"].as_str().unwrap()));
        let asked = if sized {
            vec![Some(0), Some(tail)]
        } else {
            vec![Some(0), None, Some(tail)]
        };
        assert_eq!(r.runs.reads(), asked);
        // The page asks for what follows, and then from the middle.
        for from in [size, 24] {
            let path = format!("ticket/406/session?offset={from}");
            let (status, body) = r.obeya(&session, "GET", &path, None).await;
            assert_eq!(status, 200, "{body}");
            assert_eq!(body["offset"], from);
            assert!(body["size"].as_u64() >= body["next"].as_u64(), "{body}");
            assert_eq!(r.runs.reads(), [Some(from)]);
        }
        r.runs.console("short\n");
        let (status, body) = r.obeya(&session, "GET", "ticket/406/session", None).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(
            (&body["text"], &body["size"]),
            (&json!("short\n"), &json!(6))
        );
        assert_eq!(r.runs.reads(), [Some(0)]);
    }
}

/// The whole of a long console is shown, chunk after chunk, whether or not
/// the factory gives its size.
#[tokio::test]
async fn a_long_console_is_read_from_its_start_to_its_end() {
    let r = rig().await;
    let session = r.session().await;
    let long = lines(0, 9000) + "the last line has no end";
    for s in r.runs.sessions.lock().unwrap().get_mut(&406).unwrap() {
        s["ended"] = json!("2026-11-21T10:00:00Z");
    }
    for sized in [false, true] {
        r.runs.sized.store(sized, Ordering::SeqCst);
        r.runs.console(&long);
        let (mut all, mut from) = (String::new(), 0);
        while from < long.len() as u64 {
            let path = format!("ticket/406/session?offset={from}");
            let (status, body) = r.obeya(&session, "GET", &path, None).await;
            assert_eq!(status, 200, "{body}");
            all.push_str(body["text"].as_str().unwrap());
            let next = body["next"].as_u64().unwrap();
            assert!(next > from, "{body}");
            from = next;
        }
        assert!(all == long, "{} of {}", all.len(), long.len());
    }
}

/// The run writes on between the read that finds the size and the one that
/// takes the end: what came since is given by the next look.
#[tokio::test]
async fn a_console_that_grows_as_it_is_opened_loses_nothing() {
    let r = rig().await;
    let session = r.session().await;
    let (long, longer) = (lines(0, 9000), lines(0, 12000));
    r.runs.console(&long);
    r.runs.later.lock().unwrap().extend([long, longer.clone()]);
    let (status, body) = r.obeya(&session, "GET", "ticket/406/session", None).await;
    assert_eq!(status, 200, "{body}");
    let next = body["next"].as_u64().unwrap();
    assert!(body["size"].as_u64().unwrap() >= next, "{body}");
    let path = format!("ticket/406/session?offset={next}");
    let (status, on) = r.obeya(&session, "GET", &path, None).await;
    assert_eq!(status, 200, "{on}");
    let from = body["offset"].as_u64().unwrap() as usize;
    let both = format!(
        "{}{}",
        body["text"].as_str().unwrap(),
        on["text"].as_str().unwrap()
    );
    assert!(longer[from..].starts_with(&both));
    assert!(both.len() > workshop::CHUNK);
}

/// The factory masks more of the console once more of it is written, and
/// it is shorter than it was: the factory refuses a start past its end.
#[tokio::test]
async fn a_console_that_becomes_shorter_is_still_shown() {
    let r = rig().await;
    let session = r.session().await;
    let (long, shorter) = (lines(0, 9000), lines(0, 5000));
    r.runs.console(&long);
    r.runs
        .later
        .lock()
        .unwrap()
        .extend([long.clone(), shorter.clone()]);
    let (status, body) = r.obeya(&session, "GET", "ticket/406/session", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["size"], shorter.len());
    assert_eq!(body["next"], shorter.len());
    assert!(shorter.ends_with(body["text"].as_str().unwrap()));

    // A page that follows the console and is past its end by now goes on
    // from the new end, at the start of the line being written.
    r.runs.console(&(shorter.clone() + "half a li"));
    let path = format!("ticket/406/session?offset={}", long.len());
    let (status, body) = r.obeya(&session, "GET", &path, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["text"], "");
    assert_eq!(body["next"], shorter.len());
    r.runs.console(&(shorter.clone() + "half a line\nand on\n"));
    let path = format!("ticket/406/session?offset={}", shorter.len());
    let (status, body) = r.obeya(&session, "GET", &path, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["text"], "half a line\nand on\n");
    assert_eq!(r.runs.reads(), [Some(shorter.len() as u64)]);
}

#[tokio::test]
async fn a_session_console_opens_on_its_end_and_reads_on() {
    let r = rig().await;
    let session = r.session().await;
    // A console longer than a chunk: the first read is its last 64 KiB,
    // from the first whole line in them.
    let line = |i: usize| format!("line {i:05} of the build\n");
    let long: String = (0..4000).map(line).collect();
    assert!(long.len() > workshop::CHUNK);
    r.runs
        .logs
        .lock()
        .unwrap()
        .insert("work-406-2".into(), long.clone());
    let (status, body) = r.obeya(&session, "GET", "ticket/406/session", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["run"], "work-406-2");
    assert_eq!(body["live"], true);
    assert_eq!(body["size"], long.len());
    assert_eq!(body["next"], long.len());
    let text = body["text"].as_str().unwrap();
    assert!(text.len() <= workshop::CHUNK);
    assert!(text.ends_with(&line(3999)));
    assert!(text.starts_with("line "), "{}", &text[..40]);
    let offset = body["offset"].as_u64().unwrap() as usize;
    assert_eq!(&long[offset..], text);

    // The run writes on; the next read gives what follows, and a line
    // still being written waits for its end.
    let next = body["next"].as_u64().unwrap();
    r.runs
        .logs
        .lock()
        .unwrap()
        .get_mut("work-406-2")
        .unwrap()
        .push_str("test result: ok\nhalf a li");
    let (status, body) = r
        .obeya(
            &session,
            "GET",
            &format!("ticket/406/session?offset={next}"),
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["offset"], next);
    assert_eq!(body["text"], "test result: ok\n");
    assert_eq!(body["next"], next + 16);
    let (status, body) = r
        .obeya(&session, "GET", "ticket/406/session?offset=abc", None)
        .await;
    assert_eq!(status, 400, "{body}");
}

/// The log of a run that has ended is parted between two lines too while more of it follows:
/// a secret in two halves is known in neither. Its last line is shown without an end.
#[tokio::test]
async fn the_rest_of_an_ended_console_is_parted_between_lines() {
    let r = rig().await;
    let session = r.session().await;
    r.runs.sessions.lock().unwrap().get_mut(&406).unwrap()[0]["ended"] =
        json!("2026-11-21T10:00:00Z");
    let before = lines(0, workshop::CHUNK / lines(0, 1).len());
    // The bound falls behind `ghp_a`, and neither half of that key is known as one.
    let secret = "the key is ghp_abcdefghijklmnopqrstuvwxyz0123456789\n";
    let half = &secret[..workshop::CHUNK - before.len()];
    assert_eq!(half, "the key is ghp_a");
    r.runs.console(&format!("{before}{secret}the last line"));
    let look = async |offset: usize| {
        let path = format!("ticket/406/session?offset={offset}");
        r.obeya(&session, "GET", &path, None).await.1
    };
    let first = look(0).await;
    assert_eq!(first["live"], false);
    assert_eq!(first["next"], before.len());
    assert_eq!(first["text"], before);
    let rest = look(before.len()).await;
    let text = rest["text"].as_str().unwrap();
    assert!(!text.contains("bcdefghij"), "{text}");
    assert!(text.starts_with("the key is ") && text.ends_with("\nthe last line"));
    assert_eq!(rest["next"], rest["size"]);
}

#[tokio::test]
async fn a_session_console_hides_secrets_and_escapes() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "ticket/406/session", None).await;
    assert_eq!(status, 200, "{body}");
    let text = body["text"].as_str().unwrap();
    assert_eq!(
        text,
        "cargo test\nCompiling 100%\nGITHUB_TOKEN=[hidden]\n\
         curl -H \"Authorization: [hidden]\" https://api.example.org\n\
         test result: ok. 12 passed\n"
    );
    assert!(!body.to_string().contains("ghp_"));
    assert!(!body.to_string().contains("eyJ"));
}

/// Harm: a person reads that the ticket has no run with a console, and the factory has
/// one that it cannot give, or cannot give now.
#[tokio::test]
async fn a_console_that_the_factory_does_not_give_is_not_said_to_be_none() {
    let r = rig().await;
    let session = r.session().await;
    for s in r.runs.sessions.lock().unwrap().get_mut(&406).unwrap() {
        s["ended"] = json!("2026-11-21T10:00:00Z");
    }
    let look = || r.obeya(&session, "GET", "ticket/406/session", None);

    let busy = "factory_session: 503 busy";
    *r.runs.refuses.lock().unwrap() = Some(busy.to_owned());
    let (status, body) = look().await;
    assert_eq!(status, 502, "{body}");
    assert_eq!(body["title"], "The console could not be read.");
    *r.runs.refuses.lock().unwrap() = None;

    // The list has no console, and a log is left out of it.
    r.runs.logs.lock().unwrap().remove("work-406-2");
    let left_out = |n| {
        let mut left = r.runs.left_out.lock().unwrap();
        left.insert("work-406-2".to_owned(), n);
    };
    left_out(1);
    let (status, body) = look().await;
    assert_eq!(status, 502, "{body}");
    assert_eq!(
        body["title"],
        "The console could not be read. It is not shown because the factory left out a log \
         of this run that it cannot give, and that may be the console."
    );
    left_out(0);
    assert_eq!(look().await, (200, json!({"run": null})));

    // One that is in the list is shown, whatever else is left out.
    left_out(1);
    r.runs.console("the end\n");
    let (status, body) = look().await;
    assert_eq!((status, &body["text"]), (200, &json!("the end\n")));
}

#[tokio::test]
async fn a_ticket_not_worked_on_has_no_session() {
    let r = rig().await;
    let session = r.session().await;
    // 431 has no run at all.
    let (status, body) = r.obeya(&session, "GET", "ticket/431/session", None).await;
    assert_eq!((status, body), (200, json!({"run": null})));
    // 406's runs ended: the last one is shown, not live.
    for s in r.runs.sessions.lock().unwrap().get_mut(&406).unwrap() {
        s["ended"] = json!("2026-11-21T10:00:00Z");
    }
    let (status, body) = r.obeya(&session, "GET", "ticket/406/session", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["run"], "work-406-2");
    assert_eq!(body["live"], false);
    // A run whose console is gone is no session.
    r.runs.logs.lock().unwrap().remove("work-406-2");
    let (status, body) = r.obeya(&session, "GET", "ticket/406/session", None).await;
    assert_eq!((status, body), (200, json!({"run": null})));
    // A ticket that is not open here.
    let (status, body) = r.obeya(&session, "GET", "ticket/999/session", None).await;
    assert_eq!(status, 404);
    assert_eq!(body["title"], "There is no such open ticket here.");
}

#[tokio::test]
async fn a_reader_without_access_gets_no_session() {
    let r = rig().await;
    let session = r.session().await;
    r.tracker.person.hide(true);
    let (status, body) = r.obeya(&session, "GET", "ticket/406/session", None).await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(
        body["title"],
        "Your account cannot read this factory's repository."
    );
}

#[tokio::test]
async fn release_is_refused_and_the_bump_closed_when_next_gained_a_ticket() {
    let r = rig_of(true, true).await;
    release_github(&r);
    let session = r.session().await;
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "releases/prepare",
            Some(json!({"kind": "minor"})),
        )
        .await;
    assert_eq!(status, 200);
    // As if industry had prepared it on its own: a person's bump is
    // released as it always was.
    r.store
        .update_releases(FACTORY, |k| {
            if let Some(p) = k.pending.as_mut() {
                p.auto = true;
            }
            Ok(())
        })
        .unwrap();
    read_prepared(&r, "clean");
    // A ticket was put in 0.11 since the bump was prepared.
    r.tracker
        .world
        .clone()
        .ticket(460, |t| t.title("Late").target("3"));
    assert!(moves::a_pass_is_wanted(&r).await, "for the bump prepared");
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/release",
            Some(json!({"kind": "minor"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["title"],
        "0.11 gained a ticket since the bump was prepared. The bump is closed."
    );
    samples::check("release.gained.json", answer(status, body));
    assert!(r.merges().is_empty(), "nothing merges");
    assert!(moves::a_pass_is_wanted(&r).await, "for the bump closed");
    let closed: Vec<(AccountKind, u64)> = r
        .tracker
        .world
        .wrote()
        .into_iter()
        .filter_map(|w| match w.what {
            Write::CloseChange { no } => Some((w.by.kind, r.bumps.github(no.get()))),
            _ => None,
        })
        .collect();
    assert_eq!(closed, [(AccountKind::Ours, 77)], "closed as the App");
    assert_eq!(r.app_pending(), None);
}

#[tokio::test]
async fn the_rolling_sample_is_what_the_route_answers() {
    let r = rig_rolling(true, true, settings::Roll::Prepare).await;
    // The pass read 0.11 again and found a ticket closed while its pull
    // request is open; 0.10 has nothing to patch.
    r.store
        .update_releases(FACTORY, |k| {
            k.checked = vec![workshop_sync::milestones::Checked {
                kind: workshop_sync::milestones::Kind::Minor,
                version: "0.11.0".into(),
                at: 1_795_000_000,
                why: "#407 is closed, but pull request #77 for it is still open.".into(),
            }];
            Ok(())
        })
        .unwrap();
    let mut read = offered();
    read.next.as_mut().unwrap().closed_issues = 2;
    r.app.milestones_read(FACTORY, Ok(read));
    let session = r.session().await;
    let (status, mut body) = r.obeya(&session, "GET", "releases", None).await;
    body["generatedAt"] = json!("2026-11-18T12:00:00Z");
    assert_eq!(body["release"]["minor"]["roll"]["state"], "waiting");
    assert_eq!(body["release"]["minor"]["roll"]["mode"], "prepare");
    assert_eq!(body["release"]["patch"]["roll"]["state"], "waiting");
    samples::check("releases.rolling.json", answer(status, body));
    // Without what the pass found, the finished minor is due.
    r.store
        .update_releases(FACTORY, |k| {
            k.checked.clear();
            Ok(())
        })
        .unwrap();
    let (_, body) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(
        body["release"]["minor"]["roll"],
        json!({"mode": "prepare", "state": "due", "at": null, "why": null, "auto": false})
    );
}

/// A secret that must never reach a debug output or a filed issue.
const GHP: &str = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";

fn at(t: &str) -> i64 {
    workshop_sync::epoch(&format!("2026-11-20T{t}Z")).unwrap()
}

/// A label put on (`on`) or taken off by `by` at `t`, as the board reads it.
fn label_event(on: bool, label: &str, by: &str, t: &str) -> tehas_ports::TicketEvent {
    let m = mark_of(label);
    let mut e = tehas_ports::TicketEvent::new(if on {
        tehas_ports::Happened::Marked(m)
    } else {
        tehas_ports::Happened::Unmarked(m)
    });
    e.by = Some(tehas_ports::Account::new(
        Realm::CodeHost,
        tehas_ports::Login::new(by),
        AccountKind::Person,
    ));
    e.at = Some(At::new(at(t)));
    e
}

/// Comment `id` on 431 by `by` at `t`, with GitHub's address.
fn debug_comment(id: u64, by: &str, t: &str, body: &str) -> tehas_ports::Comment {
    let mut c = tehas_ports::Comment::new(
        tehas_ports::CommentId::new(id.to_string()),
        At::new(at(t)),
        tehas_ports::Revision::new("r"),
        tehas_ports::WebLink::new(format!(
            "https://github.example/acme/acme-web/issues/431#issuecomment-{id}"
        ))
        .unwrap(),
    );
    c.author = Some(tehas_ports::Account::new(
        Realm::CodeHost,
        tehas_ports::Login::new(by),
        AccountKind::Person,
    ));
    c.body = body.to_owned();
    c
}

/// 431's flow: jules makes it ready, the factory asks, jules presses the
/// answer, the factory's second planning turn takes it, and the question
/// label comes off.
fn flow_rig(r: &Rig) {
    let question = "**The question**\n\nPer account or per address?";
    r.tracker.debug(
        431,
        vec![
            label_event(true, "tehas:ready", "jules", "10:00:00"),
            label_event(false, "tehas:question", "acme-bot", "10:10:00"),
        ],
        vec![
            debug_comment(101, "acme-bot", "10:02:00", question),
            debug_comment(
                102,
                "jules",
                "10:20:00",
                &format!("Pasted by mistake: GITHUB_TOKEN={GHP}"),
            ),
        ],
    );
    r.store
        .set_ticket(
            FACTORY,
            431,
            &queue::ticket::Ticket::Question,
            None,
            &[
                workshop_sync::HistoryRow {
                    at: at("10:01:00"),
                    before: "Not ready".into(),
                    after: "Queued".into(),
                    source: queue::ticket::Source::Person("jules".into()),
                    what: "jules added tehas:ready".into(),
                },
                workshop_sync::HistoryRow {
                    at: at("10:03:00"),
                    before: "Queued".into(),
                    after: "Question".into(),
                    source: queue::ticket::Source::Factory,
                    what: "The factory asked a question".into(),
                },
            ],
            at("10:03:00"),
        )
        .unwrap();
    let id = r
        .store
        .chat_add(
            FACTORY,
            431,
            workshop_sync::Whose {
                login: "jules",
                account: "",
            },
            at("10:06:00"),
            workshop_sync::ChatKind::Press,
            "jules answered: Per address",
        )
        .unwrap();
    r.store
        .chat_logged(
            id,
            "https://github.example/acme/acme-web/issues/431#issuecomment-103",
        )
        .unwrap();
    r.runs.sessions.lock().unwrap().insert(
        431,
        vec![
            json!({"id": "plan-431-2", "issue": 431, "kind": "plan", "turn": 2,
                   "startedAt": "2026-11-20T10:07:00Z", "input": "Per address"}),
            json!({"id": "plan-431-1", "issue": 431, "kind": "plan", "turn": 1,
                   "outcome": "finished", "startedAt": "2026-11-20T10:02:30Z",
                   "endedAt": "2026-11-20T10:04:00Z"}),
        ],
    );
}

#[tokio::test]
async fn a_tickets_debug_output_is_its_flow_in_order() {
    let r = rig().await;
    flow_rig(&r);
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "ticket/431/debug", None).await;
    assert_eq!(status, 200, "{body}");
    let order: Vec<(String, String)> = body["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["at"].as_str().unwrap()[11..].to_owned(),
                e["kind"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let want = [
        ("10:00:00Z", "label"),
        ("10:01:00Z", "state"),
        ("10:02:00Z", "comment"),
        ("10:02:30Z", "factory"),
        ("10:03:00Z", "state"),
        ("10:06:00Z", "press"),
        ("10:07:00Z", "factory"),
        ("10:10:00Z", "label"),
        ("10:20:00Z", "comment"),
    ];
    let want: Vec<(String, String)> = want
        .iter()
        .map(|(a, k)| ((*a).to_owned(), (*k).to_owned()))
        .collect();
    assert_eq!(order, want, "{body:#}");
    let e = &body["events"];
    assert_eq!(
        e[2]["body"],
        "**The question**\n\nPer account or per address?"
    );
    assert_eq!(e[2]["by_bot"], true);
    assert_eq!(e[5]["wrote"]["what"], "comment");
    assert_eq!(e[6]["input"], "Per address");
    assert_eq!(e[8]["by_bot"], false);
    assert_eq!(body["capped"], false);
    assert_eq!(body["unread"], json!([]));
    assert!(!body.to_string().contains(GHP), "a secret is never shown");
    // The history is read as the person.
    assert!(r.tracker.world.sent_by(&r.jules_actor()) > 0);
    samples::check("debug.json", answer(status, body));
}

#[tokio::test]
async fn a_ticket_without_kept_states_gives_its_state_now() {
    let r = rig().await;
    let (status, body) = r
        .obeya(&r.session().await, "GET", "ticket/432/debug", None)
        .await;
    assert_eq!(status, 200, "{body}");
    let now: Vec<&Value> = body["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "state_now")
        .collect();
    assert_eq!(now.len(), 1, "{body:#}");
    assert!(now[0]["state"].is_string());
}

#[tokio::test]
async fn a_reader_without_access_gets_no_debug_output() {
    let r = rig().await;
    flow_rig(&r);
    let session = r.session().await;
    r.tracker.person.hide(true);
    let (status, body) = r.obeya(&session, "GET", "ticket/431/debug", None).await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(
        body["title"],
        "Your account cannot read this factory's repository."
    );
}

#[tokio::test]
async fn an_unknown_ticket_has_no_debug_output() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "ticket/999/debug", None).await;
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["title"], "There is no such ticket here.");
}

#[tokio::test]
async fn a_long_flow_keeps_its_newest_events_under_the_cap() {
    let r = rig().await;
    let big = "x".repeat(70 * 1024);
    r.tracker.debug(
        431,
        Vec::new(),
        (0..40)
            .map(|i| debug_comment(i, "jules", &format!("10:{i:02}:00"), &big))
            .collect(),
    );
    let session = r.session().await;
    let resp = r
        .request(
            "GET",
            &format!("/annex/obeya/f/{FACTORY}/ticket/431/debug"),
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
                ("x-industry-session", &session),
            ],
            None,
        )
        .await;
    assert_eq!(resp.status(), 200);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(bytes.len() <= workshop_sync::ANSWER_MAX, "{}", bytes.len());
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["capped"], true);
    let comments: Vec<&Value> = body["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "comment")
        .collect();
    assert!(
        comments.len() < 40 && comments.len() > 20,
        "{}",
        comments.len()
    );
    assert_eq!(comments.last().unwrap()["id"], 39, "the newest is kept");
    let one = comments[0]["body"].as_str().unwrap();
    assert!(one.len() <= workshop_sync::BODY_MAX);
    assert!(one.ends_with(workshop_sync::CUT));
}

/// Obeya's repository, and the refusal that names it, byte for byte,
/// whichever crate writes the name.
#[test]
fn a_debug_output_names_obeya_s_repository() {
    assert_eq!(workshop::report::REPO, "tehas-app/tehas-annex-obeya");
    assert_eq!(
        workshop::report::cannot_file(),
        "Your account cannot open issues in tehas-app/tehas-annex-obeya."
    );
}

/// tehas-obeya as the person sees it: one they may read when `status` is
/// 200, else hidden, and whether it is private.
fn obeya_repo(r: &Rig, status: u16, private: bool) {
    if private {
        r.report.world.clone().private();
    }
    r.report.person.hide(status != 200);
}

fn filing(expected: &str, output: &str) -> Value {
    json!({"title": "The answer was taken as a reply", "expected": expected,
           "instead": "", "body": output})
}

#[tokio::test]
async fn a_debug_output_is_filed_in_obeya_as_the_person() {
    let r = rig().await;
    obeya_repo(&r, 200, false);
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "report", None).await;
    assert_eq!(
        (status, &body),
        (
            200,
            &json!({"can": true, "repo": "tehas-app/tehas-annex-obeya", "private": false})
        )
    );
    samples::check("report.can.json", answer(status, body));
    let output = format!("10:00:00Z jules label added tehas:ready\nGITHUB_TOKEN={GHP}\n");
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "report",
            Some(filing("It starts turn 2 with my answer", &output)),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!({"url": "https://github.example/tehas-app/tehas-annex-obeya/issues/1", "number": 1,
               "repo": "tehas-app/tehas-annex-obeya", "private": false})
    );
    samples::check("report.json", answer(status, body));
    let filed = r.report.filed();
    assert_eq!(filed.len(), 1);
    let (_, title, text, login) = &filed[0];
    assert_eq!(login, "jules", "as the person");
    assert_eq!(title, "The answer was taken as a reply");
    assert_eq!(
        text,
        "## What did you expect to happen?\n\nIt starts turn 2 with my answer\n\n\
         ## Debug output\n\n```\n10:00:00Z jules label added tehas:ready\n\
         GITHUB_TOKEN=[hidden]\n```\n"
    );
    // Access was asked again on filing, as the person, never as the App
    // (the test's site files with no request of its own).
    let jules = r.jules_actor();
    assert_eq!(r.report.world.sent_by(&jules), 2);
    assert_eq!(r.report.world.sent(), 2);
    // The answer to whether one may file is kept a while.
    let (status, _) = r.obeya(&session, "GET", "report", None).await;
    assert_eq!(status, 200);
    assert_eq!(r.report.world.sent_by(&jules), 2);
}

/// Whether one may file is kept for the sign-in that asked: another sign-in
/// reads its own answer, and the first keeps its.
#[tokio::test]
async fn each_sign_in_of_a_login_reads_whether_it_may_file() {
    let r = rig().await;
    let first = r.session().await;
    let second = r.signed_in("jules", "gho_other").await;
    for (session, status, can) in [
        (&first, 200, true),
        (&second, 404, false),
        (&first, 404, true),
    ] {
        obeya_repo(&r, status, false);
        let (status, body) = r.obeya(session, "GET", "report", None).await;
        assert_eq!((status, &body["can"]), (200, &json!(can)), "{body}");
    }
}

#[tokio::test]
async fn a_filing_says_what_happened_instead_and_whether_it_is_private() {
    let r = rig().await;
    obeya_repo(&r, 200, true);
    let session = r.session().await;
    let mut f = filing("E", "out");
    f["instead"] = json!("I");
    let (status, body) = r.obeya(&session, "POST", "report", Some(f)).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["private"], true);
    let filed = r.report.filed();
    assert_eq!(
        filed[0].2,
        "## What did you expect to happen?\n\nE\n\n## What happened instead?\n\nI\n\n\
         ## Debug output\n\n```\nout\n```\n"
    );
}

#[tokio::test]
async fn a_person_without_access_cannot_file() {
    let r = rig().await;
    obeya_repo(&r, 404, false);
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "report", None).await;
    assert_eq!(
        (status, &body),
        (
            200,
            &json!({"can": false, "repo": "tehas-app/tehas-annex-obeya", "private": true})
        )
    );
    samples::check("report.can.false.json", answer(status, body));
    let (status, body) = r
        .obeya(&session, "POST", "report", Some(filing("E", "out")))
        .await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(
        body["title"],
        "Your account cannot open issues in tehas-app/tehas-annex-obeya."
    );
    samples::check("report.refused.json", answer(status, body));
    // GitHub refuses the filing itself.
    let r = rig().await;
    obeya_repo(&r, 200, false);
    *r.report.shaped.state.fail_file.lock().unwrap() = Some(Outcome::Forbidden);
    let session = r.session().await;
    let (status, body) = r
        .obeya(&session, "POST", "report", Some(filing("E", "out")))
        .await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(
        body["title"],
        "Your account cannot open issues in tehas-app/tehas-annex-obeya."
    );
    assert!(r.report.filed().is_empty());
    // A filing that does not read is refused before GitHub is asked.
    let (status, _) = r
        .obeya(
            &session,
            "POST",
            "report",
            Some(json!({"title": "T", "body": "B"})),
        )
        .await;
    assert_eq!(status, 400);
}

/// What a person reads when their debug report may have been filed.
const MAYBE_FILED: &str = "The issue may have been filed, but no clear answer came back. \
     Look for it in tehas-app/tehas-annex-obeya before you file it again.";

/// The outcomes of a report that may have been filed: those of a ticket's
/// create, and a failure of the site's own.
fn maybe_lost() -> Vec<Outcome> {
    let server = Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    };
    maybe_made().into_iter().chain([server]).collect()
}

/// A report whose answer was lost, or did not read, may be filed all the
/// same: the person is told so and where to look, never that it was not
/// filed (tehas-app/tehas-industry#3207).
#[tokio::test]
async fn a_debug_report_whose_answer_is_lost_is_said_to_be_maybe_filed() {
    for lost in maybe_lost() {
        let r = rig().await;
        obeya_repo(&r, 200, false);
        let session = r.session().await;
        *r.report.shaped.state.lose_file.lock().unwrap() = Some(lost.clone());
        let (status, body) = r
            .obeya(&session, "POST", "report", Some(filing("E", "out")))
            .await;
        assert_eq!(r.report.filed().len(), 1, "{lost:?}: it was filed");
        assert_eq!(
            (status, &body["title"]),
            (502, &json!(MAYBE_FILED)),
            "{lost:?}"
        );
    }
}

/// The log says that a filing failed and why, and nothing of the report,
/// which may hold what the person wrote and their chat. The test above is
/// run in a process of its own, whose standard error is that log whole. How
/// many files the host lets it open is no part of this: with few the workshop
/// says so in a line at its start.
#[test]
fn a_debug_report_that_fails_leaves_none_of_its_text_in_the_log() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "--nocapture",
            "obeya_routes::a_debug_report_whose_answer_is_lost_is_said_to_be_maybe_filed",
        ])
        .output()
        .unwrap();
    let ran = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && ran.contains("1 passed"), "{ran}");
    let line = |o: &Outcome| {
        let why = workshop_sync::open_work::outcome_clause(o, Speaker::Operator);
        format!("industry-workshop: filing in tehas-app/tehas-annex-obeya: {why}\n")
    };
    let log = String::from_utf8(out.stderr).unwrap();
    let of_files = " descriptors, so at most ";
    let of_reports = log.split_inclusive('\n').filter(|l| !l.contains(of_files));
    assert_eq!(
        of_reports.collect::<String>(),
        maybe_lost().iter().map(line).collect::<String>()
    );
}

/// An answer that names the issue by no number of this project is of an
/// issue that was made.
#[tokio::test]
async fn a_debug_report_answered_with_no_number_is_said_to_be_maybe_filed() {
    let r = rig().await;
    obeya_repo(&r, 200, false);
    let session = r.session().await;
    r.report.shaped.state.key_file.store(true, Ordering::SeqCst);
    let (status, body) = r
        .obeya(&session, "POST", "report", Some(filing("E", "out")))
        .await;
    assert_eq!(r.report.filed().len(), 1, "it was filed");
    assert_eq!((status, &body["title"]), (502, &json!(MAYBE_FILED)));
}

/// A report that surely was not filed is said not to be, and pressed again
/// it files.
#[tokio::test]
async fn a_debug_report_that_was_surely_not_filed_says_so_and_files_again() {
    for not_made in [
        Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: Sent::No,
        },
        Outcome::Refused(Refusal::Invalid),
        Outcome::Conflict(Lost::Elsewhere),
        Outcome::Spent {
            pool: Pool::Calls,
            until: At::new(now() + 60),
        },
    ] {
        let r = rig().await;
        obeya_repo(&r, 200, false);
        let session = r.session().await;
        *r.report.shaped.state.fail_file.lock().unwrap() = Some(not_made.clone());
        let press = || r.obeya(&session, "POST", "report", Some(filing("E", "out")));
        let (status, body) = press().await;
        assert_eq!(
            (status, &body["title"]),
            (
                502,
                &json!("The issue could not be filed. Try again in a minute.")
            ),
            "{not_made:?}"
        );
        assert!(r.report.filed().is_empty(), "{not_made:?}");
        let (status, body) = press().await;
        assert_eq!((status, &body["number"]), (200, &json!(1)), "{not_made:?}");
    }
}

#[tokio::test]
async fn with_no_obeya_set_up_a_debug_report_is_refused_and_files_nothing() {
    // A workshop whose settings register no Obeya annex has no row for
    // Obeya's repository and keeps no report site (main.rs). A filing
    // pressed there says so, asks GitHub nothing and files nothing.
    let r = rig_reporting(
        true,
        false,
        settings::Roll::Off,
        settings::Milestones::Industry,
        crate::support::obeya_keys(),
        false,
        true,
    )
    .await;
    obeya_repo(&r, 200, false);
    let session = r.session().await;
    let (status, body) = r
        .obeya(&session, "POST", "report", Some(filing("E", "out")))
        .await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(
        body["title"],
        "Debug reports cannot be filed on this host: no Obeya is set up here."
    );
    assert_eq!(body["title"], workshop::report::NO_OBEYA);
    assert!(r.report.filed().is_empty());
    assert_eq!(r.report.world.sent(), 0, "GitHub was asked");
}

#[tokio::test]
async fn a_long_output_is_filed_with_its_newest_lines() {
    let r = rig().await;
    obeya_repo(&r, 200, false);
    let session = r.session().await;
    let output: String = (0..20_000).map(|i| format!("event {i}\n")).collect();
    let (status, body) = r
        .obeya(&session, "POST", "report", Some(filing("E", &output)))
        .await;
    assert_eq!(status, 200, "{body}");
    let filed = r.report.filed();
    let sent = filed[0].2.as_str();
    assert!(sent.chars().count() <= workshop::report::BODY_MAX);
    assert!(sent.contains("<details>"));
    assert!(sent.contains("event 19999\n```"));
    assert!(!sent.contains("\nevent 0\n"));
}

/// The same doors give a body that stops coming its time, ten seconds for a
/// press and thirty for a report and a sign-in, and say to send it again. The
/// connection is closed.
#[tokio::test]
async fn the_obeya_post_doors_give_a_body_its_time() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let r = rig().await;
    let session = r.session().await;
    tokio::time::pause();
    let doors = [
        "queue",
        "releases/apply",
        "releases/move",
        "releases/prepare",
        "releases/release",
        "ticket/431/act",
        "ticket/431/text",
        "ticket/431/change",
        "ticket/431/withdraw",
        "ticket/431/comment",
        "file",
        "report",
    ];
    let doors = doors.map(|rest| format!("/annex/obeya/f/{FACTORY}/{rest}"));
    for path in doors.into_iter().chain(["/annex/obeya/take".to_owned()]) {
        let slow = path.ends_with("/report") || path.ends_with("/take");
        let mut c = r.doors.port_line().await;
        let head = format!(
            "POST {path} HTTP/1.1\r\nhost: {LANDING}\r\nx-industry-annex: obeya\r\n\
             x-industry-annex-key: {OBEYA_KEY}\r\nx-industry-session: {session}\r\n\
             content-length: 100\r\n\r\n{{\"a\":"
        );
        let began = tokio::time::Instant::now();
        c.write_all(head.as_bytes()).await.unwrap();
        let mut got = Vec::new();
        c.read_to_end(&mut got).await.unwrap();
        let said = String::from_utf8_lossy(&got);
        assert!(said.starts_with("HTTP/1.1 400 "), "{path}: {said}");
        assert!(
            said.contains("did not arrive whole in time"),
            "{path}: {said}"
        );
        let head = said.to_lowercase();
        assert!(head.contains("\r\nconnection: close\r\n"), "{path}: {said}");
        let took = began.elapsed().as_secs();
        let time = if slow { 30..40 } else { 10..20 };
        assert!(time.contains(&took), "{path}: {took} s");
    }
    assert!(posted(&r).is_empty() && r.report.filed().is_empty());
}

/// Obeya's POST doors read their bodies through the size gate of
/// `web.rs`, in the handlers behind `obeya_factory`: the route table
/// names the dispatcher as their owner, so no text it reads reaches the
/// answer, and the doors are proven here instead, in the running App
/// (#2197). The cap is read
/// from its owner, `BODY_MAX`, not copied, and each body is padded to
/// exactly its byte count: the cap passes, the cap and one is refused.
/// The report door reads through the gate of its output, whose cap the
/// two consts that own it rebuild, and `POST /annex/obeya/take` through the
/// plain gate before its seat trades the code.
#[tokio::test]
async fn the_obeya_post_doors_answer_413_over_the_body_cap() {
    let r = rig().await;
    let session = r.session().await;
    let doors: [(&str, Value); 11] = [
        ("queue", json!({})),
        ("releases/apply", json!({})),
        ("releases/move", json!({})),
        ("releases/prepare", json!({})),
        ("releases/release", json!({})),
        ("ticket/431/act", json!({})),
        ("ticket/431/text", json!({})),
        ("ticket/431/change", json!({})),
        ("ticket/431/withdraw", json!({})),
        ("ticket/431/comment", json!({})),
        ("file", json!({})),
    ];
    for (rest, base) in doors {
        let (status, v) = r
            .obeya(
                &session,
                "POST",
                rest,
                Some(padded(base.clone(), BODY_MAX + 1)),
            )
            .await;
        assert_eq!(status, 413, "POST {rest}: {v}");
        assert_eq!(v["title"], "the request is too big", "POST {rest}");
        let (status, v) = r
            .obeya(&session, "POST", rest, Some(padded(base, BODY_MAX)))
            .await;
        assert_ne!(status, 413, "POST {rest}: the cap itself passes: {v}");
    }
    // The report door reads through the bigger gate of its output, so a
    // BODY_MAX body is read there and only the gate's own cap and one is
    // refused. `REPORT_REQUEST_MAX` is private; the consts that own it
    // rebuild it.
    let gate = workshop::report::OUTPUT_MAX * 2 + (64 << 10);
    let filing = || {
        json!({"title": "The answer was taken as a reply", "expected": "E",
               "instead": "", "body": ""})
    };
    let (status, v) = r
        .obeya(&session, "POST", "report", Some(padded(filing(), BODY_MAX)))
        .await;
    assert_ne!(status, 413, "the report door reads a BODY_MAX body: {v}");
    let (status, v) = r
        .obeya(&session, "POST", "report", Some(padded(filing(), gate)))
        .await;
    assert_ne!(status, 413, "the report gate: the cap itself passes: {v}");
    let (status, v) = r
        .obeya(&session, "POST", "report", Some(padded(filing(), gate + 1)))
        .await;
    assert_eq!(status, 413, "the report gate: {v}");
    assert_eq!(v["title"], "the request is too big", "the report gate");
    // The frame code's door, asked with the key alone.
    let (status, v) = r
        .send(
            "POST",
            "/annex/obeya/take",
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
            ],
            Some(padded(json!({}), BODY_MAX + 1)),
        )
        .await;
    assert_eq!(status, 413, "POST /annex/obeya/take: {v}");
    assert_eq!(
        v["title"], "the request is too big",
        "POST /annex/obeya/take"
    );
    let (status, v) = r
        .send(
            "POST",
            "/annex/obeya/take",
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
            ],
            Some(padded(json!({}), BODY_MAX)),
        )
        .await;
    assert_ne!(
        status, 413,
        "POST /annex/obeya/take: the cap itself passes: {v}"
    );
}

/// Each route Obeya calls on a factory, as (method, the path under
/// `/annex/obeya/f/<factory>/`), with a body that reads.
const FACTORY_ROUTES: [(&str, &str); 24] = [
    ("GET", "events"),
    ("GET", "tickets"),
    ("GET", "queue"),
    ("POST", "queue"),
    ("GET", "activity?issue=431"),
    ("GET", "releases"),
    ("POST", "releases/plan"),
    ("POST", "releases/apply"),
    ("POST", "releases/move"),
    ("POST", "releases/prepare"),
    ("POST", "releases/release"),
    ("GET", "ticket/431"),
    ("GET", "ticket/406/session"),
    ("GET", "ticket/431/debug"),
    ("GET", "ticket/431/entry/1"),
    ("POST", "ticket/431/act"),
    ("POST", "ticket/431/text"),
    ("POST", "ticket/431/change"),
    ("POST", "ticket/431/withdraw"),
    ("POST", "ticket/431/comment"),
    ("POST", "file"),
    ("GET", "report"),
    ("POST", "report"),
    ("GET", "skills"),
];

/// The four sentences tehas-obeya matches in an answer's "error"
/// (`workshop_sync::obeya::says`), on every route and status where it reads
/// them: its industry adapter compares them as they are.
/// A problem's title and the kind its type names, the word after the
/// type's last colon (#2093): what Obeya reads of a refusal.
#[track_caller]
fn said(body: &Value) -> (&str, &str) {
    let title = body["title"].as_str().unwrap_or_default();
    let kind = body["type"]
        .as_str()
        .and_then(|t| t.rsplit(':').next())
        .unwrap_or_default();
    (title, kind)
}

#[tokio::test]
async fn obeya_s_sentences_are_sent_where_it_matches_them() {
    use workshop_sync::obeya::{KEY_REFUSED, NO_RELEASES, NOT_A_READER, NOT_ON};
    let r = rig().await;
    let session = r.session().await;
    let mut every: Vec<(&str, String)> = vec![
        ("POST", "/annex/obeya/take".to_owned()),
        ("GET", "/annex/obeya/who".to_owned()),
        ("POST", "/annex/obeya/signout".to_owned()),
    ];
    every.extend(
        FACTORY_ROUTES
            .iter()
            .map(|(m, rest)| (*m, format!("/annex/obeya/f/{FACTORY}/{rest}"))),
    );
    // Obeya's key missing, or another, with the person's session or not.
    for (method, path) in &every {
        for headers in [
            vec![],
            vec![("x-industry-session", session.as_str())],
            vec![
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", "not-obeya-s-key"),
                ("x-industry-session", session.as_str()),
            ],
        ] {
            let (status, body) = r.send(method, path, &headers, Some(json!({}))).await;
            assert_eq!(
                (status, &body["title"], said(&body)),
                (401, &json!(KEY_REFUSED), (KEY_REFUSED, "key-refused")),
                "{method} {path}"
            );
        }
    }
    let person = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
        ("x-industry-session", session.as_str()),
    ];
    // A factory Obeya is not on for.
    for (method, rest) in FACTORY_ROUTES {
        let path = format!("/annex/obeya/f/{OFF}/{rest}");
        let (status, body) = r.send(method, &path, &person, Some(json!({}))).await;
        assert_eq!(
            (status, &body["title"], said(&body)),
            (404, &json!(NOT_ON), (NOT_ON, "not-on")),
            "{method} {path}"
        );
    }
    let path = format!("/annex/obeya/who?factory={OFF}");
    let (status, body) = r.send("GET", &path, &person, None).await;
    assert_eq!(
        (status, &body["title"], said(&body)),
        (404, &json!(NOT_ON), (NOT_ON, "not-on")),
        "{path}"
    );
    let (status, body) = r
        .send(
            "GET",
            &format!("/annex/obeya/f/{OFF}/skills"),
            &person,
            None,
        )
        .await;
    samples::check("skills.missing.json", answer(status, body));
    // A person whose account cannot read the factory's repository.
    r.tracker.person.hide(true);
    for (method, rest) in FACTORY_ROUTES {
        let (status, body) = r.obeya(&session, method, rest, Some(json!({}))).await;
        assert_eq!(
            (status, &body["title"], said(&body)),
            (403, &json!(NOT_A_READER), (NOT_A_READER, "not-a-reader")),
            "{method} {rest}"
        );
    }
    // A factory whose milestones industry does not keep.
    for mode in [settings::Milestones::None, settings::Milestones::Hand] {
        let r = rig_kept(true, false, settings::Roll::Off, mode).await;
        let session = r.session().await;
        let (status, body) = r.obeya(&session, "GET", "releases", None).await;
        assert_eq!(
            (status, &body["title"], said(&body)),
            (404, &json!(NO_RELEASES), (NO_RELEASES, "no-releases")),
            "{mode:?}"
        );
        // The words themselves, as Obeya matches them: the constant alone
        // would follow a change to them.
        assert_eq!(body["title"], "This factory plans no releases.", "{mode:?}");
        assert_eq!(body["title"], "This factory plans no releases.", "{mode:?}");
        if mode == settings::Milestones::None {
            samples::check("releases.unplanned.json", answer(status, body));
        }
    }
}

// Obeya's D33: a field industry 2.0 always sends is one Obeya requires.
// An answer without it does not read, and a field there with another type
// makes the whole answer unreadable. These hold each such field on the
// live routes, whatever the samples say: a sample written again after a
// field is dropped would still match its route.

/// Field `key` of `v`, which must be there. Indexing a `Value` gives null
/// for a field left out, so `v[key].is_null()` cannot tell "none" from
/// "not sent", and Obeya reads only the first.
#[track_caller]
fn sent<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key)
        .unwrap_or_else(|| panic!("\"{key}\" is not sent: {v}"))
}

#[track_caller]
fn sent_text<'a>(v: &'a Value, key: &str) -> &'a str {
    sent(v, key)
        .as_str()
        .unwrap_or_else(|| panic!("\"{key}\" is not text: {v}"))
}

#[track_caller]
fn sent_flag(v: &Value, key: &str) -> bool {
    sent(v, key)
        .as_bool()
        .unwrap_or_else(|| panic!("\"{key}\" is not true or false: {v}"))
}

#[track_caller]
fn sent_count(v: &Value, key: &str) -> u64 {
    sent(v, key)
        .as_u64()
        .unwrap_or_else(|| panic!("\"{key}\" is not a count: {v}"))
}

/// Field `key` of `v`: sent, and null or text.
#[track_caller]
fn sent_text_or_null<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    match sent(v, key) {
        Value::Null => None,
        Value::String(s) => Some(s),
        _ => panic!("\"{key}\" is neither text nor null: {v}"),
    }
}

/// Field `key` of `v`: sent, and null or an object.
#[track_caller]
fn sent_object_or_null<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match sent(v, key) {
        Value::Null => None,
        o @ Value::Object(_) => Some(o),
        _ => panic!("\"{key}\" is neither an object nor null: {v}"),
    }
}

/// A ticket row as Obeya requires it: `pulls`, a list of numbers, and
/// `preview`, null or `{url: text or null, state: text}`. Gives the row's
/// pulls and whether it has a preview.
#[track_caller]
fn d33_row(row: &Value) -> (Vec<u64>, bool) {
    let pulls = sent(row, "pulls")
        .as_array()
        .unwrap_or_else(|| panic!("\"pulls\" is not a list: {row}"))
        .iter()
        .map(|n| {
            n.as_u64()
                .unwrap_or_else(|| panic!("a pull is not a number: {row}"))
        })
        .collect();
    let preview = sent_object_or_null(row, "preview");
    if let Some(p) = preview {
        sent_text_or_null(p, "url");
        sent_text(p, "state");
    }
    (pulls, preview.is_some())
}

/// Every row of a tickets answer, as [`d33_row`] holds it.
#[track_caller]
fn d33_rows(body: &Value) -> Vec<(u64, Vec<u64>, bool)> {
    let rows = sent(body, "tickets")
        .as_array()
        .unwrap_or_else(|| panic!("\"tickets\" is not a list: {body}"));
    rows.iter()
        .map(|row| {
            let (pulls, preview) = d33_row(row);
            (sent_count(row, "issue"), pulls, preview)
        })
        .collect()
}

/// A ticket view's `pending` as Obeya requires it: null, or `{kind: text,
/// choice: text or null, by: text, at: a number, stale: true or false}`.
#[track_caller]
fn d33_pending(view: &Value) -> Option<&Value> {
    let p = sent_object_or_null(view, "pending")?;
    sent_text(p, "kind");
    sent_text_or_null(p, "choice");
    sent_text(p, "by");
    assert!(sent(p, "at").is_i64(), "\"at\" is not a number: {view}");
    sent_flag(p, "stale");
    Some(p)
}

/// The roll of both release offers of a board, as Obeya requires it: null,
/// or `{mode, state, at: text or null, why: text or null, auto}` with the
/// words it knows.
fn d33_rolls(board: &Value) -> Vec<Option<&Value>> {
    let offers = sent(board, "release");
    ["minor", "patch"]
        .iter()
        .map(|kind| {
            let roll = sent_object_or_null(sent(offers, kind), "roll")?;
            let mode = sent_text(roll, "mode");
            assert!(["off", "prepare"].contains(&mode), "{kind}: {roll}");
            let state = sent_text(roll, "state");
            assert!(
                ["off", "waiting", "due", "prepared"].contains(&state),
                "{kind}: {roll}"
            );
            sent_text_or_null(roll, "at");
            sent_text_or_null(roll, "why");
            sent_flag(roll, "auto");
            Some(roll)
        })
        .collect()
}

#[tokio::test]
async fn d33_every_ticket_row_carries_its_pulls_and_preview() {
    let r = rig().await;
    let session = r.session().await;
    // A view reads the factory's status, so the list has a preview to carry.
    let (status, _) = r.obeya(&session, "GET", "ticket/433", None).await;
    assert_eq!(status, 200);
    let (status, body) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 200, "{body}");
    let rows = d33_rows(&body);
    assert!(rows.contains(&(433, vec![512], true)), "{body}");
    assert!(rows.contains(&(431, vec![], false)), "{body}");
    // A sync that left tickets out still sends both on each row it has.
    let r = rig_left_out().await;
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 200, "{body}");
    assert!(d33_rows(&body).contains(&(433, vec![512], false)), "{body}");
}

#[tokio::test]
async fn d33_every_ticket_view_carries_its_pending_press() {
    let r = rig().await;
    let session = r.session().await;
    for n in [431, 406, 433] {
        let (status, v) = r.obeya(&session, "GET", &format!("ticket/{n}"), None).await;
        assert_eq!(status, 200, "{v}");
        assert_eq!(d33_pending(&v), None, "#{n}");
    }
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/432/act",
            Some(json!({"kind": "start"})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    let p = d33_pending(&v).unwrap_or_else(|| panic!("no press waits: {v}"));
    assert_eq!((&p["kind"], &p["choice"]), (&json!("start"), &Value::Null));

    let r = rig().await;
    r.plan_434();
    let session = r.session().await;
    let press = json!({"issue": 434, "choice": "option:1", "by": "jules"});
    let (status, v) = r
        .obeya(&session, "POST", "ticket/434/act", Some(press))
        .await;
    assert_eq!(status, 200, "{v}");
    let p = d33_pending(&v).unwrap_or_else(|| panic!("no press waits: {v}"));
    assert_eq!(p["choice"], "option:1");
    let (status, v) = r.obeya(&session, "GET", "ticket/434", None).await;
    assert_eq!(status, 200, "{v}");
    assert!(d33_pending(&v).is_some(), "{v}");
}

#[tokio::test]
async fn d33_every_release_offer_carries_its_roll() {
    let r = rig().await;
    let session = r.session().await;
    let (status, board) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(status, 200, "{board}");
    for roll in d33_rolls(&board) {
        let roll = roll.unwrap_or_else(|| panic!("no roll: {board}"));
        assert_eq!(roll["mode"], "off", "{board}");
    }
    let r = rig_rolling(true, true, settings::Roll::Prepare).await;
    r.app.milestones_read(FACTORY, Ok(offered()));
    let session = r.session().await;
    let (status, board) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(status, 200, "{board}");
    for roll in d33_rolls(&board) {
        let roll = roll.unwrap_or_else(|| panic!("no roll: {board}"));
        assert_eq!(roll["mode"], "prepare", "{board}");
    }
}

#[tokio::test]
async fn d33_a_console_piece_carries_its_size() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r.obeya(&session, "GET", "ticket/406/session", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        sent_count(&body, "size"),
        sent_count(&body, "next"),
        "{body}"
    );
}

#[tokio::test]
async fn d33_a_close_an_apply_and_a_move_say_what_they_did() {
    let r = rig().await;
    let session = r.session().await;
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "ticket/433/act",
            Some(json!({"kind": "close", "reason": "not_planned",
                        "note": "The vendor's export covers it."})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert!(!sent_text(&v, "said").is_empty(), "{v}");
    d33_pending(&v);

    let r = rig().await;
    let session = r.session().await;
    let (status, plan) = r
        .obeya(&session, "POST", "releases/plan", Some(json!({})))
        .await;
    assert_eq!(status, 200, "{plan}");
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "releases/apply",
            Some(json!({"basis": plan["plan"]["basis"]})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert!(sent_flag(&v, "ok"), "{v}");
    assert!(!sent_text(&v, "said").is_empty(), "{v}");
    assert_eq!(sent_count(&v, "moved"), 1, "{v}");
    let (status, v) = r
        .obeya(
            &session,
            "POST",
            "releases/move",
            Some(json!({"pin": {"issue": 431}, "to": "next", "at": 0})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert!(sent_flag(&v, "ok"), "{v}");
    assert!(!sent_text(&v, "said").is_empty(), "{v}");
}

/// The next server-sent event on an open stream, whatever its name, as the
/// stream wrote it, with the blank line after. A keep-alive comment is no
/// event and is passed over.
async fn next_block(body: &mut Incoming, buf: &mut String) -> String {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            while let Some(at) = buf.find("\n\n") {
                let block: String = buf.drain(..at + 2).collect();
                if !block.starts_with(':') {
                    return block;
                }
            }
            let frame = body.frame().await.expect("the stream ended").unwrap();
            if let Ok(d) = frame.into_data() {
                buf.push_str(&String::from_utf8_lossy(&d));
            }
        }
    })
    .await
    .expect("no event")
}

/// An envelope as industry's loop writes it in its status view.
fn envelope(source: &str, event: &str, key: &str, at: &str, data: Value) -> Value {
    json!({"api": 1, "source": source, "when": "after", "key": key, "at": at,
           "event": event, "data": data})
}

/// A status view holding `events`, as the gate passes it to the workshop.
fn status_with(events: &[Value]) -> wire::View {
    serde_json::from_value(json!({
        "api": 2, "at": 0, "pools": [], "liveness": [], "alerts": [],
        "features": [], "lines": [], "disk": null, "skill_repos": [],
        "events": events,
    }))
    .unwrap()
}

const STARTED: &str = "2026-11-18T11:20:00Z";
const CYCLE: &str = "431-1";

/// The events of `FACTORY` the loop raised in the sample, oldest first.
fn sample_events() -> Vec<Value> {
    vec![
        envelope(
            FACTORY,
            "cycle.started",
            CYCLE,
            STARTED,
            json!({"cycle": CYCLE, "blueprint": 431, "started": STARTED, "how": "approved"}),
        ),
        envelope(
            FACTORY,
            "cycle.parked",
            CYCLE,
            "2026-11-18T11:41:00Z",
            json!({"cycle": CYCLE, "blueprint": 431, "at": "2026-11-18T11:41:00Z",
                   "end": "failed", "step": "develop", "cap": "step-failed:develop",
                   "failureKind": "verify-failed", "failureCause": "exit-1",
                   "provider": false}),
        ),
        envelope(
            FACTORY,
            "cycle.ended",
            CYCLE,
            "2026-11-18T11:41:00Z",
            json!({"cycle": CYCLE, "blueprint": 431, "started": STARTED,
                   "ended": "2026-11-18T11:41:00Z", "end": "failed", "outcome": "failed",
                   "status": 10, "parked": true}),
        ),
        envelope(
            FACTORY,
            "factory.limit-changed",
            "2026-11-18T11:45:00Z",
            "2026-11-18T11:45:00Z",
            json!({"set": "2026-11-18T11:45:00Z", "state": "ok", "cycles": 2, "plan": true,
                   "until": "2026-11-18T11:55:00Z", "reason": "industry: priority high"}),
        ),
        envelope(
            FACTORY,
            "factory.limit-changed",
            "2026-11-18T11:50:00Z",
            "2026-11-18T11:50:00Z",
            json!({"observed": "2026-11-18T11:50:00Z", "state": "none"}),
        ),
    ]
}

/// The stream relays each event of its factory that a status read brings,
/// once, as `id: <source> <name> <key>`, `event: <name>` and the envelope:
/// `events.envelopes.sse`. What the first read held, and another factory's
/// events, are not sent.
#[tokio::test]
async fn the_stream_relays_the_events_of_its_factory_once() {
    let r = rig().await;
    let session = r.session().await;
    let person = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
        ("x-industry-session", session.as_str()),
    ];
    let resp = r
        .request(
            "GET",
            &format!("/annex/obeya/f/{FACTORY}/events"),
            &person,
            None,
        )
        .await;
    let mut body = resp.into_body();
    let mut buf = String::new();
    let mut sse = sse_block("queue", &next_event(&mut body, &mut buf, "queue").await);

    let before = envelope(
        FACTORY,
        "factory.limit-changed",
        "2026-11-18T11:00:00Z",
        "2026-11-18T11:00:00Z",
        json!({"state": "ok", "cycles": 1, "plan": false}),
    );
    r.app.set_status(status_with(std::slice::from_ref(&before)));
    let mut events = vec![before];
    for (i, e) in sample_events().into_iter().enumerate() {
        if i == 1 {
            events.push(envelope(
                OFF,
                "cycle.started",
                "9-1",
                "2026-11-18T11:30:00Z",
                json!({"cycle": "9-1", "blueprint": 9, "started": "2026-11-18T11:30:00Z",
                       "how": "approved"}),
            ));
        }
        events.push(e);
    }
    r.app.set_status(status_with(&events));
    // Read again with nothing new: nothing is sent twice.
    r.app.set_status(status_with(&events));
    // A hint closes what the reads sent: every block before it is one of
    // theirs, in order.
    r.app.board().paused(FACTORY, "a test".into());
    let mut sent = Vec::new();
    loop {
        let block = next_block(&mut body, &mut buf).await;
        if block.starts_with("event: queue\n") {
            break;
        }
        sent.push(block);
    }
    let expected: Vec<String> = sample_events()
        .iter()
        .map(|e| {
            let name = e["event"].as_str().unwrap();
            format!(
                "id: {FACTORY} {name} {}\nevent: {name}\ndata: {}\n\n",
                e["key"].as_str().unwrap(),
                // As tehas's envelope writes it: its own field order.
                serde_json::to_string(
                    &serde_json::from_value::<wire::events::Envelope>(e.clone()).unwrap()
                )
                .unwrap()
            )
        })
        .collect();
    assert_eq!(
        sent, expected,
        "the factory's new events, each once, and nothing else"
    );
    for block in &sent {
        sse.push_str(block);
    }
    samples::check_text("events.envelopes.sse", &sse);
}

/// tehas's schema of `name`'s payload, as vendored beside its samples
/// (`vendor/tehas/api/event-*.schema.json`).
fn tehas_schema(name: &str) -> Value {
    let file = format!(
        "{}/../../vendor/tehas/api/event-{}.schema.json",
        env!("CARGO_MANIFEST_DIR"),
        name.replace('.', "-")
    );
    serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap()
}

/// The schema of an event a page raises, as tehas ships it
/// (`vendor/tehas/api/event-page.schema.json`): it refs
/// `event.schema.json` for the envelope's fields and their required list,
/// and its own `properties` narrow `when` to `after`.
fn tehas_page_schema() -> Value {
    let dir = format!("{}/../../vendor/tehas/api", env!("CARGO_MANIFEST_DIR"));
    let read = |name: &str| -> Value {
        let text = std::fs::read_to_string(format!("{dir}/{name}")).unwrap();
        serde_json::from_str(&text).unwrap()
    };
    let page = read("event-page.schema.json");
    let mut schema = read(page["$ref"].as_str().unwrap());
    for (field, rule) in page["properties"].as_object().unwrap() {
        schema["properties"][field] = rule.clone();
    }
    schema
}

/// Whether `v` is the object `schema` draws: every field it requires is
/// there, none it does not name is (tehas's objects are closed), and a
/// field it fixes with `const` holds that value when it is there.
/// Structural only: types and patterns are not validated here, as the
/// wire's events tests say.
fn fits(v: &Value, schema: &Value) -> Result<(), String> {
    let o = v.as_object().ok_or("no object")?;
    let props = schema["properties"].as_object().ok_or("no properties")?;
    for r in schema["required"].as_array().into_iter().flatten() {
        let r = r.as_str().unwrap();
        if !o.contains_key(r) {
            return Err(format!("{r} is missing"));
        }
    }
    if schema["additionalProperties"].as_bool() == Some(false)
        && let Some(k) = o.keys().find(|k| !props.contains_key(k.as_str()))
    {
        return Err(format!("{k} is not in the schema"));
    }
    for (k, rule) in props {
        if let (Some(c), Some(v)) = (rule.get("const"), o.get(k))
            && v != c
        {
            return Err(format!("{k} is not {c}"));
        }
    }
    Ok(())
}

/// A whole-second UTC time, as the spec's schemas pattern every time.
fn is_time(v: &Value) -> bool {
    v.as_str().is_some_and(|t| {
        t.len() == 20
            && chrono::DateTime::parse_from_rfc3339(t).is_ok_and(|d| {
                d.with_timezone(&chrono::Utc)
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
                    == t
            })
    })
}

/// The two sample envelopes of tehas's events spec (tehas
/// `docs/specs/2026-11-22-events.md`, "The envelope", at 2c892c20). The
/// second has a `source`, which tehas leaves out.
const SPEC_SAMPLES: [&str; 2] = [
    r#"{"api": 1, "event": "cycle.ended", "when": "after", "key": "12-3",
 "at": "2026-11-22T13:20:00Z",
 "data": {"cycle": "12-3", "blueprint": 12, "started": "2026-11-22T11:20:00Z",
          "ended": "2026-11-22T13:20:00Z", "end": "failed", "outcome": "failed",
          "status": 10, "parked": true, "change": 9}}"#,
    r#"{"api": 1, "source": "tehas-tehas", "event": "cycle.started", "when": "after",
 "key": "12-4", "at": "2026-11-22T13:25:00Z",
 "data": {"cycle": "12-4", "blueprint": 12, "started": "2026-11-22T13:25:00Z",
          "how": "approved", "by": "alice"}}"#,
];

/// What is wrong with the envelope `e`, or nothing. Its fields are held to
/// `page`. `fits` reads no patterns, so its key and `at` are checked here.
fn envelope_fits(e: &Value, page: &Value) -> Result<(), String> {
    fits(e, page)?;
    let key_ok = e["key"].as_str().is_some_and(|k| {
        (1..=200).contains(&k.chars().count()) && !k.chars().any(char::is_whitespace)
    });
    if !key_ok {
        return Err(format!("key {} is not a key", e["key"]));
    }
    if !is_time(&e["at"]) {
        return Err(format!("at {} is not a whole-second UTC time", e["at"]));
    }
    Ok(())
}

/// Each envelope the stream sends is an event a page raises of tehas's
/// schema: the envelope fits the vendored `api/event-page.schema.json` and
/// its payload the vendored schema of its name. `fits` reads no patterns, so
/// the envelope's key and `at`, and the payload's `started`, `ended`, `at`,
/// `until` and `set`, are checked by hand here: a stream that writes
/// `at: "yesterday"` must not pass. The spec's own samples pass the same
/// checks of the envelope and the same schema check of their payload, so a
/// check of those that takes too little fails here.
#[test]
fn the_stream_s_envelopes_have_the_shape_of_tehas_s_events_spec() {
    let page = tehas_page_schema();
    for text in SPEC_SAMPLES {
        let e: Value = serde_json::from_str(text).unwrap();
        envelope_fits(&e, &page).unwrap_or_else(|why| panic!("the spec's sample: {why}"));
        let name = e["event"].as_str().unwrap();
        fits(&e["data"], &tehas_schema(name))
            .unwrap_or_else(|why| panic!("the spec's sample of {name}: {why}"));
    }

    let sse = std::fs::read_to_string(format!("{}/events.envelopes.sse", samples::DIR)).unwrap();
    let mut names = Vec::new();
    for block in sse.split("\n\n").filter(|b| !b.is_empty()) {
        let line = |p: &str| {
            block
                .lines()
                .find_map(|l| l.strip_prefix(p).map(str::to_owned))
        };
        let event = line("event: ").unwrap();
        if event == "queue" {
            continue;
        }
        let e: Value = serde_json::from_str(&line("data: ").unwrap()).unwrap();
        envelope_fits(&e, &page).unwrap_or_else(|why| panic!("{block}: {why}"));
        assert_eq!(e["source"], FACTORY, "every envelope names its factory");
        assert_eq!(e["event"], event.as_str(), "the SSE name is the event's");
        assert_eq!(
            line("id: ").unwrap(),
            format!("{} {} {}", FACTORY, event, e["key"].as_str().unwrap())
        );
        fits(&e["data"], &tehas_schema(&event)).unwrap_or_else(|why| panic!("{event}: {why}"));
        if event == "factory.limit-changed" {
            assert!(is_time(&e["key"]), "tehas keys a limit's change on a time");
        }
        let data = e["data"].as_object().unwrap();
        for t in ["started", "ended", "at", "until", "set"] {
            if let Some(v) = data.get(t) {
                assert!(is_time(v), "{event}: {t} {v}");
            }
        }
        names.push(event);
    }
    assert_eq!(
        names,
        [
            "cycle.started",
            "cycle.parked",
            "cycle.ended",
            "factory.limit-changed",
            "factory.limit-changed"
        ]
    );
}

/// The whole milestones flow in process over tehas's World (ruling 9 of I4
/// slice 19): the pass reads the releases, Prepare opens the bump as the
/// person, the gate refuses it while its checks run, Release merges it as
/// the person once they pass, and the next pass tags the merge commit.
#[tokio::test]
async fn the_milestones_flow_runs_on_the_world_read_bump_refusal_merge_tag() {
    let r = rig_of(true, true).await;
    release_github(&r);
    let session = r.session().await;
    r.pass(1000).await;
    let (_, body) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(
        body["release"]["minor"]["prepare"],
        json!({"can": true, "why": null}),
        "{body}"
    );
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/prepare",
            Some(json!({"kind": "minor"})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(r.proposed(), ["jules"]);
    let head = r.bump_head();
    r.tracker.world.clone().check(
        &head,
        tehas_ports::Check::new("ci".to_owned(), tehas_ports::CheckStatus::Running),
    );
    r.pass(1100).await;
    let (_, body) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(
        body["release"]["minor"]["release"],
        json!({"can": false, "why": "The checks of the version bump have not passed yet."}),
        "{body}"
    );
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/release",
            Some(json!({"kind": "minor"})),
        )
        .await;
    assert_eq!(
        (status, &body["title"]),
        (
            409,
            &json!("The checks of the version bump have not passed yet.")
        )
    );
    assert!(r.merges().is_empty());
    r.tracker.world.clone().check(
        &head,
        tehas_ports::Check::new(
            "ci".to_owned(),
            tehas_ports::CheckStatus::Done(tehas_ports::Conclusion::Passed),
        ),
    );
    r.pass(1200).await;
    let (_, body) = r.obeya(&session, "GET", "releases", None).await;
    assert_eq!(body["release"]["minor"]["release"]["can"], true, "{body}");
    let (status, body) = r
        .obeya(
            &session,
            "POST",
            "releases/release",
            Some(json!({"kind": "minor"})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(r.merges().len(), 1);
    r.pass(1300).await;
    let kept = r.store.releases(FACTORY).unwrap();
    assert_eq!(kept.pending, None);
    let done = kept.done.last().unwrap();
    assert_eq!(
        (done.version.as_str(), done.pressed_by.as_str()),
        ("0.11.0", "jules")
    );
    let tagged: Vec<String> = r
        .tracker
        .world
        .wrote()
        .into_iter()
        .filter_map(|w| match w.what {
            Write::Tag { name, at } => Some(format!("{} {}", name.as_str(), at.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(tagged, [format!("v0.11.0 {}", done.sha)]);
}

/// GitHub no longer taking the person's sign-in on a release press or a
/// filed ticket's release is read from the outcome: 401 `sign in first`,
/// and every session of the login ends.
#[tokio::test]
async fn a_signed_out_release_press_or_filing_ends_the_sessions() {
    for what in ["prepare", "release", "file"] {
        let r = rig_of(true, true).await;
        release_github(&r);
        let session = r.session().await;
        let (status, body) = match what {
            "prepare" => {
                *r.bumps.refuse_propose.lock().unwrap() = Some(Outcome::SignedOut);
                r.obeya(
                    &session,
                    "POST",
                    "releases/prepare",
                    Some(json!({"kind": "minor"})),
                )
                .await
            }
            "release" => {
                let (status, _) = r
                    .obeya(
                        &session,
                        "POST",
                        "releases/prepare",
                        Some(json!({"kind": "minor"})),
                    )
                    .await;
                assert_eq!(status, 200);
                *r.bumps.refuse_merge.lock().unwrap() = Some(Outcome::SignedOut);
                r.obeya(
                    &session,
                    "POST",
                    "releases/release",
                    Some(json!({"kind": "minor"})),
                )
                .await
            }
            _ => {
                *r.tracker.refuse.lock().unwrap() = Some(Outcome::SignedOut);
                r.obeya(
                    &session,
                    "POST",
                    "file",
                    Some(json!({"draft": "s1", "kind": "idea", "title": "T", "body": "B"})),
                )
                .await
            }
        };
        // A filing is refused at its first write, the person acts', which
        // says so in their words; a release press says Obeya's.
        let says = if what == "file" {
            "GitHub does not accept your sign-in. Sign in again."
        } else {
            "sign in first"
        };
        assert_eq!((status, &body["title"]), (401, &json!(says)), "{what}");
        let (status, _) = r.obeya(&session, "GET", "tickets", None).await;
        assert_eq!(status, 401, "{what}: the sessions ended");
    }
}
/// Longer than any press of a test takes.
const LONG: std::time::Duration = std::time::Duration::from_secs(20);

/// Sends `body` to `path` on `stream` and cuts the connection while
/// the press writes to the code host, then lets that write go on. Ends when
/// the press has woken the pass, which a press that is dropped with its
/// connection never does (#3244).
async fn cut_off(
    r: &Rig,
    stream: impl AsyncWrite + Unpin,
    path: &str,
    headers: &[(&str, &str)],
    body: Value,
) {
    let woken = r.app.milestones_wanted(FACTORY).unwrap();
    // The wake of a press before this one is not this one's.
    let _ = tokio::time::timeout(std::time::Duration::ZERO, woken.notified()).await;
    let (began, writing) = tokio::sync::oneshot::channel();
    let (go, wait) = std::sync::mpsc::channel();
    *r.bumps.hold.lock().unwrap() = Some((began, wait));
    hang_up(stream, path, headers, body, writing).await;
    go.send(()).unwrap();
    tokio::time::timeout(LONG, woken.notified())
        .await
        .expect("the press ends and wakes the pass");
}

/// Sends `body` to `path` on `stream` and closes the connection once
/// `writing` says that the press writes to the code host.
async fn hang_up(
    mut stream: impl AsyncWrite + Unpin,
    path: &str,
    headers: &[(&str, &str)],
    body: Value,
    writing: tokio::sync::oneshot::Receiver<()>,
) {
    use tokio::io::AsyncWriteExt;
    let body = body.to_string();
    let mut ask = format!(
        "POST {path} HTTP/1.1\r\nhost: {LANDING}\r\ncontent-length: {}\r\n",
        body.len()
    );
    for (k, v) in headers {
        ask.push_str(&format!("{k}: {v}\r\n"));
    }
    stream
        .write_all(format!("{ask}\r\n{body}").as_bytes())
        .await
        .unwrap();
    tokio::time::timeout(LONG, writing)
        .await
        .expect("the press reaches the code host in time")
        .expect("the press reaches the code host");
    drop(stream);
    // The server has the time to see that the connection is gone: without
    // it the press would end as one never cut off, and the test pass.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
}

/// Obeya's name and key with `session`, for a route under its door.
fn as_obeya(session: &str) -> [(&str, &str); 3] {
    [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
        ("x-industry-session", session),
    ]
}

/// The one bump is recorded, and a press of the other kind is refused for
/// it.
async fn one_bump_in_hand(r: &Rig, session: &str) {
    assert_eq!(r.proposed(), ["jules"]);
    assert_eq!(r.app_pending().map(|p| p.pull), Some(FIRST_BUMP));
    let (status, body) = r
        .obeya(
            session,
            "POST",
            "releases/prepare",
            Some(json!({"kind": "patch"})),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(r.proposed(), ["jules"], "no second bump");
}

#[tokio::test]
async fn a_prepare_cut_off_while_its_bump_opens_records_it() {
    let r = rig_of(true, true).await;
    release_github(&r);
    let session = r.session().await;
    let path = format!("/annex/obeya/f/{FACTORY}/releases/prepare");
    let stream = r.doors.port_line().await;
    let minor = json!({"kind": "minor"});
    cut_off(&r, stream, &path, &as_obeya(&session), minor).await;
    one_bump_in_hand(&r, &session).await;
}

#[tokio::test]
async fn a_milestones_press_cut_off_while_its_bump_opens_records_it() {
    let r = rig_of(true, true).await;
    release_github(&r);
    let session = r.session().await;
    let path = format!("/v1/f/{FACTORY}/milestones");
    let stream = r.doors.socket_line().await;
    let body = json!({"action": "release", "version": "0.11.0"});
    cut_off(&r, stream, &path, &[(PERSON, &r.mine)], body).await;
    one_bump_in_hand(&r, &session).await;
}

#[tokio::test]
async fn a_release_cut_off_while_it_merges_wakes_the_pass() {
    let r = rig_of(true, true).await;
    release_github(&r);
    let session = r.session().await;
    let minor = json!({"kind": "minor"});
    let (status, body) = r
        .obeya(&session, "POST", "releases/prepare", Some(minor.clone()))
        .await;
    assert_eq!(status, 200, "{body}");
    read_prepared(&r, "clean");
    let path = format!("/annex/obeya/f/{FACTORY}/releases/release");
    let stream = r.doors.port_line().await;
    cut_off(&r, stream, &path, &as_obeya(&session), minor).await;
    assert_eq!(r.merges().len(), 1);
}

/// A press names the version its page showed: another than the one that is
/// next prepares and releases nothing, and the person is told which it is.
#[tokio::test]
async fn a_press_releases_only_the_version_its_page_showed() {
    let r = rig_of(true, true).await;
    release_github(&r);
    let session = r.session().await;
    let press = async |rest: &str, version: Value| {
        let body = json!({"kind": "minor", "version": version});
        let (status, body) = r.obeya(&session, "POST", rest, Some(body)).await;
        (status, body["title"].as_str().unwrap_or("").to_owned())
    };
    let form = "The version has three numbers, as in 2.3.0.";
    for rest in ["releases/prepare", "releases/release"] {
        for bad in ["0.11", "v0.11.0", "0.11.0-rc.1", "", "0.11.0 "] {
            assert_eq!(press(rest, json!(bad)).await, (400, form.into()), "{bad}");
        }
        for bad in [json!(null), json!(11), json!(["0.11.0"])] {
            assert_eq!(press(rest, bad.clone()).await, (400, form.into()), "{bad}");
        }
    }
    let says = "The page showed 0.10.0, but the next release is 0.11.0. Load the page again.";
    let got = press("releases/prepare", json!("0.10.0")).await;
    assert_eq!(got, (409, says.into()));
    assert!(r.proposed().is_empty() && r.app_pending().is_none());
    // The Milestones page's own press.
    let path = format!("/factory/{FACTORY}/milestones");
    let old = json!({"action": "release", "version": "0.10.0"}).to_string();
    let (status, body) = r.page(("POST", LANDING, &path), &r.mine, &old).await;
    assert_eq!((status, &body["title"]), (409, &json!(says)));
    assert!(r.proposed().is_empty() && r.app_pending().is_none());

    assert_eq!(press("releases/prepare", json!("0.11.0")).await.0, 200);
    read_prepared(&r, "clean");
    let says = "The page showed 0.10.0, but 0.11.0 waits to be released. Load the page again.";
    let got = press("releases/release", json!("0.10.0")).await;
    assert_eq!(got, (409, says.into()));
    assert!(r.merges().is_empty());
    assert_eq!(press("releases/release", json!("0.11.0")).await.0, 200);
    assert_eq!(r.merges().len(), 1);
}

/// An older reason to refuse a press comes before the version its page
/// showed, and keeps its own sentence.
#[tokio::test]
async fn an_old_version_that_meets_another_refusal_gets_that_ones_sentence() {
    let r = rig_of(true, true).await;
    release_github(&r);
    let mut v = offered();
    v.next.as_mut().unwrap().open_issues = 3;
    r.app.milestones_read(FACTORY, Ok(v));
    let session = r.session().await;
    for (rest, why) in [
        ("releases/prepare", "3 tickets in 0.11 are still open."),
        ("releases/release", "Prepare the release first."),
    ] {
        let old = json!({"kind": "minor", "version": "0.10.0"});
        let (status, body) = r.obeya(&session, "POST", rest, Some(old)).await;
        assert_eq!((status, &body["title"]), (409, &json!(why)), "{rest}");
    }
    assert!(r.proposed().is_empty() && r.merges().is_empty());
    assert!(r.app_pending().is_none());
}

/// Holds the next write of a person: says that it began, and waits.
fn hold_write(
    r: &Rig,
) -> (
    tokio::sync::oneshot::Receiver<()>,
    std::sync::mpsc::Sender<()>,
) {
    let (began, writing) = tokio::sync::oneshot::channel();
    let (go, wait) = std::sync::mpsc::channel();
    *r.tracker.as_written.lock().unwrap() = Some(Box::new(move || {
        let _ = began.send(());
        let _ = wait.recv();
    }));
    (writing, go)
}

/// Waits until `done` holds, which a press dropped with its connection
/// never brings about.
async fn ends(what: &str, done: impl Fn() -> bool) {
    let all = async {
        while !done() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(LONG, all).await.expect(what);
}

/// A comment with a key whose connection is cut while it is posted is
/// recorded: the same press again answers its address and posts nothing
/// (#3246).
#[tokio::test]
async fn a_comment_cut_off_while_it_is_posted_is_not_posted_twice() {
    let r = rig().await;
    let session = r.session().await;
    let asked = asked_with_key("One word.", "chat-9");
    let path = format!("/annex/obeya/f/{FACTORY}/ticket/432/comment");
    let (writing, go) = hold_write(&r);
    let stream = r.doors.port_line().await;
    hang_up(stream, &path, &as_obeya(&session), asked.clone(), writing).await;
    go.send(()).unwrap();
    ends("the comment's address is recorded", || {
        matches!(
            r.store.claim(FACTORY, 432, JULES, "chat-9", 0, true),
            Ok(workshop_sync::CommentKey::Posted(_))
        )
    })
    .await;
    let (status, body) = r
        .obeya(&session, "POST", "ticket/432/comment", Some(asked))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(r.tracker.writes().len(), 1, "one comment in all");
}

/// A hold cut short after its note, then pressed again from `host` with a
/// connection that is cut while that press finishes it, and stopped at the
/// same place: what is left to finish is kept, so the press after it posts
/// no second note (#3246).
async fn finished_once(on_the_page: bool) {
    let r = rig().await;
    let session = r.session().await;
    r.tracker
        .world
        .clone()
        .ticket(432, |t| t.mark(mark_of(ticket::READY)));
    // A note is looked for among those posted since the press began.
    r.tracker.world.set_now(At::new(now()));
    let hold = json!({"kind": "hold", "reason": "wait"});
    let may = |standing| {
        let world = r.tracker.world.clone();
        world.with_account("jules", AccountKind::Person, standing);
    };
    // Who may comment and not take a label off leaves the press cut short.
    may(Standing::Read);
    let (status, body) = r
        .obeya(&session, "POST", "ticket/432/act", Some(hold.clone()))
        .await;
    assert_eq!(status, 502, "{body}");
    let left = || r.store.cut(FACTORY, 432, JULES).unwrap().is_some();
    assert!(left(), "the first press is cut short");
    let (writing, go) = hold_write(&r);
    if on_the_page {
        let stream = r.doors.socket_line().await;
        let path = format!("/v1/f/{FACTORY}/ticket/432/act");
        hang_up(stream, &path, &[(PERSON, &r.mine)], hold.clone(), writing).await;
    } else {
        let stream = r.doors.port_line().await;
        let path = format!("/annex/obeya/f/{FACTORY}/ticket/432/act");
        hang_up(stream, &path, &as_obeya(&session), hold.clone(), writing).await;
    }
    assert!(!left(), "the second press has taken the cut");
    go.send(()).unwrap();
    ends("what is left to finish is kept", left).await;
    may(Standing::Write);
    let (status, body) = r
        .obeya(&session, "POST", "ticket/432/act", Some(hold))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(r.tracker.writes().len(), 1, "one note in all");
}

#[tokio::test]
async fn a_cut_press_finished_from_obeya_and_cut_off_posts_one_note() {
    finished_once(false).await;
}

#[tokio::test]
async fn a_cut_press_finished_on_the_ticket_page_and_cut_off_posts_one_note() {
    finished_once(true).await;
}

/// The code host refusing the factory's app on a release press is no word on
/// the person's sign-in: 502 with Obeya's sentence, and the same session's
/// next press is done, once.
#[tokio::test]
async fn a_release_press_whose_app_is_refused_leaves_the_person_signed_in() {
    let r = rig_of(true, true).await;
    release_github(&r);
    let session = r.session().await;
    for step in ["releases/prepare", "releases/release"] {
        let press = || r.obeya(&session, "POST", step, Some(json!({"kind": "minor"})));
        let wrote = r.tracker.world.wrote().len();
        *r.bumps.refuse_read.lock().unwrap() = Some(Outcome::SignedOut);
        let (status, body) = press().await;
        assert!(
            r.bumps.refuse_read.lock().unwrap().is_none(),
            "{step} reads"
        );
        let says = "The tracker did not take the press.";
        assert_eq!((status, &body["title"]), (502, &json!(says)), "{step}");
        assert_eq!(r.tracker.world.wrote().len(), wrote, "{step}");
        let (status, body) = press().await;
        assert_eq!(status, 200, "{step}: {body}");
        let wrote = r.tracker.world.wrote().len();
        assert_eq!(press().await.0, 409, "{step}: once");
        assert_eq!(r.tracker.world.wrote().len(), wrote, "{step}: once");
    }
}

/// A bump that stops half made says so. It ends the sign-in where the code
/// host no longer takes it, and never for another reason.
#[tokio::test]
async fn a_bump_that_stops_half_made_ends_a_refused_sign_in_alone() {
    for (o, answers, then) in [
        (Outcome::SignedOut, 401, 401),
        (Outcome::Forbidden, 502, 200),
    ] {
        let r = rig_of(true, true).await;
        release_github(&r);
        let session = r.session().await;
        *r.bumps.refuse_commit.lock().unwrap() = Some(o.clone());
        let minor = Some(json!({"kind": "minor"}));
        let press = r.obeya(&session, "POST", "releases/prepare", minor);
        let (status, body) = press.await;
        assert_eq!(status, answers, "{o:?}: {body}");
        let (status, body) = r.obeya(&session, "GET", "tickets", None).await;
        assert_eq!(status, then, "{o:?}: {body}");
    }
}

/// The app may not read a person's standing, or is refused: every route of a
/// factory says that it is not found out. The same session is answered as soon
/// as the app is.
#[tokio::test]
async fn no_route_takes_the_apps_refusal_for_the_persons() {
    for o in [Outcome::SignedOut, Outcome::Forbidden] {
        let r = rig().await;
        let session = r.session().await;
        r.tracker.person.standing_fails(Some(o.clone()));
        for (method, rest) in FACTORY_ROUTES {
            let body = (method == "POST").then(|| json!({}));
            let (status, body) = r.obeya(&session, method, rest, body).await;
            let title = body["title"].as_str().unwrap_or_default();
            assert_eq!(status, 502, "{o:?} {method} {rest}: {body}");
            assert!(title.contains("read the repository"), "{rest}: {title}");
        }
        r.tracker.person.standing_fails(None);
        let (status, body) = r.obeya(&session, "GET", "tickets", None).await;
        assert_eq!(status, 200, "{o:?}: {body}");
    }
}

/// Each write counts from its own question, not from when the call looked the
/// person up: a sign-in that opened between the two was there, and the refusal
/// ends it with the older ones. One that opened once it was asked stays.
#[tokio::test]
async fn a_refused_write_counts_from_its_own_question() {
    let idea = || json!({"draft": "s1", "kind": "idea", "title": "T", "body": "B"});
    let part = || {
        json!({"draft": "s1", "kind": "idea", "title": "Export", "body": "As CSV.",
            "epic": 405, "subs": []})
    };
    let minor = || json!({"kind": "minor"});
    let writes = [
        (
            "a move",
            "releases/move",
            json!({"pin": {"issue": 432}, "to": "next", "at": 0}),
        ),
        (
            "a comment",
            "ticket/432/comment",
            json!({"text": "It fails on save."}),
        ),
        (
            "a withdrawal",
            "ticket/432/withdraw",
            json!({"reason": "filed twice"}),
        ),
        ("a point", "ticket/432/text", json!({"append": "A point."})),
        ("a filing", "file", idea()),
        ("a part", "file", part()),
        ("a filing's release", "file", idea()),
        ("prepare", "releases/prepare", minor()),
        ("release", "releases/release", minor()),
        ("the report", "report", filing("E", "out")),
    ];
    for (what, rest, body) in writes {
        let released = rest.starts_with("releases/p") || rest == "releases/release";
        let r = match released {
            true => {
                let r = rig_of(true, true).await;
                release_github(&r);
                r
            }
            false => rig().await,
        };
        let session = r.session().await;
        if what == "release" {
            let prepared = r.obeya(&session, "POST", "releases/prepare", Some(minor()));
            assert_eq!(prepared.await.0, 200);
        }
        let opens = r.opens();
        let (tell, told) = std::sync::mpsc::channel();
        let newer = || -> Once {
            let (tell, opens) = (tell.clone(), opens.clone());
            Box::new(move || tell.send(opens()).unwrap())
        };
        let refused = Some(Outcome::SignedOut);
        match what {
            "prepare" => *r.bumps.refuse_propose.lock().unwrap() = refused,
            "release" => *r.bumps.refuse_merge.lock().unwrap() = refused,
            "the report" => *r.report.shaped.state.fail_file.lock().unwrap() = refused,
            // The first ticket is filed, and every later write is refused.
            "a part" | "a filing's release" => {
                let refuse = Arc::clone(&r.tracker.refuse);
                *r.tracker.as_written.lock().unwrap() =
                    Some(Box::new(move || *refuse.lock().unwrap() = refused));
            }
            _ => *r.tracker.refuse.lock().unwrap() = refused,
        }
        *r.tracker.as_refused.lock().unwrap() = Some(newer());
        let meanwhile = || {
            r.app.rights_run_out();
            // After the look up that follows the body, and before the write.
            r.tracker.person.when_asked(newer());
        };
        let path = format!("/annex/obeya/f/{FACTORY}/{rest}");
        let stream = r.doors.port_line().await;
        let (at, headers) = ((LANDING, path.as_str()), as_obeya(&session));
        let body = body.to_string();
        let answer = crate::support::post_late(stream, at, &headers, &body, meanwhile);
        let (status, said) = answer.await;
        assert_eq!(status, 401, "{what}: {said}");
        assert!(!r.lives(&r.mine), "{what}: its own");
        assert!(!r.lives(&told.recv().unwrap()), "{what}: the one between");
        if let Ok(newer) = told.try_recv() {
            assert!(r.lives(&newer), "{what}: the newer");
        } else {
            assert!(released || rest == "report", "{what}: none is newer");
        }
    }
}

/// The same for the question whether a person may file a report, which is
/// asked of the report's own repository after the door's.
#[tokio::test]
async fn a_refused_look_at_the_reports_repository_counts_from_its_question() {
    let r = rig().await;
    let session = r.session().await;
    r.app.rights_run_out();
    let (tell, told) = std::sync::mpsc::channel();
    let opens = || -> Once {
        let (opens, tell) = (r.opens(), tell.clone());
        Box::new(move || tell.send(opens()).unwrap())
    };
    r.tracker.person.when_asked(opens());
    r.report.person.when_asked(opens());
    r.report.person.facts_fail(Some(Outcome::SignedOut));
    assert_eq!(r.obeya(&session, "GET", "report", None).await.0, 401);
    let lives = || r.lives(&told.recv().unwrap());
    assert!(!r.lives(&r.mine), "its own");
    assert!(!lives(), "the one between");
    assert!(lives(), "the newer");
}

/// A sign-in that opens while a press of an older one is asked stays when the
/// press is refused for its token, and every older one of the person ends. The
/// next press of the newer one goes by its own token.
#[tokio::test]
async fn a_press_that_is_refused_ends_the_sign_ins_it_began_among() {
    let mine = |s: &str| json!({"draft": s, "kind": "idea", "title": "T", "body": "B"});
    let bump = || json!({"kind": "minor"});
    for (rest, body) in [
        (
            "releases/move",
            json!({"pin": {"issue": 432}, "to": "next", "at": 0}),
        ),
        ("ticket/432/comment", json!({"text": "It fails on save."})),
        ("file", mine("s1")),
        ("releases/prepare", bump()),
        ("releases/release", bump()),
    ] {
        let released = rest == "releases/prepare" || rest == "releases/release";
        let r = if released {
            let r = rig_of(true, true).await;
            release_github(&r);
            r
        } else {
            rig().await
        };
        let older = r.signed_in("jules", "gho_older").await;
        let session = r.session().await;
        if rest == "releases/release" {
            let prepared = r.obeya(&session, "POST", "releases/prepare", Some(bump()));
            assert_eq!(prepared.await.0, 200);
        }
        let (writing, go) = if released {
            let (began, writing) = tokio::sync::oneshot::channel();
            let (go, wait) = std::sync::mpsc::channel();
            *r.bumps.hold.lock().unwrap() = Some((began, wait));
            (writing, go)
        } else {
            hold_write(&r)
        };
        let signs_in = async {
            let begun = tokio::time::timeout(LONG, writing).await;
            begun.expect("the press writes in time").unwrap();
            let newer = r.signed_in("jules", "gho_newer").await;
            let key = tehas_ports::PersonKey::new(r.jules.key().to_owned());
            r.tracker.world.sign_out(&key);
            go.send(()).unwrap();
            newer
        };
        let (said, newer) = tokio::join!(r.obeya(&session, "POST", rest, Some(body)), signs_in);
        assert_eq!(said.0, 401, "{rest}: {}", said.1);
        for (of, session, answers) in [
            ("its own", &session, 401),
            ("the older", &older, 401),
            ("the newer", &newer, 200),
        ] {
            let (status, body) = r.obeya(session, "GET", "tickets", None).await;
            assert_eq!(status, answers, "{rest}, {of}: {body}");
        }
        *r.tracker.refuse.lock().unwrap() = Some(Outcome::SignedOut);
        let own = r.obeya(&newer, "POST", "file", Some(mine("s2"))).await;
        assert_eq!(own.0, 401, "{rest}: {}", own.1);
        let (status, _) = r.obeya(&newer, "GET", "tickets", None).await;
        assert_eq!(status, 401, "{rest}: refused for itself");
    }
}

/// The filing of a debug report is a question after the one of the right to
/// file: a sign-in that opened between them was there when it was asked, and
/// its refusal ends it with the others.
#[tokio::test]
async fn a_debug_report_that_is_refused_counts_from_its_filing() {
    let r = rig().await;
    obeya_repo(&r, 200, false);
    let session = r.session().await;
    let (between, seen) = std::sync::mpsc::channel();
    let opens = r.opens();
    *r.report.first.lock().unwrap() = Some(Box::new(move || between.send(opens()).unwrap()));
    *r.report.shaped.state.fail_file.lock().unwrap() = Some(Outcome::SignedOut);
    let filed = r.obeya(&session, "POST", "report", Some(filing("E", "out")));
    let (status, body) = filed.await;
    assert_eq!(status, 401, "{body}");
    assert!(!r.lives(&seen.try_recv().unwrap()), "it stayed");
    assert!(!r.lives(&r.mine));
}

/// Each write of a filing is a question of its own: a sign-in that opened
/// while the first ticket was made was there when the second was asked, whose
/// refusal ends it with the others.
#[tokio::test]
async fn a_filing_refused_at_a_later_write_counts_from_that_write() {
    let r = rig().await;
    let session = r.session().await;
    let filing = json!({"draft": "s1", "kind": "idea", "title": "T", "body": "B",
        "subs": [{"title": "One", "body": "1"}, {"title": "Two", "body": "2"}]});
    let (writing, go) = hold_write(&r);
    let signs_in = async {
        let begun = tokio::time::timeout(LONG, writing).await;
        begun.expect("the filing writes in time").unwrap();
        let between = r.signed_in("jules", "gho_between").await;
        *r.tracker.refuse.lock().unwrap() = Some(Outcome::SignedOut);
        go.send(()).unwrap();
        between
    };
    let (said, between) = tokio::join!(r.obeya(&session, "POST", "file", Some(filing)), signs_in);
    assert_eq!(said.0, 401, "{}", said.1);
    assert_eq!(taken(&r).len(), 1);
    for session in [&session, &between] {
        assert_eq!(r.obeya(session, "GET", "tickets", None).await.0, 401);
    }
}

/// The annex's question of who the person is, and the door's own before a
/// read: a refusal ends the sign-ins that were there when it was asked, and one
/// that opened before the answer came stays.
#[tokio::test]
async fn a_refused_question_at_the_door_spares_the_sign_in_after_it() {
    let who = format!("who?factory={FACTORY}");
    let read = format!("f/{FACTORY}/tickets");
    for rest in [&who, &read] {
        let r = rig().await;
        let older = r.opens()();
        let session = r.session().await;
        r.app.rights_run_out();
        let (tell, told) = std::sync::mpsc::channel();
        let (opens, facts) = (r.opens(), r.tracker.person.clone());
        r.tracker.person.when_asked(Box::new(move || {
            facts.facts_fail(Some(Outcome::SignedOut));
            tell.send(opens()).unwrap();
        }));
        let (got, _) = r.annex(Some(&session), "GET", rest).await;
        assert_eq!(got, 401, "{rest}");
        let newer = told.try_recv().unwrap();
        let all = [&r.mine, &older, &newer].map(|s| r.lives(s));
        assert_eq!(all, [false, false, true], "{rest}");
    }
}
