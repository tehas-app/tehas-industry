//! The HTTP side of industry-workshop: the pages, each factory's lines and
//! queue, the stream that keeps every window in step, and who is at the
//! controls.
//!
//! The site is chosen by the `Host` header's first label: `chat` for the
//! chat, `industry` for the landing page and each factory's token page, a
//! factory of `[workshop]` for that factory's site, where only `/host/` is
//! served (spec `docs/specs/2026-11-08-host-bridge.md`): the host bridge's
//! answer and a way on to the host site, and no session. `<factory>-host` is
//! that factory's host site, where the ticket page and its session are.
//! `<annex>-view` is an annex's view site, its embedded plugin files read
//! only from the vouched copy, with no session (`annex_view`, #2528).
//! Anything else is not found. Every window of a factory sees the same lines
//! and queue; only the window at the controls may send a message or move the
//! queue, and the server, not the page, decides that.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::Pin as StdPin;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path as AxumPath, Request as AxumRequest, State};
use axum::http::request::Parts;
use axum::middleware::{self, Next};
use axum::routing::{any, get, post};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Frame, Incoming};
use hyper::header::{self, HeaderValue};
use hyper::{HeaderMap, Method, Request, Response, StatusCode};
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use queue::{Move, View};
use redact::Secret;
use serde_json::{Value, json};
use tehas_ports::WorkItem;
use tokio::net::TcpListener;
use tokio::sync::{Notify, OwnedMutexGuard, OwnedSemaphorePermit, Semaphore, broadcast, mpsc};
use tower_service::Service;

use crate::annex_door::{self, AnnexAccess};
use crate::fragment;
use crate::issues_kept::IssuesKept;
use crate::people::{Moment, NoCode, People};
use crate::ticket_acts;
use crate::ui::usage::{self, Panel};
use crate::ui::{self, activity_panel, pages, ticket_parts};
use net::now;
use site::markdown::{Refs, render};
use site::param;
use wire::View as Status;
use workshop_auth::presence::{Act, Window};
use workshop_auth::{self as auth, Auth, Seat};
use workshop_sessions::{Input, Keep, Kind, Line, Sink};

use workshop_sync::milestones::{self, Press, Refused, Setup};
use workshop_sync::obeya::Admit;
use workshop_sync::{
    Board, BoardChange as Change, BoardLines as Lines, Book, Failure, Known, Tab, Usage,
};
use workshop_sync::{By, FactoryReads, Floor, Unread};

use workshop_sync::ticket_chat::{self, Fut, Setup as TicketSetup};
use workshop_sync::{ChatKind, Sent, Store, Whose};

mod annex_view;
mod ask;
mod caller;
mod debug_output;
mod fragments;
mod framed;
mod from_program;
mod held;
mod in_doubt;
pub(crate) use framed::NoFrame;
pub(crate) use from_program::{Call, LOOK_FIRST, Pressed, UNSURE};
use logbook::untouched;
mod lender;
mod logbook;
/// The lender the adapter's hosts ask for a person's token (I-P15b): the
/// one way in, as the module that owns it stays the workshop's own.
pub fn people_lender(
    auth: Arc<Auth>,
    people: Arc<People>,
) -> Arc<dyn tehas_adapter_api::site::Lender> {
    lender::Sessions::new(auth, people)
}
mod labellers;
mod nobody;
pub(crate) use nobody::To;
mod obeya;
mod passed_on;
mod places;
pub use labellers::{Chatless, NOT_A_LABELLER};
mod public_word;
mod readable;
pub(crate) use passed_on::Asks;
mod reader;
pub(crate) mod relay;
mod seen;
mod streams;
mod trade;
mod view_page;
// The 409 a held comment key answers, said by the tests through its owner
// rather than a copy of the words.
pub use obeya::KEY_ON_WAY;
use readable::Reader;
pub(crate) use readable::SignedOut;
pub(crate) use reader::Reads;
pub(crate) use seen::Seen;
pub use trade::HomeRow;
pub(crate) use trade::NoTrade;
/// What a release from the program is told that names no version.
const NO_VERSION: &str = "The page did not say which version it showed. Load it again.";
/// What the press of a wait is told whose row asks something else now.
const OTHER_WAIT: &str = "This ticket's row asks something else now than the page showed. \
     Nothing was sent. Load the page again.";
/// What it is told when the rows could not be read.
const WAIT_UNREAD: &str = "What waits could not be read just now. Nothing was sent. Try again.";
/// What a press is told that is done, when the ticket cannot be shown after it.
const DONE_UNSEEN: &str = "The press is done, but the ticket could not be shown again. Load the \
     page again.";
/// What a move is answered with that was kept, when the queue does not read
/// after it.
const MOVED_UNSEEN: &str = "The move is kept, but the queue could not be shown again.";
/// What a press of a cut another press has taken is answered with: one
/// press is ended by one press, and nothing is posted twice.
pub const CUT_TAKEN: &str = "That press is being finished by another one. Nothing is posted twice.";
// The ticket pages' reads and presses through tehas's ports (I4 slice 17).
pub(crate) mod ticket_port;
mod view_lists;
/// What the ticket pages ask of the board and what a page says of an
/// outcome: the tests build their fake sites and their expectations by them.
pub use ticket_port::{page_ask, says};

/// The header a person's frame session rides in: on an annex's calls of
/// the door, and on the relay's calls of an annex.
const SESSION_HEADER: &str = "x-industry-session";
/// The header beside [`LOGIN_HEADER`](settings::view::annex::LOGIN_HEADER) with
/// the number of that person's account, which a page has where industry knows
/// it. No annex sends or is sent it.
const ACCOUNT_HEADER: &str = "x-industry-account";
/// The header, `true`, by which a page tells the 409 that says that somebody else
/// is signed in now from every other. [`App::check_named`] alone says it, and no
/// answer of an annex or a factory is passed on with it.
const OTHER_PERSON_HEADER: &str = "x-industry-other-person";

/// The largest request body taken: a message or a move is far smaller.
pub const BODY_MAX: usize = 64 << 10;
/// The longest text a sender may post (spec `2026-11-01-chat-messages.md`,
/// "The route").
pub const MESSAGE_MAX: usize = 8 << 10;
/// The state of a sender's message that a restart left without an answer.
const NOT_ANSWERED: &str = "not-answered";
const WHY_NOT_ANSWERED: &str = "the workshop started again before this message was answered";
/// The longest key of a sender's message.
const MESSAGE_KEY_MAX: usize = 128;
/// The most text one "Add to logbook" posts, in characters: under
/// GitHub's limit for a comment.
pub const LOG_MAX: usize = 60_000;
/// Why a signed-in person may not act in a factory's chat, and the fix.
pub const NOT_AN_OPERATOR: &str = "Only the factory's allowed labellers may act in its chat. \
     Add the person's login to TEHAS_ALLOWED_LABELERS in the factory's instance.env.";
/// What "To the top" says when its note is written and the order is not kept.
const NOT_ON_TOP: &str = "Your note is on the ticket, but the order of the work is as it was: \
     it could not be saved. Pressing again adds a second note.";
/// How many messages a sender may post to one factory in `MESSAGE_WINDOW`.
pub const MESSAGES_PER_HOUR: usize = 10;
const MESSAGE_WINDOW: i64 = 3600;
/// The most lines one answer or one read of the stream carries.
const LINES_MAX: u32 = 500;
/// The most lines a new page is sent from before now: the page keeps no more.
pub const TAIL_MAX: u32 = 10_000;
/// How often an open stream checks who has control and keeps itself open.
const STREAM_TICK: Duration = Duration::from_secs(15);
/// How often a stream of live lines looks who it is for while none comes.
const LOOK_EACH: Duration = Duration::from_secs(1);

/// The body every arm answers with: axum's boxed body, which is what the
/// route table answers with too, so an answer passes through it unchanged
/// (#2090). No arm can fail to answer.
type Out = axum::body::Body;

/// Line `seq` as the chat page takes it. What millwright, the
/// administrator or a sender wrote is Markdown, so it comes as `html` too,
/// from the one Markdown renderer; the page shows that and never renders
/// the text itself. A sender's message that a restart `left` without an
/// answer says so in `state`.
pub fn shown(seq: i64, line: &Line, left: bool) -> serde_json::Value {
    let mut v = serde_json::json!({ "seq": seq, "line": line });
    if matches!(
        line.kind,
        Kind::Millwright | Kind::Question | Kind::Admin | Kind::Sender
    ) {
        v["html"] = render(&line.text, Refs::Plain).into();
    }
    if left {
        v["state"] = NOT_ANSWERED.into();
    }
    v
}

/// A std mutex's guard, poison or not: every value behind one here is whole
/// between statements.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The client the two Obeya polls ask with ([`ask::Asker`]): one builder,
/// built once per poll loop.
fn asker() -> ask::Asker {
    Client::builder(TokioExecutor::new()).build(net::https())
}

/// The annexes the view-list poll asks, read from the registry once at
/// boot (#2262): what [`App::view_list_annexes`] takes. With them, the
/// annexes whose view site this workshop serves (#2528): those with a
/// release, on for a factory, and the settings clone whose `industry.toml`
/// says, at serve time, the tag each is pinned at.
pub struct ViewListAnnexes(
    Vec<view_lists::Annex>,
    BTreeSet<String>,
    Option<annex_view::Pins>,
);

impl ViewListAnnexes {
    /// The annexes `s`, read from the settings clone at `repo`, registers,
    /// each at its `[annex.<name>] url`, and those whose view files are
    /// served, each while its copy's set names the tag that clone pins
    /// when the file is asked for.
    pub fn of(s: &settings::Settings, repo: &std::path::Path) -> ViewListAnnexes {
        ViewListAnnexes(
            view_lists::annexes(s),
            annex_view::served(s),
            Some(annex_view::Pins::of(repo.to_path_buf())),
        )
    }

    /// No annex to ask, and the view sites of `annexes` served, each
    /// pinned at its tag, with no settings clone.
    #[cfg(test)]
    pub(crate) fn serving(annexes: &[(&str, &str)]) -> ViewListAnnexes {
        ViewListAnnexes(
            Vec::new(),
            annexes.iter().map(|(a, _)| (*a).to_owned()).collect(),
            Some(annex_view::Pins::fixed(
                annexes
                    .iter()
                    .map(|(a, tag)| ((*a).to_owned(), (*tag).to_owned()))
                    .collect(),
            )),
        )
    }

    /// The annexes `names`, none served, pinned by the settings clone at
    /// `repo`, with `between` done just after each read of it.
    #[cfg(test)]
    pub(crate) fn read_from(
        repo: &std::path::Path,
        names: &[&str],
        between: impl Fn() + Send + Sync + 'static,
    ) -> ViewListAnnexes {
        let annex = |name: &&str| view_lists::Annex {
            name: (*name).to_owned(),
            origin: Some(format!("http://{name}.example.org")),
        };
        ViewListAnnexes(
            names.iter().map(annex).collect(),
            BTreeSet::new(),
            Some(annex_view::Pins::of(repo.to_path_buf()).with_between(between)),
        )
    }

    /// The annex of [`settings::view::annex::NAME`] alone at `origin`, as
    /// a registry holding only its `[annex.<name>] url` gives: for the
    /// oracle's fixture, which stands the annex in with no settings
    /// repository.
    pub fn one_at(origin: String) -> ViewListAnnexes {
        ViewListAnnexes(
            vec![view_lists::Annex {
                name: settings::view::annex::NAME.to_owned(),
                origin: Some(origin),
            }],
            BTreeSet::new(),
            None,
        )
    }
}

/// The allowance `industry status --json` gives `factory`, when it has one.
fn allowed_of(status: &Status, factory: &str) -> Option<u32> {
    status
        .pools
        .iter()
        .flat_map(|p| &p.factories)
        .find(|f| f.name == factory)?
        .cycles
}

/// Whose checks and keeping a withdraw or change goes through: Obeya's.
struct Walk<'a> {
    access: &'a dyn auth::Served,
    kept: &'a ticket_acts::Kept,
    auth: &'a SignedIn,
}

/// The sign-in as the App holds it: the sessions. GitHub's side of a
/// sign-in goes through the home row's credential host
/// ([`App::sign_in_via`] and [`App::credential_via`]), and a signed-in
/// person's presses through the factories' sites as them (I4 slice 20b,
/// I-P15b).
pub(crate) struct SignedIn {
    auth: Arc<Auth>,
}

/// The workshop's side of the sign-in: the client id the authorize link
/// names. The workshop asks no secret of the sign-in itself and never
/// holds one: the row's credential host trades the code (I-P15b, #2926).
pub(crate) struct SignIn {
    client_id: String,
}

/// The workshop's way to the credential port of a row: the port a
/// finished sign-in's code is traded on. `signin/exchange` stands on the
/// adapter listener alone, behind the client certificate and the rest of
/// the adapter headers, and the credential port is the road that reaches
/// it: [`port_site::sites::Sites::credentials`] over the home row's
/// sockets. Every call is one connection and one instance, bound by the
/// vendored caller's own deadline (I-P15b, #2926).
pub trait CredentialOpener: Send + Sync {
    /// Open the row's credential port. Err, in plain words, fail closed:
    /// the row or its sockets never stood, or the vetted entry marks no
    /// origin a credential may ride. Where the industry has no row yet
    /// for the repository, this refusal is what the person hears, in the
    /// one plain sentence.
    fn open(&self) -> Result<Box<dyn tehas_ports::Credentials>, String>;

    /// How the row stands now, by one look that sends nothing and waits for
    /// no host that starts.
    fn home_row(&self) -> HomeRow;
}

impl std::ops::Deref for SignedIn {
    type Target = Auth;

    fn deref(&self) -> &Auth {
        &self.auth
    }
}

/// A ticket page's JSON, with the state it shows and its place in an epic.
type PageView = (Value, queue::ticket::Ticket, Option<(u64, usize)>);

/// How long an issue read for a ticket page is used again before it is read
/// again, in seconds: behind the page for a view, before it for Obeya's
/// reads of one entry. A press reads it afresh.
const ISSUE_FRESH: i64 = 15;
/// The most issues kept read for ticket pages.
const ISSUES_KEPT: usize = 256;

/// How long a factory's `tehas status --json` is used again for the
/// progress line, in seconds: a running step moves in minutes.
const FLOOR_STATUS_FRESH: i64 = 10;
/// How long one ticket's history is used again, in seconds: it changes only
/// when a cycle or a planning turn ends.
const FLOOR_HISTORY_FRESH: i64 = 60;
/// How long a page waits for the gate's answer before it is drawn without
/// it.
const FLOOR_WAIT: Duration = Duration::from_secs(5);
/// How long a page waits for a question the last sync had not seen, read
/// after the other slow reads rather than beside them.
const QUESTION_LATE_WAIT: Duration = Duration::from_secs(2);
/// How long a press on a ticket page waits for the one before it on the same
/// ticket: one pass to read the ticket and one to write to it, 120 seconds
/// each at the most (`PASS` in port-site's sites.rs). A press may take longer,
/// as a close that looks up the ticket it repeats; the one behind it is then
/// told so and not made. One from the program waits no longer than its call
/// ([`from_program::PRESS_WAIT`]), which is less.
const TURN_WAIT: Duration = Duration::from_secs(240);
/// What a press is told that waited so long. It was not made, but a browser
/// sends a press again by itself when its connection breaks, and then the one
/// before it is the same press.
pub const TURN_TAKEN: &str = "An earlier press on this ticket is still under way. Load the page \
     again and look before you press again.";
/// What a press from the program is told whose call ended while it waited.
const NOT_MADE: &str = "This was not done: an earlier press on this ticket is still under way. \
     Wait a little, look at the ticket, and press again.";
/// How many of a ticket read's freshness periods it may be old and still
/// draw a first view.
const FIRST_VIEW_PERIODS: i64 = 4;
/// The most ticket histories kept read.
const HISTORIES_KEPT: usize = 256;

/// The previews a status lists, while it is not stale: a list from a
/// factory that stopped polling may name a preview long gone.
fn previews_of(s: Option<&factory_api::Status>) -> Option<Vec<factory_api::Preview>> {
    s.filter(|s| !s.stale).and_then(|s| s.previews.clone())
}

/// The ticket pages of the factories of `[workshop]`: what each needs, the
/// site of each factory's tickets (tehas's ports), the tickets read lately,
/// and the reads on their way, one lock per ticket so two callers never
/// read it at once. So has each ticket with presses on their way one for them.
struct Tickets {
    sites: BTreeMap<String, Arc<dyn tehas_ports::Site>>,
    setups: BTreeMap<String, TicketSetup>,
    read: Arc<IssuesKept>,
    reading: Mutex<BTreeMap<(String, u64), Turn>>,
    pressing: Mutex<BTreeMap<(String, u64), Weak<Presses>>>,
}

/// The one plain sentence both sign-in routes answer when no person came
/// of the trade: a refusal of the port, and an answer without the
/// account or its id, all say this, in our words. The row's own refusals
/// never reach the person as themselves (I-P15b, #2926).
pub(crate) const SIGN_IN_REFUSED: &str = "The sign-in did not finish. Try again.";

/// The callback as the credential port takes one: a link, which is https
/// alone. Of a workshop on plain http the gateway names GitHub the address
/// it stands for, which is the one the browser was sent back to.
fn https_back(callback: &str) -> String {
    match callback.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => callback.to_owned(),
    }
}

/// How old an issue read may be for what it is read for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Age {
    /// Read now: a press decides from it.
    Now,
    /// Read in the last `issue_fresh` seconds, else now.
    Recent,
    /// Any age, read again behind it once older than `issue_fresh`: the
    /// view, whose stream sends the newer read when it lands.
    Any,
}

/// The lock a read of one issue holds while it is on its way.
type Turn = Arc<tokio::sync::Mutex<()>>;
/// The last press that had its turn, with its answer, while it ended well.
type Last = Option<(Arc<What>, Value)>;

/// Who presses, and what.
#[derive(PartialEq)]
struct What {
    by: Presser,
    asked: Value,
}

/// The person of a press, told by the account's number, and by the login only
/// where there is no number, as [`auth::Person::is`] tells them.
#[derive(PartialEq)]
struct Presser {
    account: String,
    login: String,
}

impl Presser {
    fn of(person: &auth::Person) -> Presser {
        Presser {
            account: person.account().to_owned(),
            login: match person.account() {
                "" => person.login.to_ascii_lowercase(),
                _ => String::new(),
            },
        }
    }
}

/// The presses on one ticket that are not over.
#[derive(Default)]
struct Presses {
    /// Held by the press that has its turn.
    turn: Arc<tokio::sync::Mutex<Last>>,
    /// That press and those that wait behind it.
    there: Mutex<Vec<Arc<What>>>,
}

/// A press on its way: there until this is dropped.
struct There {
    presses: Arc<Presses>,
    what: Arc<What>,
    /// An equal press was before it when it came.
    behind_an_equal: bool,
}

impl Presses {
    /// The press `what`, which is on its way now.
    fn arrives(self: Arc<Self>, what: Arc<What>) -> There {
        let mut there = lock(&self.there);
        let behind_an_equal = there.contains(&what);
        there.push(Arc::clone(&what));
        drop(there);
        There {
            presses: self,
            what,
            behind_an_equal,
        }
    }

    /// Whether a press equal to `what` is on its way.
    fn is_there(&self, what: &What) -> bool {
        lock(&self.there).iter().any(|p| **p == *what)
    }
}

impl There {
    /// Its turn, where no press is before it.
    fn turn_now(&self) -> Option<OwnedMutexGuard<Last>> {
        Arc::clone(&self.presses.turn).try_lock_owned().ok()
    }

    /// Its turn behind the presses before it, or None once `limit` is over.
    async fn turn_within(&self, limit: Duration) -> Option<OwnedMutexGuard<Last>> {
        let turn = Arc::clone(&self.presses.turn).lock_owned();
        tokio::time::timeout(limit, turn).await.ok()
    }

    /// Whether an equal press of the same person may be made, or may have
    /// been, though this one is not: one was before it, one is on its way
    /// beside it, or the turn is free by now, so whoever had it is done.
    fn may_be_done(&self) -> bool {
        let beside = || {
            let there = lock(&self.presses.there);
            there.iter().filter(|p| **p == self.what).count() > 1
        };
        self.behind_an_equal || beside() || self.turn_now().is_some()
    }
}

impl Drop for There {
    fn drop(&mut self) {
        lock(&self.presses.there).retain(|p| !Arc::ptr_eq(p, &self.what));
    }
}

impl Tickets {
    /// The presses on ticket `n` of `f`, kept for as long as there is one.
    fn turn(&self, f: &str, n: u64) -> Arc<Presses> {
        let mut pressing = lock(&self.pressing);
        pressing.retain(|_, t| t.strong_count() > 0);
        let kept = pressing.entry((f.to_owned(), n)).or_default();
        kept.upgrade().unwrap_or_else(|| {
            let turn = Arc::default();
            *kept = Arc::downgrade(&turn);
            turn
        })
    }

    /// The site of `f`'s tickets.
    fn site(&self, f: &str) -> Result<Arc<dyn tehas_ports::Site>, String> {
        self.sites
            .get(f)
            .cloned()
            .ok_or_else(|| format!("no site holds {f}'s tickets"))
    }
}

/// Whose the presses of `person` are.
pub(crate) fn whose(person: &auth::Person) -> Whose<'_> {
    Whose {
        login: &person.login,
        account: person.account(),
    }
}

/// The managed factories' milestones: each one's setup, the sites a press
/// reaches GitHub through (tehas's ports, I4 slice 19), the last view its
/// pass read, and what wakes the pass after a press.
struct Milestones {
    /// None for a factory of a test's server, which presses nothing.
    sites: BTreeMap<String, milestones::Sites>,
    setups: BTreeMap<String, Setup>,
    wake: BTreeMap<String, Arc<Notify>>,
    read: Mutex<BTreeMap<String, Result<milestones::View, String>>>,
}

pub struct App {
    store: Arc<Store>,
    /// What the App keeps between requests, and the channels its streams
    /// hear on.
    board: Board,
    /// The route tables the sites answer from (#2090), built once on the
    /// first ask. The chat and landing sites ask theirs for health and the
    /// files the pages load, a host site asks its own for the ticket page's
    /// files, a factory site asks its own for its three answers, the
    /// landing site asks its own for the page and the factory's pages, and
    /// the chat site asks its own for the whole chat family. The door's own
    /// table, the sign-in's routes in front of the dispatcher with the
    /// gate's layer over both, is `door` (#2090).
    site_router: OnceLock<Router<Arc<App>>>,
    host_router: OnceLock<Router<Arc<App>>>,
    factory_router: OnceLock<Router<Arc<App>>>,
    landing_router: OnceLock<Router<Arc<App>>>,
    chat_router: OnceLock<Router<Arc<App>>>,
    /// The door's table: `auth_router` merged in front of the dispatcher's
    /// fallback, with the gate's layer over the whole (#2090), built once
    /// on the first connection.
    door: OnceLock<Router<Arc<App>>>,
    /// What stands behind both sockets in the place of [`App::answered`].
    #[cfg(test)]
    behind_the_sockets: OnceLock<Router<Arc<App>>>,
    /// The sign-in, once `serve` sets it. Without it the pages answer as
    /// before, which only a test's server does: `serve` refuses to start
    /// without the App's client secret.
    pub(crate) auth: OnceLock<SignedIn>,
    /// The people signed in through the Interface's program.
    people: Arc<People>,
    /// The client id the sign-in's link names, once boot read it: what
    /// the sign-in starts and finishes with (I-P15b).
    sign_in: OnceLock<SignIn>,
    /// The opener of the home row's credential port, once boot sets it:
    /// where a finished sign-in's code is traded, on the row's sockets
    /// alone (I-P15b, #2926). Without it no sign-in finishes: the road
    /// that exists is the credential port, and a workshop without one
    /// sends no code anywhere.
    credential: OnceLock<Arc<dyn CredentialOpener>>,
    /// The host's proxy, once `serve` sets it. Without it no caller is known
    /// apart, and the sign-ins keep to their common bound.
    behind: OnceLock<caller::Proxy>,
    /// Obeya's access, once `serve` sets it. Without it Obeya's origin gets
    /// no frame page and every `/annex/obeya/` route is 401.
    obeya: OnceLock<workshop_sync::obeya::ObeyaAccess>,
    /// The door's key table, once `serve` sets it (#2261). Without it
    /// every annex route is refused like a wrong key.
    annex_keys: OnceLock<workshop_sync::obeya::AnnexKeys>,
    /// The annexes beside Obeya whose door is open, by name, once `serve`
    /// sets them (#3225).
    annexes: OnceLock<BTreeMap<String, AnnexAccess>>,
    /// Who may write to each repository, as GitHub said and when, by
    /// (repository, login in lower case): whose comment answers the
    /// millwright's ask.
    writers: Mutex<BTreeMap<(String, String), (i64, bool)>>,
    /// Whether each person may file a debug output in `report::REPO`, and
    /// whether it is private, as GitHub said with their own token and when,
    /// by the key of their sign-in.
    reporters: Mutex<BTreeMap<String, (i64, Option<bool>)>>,
    /// The site of `report::REPO`, which a person files a debug output
    /// through as themselves; none, and no one may file one.
    report_site: OnceLock<Arc<dyn tehas_ports::Site>>,
    /// The names under another suffix that the log has named.
    other_names: Mutex<BTreeSet<String>>,
    /// What Obeya's calls keep between requests.
    obeya_kept: ticket_acts::Kept,
    /// Who is being asked about now, for [`App::reads`].
    asking: reader::Asking,
    /// The last look at the home row, for [`App::home_row`].
    look: trade::Look,
    /// Whether each factory's repository is public, as last read.
    public_words: public_word::Kept,
    /// Who may see the pages of each factory without a chat, as last read.
    labellers: labellers::Kept,
    /// When the code host was asked about the person of an open stream.
    asked: streams::Asked,
    /// The questions whether a person may read a factory.
    rights: readable::Kept,
    /// The presses that wait for one of them.
    waiting: in_doubt::Waiting,
    /// Each factory's last good bridge fragment from Obeya, which the poll
    /// keeps and the bridge answer merges while it is fresh.
    fragments: Mutex<BTreeMap<String, fragment::Kept>>,
    /// Each factory's last failed ask of Obeya, by its kind, so a poll that
    /// keeps failing the same way is logged once.
    fragment_faults: Mutex<BTreeMap<String, String>>,
    /// Each part's last good view list, which the list poll keeps until
    /// the shell (#2098) draws views from it.
    pub(crate) view_lists: view_lists::Kept,
    /// The folder of the annexes' view copies when a test names one, else
    /// [`annex_view::FOLDER`], the annexes whose view site is served, set
    /// at boot, and the settings clone's pins, read at serve time (#2528).
    /// Without those, every view site answers 404.
    view_dir: OnceLock<std::path::PathBuf>,
    pub(crate) view_annexes: OnceLock<(BTreeSet<String>, annex_view::Pins)>,
    /// The annexes the settings register, by whose names a view site's
    /// `Host` is read.
    annex_names: OnceLock<BTreeSet<String>>,
    /// A place for each file of them under way.
    view_places: Arc<Semaphore>,
    /// The places of the event streams at the people's address.
    stream_places: Arc<places::Places>,
    /// What the relay of the annexes' framed views keeps: its client and
    /// each person's frame session for it.
    relay: relay::Kept,
    /// Set once millwright asks for the queue on a socket of its own
    /// (`inside::mill`): the people's address takes nobody for it then.
    millwright_apart: OnceLock<()>,
    /// The ticket pages, once `serve` sets them.
    tickets: OnceLock<Tickets>,
    /// [`ISSUE_FRESH`], unless a test shortened it.
    issue_fresh: AtomicI64,
    /// [`TURN_WAIT`] in milliseconds, unless a test shortened it.
    turn_wait: AtomicU64,
    /// How long a press from the program is waited for, in milliseconds.
    press_wait: AtomicU64,
    /// The managed factories' milestones, once `serve` sets them.
    milestones: OnceLock<Milestones>,
    /// The factories' own reads for the progress line, once `serve` sets
    /// them, and what they said last. Without them the line shows what the
    /// state and GitHub say alone.
    factory_reads: OnceLock<FactoryReads>,
    /// Each factory's runs and their consoles, through its MCP server.
    consoles: OnceLock<BTreeMap<String, Arc<dyn crate::console::Consoles>>>,
    /// The senders, once `serve` sets them. Without them every message is
    /// refused.
    senders: OnceLock<Vec<Sender>>,
    /// When each sender's messages to each factory were taken, by (sender,
    /// factory), within the last `MESSAGE_WINDOW`.
    sent: Mutex<BTreeMap<(String, String), VecDeque<i64>>>,
    /// The token panel's reads as the pages draw them.
    drawn: ui::Kept,
    /// The moment the landing and factory pages are drawn at when a test
    /// names one ([`App::draw_at`]), else the clock's.
    drawn_at: OnceLock<i64>,
}

/// A program that may message sessions with a key of its own (spec
/// `2026-11-01-chat-messages.md`, "Senders"). Its `Debug` shows the key as
/// `Secret(..)`.
#[derive(Debug)]
pub struct Sender {
    pub name: String,
    pub key: Secret,
    /// The factories whose sessions it may reach.
    pub factories: BTreeSet<String>,
}

/// Who asks: a window, by its id, or millwright through `industry-workshop
/// queue`.
#[derive(Debug, PartialEq, Eq)]
enum Who {
    Viewer(String),
    Millwright,
}

/// Who asks about a ticket: the person the page's cookie signs in.
pub(crate) struct Asker {
    pub(crate) person: auth::Person,
}

/// Which site a `Host` header names.
#[derive(Clone, PartialEq, Eq)]
enum Site {
    Chat,
    Industry,
    /// A factory of `[workshop]`, by its name: `/host/` of its own name,
    /// which holds no session.
    Factory(String),
    /// A factory's host site, by the factory's name: `<factory><label>`.
    Host(String),
    /// An annex's view site, by the annex's name: `<annex>-view`, where its
    /// embedded plugin files are served read only from the vouched copy,
    /// with no session and no cookie (#2528).
    AnnexView(String),
}

/// `host` without its port.
pub(crate) fn host_name(host: &str) -> &str {
    host.rsplit_once(':').map_or(host, |(h, port)| {
        if port.bytes().all(|b| b.is_ascii_digit()) {
            h
        } else {
            host
        }
    })
}

/// How many names under another suffix the log names.
const OTHER_NAMES: usize = 16;

/// `host` after its first label, without its port and a closing dot.
fn suffix(host: &str) -> &str {
    let name = host_name(host);
    let name = name.strip_suffix('.').unwrap_or(name);
    name.split_once('.').map_or("", |(_, rest)| rest)
}

/// Whether `host` has the suffix of `url`, `[workshop] url`. Each has where
/// `url` names no suffix: none is set, or its first label is not ours.
fn under(url: &str, host: &str) -> bool {
    url.split_once("://")
        .and_then(|(_, name)| name.strip_prefix(settings::INDUSTRY_NAME))
        .is_none_or(|ours| suffix(ours).eq_ignore_ascii_case(suffix(host)))
}

/// `host` as the log says it, unless `said` holds it already or is full. The
/// one that fills it is said to be the last.
fn new_name(said: &mut BTreeSet<String>, host: &str) -> Option<String> {
    let name: String = host_name(host).chars().take(100).collect();
    let name = format!("{:?}", name.to_ascii_lowercase());
    let new = said.len() < OTHER_NAMES && said.insert(name.clone());
    let last = (said.len() == OTHER_NAMES).then_some(" (the last name said here)");
    new.then(|| name + last.unwrap_or_default())
}

/// Whether `host` is a name of this machine itself, by which the queue's
/// command asks the chat site (main.rs). It is taken from any address: it
/// picks the same chat site as the real name does, all that follows goes by
/// the origin of `[workshop] url`, and the cookies are host-only. What the
/// millwright may do without a sign-in rests on the peer being this machine
/// ([`App::millwright_queue`]), never on this name, and has to stay so.
fn on_loopback(host: &str) -> bool {
    suffix(host).eq_ignore_ascii_case("localhost")
}

/// The site `host` names. `factory` says whether a name is a factory of
/// `[workshop]`; the settings refuse a factory called `chat` or `industry`.
/// `host_of` names the factory whose host site a first label is, if any; the
/// settings refuse a host site with a factory's name. An annex's view site
/// is the exact label [`annex_view::annex_of`] reads, of the annexes `annex`
/// says are registered, which the settings refuse a factory too.
fn site(
    host: &str,
    factory: impl Fn(&str) -> bool,
    host_of: impl Fn(&str) -> Option<String>,
    annex: impl Fn(&str) -> bool,
) -> Option<Site> {
    let first = host_name(host)
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if let Some(a) = annex_view::annex_of(&first, annex) {
        return Some(Site::AnnexView(a));
    }
    match first.as_str() {
        settings::CHAT_NAME => Some(Site::Chat),
        settings::INDUSTRY_NAME => Some(Site::Industry),
        f if factory(f) => Some(Site::Factory(f.to_owned())),
        other => host_of(other).map(Site::Host),
    }
}

/// What a factory's tickets link to under the host bridge: the ticket page
/// on the factory's own site.
pub const TICKET_LINK: &str = "/host/ticket/{n}";

/// The menu item that opens the read-only Releases view (spec
/// `docs/specs/2026-11-12-release-target.md`).
pub const RELEASES_ITEM: &str = "releases";
pub const RELEASES_LABEL: &str = "Releases";

/// The host bridge's answer for a factory (tehas
/// `docs/specs/2026-11-08-host-bridge.md`, "The answer"), made at `now`:
/// `ticketLink` when the factory has ticket pages, and the menu's
/// "Releases" when `releases` is the Releases view for it. Nothing in it is
/// private, so anyone may have it. Token spend is not in it: the workshop's
/// token page is the one place that shows it (#829).
pub fn bridge_answer(tickets: bool, releases: Option<&str>, now: i64) -> Value {
    let time = chrono::DateTime::from_timestamp(now, 0)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default();
    let mut v = json!({"bridge": 1, "host": "industry", "time": time});
    if tickets {
        v["ticketLink"] = json!(TICKET_LINK);
    }
    let menu: Vec<Value> = [(RELEASES_ITEM, RELEASES_LABEL, releases)]
        .into_iter()
        .filter_map(|(id, label, url)| Some(json!({"id": id, "label": label, "url": url?})))
        .collect();
    if !menu.is_empty() {
        v["menu"] = json!(menu);
    }
    v
}

/// The domain the pages are served under, from the `Host` the request
/// came with: `chat.example.org` is under `example.org`. The port is kept,
/// so the links work wherever the pages are reached. None when the rest is
/// not a plain host name, so no link is made from a header that is odd.
fn domain_of(host: &str) -> Option<String> {
    let (_, rest) = host.split_once('.')?;
    let name = host_name(rest);
    let port = &rest[name.len()..];
    let plain = !name.is_empty()
        && name
            .split('.')
            .all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    plain.then(|| format!("{}{port}", name.to_ascii_lowercase()))
}

/// A viewer id as the page makes it. Checked so it can go into a log line
/// or an event without escaping.
pub(crate) fn is_viewer(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The window an `X-Viewer` header names, or why it names none.
fn viewer_of(header: Option<&HeaderValue>) -> Result<String, &'static str> {
    match header.map(|v| v.to_str()) {
        Some(Ok(v)) if is_viewer(v) => Ok(v.to_owned()),
        Some(_) => Err("X-Viewer is not a viewer id"),
        None => Err("X-Viewer is missing"),
    }
}

/// Who moves the queue at the people's address where millwright has no
/// socket of its own ([`App::mover`]): a window, or, with no `X-Viewer` and
/// only from this machine, millwright through `industry-workshop queue`.
/// Where the Interface's program has the address, that socket is there. Windows reach
/// the server through the host's proxy, never from the loopback, so a
/// missing header from anywhere else is refused, not taken as millwright.
fn mover_of(header: Option<&HeaderValue>, peer: IpAddr) -> Result<Who, &'static str> {
    if header.is_none() && peer.is_loopback() {
        return Ok(Who::Millwright);
    }
    viewer_of(header).map(Who::Viewer)
}

/// The issue's text without its first line, [`ticket_acts::SHAPED`], which
/// a change keeps by itself.
fn issue_text(issue: &WorkItem) -> String {
    let body = issue.ticket.text.as_str();
    body.strip_prefix(ticket_acts::SHAPED)
        .unwrap_or(body)
        .trim_start()
        .to_owned()
}

/// `r` with the workshop's headers: checked before each use, never sniffed.
/// The reply's shape is site's.
fn kit(r: Response<Full<Bytes>>) -> Response<Out> {
    let mut r = r.map(axum::body::Body::new);
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    r
}

fn full(status: StatusCode, kind: &'static str, body: impl Into<Bytes>) -> Response<Out> {
    kit(site::reply(status, kind, body))
}

/// A file a page loads. One named by the hash of its bytes never changes,
/// so a browser keeps it for a year without asking again, and it goes out
/// gzip, compressed once, to a browser that takes that. Any other, such as a
/// script under the plain name an import asks for, is checked before each
/// use, as a page is, and costs a 304 with no body while it reads the same.
fn asset_reply(
    path: &str,
    kind: &'static str,
    bytes: Bytes,
    request: &hyper::HeaderMap,
) -> Response<Out> {
    static PACKED: site::gzip::Packed = site::gzip::Packed::new();
    if !pages::hashed(path) {
        let tag = tag_of(&bytes);
        let mut r = full(StatusCode::OK, kind, bytes);
        r.extensions_mut().insert(File);
        r.headers_mut().insert(header::ETAG, tag);
        return unless_held(request.get(header::IF_NONE_MATCH), r);
    }
    let body = PACKED.body(path, request, bytes);
    let mut r = full(StatusCode::OK, kind, body.bytes.clone());
    body.mark(r.headers_mut());
    r.extensions_mut().insert(File);
    r.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    r
}

/// Marks the answer of [`asset_reply`]: a file of the pages, the same for
/// everybody.
#[derive(Clone)]
struct File;

fn is_file(r: &Response<Out>) -> bool {
    r.extensions().get::<File>().is_some()
}

/// `r` for a person who is signed in: no cache keeps it, the browser's own
/// neither. A browser asks for nothing again when it goes back or restores a
/// tab, also not for what says `no-cache`, and somebody else may be signed in by
/// then. So there is no tag by which it could ask either. What nobody keeps
/// anyway stays as it is.
fn of_one(mut r: Response<Out>) -> Response<Out> {
    let h = r.headers_mut();
    if h.get(header::CACHE_CONTROL).is_none_or(|v| v != "no-store") {
        let one = HeaderValue::from_static("private, no-store");
        h.insert(header::CACHE_CONTROL, one);
    }
    h.remove(header::ETAG);
    r
}

/// A page: no script, style, connection or form target but the site's own,
/// and no frame. The sign-out button is a form that posts to the site.
const POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; \
     font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; \
     form-action 'self'; frame-ancestors 'none'";

/// The policy of a page whose bar is `shell` (#2528): [`POLICY`] with a
/// `frame-src` naming, for each plugin whose view the bar frames, that
/// plugin's versioned path on its view site,
/// `<origin>/_v/<version>/plugin/<name>/`, each once,
/// in one order, and nothing else. A path ending in `/` lets in that
/// folder and what is under it, so a frame cannot load another plugin's
/// path or the rest of the view site, though a bar that frames several
/// plugins lets each frame reach the others' paths. The match also lets
/// in the folder's name without its slash
/// (`/_v/<version>/plugin/<name>`) and a name
/// with encoded parts (a browser may match an encoded slash by the
/// decoded path's prefix): each of those is safe only because the view
/// site refuses it, answering 404 for a path with nothing after the
/// plugin and for any path that holds a `%`. The path is the one
/// [`view_lists::PluginView::src`] frames, from the same origin and the
/// checked plugin name. A bar that frames none leaves [`POLICY`] as it
/// is, with no `frame-src`, so the page frames nothing from another
/// origin. The origins are the view sites of annexes on for a factory
/// whose copy industry vouched for, made from the landing origin by the
/// settings' one rule and checked as origins, and the names are checked
/// as the element takes them, so none can carry a space or a `;` into
/// the header.
fn shell_policy(shell: &pages::Shell) -> String {
    framing_policy(shell.entries.iter().filter_map(|e| e.view.as_ref()))
}

/// [`POLICY`] with a `frame-src` naming the plugin path of each of
/// `frames`, as [`shell_policy`] says, for a page that frames views
/// beside its bar's.
fn framing_policy<'f>(frames: impl IntoIterator<Item = &'f pages::PluginFrame>) -> String {
    let paths: BTreeSet<String> = frames
        .into_iter()
        .map(|v| annex_view::scope(&v.origin, &v.version, &v.name))
        .collect();
    if paths.is_empty() {
        return POLICY.to_owned();
    }
    let paths: Vec<String> = paths.into_iter().collect();
    format!("{POLICY}; frame-src {}", paths.join(" "))
}

/// A page with [`POLICY`].
fn page(body: String) -> Response<Out> {
    page_under(POLICY, body)
}

/// A page with `policy`, which allows no script inside the page: the pages
/// have no import map ([`pages::asset`]). A policy that cannot be a header
/// leaves the page with [`POLICY`].
fn page_under(policy: &str, body: String) -> Response<Out> {
    let tag = tag_of(body.as_bytes());
    let policy = HeaderValue::from_str(policy).unwrap_or(HeaderValue::from_static(POLICY));
    let mut r = full(StatusCode::OK, "text/html; charset=utf-8", body);
    r.headers_mut()
        .insert(header::CONTENT_SECURITY_POLICY, policy);
    r.headers_mut().insert(header::ETAG, tag);
    r
}

/// A page's entity tag: a hash of its bytes, so `no-cache` costs a 304 and
/// no body while the page reads the same. The page is built per request, so
/// the tag comes from what was built, not from a version.
fn tag_of(body: &[u8]) -> HeaderValue {
    use base64::Engine;
    use sha2::Digest;
    let hash = sha2::Sha256::digest(body);
    let tag = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&hash[..16]);
    HeaderValue::from_str(&format!("\"{tag}\"")).unwrap_or(HeaderValue::from_static("\"\""))
}

/// Whether `if_none_match` names `tag`, by the weak comparison the header
/// takes (RFC 9110, 13.1.2): a proxy that compresses may mark it weak.
fn names_tag(if_none_match: &HeaderValue, tag: &HeaderValue) -> bool {
    let (Ok(list), Ok(tag)) = (if_none_match.to_str(), tag.to_str()) else {
        return false;
    };
    let tag = tag.trim_start_matches("W/");
    list.split(',')
        .map(str::trim)
        .any(|t| t == "*" || t.trim_start_matches("W/") == tag)
}

/// `r`, or a 304 with no body when it is a page the client already holds.
fn unless_held(if_none_match: Option<&HeaderValue>, r: Response<Out>) -> Response<Out> {
    let held = r.status() == StatusCode::OK
        && if_none_match
            .zip(r.headers().get(header::ETAG))
            .is_some_and(|(asked, tag)| names_tag(asked, tag));
    if !held {
        return r;
    }
    let (mut parts, _) = r.into_parts();
    parts.status = StatusCode::NOT_MODIFIED;
    parts.headers.remove(header::CONTENT_TYPE);
    Response::from_parts(parts, axum::body::Body::empty())
}

/// `s` as a JavaScript string, with nothing that could end the script.
fn js_string(s: &str) -> String {
    Value::from(s)
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
}

/// The annex door's [`settings::view::annex::APIS_HEADER`]'s value, `obeya=2.0,view-list=2.0,...`, from
/// [`wire::SERVED_APIS`] in its order.
pub(crate) fn served_apis() -> String {
    wire::SERVED_APIS
        .iter()
        .map(|(api, v)| format!("{api}={v}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// `POST /annex/<name>/take`: `seat`'s program trades a frame's code and its
/// verifier for a frame session.
async fn take<B>(app: &App, auth: &Auth, seat: Seat<'_>, req: Request<B>) -> Response<Out>
where
    B: Body<Data = Bytes> + Send + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(r) => return *r,
    };
    let Ok(v) = serde_json::from_slice::<Value>(&body) else {
        return error(StatusCode::BAD_REQUEST, "the body is not JSON");
    };
    let (Some(code), Some(verifier)) = (v["code"].as_str(), v["verifier"].as_str()) else {
        return error(
            StatusCode::BAD_REQUEST,
            "the body needs a code and a verifier",
        );
    };
    match app.frame_trade(auth, seat, code, verifier) {
        Some(id) => json_answer(StatusCode::OK, &json!({ "session": id })),
        None => error(
            StatusCode::UNAUTHORIZED,
            "the code is not one the workshop gave for this verifier, or it took too long",
        ),
    }
}

/// One annex's door, as [`App::door`] finds it.
struct Door<'a> {
    seat: Seat<'a>,
    /// What the shared `who` asks: whether the annex is on for a factory,
    /// and the sentence that says it is not.
    access: &'a dyn workshop_auth::Served,
    /// The factories it is on for.
    served: Vec<&'a str>,
    /// What an ask of the annex itself goes with: its key, where it is
    /// asked if this run was told, and the `Host` that names it there.
    key: &'a str,
    at: Option<std::net::SocketAddr>,
    authority: &'a str,
}

/// The pop-up's page that hands a program's frame its code: one inline
/// script, allowed by its hash alone, that posts the code to `origin` and
/// nowhere else. Never framed and never kept, since the code is in it.
fn frame_page(origin: &str, code: &str) -> Response<Out> {
    use base64::Engine;
    use sha2::Digest;
    let script = format!(
        "if(window.opener)window.opener.postMessage({{code:{}}},{});window.close();",
        js_string(code),
        js_string(origin)
    );
    let hash = base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(&script));
    let body = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <title>Signing in · tehas industry</title>\n</head>\n<body>\n\
         <p>Signed in. This window closes by itself.</p>\n<script>{script}</script>\n</body>\n</html>\n"
    );
    let policy = POLICY.replace("script-src 'self'", &format!("script-src 'sha256-{hash}'"));
    let Ok(policy) = HeaderValue::from_str(&policy) else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the page's policy is not a header",
        );
    };
    let mut r = full(StatusCode::OK, "text/html; charset=utf-8", body);
    r.headers_mut()
        .insert(header::CONTENT_SECURITY_POLICY, policy);
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

fn json_answer(status: StatusCode, v: &Value) -> Response<Out> {
    kit(site::json(status, v))
}

/// A refusal in the one error shape, RFC 9457 (#2093): `why` is its
/// title, and its kind the one Obeya's sentence names, else its status's.
fn error(status: StatusCode, why: &str) -> Response<Out> {
    problem(status, why, &())
}

/// The answer about a factory that is not here, to who asks beside the pages.
pub(crate) fn nothing_here() -> Response<Out> {
    error(StatusCode::NOT_FOUND, NOTHING_HERE)
}

/// [`error`] with the members of `extra` beside the named ones.
fn problem(status: StatusCode, why: &str, extra: &impl serde::Serialize) -> Response<Out> {
    answered(status, &problem_body(status, why, extra))
}

/// The body of [`problem`], for an answer built before it is sent: the
/// person acts' refusals are made by it too.
pub(crate) fn problem_body(
    status: StatusCode,
    why: &str,
    extra: &impl serde::Serialize,
) -> site::Problem {
    let kind = workshop_sync::obeya::refusal_kind(why)
        .or_else(|| annex_door::refusal_kind(why))
        .unwrap_or_else(|| site::kind_of(status));
    site::problem_body(status, kind, why, extra)
}

/// `v` as an answer of `status`: a refusal's body, a problem, goes as the
/// one error shape's content type.
fn answered(status: StatusCode, v: &impl serde::Serialize) -> Response<Out> {
    kit(site::answer(status, v))
}

/// An answer of the person acts, by its status: a status that is not one
/// answers `or`.
fn replied(status: u16, or: StatusCode, v: &impl serde::Serialize) -> Response<Out> {
    answered(StatusCode::from_u16(status).unwrap_or(or), v)
}

/// What a call path, and each of Obeya's routes, answers for a path that
/// names nothing.
const NOTHING_HERE: &str = "There is nothing here by that name.";

/// The plain 404 as a route a program calls answers it: a problem that
/// says [`NOTHING_HERE`] (#2093). A page keeps its plain "Not found.".
pub(crate) fn as_problem(r: Response<Out>) -> Response<Out> {
    let plain = r
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("text/plain"));
    if r.status() == StatusCode::NOT_FOUND && plain {
        return error(StatusCode::NOT_FOUND, NOTHING_HERE);
    }
    r
}

/// Whether a program calls `path`: one under `/api/`, or one that names a
/// `.json` file. Every other path is a page's.
fn call_path(path: &str) -> bool {
    path.starts_with("/api/") || path.split('/').any(|s| s.ends_with(".json"))
}

/// `error`, boxed: what a helper returns when it refuses the request.
fn refuse(status: StatusCode, why: &str) -> Box<Response<Out>> {
    Box::new(error(status, why))
}

/// What a call is told when there was no place to read the factory for it.
const BUSY: &str = ticket_chat::NO_PLACE;
/// The same for a press, which sent nothing.
const BUSY_UNSENT: &str =
    "There is no place to read the factory just now. Nothing was sent. Try again in a moment.";

/// There was no place to read a factory ([`FactoryReads`]). A view that lacks
/// what the read says is not shown for it: the caller is told to come again.
#[derive(Debug)]
struct Busy;

impl Busy {
    fn said(self) -> Box<Response<Out>> {
        untouched(StatusCode::SERVICE_UNAVAILABLE, BUSY)
    }

    fn unsent(self) -> Box<Response<Out>> {
        untouched(StatusCode::SERVICE_UNAVAILABLE, BUSY_UNSENT)
    }
}

/// What a view has of a read of the factory.
enum Drawn<T> {
    Read(T),
    /// It was asked and gave nothing.
    Unread,
    /// There was no place to ask it, or only so late that it could not answer in
    /// time. The view says so, and it is no answer to keep.
    NotAsked,
}

impl<T> Drawn<T> {
    fn of(kept: Option<T>) -> Drawn<T> {
        kept.map_or(Drawn::Unread, Drawn::Read)
    }

    fn is_not_asked(&self) -> bool {
        matches!(self, Drawn::NotAsked)
    }

    fn got(&self) -> Option<&T> {
        match self {
            Drawn::Read(got) => Some(got),
            Drawn::Unread | Drawn::NotAsked => None,
        }
    }

    fn read(self) -> Option<T> {
        match self {
            Drawn::Read(got) => Some(got),
            Drawn::Unread | Drawn::NotAsked => None,
        }
    }
}

/// One person's view of a ticket, and what it was made from.
struct TicketView {
    json: Value,
    issue: WorkItem,
    now_is: queue::ticket::Ticket,
    /// It says that there was no place to read the factory, for a part of it.
    lacks: bool,
    /// The factory's status and the ticket's history, where they were read.
    status: Option<factory_api::Status>,
    history: Option<Lines>,
}

/// What a read of the question ticket `n` of `f` waits on says for its page.
fn asked_of(
    f: &str,
    n: u64,
    read: Result<factory_api::factory::QuestionOutcome, Unread>,
) -> Result<ticket_chat::Asked, Busy> {
    match read {
        Ok(q) => Ok(ticket_chat::Asked::Read(q)),
        Err(Unread::Busy) => Err(Busy),
        Err(Unread::NotAsked | Unread::Waited) => Ok(ticket_chat::Asked::NoPlace),
        Err(Unread::Late) => Ok(ticket_chat::Asked::Unread),
        Err(Unread::Failed(e)) => {
            eprintln!("industry-workshop: {f} #{n}: tehas question: {e}");
            Ok(ticket_chat::Asked::Unread)
        }
    }
}

/// What a view says before the first read of its milestones.
fn not_read_yet() -> String {
    format!("{} has not been read yet", port_site::entry::label())
}

/// What a move of the queue is told before the queue's first read.
fn queue_not_read_yet() -> String {
    format!(
        "The queue has not been read from {} yet. Try again in a minute.",
        port_site::entry::label()
    )
}

/// A refused answer as an event's data: its status, and its problem's
/// title under `error`, or what the status says when the answer holds
/// none.
async fn refusal(r: Response<Out>) -> Value {
    let status = r.status().as_u16();
    let body = r
        .into_body()
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    let error = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| v["title"].as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("The server answered {status}."));
    json!({ "status": status, "error": error })
}

/// A 303 to `to`, with the cookies to set.
fn redirect(to: &str, cookies: &[String]) -> Response<Out> {
    let mut r = full(StatusCode::SEE_OTHER, "text/plain; charset=utf-8", "");
    if let Ok(v) = HeaderValue::from_str(to) {
        r.headers_mut().insert(header::LOCATION, v);
    }
    for c in cookies.iter().filter_map(|c| HeaderValue::from_str(c).ok()) {
        r.headers_mut().append(header::SET_COOKIE, c);
    }
    r
}

fn not_found() -> Response<Out> {
    kit(site::not_found())
}

/// The first letter in lower case, so a note from `queue::describe` reads
/// after a name: "Viewer 1 moved #9 ...".
fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().chain(c).collect(),
        None => String::new(),
    }
}

/// An SSE body fed from a channel: the stream's task writes, hyper reads.
/// When the window goes, hyper drops this and the task sees the channel
/// closed.
struct Sse(mpsc::Receiver<Bytes>);

/// The answer past a number of the workshop's own.
fn try_again(why: &str) -> Response<Out> {
    let mut r = error(StatusCode::SERVICE_UNAVAILABLE, why);
    r.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("5"));
    r
}

impl Body for Sse {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: StdPin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0.poll_recv(cx).map(|b| b.map(|b| Ok(Frame::data(b))))
    }
}

/// Sends what of the ticket page's view `v` changed since `sent`: each
/// part the server renders, as HTML. Nothing when nothing changed. Err when
/// the stream closed.
async fn send_view(
    tx: &mpsc::Sender<Bytes>,
    sent: &Mutex<ticket_parts::Sent>,
    v: &Value,
) -> Result<(), ()> {
    let events = lock(sent).changed(v);
    for (name, data) in events {
        tx.send(event(name, None, &data)).await.map_err(|_| ())?;
    }
    Ok(())
}

/// [`ticket_chat::still_shown`] as the answer of a press, before it sends
/// anything.
fn still_shown(shown: Option<u64>, asked: &ticket_chat::Asked) -> Result<(), Box<Response<Out>>> {
    use ticket_chat::NotShown;
    ticket_chat::still_shown(shown, asked).map_err(|why| match why {
        NotShown::Changed(why) => refuse(StatusCode::CONFLICT, why),
        NotShown::Unread => refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            ticket_chat::QUESTION_UNREAD,
        ),
    })
}

/// A press's answer on the ticket page: the page's view as it is now, with
/// its parts as the server renders them, which the page puts in place.
fn pressed(mut v: Value) -> Response<Out> {
    v["parts"] = ticket_parts::parts_json(&v);
    json_answer(StatusCode::OK, &v)
}

/// One server-sent event: its `id` when it has one, its name and its data.
/// The one place a stream's message is framed. `data` is JSON as serde_json
/// writes it, with no newline, so it is one line; an id holds none either.
fn event(name: &str, id: Option<&str>, data: &dyn std::fmt::Display) -> Bytes {
    let id = id.map(|i| format!("id: {i}\n")).unwrap_or_default();
    Bytes::from(format!("{id}event: {name}\ndata: {data}\n\n"))
}

/// What a stream says when it looks at the board.
enum Tick {
    /// It is over.
    End,
    Send(Bytes),
    /// A live line came and there is nothing to say of it: a comment.
    Nothing,
    /// None came: a comment, once in a while.
    Quiet,
}

impl Tick {
    fn of(block: Option<Bytes>) -> Tick {
        block.map_or(Tick::Nothing, Tick::Send)
    }
}

/// The blocks that move each second: requests in flight and the graph.
fn second((flight, graph): (String, String)) -> Bytes {
    event("second", None, &json!({ "flight": flight, "html": graph }))
}

/// The token use as [`App::usage_kept`] found it.
struct UsageKept {
    /// The gate's last answer that read, and how old it is.
    read: Option<(ui::TokenUse, i64)>,
    book: ui::spent::Book,
    failed: Option<Failure>,
    live: Option<Arc<ui::spent::LiveLine>>,
}

/// The landing page, of what its reader may see.
fn landing(seen: &Seen, domain: Option<&str>) -> Response<Out> {
    let at = seen.at();
    let status = seen.status();
    // A status the pages cannot read is drawn as one not read yet.
    let drawn = status.as_ref().and_then(|s| {
        s.drawn()
            .map_err(|e| eprintln!("industry-workshop: {e}"))
            .ok()
    });
    let known = seen.known();
    let chat: Vec<String> = seen.tabs();
    let site = seen.landing_site();
    let shell = seen.bar();
    let policy = shell_policy(&shell);
    let opts = pages::Landing {
        now: at,
        domain: domain.map(str::to_owned),
        usage: seen.usage_view(|view, _| usage::section(view)),
        activity: match seen.none() {
            true => String::new(),
            false => activity_panel::section(
                &ui::activity(&seen.activity()),
                &known.factories,
                &ui::ticket_links(site, &known),
                at,
            ),
        },
        login: seen.login(),
        line: status.as_ref().map(|s| ui::line_rows(&s.view, at)),
        annexes: seen.rooms(),
        shell: Some(shell),
    };
    let page = pages::landing(drawn.as_ref(), &ui::known(&known), &chat, &opts);
    page_under(&policy, page)
}

/// The chat's tabs, of those its reader may see.
pub(crate) fn factories(seen: &Seen) -> Response<Out> {
    match seen.factories() {
        Ok(tabs) => json_answer(StatusCode::OK, &json!(tabs)),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

/// The App as the passes reach it ([`workshop_sync::Hub`]): each call is the
/// App's own.
impl workshop_sync::Hub for App {
    fn board(&self) -> &Board {
        App::board(self)
    }
    fn note(&self, factory: &str, text: &str) {
        App::note(self, factory, text);
    }
    fn synced<'a>(
        &'a self,
        factory: &'a str,
        view: View,
        next: Vec<u64>,
        read_at: i64,
    ) -> Fut<'a, ()> {
        Box::pin(App::synced_at(self, factory, view, next, read_at))
    }
    fn set_status(&self, status: Status) {
        App::set_status(self, status);
    }
    fn set_usage(&self, answer: wire::Answer, at: i64) -> Result<(), String> {
        App::set_usage(self, answer, at)
    }
    fn milestones_wanted(&self, factory: &str) -> Option<Arc<Notify>> {
        App::milestones_wanted(self, factory)
    }
    fn milestones_read(&self, factory: &str, read: Result<milestones::View, String>) {
        App::milestones_read(self, factory, read);
    }
    fn lineup(&self, f: &str) -> Option<milestones::Lineup> {
        App::lineup(self, f)
    }
    fn refilled(&self, f: &str, r: milestones::Refilled) {
        App::refilled(self, f, r);
    }
    fn tickets_changed(&self, f: &str, issues: &[u64]) {
        App::tickets_changed(self, f, issues);
    }
}

/// The factory a factory site's door named, put on the request for the
/// route table. Never read from the wire (#2090).
#[derive(Clone)]
struct FactorySite(String);

/// The peer address of the connection a request came in on, put on the
/// request by the accept loop, before the gate's layer and every table.
/// The gate's millwright exemption and the queue arm's millwright rule
/// read it. The door's own, set at the accept, never read from the wire
/// (#2090, as `FactorySite`).
#[derive(Clone, Copy)]
struct Peer(SocketAddr);

/// Whether `n` is a ticket number: digits, and at least one.
fn digits(n: &str) -> bool {
    !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
}

/// Whether the chat and landing tables answer `path`: health or a file the
/// pages load. The door asks only for these, and the old arms below stay
/// for the rest. It lives outside `handle` because the reader of the public
/// list reads `handle`'s comparisons as routes: only the arms may name one
/// (#2090).
fn asked_of_table(path: &str) -> bool {
    path == "/health" || pages::asset(path).is_some()
}

/// Whether the factory table answers `path`: the bridge file, or one of
/// the two ticket links with a plain digits number, as the raw path
/// came. A spelling the old dispatcher did not answer as one of these,
/// percent-encoded or doubled, never reaches the table: it keeps the
/// old answer, and the table never decodes one (#2090, read 1 of #2146).
/// It lives outside `handle` for the same reader as `asked_of_table`.
fn factory_asked_of_table(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/host/") else {
        return false;
    };
    if rest == "bridge.json" {
        return true;
    }
    match rest
        .strip_prefix("obeya/ticket/")
        .or_else(|| rest.strip_prefix("ticket/"))
    {
        Some(n) => digits(n),
        None => false,
    }
}

/// The landing table's shapes, each written once (#2163): the consult
/// admits exactly these, the table registers exactly these, and each arm
/// matches the raw path against the shape it answers. `{name}` stands for
/// one non-empty segment as the door sent it.
const P_LANDING: &str = "/";
const P_USAGE_JSON: &str = "/usage.json";
const P_LIVE: &str = "/live";
const P_FACTORY_PAGE: &str = "/factory/{name}";
const P_MILESTONES: &str = "/factory/{name}/milestones";
const P_MILESTONES_JSON: &str = "/factory/{name}/milestones.json";
const P_RELEASES: &str = "/factory/{name}/releases";
const P_RELEASES_JSON: &str = "/factory/{name}/releases.json";
const P_SIGNIN: &str = "/signin";
const P_ROOM: &str = "/room";
const P_CHAT: &str = "/chat";
const P_CHAT_TAIL: &str = "/chat/{name}";
/// A factory's ticket page inside the shell (#2098, spec 5's table): the
/// factory's name, then the issue's number.
const P_SHELL_TICKET: &str = "/f/{name}/t/{n}";
/// A view an annex's embedded plugin opens as a page (#2587, spec 5's
/// table): the annex, then the view's id.
const P_VIEW_PAGE: &str = "/v/{part}/{view}";

/// The `{name}` that `path` binds where it has the shape `pattern`, and
/// `None` where it has another: the raw segments as `site::segments`
/// splits them, equal except that `{x}` stands for one non-empty
/// segment. A shape with no `{x}` binds nothing and answers `Some("")`.
/// The consult asks this for every shape and the arms for their own, so
/// the consts above are the one owner of the landing shapes (#2163).
/// Nothing decodes: the answers go on the raw segments, as `handle` had
/// them (#2090, read 1 of #2146).
fn landing_shape<'a>(path: &'a str, pattern: &str) -> Option<&'a str> {
    landing_binds(path, pattern).map(|b| b.last().copied().unwrap_or(""))
}

/// Every `{x}` that `path` binds where it has the shape `pattern`, in
/// order, as [`landing_shape`] reads them: the raw segments, each one
/// non-empty, nothing decoded. A shape with two names, the shell's
/// ticket page (`P_SHELL_TICKET`), reads both here.
fn landing_binds<'a>(path: &'a str, pattern: &str) -> Option<Vec<&'a str>> {
    let got = site::segments(path);
    let want = site::segments(pattern);
    if got.len() != want.len() {
        return None;
    }
    let mut binds = Vec::new();
    for (seg, want) in got.iter().zip(&want) {
        match want.strip_prefix('{').and_then(|w| w.strip_suffix('}')) {
            Some(_) if !seg.is_empty() => binds.push(*seg),
            None if want == seg => {}
            _ => return None,
        }
    }
    Some(binds)
}

/// The shell's address of ticket `n` of factory `f` on the landing site
/// (#2098, spec 5's table), written from its shape, `P_SHELL_TICKET`,
/// the one owner of the spelling. An empty `n` is the address without
/// its number, which the queue's links end with.
pub(crate) fn shell_ticket_path(f: &str, n: &str) -> String {
    P_SHELL_TICKET.replace("{name}", f).replace("{n}", n)
}

/// The part the core's own menu items sort as in a tie (spec 7.2.1, N3):
/// the program's own name, compared like any part's, so a part's view at
/// a core item's number sorts before the core's item or after it by its
/// part's name alone, never by a rule only the core has.
pub(crate) const CORE_PART: &str = "industry";

/// When a core menu item is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CoreShown {
    /// On every page.
    Always,
    /// While no one is signed in.
    SignedOut,
    /// Once someone is signed in, one entry per factory, all at the
    /// item's number in the order given.
    EachFactory,
    /// Once someone is signed in, one entry per factory that offers the
    /// page, in the order given: where [`shell_entries`]'s `offers` names
    /// a site for that factory and offer.
    EachFactoryOffering(Offer),
    /// Never: a number the `view-list` 2.0 record holds, which a removal
    /// would move to its next major. The removed ticket wizard's "New
    /// ticket" keeps 700 so (#2745). Deprecated: for removal in v3.0, with
    /// the record's next major.
    Held,
}

/// A page a factory may offer, which a core menu item leads to only for
/// the factories that have it (#2104).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Offer {
    /// The read-only Releases view: a factory with milestones.
    Releases,
}

/// The site an offered page is on: the landing site, under the bar's own
/// prefix.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum OfferedAt {
    Landing,
}

/// One of the core's menu items: its id (the tie's second key), the name
/// spec 7.2.1 lists it by, its number, its path on its site (`{name}` a
/// factory's; the landing site's but for an offered page on another
/// origin) and when it is drawn.
pub(crate) struct CoreItem {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    pub(crate) order: u64,
    pub(crate) at: &'static str,
    pub(crate) shown: CoreShown,
}

/// The core's own menu items and their numbers (spec 7.2.1, N2): the
/// hundreds, so a part slots between them. Spec 7.2.1 lists the same
/// numbers, a test holds the two equal, and they change only in the
/// `view-list` API's major.
pub(crate) const CORE_MENU: [CoreItem; 7] = [
    CoreItem {
        id: "industry",
        name: "Industry",
        order: 100,
        at: P_LANDING,
        shown: CoreShown::Always,
    },
    CoreItem {
        id: "signin",
        name: "Sign in",
        order: 200,
        at: P_SIGNIN,
        shown: CoreShown::SignedOut,
    },
    CoreItem {
        id: "chat",
        name: "Chat",
        order: 300,
        at: P_CHAT,
        shown: CoreShown::Always,
    },
    CoreItem {
        id: "factories",
        name: "The factories",
        order: 400,
        at: P_FACTORY_PAGE,
        shown: CoreShown::EachFactory,
    },
    CoreItem {
        id: "room",
        name: "Room",
        order: 500,
        at: P_ROOM,
        shown: CoreShown::Always,
    },
    CoreItem {
        id: "releases",
        name: RELEASES_LABEL,
        order: 600,
        at: P_RELEASES,
        shown: CoreShown::EachFactoryOffering(Offer::Releases),
    },
    CoreItem {
        id: "new-ticket",
        name: "New ticket",
        order: 700,
        at: "",
        shown: CoreShown::Held,
    },
];

/// A part's view that gives a factory its own Releases view (#2491): the
/// part, its id, the label and address it draws, and the factory whose
/// Releases page its link is. The claim is made by the link alone, the
/// address of that page on the landing site, so a part's plain title
/// cannot hide a repeated item from the bar.
struct ReleasesClaim<'k> {
    order: u64,
    part: &'k str,
    id: &'k str,
    factory: &'k str,
    title: &'k str,
    at: String,
}

/// The shell bar's menu for the page at `path` (#2098, spec 7.2), in the
/// order it is drawn: the core's items of [`CORE_MENU`] (Industry, Sign in
/// while no one is signed in, Chat, each factory once someone is signed
/// in, the room's entry, plain and not available until #2103, and, once
/// someone is signed in, Releases for each factory that offers it, #2104)
/// and the kept lists' menu views, as one run by number. `path` is the page's own path on its site, and
/// an entry is marked current where its path is that one (Chat for every
/// tab under it). `prefix` is empty on the landing site and the landing's
/// origin on the chat's and a factory's host, where the menu's pages live
/// on the landing site; every entry carries it.
///
/// `offers` says where factory `f` offers a page ([`Offer`]), or None
/// where it has none: an item shown [`CoreShown::EachFactoryOffering`] is
/// drawn for each factory that has its page, labelled by the item's name
/// where one factory has it and by the factory and the name where more
/// do. A page on another origin carries that origin and not `prefix`, and
/// is never the page drawn.
///
/// `kept` is every part's kept views, each with the part whose list names
/// it. The core's items and the views of all the parts are sorted once,
/// by `order`, a tie by part ([`CORE_PART`] for the core's) and then id,
/// compared as plain text in byte order (spec 7.2.1, N3), so the run is
/// the same on every reload and every host; the title is not part of the
/// order. A part never moves a core item (spec 7.2.1 rule 1): a view whose
/// label and link equal a core entry's is left out wherever it would sort,
/// and of two equal views the first in the run is drawn. The core's
/// Releases is drawn once for each factory: a part's view whose link is a
/// factory's Releases address is that factory's Releases view, whatever it
/// is titled, and it replaces the core's item for that factory alone,
/// drawn at the core's number, one per factory and of several the first in
/// the run. The bar decides a repeated Releases by that role, never by
/// label and link, so no factory's Releases is drawn twice or dropped
/// (#2491).
///
/// A kept view is drawn only where a person is signed in and the page is
/// not the sign-in's: every audience a list names (`for`) is a signed-in
/// one, and the source checks again (spec 7.2 rule 5). It is a link only
/// when it is a surface of the landing site: a same-site path
/// ([`same_site_path`]). A plugin's view a list names, or a path that
/// would lead off the site, is left out: a plant's list keeps its
/// surfaces only (#2528).
///
/// `plugins` are the views of the annexes' embedded plugins, read from
/// the manifests in the copies industry vouched for
/// ([`view_lists::vouched`]), never from a plant's list. Each is drawn
/// where a kept view would be, by its own number, as the element
/// `<tehas-plugin-view>` that frames it on its annex's view site, read
/// only: the page gives it no driver, so every press is refused. A
/// plugin's label names it; where a plugin has several views, the view's
/// id follows.
fn shell_entries<'a>(
    path: &str,
    login: Option<&str>,
    prefix: &str,
    factories: impl IntoIterator<Item = &'a str>,
    offers: &dyn Fn(&str, Offer) -> Option<OfferedAt>,
    kept: &[(String, wire::view_list::View)],
    plugins: &[view_lists::PluginView],
) -> Vec<pages::MenuEntry> {
    let factories: Vec<&str> = factories.into_iter().collect();
    // A kept view's address on the page it is drawn: `{factory}` reads as
    // the first factory, as every kept list has done.
    let kept_at = |v: &wire::view_list::View| -> Option<String> {
        match (v.source.path.contains("{factory}"), factories.first()) {
            (false, _) => Some(v.source.path.clone()),
            (true, Some(f)) => Some(v.source.path.replace("{factory}", f)),
            (true, None) => None,
        }
    };
    // The parts that give a factory its own Releases view: a kept menu
    // surface whose address is the Releases page of a factory the core
    // draws one for. The first by number, part and id claims the factory,
    // as the run sorts them, and its view stands in the core's place for
    // that factory alone (#2491).
    let mut claims: Vec<ReleasesClaim> = Vec::new();
    if login.is_some() {
        for (part, v) in kept {
            if v.place.kind != wire::view_list::PlaceKind::Menu
                || v.source.kind != wire::view_list::SourceKind::Surface
            {
                continue;
            }
            let Some(at) = kept_at(v) else {
                continue;
            };
            if !same_site_path(&at) {
                continue;
            }
            if let Some(f) = factories.iter().copied().find(|f| {
                offers(f, Offer::Releases).is_some() && at == P_RELEASES.replace("{name}", f)
            }) {
                claims.push(ReleasesClaim {
                    order: v.place.order,
                    part,
                    id: &v.id,
                    factory: f,
                    title: &v.title,
                    at,
                });
            }
        }
        claims.sort_by(|a, b| {
            (a.order, a.part.as_bytes(), a.id.as_bytes()).cmp(&(
                b.order,
                b.part.as_bytes(),
                b.id.as_bytes(),
            ))
        });
        claims.dedup_by(|a, b| a.factory == b.factory);
    }
    // Every entry the bar may draw, keyed for the one sort: order, part,
    // id, then the label, the path on the landing site or the full address
    // on another origin, whether it is on the landing site, and the
    // plugin's view it frames, if it is one.
    let mut run: Vec<Run> = Vec::new();
    for item in &CORE_MENU {
        let key = (item.order, CORE_PART, item.id);
        match item.shown {
            CoreShown::Always => {}
            CoreShown::SignedOut if login.is_none() => {}
            CoreShown::SignedOut | CoreShown::Held => continue,
            // The factories are signed-in content: a signed-out page, the
            // gate's sign-in among them, names none of them.
            CoreShown::EachFactory => {
                if login.is_some() {
                    for f in &factories {
                        run.push((
                            key.0,
                            key.1,
                            key.2.into(),
                            (*f).to_owned(),
                            item.at.replace("{name}", f),
                            true,
                            None,
                        ));
                    }
                }
                continue;
            }
            CoreShown::EachFactoryOffering(offer) => {
                if login.is_none() {
                    continue;
                }
                let having: Vec<(&str, OfferedAt)> = factories
                    .iter()
                    .filter_map(|f| offers(f, offer).map(|at| (*f, at)))
                    .collect();
                let several = having.len() > 1;
                for (f, at) in having {
                    // A part's own Releases view stands in the core's
                    // place for its factory alone: label and link its
                    // own, at the core's number (#2491).
                    let claim = match offer {
                        Offer::Releases => claims.iter().find(|c| c.factory == f),
                    };
                    let (label, path) = match claim {
                        Some(c) => (c.title.to_owned(), c.at.clone()),
                        None => {
                            let label = if several {
                                format!("{f} · {}", item.name)
                            } else {
                                item.name.to_owned()
                            };
                            (label, item.at.replace("{name}", f))
                        }
                    };
                    let (at, here) = match at {
                        OfferedAt::Landing => (path, true),
                    };
                    run.push((key.0, key.1, key.2.into(), label, at, here, None));
                }
                continue;
            }
        }
        run.push((
            key.0,
            key.1,
            key.2.into(),
            item.name.to_owned(),
            item.at.to_owned(),
            true,
            None,
        ));
    }
    let core = run.len();
    if login.is_some() && path != P_SIGNIN {
        for (part, v) in kept {
            if v.place.kind != wire::view_list::PlaceKind::Menu
                || v.source.kind != wire::view_list::SourceKind::Surface
            {
                continue;
            }
            let Some(at) = kept_at(v) else {
                continue;
            };
            if !same_site_path(&at) {
                continue;
            }
            // A view that is some factory's Releases view is drawn in the
            // core's place for it, once: the rest of its kind are left
            // out, whether they claimed it or not (#2491). A factory the
            // core draws no Releases for has no place to stand in, and
            // its view is an ordinary one.
            if claims.iter().any(|c| c.at == at) {
                continue;
            }
            if run[..core].iter().any(|c| c.3 == v.title && c.4 == at) {
                continue;
            }
            run.push((
                v.place.order,
                part,
                v.id.as_str().into(),
                v.title.clone(),
                at,
                true,
                None,
            ));
        }
        for p in plugins {
            let several = plugins
                .iter()
                .filter(|q| q.annex == p.annex && q.plugin == p.plugin)
                .count()
                > 1;
            let label = if several {
                format!("{} · {}", p.label, p.id)
            } else {
                p.label.clone()
            };
            let src = p.src();
            let frame = pages::PluginFrame {
                name: p.plugin.clone(),
                origin: p.origin.clone(),
                version: p.version.clone(),
                src: src.clone(),
                annex: p.annex.clone(),
                view: p.id.clone(),
            };
            // The plugin's name is in the key before the view's id, so two
            // plugins of one annex that name a view alike keep one order
            // and are both drawn.
            let key = format!("{}/{}", p.plugin, p.id);
            run.push((
                p.order,
                &p.annex,
                key.into(),
                label,
                src,
                false,
                Some(frame),
            ));
        }
    }
    // Stable, so the factories keep the order given within their run.
    run.sort_by(|a, b| {
        (a.0, a.1.as_bytes(), a.2.as_bytes()).cmp(&(b.0, b.1.as_bytes(), b.2.as_bytes()))
    });
    let mut entries: Vec<pages::MenuEntry> = Vec::new();
    for (_, part, _, label, at, here, view) in run {
        let href = if here {
            format!("{prefix}{at}")
        } else {
            at.clone()
        };
        if entries.iter().any(|e| e.label == label && e.href == href) {
            continue;
        }
        // A part's own Releases view stands in the core's place.
        let annex = match part {
            CORE_PART => claims
                .iter()
                .find(|c| c.title == label && c.at == at)
                .map(|c| c.part),
            _ => Some(part),
        };
        let current = here && (path == at || (at == P_CHAT && path.starts_with("/chat/")));
        entries.push(pages::MenuEntry {
            label,
            href,
            current,
            annex: annex.map(str::to_owned),
            view,
        });
    }
    entries
}

/// One entry of the bar's run before its sort: order, part, id (a plugin
/// view's is its plugin's name and its id), label, address, whether it is
/// on the landing site, and the plugin's view it frames (#2528).
type Run<'k> = (
    u64,
    &'k str,
    std::borrow::Cow<'k, str>,
    String,
    String,
    bool,
    Option<pages::PluginFrame>,
);

/// Whether `p` is an absolute path of the site it is drawn on and nothing
/// more: it starts with one `/`, so it names no scheme and no other host
/// (`//host`), and holds no backslash, which a browser reads as a slash,
/// and no control character, which a browser strips from a link (so
/// `/\t/host` would become `//host`).
fn same_site_path(p: &str) -> bool {
    p.starts_with('/')
        && !p.starts_with("//")
        && !p.contains('\\')
        && !p.chars().any(char::is_control)
}

/// Whether the landing table answers `method` and `path`: the page, the
/// usage file, the stream, and the factory's page and its four tails. It
/// is asked only in these shapes and with the method each one takes, as
/// the raw path came: a doubled or trailing slash, an empty name, or a
/// method the old match did not answer with, keeps the old path, and the
/// table never decodes one (#2090, as `factory_asked_of_table`). It lives
/// outside `handle` for the same reader as `asked_of_table`.
fn landing_asked_of_table(method: &Method, path: &str) -> bool {
    *method == Method::GET
        && [
            P_LANDING,
            P_USAGE_JSON,
            P_LIVE,
            P_FACTORY_PAGE,
            P_MILESTONES,
            P_MILESTONES_JSON,
            P_RELEASES,
            P_RELEASES_JSON,
            P_SIGNIN,
            P_ROOM,
            P_CHAT,
            P_CHAT_TAIL,
            P_SHELL_TICKET,
            P_VIEW_PAGE,
        ]
        .iter()
        .any(|shape| landing_shape(path, shape).is_some())
}

/// Whether the chat table answers `method` and `path`: every shape of the
/// chat family, as the raw path came. Where the old match took a method,
/// the consult takes it too; where it took any, every method is admitted,
/// because both roads ask `chat_data` and it holds the answers either way
/// (#2090, as the two readers above). An empty segment keeps the old
/// answer, and percent and dot spellings are refused before the ask. It
/// decides only which road asks `App::chat_data`: the table's one arm
/// handler, or the old path directly.
fn chat_asked_of_table(method: &Method, path: &str) -> bool {
    let parts = site::segments(path);
    let get = *method == Method::GET;
    match parts.as_slice() {
        [""] => get,
        ["api", "factories"] => get,
        [f, "ticket", n] => get && !f.is_empty() && !n.is_empty(),
        ["api", f, "ticket", n] => get && !f.is_empty() && !n.is_empty(),
        ["api", f, "ticket", n, rest] => !f.is_empty() && !n.is_empty() && !rest.is_empty(),
        ["api", f, "messages"] => *method == Method::POST && !f.is_empty(),
        ["api", f, "messages", id] => get && !f.is_empty() && !id.is_empty(),
        ["api", f, rest] => !f.is_empty() && !rest.is_empty(),
        _ => false,
    }
}

/// The chat and landing sites' table: health and the files the pages load
/// (#2090, steps 1-2). Everything else stays on the dispatcher until its
/// own step. The door asks it only for these paths and only with `GET`,
/// as the health route says; its arms check the method again, as every
/// arm does.
fn site_router() -> Router<Arc<App>> {
    Router::new()
        .route("/health", get(h_health))
        .fallback(h_asset)
}

/// The files a host site serves: the ticket page's, and those that its bar
/// names: the script that looks again while something may be missing, and the
/// two of a framed view, with what they import. It goes once
/// [`pages::ticket_asset`] knows the bar's files too.
fn host_site_file(path: &str) -> Option<(&'static str, &'static [u8])> {
    use ui::assets::{
        PAGE_SEEN_JS_IMPORTS, PLUGIN_VIEW_JS, SHELL_RELAY_WIRE_JS, SHELL_RELAY_WIRE_JS_IMPORTS,
    };
    let of_the_bar = ["/page-seen.js", PLUGIN_VIEW_JS, SHELL_RELAY_WIRE_JS].contains(&path)
        || PAGE_SEEN_JS_IMPORTS.contains(&path)
        || SHELL_RELAY_WIRE_JS_IMPORTS.contains(&path);
    pages::ticket_asset(path).or_else(|| of_the_bar.then(|| pages::asset(path))?)
}

/// A host site's table: the ticket page's files, which need no session
/// (#2090). The door asks it only for a file `host_site_file` knows,
/// and the fallback reads it there again.
fn host_router() -> Router<Arc<App>> {
    Router::new().fallback(h_ticket_asset)
}

/// A factory site's table: its three answers, none of which reads or sets
/// a session (#816, #2090). Which factory the site is rides the request's
/// extensions, set at the door.
fn factory_router() -> Router<Arc<App>> {
    Router::new()
        .route("/host/bridge.json", any(h_bridge))
        .route("/host/obeya/ticket/{n}", any(h_obeya_link))
        .route("/host/ticket/{n}", any(h_host_link))
        .fallback(|| async { not_found() })
}

/// The landing site's table: the page, the usage file, the stream, and
/// the factory's page with its four static tails (#2090, step 3). The
/// patterns are the consts above, the one owner of the shapes (#2163).
/// No shape overlaps another, which is why this site can use exact
/// patterns where the chat cannot. The door asks it only in the shapes
/// and with the method `landing_asked_of_table` admits, and the fallback
/// answers nothing the old path would not have.
fn landing_router() -> Router<Arc<App>> {
    Router::new()
        .route(P_LANDING, get(h_landing))
        .route(P_SIGNIN, get(h_shell_signin))
        .route(P_ROOM, get(h_room))
        .route(P_CHAT, get(h_chat_redirect))
        .route(P_CHAT_TAIL, get(h_chat_redirect))
        .route(P_USAGE_JSON, get(h_usage_json))
        .route(P_LIVE, get(h_landing_live))
        .route(P_FACTORY_PAGE, get(h_factory_page))
        .route(P_MILESTONES, get(h_milestones_page))
        .route(P_MILESTONES_JSON, get(h_milestones_json))
        .route(P_RELEASES, get(h_releases_page))
        .route(P_RELEASES_JSON, get(h_releases_json))
        .route(P_SHELL_TICKET, get(h_shell_ticket))
        .route(P_VIEW_PAGE, get(h_view_page))
        .fallback(|| async { not_found() })
}

/// The chat's table: one fallback, no patterns. The chat family cannot be
/// written as matchit patterns, because the old match answers first and
/// matchit cannot keep that order: three segments `/{f}/ticket/{n}`
/// overlap `/api/{f}/{rest}` when a factory is named `api`, and `POST
/// /api/{f}/messages` is one `/api/{f}/{rest}` too. So the table
/// resolves nothing and its one arm handler asks `App::chat_data`, the
/// method that owns the family, its order and its answers, as
/// `host_router` is fallback-only for its files (#2090).
fn chat_router() -> Router<Arc<App>> {
    Router::new().fallback(h_chat_data)
}

/// The sign-in's table, the gate's other half (#2090): each of the six
/// routes once, with the method it ever answered, and every other
/// `/auth` spelling and method to the tail: a registered path asked with
/// another method reaches `h_auth_other` and the tail, not a 405, as the
/// old `gate`'s match and its fall-through answered them (read 1 of
/// #2146, the signed-out pins). Only `/auth/frame` is public, as the old
/// gate's source said.
fn auth_router() -> Router<Arc<App>> {
    Router::new()
        .route(
            "/auth/take",
            get(h_take).head(h_auth_other).fallback(h_auth_other),
        )
        .route("/auth/signout", post(h_signout).fallback(h_auth_other))
        .route(
            "/auth/frame",
            get(h_frame).head(h_auth_other).fallback(h_auth_other),
        )
        .route(
            "/auth/pass",
            get(h_pass).head(h_auth_other).fallback(h_auth_other),
        )
        .route(
            "/auth/signin",
            get(h_signin).head(h_auth_other).fallback(h_auth_other),
        )
        .route(
            "/auth/callback",
            get(h_callback).head(h_auth_other).fallback(h_auth_other),
        )
        .route("/auth", any(h_auth_other))
        .route("/auth/{*rest}", any(h_auth_other))
}

/// The door's layer: the gate's own table (`gate_check`), asked before
/// the sign-in's arms and the dispatcher. The table answers headers alone;
/// the sign-in's arms, the ones that wait on GitHub, live in `auth_router`
/// and the dispatcher below it (#2090). The table passed the request, the
/// read gate of #2943 is next: the one that asks GitHub whether a factory's
/// page may answer for the person asking it, the way the Obeya gate does.
async fn gate_layer(State(app): State<Arc<App>>, req: AxumRequest, next: Next) -> Response<Out> {
    match app.gate_check(&req).or_else(|| app.check_named(&req)) {
        Some(r) => r,
        // The millwright's own queue read keeps its door: a program with
        // no session, which the gate's table already exempted (#2943).
        None if app.millwright_queue(&req) => next.run(req).await,
        None => {
            // The read gate is asked before the tables: the gate's future
            // waits on GitHub, so the parts it reads are handed over
            // owned, the body's handle staying with the door (#2943).
            let headers = req.headers().clone();
            let path = req.uri().path().to_owned();
            let query = req.uri().query().unwrap_or("").to_owned();
            let method = req.method().clone();
            let from = caller::came(req.extensions());
            let gate = app.page_gate(headers.clone(), path.clone(), query, method, from);
            match gate.await {
                Some(r) => r,
                None => match app.whole(req).await {
                    Ok(req) => app.held(next.run(req).await, &headers, &path, from),
                    Err(refused) => *refused,
                },
            }
        }
    }
}

/// The door's fallback: the dispatcher, asked only after the gate's
/// layer, the sign-in's arms and their fallbacks have had their turn.
async fn h_dispatch(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    app.fallback(req).await
}

/// What the sign-in's arms and the tail read of a request, once each
/// handler asks: the site the `Host` names, the raw path and query as
/// they came, and the sign-in. `gate_ctx` answers None where there is
/// nothing to gate, which the dispatcher alone answers.
struct GateCtx {
    auth: Arc<Auth>,
    site: Site,
    path: String,
    query: String,
    from: Option<auth::Caller>,
}

/// `/auth/take`: GitHub's code traded for the site's session, on the
/// chat site and on a host site, each with its own cookie, as the old
/// gate's two arms answered it. Another site falls to the tail.
async fn h_take(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let Some(ctx) = app.gate_ctx(&req) else {
        return app.fallback(req).await;
    };
    if !matches!(ctx.site, Site::Chat | Site::Host(_)) {
        return app.gate_after_arms(&ctx, req).await;
    }
    let here = match app.tail_here(&ctx.auth, &ctx.site) {
        Some(h) => h,
        None => return app.gate_after_arms(&ctx, req).await,
    };
    let cookie = cookies(req.headers());
    let cookie = cookie.as_deref();
    let code = param(&ctx.query, "code").unwrap_or("");
    match ctx.auth.take(&here, code, cookie, now()) {
        Ok((id, back)) => redirect(
            &format!("{here}{back}"),
            &[auth::set_cookie(&here, &id), auth::clear_nonce(&here)],
        ),
        Err(e) => error(StatusCode::BAD_REQUEST, &e),
    }
}

/// `/auth/signout`: the site's session ends and its cookie is cleared,
/// from the site itself alone; a host site ends at the factory's own
/// front page, as the old gate's two arms answered it. A factory site
/// falls to the tail, which has none of this.
async fn h_signout(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let Some(ctx) = app.gate_ctx(&req) else {
        return app.fallback(req).await;
    };
    if matches!(ctx.site, Site::Factory(_)) {
        return app.gate_after_arms(&ctx, req).await;
    }
    let here = match app.tail_here(&ctx.auth, &ctx.site) {
        Some(h) => h,
        None => return app.gate_after_arms(&ctx, req).await,
    };
    let from = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|o| o.to_str().ok());
    if !auth::same_origin(from, &here) {
        return error(StatusCode::FORBIDDEN, "sign out from the site itself");
    }
    let cookie = cookies(req.headers());
    let cookie = cookie.as_deref();
    if let Site::Host(f) = &ctx.site {
        ctx.auth.sign_out_at(&here, cookie, now());
        // The factory's own front page, which is not ours: the host
        // site has no front page.
        let to = ctx.auth.factory_site(f).unwrap_or_else(|| here.clone());
        return redirect(&format!("{to}/"), &[auth::clear_cookie(&here)]);
    }
    ctx.auth.sign_out(cookie, now());
    redirect(&format!("{here}/"), &[auth::clear_cookie(&here)])
}

/// `/auth/frame`: the landing site's one-use code for an annex's page, on the
/// landing site alone; the tail answers another
/// site, as the old gate did.
async fn h_frame(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let Some(ctx) = app.gate_ctx(&req) else {
        return app.fallback(req).await;
    };
    if ctx.site != Site::Industry {
        return app.gate_after_arms(&ctx, req).await;
    }
    let cookie = cookies(req.headers());
    let cookie = cookie.as_deref();
    app.frame(&ctx.auth, &ctx.query, cookie)
}

/// `/auth/pass`: the frame's code traded on the landing site alone, as
/// the old gate's arm answered it.
async fn h_pass(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let Some(ctx) = app.gate_ctx(&req) else {
        return app.fallback(req).await;
    };
    if ctx.site != Site::Industry {
        return app.gate_after_arms(&ctx, req).await;
    }
    let cookie = cookies(req.headers());
    let cookie = cookie.as_deref();
    let state = param(&ctx.query, "state").unwrap_or("");
    match ctx.auth.pass(state, cookie, now()) {
        Ok(Some(to)) => redirect(&to, &[]),
        Ok(None) => {
            let back = format!("/auth/pass?state={}", auth::form(state));
            page(pages::signin(
                &format!("/auth/signin?back={}", auth::form(&back)),
                None,
            ))
        }
        Err(e) => error(StatusCode::BAD_REQUEST, &e),
    }
}

/// `/auth/signin`: the GitHub sign-in starts, on the landing site and the
/// chat site, each signing in through its own site; a host site signs in
/// by the hand-off alone, so the tail answers it, as the old gate did.
/// This arm waits on GitHub.
async fn h_signin(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let Some(ctx) = app.gate_ctx(&req) else {
        return app.fallback(req).await;
    };
    if !matches!(ctx.site, Site::Industry | Site::Chat) {
        return app.gate_after_arms(&ctx, req).await;
    }
    let here = match app.tail_here(&ctx.auth, &ctx.site) {
        Some(h) => h,
        None => return app.gate_after_arms(&ctx, req).await,
    };
    let back_path = param(&ctx.query, "back").and_then(auth::unform);
    let back = auth::back_of(back_path.as_deref());
    match app.start_sign_in(&ctx, &here, &back).await {
        Ok(s) => redirect(&s.url, &[auth::nonce_cookie(&here, &s.nonce)]),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, &e),
    }
}

/// `/auth/callback`: GitHub's answer, the person's session opened, on the
/// two sites that sign in through GitHub, as the old gate's arm answered
/// it. This arm waits on GitHub.
async fn h_callback(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let Some(ctx) = app.gate_ctx(&req) else {
        return app.fallback(req).await;
    };
    if !matches!(ctx.site, Site::Industry | Site::Chat) {
        return app.gate_after_arms(&ctx, req).await;
    }
    let here = match app.tail_here(&ctx.auth, &ctx.site) {
        Some(h) => h,
        None => return app.gate_after_arms(&ctx, req).await,
    };
    let cookie = cookies(req.headers());
    let cookie = cookie.as_deref();
    let code = param(&ctx.query, "code").unwrap_or("");
    let state = param(&ctx.query, "state").unwrap_or("");
    match app.finish_sign_in(&ctx, &here, code, state, cookie).await {
        Ok((id, back)) => redirect(
            &format!("{here}{back}"),
            &[auth::set_cookie(&here, &id), auth::clear_nonce(&here)],
        ),
        Err(e) => {
            eprintln!("industry-workshop: sign-in: {e}");
            error(StatusCode::BAD_REQUEST, &e)
        }
    }
}

/// The tail's own handler: every `/auth` spelling a registered path is
/// not, and every method another path's arm refuses. The gate's tail
/// answers, as the old `gate` fell through to it; a signed-in person
/// goes on to the dispatcher, whose answer for a raw `/auth` spelling is
/// the not-found it always was.
async fn h_auth_other(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    match app.gate_ctx(&req) {
        Some(ctx) => app.gate_after_arms(&ctx, req).await,
        None => app.fallback(req).await,
    }
}

async fn h_health(req: AxumRequest) -> Response<Out> {
    if req.method() != Method::GET {
        return not_found();
    }
    full(StatusCode::OK, "text/plain; charset=utf-8", "ok")
}

/// A site's asset lookup: the table that turns a path into a kind and
/// bytes.
type AssetLookup = fn(&str) -> Option<(&'static str, &'static [u8])>;

/// The two asset arms' three steps: check GET, look the path up with the
/// site's lookup, answer with [`asset_reply`] or not-found (#2151).
fn asset_arm(req: &AxumRequest, lookup: AssetLookup) -> Response<Out> {
    if req.method() != Method::GET {
        return not_found();
    }
    let path = req.uri().path();
    match lookup(path) {
        Some((kind, bytes)) => asset_reply(path, kind, Bytes::from_static(bytes), req.headers()),
        None => not_found(),
    }
}

async fn h_asset(req: AxumRequest) -> Response<Out> {
    asset_arm(&req, pages::asset)
}

async fn h_ticket_asset(req: AxumRequest) -> Response<Out> {
    asset_arm(&req, host_site_file)
}

async fn h_bridge(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    if req.method() != Method::GET {
        return not_found();
    }
    match req.extensions().get::<FactorySite>() {
        Some(FactorySite(f)) => app.bridge_json(f),
        None => not_found(),
    }
}

/// The two link arms' three steps: check GET, read the factory from the
/// door's extension, answer with the pair's method (#2151).
fn link_arm(
    app: &App,
    n: &str,
    parts: &Parts,
    answer: fn(&App, &str, &str) -> Response<Out>,
) -> Response<Out> {
    if parts.method != Method::GET {
        return not_found();
    }
    match parts.extensions.get::<FactorySite>() {
        Some(FactorySite(f)) => answer(app, f, n),
        None => not_found(),
    }
}

async fn h_obeya_link(
    State(app): State<Arc<App>>,
    AxumPath(n): AxumPath<String>,
    parts: Parts,
) -> Response<Out> {
    link_arm(&app, &n, &parts, App::obeya_ticket_link)
}

async fn h_host_link(
    State(app): State<Arc<App>>,
    AxumPath(n): AxumPath<String>,
    parts: Parts,
) -> Response<Out> {
    link_arm(&app, &n, &parts, App::host_ticket_link)
}

/// The landing page, from the table (#2090). The domain rides the `Host`
/// header the same way `handle` read it.
async fn h_landing(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let domain = domain_of(host);
    match app.seen_here(app.person(&req).as_ref()).await {
        Ok(seen) => landing(&seen, domain.as_deref()),
        // Their sign-in is over, and the gate answers the next one.
        Err(SignedOut) => redirect(P_LANDING, &[]),
    }
}

/// A factory's ticket page inside the shell (#2098, spec 5's table), as
/// the factory's host site serves it at `/ticket/<n>`: the gate's layer
/// asked for a live session first, and the page answers 404 for a name
/// that is no factory with ticket pages and 400 for a number that is no
/// issue's (`App::ticket_of`). The handler reads the raw path again, as
/// the factory's page does.
async fn h_shell_ticket(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    match landing_binds(req.uri().path(), P_SHELL_TICKET).as_deref() {
        Some([f, n]) => app.shell_ticket_page(f, n, &app.reader(app.person(&req)).await),
        _ => not_found(),
    }
}

/// The usage file of every factory, from the table (#2090).
async fn h_usage_json(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    match app.seen_here(app.person(&req).as_ref()).await {
        Ok(seen) => json_answer(StatusCode::OK, &json!(seen.usage_json())),
        Err(SignedOut) => error(StatusCode::UNAUTHORIZED, "sign in first"),
    }
}

/// The landing site's stream, from the table: it rides axum as a plain
/// response, as every arm answers one (#2090).
async fn h_landing_live(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let person = app.person(&req);
    // Asked here, so that the first block has what they may read.
    if app.seen_here(person.as_ref()).await.is_err() {
        return error(StatusCode::UNAUTHORIZED, "sign in first");
    }
    // The door ends it with the sign-in (`streams.rs`).
    let whose = person.clone();
    let open = || {
        Arc::clone(&app).each_second(move |app, came| {
            if !came {
                return Tick::Quiet;
            }
            let seen = app.seen_here_now(person.as_ref());
            Tick::of(
                seen.live_view(|view, _| usage::live_parts(view))
                    .map(second),
            )
        })
    };
    app.in_place(whose.as_ref(), open)
}

/// A factory's page. The handler reads the raw path again, not the
/// table's decoded parameter: the consult admitted only a plain
/// spelling, and the answers go on the raw segments, as `handle` had
/// them (#2090, read 1 of #2146).
async fn h_factory_page(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    match landing_shape(req.uri().path(), P_FACTORY_PAGE) {
        Some(name) => app.factory_page(name, &app.reader(app.person(&req)).await),
        None => not_found(),
    }
}

/// The shell's sign-in page, at an address of its own (#2098): the card,
/// whether or not a person is signed in; the shell's menu leads to it.
async fn h_shell_signin(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let shell = app.shell_bar(P_SIGNIN, &app.reader(app.person(&req)).await, "");
    page_under(
        &shell_policy(&shell),
        pages::signin("/auth/signin", Some(&shell)),
    )
}

/// A view an annex's embedded plugin opens as a page (#2587). The handler
/// reads the raw path again, as the factory's page does.
async fn h_view_page(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let Some(b) = landing_binds(req.uri().path(), P_VIEW_PAGE) else {
        return not_found();
    };
    let query = req.uri().query().unwrap_or("");
    app.view_page(b[0], b[1], query, &app.reader(app.person(&req)).await)
}

/// The room's stub (#2098): the answer spec 7.2's list names plain and not
/// available until #2103's view replaces it.
async fn h_room(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let shell = app.shell_bar(P_ROOM, &app.reader(app.person(&req)).await, "");
    page_under(&shell_policy(&shell), pages::room(Some(&shell)))
}

/// `/chat` on the landing site leads to the chat's own site (#2285's
/// trail: the shell's menu names the chat, the site answers at its host).
/// The chat's origin has one owner, the sign-in's sites
/// (`Sites::site(true)`, by `settings::dashboard_origin`), so the port and
/// scheme are the settings' and never guessed from the request. With no
/// sign-in set up, or a landing origin that names no chat site of its
/// own, there is nowhere to lead: not found.
async fn h_chat_redirect(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let Some(chat) = app.chat_site() else {
        return not_found();
    };
    let at = req
        .uri()
        .path_and_query()
        .map(|q| q.as_str())
        .unwrap_or(P_CHAT);
    redirect(&format!("{chat}{at}"), &[])
}

/// A factory's milestones page, asked only while its setup is there, as
/// the old arm answered it (#2090).
async fn h_milestones_page(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let Some(name) = landing_shape(req.uri().path(), P_MILESTONES) else {
        return not_found();
    };
    match app.milestone_setup(name) {
        Some(_) => {
            let who = app.reader(app.person(&req)).await;
            let shell = app.shell_bar(&format!("/factory/{name}/milestones"), &who, "");
            page_under(
                &shell_policy(&shell),
                pages::milestones(name, app.shell_ticket_base(name).as_deref(), Some(&shell)),
            )
        }
        None => not_found(),
    }
}

/// A factory's milestone rows as JSON (#2090).
async fn h_milestones_json(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let Some(name) = landing_shape(req.uri().path(), P_MILESTONES_JSON) else {
        return not_found();
    };
    app.milestones_json(name, app.to(app.person(&req).as_ref(), name).await)
}

/// A factory's releases page, which follows its repository: public for a
/// public one, its readers only for a private one, the owner's ruling on
/// tehas-app/tehas-industry#2943; the read gate of #2943 answers it before
/// this arm (#2090).
async fn h_releases_page(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let Some(name) = landing_shape(req.uri().path(), P_RELEASES) else {
        return not_found();
    };
    app.releases_page(name)
}

/// A factory's releases as JSON, which follows its repository as its page
/// does (#2090, the owner's ruling on tehas-app/tehas-industry#2943).
async fn h_releases_json(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let Some(name) = landing_shape(req.uri().path(), P_RELEASES_JSON) else {
        return not_found();
    };
    app.releases_json(name)
}

/// The chat's one arm handler: the whole family, from the one method that
/// owns its shapes, order and answers (#2090). The queue arm reads the
/// door's accept address off the request's extensions itself.
async fn h_chat_data(State(app): State<Arc<App>>, req: AxumRequest) -> Response<Out> {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let query = req.uri().query().unwrap_or("").to_owned();
    app.chat_data(&method, &path, &query, req).await
}

impl App {
    /// What the App keeps between requests, and the channels its streams
    /// hear on: the passes write it and the routes read it.
    pub fn board(&self) -> &Board {
        &self.board
    }

    /// The server for `tabs`, the factories of `[workshop]` with their
    /// sessions. `notify` is the sessions' own: each new line's sequence
    /// number, which the streams follow.
    pub fn new(
        store: Arc<Store>,
        notify: broadcast::Sender<(String, i64)>,
        tabs: Vec<(String, Arc<dyn Sink>)>,
    ) -> Arc<App> {
        ui::name_release();
        // Colours that do not read cost a repaint, not the page.
        let book = store.colours().unwrap_or_else(|e| {
            eprintln!("industry-workshop: {e}");
            Book::default()
        });
        Arc::new(App {
            store,
            board: Board::new(notify, tabs, book),
            site_router: OnceLock::new(),
            host_router: OnceLock::new(),
            factory_router: OnceLock::new(),
            landing_router: OnceLock::new(),
            chat_router: OnceLock::new(),
            door: OnceLock::new(),
            #[cfg(test)]
            behind_the_sockets: OnceLock::new(),
            auth: OnceLock::new(),
            people: Arc::default(),
            sign_in: OnceLock::new(),
            credential: OnceLock::new(),
            behind: OnceLock::new(),
            obeya: OnceLock::new(),
            annex_keys: OnceLock::new(),
            annexes: OnceLock::new(),
            obeya_kept: ticket_acts::Kept::default(),
            asking: reader::Asking::default(),
            look: trade::Look::default(),
            public_words: public_word::Kept::default(),
            labellers: labellers::Kept::default(),
            asked: streams::Asked::default(),
            rights: readable::Kept::default(),
            waiting: in_doubt::Waiting::default(),
            writers: Mutex::new(BTreeMap::new()),
            reporters: Mutex::new(BTreeMap::new()),
            other_names: Mutex::default(),
            report_site: OnceLock::new(),
            fragments: Mutex::new(BTreeMap::new()),
            fragment_faults: Mutex::new(BTreeMap::new()),
            view_lists: view_lists::Kept::default(),
            view_dir: OnceLock::new(),
            view_annexes: OnceLock::new(),
            annex_names: OnceLock::new(),
            view_places: Arc::new(Semaphore::new(annex_view::UNDER_WAY)),
            stream_places: Arc::default(),
            relay: relay::Kept::default(),
            millwright_apart: OnceLock::new(),
            tickets: OnceLock::new(),
            issue_fresh: AtomicI64::new(ISSUE_FRESH),
            turn_wait: AtomicU64::new(TURN_WAIT.as_millis() as u64),
            press_wait: AtomicU64::new(from_program::PRESS_WAIT),
            milestones: OnceLock::new(),
            factory_reads: OnceLock::new(),
            consoles: OnceLock::new(),
            senders: OnceLock::new(),
            sent: Mutex::new(BTreeMap::new()),
            drawn: ui::Kept::default(),
            drawn_at: OnceLock::new(),
        })
    }

    /// From now on the landing page, the factories' pages and their panels
    /// are drawn as of `at`, for the test that compares their whole HTML
    /// (`tests/it/pages_frozen.rs`). Sessions and reads keep the clock.
    #[doc(hidden)]
    pub fn draw_at(&self, at: i64) {
        let _ = self.drawn_at.set(at);
    }

    /// Every press on a factory at the people's address, by its site and its
    /// path, for the test that walks them.
    #[doc(hidden)]
    pub fn presses() -> impl Iterator<Item = (&'static str, &'static str)> {
        reader::presses()
    }

    /// Makes what is kept of who may read older by [`ticket_acts::KEEP`], for
    /// a test that cannot wait that long.
    #[doc(hidden)]
    pub fn rights_run_out(&self) {
        self.obeya_kept.age(ticket_acts::KEEP);
    }

    /// The moment a page's ages are counted from.
    pub(crate) fn drawing_at(&self) -> i64 {
        self.drawn_at.get().copied().unwrap_or_else(now)
    }

    /// The factories whose ticket pages this serves, each one's site to read
    /// its tickets through (factories without one serve no ticket page).
    pub fn keep_tickets(
        &self,
        setups: Vec<TicketSetup>,
        sites: BTreeMap<String, Arc<dyn tehas_ports::Site>>,
    ) {
        let _ = self.tickets.set(Tickets {
            sites,
            setups: setups.into_iter().map(|s| (s.factory.clone(), s)).collect(),
            read: Arc::new(IssuesKept::new(ISSUES_KEPT)),
            reading: Mutex::new(BTreeMap::new()),
            pressing: Mutex::new(BTreeMap::new()),
        });
    }

    /// How long a ticket page's issue read is served before it is read
    /// again behind the page, in seconds. Tests shorten it.
    pub fn issues_fresh_for(&self, secs: i64) {
        self.issue_fresh.store(secs, Ordering::Relaxed);
    }

    /// How long a press waits for the one before it on the same ticket, in
    /// milliseconds. Tests shorten it.
    pub fn presses_wait_for(&self, millis: u64) {
        self.turn_wait.store(millis, Ordering::Relaxed);
    }

    /// How long a press from the Interface's program is waited for. Tests
    /// shorten it.
    pub fn presses_wait(&self, millis: u64) {
        self.press_wait.store(millis, Ordering::Relaxed);
    }

    /// The factories' own reads for the ticket pages' progress line: their
    /// status and a ticket's history, through the gate.
    /// Each read has one of `places`, which are the gate's.
    pub fn keep_floor(&self, floor: Arc<dyn Floor>, places: Arc<workshop_sync::Places>) {
        let _ = self.factory_reads.set(FactoryReads::new(floor, places));
    }

    /// Each factory's runs and their consoles, for Obeya's session console.
    pub fn keep_consoles(&self, consoles: BTreeMap<String, Arc<dyn crate::console::Consoles>>) {
        let _ = self.consoles.set(consoles);
    }

    /// `f`'s `tehas status --json`, read at most every
    /// `FLOOR_STATUS_FRESH`, for `by`.
    async fn floor_status(&self, by: &By, f: &str) -> Result<Drawn<factory_api::Status>, Busy> {
        let Some(reads) = self.factory_reads.get() else {
            return Ok(Drawn::Unread);
        };
        let at = now();
        if let Some((when, got)) = lock(&self.board.floor_read).status.get(f)
            && ticket_acts::within(*when, at, FLOOR_STATUS_FRESH)
        {
            return Ok(Drawn::of(got.clone()));
        }
        let (got, at) = match reads.status(by, f, FLOOR_WAIT).await {
            Ok(s) => (Some(s.got), s.at),
            // Nothing was asked, so nothing is kept for the next caller.
            Err(Unread::Busy) => return Err(Busy),
            Err(Unread::NotAsked | Unread::Waited) => return Ok(Drawn::NotAsked),
            Err(Unread::Failed(e)) => {
                eprintln!("industry-workshop: {f}: the progress line: {e}");
                (None, at)
            }
            Err(Unread::Late) => (None, at),
        };
        lock(&self.board.floor_read)
            .status
            .insert(f.to_owned(), (at, got.clone()));
        Ok(Drawn::of(got))
    }

    /// `f`'s plugin skills for `chat`, read at most every
    /// `FLOOR_SKILLS_FRESH`, or why they could not be read.
    async fn floor_skills(
        &self,
        by: &By,
        f: &str,
        chat: factory_api::ChatHost,
    ) -> Result<factory_api::PluginSkills, String> {
        let reads = self
            .factory_reads
            .get()
            .ok_or_else(|| "the factory is not read here".to_owned())?;
        let at = now();
        if let Some(s) = lock(&self.board.floor_read).skills.fresh(f, chat, at) {
            return Ok(s);
        }
        let got = reads.skills(by, f, chat, FLOOR_WAIT).await;
        let got = got.map_err(|e| match e {
            Unread::Busy | Unread::NotAsked | Unread::Waited => BUSY.to_owned(),
            Unread::Late => "the gate did not answer in time".to_owned(),
            Unread::Failed(e) => e,
        })?;
        lock(&self.board.floor_read)
            .skills
            .keep(f, chat, got.at, got.got.clone());
        Ok(got.got)
    }

    /// The answer of a skills route: the factory's skills as read, or 503
    /// with why they could not be.
    async fn skills_answer(&self, by: &By, f: &str, chat: factory_api::ChatHost) -> Response<Out> {
        match self.floor_skills(by, f, chat).await {
            Ok(s) => json_answer(StatusCode::OK, &json!(s)),
            Err(e) => {
                eprintln!("industry-workshop: {f}: the {} skills: {e}", chat.word());
                error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    &format!("the factory's skills could not be read: {e}"),
                )
            }
        }
    }

    /// What `f`'s status last said of its previews, with no call: none when
    /// it was not read, did not say, or is stale by the factory's own clock.
    /// A read older than `FLOOR_STATUS_FRESH` is made again behind, and the
    /// factory's streams hear when the previews changed.
    fn kept_previews(self: &Arc<Self>, f: &str) -> Option<Vec<factory_api::Preview>> {
        let (fresh, kept) = match lock(&self.board.floor_read).status.get(f) {
            Some((when, got)) => (
                ticket_acts::within(*when, now(), FLOOR_STATUS_FRESH),
                previews_of(got.as_ref()),
            ),
            None => (false, None),
        };
        if !fresh && self.factory_reads.get().is_some() {
            let app = Arc::clone(self);
            let f = f.to_owned();
            let before = kept.clone();
            tokio::spawn(async move {
                // With no place, the next look at the previews asks again.
                let Ok(read) = app.floor_status(&By::Own, &f).await else {
                    return;
                };
                if !read.is_not_asked() && previews_of(read.read().as_ref()) != before {
                    let _ = app.board.changes.send(Change::Queue(f));
                }
            });
        }
        kept
    }

    /// Ticket `n`'s lines of `f`'s `tehas history --json --issue n`, read at
    /// most every `FLOOR_HISTORY_FRESH`.
    async fn floor_history(
        &self,
        by: &By,
        f: &str,
        n: u64,
    ) -> Result<Drawn<Vec<factory_api::Cycle>>, Busy> {
        let Some(reads) = self.factory_reads.get() else {
            return Ok(Drawn::Unread);
        };
        let at = now();
        let key = (f.to_owned(), n);
        if let Some((when, got)) = lock(&self.board.floor_read).history.get(&key)
            && ticket_acts::within(*when, at, FLOOR_HISTORY_FRESH)
        {
            return Ok(Drawn::of(got.clone()));
        }
        let (got, at) = match reads.history(by, f, n, FLOOR_WAIT).await {
            // Only this ticket's lines, whatever else came back.
            Ok(h) => {
                let lines = h.got.cycles.into_iter().filter(|c| c.issue == n);
                (Some(lines.collect()), h.at)
            }
            Err(Unread::Busy) => return Err(Busy),
            Err(Unread::NotAsked | Unread::Waited) => return Ok(Drawn::NotAsked),
            Err(Unread::Failed(e)) => {
                eprintln!("industry-workshop: {f} #{n}: the progress line: {e}");
                (None, at)
            }
            Err(Unread::Late) => (None, at),
        };
        let mut read = lock(&self.board.floor_read);
        if read.history.len() >= HISTORIES_KEPT
            && !read.history.contains_key(&key)
            && let Some(oldest) = read
                .history
                .iter()
                .min_by_key(|(_, (w, _))| *w)
                .map(|(k, _)| k.clone())
        {
            read.history.remove(&oldest);
        }
        read.history.insert(key, (at, got.clone()));
        Ok(Drawn::of(got))
    }

    /// The tokens the gateway counted for ticket `n` of `f`, input and
    /// output, when the gate's usage has a row for it.
    fn tokens_of(&self, f: &str, n: u64) -> Option<(u64, u64)> {
        let usage = lock(&self.board.usage);
        let (answer, _) = usage.last.as_ref()?;
        let t = answer.by_issue.get(f)?.get(&n)?;
        Some((t.input, t.output))
    }

    /// Where `n` stands in `f`'s line, as the last sync saw the queue.
    fn place_of(&self, f: &str, n: u64) -> Option<workshop_sync::Place> {
        let tab = self.board.tabs.get(f)?;
        let stored = self.store.order(f).ok()?;
        let s = lock(&tab.synced);
        workshop_sync::place_of(&stored, s.view.as_ref()?, n)
    }

    /// The progress line of ticket `n` of `f` (spec
    /// `2026-11-05-ticket-state.md`, "The progress line"), from its state,
    /// the issue as read, the queue, and what the factory reports through
    /// the gate. What could not be read is left out of the line.
    /// `floor` is the factory's status and the ticket's history, as read, and
    /// what is known of its question; where there was no place for one
    /// of them, the line says so, and the second answer is true.
    fn progress_of(
        &self,
        f: &str,
        n: u64,
        issue: &WorkItem,
        now_is: &queue::ticket::Ticket,
        epic: Option<(u64, usize)>,
        floor: (
            &Drawn<factory_api::Status>,
            &Drawn<Lines>,
            &ticket_chat::Asked,
        ),
    ) -> (Value, bool) {
        use queue::ticket::Ticket;
        let past = matches!(
            now_is,
            Ticket::Question
                | Ticket::Running
                | Ticket::Refreshing
                | Ticket::InReview
                | Ticket::NeedsPerson
                | Ticket::Done
        );
        let (status, history, asked) = floor;
        // Said only where the line would have had something of it.
        let not_asked = status.is_not_asked() && (past || *now_is == Ticket::Planning)
            || history.is_not_asked() && past
            || *asked == ticket_chat::Asked::NoPlace;
        let (status, history) = (status.got(), history.got().filter(|_| past));
        // A status older than ten minutes says nothing of a run now.
        let fresh = status.filter(|s| !s.stale);
        let run = fresh.and_then(|s| s.running.iter().find(|r| r.issue == n));
        let turn = fresh
            .and_then(|s| s.planning.as_ref())
            .and_then(|turns| turns.iter().find(|p| p.issue == n));
        let turns_unread = fresh.is_some_and(|s| s.planning.is_none());
        let place = match now_is {
            Ticket::Queued => self.place_of(f, n),
            _ => None,
        };
        let pr = ticket_chat::pull_request(issue)
            .map(workshop_sync::ProgressChange::Read)
            .or_else(|| {
                history?
                    .iter()
                    .rev()
                    .find_map(|c| c.pr.as_deref().and_then(workshop_sync::change_of_link))
            });
        let closed_by = ticket_chat::closed_by(issue);
        let milestone = ticket_chat::milestone(issue);
        let facts = workshop_sync::Facts {
            now: now_is,
            shipped: ticket_chat::shipped(issue, ticket_chat::pull_request(issue)),
            closed_by: closed_by.as_deref(),
            closed_at: ticket_chat::closed_at(issue),
            planning_labels: ticket_chat::planning_labels(issue),
            place: place.as_ref(),
            epic,
            run,
            turn,
            turns_unread,
            not_asked,
            history: history.map(Vec::as_slice),
            pr,
            milestone: milestone.as_deref(),
            tokens: self.tokens_of(f, n).map(|(i, o)| i.saturating_add(o)),
        };
        let line = serde_json::to_value(workshop_sync::line(&facts));
        (line.unwrap_or(Value::Null), not_asked)
    }

    /// The managed factories whose Milestones view this serves, and the
    /// sites of each that a press is written through.
    pub fn keep_milestones(&self, setups: Vec<Setup>, sites: BTreeMap<String, milestones::Sites>) {
        let wake = setups
            .iter()
            .map(|s| (s.factory.clone(), Arc::new(Notify::new())))
            .collect();
        let _ = self.milestones.set(Milestones {
            sites,
            setups: setups.into_iter().map(|s| (s.factory.clone(), s)).collect(),
            wake,
            read: Mutex::new(BTreeMap::new()),
        });
    }

    /// What wakes `factory`'s milestones pass, when it has one.
    pub fn milestones_wanted(&self, factory: &str) -> Option<Arc<Notify>> {
        self.milestones.get()?.wake.get(factory).cloned()
    }

    /// A sync of `f` read the millwright acts or the logbook of each of
    /// `issues` changed. Each is forgotten from the kept issue reads first,
    /// as a press forgets it, and then its streams are told: the re-read
    /// the `ticket` hint asks for would otherwise be served the older kept
    /// read for up to `ISSUE_FRESH` seconds (IND-B82). The sync's own copy
    /// is not kept in its place: it holds only the last comments.
    pub fn tickets_changed(&self, f: &str, issues: &[u64]) {
        if let Some(t) = self.tickets.get() {
            for n in issues {
                t.read.forget(&(f.to_owned(), *n));
            }
        }
        for n in issues {
            let _ = self.board.changes.send(Change::Ticket(f.to_owned(), *n));
        }
    }

    /// What `factory`'s milestones pass read last. A pass that failed (a
    /// spent budget, an outage) leaves the last view it read standing: its
    /// failure is said once in the log (I4 slice 19). A view other than the
    /// one kept tells the factory's streams its releases changed: the
    /// release basis reads its slots, and a move checked against a basis
    /// the page never saw is refused (IND-B80). The view holds no time of
    /// its read, so the same milestones read again tell nothing.
    /// Anything else the view shows moving, a bump's checks among them,
    /// hints too: a re-read more than the basis needs, never one missed.
    pub fn milestones_read(&self, factory: &str, read: Result<milestones::View, String>) {
        let Some(m) = self.milestones.get() else {
            return;
        };
        let changed = {
            let mut kept = lock(&m.read);
            if read.is_err() && matches!(kept.get(factory), Some(Ok(_))) {
                return;
            }
            let changed = match (&read, kept.get(factory)) {
                (Ok(v), Some(Ok(old))) => v != old,
                (Ok(_), _) => true,
                (Err(_), _) => false,
            };
            kept.insert(factory.to_owned(), read);
            changed
        };
        if changed {
            let _ = self
                .board
                .changes
                .send(Change::Releases(factory.to_owned()));
        }
    }

    fn milestone_setup(&self, factory: &str) -> Option<&Setup> {
        self.milestones.get()?.setups.get(factory)
    }

    /// The factories with a Milestones view, by name.
    pub(crate) fn milestone_factories(&self) -> Vec<String> {
        let setups = self.milestones.get().map(|m| &m.setups);
        setups
            .into_iter()
            .flatten()
            .map(|(f, _)| f.clone())
            .collect()
    }

    /// The sites `factory`'s milestones are written through.
    fn milestone_sites(&self, factory: &str) -> Option<&milestones::Sites> {
        self.milestones.get()?.sites.get(factory)
    }

    /// The key of `person`'s session, which their presses name: the
    /// workshop's lender knows them by it and lends its token for the
    /// pass alone.
    fn hold_person(&self, person: &auth::Person) -> tehas_ports::PersonKey {
        tehas_ports::PersonKey::new(person.key().to_owned())
    }

    /// The people signed in through the Interface's program.
    pub fn people(&self) -> Arc<People> {
        Arc::clone(&self.people)
    }

    /// Frees, each minute, what sign-ins past their time still hold.
    pub async fn keep_people(self: Arc<Self>) {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            self.people.sweep(Moment::now());
        }
    }

    /// The code host takes `person`'s token no more, as they were looked up
    /// before it was asked. The sign-ins of that person up to the question
    /// end, and a refusal of one that has ended already leaves nothing to do.
    fn refused_by_provider(&self, auth: &Auth, person: &auth::Person) {
        if person.by_handle() {
            self.people.end_refused(person, Moment::now());
        } else {
            auth.end_sign_in(person, now());
        }
    }

    /// Where the factory's dashboard frames the Releases view, and that
    /// dashboard's origin: only for a factory with milestones, under a
    /// sign-in that names both sites.
    fn releases_frame(&self, factory: &str) -> Option<(String, String)> {
        self.milestone_setup(factory)?;
        let site = self.auth.get()?.sites.site(false);
        let dashboard = settings::dashboard_origin(&site, factory)?;
        Some((format!("{site}/factory/{factory}/releases"), dashboard))
    }

    fn releases_url(&self, factory: &str) -> Option<String> {
        self.releases_frame(factory).map(|(url, _)| url)
    }

    /// The read-only Releases view, framed by the factory's dashboard alone.
    fn releases_page(&self, name: &str) -> Response<Out> {
        let Some((_, dashboard)) = self.releases_frame(name) else {
            return not_found();
        };
        let policy = POLICY.replace(
            "frame-ancestors 'none'",
            &format!("frame-ancestors {dashboard}"),
        );
        if HeaderValue::from_str(&policy).is_err() {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the page's policy is not a header",
            );
        }
        // The view is always framed by the dashboard, which has no sign-in
        // and its own dock: a frame passes no shell and draws no bar.
        page_under(
            &policy,
            pages::releases(name, self.shell_ticket_base(name).as_deref(), None),
        )
    }

    /// What the Releases view draws: [`milestones::public`] of the last read.
    pub(crate) fn releases_json(&self, name: &str) -> Response<Out> {
        if self.releases_frame(name).is_none() {
            return not_found();
        }
        let Some(m) = self.milestones.get() else {
            return not_found();
        };
        match lock(&m.read).get(name) {
            Some(Ok(v)) => json_answer(StatusCode::OK, &json!({ "view": milestones::public(v) })),
            _ => json_answer(StatusCode::OK, &json!({ "error": not_read_yet() })),
        }
    }

    /// From now on a person files Obeya's debug output in `report::REPO`
    /// through `site`, as themselves, with the token of their session.
    pub fn keep_report_site(&self, site: Arc<dyn tehas_ports::Site>) {
        let _ = self.report_site.set(site);
    }

    /// `seen` answers what the two sockets take: what a test's request is there.
    #[cfg(test)]
    pub(crate) fn seen_behind_the_sockets(&self, seen: Router<Arc<App>>) {
        let _ = self.behind_the_sockets.set(seen);
    }

    /// From now on nothing is served without a GitHub sign-in.
    pub fn sign_in_with(&self, auth: Arc<Auth>) {
        let _ = self.auth.set(SignedIn { auth });
    }

    /// From now on Obeya may sign people in through the landing site, and
    /// call the `/annex/obeya/` routes.
    pub fn obeya_with(&self, obeya: workshop_sync::obeya::ObeyaAccess) {
        let _ = self.obeya.set(obeya);
    }

    /// From now on the annex whose name the module holds may call its
    /// routes with the key read for it at boot (#2261).
    pub fn annex_keys_with(&self, keys: workshop_sync::obeya::AnnexKeys) {
        let _ = self.annex_keys.set(keys);
    }

    /// From now on these annexes, by name, may sign people in through the
    /// landing site and call their four routes, each with its key among
    /// [`Self::annex_keys_with`]'s.
    pub fn annexes_with(&self, annexes: BTreeMap<String, AnnexAccess>) {
        let _ = self.annexes.set(annexes);
    }

    /// The list poll's file goes under `dir`, the workshop's own state:
    /// the poll's entries reach the status view through it, read on the
    /// host read-only through the machine port as the file
    /// `service_containers::workshop::STATE` and `wire::view_list::FILE`
    /// name together. The container is given nothing new for it.
    pub fn view_lists_dir(&self, dir: std::path::PathBuf) {
        self.view_lists.set_dir(dir);
    }

    /// The annexes' view copies in `dir`, not in [`annex_view::FOLDER`]
    /// (#2528), for the tests.
    #[doc(hidden)]
    pub fn annex_views_in(&self, dir: std::path::PathBuf) {
        let _ = self.view_dir.set(dir);
    }

    /// The shell's bar for the page at `path` (#2098, spec 7.2): the menu
    /// [`shell_entries`] makes of the shell's own views, the factories `who`
    /// may read and every part's kept list, each view with the part that names
    /// it. The views of an annex that is on only for factories they may not
    /// read are left out. While it is not known yet which factories they may
    /// read, the bar says so, and the page looks again by itself.
    fn shell_bar(&self, path: &str, who: &Reader, prefix: &str) -> pages::Shell {
        let login = who.login.as_deref();
        let theirs = |annex: &str| {
            let on = self.annex_factories(annex);
            on.is_empty() || on.iter().any(|f| who.may.has(f))
        };
        let mut kept: Vec<(String, wire::view_list::View)> = self
            .view_lists
            .fresh(now())
            .into_iter()
            .flat_map(|(part, read)| read.list.views.into_iter().map(move |v| (part.clone(), v)))
            .collect();
        // The vouched plugin views are read only where the bar draws them:
        // for a person signed in, off the sign-in (#2528).
        let plugins = if login.is_some() && path != P_SIGNIN {
            let mut plugins = self.plugin_views();
            self.view_lists.say_unvouched(&kept, &plugins);
            plugins.retain(|p| theirs(&p.annex));
            plugins
        } else {
            Vec::new()
        };
        kept.retain(|(part, v)| theirs(part) && !self.leads_off(who, &v.source.path));
        let factories = self.board.tabs.keys().map(String::as_str);
        let factories = factories.filter(|f| who.may.has(f));
        let offers = |f: &str, offer: Offer| self.offered_at(f, offer);
        let entries = shell_entries(path, login, prefix, factories, &offers, &kept, &plugins);
        let entries = self.page_links(entries, &plugins, path, prefix, who);
        pages::Shell {
            waiting: who.may.asking,
            ..pages::Shell::bar(login, entries).of_account(who.account.as_deref())
        }
    }

    /// Where factory `f` offers `offer`'s page, as the host bridge offers
    /// it (#2104): the Releases view on the landing site for a factory with
    /// milestones.
    fn offered_at(&self, f: &str, offer: Offer) -> Option<OfferedAt> {
        match offer {
            Offer::Releases => self.releases_url(f).map(|_| OfferedAt::Landing),
        }
    }

    /// The annexes the list poll asks, as the registry named them at
    /// boot (#2262): each at its own `[annex.<name>] url`.
    pub fn view_list_annexes(&self, annexes: ViewListAnnexes) {
        let registered = annexes.0.iter().map(|a| a.name.clone());
        let _ = self
            .annex_names
            .set(registered.chain(annexes.1.iter().cloned()).collect());
        if let Some(pins) = annexes.2 {
            let _ = self.view_annexes.set((annexes.1, pins));
        }
        self.view_lists.set_annexes(annexes.0);
    }

    /// The answer of annex `annex`'s view site (#2528): read from its copy
    /// in [`annex_view::FOLDER`] when this workshop serves it, at the tag
    /// the settings clone pins now, framed only by the landing site. No
    /// session is read and no cookie set. With [`annex_view::UNDER_WAY`]
    /// answers under way it is a 503 at once.
    fn annex_view(&self, annex: &str, req: &AxumRequest) -> Response<Out> {
        let Ok(place) = Arc::clone(&self.view_places).try_acquire_owned() else {
            return try_again("Too many view files are under way. Try again in a moment.");
        };
        let pinned = self
            .view_annexes
            .get()
            .filter(|(on, _)| on.contains(annex))
            .and_then(|(_, pins)| pins.now(annex));
        let views = pinned.as_deref().map(|pinned| {
            let dir = self
                .view_dir
                .get()
                .map_or(std::path::Path::new(annex_view::FOLDER), |d| d.as_path());
            (dir, pinned)
        });
        annex_view::answer(
            views,
            annex,
            &annex_view::Ask::of(req),
            annex_view::Named {
                own: self.view_site(annex).as_deref(),
                landing: self.landing_site().as_deref(),
            },
            Some(place),
        )
    }

    /// From now on a person signs in with GitHub through the home row's
    /// credential host: `client_id` is the one the authorize link names.
    /// The workshop asks no secret of the sign-in itself and never holds
    /// one (I-P15b, #2926).
    pub fn sign_in_via(&self, client_id: String) {
        let _ = self.sign_in.set(SignIn { client_id });
    }

    /// From now on a finished sign-in's code is traded on the credential
    /// port `opener` opens: the home row's, over its sockets. Without
    /// this the sign-in never finishes, fail closed (I-P15b, #2926).
    pub fn credential_via(&self, opener: Arc<dyn CredentialOpener>) {
        let _ = self.credential.set(opener);
    }

    /// From now on a request that comes from `ip` and holds `word`, as the
    /// host's Caddy sends it, counts under the address its header names, and
    /// any other under the address of its own connection. Its `Host` is taken
    /// for a name of Caddy's list ([`App::site_of`]).
    pub fn behind(&self, ip: Ipv4Addr, word: redact::Secret) {
        let _ = self.behind.set(caller::Proxy { ip, word });
    }

    /// The proxy of [`App::behind`], for `hello` alone.
    pub(crate) fn behind_whom(&self) -> Option<(Ipv4Addr, &redact::Secret)> {
        self.behind.get().map(|proxy| (proxy.ip, &proxy.word))
    }

    /// GitHub's sign-in for someone on `here`, back to `back`: the state
    /// and the nonce ride the browser that began the flow and are used
    /// once, as in 2.1, and the link is the vetted entry's, made with
    /// the client id. The workshop sends nothing of its own and asks no
    /// secret (I-P15b).
    async fn start_sign_in(
        &self,
        ctx: &GateCtx,
        here: &str,
        back: &str,
    ) -> Result<auth::Started, String> {
        ctx.auth.start(here, back, now(), ctx.from, |state| {
            self.sign_in_link(here, state)
        })
    }

    /// The address of GitHub's sign-in for someone on `here`, who comes back
    /// there with `state`: the vetted entry's, made with the client id.
    pub(crate) fn sign_in_link(&self, here: &str, state: &str) -> Result<String, String> {
        let Some(s) = self.sign_in.get() else {
            return Err("no one signs in here".to_owned());
        };
        let entry = port_site::entry::adapter(
            port_site::entry::SHIPPED_LIST,
            port_site::entry::SHIPPED_PIN,
            port_site::entry::SHIPPED_WORLD,
        );
        entry
            .and_then(|entry| {
                let back = auth::callback(here);
                tehas_ports::reach::pages::sign_in(&entry.reach, &s.client_id, &back, state)
                    .map_err(|why| why.to_string())
            })
            .map_err(|why| format!("the sign-in cannot start here: {why}"))
    }

    /// How the home row stands to a sign-in now.
    pub(crate) async fn home_row(&self) -> HomeRow {
        match self.credential.get().cloned() {
            Some(opener) => self.look.at(opener).await,
            None => HomeRow::None,
        }
    }

    /// The person of `code`, which came back to `here`, traded once in
    /// `place` on the home row's credential port. Nothing is kept of it.
    pub(crate) async fn trade(
        &self,
        place: auth::Trade,
        here: &str,
        code: String,
    ) -> Result<auth::Person, NoTrade> {
        let Some(opener) = self.credential.get().cloned() else {
            return Err(NoTrade::Silent);
        };
        let back = https_back(&auth::callback(here));
        trade::person(place, opener, code, back).await
    }

    /// GitHub's answer on `here`: the state checked by the sign-in, then
    /// the code traded once on the home row's credential port for the
    /// person, their session opened in place of the one the browser held,
    /// and their token kept in the memory of this process alone. Returns the session id and the path back.
    /// A refusal of the port, and an answer without the account or its
    /// id, all answer the one plain sentence; the opener's own refusals,
    /// the row's and the entry's, keep plain words and name no unit
    /// (I-P15b, #2926). With every place to trade in taken, or the share of
    /// the caller's address, it is that sentence too, at once, and the state
    /// is kept: the same page asked again finishes the sign-in.
    async fn finish_sign_in(
        &self,
        ctx: &GateCtx,
        here: &str,
        code: &str,
        state: &str,
        cookie: Option<&str>,
    ) -> Result<(String, String), String> {
        let auth = &ctx.auth;
        let place = auth
            .trade(ctx.from)
            .ok_or_else(|| SIGN_IN_REFUSED.to_owned())?;
        let finished = auth.finish(here, code, state, cookie, now())?;
        let traded = self.trade(place, here, finished.code).await;
        let person = traded.map_err(|_| SIGN_IN_REFUSED.to_owned())?;
        let id = auth.sign_in(here, person, cookie, now())?;
        Ok((id, finished.path))
    }

    /// The program whose origin `origin` is, of those this run serves.
    fn seat_of(&self, origin: &str) -> Option<(Seat<'_>, &str)> {
        self.obeya
            .get()
            .filter(|o| o.origin == origin)
            .map(|o| (Seat::Obeya, o.origin.as_str()))
            .or_else(|| {
                let (name, a) = self
                    .annexes
                    .get()?
                    .iter()
                    .find(|(_, a)| a.origin == origin)?;
                Some((Seat::Annex(name), a.origin.as_str()))
            })
    }

    /// Whether any annex's door is open.
    fn opens_a_door(&self) -> bool {
        self.obeya.get().is_some() || self.annexes.get().is_some_and(|a| !a.is_empty())
    }

    /// The door of the annex `name`: its seat and what it is on for. None
    /// for a name this run opens no door for.
    fn door(&self, name: &str) -> Option<Door<'_>> {
        if name == settings::view::annex::NAME {
            return self.obeya.get().map(|o| Door {
                seat: Seat::Obeya,
                access: o,
                served: o.served().collect(),
                key: o.key(),
                at: o.door(),
                authority: o.authority(),
            });
        }
        let (name, a) = self.annexes.get()?.get_key_value(name)?;
        Some(Door {
            seat: Seat::Annex(name),
            access: a,
            served: a.served(),
            key: a.key(),
            at: a.door(),
            authority: a.authority(),
        })
    }

    /// The landing site's `/auth/frame`: a one-use code for the page of the
    /// annex whose origin asks, posted to that origin alone.
    /// Anything but one of those origins and a challenge is refused before a
    /// session is looked at.
    fn frame(&self, auth: &Auth, query: &str, cookie: Option<&str>) -> Response<Out> {
        if !self.opens_a_door() {
            return not_found();
        }
        let origin = param(query, "origin").and_then(auth::unform);
        let Some((seat, origin)) = origin.as_deref().and_then(|o| self.seat_of(o)) else {
            return error(StatusCode::BAD_REQUEST, "the origin is not Obeya's");
        };
        let challenge = param(query, "challenge").unwrap_or("");
        if !auth::is_challenge(challenge) {
            return error(StatusCode::BAD_REQUEST, "the challenge is not one");
        }
        let at = now();
        let Some(person) = auth.person(cookie, at) else {
            let back = format!(
                "/auth/frame?origin={}&challenge={challenge}",
                auth::form(origin)
            );
            return page(pages::signin(
                &format!("/auth/signin?back={}", auth::form(&back)),
                None,
            ));
        };
        match auth.frame_code(seat, &person, challenge, at) {
            Ok(code) => frame_page(origin, &code),
            Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, &e),
        }
    }

    /// The keys, when the name and the key in `headers` are those of the annex
    /// `at`.
    fn key_opens(&self, at: &str, headers: &HeaderMap) -> Option<&workshop_sync::obeya::AnnexKeys> {
        let of = |name| headers.get(name).and_then(|v| v.to_str().ok());
        let name = of(settings::view::annex::ANNEX_HEADER);
        let key = of(ask::OBEYA_KEY_HEADER);
        let keys = self.annex_keys.get().filter(|k| k.admits(name, key))?;
        (name == Some(at)).then_some(keys)
    }

    /// The door of the annex `path` names (#3225): the four routes each one
    /// has, and Obeya's own, the routes Obeya calls (tehas-obeya's spec
    /// `2026-11-18-obeya.md`, "What Obeya asks industry"), served under its
    /// annex door `/annex/obeya/` and nowhere else (#2263). The key comes
    /// first: without it nothing else of the request is read. The name stays
    /// Obeya's: `cargo xtask surface` reads its public routes here by it.
    async fn obeya_route<B>(
        self: Arc<Self>,
        method: &Method,
        path: &str,
        req: Request<B>,
    ) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let (at, rest) = annex_path(path).unwrap_or_default();
        let obeya = at == settings::view::annex::NAME;
        let refused = if obeya {
            workshop_sync::obeya::KEY_REFUSED
        } else {
            annex_door::KEY_REFUSED
        };
        let unknown = || error(StatusCode::UNAUTHORIZED, refused);
        let (Some(auth), Some(door)) = (self.auth.get(), self.door(at)) else {
            return unknown();
        };
        // The annex names itself at the door and its key opens only its
        // own routes (epic #2155 item 4, #2261): these are the routes of
        // the annex the path names. A name that is not its own, a name
        // missing, a key header missing and a wrong key all answer the
        // one refusal alike, so the door says nothing of what it holds.
        let Some(keys) = self.key_opens(at, req.headers()) else {
            return unknown();
        };
        let session = req
            .headers()
            .get(SESSION_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        // The route asks the annex's grants next (epic #2155 item 5,
        // #2271), before anything else of the request is read: one
        // refusal for every annex.
        let asked = workshop_sync::obeya::asks(method.as_str(), rest);
        match asked.map(|a| keys.admit(at, a, session.is_some())) {
            Some(Admit::Refused) => {
                return error(StatusCode::FORBIDDEN, workshop_sync::obeya::GRANT_REFUSED);
            }
            Some(Admit::AsItself) if obeya => {
                let rest = rest.strip_prefix("f/").unwrap_or(rest).to_owned();
                return self.obeya_as_annex(method, &rest, req).await;
            }
            Some(Admit::AsBefore | Admit::AsItself) | None => {}
        }
        if method == Method::POST && rest == "take" {
            return take(&self, auth, door.seat, req).await;
        }
        if method == Method::GET && rest == "serves" {
            return json_answer(StatusCode::OK, &json!({ "factories": door.served }));
        }
        let Some(session) = session else {
            return error(StatusCode::UNAUTHORIZED, "sign in first");
        };
        let Some(person) = self.frame_person(auth, door.seat, &session) else {
            return error(StatusCode::UNAUTHORIZED, "sign in first");
        };
        // The factory routes are Obeya's alone today. Another annex's `f/`
        // passes its key, grants and session as any route does and is then
        // no route: the one place to open them to every annex is here and
        // the `AsItself` arm above.
        if let Some(rest) = rest.strip_prefix("f/").filter(|_| obeya) {
            let rest = rest.to_owned();
            if method != Method::POST {
                return Arc::clone(&self)
                    .obeya_factory(method, &rest, req, person, session)
                    .await;
            }
            let req = match self.obeya_whole(&rest, &person, req).await {
                Ok(req) => req,
                Err(refused) => return as_problem(*refused),
            };
            // Whoever signed out while the body came presses nothing.
            let Some(person) = self.frame_person(auth, door.seat, &session) else {
                return error(StatusCode::UNAUTHORIZED, "sign in first");
            };
            return Arc::clone(&self)
                .obeya_factory(method, &rest, req, person, session)
                .await;
        }
        match (method, rest) {
            (&Method::POST, "signout") => {
                self.frame_end(auth, door.seat, &session);
                json_answer(StatusCode::OK, &json!({ "signed_out": true }))
            }
            (&Method::GET, "who") => {
                let query = req.uri().query().unwrap_or("").to_owned();
                let repos = lock(&self.board.known).repos.clone();
                let mut env = ticket_acts::Env {
                    kept: &self.obeya_kept,
                    store: &self.store,
                    board: &self.board,
                    repos: &repos,
                    sites: self.tickets.get().map(|t| &t.sites),
                    access: door.access,
                    now: now(),
                };
                // In the one line of the person's questions. The answer below is
                // by the word it leaves.
                if let Some(f) = ticket_acts::who_asks(&env, &query, &person) {
                    if let Err(r) = self.right_to(&person, f).await {
                        return replied(r.status, StatusCode::INTERNAL_SERVER_ERROR, &r.body);
                    }
                    env.now = now();
                }
                // No wait between the look-up and this note; one that comes in needs a test.
                let person = person.looked_up();
                let mut r = ticket_acts::who(&env, &query, &person).await;
                if r.signed_out {
                    self.refused_by_provider(auth, &person);
                }
                if r.status == 200
                    && let Some(f) = param(&query, "factory").filter(|f| !f.is_empty())
                {
                    r.body["allowed"] = json!(self.allowed(f, &person.login));
                }
                replied(r.status, StatusCode::INTERNAL_SERVER_ERROR, &r.body)
            }
            _ => not_found(),
        }
    }

    /// Whether tehas takes work from `login` on factory `f`: one of its
    /// allowed labellers, or the chat's own login.
    fn allowed(&self, f: &str, login: &str) -> bool {
        self.tickets
            .get()
            .and_then(|t| t.setups.get(f))
            .is_some_and(|s| s.takes_from(login))
    }

    /// The programs that may post to `POST /api/<factory>/messages`.
    pub fn senders_with(&self, senders: Vec<Sender>) {
        let _ = self.senders.set(senders);
    }

    /// Whether this request is the millwright's own queue read from the
    /// loopback: the door exempts it from the sign-in, a program with a
    /// mover's word and no GitHub sign-in, and the door's layer exempts
    /// it from the read gate too, as the mover holds no session (#2943).
    fn millwright_queue(&self, req: &AxumRequest) -> bool {
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        if self.site_of(host, caller::came(req.extensions())) != Some(Site::Chat)
            || !matches!(
                site::segments(req.uri().path()).as_slice(),
                ["api", _, "queue"]
            )
        {
            return false;
        }
        req.extensions()
            .get::<Peer>()
            .copied()
            .is_some_and(|Peer(peer)| matches!(self.mover(req, peer), Ok(Who::Millwright)))
    }

    /// Whether the connection of `req` is kept for a next request: that of
    /// somebody signed in, and millwright's own. A made-up session is none,
    /// and a view site and a workshop with no sign-in know nobody. The
    /// health closes like any other answer. A stream with no session is the
    /// last answer on its connection in any case, and lasts as before.
    fn keeps(&self, req: &AxumRequest) -> bool {
        self.person(req).is_some() || self.millwright_queue(req)
    }

    /// The gate as the door's layer: the response when the request has no
    /// live session and nothing exempts it, None when it may reach the
    /// tables. The sign-in's own arms ride `auth_router`, whose fallback
    /// asks the tail below; the GitHub waits live there, so the layer
    /// itself reads only headers. The unknown host's 404 and the raw
    /// path's 400 are the dispatcher's, and both pass through here to it
    /// as they did before the old gate ran (#2090).
    fn gate_check(&self, req: &AxumRequest) -> Option<Response<Out>> {
        let auth = self.auth.get()?;
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        let site = self.site_of(host, caller::came(req.extensions()))?;
        let path = req.uri().path();
        let method = req.method();
        // Caddy's door matches the cleaned path, and this routes on the
        // raw one: answer nothing until it is plain, so the 400 keeps its
        // place before every exemption.
        if !plain_path(path) {
            return None;
        }
        // A factory site holds no session: none of it ever passed the
        // gate (#816).
        if matches!(site, Site::Factory(_)) {
            return None;
        }
        let parts = site::segments(path);
        // An annex's door holds its own gate, and so does the relay of the
        // annexes' framed views, which answers a call with no session in
        // its own words.
        if site == Site::Industry && (annex_path(path).is_some() || relay_route(path)) {
            return None;
        }
        // Health and the files both sites load, and a host site's ticket
        // page files, need no session: the tables answer them before the
        // gate, as they did in the old dispatcher.
        if method == Method::GET {
            if matches!(site, Site::Chat | Site::Industry) && asked_of_table(path) {
                return None;
            }
            if matches!(site, Site::Host(_)) && host_site_file(path).is_some() {
                return None;
            }
        }
        // millwright on this machine moves the queue through
        // `industry-workshop queue`, with no window and no sign-in, as
        // `mover` takes it; windows never come from the loopback. The
        // accept loop puts the door's own address on the request. The
        // door's layer keeps the same word for the read gate (#2943).
        if self.millwright_queue(req) {
            return None;
        }
        // A sender is a program with a key and no GitHub sign-in. The route
        // checks that key itself (`post_message`), so it stands outside the
        // sign-in on purpose, and it reaches nothing else.
        if site == Site::Chat
            && match parts.as_slice() {
                ["api", _, "messages"] => *method == Method::POST,
                ["api", _, "messages", _] => *method == Method::GET,
                _ => false,
            }
        {
            return None;
        }
        // A page or a file of a factory whose repository this workshop
        // knows follows that repository (#2943): the door's layer asks the
        // read gate for it, signed-in or not, in place of the tail. The
        // releases view and its JSON follow their repository too, by the
        // owner's ruling on the ticket's open question: they no longer
        // stand outside the sign-in. A factory the workshop does not know
        // keeps the tail below, as it always did: the rule never opens a
        // door the sign-in kept shut.
        if reader::answers_get(self, &site, &parts, method) {
            return None;
        }
        // The sign-in's routes: `auth_router` answers the registered arms,
        // and every other `/auth` spelling and method reaches its fallback
        // and the tail below. The bare `/auth/` matches no arm (matchit's
        // `{*rest}` does not take an empty rest), so it goes through the
        // gate, as it did before the move (read 2 of #2179).
        if path == "/auth" || (path.starts_with("/auth/") && path.len() > "/auth/".len()) {
            return None;
        }
        let from = caller::on(req.extensions());
        let refused = self.gate_tail(auth, &site, path, req.headers(), from)?;
        // A press is made by a page's script, which reads a status.
        let press = *method == Method::POST && reader::press_at(&site, path).is_some();
        Some(match press {
            true => error(StatusCode::UNAUTHORIZED, "sign in first"),
            false => refused,
        })
    }

    /// The gate's tail: whether the person reaching `path` on `site` has a
    /// live session, and the sign-in's answer when they have none. `None`
    /// continues to the dispatcher. The sign-in's arms in `auth_router`
    /// answered theirs before the tail, as the old gate's match did.
    fn gate_tail(
        &self,
        auth: &Auth,
        site: &Site,
        path: &str,
        headers: &HeaderMap,
        from: Option<auth::Caller>,
    ) -> Option<Response<Out>> {
        let cookie = cookies(headers);
        let cookie = cookie.as_deref();
        let here = match self.tail_here(auth, site) {
            Some(h) => h,
            None => return Some(not_found()),
        };
        let host = matches!(site, Site::Host(_));
        if auth.person_at(&here, cookie, now()).is_some() {
            return None;
        }
        if auth::wants_data(path) {
            return Some(error(StatusCode::UNAUTHORIZED, "sign in first"));
        }
        if *site == Site::Chat || host {
            // Signed in on the landing site is signed in here.
            let back = auth::back_of(Some(path));
            return Some(match auth.ask(&here, &back, now(), from) {
                Ok(s) => redirect(&s.url, &[auth::nonce_cookie(&here, &s.nonce)]),
                Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, &e),
            });
        }
        let href = format!("/auth/signin?back={}", auth::form(path));
        let shell = self.shell_bar(path, &Reader::default(), "");
        Some(page_under(
            &shell_policy(&shell),
            pages::signin(&href, Some(&shell)),
        ))
    }

    /// The site's own origin, `here`, that holds its cookie: the tail's
    /// read and the sign-in's arms' together, one owner. `None` where the
    /// site has none to answer with, which both answer as not found.
    fn tail_here(&self, auth: &Auth, site: &Site) -> Option<String> {
        // Each site holds a cookie of its own; the chat's and each host
        // site's come from the landing site's session (auth.rs).
        match site {
            // A factory site holds no session: what of it needs none was
            // answered before the gate. Nor does a view site, which never
            // reaches the gate.
            Site::Factory(_) | Site::AnnexView(_) => None,
            Site::Host(f) => auth.host_site(f),
            _ => Some(auth.sites.site(*site == Site::Chat)),
        }
    }

    /// What the sign-in's arms and the tail need of `req`, read once: the
    /// site, the raw path and query, and the sign-in. `None` where there
    /// is nothing to gate, which the dispatcher alone answers, as the old
    /// gate's first line and the dispatcher's first two did.
    fn gate_ctx(&self, req: &AxumRequest) -> Option<GateCtx> {
        let auth = self.auth.get()?;
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        let site = self.site_of(host, caller::came(req.extensions()))?;
        Some(GateCtx {
            auth: Arc::clone(&auth.auth),
            site,
            path: req.uri().path().to_owned(),
            query: req.uri().query().unwrap_or("").to_owned(),
            from: caller::on(req.extensions()),
        })
    }

    /// A refused sign-in arm: the tail's answer, or the dispatcher's when
    /// the person is signed in, as the old gate's fall-through into its
    /// tail and the dispatcher's answer were one road.
    async fn gate_after_arms(self: Arc<Self>, ctx: &GateCtx, req: AxumRequest) -> Response<Out> {
        match self.gate_tail(&ctx.auth, &ctx.site, &ctx.path, req.headers(), ctx.from) {
            Some(r) => r,
            None => self.fallback(req).await,
        }
    }

    /// Answers connections on `listener` for ever, within the limits of
    /// [`net::serve`]. A connection ends with its answer, and the system
    /// delivers what it still holds of it, unless [`App::keeps`] it: so a
    /// place is held between two requests by somebody signed in alone.
    pub async fn serve(self: Arc<Self>, listener: TcpListener) {
        let limits = net::Limits::of(
            "industry-workshop",
            net::WORKSHOP_MOST,
            None,
            net::WORKSHOP_KEPT,
            net::refusal(
                site::PROBLEM_JSON,
                &site::problem_text(StatusCode::SERVICE_UNAVAILABLE, net::TOO_MANY),
            ),
        );
        self.fit(limits.all);
        net::serve(listener, limits, |peer| {
            let app = Arc::clone(&self);
            hyper::service::service_fn(move |req: Request<Incoming>| {
                let app = Arc::clone(&app);
                let asked = req.headers().get(header::IF_NONE_MATCH).cloned();
                async move {
                    // The door's own accept address rides the request
                    // from here, before the gate's layer and every
                    // table, and is never read from the wire (#2090).
                    let (mut parts, body) = req.into_parts();
                    parts.extensions.insert(Peer(peer));
                    let from = caller::of(peer.ip(), &mut parts.headers, app.behind.get());
                    parts.extensions.insert(from);
                    let areq = AxumRequest::from_parts(parts, axum::body::Body::new(body));
                    let keeps = app.keeps(&areq);
                    let signed_in = app.person(&areq).is_some();
                    let r = app.ask_door(areq).await;
                    let mut r = match signed_in && !is_file(&r) {
                        true => of_one(r),
                        false => unless_held(asked.as_ref(), r),
                    };
                    if !keeps {
                        let close = HeaderValue::from_static("close");
                        r.headers_mut().insert(header::CONNECTION, close);
                    }
                    Ok::<_, Infallible>(r)
                }
            })
        })
        .await;
    }

    /// A sync of `factory` went through ([`Board::synced`]), its read made
    /// now.
    pub async fn synced(&self, factory: &str, view: View, next: Vec<u64>) -> Result<(), String> {
        self.synced_at(factory, view, next, now()).await
    }

    /// A sync of `factory` went through ([`Board::synced`]), its read begun
    /// at `read_at`: the queue's `generatedAt` and `age` are the read's.
    pub async fn synced_at(
        &self,
        factory: &str,
        view: View,
        next: Vec<u64>,
        read_at: i64,
    ) -> Result<(), String> {
        self.board
            .synced(&self.store, factory, view, next, read_at)
            .await
    }

    /// What the sync last read of `factory`'s features: every one industry
    /// needs, `answer` and `question` among them, or the first it lacks;
    /// None before the first read.
    fn answer_of(&self, factory: &str) -> Option<workshop_sync::Features> {
        self.board
            .tabs
            .get(factory)
            .and_then(|tab| lock(&tab.synced).features)
    }

    /// The line's record of `factory` for a pass that settled at `at`, from
    /// the last sync and the last status. `lanes` is its size's concurrency.
    /// The merge guard's holds are the session's, not the app's, so the
    /// record has none: the caller adds them.
    pub fn line_record(
        &self,
        factory: &str,
        at: i64,
        fresh_for: i64,
        lanes: u32,
        shift: Option<queue::line::Shift>,
    ) -> queue::line::Record {
        let allowed = lock(&self.board.status)
            .as_ref()
            .and_then(|s| allowed_of(s, factory));
        let synced = self.board.tabs.get(factory).map(|t| lock(&t.synced));
        let empty = BTreeMap::new();
        let read = synced.as_ref().and_then(|s| {
            let view = s.view.as_ref()?;
            let slots = queue::line::Slots {
                lanes,
                allowed,
                busy: s.running,
            };
            Some((view, s.read_at?, slots))
        });
        queue::line::record(queue::line::Pass {
            factory,
            at,
            fresh_for,
            read,
            created: synced.as_ref().map_or(&empty, |s| &s.created),
            shift,
            holds: None,
        })
    }

    /// Keep what `industry status --json` printed last, for the landing
    /// page, and say in each factory's chat
    /// the alerts that started or ended since the last read
    /// (`alerts::said`). A factory with no chat has its alerts on the page
    /// only.
    pub fn set_status(&self, status: Status) {
        let (lines, news) = {
            let mut kept = lock(&self.board.status);
            let lines = crate::alerts::said(kept.as_ref(), &status);
            let news = status.news(kept.as_ref());
            *kept = Some(status);
            (lines, news)
        };
        for (factory, line) in lines {
            if self.board.tabs.contains_key(&factory) {
                self.note(&factory, &line);
            }
        }
        // Each event once, to the streams open now: no replay.
        for e in news {
            let _ = self.board.changes.send(Change::Event(Box::new(e)));
        }
    }

    /// What the settings say of the factories: the repositories of the ones
    /// the chat speaks to. Their tags come from the status, not from here.
    pub fn set_known(&self, known: Known) {
        *lock(&self.board.known) = known;
    }

    /// What the gate's `usage --json` printed, read at `at`. An answer that
    /// does not read changes nothing and is the caller's failed read.
    pub fn set_usage(&self, answer: wire::Answer, at: i64) -> Result<(), String> {
        let read = Usage::read(answer)?;
        let drawn = ui::usage_read(read.answer())?;
        let mut k = lock(&self.board.usage);
        let before = k.book.clone();
        usage::keep_colours(&mut k.book, &drawn.whole);
        if k.book != before
            && let Err(e) = self.store.set_colours(&k.book)
        {
            eprintln!("industry-workshop: {e}");
        }
        // Under the board's lock, so no page draws one with the other's age.
        self.drawn.set_usage(drawn);
        k.last = Some((read, at));
        k.failed = None;
        drop(k);
        let _ = self.board.changes.send(Change::Usage);
        Ok(())
    }

    /// The token use as the board keeps it now. Drawing from it holds up
    /// nobody: the lock is for the copy alone.
    fn usage_kept(&self) -> UsageKept {
        let k = lock(&self.board.usage);
        // Under the same lock as the answer's time, so the two belong together.
        let read = k.last.as_ref().zip(self.drawn.usage());
        let read = read.map(|((_, at), read)| (read, *at));
        let (book, failed, live) = (k.book.clone(), k.failed, k.live().cloned());
        drop(k);
        UsageKept {
            read: read.map(|(read, at)| (read, self.drawing_at().saturating_sub(at).max(0))),
            book,
            failed,
            live: live.and_then(|l| self.drawn.live(&l)),
        }
    }

    /// Whether an answer of the workshop's own pages to `person`, about the factory
    /// `f`, is for somebody.
    async fn to(self: &Arc<Self>, person: Option<&auth::Person>, f: &str) -> To {
        match self.open_to_all() {
            true => To::Somebody,
            false => self.to_caller(person, f).await,
        }
    }

    /// The same for the person of a call, who may read `f`: by their own right they
    /// are somebody, and else they have what anybody has.
    pub(crate) async fn to_caller(self: &Arc<Self>, person: Option<&auth::Person>, f: &str) -> To {
        let may = person.is_some() && self.own_right(person, f, None).await == Reads::Yes;
        if may { To::Somebody } else { To::Nobody }
    }

    /// `then`, on the panel of every factory as it stands, drawn from what
    /// `part` takes, and when its last read failed: [`Seen::usage_view`] is
    /// what may be shown of it.
    fn usage_view<T>(
        &self,
        part: fn(&ui::TokenUse) -> &ui::spent::Usage,
        then: impl FnOnce(&Panel<'_>, Option<Failure>) -> T,
    ) -> T {
        let kept = self.usage_kept();
        let failed = kept.failed;
        match &kept.read {
            Some((read, age)) => {
                let view = Panel::Read {
                    usage: part(read),
                    book: &kept.book,
                    age: *age,
                    failed: failed.is_some(),
                    live: kept.live.as_deref(),
                };
                then(&view, failed)
            }
            None if failed.is_some() => then(&Panel::Unavailable, failed),
            None => then(&Panel::Unread, failed),
        }
    }

    /// `then`, on the panel of `factory` alone, as `to` may see it: the kept answer narrowed,
    /// with a copy of the colours, so a model looks as it does on the landing
    /// page, a factory with few models never gets `other`, and nothing is
    /// stored. If the narrowed answer does not read it is not available: the
    /// whole answer is never the way out.
    fn factory_view<T>(&self, factory: &str, to: To, then: impl FnOnce(&Panel<'_>) -> T) -> T {
        let kept = self.usage_kept();
        let failed = kept.failed.is_some();
        let Some((read, age)) = kept.read else {
            return then(match failed {
                true => &Panel::Unavailable,
                false => &Panel::Unread,
            });
        };
        let read = read.whole.narrow(factory);
        // Its times were read before.
        let Ok(read) = ui::spent::Usage::read(to.usage(read.answer())) else {
            return then(&Panel::Unavailable);
        };
        let mut book = kept.book;
        usage::keep_colours(&mut book, &read);
        let live = kept.live.map(|l| to.live(usage::live_of(&l, factory)));
        then(&Panel::Read {
            usage: &read,
            book: &book,
            age,
            failed,
            live: live.as_ref(),
        })
    }

    /// What `/usage.json` answers to nobody signed in, whole where there is no
    /// sign-in.
    pub async fn usage_json(self: &Arc<Self>) -> Value {
        // There is no sign-in of theirs to end.
        let seen = self.seen_here(None).await.ok();
        seen.map_or(Value::Null, |seen| json!(seen.usage_json()))
    }

    /// A quiet note in `factory`'s chat.
    pub fn note(&self, factory: &str, text: &str) {
        self.board.note(&self.store, factory, text);
    }

    /// Keeps `line` and tells the windows ([`Board::append`]).
    fn append(&self, factory: &str, line: &Line) -> Option<i64> {
        self.board.append(&self.store, factory, line)
    }

    /// What waits on `factory`'s administrator, as its reports said it. The
    /// rows live in the store, which the session that reads the reports and
    /// this server both reach, so there is one deck and not two. A row whose
    /// report has gone quiet is not sent, so the deck cannot grow for ever.
    /// A deck the store cannot read is an error, not an empty deck.
    fn waits_json(&self, f: &str) -> Result<Option<Value>, String> {
        if !self.board.tabs.contains_key(f) {
            return Ok(None);
        }
        let at = now();
        let held = self.store.waits(f)?;
        Ok(Some(Value::Array(
            held.kept(at)
                .iter()
                .map(|r| {
                    json!({
                        "issue": r.issue,
                        "question": r.question,
                        "options": r.options,
                        "link": r.link,
                        "waiting": at - r.at,
                    })
                })
                .collect(),
        )))
    }

    /// The administrator pressed a row's choice: it is no longer held. The
    /// choice itself goes as their message by `say`, which is what settles
    /// the ask; nothing here claims to have settled it, and the row returns
    /// with the next report that names the wait again.
    fn pressed(&self, f: &str, issue: u64) -> Option<bool> {
        if !self.board.tabs.contains_key(f) {
            return None;
        }
        let mut held = match self.store.waits(f) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("industry-workshop: {f}: {e}");
                return Some(false);
            }
        };
        if !held.pressed(issue) {
            return Some(false);
        }
        if let Err(e) = self.store.set_waits(f, &held) {
            eprintln!("industry-workshop: {f}: {e}");
            return Some(false);
        }
        let _ = self.board.changes.send(Change::Waits(f.to_owned()));
        Some(true)
    }

    /// The factory site's GETs, answered from the route table (#2090).
    /// `f` rides the request's extensions, set here and never from the
    /// wire.
    async fn ask_factory(self: Arc<Self>, req: AxumRequest, f: &str) -> Response<Out> {
        let (mut parts, body) = req.into_parts();
        parts.extensions.insert(FactorySite(f.to_owned()));
        self.ask(
            &self.factory_router,
            factory_router,
            AxumRequest::from_parts(parts, body),
        )
        .await
    }

    /// A host site's ticket page files, from the route table (#2090).
    async fn ask_host(self: Arc<Self>, req: AxumRequest) -> Response<Out> {
        self.ask(&self.host_router, host_router, req).await
    }

    /// The landing site's GETs the arms moved to the table, asked only in
    /// their shapes and with their method (#2090).
    async fn ask_landing(self: Arc<Self>, req: AxumRequest) -> Response<Out> {
        self.ask(&self.landing_router, landing_router, req).await
    }

    /// Health and the page files of the chat and landing sites, from the
    /// route table (#2090).
    async fn ask_site(self: Arc<Self>, req: AxumRequest) -> Response<Out> {
        self.ask(&self.site_router, site_router, req).await
    }

    /// One ask of one table, built once on the first ask: the table's
    /// answer is the whole reply, and no table can fail to answer
    /// (#2090, as the gateway does it).
    async fn ask(
        self: &Arc<Self>,
        cell: &OnceLock<Router<Arc<App>>>,
        build: fn() -> Router<Arc<App>>,
        req: AxumRequest,
    ) -> Response<Out> {
        let mut svc = cell.get_or_init(build).clone().with_state(Arc::clone(self));
        match svc.call(req).await {
            Ok(r) => r,
            Err(e) => match e {},
        }
    }

    /// One ask of the door: the sign-in's table in front of the
    /// dispatcher's fallback, the gate's layer over both, built once on
    /// the first connection (#2090, as `ask`). The layer runs before
    /// either table is matched, so the gate keeps answering ahead of the
    /// sign-in's arms and the dispatcher, as the old gate did inside the
    /// dispatcher.
    async fn ask_door(self: Arc<Self>, req: AxumRequest) -> Response<Out> {
        // An annex's view site holds no session: it is answered here,
        // before the gate, the sign-in's arms and every table, so nothing
        // of theirs reads a cookie or sets one there (#2528).
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        if let Some(Site::AnnexView(annex)) = self.site_of(host, caller::came(req.extensions())) {
            return self.annex_view(&annex, &req);
        }
        let app = Arc::clone(&self);
        let mut svc = self
            .door
            .get_or_init(|| {
                Router::new()
                    .merge(auth_router())
                    .fallback(h_dispatch)
                    .layer(middleware::from_fn_with_state(app, gate_layer))
            })
            .clone()
            .with_state(self);
        match svc.call(req).await {
            Ok(r) => r,
            Err(e) => match e {},
        }
    }

    /// What the gate's layer, the sign-in's arms and the tables do not
    /// answer: the door (`ask_door`) asks it as its fallback (#2090). It is
    /// [`App::dispatch`]'s answer, a call path's plain 404 said as a
    /// problem (#2093); a host that names no site keeps the plain one.
    async fn fallback(self: Arc<Self>, req: AxumRequest) -> Response<Out> {
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        let call = self.site_of(host, caller::came(req.extensions())).is_some()
            && call_path(req.uri().path());
        let r = self.dispatch(req).await;
        if call { as_problem(r) } else { r }
    }

    /// The dispatcher: what the gate's layer, the sign-in's arms and the
    /// tables do not answer, asked through [`App::fallback`]. The sign-in's
    /// table merged in front of the door holds the `/auth/` routes, and the
    /// gate's layer ran over both. The site's and the path's two first
    /// checks keep their place here, answering before every table and
    /// every exemption, as they answered before the old gate.
    async fn dispatch(self: Arc<Self>, req: AxumRequest) -> Response<Out> {
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        let Some(site) = self.site_of(host, caller::came(req.extensions())) else {
            return not_found();
        };
        let path = req.uri().path().to_owned();
        // Caddy's door matches the cleaned path, and this routes on the raw
        // one: a path that climbs, or hides a slash, a dot or a percent, could
        // pass the door as one route and reach another here.
        if !plain_path(&path) {
            let refused = error(StatusCode::BAD_REQUEST, "the path is not a plain one");
            // Under the annex door it is the door's answer too (#2457).
            if site == Site::Industry && obeya_door(&path) {
                return says_served_apis(refused);
            }
            // Under the relay it ends the view's call as refused.
            if site == Site::Industry && relay_route(&path) {
                return relay::refused_path();
            }
            return refused;
        }
        let query = req.uri().query().unwrap_or("").to_owned();
        let method = req.method().clone();
        if let Site::Factory(f) = &site {
            // The route table answers the site's three answers, asked only
            // in the shapes they have: every other method and every other
            // spelling keeps the old path (#2090, read 1 of #2146).
            if method == Method::GET && factory_asked_of_table(&path) {
                return self.ask_factory(req, f).await;
            }
            return self.factory_site(f, &method, &path);
        }
        if let Site::Host(f) = &site {
            // The ticket page's files need no session: the route table
            // answers them; the rest goes to the old path (#2090).
            if method == Method::GET && host_site_file(&path).is_some() {
                return self.ask_host(req).await;
            }
            return self.host_site(f, &method, &path, req).await;
        }
        // Health and the files both sites load ride the route table
        // (#2090, steps 1-2); the old GET arms that mirrored it are gone.
        if method == Method::GET && asked_of_table(&path) {
            return self.ask_site(req).await;
        }
        // An annex's routes hold their own gate, at its door alone.
        if site == Site::Industry && annex_path(&path).is_some() {
            let answer = self.obeya_route(&method, &path, req).await;
            return says_served_apis(answer);
        }
        if site == Site::Industry {
            // The landing table's arms answer the page and the factory's
            // pages, asked only in the shapes they have and with the
            // method each one takes; every other spelling and method
            // keeps the old path (#2090). The arms below answer the
            // press and the two roads that never rode the table: a
            // factory's usage file and its stream (#2163).
            if landing_asked_of_table(&method, &path) {
                return self.ask_landing(req).await;
            }
            let get = method == Method::GET;
            let post = method == Method::POST;
            return match site::segments(path.as_str()).as_slice() {
                ["factory", name, "milestones"] if post => {
                    let name = (*name).to_owned();
                    self.press_milestone(&name, req).await
                }
                ["factory", name, "usage.json"] if get => {
                    self.factory_usage(name, self.to(self.person(&req).as_ref(), name).await)
                }
                // The relay of the annexes' framed views: a read, a
                // stream, or a write that names its method (spec 7.4).
                ["relay", annex, p @ ..] if get => {
                    let (annex, rest) = ((*annex).to_owned(), p.join("/"));
                    self.relay(&annex, &rest, req).await
                }
                ["relay", annex, p @ ..] if post => {
                    let (annex, rest) = ((*annex).to_owned(), p.join("/"));
                    self.relay(&annex, &rest, req).await
                }
                // The shell's ticket page reads and presses through the
                // same answers as the chat site's, under the same path
                // (#2098).
                ["api", f, "ticket", n] if get => self.ticket_json(f, n, req).await,
                ["api", f, "ticket", n, rest] => {
                    let (f, n, rest) = ((*f).to_owned(), (*n).to_owned(), (*rest).to_owned());
                    self.ticket_route(&f, &n, &rest, &method, req).await
                }
                ["factory", name, "live"] if get => {
                    if !lock(&self.board.known).factories.contains(*name) {
                        return not_found();
                    }
                    Arc::clone(&self).live_stream((*name).to_owned(), &req)
                }
                _ => not_found(),
            };
        }
        // The chat's shapes have one owner: `chat_data` below, which
        // holds the whole family, its first-match order and its answers.
        // The table's one arm handler asks it for what the consult
        // admits, and the old path asks it directly for the rest, so
        // both roads answer as the old match did (#2090).
        if chat_asked_of_table(&method, &path) {
            return self.ask(&self.chat_router, chat_router, req).await;
        }
        self.chat_data(&method, &path, &query, req).await
    }

    /// The chat site's whole family: every shape, its first-match order
    /// and its answers, moved out of `handle` so they have one owner
    /// (#2090). The shapes cannot be the table's patterns, because the
    /// order is first-match and matchit cannot keep it: three segments
    /// `/{f}/ticket/{n}` overlap `/api/{f}/{rest}` when a factory is
    /// named `api`, and `POST /api/{f}/messages` is one `/api/{f}/{rest}`
    /// too. So the table resolves nothing: its one fallback handler asks
    /// this, as the old path does for what the consult refuses. The queue
    /// arm reads the door's own accept address, `Peer`, off the request's
    /// extensions, where the accept loop put it and never from the wire,
    /// for the millwright rule. The arms take both request types, the
    /// door's and the table's.
    async fn chat_data<B>(
        self: Arc<Self>,
        method: &Method,
        path: &str,
        query: &str,
        req: Request<B>,
    ) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let parts = site::segments(path);
        match (method, parts.as_slice()) {
            (&Method::GET, [""]) => {
                let person = self.person(&req);
                self.chat_page(&self.reader(person).await, "/")
            }
            // The shell's address for a chat tab (#2098, spec 5's table):
            // the bar's open() writes the path back as a person moves tabs,
            // and a reload of it opens that tab again.
            (&Method::GET, ["chat"]) => {
                let person = self.person(&req);
                self.chat_page(&self.reader(person).await, "/chat")
            }
            (&Method::GET, ["chat", f]) if self.board.tabs.contains_key(*f) => {
                let person = self.person(&req);
                self.chat_page(&self.reader(person).await, path)
            }
            (&Method::GET, ["api", "factories"]) => {
                let person = self.person(&req);
                match self.seen_here(person.as_ref()).await {
                    // The chat looks again while something is missing.
                    Ok(seen) => {
                        let mut r = factories(&seen);
                        if seen.may().asking && r.status() == StatusCode::OK {
                            *r.status_mut() = StatusCode::ACCEPTED;
                        }
                        r
                    }
                    Err(SignedOut) => error(StatusCode::UNAUTHORIZED, "sign in first"),
                }
            }
            (&Method::GET, [f, "ticket", n]) => {
                let person = self.person(&req);
                self.ticket_page(f, n, &self.reader(person).await)
            }
            (&Method::GET, ["api", f, "ticket", n]) => {
                let (f, n) = ((*f).to_owned(), (*n).to_owned());
                self.ticket_json(&f, &n, req).await
            }
            (_, ["api", f, "ticket", n, rest]) => {
                let (f, n, rest) = ((*f).to_owned(), (*n).to_owned(), *rest);
                Arc::clone(&self)
                    .ticket_route(&f, &n, rest, method, req)
                    .await
            }
            (&Method::POST, ["api", f, "messages"]) => {
                let f = (*f).to_owned();
                self.post_message(&f, req).await
            }
            (&Method::GET, ["api", f, "messages", id]) => self.message_answer(f, id, &req),
            (_, ["api", f, rest]) => {
                let Some(tab) = self.board.tabs.get(*f) else {
                    return not_found();
                };
                let f = (*f).to_owned();
                match (method, *rest) {
                    (&Method::GET, "lines") => self.lines(&f, query, "after"),
                    (&Method::GET, "events") => {
                        let viewer = param(query, "viewer");
                        let person = self.person(&req);
                        let person = person.as_ref();
                        self.in_place(person, || {
                            Arc::clone(&self).events(&f, (viewer, person), query, req.headers())
                        })
                    }
                    (&Method::GET, "queue") => self.queue_answer(&f),
                    (&Method::GET, "waits") => self.waits_answer(&f),
                    (&Method::POST, "say") => self.say(&f, tab, req).await,
                    (&Method::POST, "waits") => self.press_wait(&f, tab, req).await,
                    (&Method::POST, "queue") => {
                        // The millwright rule's address rides the request
                        // from the accept loop, never from the wire.
                        let Some(&Peer(peer)) = req.extensions().get::<Peer>() else {
                            return not_found();
                        };
                        match self.mover(&req, peer) {
                            Ok(who) => self.move_queue(&f, tab, req, who).await,
                            Err(r) => *r,
                        }
                    }
                    (&Method::POST, "control") => self.control(&f, tab, &req),
                    _ => not_found(),
                }
            }
            _ => not_found(),
        }
    }

    /// A factory site of the factory `f`: only `/host/` is the workshop's
    /// there, and none of it reads or sets a session (#816). The bridge's
    /// answer and the dashboard's ticket link on to the host site. Each
    /// answer is its own method, so the route table shares one owner with
    /// this dispatcher (#2090).
    fn factory_site(&self, f: &str, method: &Method, path: &str) -> Response<Out> {
        let Some(rest) = path.strip_prefix("/host/") else {
            return not_found();
        };
        if *method == Method::GET && rest == "bridge.json" {
            return self.bridge_json(f);
        }
        match (method, site::segments(rest).as_slice()) {
            (&Method::GET, ["obeya", "ticket", n]) => self.obeya_ticket_link(f, n),
            (&Method::GET, ["ticket", n]) => self.host_ticket_link(f, n),
            _ => not_found(),
        }
    }

    /// `f`'s bridge file, what tehas reads to draw the factory.
    fn bridge_json(&self, f: &str) -> Response<Out> {
        let tickets = self.tickets.get().is_some_and(|t| t.setups.contains_key(f));
        let at = now();
        let answer = bridge_answer(tickets, self.releases_url(f).as_deref(), at);
        let answer = match self.obeya.get().filter(|o| o.serves(f)) {
            Some(o) => {
                let kept = lock(&self.fragments).get(f).cloned();
                fragment::merge(answer, kept.as_ref(), &o.origin, f, at)
            }
            None => answer,
        };
        let mut r = json_answer(StatusCode::OK, &answer);
        r.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        r
    }

    /// An Obeya note's link for ticket `n`, which goes on to the ticket's page
    /// in the shell as [`App::host_ticket_link`] does, while Obeya is on for
    /// `f`: tehas takes a note link only as a path under /host/ or an https://
    /// address, and the landing site may be on http://.
    fn obeya_ticket_link(&self, f: &str, n: &str) -> Response<Out> {
        match self.obeya.get().filter(|o| o.serves(f)) {
            Some(_) => self.host_ticket_link(f, n),
            None => not_found(),
        }
    }

    /// The dashboard's ticket link for `n` (tehas's contract takes a path
    /// under /host/ alone) goes on to the ticket's page in the shell
    /// (#2098, spec 5: the link keeps redirecting, its target moved into
    /// the shell). The target is built from the settings alone: the
    /// landing origin, the factory the door named and a number of digits,
    /// so no part of it comes from the request but those checked parts.
    fn host_ticket_link(&self, f: &str, n: &str) -> Response<Out> {
        match (self.shell_ticket_base(f), ticket_chat::issue_number(n)) {
            (Some(base), Some(n)) => redirect(&format!("{base}{n}"), &[]),
            _ => not_found(),
        }
    }

    /// Where `f`'s tickets open in the shell, without the number: the
    /// landing origin and `/f/<f>/t/`, once the sign-in is set up and
    /// while `f` is a factory of `[workshop]` with ticket pages. None
    /// otherwise, and then nothing links there.
    fn shell_ticket_base(&self, f: &str) -> Option<String> {
        let landing = self.landing_site()?;
        let t = self.tickets.get()?;
        (t.setups.contains_key(f) && self.board.tabs.contains_key(f))
            .then(|| format!("{landing}{}", shell_ticket_path(f, "")))
    }

    /// `f`'s host site: the ticket page, its files and its API at the
    /// root. The page's files need no session; the rest passed the gate's
    /// layer at the door, whose tail holds the hand-off of its session
    /// (#2090).
    async fn host_site(
        self: Arc<Self>,
        f: &str,
        method: &Method,
        path: &str,
        req: AxumRequest,
    ) -> Response<Out> {
        if *method == Method::GET
            && let Some((kind, bytes)) = host_site_file(path)
        {
            return asset_reply(path, kind, Bytes::from_static(bytes), req.headers());
        }
        match (method, site::segments(path).as_slice()) {
            (&Method::GET, ["ticket", n]) => {
                let person = self.person(&req);
                self.host_ticket_page(f, n, &self.reader(person).await)
            }
            (&Method::GET, ["api", "ticket", n]) => self.ticket_json(f, n, req).await,
            (_, ["api", "ticket", n, rest]) => {
                let (n, rest) = ((*n).to_owned(), *rest);
                self.ticket_route(f, &n, rest, method, req).await
            }
            _ => not_found(),
        }
    }

    /// The site a `Host` header names: the chat's, the landing's, a factory
    /// site, or a factory's host site. A site that holds a session goes by
    /// its whole name, which is under the suffix of `[workshop] url`; or it
    /// is one the host's proxy serves, under the suffix of the answer
    /// `names`, when the request came through that proxy. The workshop does
    /// not know that suffix: the proxy's list holds whole names alone.
    fn site_of(&self, host: &str, from: caller::CameFrom) -> Option<Site> {
        let named = site(
            host,
            |f| self.board.tabs.contains_key(f),
            |first| {
                self.auth
                    .get()?
                    .host_factory(first)
                    .filter(|f| self.board.tabs.contains_key(*f))
                    .map(str::to_owned)
            },
            |name| self.annex_names.get().is_some_and(|n| n.contains(name)),
        )?;
        let auth = self.auth.get();
        let Some(url) = auth.map(|a| a.sites.site(false)) else {
            return Some(named);
        };
        // A factory's own site and an annex's view site hold no session, and
        // the first leads to the workshop's own address from any name. The
        // proxy has checked the whole name of what it sends.
        let any = from.1 || matches!(named, Site::Factory(_) | Site::AnnexView(_));
        if any || under(&url, host) || (named == Site::Chat && on_loopback(host)) {
            return Some(named);
        }
        self.say_other_name(host, &url);
        None
    }

    /// Says in the log that a request asked for `host`, a name of ours under
    /// another suffix than `url`'s: once for each name, for the first few.
    fn say_other_name(&self, host: &str, url: &str) {
        if let Some(name) = new_name(&mut lock(&self.other_names), host) {
            eprintln!(
                "industry-workshop: a request asked for {name}, which is not under [workshop] \
                 url, {url}, nor through industry's Caddy: it is answered 404. Open the workshop \
                 at {url}, or put the name people use there. A proxy that sends a name of the \
                 answer `names` has to use that Caddy; sudo industry workshop create mends it"
            );
        }
    }

    /// A ticket's events and presses, `/api/<f>/ticket/<n>/<rest>` on the
    /// chat site and `/api/ticket/<n>/<rest>` on `f`'s host site.
    async fn ticket_route<B>(
        self: Arc<Self>,
        f: &str,
        n: &str,
        rest: &str,
        method: &Method,
        req: Request<B>,
    ) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        match (method, rest) {
            (&Method::GET, "events") => {
                let asker = self.asker(f, &req);
                let person = asker.as_ref().ok().map(|a| a.person.clone());
                let open = || Arc::clone(&self).ticket_events(f, n, asker);
                match person {
                    Some(person) => self.in_place(Some(&person), open),
                    // A refusal, and no stream.
                    None => open(),
                }
            }
            (&Method::POST, "act") => self.ticket_act(f, n, req).await,
            _ => not_found(),
        }
    }

    /// Who signed in with `req`'s cookie, when the site has a sign-in. A
    /// host site reads its own cookie; a factory site has none.
    fn person<B>(&self, req: &Request<B>) -> Option<auth::Person> {
        let cookie = cookies(req.headers());
        let cookie = cookie.as_deref();
        let auth = self.auth.get()?;
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        match self.site_of(host, caller::came(req.extensions())) {
            Some(Site::Host(f)) => auth.person_at(&auth.host_site(&f)?, cookie, now()),
            Some(Site::Factory(_) | Site::AnnexView(_)) | None => None,
            Some(Site::Chat | Site::Industry) => auth.person(cookie, now()),
        }
    }

    /// Refuses a write to a ticket that does not come from the site it was
    /// sent to, the chat site, the landing site (the shell's ticket page)
    /// or a host site, itself. The session cookie
    /// is SameSite=Lax, so a form on a sibling site would carry it: only the
    /// Origin header tells the two apart.
    fn check_origin(
        &self,
        headers: &HeaderMap,
        came: caller::CameFrom,
    ) -> Result<(), Box<Response<Out>>> {
        let from = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok());
        let host = headers
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        let named = self.site_of(host, came);
        let site = self.auth.get().and_then(|a| match named? {
            Site::Chat => Some(a.sites.site(true)),
            Site::Industry => Some(a.sites.site(false)),
            Site::Host(f) => a.host_site(&f),
            Site::Factory(_) | Site::AnnexView(_) => None,
        });
        if site.is_some_and(|s| auth::same_origin(from, &s)) {
            Ok(())
        } else {
            Err(refuse(StatusCode::FORBIDDEN, "press from the site itself"))
        }
    }

    /// Refuses a request that a page makes as another person than the one
    /// signed in now. A page names whom it was drawn for in
    /// [`LOGIN_HEADER`](settings::view::annex::LOGIN_HEADER) and, where it
    /// knows it, the number of their account in
    /// [`ACCOUNT_HEADER`]. Where the
    /// page names no number, or an empty one, the login alone decides; a number
    /// that the sign-in does not have is another account's. The cookie is
    /// the browser's of the moment, so after a change of person in another
    /// tab a press would write as somebody else. A page names them for all it
    /// reads too, its live stream among it: a 409 there makes it load anew.
    /// Asked once, at the door,
    /// for every request, so no press can be without it. The
    /// headers are no proof of anything and give nobody a right: a request
    /// without them, a program's among them, goes on as before. The sign-in's
    /// own routes are left alone, and a call under `/annex/` comes from an
    /// annex, whose person is in its session and not in a cookie. Nothing
    /// else reads the headers or sends them on: who somebody is, the session
    /// says alone. Under the relay the answer is said as the relay's
    /// `refused`, or the view would take it for the annex's own. The page knows
    /// the answer by [`OTHER_PERSON_HEADER`].
    fn check_named(&self, req: &AxumRequest) -> Option<Response<Out>> {
        let path = req.uri().path();
        if path.starts_with("/auth/") || path.starts_with("/annex/") {
            return None;
        }
        let named = req.headers().get(settings::view::annex::LOGIN_HEADER);
        let account = req.headers().get(ACCOUNT_HEADER);
        // An empty one is a number that the page does not know.
        let account = account.filter(|number| !number.is_empty());
        named.or(account)?;
        let person = self.person(req)?;
        let login = &person.login;
        let other_login = named.is_some_and(|named| {
            let same = |n: &str| queue::login::same_login(n.trim(), login);
            !named.to_str().is_ok_and(same)
        });
        // One that the sign-in does not know is not known to be theirs.
        let other_account =
            account.is_some_and(|named| named.as_bytes() != person.account().as_bytes());
        if !other_login && !other_account {
            return None;
        }
        let reads = matches!(*req.method(), Method::GET | Method::HEAD);
        let why = match (other_login, reads) {
            (true, true) => format!(
                "You are signed in as {login} now, and this page was drawn for \
                 somebody else. Load the page again to go on as {login}."
            ),
            (true, false) => format!(
                "You are signed in as {login} now, so nothing was posted. \
                 Load the page again to go on as {login}."
            ),
            (false, true) => "You are signed in to another account now, and this page was \
                              drawn for a different one. Load the page again to go on."
                .to_owned(),
            (false, false) => "You are signed in to another account now, so nothing was \
                               posted. Load the page again to go on."
                .to_owned(),
        };
        let mut r = match relay_route(path) {
            true => relay::said(relay::Said::Refused, StatusCode::CONFLICT, &why),
            false => error(StatusCode::CONFLICT, &why),
        };
        let yes = HeaderValue::from_static("true");
        r.headers_mut().insert(OTHER_PERSON_HEADER, yes);
        Some(r)
    }

    /// The landing site's origin, which names each factory's own site,
    /// where its ticket pages are, once the sign-in is set up.
    pub(crate) fn landing_site(&self) -> Option<String> {
        self.auth.get().map(|a| a.sites.site(false))
    }

    /// The chat's own site, once the sign-in is set up and while the
    /// landing origin names one apart from itself (`Sites::site(true)`
    /// answers the landing origin when it does not).
    pub(crate) fn chat_site(&self) -> Option<String> {
        let sites = &self.auth.get()?.sites;
        let chat = sites.site(true);
        (chat != sites.site(false)).then_some(chat)
    }

    /// `f`'s own site, where its ticket pages are, once the sign-in is set
    /// up and while `f` is a factory of `[workshop]`.
    fn factory_origin(&self, f: &str) -> Option<String> {
        self.auth.get()?.factory_site(f)
    }

    /// The ticket pages' setup of `f` and the issue `n` names, or the
    /// answer: 400 for a number that is not an issue's, of whichever factory,
    /// and 404 for a factory with no ticket pages.
    fn ticket_of(
        &self,
        f: &str,
        n: &str,
    ) -> Result<(&Tickets, &TicketSetup, u64), Box<Response<Out>>> {
        let t = self.tickets.get().ok_or_else(|| Box::new(not_found()))?;
        let n = ticket_chat::issue_number(n).ok_or_else(|| {
            refuse(
                StatusCode::BAD_REQUEST,
                &format!(
                    "the issue number is not a number from 1 to {}",
                    factory_api::ISSUE_MAX
                ),
            )
        })?;
        let setup = t
            .setups
            .get(f)
            .filter(|_| self.board.tabs.contains_key(f))
            .ok_or_else(|| Box::new(not_found()))?;
        Ok((t, setup, n))
    }

    /// Ticket `n` of `setup`'s factory as [`App::read_whole`] reads it, with
    /// the holds that count alone.
    async fn read_issue(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        age: Age,
    ) -> Result<Option<WorkItem>, String> {
        let mut got = self.read_whole(t, setup, n, age).await?;
        if let Some(item) = &mut got {
            self.board.settle(&setup.factory, item, now());
            self.store.recall(&setup.factory, item)?;
        }
        Ok(got)
    }

    /// Ticket `n` of `setup`'s factory, as the board reads it, as old as
    /// `age` allows. One read of a ticket runs at a time: a caller that finds one on its way waits
    /// for it and takes what it read, so two streams opened together cost
    /// one query. [`Age::Now`] waits too but reads again, since what it
    /// follows may have been written after that read began.
    async fn read_whole(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        age: Age,
    ) -> Result<Option<WorkItem>, String> {
        let key = (setup.factory.clone(), n);
        let fresh_for = self.issue_fresh.load(Ordering::Relaxed);
        let kept = || {
            t.read
                .get(&key)
                .filter(|(when, _)| ticket_acts::within(*when, now(), fresh_for))
                .map(|(_, v)| v)
        };
        if age != Age::Now {
            if let Some(v) = kept() {
                return Ok(Some(v));
            }
            if age == Age::Any
                && let Some((_, v)) = t.read.get(&key)
            {
                self.read_behind(t, setup, n);
                return Ok(Some(v));
            }
        }
        let one = Arc::clone(lock(&t.reading).entry(key.clone()).or_default());
        let got = {
            let _turn = one.lock().await;
            match kept().filter(|_| age != Age::Now) {
                Some(v) => Ok(Some(v)),
                None => self.read_now(t, setup, n).await,
            }
        };
        // The last one out takes the lock away; a caller still waiting holds
        // its own handle to it.
        let mut reading = lock(&t.reading);
        if Arc::strong_count(&one) <= 2 {
            reading.remove(&key);
        }
        got
    }

    /// Ticket `n` read through the board now, and kept.
    async fn read_now(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
    ) -> Result<Option<WorkItem>, String> {
        let key = (setup.factory.clone(), n);
        let site = t.site(&setup.factory)?;
        let at = now();
        let started = t.read.start();
        let got = ticket_port::work_item(&site, n)
            .await
            .map_err(|o| ticket_port::app_says(&o))?;
        t.read.keep(started, at, key, got.clone());
        Ok(got)
    }

    /// Reads issue `n` again behind a page that was served the kept read,
    /// and tells every stream of it when what it shows may differ. One such
    /// read at a time for each issue; a failed one keeps the old read.
    fn read_behind(&self, t: &Tickets, setup: &TicketSetup, n: u64) {
        let key = (setup.factory.clone(), n);
        if !t.read.begin_refresh(&key) {
            return;
        }
        let Ok(site) = t.site(&setup.factory) else {
            t.read.end_refresh(&key);
            return;
        };
        let read = Arc::clone(&t.read);
        let changes = self.board.changes.clone();
        // The task makes its own pass, and its handles with it: none is
        // shared with the page that started it.
        tokio::spawn(async move {
            let (started, at) = (read.start(), now());
            let changed = match ticket_port::work_item(&site, n).await {
                Ok(got) => read.keep(started, at, key.clone(), got),
                Err(o) => {
                    eprintln!(
                        "industry-workshop: {} #{n}: a read behind the page: {}",
                        key.0,
                        ticket_port::app_says(&o)
                    );
                    false
                }
            };
            read.end_refresh(&key);
            if changed {
                let _ = changes.send(Change::Ticket(key.0, n));
            }
        });
    }

    /// What `n` waits on, whether it is held on a blocker nobody can name,
    /// and where it sits in an epic, as the last sync saw.
    fn waits_of(&self, f: &str, n: u64) -> (Vec<u64>, bool, Option<(u64, usize)>) {
        let Some(tab) = self.board.tabs.get(f) else {
            return (Vec::new(), false, None);
        };
        let s = lock(&tab.synced);
        match &s.view {
            Some(v) => (
                ticket_chat::waits_of(v, n),
                ticket_chat::unnamed_of(v, n),
                ticket_chat::epic_of(v, n),
            ),
            None => (Vec::new(), false, None),
        }
    }

    /// `who`'s view of ticket `n`: its state, what may be pressed, their
    /// chat and the logbook. 404 when GitHub has no such issue, and 503 when
    /// there is no place to read the factory for `by`.
    async fn ticket_view(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        (who, by): (Whose<'_>, &By),
        age: Age,
    ) -> Result<TicketView, Box<Response<Out>>> {
        let f = setup.factory.as_str();
        // The slow reads run together, so a cold open waits for the
        // slowest of them, not their sum. The history is read whatever the
        // state turns out to be, since the state needs the issue. So is the
        // question, when the last sync's copy of the issue shows one.
        let synced = self
            .board
            .tabs
            .get(f)
            .and_then(|tab| lock(&tab.synced).open.get(&n).cloned());
        let early = synced.is_some_and(|i| {
            let (waits, unnamed, _) = self.waits_of(f, n);
            let now_is = ticket_chat::item_state(&i, setup.managed(), &waits, unnamed);
            self.question_asks(setup, &now_is)
        });
        let (issue, status, history, early_asked) = tokio::join!(
            self.read_issue(t, setup, n, age),
            self.floor_status(by, f),
            self.floor_history(by, f, n),
            async {
                match early {
                    true => Some(self.floor_question(by, f, n, FLOOR_WAIT).await),
                    false => None,
                }
            },
        );
        let issue = match issue {
            Ok(Some(i)) => i,
            Ok(None) => return Err(Box::new(not_found())),
            Err(e) => return Err(untouched(StatusCode::BAD_GATEWAY, &e)),
        };
        let (status, history) = (status.map_err(Busy::said)?, history.map_err(Busy::said)?);
        // A question the sync has not seen yet is read now, with a shorter
        // bound, since it comes after the other reads.
        let (waits, unnamed, _) = self.waits_of(f, n);
        let now_is = ticket_chat::item_state(&issue, setup.managed(), &waits, unnamed);
        let asked = match (self.question_asks(setup, &now_is), early_asked) {
            (false, _) => ticket_chat::Asked::NotAsked,
            (true, Some(asked)) => asked.map_err(Busy::said)?,
            (true, None) => {
                let asked = self.floor_question(by, f, n, QUESTION_LATE_WAIT).await;
                asked.map_err(Busy::said)?
            }
        };
        let (mut v, now_is, epic) = self
            .page_view(setup, n, who, &issue, &asked)
            .map_err(|e| refuse(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
        let floor = (&status, &history, &asked);
        let (progress, lacks) = self.progress_of(f, n, &issue, &now_is, epic, floor);
        v["progress"] = progress;
        let view = TicketView {
            json: v,
            issue,
            now_is,
            lacks,
            status: status.read(),
            history: history.read(),
        };
        Ok(view)
    }

    /// Whether the view of a ticket asks the factory's `tehas question`: on
    /// a managed ticket whose state `now_is` shows a question or a stop, of
    /// a factory the sync found has every feature industry needs.
    fn question_asks(&self, setup: &TicketSetup, now_is: &queue::ticket::Ticket) -> bool {
        use queue::ticket::Ticket;
        setup.managed()
            && matches!(now_is, Ticket::Question | Ticket::NeedsPerson)
            && self.answer_of(&setup.factory) == Some(workshop_sync::Features::Manageable)
    }

    /// What `f`'s `tehas question` says of ticket `n` for a view of it, read
    /// within `bound`: `Unread` when it does not answer in time or does not
    /// read, and then no choice is offered.
    async fn floor_question(
        &self,
        by: &By,
        f: &str,
        n: u64,
        bound: Duration,
    ) -> Result<ticket_chat::Asked, Busy> {
        let Some(reads) = self.factory_reads.get() else {
            return Ok(ticket_chat::Asked::Unread);
        };
        asked_of(f, n, reads.question(by, f, n, bound).await)
    }

    /// The same as it is now, for a press.
    async fn question_now(
        &self,
        by: &By,
        f: &str,
        n: u64,
    ) -> Result<ticket_chat::Asked, Box<Response<Out>>> {
        let Some(reads) = self.factory_reads.get() else {
            return Ok(ticket_chat::Asked::Unread);
        };
        let asked = match reads.question_now(by, f, n, FLOOR_WAIT).await {
            Err(Unread::NotAsked | Unread::Waited) => Err(Unread::Busy),
            asked => asked,
        };
        asked_of(f, n, asked).map_err(Busy::unsent)
    }

    /// `login`'s first view of ticket `n` of `f`, built from the ticket as
    /// a page last read it, while that read is at most a few freshness
    /// periods old, else as the last sync read it (the board's `WorkItem`,
    /// I4 slice 18), and the local store, with no call to GitHub or the
    /// factory. What needs them is unknown in it: the progress line, and
    /// Withdraw and "Change it", which the full view brings. None when
    /// neither has read the ticket.
    fn first_view(&self, f: &str, n: u64, who: Whose<'_>) -> Option<Value> {
        let t = self.tickets.get()?;
        let setup = t.setups.get(f)?;
        // A read older than a few freshness periods is not painted: the full
        // view brings the ticket as it is.
        let fresh_for = self.issue_fresh.load(Ordering::Relaxed);
        let paged = t
            .read
            .get(&(f.to_owned(), n))
            .filter(|(when, _)| {
                ticket_acts::within(*when, now(), fresh_for.saturating_mul(FIRST_VIEW_PERIODS))
            })
            .map(|(_, issue)| issue);
        let issue = match paged {
            Some(mut i) => {
                self.board.settle(f, &mut i, now());
                self.store.recall(f, &mut i).ok()?;
                i
            }
            None => {
                let synced = lock(&self.board.tabs.get(f)?.synced);
                let i = synced.open.get(&n).cloned()?;
                // A hold it says does not count is not known to for ever.
                if synced.judged.at(now()).is_none() && queue::ticket::has_uncounted(&i) {
                    return None;
                }
                i
            }
        };
        let not_asked = ticket_chat::Asked::NotAsked;
        let (mut v, _, _) = self.page_view(setup, n, who, &issue, &not_asked).ok()?;
        v["progress"] = Value::Null;
        v["partial"] = json!(true);
        Some(v)
    }

    /// The page's JSON for `who` from `issue` as it was read, with its
    /// state and place in an epic: the one builder of the first view and
    /// the full one, so the two cannot disagree on state.
    fn page_view(
        &self,
        setup: &TicketSetup,
        n: u64,
        who: Whose<'_>,
        issue: &WorkItem,
        asked: &ticket_chat::Asked,
    ) -> Result<PageView, String> {
        let f = setup.factory.as_str();
        let (waits, unnamed, epic) = self.waits_of(f, n);
        let managed = setup.managed();
        let now_is = ticket_chat::item_state(issue, managed, &waits, unnamed);
        let presses = self.store.presses(f, n)?;
        let history = if managed {
            self.store.ticket(f, n)?.map(|(_, h)| h).unwrap_or_default()
        } else {
            Vec::new()
        };
        let v = ticket_chat::view(&ticket_chat::Page {
            factory: f,
            number: n,
            issue,
            managed,
            now: &now_is,
            epic,
            allowed: setup.takes_from(who.login),
            who,
            presses: &presses,
            history: &history,
            has_answer: self.answer_of(f),
            asked,
        });
        let mut v = v;
        v["pending"] = ticket_chat::pending_json(self.store.pending(f, n)?.as_ref(), now());
        Ok((v, now_is, epic))
    }

    fn ticket_page(&self, f: &str, n: &str, who: &Reader) -> Response<Out> {
        match self.ticket_of(f, n) {
            Ok((_, setup, n)) => {
                let prefix = self.landing_site().unwrap_or_default();
                let path = format!("/{}/ticket/{n}", setup.factory);
                let shell = self.shell_bar(&path, who, &prefix);
                page_under(
                    &shell_policy(&shell),
                    pages::ticket(&setup.factory, n, who.login.as_deref(), Some(&shell)),
                )
            }
            Err(r) => *r,
        }
    }

    /// The ticket page of `f` inside the shell, on the landing site
    /// (#2098). The gate asked for a live session; a workshop with no
    /// sign-in has no shell ticket page, as it has no host site. The page
    /// reads and presses through `/api/<f>/ticket/<n>` on the same site.
    fn shell_ticket_page(&self, f: &str, n: &str, who: &Reader) -> Response<Out> {
        if self.auth.get().is_none() {
            return not_found();
        }
        match self.ticket_of(f, n) {
            Ok((_, setup, n)) => {
                let path = shell_ticket_path(&setup.factory, &n.to_string());
                let shell = self.shell_bar(&path, who, "");
                page_under(
                    &shell_policy(&shell),
                    pages::ticket_at(
                        pages::TicketHome::Chat,
                        &setup.factory,
                        n,
                        who.login.as_deref(),
                        Some(&shell),
                    ),
                )
            }
            Err(r) => *r,
        }
    }

    /// The ticket page of `f` on its host site.
    fn host_ticket_page(&self, f: &str, n: &str, who: &Reader) -> Response<Out> {
        match self.ticket_of(f, n) {
            Ok((_, setup, n)) => {
                let prefix = self.landing_site().unwrap_or_default();
                let path = format!("/ticket/{n}");
                let shell = self.shell_bar(&path, who, &prefix);
                page_under(
                    &shell_policy(&shell),
                    pages::ticket_at(
                        pages::TicketHome::Host,
                        &setup.factory,
                        n,
                        who.login.as_deref(),
                        Some(&shell),
                    ),
                )
            }
            Err(r) => *r,
        }
    }

    async fn ticket_json<B>(&self, f: &str, n: &str, req: Request<B>) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let asker = self.asker(f, &req);
        self.ticket_for(f, n, asker).await
    }

    /// Ticket `n` of `f` as JSON for `asker`, or the refusal of who asks,
    /// which comes after that of a ticket that is none.
    pub(crate) async fn ticket_for(
        &self,
        f: &str,
        n: &str,
        asker: Result<Asker, Box<Response<Out>>>,
    ) -> Response<Out> {
        let (t, setup, n) = match self.ticket_of(f, n) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        let a = match asker {
            Ok(a) => a,
            Err(r) => return *r,
        };
        match self.view_for(t, setup, n, &a).await {
            Ok(v) => json_answer(StatusCode::OK, &v),
            Err(r) => *r,
        }
    }

    /// Who asks about a ticket of `f`: the person its cookie signs in.
    fn asker<B>(&self, _f: &str, req: &Request<B>) -> Result<Asker, Box<Response<Out>>> {
        let person = self
            .person(req)
            .ok_or_else(|| refuse(StatusCode::UNAUTHORIZED, "sign in first"))?;
        Ok(Asker { person })
    }

    /// [`App::view_for`] after a press of `a` was written: a view that
    /// cannot be built is then no refusal of the press.
    async fn shown_after(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        a: &Asker,
    ) -> Result<Value, Box<Response<Out>>> {
        match self.view_for(t, setup, n, a).await {
            Ok(v) => Ok(v),
            Err(r) => {
                eprintln!(
                    "industry-workshop: {}: #{n}: read after a press: {}",
                    setup.factory,
                    r.status()
                );
                Err(refuse(StatusCode::BAD_GATEWAY, DONE_UNSEEN))
            }
        }
    }

    /// The ticket page's JSON for `a`.
    async fn view_for(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        a: &Asker,
    ) -> Result<Value, Box<Response<Out>>> {
        Ok(self.full_view(t, setup, n, a).await?.json)
    }

    async fn full_view(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        a: &Asker,
    ) -> Result<TicketView, Box<Response<Out>>> {
        let by = By::person(a.person.counted_as());
        self.ticket_view(t, setup, n, (whose(&a.person), &by), Age::Any)
            .await
    }

    /// Withdraw or change ticket `n` as `person`, `which` of them, with the
    /// checks of `walk.access`, Obeya's: the person acts' answer when GitHub
    /// took it. The factory and the number are the caller's, never the
    /// body's. GitHub refusing the
    /// token ends the person's sessions, so every page asks for a sign-in.
    /// The ticket is read afresh after, and every stream of it hears.
    #[allow(clippy::too_many_arguments)]
    async fn walk(
        &self,
        walk: &Walk<'_>,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        which: ticket_acts::Walk,
        mut asked: Value,
        person: &auth::Person,
    ) -> Result<Value, Box<Response<Out>>> {
        asked["factory"] = json!(setup.factory);
        asked["number"] = json!(n);
        let repos = lock(&self.board.known).repos.clone();
        let env = ticket_acts::Env {
            kept: walk.kept,
            store: &self.store,
            board: &self.board,
            repos: &repos,
            sites: self.tickets.get().map(|t| &t.sites),
            access: walk.access,
            now: now(),
        };
        let asked = asked.to_string();
        let person = &person.looked_up();
        let r = ticket_acts::walk(&env, which, asked.as_bytes(), person).await;
        if r.status != 200 {
            if r.signed_out {
                self.refused_by_provider(walk.auth, person);
            }
            return Err(Box::new(replied(
                r.status,
                StatusCode::INTERNAL_SERVER_ERROR,
                &r.body,
            )));
        }
        // GitHub changed: the page and every stream of it read it afresh.
        let _ = self.read_issue(t, setup, n, Age::Now).await;
        let _ = self
            .board
            .changes
            .send(Change::Ticket(setup.factory.clone(), n));
        Ok(r.body)
    }

    /// A press on the ticket page: written to GitHub as the person who
    /// pressed, once the server has read the ticket afresh and found the
    /// press may be made. A ticket that is worked on, waits, or changed since
    /// the page was drawn is refused with the page's own words. While it waits
    /// for its turn it goes with its connection, and is not made.
    async fn ticket_act<B>(self: Arc<Self>, f: &str, n: &str, req: Request<B>) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let number = match self.ticket_of(f, n) {
            Ok((_, _, number)) => number,
            Err(r) => return *r,
        };
        let a = match self.asker(f, &req) {
            Ok(a) => a,
            Err(r) => return *r,
        };
        if let Err(r) = self.check_origin(req.headers(), caller::came(req.extensions())) {
            return *r;
        }
        let body = match read_body_up_to(req, logbook::ACT_BODY_MAX).await {
            Ok(b) => b,
            Err(r) => return *r,
        };
        self.ticket_act_as(f, n, number, a, &body, None).await
    }

    /// The press `body` on ticket `n`, `number`, of `f`, by `a`: whoever
    /// calls has found out who asks and from where. `call` is the program's,
    /// where it brings the press.
    ///
    /// Presses on one ticket are made one after the other, whoever presses and
    /// by whichever of the two ways, so a press that a browser sent twice finds
    /// what the first of them did. One that waited right behind an equal press
    /// of the same person, which ended well, is not made and has that one's
    /// answer. One whose caller goes away while it waits is not made; one that
    /// has its turn runs to its end. Between the turn and all else is the one
    /// place where the person is asked for again ([`App::may_still_press`]).
    async fn ticket_act_as(
        self: Arc<Self>,
        f: &str,
        n: &str,
        number: u64,
        a: Asker,
        body: &[u8],
        call: Option<&Call>,
    ) -> Response<Out> {
        let Ok(asked) = serde_json::from_slice::<Value>(body) else {
            return error(StatusCode::BAD_REQUEST, "the body is not a press");
        };
        if asked["kind"] != "log" && body.len() > BODY_MAX {
            // Only the logbook's text is longer than any other body.
            return *refuse(StatusCode::PAYLOAD_TOO_LARGE, TOO_BIG);
        }
        let turns = match self.ticket_of(f, n) {
            Ok((t, _, _)) => t.turn(f, number),
            Err(r) => return *r,
        };
        let press = turns.arrives(Arc::new(What {
            by: Presser::of(&a.person),
            asked: asked.clone(),
        }));
        let wait = Duration::from_millis(self.turn_wait.load(Ordering::Relaxed));
        let mut turn = if let Some(mut turn) = press.turn_now() {
            // It waited behind none, so no answer that is kept is its own.
            *turn = None;
            turn
        } else {
            let turn = press.turn_within(wait);
            let turn = match call {
                None => Some(turn.await),
                Some(call) => call.waits(turn).await,
            };
            match turn {
                Some(Some(turn)) => turn,
                // One whose sign-in ended meanwhile is told nothing of the
                // ticket.
                Some(None) if !self.is_signed_in(&a.person) => {
                    return error(StatusCode::UNAUTHORIZED, "sign in first");
                }
                Some(None) => return error(StatusCode::GATEWAY_TIMEOUT, TURN_TAKEN),
                // Its call is over. An equal press may be made all the same,
                // and then "not done" would not be the truth.
                None if press.may_be_done() => {
                    return error(StatusCode::GATEWAY_TIMEOUT, LOOK_FIRST);
                }
                None => return *untouched(StatusCode::SERVICE_UNAVAILABLE, NOT_MADE),
            }
        };
        // Asked before the answer that is kept, too: that shows the ticket.
        if let Err(r) = self.may_still_press(f, &press.what, &a, &turn).await {
            return *r;
        }
        // A press is found here by those that waited for it alone: whoever has
        // the turn at once, and a press from Obeya that has it, empties this.
        if let Some(last) = turn.take()
            && last.0 == press.what
        {
            return pressed(turn.insert(last).1.clone());
        }
        let (f, n) = (f.to_owned(), n.to_owned());
        to_its_end(async move {
            let done = if asked["kind"] == "log" {
                self.press_logbook(&f, number, a, &asked).await
            } else {
                self.act_as(&f, &n, &a, asked).await
            };
            match done {
                Ok(v) => {
                    *turn = Some((Arc::clone(&press.what), v.clone()));
                    pressed(v)
                }
                Err(r) => *r,
            }
        })
        .await
    }

    /// What a press is asked once it has its turn, since the wait can outlast
    /// a sign-in and a right: first whether `a` is still signed in, then
    /// whether they may read `f`'s repository, as [`App::read_gate`] says it
    /// and from what that has kept. Then once more whether `a` is signed in, as
    /// a sign-out can come during that question: whoever lends the token may not
    /// know of it. `last` is the press before it.
    async fn may_still_press(
        self: &Arc<Self>,
        f: &str,
        what: &What,
        a: &Asker,
        last: &Last,
    ) -> Result<(), Box<Response<Out>>> {
        let signed_out = || Err(untouched(StatusCode::UNAUTHORIZED, "sign in first"));
        if !self.is_signed_in(&a.person) {
            return signed_out();
        }
        let refused = self.read_gate(&a.person, f).await;
        if !self.is_signed_in(&a.person) {
            return signed_out();
        }
        let Some(refused) = refused else {
            return Ok(());
        };
        let refused = Box::new(refused);
        if last.as_ref().is_some_and(|last| *last.0 == *what) {
            // The same press was made, so nothing is said of what was not.
            return Err(refused);
        }
        if reader::is_doubt(&refused) && what.asked["kind"] == "log" {
            // It asks this itself, and knows whether its key has posted.
            return Ok(());
        }
        Err(logbook::wrote_nothing(refused))
    }

    /// Whether the sign-in `person` came with has not ended.
    fn is_signed_in(&self, person: &auth::Person) -> bool {
        let now = Moment::now();
        match person.by_handle() {
            true => self.people.is_there(person.key(), now),
            false => {
                let auth = self.auth.get();
                auth.is_some_and(|auth| auth.is_there(person.key(), now.wall))
            }
        }
    }

    /// [`App::ticket_act_as`] once the asker and the press are known.
    async fn act_as(
        &self,
        f: &str,
        n: &str,
        a: &Asker,
        mut asked: Value,
    ) -> Result<Value, Box<Response<Out>>> {
        if asked["kind"] == "refine" {
            return Err(refuse(StatusCode::BAD_REQUEST, ticket_chat::REFINE_REMOVED));
        }
        let (t, setup, n) = self.ticket_of(f, n)?;
        let person = &a.person;
        // The question the page showed the person, beside every form of a
        // press; only what answers one is held to it.
        let shown =
            match asked.as_object_mut().and_then(|o| o.remove("question")) {
                None | Some(Value::Null) => None,
                Some(id) => Some(id.as_u64().filter(|id| *id > 0).ok_or_else(|| {
                    refuse(StatusCode::BAD_REQUEST, "the question is not a number")
                })?),
            };
        if asked.get("by").is_some() {
            let ask = serde_json::from_value::<ticket_chat::AnswerBody>(asked)
                .map_err(|_| refuse(StatusCode::BAD_REQUEST, "the body is not a press"))
                .and_then(|body| {
                    ticket_chat::answer_press(&body, n)
                        .map_err(|why| refuse(StatusCode::BAD_REQUEST, why))
                })?;
            let by = By::person(person.counted_as());
            self.answer_routed(t, setup, n, (person, &by), &ask, shown)
                .await?;
            return self.shown_after(t, setup, n, a).await;
        }
        // An answer is the press with `by`, above: `{"kind": "answer"}`
        // alone names no word and is no press. The logbook's has its own
        // path, [`App::press_logbook`].
        let action = match serde_json::from_value::<queue::ticket::Action>(asked) {
            Ok(queue::ticket::Action::Log { .. } | queue::ticket::Action::Answer { .. })
            | Err(_) => {
                return Err(refuse(StatusCode::BAD_REQUEST, "the body is not a press"));
            }
            Ok(a) => a,
        };
        // A reply is held to its question before its note is written: one
        // that is written already is only brought to its end.
        if shown.is_some()
            && matches!(action, queue::ticket::Action::Reply { .. })
            && self.cut_of(f, n, whose(person), &action)?.is_none()
        {
            let by = By::person(person.counted_as());
            let now_asked = self.question_now(&by, f, n).await?;
            still_shown(shown, &now_asked)?;
        }
        // The page's press reads the cut itself, as the ticket page does.
        let done = self
            .press_on(t, setup, n, person, &action, None, |_| Ok(()))
            .await;
        if let Err(r) = done {
            return Err(logbook::as_said(r).await);
        }
        self.shown_after(t, setup, n, a).await
    }

    /// `action` on ticket `n` as `person`, with every check the ticket page
    /// makes, written to GitHub with their token: the one path of a press,
    /// so the millwright and every page see an ordinary person's press,
    /// whoever sent it.
    /// `check` sees the issue as just read, before anything is decided from
    /// it. `gate_cut` is the cut this press was let through on where a
    /// route read it already: Some says that read binds this press, and the
    /// press acts on that cut or is turned away; None lets the press read
    /// the cut itself. The answer is the address of the comment posted.
    #[allow(clippy::too_many_arguments)]
    async fn press_on(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        person: &auth::Person,
        action: &queue::ticket::Action,
        gate_cut: Option<Option<ticket_chat::Cut>>,
        check: impl FnOnce(&WorkItem) -> Result<(), Box<Response<Out>>>,
    ) -> Result<String, Box<Response<Out>>> {
        // A close needs what the queue read, which the state alone does not
        // say: it has its own path.
        if let queue::ticket::Action::Close { .. } = action {
            return self
                .close_on(t, setup, n, person, action)
                .await
                .map(|(url, _)| url);
        }
        let f = setup.factory.as_str();
        let login = person.login.as_str();
        self.press_local_refusal(f, setup, n, person, action)?;
        let issue = match self.read_issue(t, setup, n, Age::Now).await {
            Ok(Some(i)) => i,
            Ok(None) => return Err(Box::new(not_found())),
            Err(e) => return Err(untouched(StatusCode::BAD_GATEWAY, &e)),
        };
        check(&issue)?;
        // A press of the same action GitHub took part of is finished first,
        // and by one press only: the cut is taken once, so a waiting
        // repeat that finds it taken is turned away rather than becoming a
        // fresh press of the same comment.
        let cut = match gate_cut {
            Some(cut) => cut,
            None => self.cut_of(f, n, whose(person), action)?,
        };
        let moves = matches!(action, queue::ticket::Action::Top);
        if let Some(cut) = cut {
            // The state is not asked again, and who may move the order is.
            if moves && !setup.takes_from(login) {
                return Err(refuse(StatusCode::CONFLICT, ticket_chat::NOT_ALLOWED));
            }
            self.take_cut(f, n, whose(person), &cut)
                .map_err(logbook::begun)?;
            let url = self.finish_cut(t, setup, n, person, &cut, &issue).await?;
            if moves {
                self.to_top(f, n).await.map_err(logbook::begun)?;
            }
            return Ok(url);
        }
        let step = self.state_refusal(f, n, setup, &issue, action, login)?;
        if moves {
            // Whether it can be moved, before anything is written.
            self.on_top(f, n)?;
        }
        let url = self
            .write_press(t, setup, n, person, action, &step, None)
            .await?;
        if moves {
            self.to_top(f, n).await.map_err(logbook::begun)?;
        }
        Ok(url)
    }

    /// The walls a press meets that the ticket state says nothing of: the
    /// labels-only wall of an unmanaged factory, the person's own sign-in,
    /// and a press of the same action still waiting. The keyed comment
    /// asks them before it claims its key, so a refusal there leaves no
    /// claim behind.
    fn press_local_refusal(
        &self,
        f: &str,
        setup: &TicketSetup,
        n: u64,
        person: &auth::Person,
        action: &queue::ticket::Action,
    ) -> Result<(), Box<Response<Out>>> {
        if !setup.managed() && !matches!(action, queue::ticket::Action::Log { .. }) {
            return Err(refuse(StatusCode::CONFLICT, ticket_chat::LABELS_ONLY));
        }
        // Every press is written as the person; tehas counts a reply only
        // as theirs, so there is no other account to fall back on.
        if person.token().is_empty() {
            return Err(refuse(StatusCode::CONFLICT, ticket_chat::NO_OWN_SIGN_IN));
        }
        let pending = self
            .store
            .pending(f, n)
            .map_err(|e| untouched(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
        if pending
            .as_ref()
            .is_some_and(|p| ticket_chat::repeats(p, action, now()))
        {
            return Err(refuse(StatusCode::CONFLICT, ticket_chat::SENT));
        }
        Ok(())
    }

    /// What the state of `issue` says of `action` as `login`: the waits,
    /// the state itself, and what the rule makes of the press. A refusal
    /// answers 409 with the why; the Ok answer is the step a press would
    /// write. A press with a finishable cut never comes here: its end was
    /// decided when it was first pressed, and the half-applied state it
    /// left must not refuse its end.
    fn state_refusal(
        &self,
        f: &str,
        n: u64,
        setup: &TicketSetup,
        issue: &WorkItem,
        action: &queue::ticket::Action,
        login: &str,
    ) -> Result<queue::ticket::Step, Box<Response<Out>>> {
        let (waits, unnamed, _) = self.waits_of(f, n);
        let mut issue = issue.clone();
        if let queue::ticket::Action::Hold { .. } = action {
            // A hold not known to count may turn out not to, so it never
            // stands in the way of another person's.
            let counted = self.board.judged(f, now()).counted;
            let mut unsure = queue::ticket::holders(&issue);
            unsure.retain(|l| !counted.contains(l) && !setup.takes_from(l));
            queue::ticket::settle(&mut issue, &unsure);
        }
        let now_is = ticket_chat::item_state(&issue, setup.managed(), &waits, unnamed);
        if let Some(why) = ticket_chat::refused(&now_is, action, login, setup.takes_from(login)) {
            return Err(refuse(StatusCode::CONFLICT, &why));
        }
        queue::ticket::act(&now_is, action, login).map_err(|why| refuse(StatusCode::CONFLICT, &why))
    }

    /// An answer press on ticket `n` as `person`, decided by
    /// `ticket_chat::answer_route` before anything runs: sent to the
    /// factory's `tehas answer`, or refused before the sync has found the
    /// factory has every feature industry needs.
    async fn answer_routed(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        (person, by): (&auth::Person, &By),
        ask: &factory_api::factory::AnswerAsk,
        shown: Option<u64>,
    ) -> Result<(), Box<Response<Out>>> {
        if !setup.managed() {
            return Err(refuse(StatusCode::CONFLICT, ticket_chat::LABELS_ONLY));
        }
        ticket_chat::answer_route(self.answer_of(&setup.factory))
            .map_err(|why| refuse(StatusCode::SERVICE_UNAVAILABLE, &why.says()))?;
        self.answer_on(t, setup, n, (person, by), ask, shown).await
    }

    /// The answer press of industry 2.0: `ask` to the question ticket `n`
    /// waits on, for `person`, through the factory's `tehas answer`
    /// (factory-api's `Factory::answer`, by the gate), beside a reply on
    /// GitHub. tehas trusts `--by`, so the answer names the person signed in
    /// and only an account the factory takes work from. Nothing happens at
    /// once: the factory's next poll acts on it, so it waits as pending, and
    /// the chats about the ticket say it as every press. `shown` is the
    /// question the person was shown, when the press names it.
    async fn answer_on(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        (person, by): (&auth::Person, &By),
        ask: &factory_api::factory::AnswerAsk,
        shown: Option<u64>,
    ) -> Result<(), Box<Response<Out>>> {
        use factory_api::factory::AnswerOutcome;
        let f = setup.factory.as_str();
        let login = person.login.as_str();
        if !setup.managed() {
            return Err(refuse(StatusCode::CONFLICT, ticket_chat::LABELS_ONLY));
        }
        if !queue::login::same_login(ask.by(), login) {
            return Err(refuse(StatusCode::FORBIDDEN, ticket_chat::ANSWER_NOT_YOURS));
        }
        if !setup.takes_from(login) {
            return Err(refuse(StatusCode::CONFLICT, ticket_chat::NOT_ALLOWED));
        }
        // The press as the chats and the pending record name it: the
        // choice's word.
        let action = queue::ticket::Action::Answer {
            choice: ask
                .choice()
                .word()
                .unwrap_or_else(|| ticket_chat::TEXT.to_owned()),
        };
        let pending = self
            .store
            .pending(f, n)
            .map_err(|e| untouched(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
        if pending
            .as_ref()
            .is_some_and(|p| ticket_chat::repeats(p, &action, now()))
        {
            return Err(refuse(StatusCode::CONFLICT, ticket_chat::SENT));
        }
        let Some(reads) = self.factory_reads.get() else {
            return Err(refuse(
                StatusCode::SERVICE_UNAVAILABLE,
                "The factory cannot be reached for an answer.",
            ));
        };
        // The question that waits now, not the one the page was drawn
        // with: a kind industry does not know takes no answer from here.
        let asked = self.question_now(by, f, n).await?;
        ticket_chat::answer_asked(&asked).map_err(|why| refuse(StatusCode::CONFLICT, why))?;
        still_shown(shown, &asked)?;
        let Some(answered) = reads.answer(by, f, ask).await else {
            return Err(Busy::unsent(Busy));
        };
        match answered {
            Ok(AnswerOutcome::Recorded { .. }) => {}
            Ok(AnswerOutcome::NotAllowed) => {
                return Err(refuse(StatusCode::CONFLICT, ticket_chat::NOT_ALLOWED));
            }
            Ok(AnswerOutcome::NothingWaits) => {
                return Err(refuse(StatusCode::CONFLICT, ticket_chat::NOTHING_WAITS));
            }
            // The workshop sends only what tehas takes, so a refused argument
            // is a factory that reads the verb otherwise: nothing was kept.
            Ok(AnswerOutcome::BadArgument | AnswerOutcome::StoreFailed) => {
                return Err(untouched(StatusCode::BAD_GATEWAY, ticket_chat::NOT_KEPT));
            }
            Err(workshop_sync::AnswerFault::Unknown) => {
                eprintln!("industry-workshop: {f}: #{n}: tehas answer: no answer in time");
                return Err(refuse(
                    StatusCode::GATEWAY_TIMEOUT,
                    ticket_chat::ANSWER_UNKNOWN,
                ));
            }
            Err(workshop_sync::AnswerFault::Failed(e)) => {
                eprintln!("industry-workshop: {f}: #{n}: tehas answer: {e}");
                return Err(refuse(StatusCode::BAD_GATEWAY, ticket_chat::MAYBE_KEPT));
            }
        }
        self.keep_press(t, f, n, whose(person), &action, None);
        Ok(())
    }

    /// Closes ticket `n` as `person`, as [`App::press_on`] presses: the
    /// issue read afresh, the close decided by `queue::ticket::close` from
    /// it and from the queue's last read, written with their token. The
    /// answer is the address of the comment posted and what to say of it.
    async fn close_on(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        person: &auth::Person,
        action: &queue::ticket::Action,
    ) -> Result<(String, String), Box<Response<Out>>> {
        let queue::ticket::Action::Close { reason, of, note } = action else {
            return Err(refuse(StatusCode::BAD_REQUEST, "the body is not a close"));
        };
        let f = setup.factory.as_str();
        if !setup.managed() {
            return Err(refuse(StatusCode::CONFLICT, ticket_chat::LABELS_ONLY));
        }
        let issue = match self.read_issue(t, setup, n, Age::Now).await {
            Ok(Some(i)) => i,
            Ok(None) => return Err(Box::new(not_found())),
            Err(e) => return Err(untouched(StatusCode::BAD_GATEWAY, &e)),
        };
        // A close GitHub took part of is finished first, as any press, and
        // by the one press that takes its cut.
        let cut = self.cut_of(f, n, whose(person), action)?;
        // Of one that was closed and is open again, the marks alone would leave it
        // open: that one is closed anew.
        let cut = cut.filter(|c| !c.closed_with_marks_left() || !ticket_chat::is_open(&issue));
        if let Some(cut) = cut {
            self.take_cut(f, n, whose(person), &cut)
                .map_err(logbook::begun)?;
            let url = match cut.closed_with_marks_left() {
                true => String::new(),
                false => self.finish_cut(t, setup, n, person, &cut, &issue).await?,
            };
            self.marks_off(t, setup, n, person, action, &cut).await?;
            return Ok((url, ticket_chat::pressed(action, &person.login)));
        }
        // Whether the number a duplicate names is a ticket, read only when
        // the rule asks it.
        let of_found = match (reason, of) {
            (queue::ticket::Reason::Duplicate, Some(m)) if *m != n => {
                let site = t
                    .site(f)
                    .map_err(|e| untouched(StatusCode::BAD_GATEWAY, &e))?;
                ticket_port::is_ticket(&site, *m)
                    .await
                    .map_err(|o| untouched(StatusCode::BAD_GATEWAY, &ticket_port::app_says(&o)))?
            }
            _ => true,
        };
        let Some(closing) = self.closing_of(f, n, &issue, of_found) else {
            return Err(refuse(
                StatusCode::CONFLICT,
                "The work order has not been read yet.",
            ));
        };
        let (waits, unnamed, _) = self.waits_of(f, n);
        let now_is = ticket_chat::item_state(&issue, setup.managed(), &waits, unnamed);
        let closed = queue::ticket::close(
            &now_is,
            &closing,
            *reason,
            *of,
            note.as_deref(),
            &person.login,
        )
        .map_err(|why| refuse(StatusCode::CONFLICT, &why))?;
        let started = now();
        let (first, after) = closed.step.close_first();
        let url = self
            .write_press(t, setup, n, person, action, &first, *of)
            .await?;
        let mut left = ticket_chat::port_step(&after, None).unwrap_or_default();
        left.note = Some(first.comment);
        let cut = ticket_chat::Cut::of(action, &left, &[], None, started);
        self.marks_off(t, setup, n, person, action, &cut).await?;
        Ok((url, closed.said))
    }

    /// Takes the marks off that a close takes off, all of them, once ticket `n` is
    /// closed: none has to be read before, and one that was put on meanwhile goes
    /// too. The answer of a failure says that the ticket is closed and what may
    /// still be on it. `cut` is the close: with the marks that are left it is kept
    /// from before the first of them is taken off, so that the next press of it
    /// finishes them, also after a stop of the workshop in between.
    async fn marks_off(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        person: &auth::Person,
        action: &queue::ticket::Action,
        cut: &ticket_chat::Cut,
    ) -> Result<(), Box<Response<Out>>> {
        let f = setup.factory.as_str();
        let step = tehas_ports::Step {
            unmark: queue::ticket::CLOSE_REMOVES
                .iter()
                .map(|l| queue::ticket::mark_of(l))
                .collect(),
            ..tehas_ports::Step::default()
        };
        let mut left = step.clone();
        left.note.clone_from(&cut.note);
        let keep = |done: &[tehas_ports::StepPart]| {
            let cut = ticket_chat::Cut::of(action, &left, done, cut.posted.clone(), cut.at);
            if let Err(e) = self.store.set_cut(f, n, whose(person), &cut, now()) {
                eprintln!("industry-workshop: {f}: #{n}: {e}");
            }
            cut
        };
        keep(&[]);
        let person = &person.looked_up();
        let (done, why) = match t.site(f) {
            Ok(site) => {
                let key = self.hold_person(person);
                match ticket_port::press(&site, key, n, step.clone()).await {
                    ticket_port::Pressed::Done(_) => {
                        if let Err(e) = self.store.clear_cut(f, n, whose(person)) {
                            eprintln!("industry-workshop: {f}: #{n}: {e}");
                        }
                        self.tell_ticket(t, f, n);
                        return Ok(());
                    }
                    ticket_port::Pressed::Cut { done, why, .. } => (done, Some(why)),
                    ticket_port::Pressed::Unsure(o) | ticket_port::Pressed::Failed(o) => {
                        (Vec::new(), Some(o))
                    }
                }
            }
            Err(e) => {
                eprintln!("industry-workshop: {f}: #{n}: {e}");
                (Vec::new(), None)
            }
        };
        self.tell_ticket(t, f, n);
        let cut = keep(&done);
        if why == Some(tehas_ports::Outcome::SignedOut)
            && let Some(auth) = self.auth.get()
        {
            self.refused_by_provider(auth, person);
        }
        let on: Vec<String> = cut
            .finish()
            .unmark
            .iter()
            .map(queue::ticket::label_of)
            .collect();
        let why = why.map_or_else(String::new, |o| format!(" {}", ticket_port::says(&o)));
        let says = format!(
            "#{n} is closed, but not all of its labels could be taken off.{why} Press Close again \
             within 30 minutes of the first time: that takes them off. Or look on {} for {} and \
             take off what is there before somebody opens the ticket again, or the factory may \
             start it.",
            port_site::entry::label(),
            on.join(", "),
        );
        eprintln!("industry-workshop: {f}: #{n}: a press: {says}");
        Err(logbook::begun(refuse(StatusCode::BAD_GATEWAY, &says)))
    }

    /// Every page reads ticket `n` of `f` afresh.
    fn tell_ticket(&self, t: &Tickets, f: &str, n: u64) {
        t.read.forget(&(f.to_owned(), n));
        if let Some(tab) = self.board.tabs.get(f) {
            tab.sync.notify_one();
        }
        let _ = self.board.changes.send(Change::Ticket(f.to_owned(), n));
    }

    /// What closing `n` needs beyond its state, from the queue's last read
    /// of `f` and the issue as read; None before the first read, when
    /// whether it is being worked on cannot be told.
    fn closing_of(
        &self,
        f: &str,
        n: u64,
        issue: &WorkItem,
        of_found: bool,
    ) -> Option<queue::ticket::Closing> {
        let view = self.board.tabs.get(f)?;
        let view = lock(&view.synced).view.clone()?;
        Some(queue::ticket::Closing {
            number: n,
            open: ticket_chat::is_open(issue),
            underway: queue::release::underway(&view, n),
            open_parts: view.epics.get(&n).map_or(0, |e| e.parts.len()),
            pull: workshop_sync::obeya::item_open_pulls(issue)
                .first()
                .copied(),
            of_found,
        })
    }

    /// Writes `step` of `action` on ticket `n` as `person`, through the
    /// tickets port with their own token, keeps the press in the chats
    /// about it and tells every page: the tail of every press. `of` is the
    /// ticket a duplicate names. The answer is the address of the note the
    /// press posted.
    ///
    /// A token GitHub no longer takes (`Outcome::SignedOut`) ends the
    /// person's sessions everywhere, except a sign-in that opened after the
    /// code host was asked, as Obeya's writes do; the site
    /// drops it, so a press that finds it after that sends nothing. A press
    /// cut after its note is in the logbook and not whole on the ticket: it
    /// is kept in the chats as written, waits as nothing, and is said as
    /// failed, so the person presses again.
    #[allow(clippy::too_many_arguments)]
    async fn write_press(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        person: &auth::Person,
        action: &queue::ticket::Action,
        step: &queue::ticket::Step,
        of: Option<u64>,
    ) -> Result<String, Box<Response<Out>>> {
        let Some(step) = ticket_chat::port_step(step, of) else {
            return Err(untouched(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the press names a label or a ticket the workshop cannot write",
            ));
        };
        self.send_press(t, setup, n, person, action, step, None)
            .await
    }

    /// `who`'s cut press of `action` on `n` that a press of the same
    /// action finishes (`ticket_chat::Cut`); None when there is none, or it
    /// is stale, and then it is dropped.
    fn cut_of(
        &self,
        f: &str,
        n: u64,
        who: Whose<'_>,
        action: &queue::ticket::Action,
    ) -> Result<Option<ticket_chat::Cut>, Box<Response<Out>>> {
        let at = now();
        let cut = self
            .store
            .cut(f, n, who)
            .map_err(|e| untouched(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
        match cut {
            Some(c) if c.stale(at) => {
                if let Err(e) = self.store.clear_stale_cuts(f, n, who, at) {
                    eprintln!("industry-workshop: {f}: #{n}: {e}");
                }
                Ok(None)
            }
            Some(c) if c.action == *action => Ok(Some(c)),
            _ => Ok(None),
        }
    }

    /// A finished cut is the end of one press: this press takes it, and one
    /// take has one winner. A press that finds the cut already taken posts
    /// nothing and is answered 409.
    fn take_cut(
        &self,
        f: &str,
        n: u64,
        who: Whose<'_>,
        cut: &ticket_chat::Cut,
    ) -> Result<(), Box<Response<Out>>> {
        let taken = self
            .store
            .take_cut(f, n, who, cut.at)
            .map_err(|e| untouched(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
        if taken {
            Ok(())
        } else {
            Err(refuse(StatusCode::CONFLICT, CUT_TAKEN))
        }
    }

    /// Finishes `cut`, settled by `issue`, read just now: its note found,
    /// the parts left alone are applied; not found, the press is posted
    /// again whole. Neither the state nor the rule is asked again: the
    /// press was decided when it was first pressed, and the half-applied
    /// state it left must not refuse its end.
    async fn finish_cut(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        person: &auth::Person,
        cut: &ticket_chat::Cut,
        issue: &WorkItem,
    ) -> Result<String, Box<Response<Out>>> {
        let note = cut.note_on(issue, whose(person));
        let noted = note.is_some();
        let step = if noted { cut.finish() } else { cut.again() };
        let base = (cut, note.map(|c| c.link.as_str().to_owned()));
        let done = self
            .send_press(t, setup, n, person, &cut.action, step, Some(base))
            .await;
        done.map_err(|r| if noted { logbook::begun(r) } else { r })
    }

    /// Sends `step` of `action` as `person` and keeps what came of it: a
    /// whole press in the chats and as pending, as every press; a press
    /// GitHub took part of as a cut (`ticket_chat::Cut`), which the next
    /// press of the same action finishes. `base` is the cut this finishes,
    /// with the address of its note where that is on the ticket.
    /// A token that ends in the middle of a press answers the one plain
    /// sentence, with the session ended beside it.
    #[allow(clippy::too_many_arguments)]
    async fn send_press(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        person: &auth::Person,
        action: &queue::ticket::Action,
        step: tehas_ports::Step,
        base: Option<(&ticket_chat::Cut, Option<String>)>,
    ) -> Result<String, Box<Response<Out>>> {
        let f = setup.factory.as_str();
        let (base, found) = base.map_or((None, None), |(cut, at)| (Some(cut), at));
        // The cut this finishes was taken before the press (`take_cut`). A
        // press that applied nothing puts it back, or the next one would
        // not know the note and post it again.
        let put_back = || {
            if let Some(b) = base
                && let Err(e) = self.store.set_cut(f, n, whose(person), b, now())
            {
                eprintln!("industry-workshop: {f}: #{n}: {e}");
            }
        };
        let site = t.site(f).map_err(|e| {
            put_back();
            untouched(StatusCode::BAD_GATEWAY, &e)
        })?;
        let person = &person.looked_up();
        let key = self.hold_person(person);
        let started = base.map_or_else(now, |c| c.at);
        let failed = |o: &tehas_ports::Outcome, says: String| {
            eprintln!("industry-workshop: {f}: #{n}: a press: {says}");
            if *o == tehas_ports::Outcome::SignedOut
                && let Some(auth) = self.auth.get()
            {
                self.refused_by_provider(auth, person);
                return refuse(StatusCode::UNAUTHORIZED, "sign in first");
            }
            // Of one that may have begun, `begun` takes this mark away.
            untouched(StatusCode::BAD_GATEWAY, &says)
        };
        // What is left to finish, the note as first pressed kept to find it by.
        let keep = |mut cut: ticket_chat::Cut| {
            if let Some(b) = base {
                cut.note.clone_from(&b.note);
                cut.markers.clone_from(&b.markers);
                cut.posted = cut.posted.or_else(|| b.posted.clone());
            }
            if let Err(e) = self.store.set_cut(f, n, whose(person), &cut, now()) {
                eprintln!("industry-workshop: {f}: #{n}: {e}");
            }
        };
        let url = match ticket_port::press(&site, key, n, step.clone()).await {
            ticket_port::Pressed::Done(link) => link.or(found).unwrap_or_default(),
            ticket_port::Pressed::Failed(o) => {
                put_back();
                return Err(failed(&o, ticket_port::says(&o)));
            }
            ticket_port::Pressed::Unsure(o) => {
                keep(ticket_chat::Cut::of(action, &step, &[], None, started));
                t.read.forget(&(f.to_owned(), n));
                return Err(logbook::begun(failed(
                    &o,
                    format!(
                        "{} {} did not say whether the note was posted. Press it again: \
                         it is finished, and the note is not posted twice.",
                        ticket_port::says(&o),
                        port_site::entry::label()
                    ),
                )));
            }
            ticket_port::Pressed::Cut {
                link,
                posted,
                done,
                why,
            } => {
                keep(ticket_chat::Cut::of(action, &step, &done, posted, started));
                self.keep_cut(t, (f, n), whose(person), action, link.as_deref());
                return Err(logbook::begun(failed(
                    &why,
                    format!(
                        "{} took part of the press and stopped: {} Press it again to \
                         finish it: the note is not posted twice.",
                        port_site::entry::label(),
                        ticket_port::says(&why)
                    ),
                )));
            }
        };
        // A press that leaves the ticket's state as it is ends no other one that
        // is half done; the cut that it finished itself is taken already.
        let cleared = match base.is_none() && ticket_chat::leaves_state(action) {
            true => self.store.clear_login_cut(f, n, whose(person)),
            false => self.store.clear_cut(f, n, whose(person)),
        };
        if let Err(e) = cleared {
            eprintln!("industry-workshop: {f}: #{n}: {e}");
        }
        self.keep_press(
            t,
            f,
            n,
            whose(person),
            action,
            Some(url.as_str()).filter(|u| !u.is_empty()),
        );
        Ok(url)
    }

    /// A press cut after its note: the note is kept in the chats as
    /// written, logged at `url`, with nothing pending, and every page reads
    /// the ticket afresh.
    fn keep_cut(
        &self,
        t: &Tickets,
        (f, n): (&str, u64),
        who: Whose<'_>,
        action: &queue::ticket::Action,
        url: Option<&str>,
    ) {
        let words = format!("{} (cut short)", ticket_chat::pressed(action, who.login));
        let kept = self
            .store
            .chat_add(f, n, who, now(), ChatKind::Press, &words)
            .and_then(|id| url.map_or(Ok(()), |u| self.store.chat_logged(id, u)));
        if let Err(e) = kept {
            eprintln!("industry-workshop: {f}: #{n}: {e}");
        }
        t.read.forget(&(f.to_owned(), n));
        if let Some(tab) = self.board.tabs.get(f) {
            tab.sync.notify_one();
        }
        let _ = self.board.changes.send(Change::Ticket(f.to_owned(), n));
    }

    /// The tail of every press once the factory or GitHub has it: the press
    /// in the chats about ticket `n`, logged at `url` when it posted a
    /// comment, what now waits, and every
    /// page told.
    #[allow(clippy::too_many_arguments)]
    fn keep_press(
        &self,
        t: &Tickets,
        f: &str,
        n: u64,
        who: Whose<'_>,
        action: &queue::ticket::Action,
        url: Option<&str>,
    ) {
        let at = now();
        let words = ticket_chat::pressed(action, who.login);
        let kept = self
            .store
            .chat_add(f, n, who, at, ChatKind::Press, &words)
            .and_then(|id| url.map_or(Ok(()), |u| self.store.chat_logged(id, u)));
        if let Err(e) = kept {
            // The press is made; only the chat's copy of it is lost.
            eprintln!("industry-workshop: {f}: #{n}: {e}");
        }
        // Whatever waited before, this press is now what waits.
        if let Some(p) = ticket_chat::pending_of(action, who.login, at)
            && let Err(e) = self.store.set_pending(f, n, &p)
        {
            eprintln!("industry-workshop: {f}: #{n}: {e}");
        }
        t.read.forget(&(f.to_owned(), n));
        if let Some(tab) = self.board.tabs.get(f) {
            tab.sync.notify_one();
        }
        let _ = self.board.changes.send(Change::Ticket(f.to_owned(), n));
    }

    /// The work order of `f` with `n` first in Priority, as a drag there would
    /// put it.
    fn on_top(&self, f: &str, n: u64) -> Result<queue::Order, Box<Response<Out>>> {
        let tab = self.board.tabs.get(f);
        let tab = tab.ok_or_else(|| Box::new(not_found()))?;
        let Some(view) = lock(&tab.synced).view.clone() else {
            return Err(refuse(StatusCode::CONFLICT, &queue_not_read_yet()));
        };
        let pin = if view.epics.contains_key(&n) {
            queue::Pin::Epic(n)
        } else {
            queue::Pin::Issue(n)
        };
        let order = self
            .store
            .order(f)
            .map(|o| queue::keep(&o, &view))
            .map_err(|e| untouched(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
        queue::apply(&order, &view, &Move::Pin { pin, at: 0 })
            .map_err(|why| refuse(StatusCode::CONFLICT, &why))
    }

    /// "To the top": keeps the order that [`App::on_top`] makes, once the
    /// person's note of it is written. Where it cannot, the person hears what
    /// was done and what was not.
    async fn to_top(&self, f: &str, n: u64) -> Result<(), Box<Response<Out>>> {
        let tab = self
            .board
            .tabs
            .get(f)
            .ok_or_else(|| Box::new(not_found()))?;
        {
            let _moves = tab.moves.lock().await;
            let kept = match self.on_top(f, n) {
                Ok(after) => self.store.set_order(f, &after),
                Err(r) => Err(format!("the order can no longer be made: {}", r.status())),
            };
            if let Err(e) = kept {
                eprintln!("industry-workshop: {f}: #{n}: to the top: {e}");
                return Err(refuse(StatusCode::CONFLICT, NOT_ON_TOP));
            }
        }
        let _ = self.board.changes.send(Change::Queue(f.to_owned()));
        Ok(())
    }

    /// One person's stream of a ticket: their view of it now, and again
    /// each time it may have changed: a press on this ticket, their own
    /// message, a sync of the factory. Nothing of another ticket or another
    /// person's chat is sent. Each view goes out as the parts the server
    /// renders, `head`, `progress`, `chat` and `logbook`, as HTML, and only
    /// those that changed since the stream last sent them: a queue change
    /// that moves the progress line re-sends that part alone. The first view is the page's only read
    /// of it, so while none was sent a failed read is sent as `failed`, with
    /// the status and the error the JSON route would answer.
    pub(crate) fn ticket_events(
        self: Arc<Self>,
        f: &str,
        n: &str,
        asker: Result<Asker, Box<Response<Out>>>,
    ) -> Response<Out> {
        let n = match self.ticket_of(f, n) {
            Ok((_, _, n)) => n,
            Err(r) => return *r,
        };
        let a = match asker {
            Ok(a) => a,
            Err(r) => return *r,
        };
        let mut changes = self.board.changes.subscribe();
        let (tx, rx) = mpsc::channel(16);
        let app = Arc::clone(&self);
        let f = f.to_owned();
        let a = Arc::new(a);
        tokio::spawn(async move {
            // Whether the stream goes on (None ends it), whether a view went
            // out, and whether each tick sends the page again: when the
            // factory works on the ticket now, whose progress line moves
            // without a change anyone made, and when there was no place to
            // read the factory, for the whole page or for a part of it, until
            // it was read. `shown` is whether a view went out before.
            let sent = Arc::new(Mutex::new(ticket_parts::Sent::default()));
            let send = |app: Arc<App>,
                        tx: mpsc::Sender<Bytes>,
                        f: String,
                        a: Arc<Asker>,
                        sent: Arc<Mutex<ticket_parts::Sent>>,
                        shown: bool| async move {
                let t = app.tickets.get()?;
                let setup = t.setups.get(&f)?;
                match app.full_view(t, setup, n, &a).await {
                    Ok(TicketView { json, lacks, .. }) => {
                        let again = lacks || !json["lock"].is_null();
                        send_view(&tx, &sent, &json)
                            .await
                            .ok()
                            .map(|()| (true, again))
                    }
                    // A failed read keeps what the page has; the next change
                    // tries again.
                    Err(r) if shown => {
                        let busy = r.status() == StatusCode::SERVICE_UNAVAILABLE;
                        (!tx.is_closed()).then_some((false, busy))
                    }
                    Err(r) => {
                        let busy = r.status() == StatusCode::SERVICE_UNAVAILABLE;
                        let why = refusal(*r).await;
                        tx.send(event("failed", None, &why))
                            .await
                            .ok()
                            .map(|()| (false, busy))
                    }
                }
            };
            // What the workshop holds already goes first, so the page
            // paints before GitHub and the factory are read. Once it went
            // out, a failed full read keeps it, as a later one would.
            let mut painted = false;
            if let Some(v) = app.first_view(&f, n, whose(&a.person)) {
                if send_view(&tx, &sent, &v).await.is_err() {
                    return;
                }
                painted = true;
            }
            let Some(first) = send(
                Arc::clone(&app),
                tx.clone(),
                f.clone(),
                Arc::clone(&a),
                Arc::clone(&sent),
                painted,
            )
            .await
            else {
                return;
            };
            let (went_out, mut on_tick) = first;
            let mut shown = painted || went_out;
            let mut tick =
                tokio::time::interval_at(tokio::time::Instant::now() + STREAM_TICK, STREAM_TICK);
            loop {
                let again = tokio::select! {
                    () = tx.closed() => return,
                    r = changes.recv() => match r {
                        Ok(Change::Ticket(g, m)) => g == f && m == n,
                        Ok(Change::Queue(g)) => g == f,
                        Ok(_) => false,
                        Err(broadcast::error::RecvError::Lagged(_)) => true,
                        Err(broadcast::error::RecvError::Closed) => return,
                    },
                    _ = tick.tick() => {
                        if tx.send(Bytes::from_static(b": keep\n\n")).await.is_err() {
                            return;
                        }
                        on_tick
                    }
                };
                if again {
                    let went = send(
                        Arc::clone(&app),
                        tx.clone(),
                        f.clone(),
                        Arc::clone(&a),
                        Arc::clone(&sent),
                        shown,
                    )
                    .await;
                    match went {
                        Some((went_out, w)) => (on_tick, shown) = (w, shown || went_out),
                        None => return,
                    }
                }
            }
        });
        let mut r = Response::new(axum::body::Body::new(Sse(rx)));
        let h = r.headers_mut();
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream"),
        );
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        r
    }

    /// `name`'s page, when the settings have such a factory. A name that is
    /// only in the usage rows gets no page.
    fn factory_page(&self, name: &str, who: &Reader) -> Response<Out> {
        if !lock(&self.board.known).factories.contains(name) {
            return not_found();
        }
        let shell = self.shell_bar(&format!("/factory/{name}"), who, "");
        page_under(
            &shell_policy(&shell),
            pages::factory(
                name,
                &self.factory_view(name, To::by_right(who, name), usage::section),
                self.milestone_setup(name).is_some(),
                Some(&shell),
            ),
        )
    }

    /// `name`'s Milestones view as its pass read it last.
    pub(crate) fn milestones_json(&self, name: &str, to: To) -> Response<Out> {
        let Some(m) = self
            .milestones
            .get()
            .filter(|m| m.setups.contains_key(name))
        else {
            return not_found();
        };
        json_answer(
            StatusCode::OK,
            &json!(to.milestones(lock(&m.read).get(name))),
        )
    }

    /// A press on `name`'s Milestones view, written to GitHub as the person
    /// who signed in. The server decides what may be pressed, not the page.
    async fn press_milestone<B>(&self, name: &str, req: Request<B>) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let Some(m) = self.milestones.get() else {
            return not_found();
        };
        let Some(setup) = m.setups.get(name) else {
            return not_found();
        };
        let cookie = req
            .headers()
            .get(header::COOKIE)
            .and_then(|c| c.to_str().ok());
        let Some((auth, person)) = self
            .auth
            .get()
            .and_then(|a| Some((a, a.person(cookie, now())?)))
        else {
            return error(StatusCode::UNAUTHORIZED, "sign in first");
        };
        let from = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|o| o.to_str().ok());
        if !auth::same_origin(from, &auth.sites.site(false)) {
            return error(StatusCode::FORBIDDEN, "press from the site itself");
        }
        let body = match read_body(req).await {
            Ok(b) => b,
            Err(r) => return *r,
        };
        self.press_milestone_as(name, (m, setup), (auth, &person), &body)
            .await
    }

    /// The press `body` on `name`'s milestones as `person`: whoever calls has
    /// found out who asks and from where.
    async fn press_milestone_as(
        &self,
        name: &str,
        (m, setup): (&Milestones, &Setup),
        (auth, person): (&Auth, &auth::Person),
        body: &[u8],
    ) -> Response<Out> {
        let Ok(what) = serde_json::from_slice::<Press>(body) else {
            return error(StatusCode::BAD_REQUEST, "not a press of this view");
        };
        // The program names the version of every release it asks for.
        if person.by_handle() && what.names_no_version() {
            return error(StatusCode::BAD_REQUEST, NO_VERSION);
        }
        if matches!(what, Press::Pull { .. })
            && let Err(r) = self.may_move(name, person)
        {
            return *r;
        }
        let Some(sites) = m.sites.get(name) else {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                &format!("{} is not set up here", port_site::entry::label()),
            );
        };
        // No wait between the look-up and this note; one that comes in needs a test.
        let person = &person.looked_up();
        let key = self.hold_person(person);
        let (sites, setup, store) = (sites.clone(), setup.clone(), Arc::clone(&self.store));
        let (login, wake) = (person.login.clone(), m.wake.get(name).cloned());
        let done = to_its_end(async move {
            let done = milestones::press(&sites, &setup, &store, &login, key, &what, now()).await;
            if milestones::wants_a_pass(&done)
                && let Some(w) = wake
            {
                w.notify_one();
            }
            done
        })
        .await;
        match done {
            Ok(p) => json_answer(StatusCode::OK, &json!({ "ok": true, "said": p.said })),
            Err(Refused::Conflict(why) | Refused::Outdated(why) | Refused::Closed(why)) => {
                error(StatusCode::CONFLICT, &why)
            }
            // A token GitHub no longer takes ends the person's sessions,
            // Obeya's with them, as the ticket page's presses do.
            Err(Refused::SignedOut(why)) => {
                eprintln!("industry-workshop: {name}: milestones: {why}");
                self.refused_by_provider(auth, person);
                error(StatusCode::UNAUTHORIZED, "sign in first")
            }
            Err(Refused::Failed(why)) => {
                eprintln!("industry-workshop: {name}: milestones: {why}");
                *untouched(StatusCode::BAD_GATEWAY, &why)
            }
            Err(Refused::Begun { why, signed_out }) => {
                eprintln!("industry-workshop: {name}: milestones: {why}");
                if signed_out {
                    self.refused_by_provider(auth, person);
                }
                let said = format!(
                    "It is not known how much of this was done: {why}. Look at the milestones \
                     before you press again."
                );
                error(StatusCode::BAD_GATEWAY, &said)
            }
        }
    }

    /// What `name`'s page polls: the panel, and no rows.
    fn factory_usage(&self, name: &str, to: To) -> Response<Out> {
        if !lock(&self.board.known).factories.contains(name) {
            return not_found();
        }
        let panel = self.factory_view(name, to, usage::body);
        json_answer(StatusCode::OK, &json!({ "panel": panel }))
    }

    /// `name`'s live stream: the blocks of requests in flight and tokens per
    /// second each time a live line comes, and a comment when none has for a
    /// while, so a proxy does not close a quiet stream.
    fn live_stream<B>(self: Arc<Self>, name: String, req: &Request<B>) -> Response<Out> {
        let person = self.person(req);
        self.in_place(person.as_ref(), || {
            let person = person.clone();
            Arc::clone(&self).each_second(move |app, came| {
                if !came {
                    return Tick::Quiet;
                }
                let to = match app.open_to_all() {
                    true => To::Somebody,
                    false => {
                        let may = app.readable_now(person.as_ref());
                        To::now(person.as_ref(), &may, &name)
                    }
                };
                Tick::of(app.factory_view(&name, to, usage::live_parts).map(second))
            })
        })
    }

    /// The gate's live lines as they come, each as the pages read it, with the
    /// rows of `factory` alone as `to` may see them, for as long as `goes_on`. It is for the
    /// Interface's program, which counts its own callers, so it has none of the
    /// [`places`].
    pub(crate) fn live_lines(
        self: Arc<Self>,
        factory: String,
        to: To,
        goes_on: impl Fn(&Arc<App>) -> bool + Send + Sync + 'static,
    ) -> Response<Out> {
        self.each_second(move |app, came| {
            if !goes_on(app) {
                return Tick::End;
            }
            let line = || {
                let line = lock(&app.board.usage).live().cloned()?;
                let line = app.drawn.live(&line)?;
                serde_json::to_string(&to.live(usage::live_of(&line, &factory))).ok()
            };
            match came {
                true => Tick::of(line().map(|said| event("second", None, &said))),
                false => Tick::Quiet,
            }
        })
    }

    /// The gate's live lines of every factory as `seen` has them, for as long
    /// as it gives any. What it holds goes first, and again when it changes.
    pub(crate) fn live_seen(
        self: Arc<Self>,
        seen: impl Fn(&Arc<App>) -> Option<Seen> + Send + Sync + 'static,
    ) -> Response<Out> {
        let mut last = String::new();
        self.each_second(move |app, came| {
            let Some(seen) = seen(app) else {
                return Tick::End;
            };
            let mark = seen.may().mark();
            let mut out = Vec::new();
            if mark != last {
                out.extend_from_slice(&event("seen", None, &json!({ "seen": mark })));
                last = mark;
            }
            if came && let Some(line) = seen.live().and_then(|l| serde_json::to_string(&l).ok()) {
                out.extend_from_slice(&event("second", None, &line));
            }
            match out.is_empty() {
                true if came => Tick::Nothing,
                true => Tick::Quiet,
                false => Tick::Send(out.into()),
            }
        })
    }

    /// A stream of what `block` makes of the board: now, each time a live line
    /// comes, and each second none does. It hears whether one came.
    fn each_second(
        self: Arc<Self>,
        mut block: impl FnMut(&Arc<App>, bool) -> Tick + Send + 'static,
    ) -> Response<Out> {
        let mut lines = self.board.live.subscribe();
        let (tx, rx) = mpsc::channel(4);
        tokio::spawn(async move {
            let mut said = tokio::time::Instant::now();
            let mut came = true;
            loop {
                // A slow page skips a second rather than holding the rest.
                if tx.capacity() > 0 {
                    let keep = || Bytes::from_static(b": keep\n\n");
                    let next = match block(&self, came) {
                        Tick::End => return,
                        Tick::Send(b) => Some(b),
                        Tick::Nothing => Some(keep()),
                        Tick::Quiet => (said.elapsed() >= STREAM_TICK).then(keep),
                    };
                    if let Some(b) = next {
                        if tx.send(b).await.is_err() {
                            return;
                        }
                        said = tokio::time::Instant::now();
                    }
                }
                came = tokio::select! {
                    () = tx.closed() => return,
                    r = tokio::time::timeout(LOOK_EACH, lines.recv()) => match r {
                        Err(_) => false,
                        Ok(Err(broadcast::error::RecvError::Closed)) => return,
                        Ok(_) => true,
                    },
                };
            }
        });
        let mut r = Response::new(axum::body::Body::new(Sse(rx)));
        let h = r.headers_mut();
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream"),
        );
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        r
    }

    fn chat_page(&self, who: &Reader, path: &str) -> Response<Out> {
        // The menu leads to pages of the landing site from here, so its
        // entries carry that site's origin.
        let prefix = self.landing_site().unwrap_or_default();
        // The chat site's root is the chat, so the bar marks Chat there.
        let at = if path == "/" { P_CHAT } else { path };
        let shell = self.shell_bar(at, who, &prefix);
        page_under(
            &shell_policy(&shell),
            pages::chat(who.login.as_deref(), Some(&shell)),
        )
    }

    /// `f`'s lines after the one the field `from` of `query` numbers, or
    /// from the first.
    pub(crate) fn lines(&self, f: &str, query: &str, from: &str) -> Response<Out> {
        if !self.board.tabs.contains_key(f) {
            return not_found();
        }
        let after = match param(query, from).map(str::parse::<i64>) {
            None => 0,
            Some(Ok(n)) => n,
            Some(Err(_)) => {
                return error(StatusCode::BAD_REQUEST, &format!("{from} is not a number"));
            }
        };
        match self.store.since(f, after, LINES_MAX) {
            Ok(lines) => {
                let left = self.left_of(f, &lines);
                let lines = lines.into_iter();
                let shown = lines.map(|(seq, line)| shown(seq, &line, left.contains_key(&seq)));
                json_answer(StatusCode::OK, &Value::Array(shown.collect()))
            }
            Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, &e),
        }
    }

    /// Which of `lines` of `f`, oldest first, are senders' messages that a
    /// restart left without an answer.
    fn left_of(&self, f: &str, lines: &[(i64, Line)]) -> BTreeMap<i64, i64> {
        let (Some((first, _)), Some((last, _))) = (lines.first(), lines.last()) else {
            return BTreeMap::new();
        };
        self.store
            .not_answered(f, *first, *last)
            .unwrap_or_else(|e| {
                eprintln!("industry-workshop: {f}: {e}");
                BTreeMap::new()
            })
    }

    /// [`App::queue_json`] as an answer.
    pub(crate) fn queue_answer(&self, f: &str) -> Response<Out> {
        if !self.board.tabs.contains_key(f) {
            return not_found();
        }
        match self.queue_json(f) {
            Ok(v) => json_answer(StatusCode::OK, &v),
            Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, &e),
        }
    }

    /// [`App::waits_json`] as an answer.
    pub(crate) fn waits_answer(&self, f: &str) -> Response<Out> {
        match self.waits_json(f) {
            Ok(Some(v)) => json_answer(StatusCode::OK, &v),
            Ok(None) => not_found(),
            Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, &e),
        }
    }

    /// The queue as the page draws it: the stored order in step with the
    /// last view, the view, what the rule marks, what the overlap hold kept
    /// out of the start order and why (`held`), and why it is paused. With
    /// them `generatedAt`, when the view was read from GitHub, and `age`, its
    /// seconds at this answer, so a reader can tell a fresh queue from one
    /// read minutes ago; both are null before the first read.
    fn queue_json(&self, f: &str) -> Result<Value, String> {
        let tab = self.board.tabs.get(f).ok_or("no such factory")?;
        let stored = self.store.order(f)?;
        let s = lock(&tab.synced);
        let order = match &s.view {
            Some(v) => queue::reconcile(&stored, v),
            None => stored,
        };
        let generated = s.read_at.and_then(|t| {
            chrono::DateTime::from_timestamp(t, 0)
                .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        });
        Ok(json!({
            "order": order,
            "view": s.view,
            "next": s.next,
            "held": s.held,
            "paused": s.paused,
            "generatedAt": generated,
            "age": s.read_at.map(|t| now().saturating_sub(t).max(0)),
        }))
    }

    /// Millwright asks on a socket of its own from now on, so a request at
    /// the people's address that names no window is nobody's.
    pub(crate) fn millwright_asks_apart(&self) {
        let _ = self.millwright_apart.set(());
    }

    /// The queue of `f` for millwright, whom the caller knows by its socket:
    /// read, or moved when `req` is a POST. No header says who asks here.
    pub(crate) async fn queue_as_millwright(&self, f: &str, req: AxumRequest) -> Response<Out> {
        let Some(tab) = self.board.tabs.get(f) else {
            return nothing_here();
        };
        if req.method() == Method::POST {
            return self.move_queue(f, tab, req, Who::Millwright).await;
        }
        self.queue_answer(f)
    }

    /// The tokens of each issue `f`'s queue shows as work going on, as the
    /// gate's `by_issue` counts them from the gateway's records, keyed by
    /// issue: `{"issues": {"31": {"input": 1200, "output": 300}, "32":
    /// null}}`. Null is "not known": no answer of the gate yet, none for this
    /// factory, rows that do not read, or no row for the issue yet. It is
    /// never a 0, which would say a run that never reported is a stalled one.
    /// Tokens of the factory only, so no page shows another's issues.
    fn activity_json(&self, f: &str) -> Option<Value> {
        let tab = self.board.tabs.get(f)?;
        let working: Vec<u64> = {
            let s = lock(&tab.synced);
            let Some(v) = &s.view else {
                return Some(json!({"issues": {}}));
            };
            v.epics
                .values()
                .flat_map(|e| &e.parts)
                .chain(v.loose.values())
                .filter(|i| matches!(i.state, queue::State::Running | queue::State::Planning))
                .map(|i| i.issue)
                .collect()
        };
        let tokens = {
            let usage = lock(&self.board.usage);
            usage
                .last
                .as_ref()
                .and_then(|(answer, _)| answer.by_issue.get(f).cloned())
        };
        let issues: serde_json::Map<String, Value> = working
            .into_iter()
            .map(|n| {
                let t = tokens.as_ref().and_then(|t| t.get(&n));
                let v = t.map_or(
                    Value::Null,
                    |t| json!({"input": t.input, "output": t.output}),
                );
                (n.to_string(), v)
            })
            .collect();
        Some(json!({"issues": issues}))
    }

    fn presence_json(&self, f: &str, you: &str) -> Value {
        let Some(tab) = self.board.tabs.get(f) else {
            return Value::Null;
        };
        let p = lock(&tab.presence);
        let t = now();
        json!({"here": p.here(t), "holder": p.holder(t), "you": you})
    }

    /// The window asking, from its `X-Viewer` header.
    fn viewer(headers: &HeaderMap) -> Result<String, Box<Response<Out>>> {
        viewer_of(headers.get("x-viewer")).map_err(|why| refuse(StatusCode::BAD_REQUEST, why))
    }

    /// Who moves the queue at the people's address: by [`mover_of`], or a
    /// window alone once millwright has a socket of its own.
    fn mover<B>(&self, req: &Request<B>, peer: SocketAddr) -> Result<Who, Box<Response<Out>>> {
        if self.millwright_apart.get().is_some() {
            return Self::viewer(req.headers()).map(Who::Viewer);
        }
        mover_of(req.headers().get("x-viewer"), peer.ip())
            .map_err(|why| refuse(StatusCode::BAD_REQUEST, why))
    }

    /// The presence rule for an act from `window`: refused when someone else
    /// has control, noted when it takes free control.
    fn act(&self, f: &str, tab: &Tab, window: &Window) -> Result<(), Box<Response<Out>>> {
        let (act, name) = {
            let mut p = lock(&tab.presence);
            let act = p.act(window.as_str(), now());
            (act, p.name(window.as_str()).unwrap_or_default())
        };
        match act {
            Act::Locked { holder } => Err(Box::new(problem(
                StatusCode::LOCKED,
                &format!("{holder} has control of this chat."),
                &json!({ "holder": holder }),
            ))),
            Act::Ok { took } => {
                if took {
                    self.note(f, &format!("{name} has control"));
                    let _ = self.board.changes.send(Change::Presence(f.to_owned()));
                }
                Ok(())
            }
        }
    }

    /// Who may act on `f`'s chat: a person signed in whose GitHub login is
    /// one of the factory's allowed labellers (`TEHAS_ALLOWED_LABELERS`).
    /// What goes in is the administrator's word to an agent that holds the
    /// factory's credentials, so any GitHub account is not enough, and the
    /// window's `X-Viewer` names a window, never a person. Gives the person,
    /// or none when this server has no sign-in at all: then the gate lets
    /// everything through, as it does every route, and only a test runs so.
    fn operator<B>(
        &self,
        f: &str,
        req: &Request<B>,
    ) -> Result<Option<auth::Person>, Box<Response<Out>>> {
        if self.auth.get().is_none() {
            return Ok(None);
        }
        let Some(person) = self.person(req) else {
            return Err(refuse(StatusCode::UNAUTHORIZED, "sign in first"));
        };
        self.operator_as(f, person).map(Some)
    }

    /// `person`, who may act on `f`'s chat, or the refusal.
    fn operator_as(
        &self,
        f: &str,
        person: auth::Person,
    ) -> Result<auth::Person, Box<Response<Out>>> {
        if !self.allowed(f, &person.login) {
            return Err(refuse(StatusCode::FORBIDDEN, NOT_AN_OPERATOR));
        }
        Ok(person)
    }

    async fn say<B>(&self, f: &str, tab: &Tab, req: Request<B>) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let person = match self.operator(f, &req) {
            Ok(p) => p,
            Err(r) => return *r,
        };
        let viewer = match Self::viewer(req.headers()) {
            Ok(v) => v,
            Err(r) => return *r,
        };
        let body = match read_body(req).await {
            Ok(b) => b,
            Err(r) => return *r,
        };
        let window = Window::of(&viewer, person.as_ref());
        self.say_as(f, tab, person.as_ref(), &window, &body)
    }

    /// The message `body` of the operator `person`, from their `window`; None
    /// where nobody signs in.
    /// One whose text was said under the same `key` before is answered as it
    /// was then, and nothing more is said: not even who has control matters.
    fn say_as(
        &self,
        f: &str,
        tab: &Tab,
        person: Option<&auth::Person>,
        window: &Window,
        body: &[u8],
    ) -> Response<Out> {
        let asked = serde_json::from_slice::<Value>(body).unwrap_or_default();
        let text = asked["text"].as_str().map(str::to_owned);
        let Some(text) = text.filter(|t| !t.trim().is_empty()) else {
            return error(StatusCode::BAD_REQUEST, "the message has no text");
        };
        let key = match &asked["key"] {
            Value::Null => None,
            Value::String(k) => match logbook::key_of(k, "message") {
                Ok(k) => Some(logbook::with_text(k, &text)),
                Err(why) => return error(StatusCode::BAD_REQUEST, &why),
            },
            _ => return error(StatusCode::BAD_REQUEST, "The message key is not a word."),
        };
        let said = || json_answer(StatusCode::OK, &json!({"ok": true}));
        let nobody = Whose {
            login: "",
            account: "",
        };
        let who = person.map_or(nobody, whose);
        if let Some(key) = &key {
            match self.store.was_said(f, who, key) {
                Ok(true) => return said(),
                Ok(false) => {}
                Err(e) => return not_said(f, &e),
            }
        }
        if let Err(r) = self.act(f, tab, window) {
            return *r;
        }
        let line = Line {
            kind: Kind::Admin,
            text: text.clone(),
            links: Vec::new(),
            at: now(),
            from: person.map(|p| p.login.clone()),
        };
        match &key {
            None => {
                self.append(f, &line);
            }
            Some(key) => {
                match self.board.append_once(&self.store, f, &line, (who, key)) {
                    Ok(Some(_)) => {}
                    // The same press came a moment before this one.
                    Ok(None) => return said(),
                    Err(e) => return not_said(f, &e),
                }
            }
        }
        tab.sink.input(Input::Admin(text));
        said()
    }

    /// A sender's message (spec `2026-11-01-chat-messages.md`, "The route").
    /// The key comes first, so a caller without one learns nothing of the
    /// factories. No `X-Viewer`: presence and control do not apply, and
    /// whoever holds control keeps it.
    async fn post_message<B>(&self, f: &str, req: Request<B>) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let Some(sender) = self.sender_of(&req) else {
            return error(StatusCode::UNAUTHORIZED, "a sender's key is needed");
        };
        if !sender.factories.contains(f) {
            return error(
                StatusCode::FORBIDDEN,
                "this sender may not message this factory",
            );
        }
        let Some(tab) = self.board.tabs.get(f) else {
            return not_found();
        };
        let body = match read_body(req).await {
            Ok(b) => b,
            Err(r) => return *r,
        };
        let (key, text) = match posted(&body) {
            Ok(p) => p,
            Err(why) => return error(StatusCode::BAD_REQUEST, why),
        };
        if text.len() > MESSAGE_MAX {
            return error(
                StatusCode::PAYLOAD_TOO_LARGE,
                &format!("a message is at most {MESSAGE_MAX} bytes"),
            );
        }
        let at = now();
        let allowed = || self.take_message(&sender.name, f, at);
        let too_many = || {
            error(
                StatusCode::TOO_MANY_REQUESTS,
                &format!("at most {MESSAGES_PER_HOUR} messages an hour to one factory"),
            )
        };
        let line = Line {
            kind: Kind::Sender,
            text: text.clone(),
            links: Vec::new(),
            at,
            from: Some(sender.name.clone()),
        };
        let not_kept = || {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the message could not be kept",
            )
        };
        let (id, said) = match &key {
            None => {
                if !allowed() {
                    return too_many();
                }
                let Some(id) = self.append(f, &line) else {
                    return not_kept();
                };
                (id, json!({"id": id}))
            }
            Some(key) => {
                let message = (sender.name.as_str(), key.as_str(), text.as_str());
                match self
                    .board
                    .append_sent(&self.store, f, &line, message, allowed)
                {
                    Ok(Sent::Taken(id)) => (id, json!({"id": id, "repeated": false})),
                    // The session has it already.
                    Ok(Sent::Repeated(id)) => {
                        let first = json!({"id": id, "repeated": true});
                        return json_answer(StatusCode::ACCEPTED, &first);
                    }
                    Ok(Sent::OtherText) => {
                        return error(
                            StatusCode::CONFLICT,
                            "this key was used for a message with another text: \
                             give each message a key of its own",
                        );
                    }
                    Ok(Sent::NotAllowed) => return too_many(),
                    Err(e) => {
                        eprintln!("industry-workshop: {f}: {e}");
                        return not_kept();
                    }
                }
            }
        };
        tab.sink.input(Input::Sender {
            id,
            name: sender.name.clone(),
            text,
        });
        json_answer(StatusCode::ACCEPTED, &said)
    }

    /// The answer to a sender's own message (spec
    /// `2026-11-01-chat-messages.md`, "The answer"). Another sender's id, or
    /// any line that is not a sender's message, is 404, as an id that is not
    /// there: a sender learns nothing of what others sent.
    fn message_answer<B>(&self, f: &str, id: &str, req: &Request<B>) -> Response<Out> {
        let Some(sender) = self.sender_of(req) else {
            return error(StatusCode::UNAUTHORIZED, "a sender's key is needed");
        };
        if !sender.factories.contains(f) {
            return error(
                StatusCode::FORBIDDEN,
                "this sender may not message this factory",
            );
        }
        if !self.board.tabs.contains_key(f) {
            return not_found();
        }
        let Ok(id) = id.parse::<i64>() else {
            return not_found();
        };
        let line = match self.store.line(f, id) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("industry-workshop: {f}: {e}");
                return error(StatusCode::INTERNAL_SERVER_ERROR, "the store failed");
            }
        };
        let own = line.is_some_and(|l| {
            l.kind == Kind::Sender && l.from.as_deref() == Some(sender.name.as_str())
        });
        if !own {
            return not_found();
        }
        match self.store.answer(f, id) {
            Ok(Some(answer)) => json_answer(
                StatusCode::OK,
                &json!({"state": "answered", "answer": answer}),
            ),
            Ok(None) => match self.store.not_answered(f, id, id) {
                Ok(marked) if marked.is_empty() => {
                    json_answer(StatusCode::OK, &json!({"state": "waiting"}))
                }
                Ok(_) => json_answer(
                    StatusCode::OK,
                    &json!({"state": NOT_ANSWERED, "why": WHY_NOT_ANSWERED}),
                ),
                Err(e) => {
                    eprintln!("industry-workshop: {f}: {e}");
                    error(StatusCode::INTERNAL_SERVER_ERROR, "the store failed")
                }
            },
            Err(e) => {
                eprintln!("industry-workshop: {f}: {e}");
                error(StatusCode::INTERNAL_SERVER_ERROR, "the store failed")
            }
        }
    }

    /// The sender whose key `req` carries. Every key is compared, in
    /// constant time, so the time taken says nothing of which one is near.
    fn sender_of<B>(&self, req: &Request<B>) -> Option<&Sender> {
        let key = site::bearer(req.headers())?;
        let mut found = None;
        for s in self.senders.get()? {
            if settings::secrets::same(s.key.expose().as_bytes(), key.as_bytes()) {
                found.get_or_insert(s);
            }
        }
        found
    }

    /// Counts a message of `sender` to `f` at `at`, unless it already sent
    /// `MESSAGES_PER_HOUR` within the hour. A refused one is not counted.
    fn take_message(&self, sender: &str, f: &str, at: i64) -> bool {
        let mut sent = lock(&self.sent);
        let times = sent.entry((sender.to_owned(), f.to_owned())).or_default();
        while times.front().is_some_and(|&t| t <= at - MESSAGE_WINDOW) {
            times.pop_front();
        }
        if times.len() >= MESSAGES_PER_HOUR {
            return false;
        }
        times.push_back(at);
        true
    }

    /// The administrator pressed a row's choice. The row is taken away, and
    /// that is all this says: the choice itself goes by `say`, and the
    /// millwright's own `ask answer` is what settles the ask. The row returns
    /// with the next report that names the wait, so a press that was never
    /// acted on is not lost, only shown again.
    async fn press_wait<B>(&self, f: &str, tab: &Tab, req: Request<B>) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let person = match self.operator(f, &req) {
            Ok(p) => p,
            Err(r) => return *r,
        };
        let viewer = match Self::viewer(req.headers()) {
            Ok(v) => v,
            Err(r) => return *r,
        };
        let body = match read_body(req).await {
            Ok(b) => b,
            Err(r) => return *r,
        };
        self.press_wait_as(f, tab, &Window::of(&viewer, person.as_ref()), &body)
    }

    /// The row that `body` names, pressed by an operator from their `window`.
    /// Its `question` is the sentence the page showed: a row that
    /// asks another now stays, and the page sends no choice for it.
    fn press_wait_as(&self, f: &str, tab: &Tab, window: &Window, body: &[u8]) -> Response<Out> {
        let asked = serde_json::from_slice::<Value>(body).unwrap_or_default();
        let Some(issue) = asked["issue"].as_u64().filter(|n| *n > 0) else {
            return error(StatusCode::BAD_REQUEST, "the wait has no issue");
        };
        let shown = match asked.get("question") {
            None | Some(Value::Null) => None,
            Some(Value::String(q)) => Some(q),
            Some(_) => return error(StatusCode::BAD_REQUEST, "the question is not a text"),
        };
        if let Some(shown) = shown {
            match self.store.waits(f) {
                Ok(held) if held.asks_other(issue, shown) => {
                    return error(StatusCode::CONFLICT, OTHER_WAIT);
                }
                Ok(_) => {}
                Err(e) => {
                    eprintln!("industry-workshop: {f}: {e}");
                    return error(StatusCode::SERVICE_UNAVAILABLE, WAIT_UNREAD);
                }
            }
        }
        // Pressing a row is an act on the factory, so it follows the same
        // rule as sending a message: one person at the controls.
        if let Err(r) = self.act(f, tab, window) {
            return *r;
        }
        match self.pressed(f, issue) {
            Some(_) => json_answer(StatusCode::OK, &json!({"ok": true})),
            None => not_found(),
        }
    }

    async fn move_queue<B>(&self, f: &str, tab: &Tab, req: Request<B>, who: Who) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let by = match who {
            Who::Millwright => None,
            Who::Viewer(viewer) => match self.operator(f, &req) {
                Ok(person) => Some((
                    Window::of(&viewer, person.as_ref()),
                    person.map(|p| p.login),
                )),
                Err(r) => return *r,
            },
        };
        let body = match read_body(req).await {
            Ok(b) => b,
            Err(r) => return *r,
        };
        self.move_queue_as(f, tab, by, &body).await
    }

    /// The move `body`, `by` an operator from their window, with their login
    /// where the site has a sign-in, or by millwright where it is None. The log
    /// says both.
    async fn move_queue_as(
        &self,
        f: &str,
        tab: &Tab,
        by: Option<(Window, Option<String>)>,
        body: &[u8],
    ) -> Response<Out> {
        let Ok(m) = serde_json::from_slice::<Move>(body) else {
            return error(StatusCode::BAD_REQUEST, "the body is not a queue move");
        };
        let name = match &by {
            Some((window, login)) => {
                if let Err(r) = self.act(f, tab, window) {
                    return *r;
                }
                let name = lock(&tab.presence).name(window.as_str());
                let name = name.unwrap_or_default();
                match login {
                    Some(login) => format!("{name} ({login})"),
                    None => name,
                }
            }
            None => "Millwright".to_owned(),
        };
        let note = {
            let _moves = tab.moves.lock().await;
            let Some(view) = lock(&tab.synced).view.clone() else {
                return error(StatusCode::CONFLICT, &queue_not_read_yet());
            };
            let order = match self.store.order(f) {
                Ok(o) => queue::keep(&o, &view),
                Err(e) => return *untouched(StatusCode::INTERNAL_SERVER_ERROR, &e),
            };
            let after = match queue::apply(&order, &view, &m) {
                Ok(a) => a,
                Err(why) => return error(StatusCode::CONFLICT, &why),
            };
            if let Err(e) = self.store.set_order(f, &after) {
                return *untouched(StatusCode::INTERNAL_SERVER_ERROR, &e);
            }
            format!(
                "{name} {}",
                lower_first(&queue::describe(&m, &after, &view))
            )
        };
        self.note(f, &note);
        // Millwright made its own move; it need not hear of it.
        if by.is_some() {
            tab.sink.input(Input::Moved(note));
        }
        tab.sync.notify_one();
        let _ = self.board.changes.send(Change::Queue(f.to_owned()));
        match self.queue_json(f) {
            Ok(v) => json_answer(StatusCode::OK, &v),
            Err(e) => {
                eprintln!("industry-workshop: {f}: the queue after a move: {e}");
                error(StatusCode::INTERNAL_SERVER_ERROR, MOVED_UNSEEN)
            }
        }
    }

    fn control<B>(&self, f: &str, tab: &Tab, req: &Request<B>) -> Response<Out> {
        let person = match self.operator(f, req) {
            Ok(p) => p,
            Err(r) => return *r,
        };
        let viewer = match Self::viewer(req.headers()) {
            Ok(v) => v,
            Err(r) => return *r,
        };
        self.control_as(f, tab, &Window::of(&viewer, person.as_ref()))
    }

    /// Control of `f`'s chat, taken by an operator for their `window`.
    fn control_as(&self, f: &str, tab: &Tab, window: &Window) -> Response<Out> {
        let (lost, name) = {
            let mut p = lock(&tab.presence);
            let lost = p.take(window.as_str(), now());
            (lost, p.name(window.as_str()).unwrap_or_default())
        };
        if lost.is_some() {
            self.note(f, &format!("{name} took control"));
        }
        let _ = self.board.changes.send(Change::Presence(f.to_owned()));
        json_answer(StatusCode::OK, &json!({"holder": name}))
    }

    /// The stream of `f`'s chat for the window `viewer` of a person or of
    /// nobody, which is here for
    /// as long as it is open: from where `headers` or `query` say.
    pub(crate) fn events(
        self: Arc<Self>,
        f: &str,
        (viewer, person): (Option<&str>, Option<&auth::Person>),
        query: &str,
        headers: &HeaderMap,
    ) -> Response<Out> {
        let Some(viewer) = viewer.filter(|v| is_viewer(v)) else {
            return error(
                StatusCode::BAD_REQUEST,
                "viewer is missing or not a viewer id",
            );
        };
        let window = Window::of(viewer, person);
        // A reconnecting EventSource says where it got to.
        let after = headers
            .get("last-event-id")
            .and_then(|v| v.to_str().ok())
            .or_else(|| param(query, "after"))
            .map(str::parse::<i64>);
        let after = match after {
            None => None,
            Some(Ok(n)) => Some(n),
            Some(Err(_)) => return error(StatusCode::BAD_REQUEST, "after is not a number"),
        };
        // A new page asks for the last `tail` lines, not the whole history.
        let tail = match param(query, "tail").map(str::parse::<u32>) {
            None => None,
            Some(Ok(n)) => Some(n.min(TAIL_MAX)),
            Some(Err(_)) => return error(StatusCode::BAD_REQUEST, "tail is not a number"),
        };
        let start = match (after, tail) {
            (Some(n), _) => Ok(n),
            (None, Some(n)) => self.store.before_last(f, n),
            (None, None) => self.store.last_seq(f),
        };
        let start = match start {
            Ok(n) => n,
            Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, &e),
        };
        // Subscribed before anything is read, so nothing falls between.
        let lines = self.board.notify.subscribe();
        let changes = self.board.changes.subscribe();
        let name = match self.board.tabs.get(f) {
            Some(tab) => lock(&tab.presence).join(window.as_str(), now()),
            None => return not_found(),
        };
        let _ = self.board.changes.send(Change::Presence(f.to_owned()));
        let (tx, rx) = mpsc::channel(64);
        let stream = Stream {
            app: Arc::clone(&self),
            factory: f.to_owned(),
            window,
            name,
            last: start,
            presence: Value::Null,
            activity: Value::Null,
            tx,
        };
        tokio::spawn(stream.run(lines, changes));
        let mut r = Response::new(axum::body::Body::new(Sse(rx)));
        let h = r.headers_mut();
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream"),
        );
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        r
    }
}

/// The answer to a message with a key that the store did not keep, for `why`:
/// nobody has read it.
fn not_said(f: &str, why: &str) -> Response<Out> {
    eprintln!("industry-workshop: {f}: a message: {why}");
    let said = "The message was not sent. Send it again.";
    *untouched(StatusCode::INTERNAL_SERVER_ERROR, said)
}

/// The key and the text of a sender's `body`: `{"text"}`, or `{"key",
/// "message"}`. The text of a message with a key has a name of its own, so
/// that a release which reads no keys refuses it and does not take it without
/// its key. Else why it is refused.
fn posted(body: &[u8]) -> Result<(Option<String>, String), &'static str> {
    let said = serde_json::from_slice::<Value>(body).unwrap_or_default();
    let full = |name: &str| {
        let text = said[name].as_str().filter(|t| !t.trim().is_empty());
        text.map(str::to_owned).ok_or("the message has no text")
    };
    let key = match &said["key"] {
        Value::Null => return full("text").map(|t| (None, t)),
        Value::String(k) if is_message_key(k) => k.clone(),
        _ => {
            return Err("a key is 1 to 128 characters: letters A to Z and a to z, \
                 digits, and - _ . :");
        }
    };
    if !said["text"].is_null() {
        return Err("a message with a key has its text in `message`, not in `text`");
    }
    full("message").map(|t| (Some(key), t))
}

/// Whether `key` is one a sender may give its message.
fn is_message_key(key: &str) -> bool {
    (1..=MESSAGE_KEY_MAX).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}

/// The body, or the answer when it is too big or cannot be read. The
/// arms take both request types, the door's and the table's, so the body
/// is generic (#2090).
async fn read_body<B>(req: Request<B>) -> Result<Bytes, Box<Response<Out>>>
where
    B: Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    read_body_up_to(req, BODY_MAX).await
}

/// What a body over its bound is told.
const TOO_BIG: &str = "the request is too big";

async fn read_body_up_to<B>(req: Request<B>, max: usize) -> Result<Bytes, Box<Response<Out>>>
where
    B: Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    read_body_within(req, max, BODY_TIME).await
}

/// `req`'s body of at most `max` bytes, which has `time` to be here.
async fn read_body_within<B>(
    req: Request<B>,
    max: usize,
    time: Duration,
) -> Result<Bytes, Box<Response<Out>>>
where
    B: Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let too_big = || refuse(StatusCode::PAYLOAD_TOO_LARGE, TOO_BIG);
    let declared = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    if declared.is_some_and(|n| n > max) {
        return Err(too_big());
    }
    let mut body = std::pin::pin!(Limited::new(req.into_body(), max));
    let mut read = Vec::new();
    let end = tokio::time::Instant::now() + time;
    loop {
        let next = end.min(tokio::time::Instant::now() + BODY_REST);
        match tokio::time::timeout_at(next, body.frame()).await {
            Ok(None) => return Ok(read.into()),
            Ok(Some(Ok(frame))) => {
                if let Ok(bytes) = frame.into_data() {
                    read.extend_from_slice(&bytes);
                }
            }
            Ok(Some(Err(e))) if e.is::<http_body_util::LengthLimitError>() => {
                return Err(too_big());
            }
            Ok(Some(Err(_))) => {
                return Err(refuse(
                    StatusCode::BAD_REQUEST,
                    "the request could not be read",
                ));
            }
            Err(_) => {
                // Not 408: a browser sends such a press again by itself, and
                // the person waits for each. The connection closes with it,
                // so what still comes of the body is never read as a request.
                let mut late = refuse(
                    StatusCode::BAD_REQUEST,
                    "This did not arrive whole in time, and nothing was done with it. \
                     Send it again.",
                );
                let close = HeaderValue::from_static("close");
                late.headers_mut().insert(header::CONNECTION, close);
                return Err(late);
            }
        }
    }
}

/// How long a request's body may rest between two pieces.
const BODY_REST: Duration = Duration::from_secs(30);
/// How long a request's body may take in all.
const BODY_TIME: Duration = Duration::from_secs(600);

/// How long the body of a press may take in all: a page, an annex and the
/// Interface's program have it whole before they send it.
const PRESS_TIME: Duration = Duration::from_secs(10);

/// The `Cookie` header's readable pairs. One that is not, of another script
/// or program under the same name, leaves the others as they are.
fn cookies(headers: &HeaderMap) -> Option<String> {
    let pairs = headers
        .get(header::COOKIE)?
        .as_bytes()
        .split(|b| *b == b';');
    let read: Vec<&str> = pairs.filter_map(|p| std::str::from_utf8(p).ok()).collect();
    Some(read.join(";"))
}

/// One window's stream of a factory: its lines as they come, the queue
/// when it changes, and who is here and at the controls.
struct Stream {
    app: Arc<App>,
    factory: String,
    window: Window,
    name: String,
    /// The last line sent.
    last: i64,
    /// The presence last sent, so an unchanged one is not sent again.
    presence: Value,
    /// The activity last sent, for the same reason.
    activity: Value,
    tx: mpsc::Sender<Bytes>,
}

impl Stream {
    async fn run(
        mut self,
        mut lines: broadcast::Receiver<(String, i64)>,
        mut changes: broadcast::Receiver<Change>,
    ) {
        let _ = self.go(&mut lines, &mut changes).await;
        if let Some(tab) = self.app.board.tabs.get(&self.factory) {
            lock(&tab.presence).leave(self.window.as_str(), now());
        }
        let _ = self
            .app
            .board
            .changes
            .send(Change::Presence(self.factory.clone()));
    }

    /// Runs until the window goes; `Err` then.
    async fn go(
        &mut self,
        lines: &mut broadcast::Receiver<(String, i64)>,
        changes: &mut broadcast::Receiver<Change>,
    ) -> Result<(), ()> {
        self.presence().await?;
        self.queue().await?;
        self.activity().await?;
        self.waits().await?;
        self.lines().await?;
        let mut tick =
            tokio::time::interval_at(tokio::time::Instant::now() + STREAM_TICK, STREAM_TICK);
        loop {
            tokio::select! {
                () = self.tx.closed() => return Err(()),
                r = lines.recv() => match r {
                    Ok((f, _)) if f == self.factory => self.lines().await?,
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => self.lines().await?,
                    Err(broadcast::error::RecvError::Closed) => return Ok(()),
                },
                r = changes.recv() => match r {
                    Ok(Change::Queue(f)) if f == self.factory => {
                        self.queue().await?;
                        self.activity().await?;
                    }
                    Ok(Change::Presence(f)) if f == self.factory => self.presence().await?,
                    Ok(Change::Waits(f)) if f == self.factory => self.waits().await?,
                    Ok(Change::Usage) => self.activity().await?,
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        self.queue().await?;
                        self.activity().await?;
                        self.presence().await?;
                        self.waits().await?;
                    }
                    Err(broadcast::error::RecvError::Closed) => return Ok(()),
                },
                _ = tick.tick() => {
                    // A holder gone a minute frees control with no event
                    // to say so; and a comment keeps proxies from closing
                    // a quiet stream.
                    self.presence().await?;
                    self.send(Bytes::from_static(b": keep\n\n")).await?;
                }
            }
        }
    }

    async fn send(&self, b: Bytes) -> Result<(), ()> {
        self.tx.send(b).await.map_err(|_| ())
    }

    async fn presence(&mut self) -> Result<(), ()> {
        let p = self.app.presence_json(&self.factory, &self.name);
        if p == self.presence {
            return Ok(());
        }
        self.presence = p.clone();
        self.send(event("presence", None, &p)).await
    }

    async fn queue(&self) -> Result<(), ()> {
        match self.app.queue_json(&self.factory) {
            Ok(q) => self.send(event("queue", None, &q)).await,
            Err(e) => {
                eprintln!("industry-workshop: {}: {e}", self.factory);
                Ok(())
            }
        }
    }

    async fn activity(&mut self) -> Result<(), ()> {
        let Some(a) = self.app.activity_json(&self.factory) else {
            return Ok(());
        };
        if a == self.activity {
            return Ok(());
        }
        self.activity = a.clone();
        self.send(event("activity", None, &a)).await
    }

    async fn waits(&self) -> Result<(), ()> {
        match self.app.waits_json(&self.factory) {
            Ok(Some(w)) => self.send(event("waits", None, &w)).await,
            // A tab closed between the change and this read is no one's error.
            Ok(None) => Ok(()),
            // A deck the store cannot read: send nothing, so each window
            // keeps the deck it shows.
            Err(e) => {
                eprintln!("industry-workshop: {}: {e}", self.factory);
                Ok(())
            }
        }
    }

    async fn lines(&mut self) -> Result<(), ()> {
        loop {
            let got = match self.app.store.since(&self.factory, self.last, LINES_MAX) {
                Ok(g) => g,
                Err(e) => {
                    eprintln!("industry-workshop: {}: {e}", self.factory);
                    return Ok(());
                }
            };
            if got.is_empty() {
                return Ok(());
            }
            let left = self.app.left_of(&self.factory, &got);
            for (seq, line) in got {
                self.last = seq;
                let v = shown(seq, &line, left.contains_key(&seq));
                self.send(event("line", Some(&seq.to_string()), &v)).await?;
            }
        }
    }
}

/// `answer` with the annex door's [`settings::view::annex::APIS_HEADER`],
/// which each answer under `/annex/<name>/` carries (#2226).
pub(crate) fn says_served_apis(mut answer: Response<Out>) -> Response<Out> {
    if let Ok(v) = HeaderValue::from_str(&served_apis()) {
        answer
            .headers_mut()
            .insert(settings::view::annex::APIS_HEADER, v);
    }
    answer
}

/// The annex a path under `/annex/<name>/` names, and the rest of it. Any
/// name is one here: the door answers a name it does not know as it does a
/// wrong key, so a path says nothing of which annexes there are.
fn annex_path(path: &str) -> Option<(&str, &str)> {
    path.strip_prefix("/annex/")?.split_once('/')
}

/// `work` run to its end, also when the connection that asks for it goes
/// away meanwhile. The server drops a request whose client is gone, and a
/// press dropped halfway may have written to the code host and recorded
/// nothing: a release press its pull request (#3244), a comment its address
/// (#3246). A panic in `work` goes on in the caller.
async fn to_its_end<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> T {
    match tokio::spawn(work).await {
        Ok(done) => done,
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        // Nothing here aborts it, so the runtime is shutting down, and the
        // caller with it.
        Err(_) => std::future::pending().await,
    }
}

/// Whether `path` is under the door of the annex the module names,
/// `/annex/<name>/` (#2263): Obeya's routes are served there and nowhere
/// else, with no alias for 2.0's `/obeya/`.
fn obeya_door(path: &str) -> bool {
    path.strip_prefix("/annex/")
        .and_then(|rest| rest.strip_prefix(settings::view::annex::NAME))
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether `path` is under the relay of the annexes' framed views,
/// `/relay/` (docs/specs/2026-12-01-ui-layer.md, section 7.4).
fn relay_route(path: &str) -> bool {
    path.strip_prefix('/')
        .and_then(|p| p.strip_prefix(relay::SEGMENT))
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether `path`, as it came, has no `.` or `..` segment and no encoded
/// `/`, `.` or `%`, in either case.
pub fn plain_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    !["%2f", "%2e", "%25"].iter().any(|e| lower.contains(e))
        && !path.split('/').any(|seg| seg == "." || seg == "..")
}

#[cfg(test)]
mod late_press;
#[cfg(test)]
mod tests {
    use workshop_sync::GatePlace;

    use super::*;

    /// The refusal bridge reads a refused answer's title, the one error
    /// shape's sentence (#2093), and keeps `error` in the event's data.
    #[tokio::test]
    async fn a_refusal_as_an_event_says_its_title() {
        let r = kit(site::reply(
            StatusCode::FORBIDDEN,
            "application/problem+json",
            r#"{"title":"Not yours to read.","status":403}"#,
        ));
        assert_eq!(
            refusal(r).await,
            json!({ "status": 403, "error": "Not yours to read." })
        );
        let r = kit(site::reply(StatusCode::BAD_GATEWAY, "text/plain", "x"));
        assert_eq!(
            refusal(r).await,
            json!({ "status": 502, "error": "The server answered 502." })
        );
    }

    /// A repeat is of one person: the account's number decides, and the login
    /// where there is none.
    #[test]
    fn an_equal_press_is_of_one_person() {
        let by = |account: &str, login: &str| {
            let person =
                auth::Person::signed_in(login.into(), account.into(), "made-up".into(), i64::MAX);
            Presser::of(&person)
        };
        assert!(by("7", "person-1") == by("7", "person-1"));
        assert!(by("7", "person-1") != by("8", "person-1"));
        assert!(by("7", "person-1") == by("7", "person-2"));
        assert!(by("", "person-1") == by("", "Person-1"));
        assert!(by("", "person-1") != by("", "person-2"));
        assert!(by("", "person-1") != by("7", "person-1"));
    }

    /// A press that is not made is told so only where no equal one can have
    /// been made: not when that one ended a moment ago, whoever has the turn
    /// since, and not when the turn is free.
    #[test]
    fn a_press_is_not_done_only_where_no_equal_one_was() {
        let what = |text: &str| {
            let person =
                auth::Person::signed_in("person-1".into(), "7".into(), "made-up".into(), i64::MAX);
            Arc::new(What {
                by: Presser::of(&person),
                asked: json!({"kind": "note", "text": text}),
            })
        };
        let presses = Arc::new(Presses::default());
        let come = |text: &str| Arc::clone(&presses).arrives(what(text));

        let other = come("other");
        let turn = other.turn_now().unwrap();
        let waits = come("one");
        assert!(!waits.may_be_done(), "another one's turn");
        let after = come("one");
        assert!(waits.may_be_done(), "an equal one waits too");
        drop(after);
        assert!(!waits.may_be_done());
        drop(turn);
        assert!(waits.may_be_done(), "the turn is free");
        drop((waits, other));

        let first = come("one");
        let turn = first.turn_now().unwrap();
        let waits = come("one");
        drop((turn, first));
        let next = come("other");
        let _turn = next.turn_now().unwrap();
        assert!(waits.may_be_done(), "the equal one is over");
    }

    /// The locks of the presses are kept while a press has one, and no
    /// longer.
    #[test]
    fn a_ticket_with_no_press_on_its_way_keeps_no_lock() {
        let t = Tickets {
            sites: BTreeMap::new(),
            setups: BTreeMap::new(),
            read: Arc::new(IssuesKept::new(1)),
            reading: Mutex::default(),
            pressing: Mutex::default(),
        };
        let held = t.turn("acme-web", 1);
        for n in 2..9 {
            drop(t.turn("acme-web", n));
        }
        assert!(Arc::ptr_eq(&held, &t.turn("acme-web", 1)));
        assert_eq!(lock(&t.pressing).len(), 1);
    }

    /// A factory that counts what it is asked, and never answers it.
    #[derive(Default)]
    struct Asked(AtomicU64);

    impl Asked {
        fn away<T>(&self) -> Result<T, String> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Err("away".to_owned())
        }
    }

    impl Floor for Asked {
        fn status<'a>(&'a self, _: &'a str, _: GatePlace) -> Fut<'a, factory_api::Status> {
            Box::pin(async { self.away() })
        }
        fn history<'a>(
            &'a self,
            _: &'a str,
            _: u64,
            _: GatePlace,
        ) -> Fut<'a, factory_api::History> {
            Box::pin(async { self.away() })
        }
        fn skills<'a>(
            &'a self,
            _: &'a str,
            _: factory_api::ChatHost,
            _: GatePlace,
        ) -> Fut<'a, factory_api::PluginSkills> {
            Box::pin(async { self.away() })
        }
    }

    /// What a page shows of a factory and of a ticket is read anew when the
    /// clock was set by an hour.
    #[tokio::test]
    async fn a_clock_set_by_an_hour_ends_what_a_page_was_read_from() {
        use tehas_ports::fake::{FakeSite, World};
        let (f, d) = ("acme-web", testing::TestDir::new("workshop-kept"));
        let store = Arc::new(Store::open(&d.path().join("k.db")).unwrap());
        let app = App::new(store, broadcast::channel(16).0, Vec::new());
        let floor = Arc::new(Asked::default());
        app.keep_floor(Arc::clone(&floor) as Arc<dyn Floor>, Arc::default());
        let site: Arc<dyn tehas_ports::Site> =
            Arc::new(FakeSite::new(&World::new().ticket(1, |t| t)));
        let setup = TicketSetup {
            factory: f.into(),
            repo: "acme/acme-web".into(),
            tickets: settings::Tickets::Managed,
            markers: Default::default(),
            machine: Default::default(),
        };
        app.keep_tickets(vec![setup], [(f.to_owned(), Arc::clone(&site))].into());
        let t = app.tickets.get().unwrap();
        let issue = ticket_port::work_item(&site, 1).await.unwrap().unwrap();
        let mut old = issue.clone();
        old.ticket.digest.title = "as it was".into();
        let key = || (f.to_owned(), 1);
        for (by, kept) in [(0, true), (-3600, false), (3600, false)] {
            let at = now() + by;
            let asked = || floor.0.swap(0, Ordering::Relaxed);
            let read = || lock(&app.board.floor_read);
            read().status.insert(f.to_owned(), (at, None));
            read().history.insert(key(), (at, None));
            let _ = app.floor_status(&By::Own, f).await;
            assert_eq!(asked() == 0, kept, "{by}: the status");
            let _ = app.floor_history(&By::Own, f, 1).await;
            assert_eq!(asked() == 0, kept, "{by}: the history");
            read().status.insert(f.to_owned(), (at, None));
            app.kept_previews(f);
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert_eq!(asked() == 0, kept, "{by}: the previews");

            t.read.keep(t.read.start(), at, key(), Some(old.clone()));
            let who = Whose {
                login: "jules",
                account: "",
            };
            let first = app.first_view(f, 1, who);
            assert_eq!(first.is_some(), kept, "{by}: the first view");
            let got = app.read_issue(t, &t.setups[f], 1, Age::Recent).await;
            let was = got.unwrap().unwrap().ticket.digest.title == "as it was";
            assert_eq!(was, kept, "{by}: the ticket");
        }
    }

    /// An older copy of a factory's status is not told as what it holds where
    /// the read after it failed or had no place.
    #[tokio::test]
    async fn an_older_list_is_not_told_for_a_read_that_failed() {
        let (f, d) = ("acme-web", testing::TestDir::new("workshop-held"));
        let store = Arc::new(Store::open(&d.path().join("k.db")).unwrap());
        let app = App::new(store, broadcast::channel(16).0, Vec::new());
        let floor = Arc::new(Asked::default());
        let places = Arc::<workshop_sync::Places>::default();
        app.keep_floor(Arc::clone(&floor) as Arc<dyn Floor>, Arc::clone(&places));
        let setup = TicketSetup {
            factory: f.into(),
            repo: "acme/acme-web".into(),
            tickets: settings::Tickets::Managed,
            markers: ["jules".to_owned()].into(),
            machine: Default::default(),
        };
        app.keep_tickets(vec![setup], BTreeMap::new());
        let jules = auth::Person::new("jules".into(), "made-up".into());
        let status = json!({
            "api": 1, "time": "2026-11-18T12:00:00Z", "age": 0, "stale": false,
            "state": "pass", "reasons": [], "paused": {"local": false},
            "limit": {"state": "none"}, "running": [], "held": [],
        });
        let status = factory_api::Status::parse(&status.to_string()).unwrap();
        let mut taken = Vec::new();
        for (ago, asked, read) in [(1, 0, true), (60, 1, false), (60, 1, false)] {
            let entry = (now() - ago, Some(status.clone()));
            lock(&app.board.floor_read).status.insert(f.into(), entry);
            let got = app.held_json(f, &jules).await.into_body().collect().await;
            let got: Value = serde_json::from_slice(&got.unwrap().to_bytes()).unwrap();
            assert_eq!(
                got["held"].is_array(),
                read,
                "{ago} s, {}: {got}",
                taken.len()
            );
            assert_eq!(floor.0.load(Ordering::Relaxed), asked);
            // The third time there is no place.
            if asked == 1 {
                let by = By::person(jules.counted_as());
                taken.extend(std::iter::from_fn(|| places.take(&by, Some(f)).ok()));
            }
        }
        assert!(!taken.is_empty());
    }

    /// A ticket the page's ask cannot read whole is read again with less,
    /// never blank: a note too large is read cut, and more open changes
    /// than the page reads is read with none, its list empty with `more`.
    #[tokio::test]
    async fn a_ticket_too_large_or_closed_by_too_many_changes_is_read_with_less() {
        use tehas_ports::fake::{BoardOp, FakeSite, Fault, Faulty, Op, World};
        let world = World::new().ticket(1, |t| t.comment("jules", "words"));
        for fault in [Fault::TooLarge, Fault::Cut] {
            let site: Arc<dyn tehas_ports::Site> = Arc::new(
                Faulty::new(FakeSite::new(&world))
                    .on(Op::Board(BoardOp::WorkItem), fault)
                    .times(1),
            );
            let item = ticket_port::work_item(&site, 1)
                .await
                .unwrap_or_else(|o| panic!("{fault:?}: {o:?}"))
                .unwrap();
            match fault {
                Fault::TooLarge => assert!(item.ticket_comments().more),
                _ => assert!(item.changes.more && item.changes.items.is_empty()),
            }
        }
    }

    #[test]
    fn a_page_carries_a_tag_of_its_bytes() {
        let a = page("<p>a</p>".into());
        let tag = a.headers().get(header::ETAG).unwrap().clone();
        let same = page("<p>a</p>".into());
        assert_eq!(same.headers().get(header::ETAG), Some(&tag));
        let other = page("<p>b</p>".into());
        assert_ne!(other.headers().get(header::ETAG), Some(&tag));
        let t = tag.to_str().unwrap();
        assert!(t.starts_with('"') && t.ends_with('"') && t.len() > 2, "{t}");
    }

    #[test]
    fn a_held_page_is_a_304_with_no_body() {
        let tag = page("<p>a</p>".into())
            .headers()
            .get(header::ETAG)
            .unwrap()
            .clone();
        let h = |v: &str| HeaderValue::from_str(v).unwrap();
        let weak = h(&format!("W/{}", tag.to_str().unwrap()));
        let listed = h(&format!("\"x\", {}", tag.to_str().unwrap()));
        for asked in [tag.clone(), weak, listed, h("*")] {
            let r = unless_held(Some(&asked), page("<p>a</p>".into()));
            assert_eq!(r.status(), StatusCode::NOT_MODIFIED, "{asked:?}");
            assert_eq!(r.headers().get(header::ETAG), Some(&tag));
            assert!(r.headers().get(header::CONTENT_TYPE).is_none());
            assert_eq!(r.body().size_hint().exact(), Some(0));
        }
    }

    #[test]
    fn a_changed_page_or_one_not_held_goes_out_whole() {
        let old = page("<p>a</p>".into())
            .headers()
            .get(header::ETAG)
            .unwrap()
            .clone();
        let r = unless_held(Some(&old), page("<p>b</p>".into()));
        assert_eq!(r.status(), StatusCode::OK);
        let r = unless_held(None, page("<p>a</p>".into()));
        assert_eq!(r.status(), StatusCode::OK);
        // Only a page has a tag: anything else goes out as it is.
        let r = unless_held(
            Some(&HeaderValue::from_static("*")),
            full(StatusCode::OK, "text/plain; charset=utf-8", "ok"),
        );
        assert_eq!(r.status(), StatusCode::OK);
        let mut missing = page("<p>a</p>".into());
        *missing.status_mut() = StatusCode::NOT_FOUND;
        assert_eq!(
            unless_held(Some(&old), missing).status(),
            StatusCode::NOT_FOUND
        );
    }

    /// A kept list's menu view, as a part's list names it.
    fn menu_view(
        id: &str,
        title: &str,
        order: u64,
        kind: &str,
        path: &str,
    ) -> wire::view_list::View {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "title": title,
            "place": {"kind": "menu", "order": order},
            "source": {"kind": kind, "path": path},
            "for": "signed-in",
        }))
        .unwrap()
    }

    /// `views` as one part's kept views, the part `plant-a`.
    fn one_part(views: &[wire::view_list::View]) -> Vec<(String, wire::view_list::View)> {
        views
            .iter()
            .map(|v| ("plant-a".to_owned(), v.clone()))
            .collect()
    }

    /// No factory offers a page: the bar draws no Releases.
    fn none(_: &str, _: Offer) -> Option<OfferedAt> {
        None
    }

    /// `acme-web` has milestones; `acme-api` none.
    fn offers(f: &str, offer: Offer) -> Option<OfferedAt> {
        match (f, offer) {
            ("acme-web", Offer::Releases) => Some(OfferedAt::Landing),
            _ => None,
        }
    }

    /// The bar's entries as `(label, href, current)`, for one comparison.
    fn drawn(entries: &[pages::MenuEntry]) -> Vec<(&str, &str, bool)> {
        entries
            .iter()
            .map(|e| (e.label.as_str(), e.href.as_str(), e.current))
            .collect()
    }

    /// The shell's own entries in their order, signed in on the landing
    /// site (#2098, spec 7.2): no Sign in once someone is, the factories
    /// in the order given, the room last, and the page's own marked.
    #[test]
    fn the_shell_bar_draws_its_own_views_in_order_and_marks_the_page() {
        let got = shell_entries(
            "/factory/acme-web",
            Some("jules"),
            "",
            ["acme-api", "acme-web"],
            &none,
            &[],
            &[],
        );
        assert_eq!(
            drawn(&got),
            [
                ("Industry", "/", false),
                ("Chat", "/chat", false),
                ("acme-api", "/factory/acme-api", false),
                ("acme-web", "/factory/acme-web", true),
                ("Room", "/room", false),
            ]
        );
        // Signed out, Sign in stands after Industry, on its page it is
        // the one marked, and no factory is named.
        let got = shell_entries("/signin", None, "", ["acme-web"], &none, &[], &[]);
        assert_eq!(
            drawn(&got),
            [
                ("Industry", "/", false),
                ("Sign in", "/signin", true),
                ("Chat", "/chat", false),
                ("Room", "/room", false),
            ]
        );
    }

    /// On the chat's and a host's site every entry carries the landing's
    /// origin, Chat too, and Chat is marked on every tab's address.
    #[test]
    fn the_shell_bar_off_the_landing_site_leads_back_to_it() {
        const AT: &str = "http://industry.example.org";
        for path in ["/chat", "/chat/acme-web"] {
            let got = shell_entries(path, Some("jules"), AT, ["acme-web"], &none, &[], &[]);
            assert_eq!(
                drawn(&got),
                [
                    ("Industry", "http://industry.example.org/", false),
                    ("Chat", "http://industry.example.org/chat", true),
                    (
                        "acme-web",
                        "http://industry.example.org/factory/acme-web",
                        false
                    ),
                    ("Room", "http://industry.example.org/room", false),
                ],
                "{path}"
            );
        }
        let got = shell_entries(
            "/acme-web/ticket/1",
            Some("jules"),
            AT,
            ["acme-web"],
            &none,
            &[],
            &[],
        );
        assert!(got.iter().all(|e| !e.current), "{got:?}");
    }

    /// The kept list's menu views join the shell's before the room, by
    /// their order and then id, `{factory}` as the first factory; a
    /// view of another place, or one the shell already draws, is left
    /// out, and the page a view names is marked.
    #[test]
    fn the_shell_bar_merges_the_kept_list() {
        let kept = [
            menu_view(
                "rel",
                "Releases",
                420,
                "surface",
                "/factory/{factory}/releases",
            ),
            menu_view(
                "ms",
                "Milestones",
                410,
                "surface",
                "/factory/acme-web/milestones",
            ),
            menu_view("b", "Board", 410, "surface", "/factory/acme-web/board"),
            menu_view("again", "acme-web", 5, "surface", "/factory/acme-web"),
            serde_json::from_value(serde_json::json!({
                "id": "tab",
                "title": "A tab",
                "place": {"kind": "factory-tab", "order": 1},
                "source": {"kind": "surface", "path": "/tab"},
                "for": "signed-in",
            }))
            .unwrap(),
        ];
        let got = shell_entries(
            "/factory/acme-web/milestones",
            Some("jules"),
            "",
            ["acme-web"],
            &none,
            &one_part(&kept),
            &[],
        );
        assert_eq!(
            drawn(&got),
            [
                ("Industry", "/", false),
                ("Chat", "/chat", false),
                ("acme-web", "/factory/acme-web", false),
                ("Board", "/factory/acme-web/board", false),
                ("Milestones", "/factory/acme-web/milestones", true),
                ("Releases", "/factory/acme-web/releases", false),
                ("Room", "/room", false),
            ]
        );
        // With no factory, a view that names one has nothing to name.
        let got = shell_entries(
            "/",
            Some("jules"),
            "",
            [],
            &none,
            &one_part(&kept[..1]),
            &[],
        );
        assert!(!got.iter().any(|e| e.label == "Releases"), "{got:?}");
    }

    /// Every part's kept list joins the bar, not one named part's: the
    /// views of two annexes are drawn as one run by order, a tie by part
    /// and then id in byte order and never by title (spec 7.2.1, N3), and
    /// a part with no menu view adds nothing.
    #[test]
    fn the_shell_bar_draws_every_parts_kept_list_in_one_order() {
        let mut kept = one_part(&[
            menu_view("zz", "A first by title", 420, "surface", "/plant-a/zz"),
            menu_view("aa", "Plant aa", 420, "surface", "/plant-a/aa"),
            menu_view("lone", "Plant lone", 405, "surface", "/plant-a/lone"),
        ]);
        for v in [
            menu_view("aa", "Other aa", 420, "surface", "/plant-b/aa"),
            menu_view("mid", "Other mid", 410, "surface", "/plant-b/mid"),
        ] {
            kept.push(("plant-b".to_owned(), v));
        }
        kept.push((
            "Zed".to_owned(),
            menu_view("x", "Upper part", 420, "surface", "/zed/x"),
        ));
        let got = shell_entries(
            "/plant-b/mid",
            Some("jules"),
            "",
            ["acme-web"],
            &none,
            &kept,
            &[],
        );
        assert_eq!(
            drawn(&got),
            [
                ("Industry", "/", false),
                ("Chat", "/chat", false),
                ("acme-web", "/factory/acme-web", false),
                ("Plant lone", "/plant-a/lone", false),
                ("Other mid", "/plant-b/mid", true),
                // "Zed" sorts before "plant-a" and "plant-b" in byte order.
                ("Upper part", "/zed/x", false),
                ("Plant aa", "/plant-a/aa", false),
                ("A first by title", "/plant-a/zz", false),
                ("Other aa", "/plant-b/aa", false),
                ("Room", "/room", false),
            ]
        );
        // The same views given in another order draw the same run.
        kept.reverse();
        let again = shell_entries(
            "/plant-b/mid",
            Some("jules"),
            "",
            ["acme-web"],
            &none,
            &kept,
            &[],
        );
        assert_eq!(drawn(&again), drawn(&got));
    }

    /// The core's items and the parts' views are one run by number (spec
    /// 7.2.1, N2): a part's view at 350 stands between Chat (300) and the
    /// factories (400), one at 50 before Industry (100), one at 1000
    /// after Room (500).
    #[test]
    fn the_shell_bar_slots_a_parts_view_between_the_cores_numbers() {
        let kept = one_part(&[
            menu_view("mid", "Plant mid", 350, "surface", "/plant-a/mid"),
            menu_view("first", "Plant first", 50, "surface", "/plant-a/first"),
            menu_view("last", "Plant last", 1000, "surface", "/plant-a/last"),
        ]);
        let got = shell_entries(
            "/",
            Some("jules"),
            "",
            ["acme-api", "acme-web"],
            &none,
            &kept,
            &[],
        );
        assert_eq!(
            drawn(&got),
            [
                ("Plant first", "/plant-a/first", false),
                ("Industry", "/", true),
                ("Chat", "/chat", false),
                ("Plant mid", "/plant-a/mid", false),
                ("acme-api", "/factory/acme-api", false),
                ("acme-web", "/factory/acme-web", false),
                ("Room", "/room", false),
                ("Plant last", "/plant-a/last", false),
            ]
        );
    }

    /// A part's view at 400 ties the factories' run: the tie is drawn by
    /// part and then id in byte order (spec 7.2.1, N3), the core sorting
    /// as the part `industry`, so `acme` stands before the whole run and
    /// `plant-a` after it, and within one part the id decides.
    #[test]
    fn the_shell_bar_draws_a_tie_with_the_factories_by_part_then_id() {
        let mut kept = one_part(&[
            menu_view("b", "Plant b", 400, "surface", "/plant-a/b"),
            menu_view("a", "Plant a", 400, "surface", "/plant-a/a"),
        ]);
        kept.push((
            "acme".to_owned(),
            menu_view("z", "Acme z", 400, "surface", "/acme/z"),
        ));
        let got = shell_entries(
            "/",
            Some("jules"),
            "",
            ["acme-api", "acme-web"],
            &none,
            &kept,
            &[],
        );
        assert_eq!(
            drawn(&got),
            [
                ("Industry", "/", true),
                ("Chat", "/chat", false),
                ("Acme z", "/acme/z", false),
                ("acme-api", "/factory/acme-api", false),
                ("acme-web", "/factory/acme-web", false),
                ("Plant a", "/plant-a/a", false),
                ("Plant b", "/plant-a/b", false),
                ("Room", "/room", false),
            ]
        );
    }

    /// A part's view that copies a core item, label and link, never takes
    /// its place: Chat stays at 300 and is drawn once, though the copy's
    /// number would put it first; a copy of a factory's entry likewise.
    #[test]
    fn the_shell_bar_keeps_a_core_item_where_a_part_copies_it() {
        let kept = one_part(&[
            menu_view("chat", "Chat", 50, "surface", "/chat"),
            menu_view("web", "acme-web", 10, "surface", "/factory/acme-web"),
        ]);
        let got = shell_entries("/chat", Some("jules"), "", ["acme-web"], &none, &kept, &[]);
        assert_eq!(
            drawn(&got),
            [
                ("Industry", "/", false),
                ("Chat", "/chat", true),
                ("acme-web", "/factory/acme-web", false),
                ("Room", "/room", false),
            ]
        );
    }

    /// Spec 7.2.1 lists the core's menu numbers as the shell is built
    /// (N2): its table is the one `CORE_MENU` makes, row for row, so the
    /// two cannot drift apart unseen.
    #[test]
    fn the_specs_core_menu_numbers_are_the_shells() {
        const SPEC: &str = include_str!("../../../docs/specs/2026-12-01-ui-layer.md");
        let mut table = String::from("| Order | Item | Id |\n| --- | --- | --- |\n");
        for item in &CORE_MENU {
            table.push_str(&format!(
                "| `{}` | {} | `{}` |\n",
                item.order, item.name, item.id
            ));
        }
        // The table stands in a list item, so its lines are indented.
        let spec: String = SPEC.lines().map(|l| format!("{}\n", l.trim())).collect();
        assert!(
            spec.contains(&table),
            "spec 7.2.1 should list the core's menu as\n{table}"
        );
        // The hundreds, in the order drawn, so a part has a gap at each.
        let orders: Vec<u64> = CORE_MENU.iter().map(|i| i.order).collect();
        assert_eq!(orders, [100, 200, 300, 400, 500, 600, 700]);
    }

    /// Releases (600) is a core item after Room (#2104): signed in, one
    /// entry per factory that offers the page, on the landing site to
    /// today's Releases view.
    #[test]
    fn the_shell_bar_draws_releases_for_the_factories_that_offer_it() {
        let got = shell_entries("/", Some("jules"), "", ["acme-web"], &offers, &[], &[]);
        assert_eq!(
            drawn(&got),
            [
                ("Industry", "/", true),
                ("Chat", "/chat", false),
                ("acme-web", "/factory/acme-web", false),
                ("Room", "/room", false),
                ("Releases", "/factory/acme-web/releases", false),
            ]
        );
        // Two factories: Releases for the one with milestones; off the
        // landing site it carries the landing's origin.
        const AT: &str = "http://industry.example.org";
        let got = shell_entries(
            "/chat",
            Some("jules"),
            AT,
            ["acme-api", "acme-web"],
            &offers,
            &[],
            &[],
        );
        assert_eq!(
            drawn(&got)[5..],
            [(
                "Releases",
                "http://industry.example.org/factory/acme-web/releases",
                false
            )]
        );
        // Signed out, it is not drawn.
        let got = shell_entries("/signin", None, "", ["acme-web"], &offers, &[], &[]);
        assert!(!got.iter().any(|e| e.label == "Releases"), "{got:?}");
        // A part's copy of the core's Releases, label and link, is drawn
        // once, where the core's number puts it.
        let kept = [menu_view(
            "releases",
            "Releases",
            460,
            "surface",
            "/factory/{factory}/releases",
        )];
        let got = shell_entries(
            "/",
            Some("jules"),
            "",
            ["acme-web"],
            &offers,
            &one_part(&kept),
            &[],
        );
        let labels: Vec<&str> = got.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, ["Industry", "Chat", "acme-web", "Room", "Releases"]);
    }

    /// Both factories have milestones: the core draws Releases for each
    /// (#2491).
    fn both_offers(_: &str, offer: Offer) -> Option<OfferedAt> {
        match offer {
            Offer::Releases => Some(OfferedAt::Landing),
        }
    }

    /// With two factories that have milestones, a part's own Releases
    /// view replaces the core's Releases item for its factory alone, at
    /// the core's number, and no factory's Releases is drawn twice or
    /// dropped: the bar decides a repeated Releases by which factory's
    /// view it is, not by label and link (#2491).
    #[test]
    fn the_shell_bar_draws_one_releases_per_factory_where_a_part_gives_its_own_view() {
        // The part gives the first factory its own Releases view; the
        // second has the core's alone.
        let kept = one_part(&[menu_view(
            "releases",
            "Releases",
            460,
            "surface",
            "/factory/{factory}/releases",
        )]);
        let got = shell_entries(
            "/",
            Some("jules"),
            "",
            ["acme-api", "acme-web"],
            &both_offers,
            &kept,
            &[],
        );
        assert_eq!(
            drawn(&got),
            [
                ("Industry", "/", true),
                ("Chat", "/chat", false),
                ("acme-api", "/factory/acme-api", false),
                ("acme-web", "/factory/acme-web", false),
                ("Room", "/room", false),
                ("Releases", "/factory/acme-api/releases", false),
                ("acme-web · Releases", "/factory/acme-web/releases", false),
            ]
        );
        // Each factory's Releases is drawn exactly once, and it is the
        // right one: the part's for the first, the core's for the second.
        let releases: Vec<(&str, &str)> = got
            .iter()
            .filter(|e| e.label.ends_with("Releases"))
            .map(|e| (e.label.as_str(), e.href.as_str()))
            .collect();
        assert_eq!(
            releases,
            [
                ("Releases", "/factory/acme-api/releases"),
                ("acme-web · Releases", "/factory/acme-web/releases"),
            ]
        );
    }

    /// Of several parts that each give the same factory their own
    /// Releases view, one item stands in the core's place: the first in
    /// the run by number, part and id, and no other view of that
    /// factory's Releases is drawn (#2491).
    #[test]
    fn the_shell_bar_draws_one_parts_releases_per_factory() {
        let mut kept = one_part(&[menu_view(
            "late",
            "A Releases",
            470,
            "surface",
            "/factory/acme-api/releases",
        )]);
        kept.push((
            "plant-b".to_owned(),
            menu_view(
                "own",
                "B Releases",
                460,
                "surface",
                "/factory/{factory}/releases",
            ),
        ));
        let got = shell_entries(
            "/",
            Some("jules"),
            "",
            ["acme-api", "acme-web"],
            &both_offers,
            &kept,
            &[],
        );
        let releases: Vec<(&str, &str)> = got
            .iter()
            .filter(|e| e.label.ends_with("Releases"))
            .map(|e| (e.label.as_str(), e.href.as_str()))
            .collect();
        assert_eq!(
            releases,
            [
                ("B Releases", "/factory/acme-api/releases"),
                ("acme-web · Releases", "/factory/acme-web/releases"),
            ]
        );
        // The rest of the bar is untouched: the item stands at the core's
        // number, after the room, and nothing of its kind before it.
        let labels: Vec<&str> = got.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Industry",
                "Chat",
                "acme-api",
                "acme-web",
                "Room",
                "B Releases",
                "acme-web · Releases",
            ]
        );
    }

    /// The core's Releases keeps the host bridge's name, and the bridge
    /// still offers it while the factory's dashboard is legacy (#2104).
    #[test]
    fn the_core_item_and_the_host_bridge_offer_releases_alike() {
        let names: Vec<&str> = CORE_MENU[5..6].iter().map(|i| i.name).collect();
        assert_eq!(names, [RELEASES_LABEL]);
        let answer = bridge_answer(
            false,
            Some("http://industry.example.org/factory/acme-web/releases"),
            0,
        );
        let ids: Vec<&str> = answer["menu"]
            .as_array()
            .map(|m| m.iter().filter_map(|i| i["id"].as_str()).collect())
            .unwrap_or_default();
        assert_eq!(ids, [RELEASES_ITEM]);
    }

    /// The kept list's views are signed-in views: a signed-out page, and
    /// the sign-in's page, draw none of them.
    #[test]
    fn the_shell_bar_draws_no_kept_view_signed_out_or_on_the_sign_in() {
        let kept = [menu_view(
            "ms",
            "Milestones",
            10,
            "surface",
            "/factory/acme-web/milestones",
        )];
        for (path, login) in [
            ("/", None),
            ("/factory/acme-web", None),
            ("/signin", Some("jules")),
        ] {
            let got = shell_entries(path, login, "", ["acme-web"], &none, &one_part(&kept), &[]);
            assert!(
                !got.iter().any(|e| e.label == "Milestones"),
                "{path} {got:?}"
            );
        }
        let got = shell_entries(
            "/",
            Some("jules"),
            "",
            ["acme-web"],
            &none,
            &one_part(&kept),
            &[],
        );
        assert!(got.iter().any(|e| e.label == "Milestones"), "{got:?}");
    }

    /// A kept view's path is a link only when it is a same-site absolute
    /// path of a surface: a scheme, another host, a backslash, a relative
    /// path or a plugin's files are left out, on every site's prefix.
    #[test]
    fn the_shell_bar_drops_a_kept_view_that_leads_off_the_site() {
        let bad = [
            "javascript:alert(1)",
            "https://elsewhere.example/x",
            "//elsewhere.example/x",
            "/\\elsewhere.example/x",
            "/x\\y",
            "@elsewhere.example/x",
            "x/y",
            "",
            "/\t/elsewhere.example/x",
            "/\r/elsewhere.example/x",
            "/\n/elsewhere.example/x",
            "/x\ty",
        ];
        for path in bad {
            assert!(!same_site_path(path), "{path}");
            let kept = [menu_view("v", "Away", 1, "surface", path)];
            for prefix in ["", "http://industry.example.org"] {
                let got = shell_entries(
                    "/",
                    Some("jules"),
                    prefix,
                    ["acme-web"],
                    &none,
                    &one_part(&kept),
                    &[],
                );
                assert!(!got.iter().any(|e| e.label == "Away"), "{path:?} {got:?}");
            }
        }
        let plugin = [menu_view("p", "Plugin", 1, "plugin", "/plugin/files")];
        let got = shell_entries(
            "/",
            Some("jules"),
            "",
            ["acme-web"],
            &none,
            &one_part(&plugin),
            &[],
        );
        assert!(!got.iter().any(|e| e.label == "Plugin"), "{got:?}");
        assert!(same_site_path("/factory/acme-web/milestones"));
        let kept = [menu_view("v", "Here", 1, "surface", "/here")];
        let got = shell_entries(
            "/",
            Some("jules"),
            "http://industry.example.org",
            [],
            &none,
            &one_part(&kept),
            &[],
        );
        assert!(
            got.iter()
                .any(|e| e.label == "Here" && e.href == "http://industry.example.org/here"),
            "{got:?}"
        );
    }

    /// The landing table admits the chat's two shapes as its router has
    /// them: `/chat` and one tab under it, nothing deeper or empty.
    #[test]
    fn the_landing_table_admits_the_chat_paths_its_router_serves() {
        let get = Method::GET;
        for path in ["/signin", "/room", "/chat", "/chat/acme-web"] {
            assert!(landing_asked_of_table(&get, path), "{path}");
        }
        for path in ["/chat/", "/chat/a/b", "/chat//a", "/room/x"] {
            assert!(!landing_asked_of_table(&get, path), "{path}");
        }
        assert!(!landing_asked_of_table(&Method::POST, "/chat"));
    }

    /// A page's live stream hears of a line that comes while its first block
    /// is made.
    #[tokio::test]
    async fn a_line_that_comes_with_the_first_block_is_sent() {
        let dir = testing::TestDir::new("each-second");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let app = App::new(store, broadcast::channel(1).0, Vec::new());
        let made = std::sync::atomic::AtomicU32::new(0);
        let r = app.each_second(move |app, came| {
            assert!(came, "not for a second that brought none");
            let n = made.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if n == 0 {
                app.board.live.send(()).ok();
            }
            Tick::Send(Bytes::from(n.to_string()))
        });
        let mut body = r.into_body();
        for want in ["0", "1"] {
            let frame = tokio::time::timeout(Duration::from_secs(5), body.frame()).await;
            let frame = frame.expect("a block in time").unwrap().unwrap();
            assert_eq!(frame.into_data().unwrap(), want);
        }
    }

    const AFAR: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 7));
    const HERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    #[test]
    fn domain_is_the_host_after_its_first_label() {
        assert_eq!(
            domain_of("industry.example.org").as_deref(),
            Some("example.org")
        );
        assert_eq!(
            domain_of("chat.Example.org:8490").as_deref(),
            Some("example.org:8490")
        );
        assert_eq!(domain_of("chat"), None);
        assert_eq!(domain_of("chat."), None);
        assert_eq!(domain_of("chat.a..b"), None);
        assert_eq!(domain_of("chat.ex\"ample.org"), None);
        assert_eq!(domain_of("chat.example.org:80x"), None);
    }

    #[test]
    fn no_viewer_from_afar_is_refused() {
        assert_eq!(mover_of(None, AFAR), Err("X-Viewer is missing"));
        let v6 = "2001:db8::7".parse().unwrap();
        assert_eq!(mover_of(None, v6), Err("X-Viewer is missing"));
    }

    #[test]
    fn no_viewer_from_this_machine_is_millwright() {
        assert_eq!(mover_of(None, HERE), Ok(Who::Millwright));
        assert_eq!(
            mover_of(None, IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)),
            Ok(Who::Millwright)
        );
    }

    #[test]
    fn valid_viewer_is_that_window_from_anywhere() {
        let h = HeaderValue::from_static("w1");
        assert_eq!(mover_of(Some(&h), AFAR), Ok(Who::Viewer("w1".into())));
        assert_eq!(mover_of(Some(&h), HERE), Ok(Who::Viewer("w1".into())));
    }

    #[test]
    fn bad_viewer_is_refused_even_from_this_machine() {
        let h = HeaderValue::from_static("not a viewer id");
        assert_eq!(mover_of(Some(&h), HERE), Err("X-Viewer is not a viewer id"));
        assert_eq!(mover_of(Some(&h), AFAR), Err("X-Viewer is not a viewer id"));
        let empty = HeaderValue::from_static("");
        assert_eq!(
            mover_of(Some(&empty), HERE),
            Err("X-Viewer is not a viewer id")
        );
    }

    /// The vendored element that frames a plugin's view, as the pinned
    /// tehas release ships it (#2528).
    const PLUGIN_VIEW: &[u8] = include_bytes!("../../../vendor/tehas/host/fun/kit/plugin-view.js");

    /// The element that frames a plugin's view is served as the pinned
    /// tehas release vendors it, byte for byte and under the name of its
    /// hash, so the shell frames an annex's view with the very channel,
    /// limits and confirms a factory plugin's view has (#2528).
    #[test]
    fn the_plugin_view_element_is_served_as_vendored() {
        use sha2::Digest;
        let served = ui::assets::FILES
            .iter()
            .find(|a| a.bytes == PLUGIN_VIEW)
            .expect("plugin-view.js is served");
        assert_eq!(served.kind, "text/javascript; charset=utf-8");
        let hash: String = sha2::Sha256::digest(PLUGIN_VIEW)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(served.path, format!("/plugin-view.{}.js", &hash[..8]));
        assert!(pages::hashed(served.path), "{}", served.path);
        let manifest = include_str!("../../../vendor/tehas/host/fun/kit/MANIFEST");
        let line = format!("file {hash} {} plugin-view.js", PLUGIN_VIEW.len());
        assert!(manifest.lines().any(|l| l == line), "{line}");
        // The PIN names where the files came from, in the form the pull
        // wrote: a commit of the factory, or the tag of a release, bare or
        // behind a `tag ` word. A release is the one the adapter's own pin
        // names, for the two move together.
        let pin = include_str!("../../../vendor/tehas/PIN").trim();
        if let Some(sha) = pin.strip_prefix("commit ") {
            assert!(
                sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
                "a commit PIN names a factory commit: {pin}"
            );
        } else {
            let adapter = include_str!("../../../vendor/tehas-adapter.pin");
            assert_eq!(
                adapter.lines().find_map(|l| l.strip_prefix("tag ")),
                Some(pin.strip_prefix("tag ").unwrap_or(pin)),
                "the files and the adapter come from one release"
            );
        }
        let text = std::str::from_utf8(PLUGIN_VIEW).unwrap();
        for limit in [
            "export const SANDBOX = \"allow-scripts\";",
            "export const MESSAGE_MAX = 65536;",
            "export const RATE = 20;",
            "export const LOAD_MAX = 2000;",
        ] {
            assert!(text.contains(limit), "{limit}");
        }
    }

    /// The vendored channel in Node, with no document: a view's message
    /// over the limit, one that transfers a port, and one of a type a view
    /// does not send are refused by the code a factory plugin's view gets,
    /// and the frame's sandbox allows scripts alone (#2528).
    #[test]
    fn the_vendored_channel_refuses_as_for_a_factory_plugin() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../vendor/tehas/host/fun/kit/plugin-view.js")
            .canonicalize()
            .unwrap();
        let url = serde_json::to_string(&format!("file://{}", file.display())).unwrap();
        let script = format!(
            "globalThis.HTMLElement = class {{}};\n\
             const m = await import({url});\n\
             const want = (got, code, why) => {{ if (got.type !== \"refused\" || got.code !== code) \
               throw new Error(why + \": \" + JSON.stringify(got)); }};\n\
             if (m.SANDBOX !== \"allow-scripts\") throw new Error(\"sandbox \" + m.SANDBOX);\n\
             if (m.MESSAGE_MAX !== 65536 || m.RATE !== 20 || m.LOAD_MAX !== 2000) throw new Error(\"limits\");\n\
             if (m.decode({{ type: \"ready\", v: 1 }}).type !== \"ready\") throw new Error(\"ready\");\n\
             want(m.decode({{ type: \"ready\", v: 1, pad: \"x\".repeat(65536) }}), \"too-large\", \"over the limit\");\n\
             want(m.decode({{ type: \"ready\", v: 1 }}, [{{}}]), \"malformed\", \"a port transferred\");\n\
             want(m.decode({{ type: \"output\", v: 1 }}), \"unknown\", \"a type a view does not send\");\n\
             want(m.decode({{ type: \"press\", v: 1, action: \"go\", nonce: \"x\", args: {{}} }}), \"malformed\", \"a bad nonce\");\n"
        );
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let args = [
            std::ffi::OsStr::new("--input-type=module"),
            std::ffi::OsStr::new("-e"),
            std::ffi::OsStr::new(&script),
        ];
        let Some(out) = testing::node::run(dir, &args, "the vendored plugin view channel") else {
            return;
        };
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The version the frames of these tests name (#2582).
    const V: &str = "0123456789abcdef";

    /// A bar for `jules` that frames one plugin view from each of
    /// `origins`, in that order (#2528), under the version [`V`].
    fn framing(origins: &[&str]) -> pages::Shell {
        let entries = origins
            .iter()
            .map(|o| {
                let src = format!("{o}/_v/{V}/plugin/room/dist/view/index.html");
                pages::MenuEntry {
                    label: "Room".to_owned(),
                    href: src.clone(),
                    current: false,
                    annex: None,
                    view: Some(pages::PluginFrame {
                        name: "room".to_owned(),
                        origin: (*o).to_owned(),
                        version: V.to_owned(),
                        src,
                        annex: "plant-a".to_owned(),
                        view: "room".to_owned(),
                    }),
                }
            })
            .collect();
        pages::Shell::bar(Some("jules"), entries)
    }

    /// A bar for `jules` that frames, for each `(origin, name)` of
    /// `views`, the plugin `name`'s view from its view site `origin`.
    fn framing_plugins(views: &[(&str, &str)]) -> pages::Shell {
        let entries = views
            .iter()
            .map(|(o, n)| {
                let src = format!("{o}/_v/{V}/plugin/{n}/dist/view/index.html");
                pages::MenuEntry {
                    label: (*n).to_owned(),
                    href: src.clone(),
                    current: false,
                    annex: None,
                    view: Some(pages::PluginFrame {
                        name: (*n).to_owned(),
                        origin: (*o).to_owned(),
                        version: V.to_owned(),
                        src,
                        annex: "plant-a".to_owned(),
                        view: "main".to_owned(),
                    }),
                }
            })
            .collect();
        pages::Shell::bar(Some("jules"), entries)
    }

    /// The page's policy names in `frame-src` exactly the path of each
    /// plugin its bar frames, `<origin>/_v/<version>/plugin/<name>/`, each once and in
    /// one order, and never a bare origin; a bar that frames none leaves
    /// the policy as it was, with no `frame-src` at all (#2528).
    #[test]
    fn the_shell_policy_frames_only_the_plugin_paths_its_bar_frames() {
        const BASE: &str = "default-src 'self'; script-src 'self'; style-src 'self'; \
             img-src 'self'; font-src 'self'; connect-src 'self'; object-src 'none'; \
             base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
        let plain = pages::Shell::bar(Some("jules"), Vec::new());
        assert!(!plain.framed);
        assert_eq!(shell_policy(&plain), BASE);
        assert_eq!(shell_policy(&plain), POLICY);
        let one = framing(&["http://obeya-view.tehas"]);
        assert!(one.framed);
        assert_eq!(
            shell_policy(&one),
            format!("{BASE}; frame-src http://obeya-view.tehas/_v/0123456789abcdef/plugin/room/")
        );
        let two = framing_plugins(&[
            ("https://shop-view.example.org", "till"),
            ("https://obeya-view.example.org", "room"),
            ("https://shop-view.example.org", "till"),
        ]);
        assert_eq!(
            shell_policy(&two),
            format!(
                "{BASE}; frame-src https://obeya-view.example.org/_v/0123456789abcdef/plugin/room/ \
                 https://shop-view.example.org/_v/0123456789abcdef/plugin/till/"
            )
        );
        // Two plugins of one view site are two paths, never its origin.
        let site = framing_plugins(&[
            ("http://plant-a-view.tehas", "wall"),
            ("http://plant-a-view.tehas", "room"),
        ]);
        let policy = shell_policy(&site);
        assert_eq!(
            policy,
            format!(
                "{BASE}; frame-src http://plant-a-view.tehas/_v/0123456789abcdef/plugin/room/ \
                 http://plant-a-view.tehas/_v/0123456789abcdef/plugin/wall/"
            )
        );
        for p in [shell_policy(&one), shell_policy(&two), policy] {
            let frame = p.split("; ").find_map(|d| d.strip_prefix("frame-src "));
            for source in frame.unwrap_or_default().split(' ') {
                assert!(
                    source.ends_with('/') && source.contains(&format!("/_v/{V}/plugin/")),
                    "{p}"
                );
            }
        }
        assert!(HeaderValue::from_str(&shell_policy(&two)).is_ok());
    }

    /// Whether the url `url` matches the CSP source expression `source`
    /// of a host and a path, as CSP3 matches a request before any
    /// redirect (section 6.7.2.12): the same scheme and host, and the
    /// path's parts equal once percent decoded, the expression's last
    /// part a prefix when it ends in `/` and the whole path otherwise.
    fn csp_matches(source: &str, url: &str) -> bool {
        fn split(u: &str) -> Option<(&str, &str)> {
            let (scheme, rest) = u.split_once("://")?;
            let at = rest.find('/').unwrap_or(rest.len());
            let (host, path) = rest.split_at(at);
            Some((&u[..scheme.len() + 3 + host.len()], path))
        }
        fn decode(part: &str) -> Vec<u8> {
            let b = part.as_bytes();
            let mut out = Vec::new();
            let mut i = 0;
            while i < b.len() {
                let hex = b
                    .get(i + 1..i + 3)
                    .and_then(|h| std::str::from_utf8(h).ok());
                match hex
                    .filter(|_| b[i] == b'%')
                    .map(|h| u8::from_str_radix(h, 16))
                {
                    Some(Ok(v)) => {
                        out.push(v);
                        i += 3;
                    }
                    _ => {
                        out.push(b[i]);
                        i += 1;
                    }
                }
            }
            out
        }
        let (Some((s_origin, s_path)), Some((u_origin, u_path))) = (split(source), split(url))
        else {
            return false;
        };
        if !s_origin.eq_ignore_ascii_case(u_origin) {
            return false;
        }
        if s_path.is_empty() {
            return true;
        }
        let exact = !s_path.ends_with('/');
        let mut s_parts: Vec<&str> = s_path.split('/').collect();
        if !exact {
            s_parts.pop();
        }
        let u_parts: Vec<&str> = u_path.split('/').collect();
        if s_parts.len() > u_parts.len() || (exact && s_parts.len() != u_parts.len()) {
            return false;
        }
        s_parts
            .iter()
            .zip(&u_parts)
            .all(|(s, u)| decode(s) == decode(u))
    }

    /// The `frame-src` sources of the page whose bar is `shell`.
    fn frame_sources(shell: &pages::Shell) -> Vec<String> {
        let p = shell_policy(shell);
        p.split("; ")
            .find_map(|d| d.strip_prefix("frame-src "))
            .map(|f| f.split(' ').map(str::to_owned).collect())
            .unwrap_or_default()
    }

    /// Each view the bar frames is at an address its page's `frame-src`
    /// lets in, byte for byte from the vouched view's `src`, while another
    /// plugin's path on the same view site, a path climbing out of the
    /// plugin's, and one that differs only in case or by an encoded slash
    /// are not (#2528).
    #[test]
    fn a_framed_view_is_let_in_at_its_plugins_path_alone() {
        let plugins = [vouched_view("room", 450)];
        let got = shell_entries("/", Some("jules"), "", [], &none, &[], &plugins);
        let shell = pages::Shell::bar(Some("jules"), got);
        let sources = frame_sources(&shell);
        assert_eq!(
            sources,
            ["http://plant-a-view.tehas/_v/0123456789abcdef/plugin/room/"]
        );
        let src = plugins[0].src();
        assert!(src.starts_with(&sources[0]), "{src} {sources:?}");
        let lets_in = |url: &str| sources.iter().any(|s| csp_matches(s, url));
        assert!(lets_in(&src));
        assert!(lets_in(
            "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/room/dist/view/wall.html"
        ));
        for url in [
            "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/wall/dist/view/index.html",
            "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/roomy/dist/view/index.html",
            "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/Room/dist/view/index.html",
            "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/ROOM/dist/view/index.html",
            "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/",
            "http://plant-a-view.tehas/",
            "http://plant-b-view.tehas/_v/0123456789abcdef/plugin/room/dist/view/index.html",
            "https://plant-a-view.tehas/_v/0123456789abcdef/plugin/room/dist/view/index.html",
            // Another version of the same plugin, and its plain path.
            "http://plant-a-view.tehas/_v/fedcba9876543210/plugin/room/dist/view/index.html",
            "http://plant-a-view.tehas/plugin/room/dist/view/index.html",
            "http://plant-a-view.tehas/_v/0123456789abcdef/",
        ] {
            assert!(!lets_in(url), "{url} {sources:?}");
        }
        // CSP3 drops the expression's empty last part, so the folder's own
        // name without its slash is let in too; the view site serves
        // nothing there.
        assert!(lets_in(
            "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/room"
        ));
        // Percent decoded parts are compared, so an encoded letter of the
        // plugin's own name names its own path; the view site serves no
        // path holding a percent at all.
        assert!(lets_in(
            "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/%72oom/dist/view/index.html"
        ));
        // CSP3 compares the decoded parts, so an encoded slash that climbs
        // out is not let in by the spec; Chrome matches the decoded path by
        // its prefix and lets it in. The view site refuses every path that
        // holds a percent (`annex_view`'s plain parts), so it serves
        // nothing there either way.
        assert!(!lets_in(
            "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/room%2F..%2Fwall/dist/view/index.html"
        ));
        // Two plugins framed on one page let in both paths and no third.
        let two = [
            vouched_view("room", 450),
            view_lists::PluginView {
                plugin: "wall".to_owned(),
                ..vouched_view("main", 460)
            },
        ];
        let got = shell_entries("/", Some("jules"), "", [], &none, &[], &two);
        let sources = frame_sources(&pages::Shell::bar(Some("jules"), got));
        assert_eq!(
            sources,
            [
                "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/room/",
                "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/wall/",
            ]
        );
        for v in &two {
            assert!(sources.iter().any(|s| v.src().starts_with(s.as_str())));
        }
        let third =
            "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/till/dist/view/index.html";
        assert!(!sources.iter().any(|s| csp_matches(s, third)));
    }

    /// A vouched view of an annex's embedded plugin, as the bar takes it.
    fn vouched_view(id: &str, order: u64) -> view_lists::PluginView {
        view_lists::PluginView {
            annex: "plant-a".to_owned(),
            plugin: "room".to_owned(),
            id: id.to_owned(),
            entry: format!("dist/view/{id}.html"),
            label: "Room".to_owned(),
            order,
            origin: "http://plant-a-view.tehas".to_owned(),
            version: V.to_owned(),
            page: true,
        }
    }

    /// The plugin arm (#2528): a vouched view is framed in its place in
    /// the run, read only, by its plugin's name from its view site; a
    /// plant's own plugin view is never drawn, whether the set holds it
    /// or not; signed out or on the sign-in no plugin view is drawn; with
    /// no plugin view the bar is the surfaces and the core's, as before.
    #[test]
    fn the_shell_bar_frames_a_vouched_plugin_view_and_never_a_plants() {
        let kept = one_part(&[
            menu_view("ms", "Milestones", 10, "surface", "/m"),
            menu_view("room", "Plant room", 20, "plugin", "/plugin/room"),
            menu_view("ghost", "Ghost", 30, "plugin", "/plugin/ghost"),
        ]);
        let plugins = [vouched_view("room", 450)];
        let got = shell_entries("/", Some("jules"), "", [], &none, &kept, &plugins);
        let labels: Vec<&str> = got.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, ["Milestones", "Industry", "Chat", "Room", "Room"]);
        let framed: Vec<&pages::MenuEntry> = got.iter().filter(|e| e.view.is_some()).collect();
        assert_eq!(framed.len(), 1, "{got:?}");
        assert_eq!(
            framed[0].href,
            "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/room/dist/view/room.html"
        );
        assert!(!framed[0].current);
        assert_eq!(
            framed[0].view,
            Some(pages::PluginFrame {
                name: "room".to_owned(),
                origin: "http://plant-a-view.tehas".to_owned(),
                version: V.to_owned(),
                src:
                    "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/room/dist/view/room.html"
                        .to_owned(),
                annex: "plant-a".to_owned(),
                view: "room".to_owned(),
            })
        );
        // The vouched view sits between the factories' 400 and the room's 500.
        let at = got.iter().position(|e| e.view.is_some()).unwrap();
        assert_eq!(got[at + 1].href, P_ROOM);
        for (path, login) in [("/", None), (P_SIGNIN, Some("jules"))] {
            let got = shell_entries(path, login, "", [], &none, &kept, &plugins);
            assert!(got.iter().all(|e| e.view.is_none()), "{path} {got:?}");
        }
        let surfaces = shell_entries("/", Some("jules"), "", [], &none, &kept, &[]);
        assert!(surfaces.iter().all(|e| e.view.is_none()), "{surfaces:?}");
        assert_eq!(
            surfaces
                .iter()
                .map(|e| e.label.as_str())
                .collect::<Vec<_>>(),
            ["Milestones", "Industry", "Chat", "Room"]
        );
        // Two views of one plugin are told apart by their ids.
        let two = [vouched_view("room", 450), vouched_view("wall", 460)];
        let got = shell_entries("/", Some("jules"), "", [], &none, &[], &two);
        let framed: Vec<&str> = got
            .iter()
            .filter(|e| e.view.is_some())
            .map(|e| e.label.as_str())
            .collect();
        assert_eq!(framed, ["Room · room", "Room · wall"]);
    }

    /// Two plugins of one annex that name a view by one id, at one
    /// number and with one label, give two frames and two entries, ordered
    /// by the plugin's name whatever order they came in (#2528).
    #[test]
    fn the_shell_bar_keeps_two_plugins_views_of_one_id() {
        let view = |plugin: &str| view_lists::PluginView {
            plugin: plugin.to_owned(),
            entry: "dist/view/index.html".to_owned(),
            ..vouched_view("main", 450)
        };
        let plugins = [view("wall"), view("room")];
        let got = shell_entries("/", Some("jules"), "", [], &none, &[], &plugins);
        let framed: Vec<&str> = got
            .iter()
            .filter(|e| e.view.is_some())
            .map(|e| e.href.as_str())
            .collect();
        assert_eq!(
            framed,
            [
                "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/room/dist/view/index.html",
                "http://plant-a-view.tehas/_v/0123456789abcdef/plugin/wall/dist/view/index.html",
            ]
        );
    }

    /// The bar draws a framed view as the element, with the element's
    /// script and no driver, and a bar that frames none loads no script.
    #[test]
    fn the_shell_bar_draws_the_element_with_its_script_and_no_driver() {
        let page = pages::room(Some(&framing(&["http://obeya-view.tehas"])));
        assert!(
            page.contains(&format!(
                "<tehas-plugin-view class=\"shell-nav-view\" name=\"room\" \
                 src=\"http://obeya-view.tehas/_v/0123456789abcdef/plugin/room/dist/view/index.html\" \
                 data-annex=\"plant-a\" view=\"room\" theme=\"{}\" locale=\"{}\" \
                 aria-label=\"Room\"></tehas-plugin-view>",
                pages::VIEW_THEME,
                pages::VIEW_LOCALE
            )),
            "{page}"
        );
        let script = format!(
            "<script type=\"module\" src=\"{}\"></script>",
            ui::assets::PLUGIN_VIEW_JS
        );
        assert_eq!(page.matches(&script).count(), 1, "{page}");
        assert!(!page.contains("driver"), "{page}");
        let plain = pages::room(Some(&pages::Shell::bar(Some("jules"), Vec::new())));
        assert!(!plain.contains("plugin-view"), "{plain}");
    }

    /// A ticket page on a host site, whose bar may frame a view and say that
    /// something may be missing, names no file that the site does not serve, nor
    /// does a script of it import one.
    #[test]
    fn a_host_site_serves_every_file_its_page_names() {
        let mut shell = framing(&["http://obeya-view.tehas"]);
        shell.waiting = true;
        let page = pages::ticket_at(
            pages::TicketHome::Host,
            "acme-web",
            9,
            Some("jules"),
            Some(&shell),
        );
        let is_file = |p: &str| {
            [".js", ".css", ".svg", ".woff2"]
                .iter()
                .any(|e| p.ends_with(e))
        };
        let mut named: Vec<String> = ["src=\"", "href=\""]
            .iter()
            .flat_map(|by| page.split(by).skip(1))
            .filter_map(|rest| rest.split('"').next())
            .filter(|p| p.starts_with('/') && is_file(p))
            .map(str::to_owned)
            .collect();
        for of_the_bar in ["/page-seen.", "/plugin-view.", "/shell-relay."] {
            assert!(named.iter().any(|p| p.starts_with(of_the_bar)), "{named:?}");
        }
        let mut seen = BTreeSet::new();
        while let Some(path) = named.pop() {
            if !seen.insert(path.clone()) {
                continue;
            }
            let (_, bytes) =
                host_site_file(&path).unwrap_or_else(|| panic!("{path} is not served"));
            if !path.ends_with(".js") {
                continue;
            }
            let (folder, _) = path.rsplit_once('/').unwrap();
            let script = std::str::from_utf8(bytes).unwrap();
            for by in ["from \"./", "import \"./", "import(\"./"] {
                let imports = script.split(by).skip(1);
                let imports = imports.filter_map(|rest| rest.split('"').next());
                named.extend(imports.map(|file| format!("{folder}/{file}")));
            }
        }
        assert!(seen.len() > 12, "{seen:?}");
    }

    /// The bar tells each framed view the annex its relay names, its view,
    /// the theme and the locale, and no factory, as the bar is no
    /// factory's; it loads the relay with the element, and hands the
    /// element nothing of the person (#2586, #2587).
    #[test]
    fn the_shell_bar_tells_each_framed_view_its_context_and_gives_it_the_relay() {
        let plugins = [vouched_view("room", 450)];
        let entries = shell_entries("/", Some("jules"), "", [], &none, &[], &plugins);
        let page = pages::room(Some(&pages::Shell::bar(Some("jules"), entries)));
        let element = format!(
            "<tehas-plugin-view class=\"shell-nav-view\" name=\"room\" \
             src=\"http://plant-a-view.tehas/_v/0123456789abcdef/plugin/room/dist/view/room.html\" \
             data-annex=\"plant-a\" view=\"room\" theme=\"{}\" locale=\"{}\" \
             aria-label=\"Room from plant-a\"></tehas-plugin-view>",
            pages::VIEW_THEME,
            pages::VIEW_LOCALE
        );
        assert!(page.contains(&element), "{page}");
        let relay = format!(
            "<script type=\"module\" src=\"{}\"></script>",
            crate::ui::assets::SHELL_RELAY_WIRE_JS
        );
        assert_eq!(page.matches(&relay).count(), 1, "{page}");
        assert!(!page.contains(" part="), "{page}");
        let plain = pages::room(Some(&pages::Shell::bar(Some("jules"), Vec::new())));
        assert!(
            !plain.contains(crate::ui::assets::SHELL_RELAY_WIRE_JS),
            "{plain}"
        );
        // The theme is the one the pages load, by its file's name.
        assert_eq!(
            format!("theme-{}.css", pages::VIEW_THEME),
            site::theme::THEME_NAME
        );
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    /// The log names each other name once, a bounded number of them, and
    /// nothing in one can end or colour its line.
    #[test]
    fn the_log_names_a_name_once_and_few_of_them() {
        let mut said = BTreeSet::new();
        let name = new_name(&mut said, "Chat.example.net:80").unwrap();
        assert_eq!(name, "\"chat.example.net\"");
        assert_eq!(new_name(&mut said, "chat.EXAMPLE.net"), None);
        let odd = format!("chat.\n\u{1b}[31m{}", "x".repeat(4000));
        let odd = new_name(&mut said, &odd).unwrap();
        assert!(
            !odd.chars().any(char::is_control) && odd.len() < 200,
            "{odd}"
        );
        let named: Vec<String> = (0..100)
            .filter_map(|n| new_name(&mut said, &format!("chat.{n}.example.net")))
            .collect();
        let (last, others) = named.split_last().unwrap();
        assert!(last.ends_with(" (the last name said here)"), "{last}");
        assert!(others.iter().all(|n| n.ends_with('"')), "{others:?}");
        assert_eq!(said.len(), OTHER_NAMES);
    }

    #[test]
    fn without_a_url_of_ours_each_suffix_is_ours() {
        for url in ["", "https://build.example.org"] {
            assert!(under(url, "chat.example.net"), "{url:?}");
        }
        assert!(under("http://industry", "chat"));
        assert!(!under("http://industry", "chat.example.net"));
    }
}
