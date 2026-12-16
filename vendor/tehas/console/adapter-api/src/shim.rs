//! The ports' traits over one pass's instance of an adapter (10.2, 10.6: a
//! pass is one instance). Every answer crosses through `cross::from`, so a
//! caller sees the ports' types and outcomes alone. A call that traps is
//! the port's failure: `Unavailable { why: Server, sent: Maybe }`, never a
//! value, and the handle reports it. A list answer of more items than its
//! bound, `first` or window asked is `Unread(Cut)`, and so is one read with
//! a whole window that says more wait, and an answer past what the host
//! copies of one (`ANSWER`). What core answers itself (a token, a person's
//! sign-in) is answered here and never asked of the adapter, and so is
//! what the world leaves to the host: a board the adapter does not serve,
//! its `open` answering `Refused(Unsupported)`, is the ports' `Join` over
//! the adapter's other handles for the same actor and caller, and the
//! links the host gave (`Adapter::new`). A sink (`Blueprints::fetch`,
//! `CodeHost::download` and `archive`) is answered with the request to
//! make: the shim sends it through the store's `http`, the gate of the
//! call in flight, and writes the answer into the caller's writer
//! (`Handle::sink`). A remote crosses as its URL alone: the credential is
//! the host's to fill (10.2), and the URL is held to the hosts the site
//! names before its answer leaves the host: the gate's own origin rule
//! judges it, and a host it will not name answers the refusal outcome with
//! nothing sent. A write given files (`CodeHostWrites::propose`
//! and `upload`) reads each whole from the caller and checks it against
//! its sum before the adapter is entered: a file not given whole is
//! `Refused(Invalid)` there, and the adapter is never asked. The rest go
//! to the store's `blobs` for that call alone, and the adapter reads them
//! there (`Handle::given`).
//! `Adapter` is the pass's `tehas_ports::Site`. A deadline is the host's
//! too (10.2): the view `Site::until` makes carries it, and at or past it
//! every call of its handles answers `Unavailable { why: Timeout, sent:
//! No }` without entering the adapter, so no request leaves. A call that
//! enters before it is bounded by it as well (`bound_pass`, the serve
//! side's clock check, and the epoch of the adapter host, #3339): every
//! entry that lets guest code run arms the store's epoch deadline and
//! closes the blob stream on the same instant, the giving of a handle's
//! files (`Handle::given`) and the release of a handle (`Drop`) among
//! them, and each entry bounds the pass's store to the earlier of the
//! call's deadline, the view's, and the cap of a served call: the bound of
//! the poll that caused it (spec 10.9), since the units pass the poll's
//! remaining seconds in the frame's `until`. A late call answers the
//! timeout with `sent no` when the gate made no request in it and `sent
//! maybe` when it did, so a retry is not risked on a call that already
//! sent something. A request inside a call is bounded as well: the `http`
//! gate of the call in flight answers every request past it `timeout` with
//! `sent no`, as the gate holds each request to the deadline it opened
//! with, and the epoch cuts the component's run there and it answers the
//! same timeout.
//! The host gives the id on record of setup's pin (#3437) to
//! `Adapter::new`: before a write handle's first write the shim asks the
//! project's id of the adapter, one read, and lets the write go only where
//! it is the recorded one; another project writes nothing, the write is
//! `Unread(Inconsistent)` and the handle reports it (`Handle::confirm`).
//! An id not on record pins nothing.
//! The factory's own account is the host's to judge, never the adapter's
//! (`cross::from::account`): each handle opens with the bot id the host
//! gives (`BotId`), its answers read a bot of that id as `Ours` and
//! nothing else, and an answer that names an account `ours` itself is
//! `Unread(Malformed)`. A comment is edited only on a handle of the
//! factory's own actor that knows the bot id, and only where the read
//! side reads the comment's author as that account first; else the edit
//! is `Forbidden`, or the read's own failure, with nothing sent.
//! Each entry of a port method names the method to the store's data, by
//! its name in the route table (`tickets.what_is`), with the call's typed
//! values (`Entry`), so the gate of the call begins that method's call
//! (tehas-app/tehas-factory#4569); an entry of no port method, a handle's making or release, a
//! cite, the reports, names none. An argument of a shape of its own gives
//! the route words the GitHub adapter's fill makes of it (`words`), and
//! one that narrows a read where no word carries the narrowing holds the
//! call: it enters as no port method's, so its every request is refused
//! and nothing is sent.

use std::cell::Cell;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tehas_ports::{
    Access, Account, AccountId, Actor, Applied, At, Attachment, AttachmentId, Blobs, Blocker,
    Blueprint, BlueprintDelta, BlueprintHit, BlueprintNo, BlueprintWrites, Blueprints, Board,
    BoardAsk, Bound, Branch, Caller, Change, ChangeAsk, ChangeDelta, ChangeDigest, ChangeEvent,
    ChangeFilter, ChangeItem, ChangeNo, ChangeReview, ChangeToken, ChangedFile, Checks, Cite,
    Cites, CloseReason, Closed, ClosedTicket, CodeHost, CodeHostWrites, Comment, CommentId,
    CommitId, Compared, Cursor, Depth, Did, Edit, Facts, FileName, Filed, Filter, Got,
    HappenedKind, Identity, InstanceWords, Item, Join, Kind, Links, Login, Mark, MarkHeld,
    MarkSpec, Marker, MarkerEdit, MarkerKey, MarkerKind, MergeHow, MeterRow, NewBlueprint,
    NewChange, NewRelease, NewTicket, OpenWork, Outcome, Part, Passing, PortName, Posted, Priority,
    ProjectId, ProjectName, Proposal, ProposalPart, Proposed, Realm, Refusal, Release, ReleaseId,
    Remote, RepoPath, Report, Reports, Rev, ReviewComment, Revision, Scope, Secret, Sent,
    SignInCode, SignInState, Site, Standing, Status, Step, StepPart, Sum, Tag, TagName, Target,
    TargetEdit, TargetId, Ticket, TicketDelta, TicketDigest, TicketEvent, TicketKey, TicketWrites,
    Tickets, Token, Took, Unprepared, Unread, WebLink, Whole, Window, WithCloser, Within, WorkItem,
};
use url::Url;
use wasmtime::component::{Component, Instance, Linker, ResourceAny, Val};
use wasmtime::{ResourceLimiter, Store};

use crate::bindings;
use crate::bindings::exports::tehas::adapter::site::Guest;
use crate::bindings::tehas::adapter::http::{self as wh, Host as Http};
use crate::bindings::tehas::adapter::outcome as w;
use crate::blobs::Given;
use crate::cross::{from, to};
use crate::http::grant;

mod words;

/// What a call that trapped answers. The adapter may have sent its
/// request before it trapped, so a write is never taken as not sent.
pub const TRAPPED: Outcome = Outcome::Unavailable {
    why: Passing::Server,
    sent: Sent::Maybe,
};

pub use crate::site::NO_LINK;

/// What a method not in the world yet answers, and what a board's `open`
/// answers where the adapter leaves the board to the host's `Join`.
const LATER: Outcome = Outcome::Refused(Refusal::Unsupported);

/// What an answer past its bound, or past `ANSWER`, is.
const CUT: Outcome = Outcome::Unread(Unread::Cut);

/// What a call at or past its view's deadline answers: it never enters
/// the adapter, so nothing was sent.
const TIMEOUT: Outcome = Outcome::Unavailable {
    why: Passing::Timeout,
    sent: Sent::No,
};

/// The same timeout for a call the gate had already made a request in:
/// what left the host is known, that its answer came back is not, so a
/// retry could double what the call was doing (10.10).
const TIMEOUT_MAYBE: Outcome = Outcome::Unavailable {
    why: Passing::Timeout,
    sent: Sent::Maybe,
};

/// `TIMEOUT` where `until` is at or past now, by the host's clock: the
/// component has none (10.2, "time is call input").
fn past(until: Option<At>) -> Got<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    match until {
        Some(until) if until.secs() <= now => Err(TIMEOUT),
        _ => Ok(()),
    }
}

/// The most bytes the host holds of one answer as it reads it, save for
/// a moment's slack: growing the last string may hold its old and its new
/// buffer together (`ANSWER`). Half of a run's memory cap (operator, part
/// 1.4), so even that moment stays under the cap.
const HOST: usize = 64 << 20;

/// The budget of one answer, a third of `HOST`. wasmtime counts each
/// string's bytes, and each list's items at their size in the host, as it
/// lifts an answer, and stops the lift before the copy that would pass it
/// (`Store::set_hostcall_fuel`, a budget of each call): each item is held
/// to the bound strictly. Every string and list counts, though it points
/// at bytes another did, so an answer whose items share one buffer of the
/// adapter's memory is held to this however many times it names the
/// buffer, and so are its items: each counts at least a byte.
///
/// A string counts its bytes in the adapter's own encoding, and the host
/// decodes it to UTF-8: a latin1 byte is at most two bytes, a UTF-16 unit
/// at most three, and the string grows by doubling as it is decoded, so
/// the host holds about three times the count, `HOST`. The one moment the
/// hold passes `HOST` is that growth: the old block of the last string may
/// be held beside its new one, measured at up to 1.22 times `HOST`, still
/// under a run's memory cap. Read whole, an answer is then moved into the
/// ports' types: its strings are moved, and its lists' items, counted once
/// here, are held twice for a moment.
const ANSWER: usize = HOST / 3;

/// The most items an answer read with `window` holds.
fn most(window: Window) -> u32 {
    match window {
        Window::Whole(bound) => bound.get(),
        Window::Last(n) => n.get(),
    }
}

/// A list answer of `len` items holds at most `most`, else it is
/// `Unread(Cut)`, as a list past its bound is (`Bound`). Checked before
/// any item is crossed.
fn at_most(len: usize, most: u32) -> Got<()> {
    if u32::try_from(len).map_or(true, |n| n > most) {
        return Err(CUT);
    }
    Ok(())
}

/// A `Took` answer of `len` items read with `window`, or with none (None
/// takes none): it holds at most the window's, and one read with
/// `Window::Whole` holds every item, so its `more` is false (`Window`).
/// Else it is `Unread(Cut)`.
fn taken(len: usize, more: bool, window: Option<Window>) -> Got<()> {
    at_most(len, window.map_or(0, most))?;
    match window {
        Some(Window::Whole(_)) if more => Err(CUT),
        _ => Ok(()),
    }
}

/// The epoch's stride: the adapter host's ticker advances the engine's
/// epoch this often (10.9: nothing of the adapter's run is unbounded), and
/// a call's deadline is held to it. The engine is made by the host, which
/// ticks it, and the deadline is set here, so the stride is stated once,
/// in this crate, and the host's ticker keeps to it.
pub const TICK: Duration = Duration::from_millis(500);

/// The margin the host keeps at each hop of a call's deadline (10.9).
const MARGIN: i64 = 1;

/// The dispatcher's poll's fixed deadline, in seconds (10.9): the bound of
/// every call a poll causes.
const POLL_BOUND: i64 = 30;

/// The cap of one served call, in seconds: the bound of the poll that
/// caused it (10.9). The units pass the poll's remaining seconds in the
/// frame's `until`, so a call whose caller gave no deadline is still
/// bounded, and one whose caller gave a later one is bounded by this too.
/// The call runs to the earlier of its own time and this, in the component
/// as in the gate. One margin is spent on the way in, so the call has the
/// rest, and a request inside it is left time enough to end before it.
const SERVED_CALL_CAP: i64 = POLL_BOUND - MARGIN;

/// The wall clock, seconds since the epoch: the component keeps none
/// (10.2, "time is call input"), so the deadline is read by the host.
fn secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// The latest time the call now entering may run to: the earlier of the
/// deadline it carries and the cap of a served call, the poll's bound.
fn cap(until: Option<At>) -> At {
    let host = At::new(secs().saturating_add(SERVED_CALL_CAP));
    until.map_or(host, |a| a.min(host))
}

/// The engine strides left till `end`: wasm is cut at the first stride
/// past it, and two are given over the count so a deadline that falls
/// inside one is not read as passed before it is.
fn ticks_of(end: At) -> u64 {
    let left = end.secs().saturating_sub(secs()).max(0) as u64;
    let strides = Duration::from_secs(1).as_millis() as u64 / TICK.as_millis() as u64;
    left * strides + 2
}

/// How a call of the adapter gave no answer.
enum Fault {
    /// It trapped.
    Trapped,
    /// Its answer was past `ANSWER`.
    Past,
}

impl Fault {
    /// The budget is spent past its end either as the host reads the
    /// answer, which is `Past`, or as it reads what the adapter gave one
    /// of its imports, which is the adapter's own fault, a trap. wasmtime
    /// marks a fault raised while the adapter's code runs with its frames
    /// (`WasmBacktrace`, on in an engine unless it is configured off); the
    /// answer is read after that code returned.
    fn of(e: &wasmtime::Error) -> Fault {
        let running = e.downcast_ref::<wasmtime::WasmBacktrace>().is_some();
        match e.downcast_ref::<wasmtime::Trap>() {
            Some(wasmtime::Trap::HostcallFuelExhausted) if !running => Fault::Past,
            _ => Fault::Trapped,
        }
    }

    fn outcome(&self) -> Outcome {
        match self {
            Fault::Trapped => TRAPPED,
            Fault::Past => CUT,
        }
    }
}

/// The answers of a call asked of each of `keys`, read, in the order of
/// `keys`: a key the answer leaves out is `Unread`, one it was not asked
/// of is dropped, and an answer that does not read is dropped too. An
/// answer that names an account `ours` fails every key (`from::batch`).
fn matched<K: Clone + PartialEq, W, R>(
    keys: &[K],
    answered: Vec<W>,
    read: impl FnMut(W) -> Got<(K, Got<R>)>,
) -> Vec<(K, Got<R>)> {
    let read = from::batch(|| {
        let each = answered.into_iter().map(read);
        each.filter_map(Result::ok).collect()
    });
    let mut read: Vec<Option<(K, Got<R>)>> = read.into_iter().map(Some).collect();
    keys.iter()
        .map(|k| {
            read.iter_mut()
                .find(|a| a.as_ref().is_some_and(|(key, _)| key == k))
                .and_then(Option::take)
                .unwrap_or_else(|| (k.clone(), Err(from::MALFORMED)))
        })
        .collect()
}

/// What a sink's answer of `status` is where it brings no file: any
/// status but 200, the other 2xx among them (a 204 has no file, a 206
/// only part of one). The adapter maps a status itself everywhere else;
/// a sink's answer reaches the host alone, so the host reads it, in the
/// ports' words.
fn refused_status(status: u16) -> Outcome {
    match status {
        401 => Outcome::SignedOut,
        403 => Outcome::Forbidden,
        404 | 410 => Outcome::NotFound,
        500..=599 => Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe,
        },
        _ => from::MALFORMED,
    }
}

/// What a sink's request that came back with no answer is: the gate's
/// error, in the ports' words. A refused request broke a rule of the
/// host, as an input that does not keep its rule does; a host's limit on
/// requests is the read cut short.
fn sink_error(e: wh::Error) -> Outcome {
    match e {
        wh::Error::Refused(_) | wh::Error::RefusedAfterSend(_) => {
            Outcome::Refused(Refusal::Invalid)
        }
        wh::Error::Timeout(sent) => Outcome::Unavailable {
            why: Passing::Timeout,
            sent: sent_of(sent),
        },
        wh::Error::Unavailable(sent) => Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: sent_of(sent),
        },
        wh::Error::TooLarge => Outcome::Unread(Unread::TooLarge),
        wh::Error::Cut | wh::Error::Spent => CUT,
    }
}

fn sent_of(sent: w::Sent) -> Sent {
    match sent {
        w::Sent::No => Sent::No,
        w::Sent::Maybe => Sent::Maybe,
    }
}

/// One pass's instance: its store, the world's exports, and the raw
/// instance beside them. The raw one is kept because the host's typed
/// view of the world is written without the naming of the instance (see
/// `bindings` and the build recipe): a call of that export is read off
/// the instance itself, untyped (`Adapter::name_repository`).
struct Pass<T: 'static> {
    store: Store<T>,
    world: bindings::Adapter,
    instance: Instance,
}

// The site's interface as the instance spells its name: the build
// recipe reads it from the world's own package line
// (`api/adapter/adapter.wit`), so the name the raw lookup asks and the
// name `bindings` resolves are the world's one name, from one source.
include!(concat!(env!("OUT_DIR"), "/site_name.rs"));

/// The naming the host calls on the site: what a raw lookup asks
/// there, beside the site's own name (`name_repository`).
const NAMING: &str = "configure-instance";

/// The pass now entering a call of the adapter: its store is bounded to
/// the earlier of the deadline the call carries and the host's bound of
/// one call (10.9), both for the `http` gate the call runs under and for
/// the epoch that cuts the component there. `until` is the handle's or the
/// site's, the one the ports' deadline laws already hold the call to.
fn bound_pass<T: Given>(pass: &mut Pass<T>, until: Option<At>, entry: Option<&Entry>) {
    let end = bound_data(pass.store.data_mut(), until, entry);
    pass.store.set_epoch_deadline(ticks_of(end));
}

/// The store's data told the bound of the call now entering, the end
/// `bound_pass` arms: its gate holds a request to that end and counts
/// what the call sends from nothing. A request the host makes itself (a
/// sink's) is held and counted so too. `entry` names the port method the
/// call is of and its typed values, so the gate begins that method's call;
/// None where the entry is no port method's call.
fn bound_data<T: Given>(data: &mut T, until: Option<At>, entry: Option<&Entry>) -> At {
    let end = cap(until);
    match entry {
        Some(e) if !e.held => {
            data.owner(e.bot);
            data.bounded(end, Some((e.method, &|name: &str| e.value(name))));
        }
        _ => {
            data.owner(None);
            data.bounded(end, None);
        }
    }
    end
}

/// The port method a call of a handle enters, by its name in the route
/// table, the world's resource and the ports' method (`tickets.what_is`),
/// and the call's typed values by the names of its arguments
/// (tehas-app/tehas-factory#4569): a
/// number, a key or an id as its text, a time as RFC 3339 in UTC, a list
/// as each of its values, and none for an absent one. An argument of a
/// shape of its own gives the route words `words` makes of it (`with`);
/// one it makes none of (a window, a depth, a mark, an intent, a rev)
/// gives no value, so a route that needs one is left out of
/// the call and its request is refused, as one off the call's routes is.
/// A held entry names no method: the call begins with no route.
struct Entry {
    method: &'static str,
    values: Vec<(&'static str, Vec<String>)>,
    held: bool,
    /// The factory's own account id, which only the comment edit brings:
    /// the gate holds that call's write to the author GitHub named for
    /// the comment the entry names (`Given::owner`).
    bot: Option<NonZeroU64>,
}

impl Entry {
    fn of(method: &'static str, values: Vec<(&'static str, Vec<String>)>) -> Entry {
        Entry {
            method,
            values,
            held: false,
            bot: None,
        }
    }

    /// The entry of the comment edit, beside the factory's own account
    /// id the handle was opened with.
    fn own(mut self, bot: Option<NonZeroU64>) -> Entry {
        self.bot = bot;
        self
    }

    /// The entry with the route words of an argument of a shape of its
    /// own beside its values; held where the argument gives none (None).
    fn with(mut self, words: Option<words::Words>) -> Entry {
        match words {
            Some(w) => self.values.extend(w),
            None => self.held = true,
        }
        self
    }

    /// The entry with ticket `key`'s number beside its values as `no`,
    /// the word a write route shared with blueprints and changes binds
    /// its issue by. A key of no number gives none, so such a route is
    /// left out of its call.
    fn issue(mut self, key: &TicketKey) -> Entry {
        if let TicketKey::Number(n) = key {
            self.values.push(("no", as_number(n.get())));
        }
        self
    }

    /// The values of the argument `name`; None where the call has none.
    fn value(&self, name: &str) -> Option<Vec<String>> {
        self.values
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
    }
}

/// A number as the route table types it: its decimal.
fn as_number(n: impl Into<u64>) -> Vec<String> {
    vec![n.into().to_string()]
}

/// A text value, whole.
fn as_text(s: &str) -> Vec<String> {
    vec![s.to_string()]
}

/// A ticket's key: its number's decimal, or its key's text.
fn as_key(k: &TicketKey) -> Vec<String> {
    match k {
        TicketKey::Number(n) => as_number(n.get()),
        TicketKey::Key(k) => as_text(k.as_str()),
    }
}

/// A time as the table's `datetime` types it: RFC 3339 in UTC with a `Z`,
/// to the second (the days to a civil date as Howard Hinnant gives them).
fn as_datetime(at: At) -> Vec<String> {
    let secs = at.secs();
    let (days, day) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    vec![format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        day / 3600,
        day % 3600 / 60,
        day % 60
    )]
}

/// One pass's instance of an adapter: its `Site`, which makes the
/// handles of its site, or a view of it with a deadline (`Site::until`).
pub struct Adapter<T: 'static> {
    pass: Arc<Mutex<Pass<T>>>,
    realms: Vec<Realm>,
    until: Option<At>,
    links: Arc<dyn Links>,
    /// The project's id on record, which a write handle compares before
    /// its first write; None where none is on record, which pins nothing.
    pin: Option<ProjectId>,
    /// Where each handle reads the factory's own account id as it opens.
    bot: Arc<dyn BotId>,
}

pub use crate::lend::BotId;

fn lock<T>(pass: &Mutex<Pass<T>>) -> MutexGuard<'_, Pass<T>> {
    pass.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A cite's call of a handle's resource, as the world's bindings make it.
type CiteCall<T, A> = fn(&Guest, &mut Store<T>, ResourceAny, &w::Cite) -> wasmtime::Result<A>;

/// A call of the site's exports, as the world's bindings make it.
type Call<'a, T, W> = Box<
    dyn FnOnce(&Guest, &mut Store<T>, ResourceAny) -> wasmtime::Result<Result<W, w::Outcome>> + 'a,
>;

impl<T: AsMut<dyn ResourceLimiter> + Given + Send + 'static> Adapter<T> {
    /// The adapter of a pass: `component` instantiated in `store` through
    /// `linker`, and the realms it serves, asked once. The store's data
    /// gives the limiter of its memory, which holds the instance from its
    /// start, so what the adapter holds stays within the store's limits;
    /// what the host copies of each answer is held to `ANSWER`. The engine
    /// keeps wasm backtraces on, wasmtime's default, by which a fault of the
    /// adapter's own is told from an answer past `ANSWER` (`Fault::of`).
    /// The host's loader is to vet the component's imports with
    /// `imports::check` before it makes the pass's instance; that loader
    /// joins with the adapter host (#3339). `linker` answers the world's
    /// imports alone: a component that asks for more than the host gives
    /// is refused before any of its code runs. `links` are the caller's
    /// (`Links`, which the caller's store answers), carried with each board
    /// call and read over the desk for that call alone (`Desk::links`):
    /// the `Join` that answers a board the adapter leaves to the host reads
    /// them inside its methods. `pin` is the
    /// project's id on record of setup's record (#3437, `store
    /// project-pin`): the write handles of the site refuse a write whose
    /// project has another id, as `Handle::confirm` tells. None, where none
    /// is on record, pins nothing: every write goes as it did before the
    /// pin. `bot` gives the factory's own account id each handle is opened
    /// with (`BotId`).
    pub fn new(
        mut store: Store<T>,
        component: &Component,
        linker: &Linker<T>,
        links: Arc<dyn Links>,
        pin: Option<ProjectId>,
        bot: Arc<dyn BotId>,
    ) -> wasmtime::Result<Adapter<T>> {
        store.limiter(|data| data.as_mut());
        store.set_hostcall_fuel(ANSWER);
        // The instance's own making runs adapter code too: it is bounded
        // by the host's bound of one call, the deadline no caller gave.
        let end = cap(None);
        store.data_mut().bounded(end, None);
        store.set_epoch_deadline(ticks_of(end));
        // The instance is made through the linker and read into the
        // world's typed shape by hand, so the raw instance stays at hand
        // beside its typed exports: an export the host's own view of the
        // world does not name is called off it, untyped, below.
        let pre = linker.instantiate_pre(component)?;
        let instance = pre.instantiate(&mut store)?;
        let world = bindings::Adapter::new(&mut store, &instance)?;
        let realms = world
            .tehas_adapter_site()
            .call_realms(&mut store)?
            .into_iter()
            .map(from::realm)
            .collect();
        Ok(Adapter {
            pass: Arc::new(Mutex::new(Pass {
                store,
                world,
                instance,
            })),
            realms,
            until: None,
            links,
            pin,
            bot,
        })
    }

    /// Names the one repository this copy serves to the site, once,
    /// before the instance's first handle opens: the site's
    /// `configure-instance`, called with the owner and the name the
    /// instance's setting gives, as the world holds them in its
    /// `instance-words`. The call is raw and untyped on purpose: the
    /// host's own view of the world is written without the export so
    /// that a component built before the naming still instantiates
    /// (`bindings`, the build recipe), and whether a copy has the
    /// export is told here, off the instance itself. Where it has none,
    /// the answer is false and the copy is named nothing: every web
    /// word of its site answers unwired, as the world tells, and the
    /// instance serves as it did, which is no fault of its own. A call
    /// that traps past the bound of one call (`bound_pass`) is the same
    /// clean non-naming: what the site did not hear, it does not hold.
    /// The host names each instance once, before any of its calls,
    /// through `Site::configure_instance`.
    fn name_repository(&self, owner: &str, name: &str) -> bool {
        let mut pass = lock(&self.pass);
        bound_pass(&mut pass, self.until, None);
        let Pass {
            store, instance, ..
        } = &mut *pass;
        let Some(site) = instance.get_export_index(&mut *store, None, SITE) else {
            return false;
        };
        let Some(word) = instance.get_export_index(&mut *store, Some(&site), NAMING) else {
            return false;
        };
        let Some(func) = instance.get_func(&mut *store, word) else {
            return false;
        };
        // The call is at the component's own level, where the world's
        // record crosses as one argument of its two strings; the lift
        // lays it in the guest's memory as the canonical ABI asks.
        let words = [Val::Record(vec![
            ("owner".to_string(), Val::String(owner.to_string())),
            ("name".to_string(), Val::String(name.to_string())),
        ])];
        func.call(&mut *store, &words, &mut []).is_ok()
    }

    /// A call of the site's own exports, or None where it gave no answer:
    /// a trap, or an answer past `ANSWER`. No handle holds it, so neither
    /// is counted.
    fn site_call<A>(
        &self,
        call: impl FnOnce(&Guest, &mut Store<T>) -> wasmtime::Result<A>,
    ) -> Option<A> {
        let mut pass = lock(&self.pass);
        bound_pass(&mut pass, self.until, None);
        let Pass { store, world, .. } = &mut *pass;
        call(world.tehas_adapter_site(), store).ok()
    }

    /// A handle of `port`, made by the resource's `open`.
    fn open(
        &self,
        port: PortName,
        by: &Actor,
        caller: Caller,
        open: impl FnOnce(
            &Guest,
            &mut Store<T>,
            &w::Actor,
            &String,
        ) -> wasmtime::Result<Result<ResourceAny, w::Outcome>>,
    ) -> Got<Handle<T>> {
        // The lock is let go before the fault is read: `failed_at` takes
        // it again to ask the store what the call made.
        let opened = {
            let mut pass = lock(&self.pass);
            bound_pass(&mut pass, self.until, None);
            let Pass { store, world, .. } = &mut *pass;
            open(
                world.tehas_adapter_site(),
                &mut *store,
                &to::actor(by),
                &caller.as_str().to_string(),
            )
        };
        match opened {
            Ok(Ok(handle)) => Ok(Handle {
                pass: Arc::clone(&self.pass),
                port,
                handle,
                until: self.until,
                trapped: Cell::new(0),
                past: Cell::new(0),
                arm: bound_pass::<T>,
                pin: None,
                confirmed: Cell::new(false),
                refused: Cell::new(0),
                bot: self.bot.bot_id(),
                ours: matches!(by, Actor::Ours(_)),
            }),
            Ok(Err(o)) => Err(from::outcome(o)),
            Err(fault) => Err(self.failed_at(&Fault::of(&fault))),
        }
    }

    /// The write resource of `port`, as `open` makes it, held to the id on
    /// record: where one is, the handle also holds a code host handle of
    /// the same actor and caller, the one it asks the project's id through
    /// before its first write (`Handle::confirm`). A handle of a site with
    /// nothing on record asks nothing, as an unpinned site does.
    fn write_open(
        &self,
        port: PortName,
        by: &Actor,
        caller: Caller,
        open: impl FnOnce(
            &Guest,
            &mut Store<T>,
            &w::Actor,
            &String,
        ) -> wasmtime::Result<Result<ResourceAny, w::Outcome>>,
    ) -> Got<Handle<T>> {
        let mut h = self.open(port, by, caller, open)?;
        if let Some(id) = self.pin.clone() {
            let ask = self.open(PortName::CodeHost, by, caller, |g, s, by, caller| {
                g.code_host().call_open(s, by, caller)
            })?;
            h.pin = Some(Box::new(Pin { id, ask }));
        }
        Ok(h)
    }

    /// What a site entry that gave no answer at or past the view's time
    /// is: the ports' timeout, with nothing sent where the gate made no
    /// request in this call and with the request maybe sent where it did,
    /// as every handle call reads its fault (`Handle::failed_at`). Before
    /// its time it is the adapter's own fault. The opened handle carries no
    /// counts yet, so the fault is not counted here.
    fn failed_at(&self, fault: &Fault) -> Outcome {
        let (end, asked) = {
            let pass = lock(&self.pass);
            (
                pass.store.data().ends_by().or(self.until),
                pass.store.data().made_request(),
            )
        };
        if past(end).is_err() {
            return if asked { TIMEOUT_MAYBE } else { TIMEOUT };
        }
        fault.outcome()
    }
}

/// The store's data answers the adapter's `http` import, the gate of the
/// call in flight, and the shim sends a sink's request through it too; it
/// holds the files a write call is given, which the adapter's `blobs`
/// import reads.
impl<T: AsMut<dyn ResourceLimiter> + Http + Given + Send + 'static> Site for Adapter<T> {
    /// The naming of the instance, spoken once by the host before the
    /// instance's first call. It goes raw, not through the bindings:
    /// the host's own view of the world is written without the export
    /// so that a copy built before the naming still instantiates
    /// (`name_repository`, the build recipe); a copy that has no export
    /// to hear it hears nothing and serves as it did.
    fn configure_instance(&self, words: &InstanceWords) {
        self.name_repository(&words.owner, &words.name);
    }

    /// Asked once, when the pass's instance was made.
    fn realms(&self) -> &[Realm] {
        &self.realms
    }

    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        let h = self.open(PortName::Tickets, by, caller, |g, s, by, caller| {
            g.tickets().call_open(s, by, caller)
        })?;
        Ok(Box::new(TicketsHandle(h)))
    }

    /// The write resource, beside the read handle this site opens for the
    /// same actor and caller: the write resource holds its own methods
    /// alone, so the reads ride the handle opened with it (10.2, Q-12).
    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        let reads = self.open(PortName::Tickets, by, caller, |g, s, by, caller| {
            g.tickets().call_open(s, by, caller)
        })?;
        let writes = self.write_open(PortName::Tickets, by, caller, |g, s, by, caller| {
            g.ticket_writes().call_open(s, by, caller)
        })?;
        Ok(Box::new(TicketWritesHandle {
            writes,
            reads: TicketsHandle(reads),
        }))
    }

    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        let h = self.open(PortName::Blueprints, by, caller, |g, s, by, caller| {
            g.blueprints().call_open(s, by, caller)
        })?;
        Ok(Box::new(BlueprintsHandle(h)))
    }

    /// The write resource, beside the read handle this site opens for the
    /// same actor and caller, as `ticket_writes` pairs them (10.2, Q-12).
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        let reads = self.open(PortName::Blueprints, by, caller, |g, s, by, caller| {
            g.blueprints().call_open(s, by, caller)
        })?;
        let writes = self.write_open(PortName::Blueprints, by, caller, |g, s, by, caller| {
            g.blueprint_writes().call_open(s, by, caller)
        })?;
        Ok(Box::new(BlueprintWritesHandle {
            writes,
            reads: BlueprintsHandle(reads),
        }))
    }

    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        let h = self.open(PortName::CodeHost, by, caller, |g, s, by, caller| {
            g.code_host().call_open(s, by, caller)
        })?;
        Ok(Box::new(CodeHostHandle(h, self.pin.clone())))
    }

    /// The write resource, beside the read handle this site opens for the
    /// same actor and caller, as `ticket_writes` pairs them (10.2, Q-12).
    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        let reads = self.open(PortName::CodeHost, by, caller, |g, s, by, caller| {
            g.code_host().call_open(s, by, caller)
        })?;
        let writes = self.write_open(PortName::CodeHost, by, caller, |g, s, by, caller| {
            g.code_host_writes().call_open(s, by, caller)
        })?;
        Ok(Box::new(CodeHostWritesHandle {
            writes,
            reads: CodeHostHandle(reads, None),
        }))
    }

    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        let h = self.open(PortName::Identity, by, caller, |g, s, by, caller| {
            g.identity().call_open(s, by, caller)
        })?;
        Ok(Box::new(IdentityHandle(h)))
    }

    /// The adapter's board. Where its `open` answers
    /// `Refused(Unsupported)`, the adapter leaves the board to the host
    /// (10.2): the ports' `Join` over the tickets, blueprints and code host
    /// handles this site opens for the same actor and caller, with the
    /// host's links. Any other answer of `open` is passed on.
    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        let opened = self.open(PortName::Board, by, caller, |g, s, by, caller| {
            g.board().call_open(s, by, caller)
        });
        match opened {
            Ok(h) => Ok(Box::new(BoardHandle(h))),
            Err(o) if o == LATER => Ok(Box::new(Join {
                tickets: self.tickets(by, caller)?,
                blueprints: self.blueprints(by, caller)?,
                code_host: self.code_host(by, caller)?,
                links: Arc::clone(&self.links),
            })),
            Err(o) => Err(o),
        }
    }

    /// The adapter's meter, each row read back; none where the call gave
    /// no answer. A view shares its site's meter.
    fn meter(&self) -> Vec<MeterRow> {
        self.site_call(|g, s| g.call_meter(s))
            .map(|rows| rows.into_iter().map(from::meter_row).collect())
            .unwrap_or_default()
    }

    /// `Mark::Unknown`, and a call that gave no answer, name `""`: the
    /// former is never asked.
    fn mark_name(&self, mark: &Mark) -> String {
        if matches!(mark, Mark::Unknown) {
            return String::new();
        }
        let mark = to::mark(mark);
        self.site_call(|g, s| g.call_mark_name(s, &mark))
            .unwrap_or_default()
    }

    /// A marker that is not `Marker::writable`, and a call that gave no
    /// answer, name `""`: the former is never asked.
    fn marker_text(&self, marker: &Marker) -> String {
        if !marker.writable() {
            return String::new();
        }
        let marker = to::marker(marker);
        self.site_call(|g, s| g.call_marker_text(s, &marker))
            .unwrap_or_default()
    }

    /// The same pass, its meter and its realms, whose handles stop at
    /// `until`: answered here, never asked of the adapter. A view of a
    /// view keeps the earlier deadline; a handle made before keeps its own.
    fn until(&self, until: At) -> Arc<dyn Site> {
        let until = match self.until {
            Some(earlier) if earlier <= until => earlier,
            _ => until,
        };
        Arc::new(Adapter {
            pass: Arc::clone(&self.pass),
            realms: self.realms.clone(),
            until: Some(until),
            links: Arc::clone(&self.links),
            pin: self.pin.clone(),
            bot: Arc::clone(&self.bot),
        })
    }
}

/// A handle of the adapter's: its port, its resource in the pass's
/// instance, the deadline of the view that made it, and the calls of it
/// that trapped, and that answered past `ANSWER`, since the last take. The counters are `Cell`s so that the
/// methods of `Cites` (`&self`) count a fault as a `&mut self` method does.
struct Handle<T: 'static> {
    pass: Arc<Mutex<Pass<T>>>,
    port: PortName,
    handle: ResourceAny,
    until: Option<At>,
    trapped: Cell<u32>,
    past: Cell<u32>,
    /// `bound_pass` of the store's data, kept where the handle is made:
    /// `Drop` may not name the store's `Given`, and the release is armed
    /// as every other entry is.
    arm: fn(&mut Pass<T>, Option<At>, Option<&Entry>),
    /// The id on record and the handle to ask the project's id through,
    /// on a write handle of a site pinned to the id (`Adapter::write_open`,
    /// #3437). None on a read handle, on a handle of an identity that
    /// writes nothing, and on any handle of a site with nothing on record.
    pin: Option<Box<Pin<T>>>,
    /// A write found the project's id to be the recorded one, so the
    /// handle's later writes ask no more.
    confirmed: Cell<bool>,
    /// Writes refused because the project's id was not the recorded one,
    /// for the reports.
    refused: Cell<u32>,
    /// The factory's own account id as the handle was opened with it: its
    /// answers read a bot of this id as `Ours`.
    bot: Option<NonZeroU64>,
    /// The handle was opened by the factory's own actor.
    ours: bool,
}

/// What a pinned write handle compares: the project's id the instance has
/// on record, and the code host handle it asks that project's id through.
struct Pin<T: 'static> {
    id: ProjectId,
    ask: Handle<T>,
}

impl<T> Drop for Handle<T> {
    fn drop(&mut self) {
        let mut pass = lock(&self.pass);
        // The release runs the adapter's destructor: an entry like any
        // other, so its store and its epoch are armed to the same bound
        // as the calls of its own view.
        (self.arm)(&mut pass, self.until, None);
        // A trapped instance cannot drop it; the pass ends with the
        // instance either way.
        let _ = self.handle.resource_drop(&mut pass.store);
    }
}

impl<T: Given + Send + 'static> Handle<T> {
    /// A call of the handle's resource. Its answer is read by `read`; a
    /// trap is counted. At or past the handle's deadline it is not made,
    /// and a pinned handle whose id is not confirmed asks before the call
    /// is made (`confirm`).
    fn ask<W, R>(
        &mut self,
        entry: &Entry,
        call: Call<'_, T, W>,
        read: impl FnOnce(W) -> Got<R>,
    ) -> Got<R> {
        past(self.until)?;
        self.confirm()?;
        match self.raw(Some(entry), call) {
            Ok(Ok(value)) => {
                let _bot = from::bot(self.bot);
                read(value)
            }
            Ok(Err(o)) => Err(from::outcome(o)),
            Err(fault) => Err(self.failed_at(&fault)),
        }
    }

    /// The pin's law before a write, as the fake keeps it
    /// (`fake::Handle::confirm_pin`, `laws::pin`): the first write of a
    /// pinned handle asks the project's id, one read of the code host, and
    /// goes on only where it is the recorded one; where it is not, the
    /// write is `Unread(Inconsistent)`, nothing is sent, and the next
    /// write asks again. A failed question is its own outcome. Once
    /// confirmed, a handle's later writes ask no more; an unpinned handle
    /// asks nothing. The question is a read, never a write: the law counts
    /// no write sent while the project differs.
    fn confirm(&mut self) -> Got<()> {
        let Some(pin) = &mut self.pin else {
            return Ok(());
        };
        if self.confirmed.get() {
            return Ok(());
        }
        let facts = pin.ask.ask(
            &Entry::of("code-host.facts", Vec::new()),
            Box::new(|g, s, h| g.code_host().call_facts(s, h)),
            from::facts,
        );
        let id = pin.id.clone();
        self.held(&id, facts)
    }

    /// What the project's facts asked for the pin tell of `id`: a failed
    /// question is its own outcome, another id is refused and counted for
    /// the reports, and the recorded one confirms the handle.
    fn held(&self, id: &ProjectId, facts: Got<Facts>) -> Got<()> {
        if let Err(refused) = crate::pin_holds(id, &facts?) {
            self.refused.set(self.refused.get().saturating_add(1));
            return Err(refused);
        }
        self.confirmed.set(true);
        Ok(())
    }

    /// What a call that gave no answer at or past its deadline is: the
    /// ports' timeout, with nothing sent where the gate made no request
    /// in this call and with the request maybe sent where it did. The
    /// call entered before its time and the epoch cut it there; a request
    /// made before the cut left the host, and a retry of the call could
    /// make it twice, so the answer says so. Before its time it is the
    /// adapter's own fault, counted as a trap or as an answer past
    /// `ANSWER`.
    fn failed_at(&self, fault: &Fault) -> Outcome {
        let (end, asked) = {
            let pass = lock(&self.pass);
            (
                pass.store.data().ends_by().or(self.until),
                pass.store.data().made_request(),
            )
        };
        if past(end).is_err() {
            return if asked { TIMEOUT_MAYBE } else { TIMEOUT };
        }
        self.failed(fault)
    }

    /// The hosts the store names, which a remote must name.
    fn remote_hosts(&self) -> Vec<String> {
        let pass = lock(&self.pass);
        pass.store.data().remote_hosts()
    }

    /// What a call that gave no answer answers; a trap, and an answer
    /// past `ANSWER`, is counted.
    fn failed(&self, fault: &Fault) -> Outcome {
        let count = match fault {
            Fault::Trapped => &self.trapped,
            Fault::Past => &self.past,
        };
        count.set(count.get().saturating_add(1));
        fault.outcome()
    }

    /// A call of the handle's resource, as it answered, or how it gave
    /// none. It counts nothing itself: its callers read a fault through
    /// `failed_at`. An answer past `ANSWER` leaves the instance as a trap
    /// does: wasmtime enters it no more, and later calls trap.
    fn raw<W>(
        &self,
        entry: Option<&Entry>,
        call: Call<'_, T, W>,
    ) -> Result<Result<W, w::Outcome>, Fault> {
        let mut pass = lock(&self.pass);
        bound_pass(&mut pass, self.until, entry);
        let Pass { store, world, .. } = &mut *pass;
        call(world.tehas_adapter_site(), store, self.handle).map_err(|e| Fault::of(&e))
    }

    /// A call that answers a value of each key it was asked of. Each key
    /// asked has its answer: a key the adapter leaves out is `Unread`, one
    /// it was not asked of is dropped, and a trap fails each key. At or
    /// past the handle's deadline it is not made, and each key times out.
    fn each<K: Clone + PartialEq, W, R>(
        &mut self,
        entry: &Entry,
        keys: &[K],
        call: Call<'_, T, Vec<W>>,
        read: impl FnMut(W) -> Got<(K, Got<R>)>,
    ) -> Vec<(K, Got<R>)> {
        if let Err(o) = past(self.until) {
            return keys.iter().map(|k| (k.clone(), Err(o.clone()))).collect();
        }
        let answered = match self.raw(Some(entry), call) {
            Ok(Ok(answered)) => answered,
            Ok(Err(o)) => {
                let o = from::outcome(o);
                return keys.iter().map(|k| (k.clone(), Err(o.clone()))).collect();
            }
            Err(fault) => {
                let o = self.failed_at(&fault);
                return keys.iter().map(|k| (k.clone(), Err(o.clone()))).collect();
            }
        };
        let _bot = from::bot(self.bot);
        matched(keys, answered, read)
    }

    /// The reports of the resource, with this handle's own of its traps,
    /// of its answers past `ANSWER`, and of its writes refused by the pin.
    fn reports(&mut self, take: Call<'_, T, Vec<w::Report>>) -> Vec<Report> {
        let mut reports: Vec<Report> = match self.raw(None, take) {
            Ok(Ok(r)) => r.into_iter().map(from::report).collect(),
            _ => Vec::new(),
        };
        for (fault, calls) in [
            (Fault::Trapped, self.trapped.take()),
            (Fault::Past, self.past.take()),
        ] {
            if calls > 0 {
                let mut own = Report::new(self.port, fault.outcome());
                own.calls = calls;
                reports.push(own);
            }
        }
        let refused = self.refused.take();
        if refused > 0 {
            let mut own = Report::new(self.port, crate::PIN_REFUSED);
            own.calls = refused;
            reports.push(own);
        }
        reports
    }

    /// `Cites::cite`: a cite the world does not hold, or a call that gave
    /// no answer, names nothing; how it gave none is read through
    /// `failed_at`, as a counted read reads it: a cut past the deadline
    /// is no fault of the adapter's, a trap or an answer past `ANSWER`
    /// before it is counted.
    fn cite(&self, what: &Cite, call: CiteCall<T, String>) -> String {
        let Some(what) = to::cite(what) else {
            return String::new();
        };
        match self.raw(None, Box::new(move |g, s, h| call(g, s, h, &what).map(Ok))) {
            Ok(Ok(text)) => text,
            Ok(Err(_)) => String::new(),
            Err(fault) => {
                self.failed_at(&fault);
                String::new()
            }
        }
    }

    /// `Cites::link`: None where the call gave no answer or its link does
    /// not read; how it gave none is read through `failed_at`, as `cite`
    /// reads it.
    fn link(&self, what: &Cite, call: CiteCall<T, Option<String>>) -> Option<WebLink> {
        let what = to::cite(what)?;
        let link = match self.raw(None, Box::new(move |g, s, h| call(g, s, h, &what).map(Ok))) {
            Ok(Ok(link)) => link?,
            Ok(Err(_)) => return None,
            Err(fault) => {
                self.failed_at(&fault);
                return None;
            }
        };
        from::web_link(link).ok()
    }
}

impl<T: Http + Given + Send + 'static> Handle<T> {
    /// A sink's request, sent through the store's `http`, the gate of the
    /// call in flight, on its routes, caps and deadline, and its answer
    /// written into `into` (10.2: the component never holds the bytes).
    /// Only a 200 answer is the whole file; any other status is read by
    /// `refused_status` and writes nothing. A body past `limit` is
    /// `Unread(TooLarge)` and writes nothing, as is one the gate cut at its
    /// cap; a writer that will not take the bytes is `Unread(Malformed)`,
    /// as the ports' fake answers. At or past the handle's deadline it is
    /// not sent. The store's data is told the handle's bound first, as at
    /// every entry, so the request is held to it and counted on its own.
    fn sink(
        &self,
        entry: &Entry,
        req: wh::Outbound,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> Did {
        past(self.until)?;
        let answer = {
            let mut pass = lock(&self.pass);
            let data = pass.store.data_mut();
            bound_data(data, self.until, Some(entry));
            data.request(req)
        };
        let answer = answer.map_err(sink_error)?;
        if answer.status != 200 {
            return Err(refused_status(answer.status));
        }
        if u64::try_from(answer.body.len()).map_or(true, |n| n > limit) {
            return Err(Outcome::Unread(Unread::TooLarge));
        }
        into.write_all(&answer.body)
            .map_err(|_| Outcome::Unread(Unread::Malformed))
    }
}

impl<T: Given + Send + 'static> Handle<T> {
    /// A write call given files: each of `sums`, read whole from `files`
    /// and checked against its sum, is the store's for this call alone, and
    /// the adapter reads it through `blobs` (10.2). One not given whole is
    /// `Refused(Invalid)` here, and the adapter is not asked. The files are
    /// taken back when the call answers, or traps. An entry that lets
    /// guest code run like any other, so it arms the pass to the call's
    /// bound before the adapter is entered: the giving itself runs the
    /// store's `files` and the call reads the bytes through the adapter's
    /// `blobs`, and both are under the bound. It counts nothing
    /// itself, as `raw` counts nothing.
    fn given<W>(
        &self,
        entry: &Entry,
        sums: &[&Sum],
        files: &dyn Blobs,
        call: Call<'_, T, W>,
    ) -> Got<Result<Result<W, w::Outcome>, Fault>> {
        let mut pass = lock(&self.pass);
        bound_pass(&mut pass, self.until, Some(entry));
        let Pass { store, world, .. } = &mut *pass;
        store.data_mut().files().give(sums, files)?;
        let answer = call(world.tehas_adapter_site(), &mut *store, self.handle);
        store.data_mut().files().end();
        Ok(answer.map_err(|e| Fault::of(&e)))
    }
}

/// An identity handle over the adapter's `identity` resource.
struct IdentityHandle<T: 'static>(Handle<T>);

impl<T: Given + Send + 'static> Reports for IdentityHandle<T> {
    fn take_reports(&mut self) -> Vec<Report> {
        self.0.reports(Box::new(|g, s, h| {
            g.identity().call_take_reports(s, h).map(Ok)
        }))
    }
}

impl<T: Given + Send + 'static> Identity for IdentityHandle<T> {
    fn me(&mut self) -> Got<Account> {
        let entry = Entry::of("identity.me", vec![]);
        self.0.ask(
            &entry,
            Box::new(|g, s, h| g.identity().call_me(s, h)),
            from::account,
        )
    }

    fn standing(&mut self, who: &AccountId) -> Got<Standing> {
        let entry = Entry::of("identity.standing", vec![("who", as_text(who.as_str()))]);
        let who = who.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.identity().call_standing(s, h, &who)),
            |x| Ok(from::standing(x)),
        )
    }

    fn account(&mut self, who: &AccountId) -> Got<Account> {
        let entry = Entry::of("identity.account", vec![("who", as_text(who.as_str()))]);
        let who = who.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.identity().call_account(s, h, &who)),
            from::account,
        )
    }

    fn account_by_login(&mut self, login: &Login) -> Got<Account> {
        let entry = Entry::of(
            "identity.account_by_login",
            vec![("login", as_text(login.as_str()))],
        );
        let login = login.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.identity().call_account_by_login(s, h, &login)),
            from::account,
        )
    }

    fn is_organisation(&mut self, name: &Login) -> Got<bool> {
        let entry = Entry::of(
            "identity.is_organisation",
            vec![("name", as_text(name.as_str()))],
        );
        let name = name.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.identity().call_is_organisation(s, h, &name)),
            Ok,
        )
    }

    fn assignable(&mut self, who: &AccountId) -> Got<bool> {
        let entry = Entry::of("identity.assignable", vec![("who", as_text(who.as_str()))]);
        let who = who.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.identity().call_assignable(s, h, &who)),
            Ok,
        )
    }

    /// Core mints the factory's tokens (10.2). Past the deadline, a token
    /// is not answered either.
    fn token(&mut self, _scope: Scope) -> Got<Token> {
        past(self.0.until)?;
        Err(Outcome::Refused(Refusal::Unsupported))
    }

    /// Core mints the factory's tokens (10.2). Past the deadline, a token
    /// is not answered either.
    fn token_over(&mut self, _scope: Scope, _projects: &[ProjectName]) -> Got<Token> {
        past(self.0.until)?;
        Err(Outcome::Refused(Refusal::Unsupported))
    }

    fn sign_in_link(&self, state: &SignInState) -> Got<WebLink> {
        let entry = Entry::of(
            "identity.sign_in_link",
            vec![("state", as_text(state.as_str()))],
        );
        let state = state.as_str().to_string();
        // `&self`: the trap is not counted, as the trait gives no handle
        // to count it on.
        match self.0.raw(
            Some(&entry),
            Box::new(move |g, s, h| g.identity().call_sign_in_link(s, h, &state)),
        ) {
            Ok(Ok(text)) => from::web_link(text),
            Ok(Err(o)) => Err(from::outcome(o)),
            Err(fault) => Err(self.0.failed_at(&fault)),
        }
    }

    /// Core keeps a person's sign-in (10.2, 10.10).
    fn signed_in(&mut self, _code: &SignInCode) -> Got<(Account, Secret)> {
        past(self.0.until)?;
        Err(Outcome::Refused(Refusal::Unsupported))
    }
}

/// A tickets read handle over the adapter's `tickets` resource.
struct TicketsHandle<T: 'static>(Handle<T>);

fn keys(keys: &[TicketKey]) -> Vec<w::TicketKey> {
    keys.iter().map(to::ticket_key).collect()
}

impl<T: Given + Send + 'static> Reports for TicketsHandle<T> {
    fn take_reports(&mut self) -> Vec<Report> {
        self.0.reports(Box::new(|g, s, h| {
            g.tickets().call_take_reports(s, h).map(Ok)
        }))
    }
}

impl<T: Given + Send + 'static> Cites for TicketsHandle<T> {
    fn cite(&self, what: &Cite) -> String {
        self.0
            .cite(what, |g, s, h, what| g.tickets().call_cite(s, h, what))
    }

    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.0
            .link(what, |g, s, h, what| g.tickets().call_link(s, h, what))
    }
}

impl<T: Given + Send + 'static> Tickets for TicketsHandle<T> {
    fn ticket(&mut self, key: &TicketKey, depth: Depth, history: Option<Window>) -> Got<Ticket> {
        let entry = Entry::of("tickets.ticket", vec![("key", as_key(key))]);
        let key = to::ticket_key(key);
        // Without a window, `Depth::Cut`, the history holds none.
        let asked = history.or(depth.history());
        let depth = to::depth(&depth);
        let history = history.as_ref().map(to::window);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_ticket(s, h, &key, depth, history)),
            |t| {
                taken(t.history.items.len(), t.history.more, asked)?;
                from::ticket(t)
            },
        )
    }

    fn what_is(&mut self, number: NonZeroU64) -> Got<Item> {
        let entry = Entry::of("tickets.what_is", vec![("number", as_number(number.get()))]);
        let number = number.get().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_what_is(s, h, &number)),
            from::item,
        )
    }

    fn what_are(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Item>)> {
        let entry = Entry::of(
            "tickets.what_are",
            vec![(
                "numbers",
                numbers.iter().map(|n| n.get().to_string()).collect(),
            )],
        );
        let asked: Vec<String> = numbers.iter().map(|n| n.get().to_string()).collect();
        self.0.each(
            &entry,
            numbers,
            Box::new(move |g, s, h| g.tickets().call_what_are(s, h, &asked).map(Ok)),
            |(n, item)| {
                Ok((
                    from::nonzero(&n)?,
                    item.map_err(from::outcome).and_then(from::item),
                ))
            },
        )
    }

    fn list(&mut self, filter: &Filter, bound: Bound) -> Got<Whole<TicketDigest>> {
        let entry = Entry::of("tickets.list", vec![("bound", as_number(bound.get()))])
            .with(words::filter(filter));
        let filter = to::filter(filter);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_list(s, h, &filter, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::ticket_digest)
            },
        )
    }

    fn recent(&mut self, filter: &Filter, first: NonZeroU32) -> Got<Took<TicketDigest>> {
        let entry = Entry::of("tickets.recent", vec![("first", as_number(first.get()))])
            .with(words::filter(filter));
        let filter = to::filter(filter);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_recent(s, h, &filter, first.get())),
            |t| {
                at_most(t.items.len(), first.get())?;
                from::took_ticket_digest(t)
            },
        )
    }

    fn recently_closed(&mut self, first: NonZeroU32) -> Got<Took<ClosedTicket>> {
        let entry = Entry::of(
            "tickets.recently_closed",
            vec![("first", as_number(first.get()))],
        );
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_recently_closed(s, h, first.get())),
            |t| {
                at_most(t.items.len(), first.get())?;
                from::took_closed_ticket(t)
            },
        )
    }

    fn count(&mut self, filter: &Filter) -> Got<u64> {
        let entry = Entry::of("tickets.count", vec![]).with(words::filter(filter));
        let filter = to::filter(filter);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_count(s, h, &filter)),
            |n| from::decimal(&n),
        )
    }

    fn several(&mut self, keys_: &[TicketKey]) -> Vec<(TicketKey, Got<TicketDigest>)> {
        let entry = Entry::of(
            "tickets.several",
            vec![("keys", keys_.iter().flat_map(as_key).collect())],
        );
        let asked = keys(keys_);
        self.0.each(
            &entry,
            keys_,
            Box::new(move |g, s, h| g.tickets().call_several(s, h, &asked).map(Ok)),
            |(k, d)| {
                Ok((
                    from::ticket_key(k)?,
                    d.map_err(from::outcome).and_then(from::ticket_digest),
                ))
            },
        )
    }

    fn several_with_closers(&mut self, keys_: &[TicketKey]) -> Vec<(TicketKey, Got<WithCloser>)> {
        let entry = Entry::of(
            "tickets.several_with_closers",
            vec![("keys", keys_.iter().flat_map(as_key).collect())],
        );
        let asked = keys(keys_);
        self.0.each(
            &entry,
            keys_,
            Box::new(move |g, s, h| g.tickets().call_several_with_closers(s, h, &asked).map(Ok)),
            |(k, d)| {
                Ok((
                    from::ticket_key(k)?,
                    d.map_err(from::outcome).and_then(from::with_closer),
                ))
            },
        )
    }

    fn history(
        &mut self,
        key: &TicketKey,
        window: Window,
        only: Option<&[HappenedKind]>,
    ) -> Got<Took<TicketEvent>> {
        let entry = Entry::of(
            "tickets.history",
            vec![("key", as_key(key)), ("number", as_key(key))],
        )
        .with(Some(words::history_types(only)));
        let key = to::ticket_key(key);
        let asked = Some(window);
        let window = to::window(&window);
        let only: Option<Vec<w::HappenedKind>> =
            only.map(|k| k.iter().map(to::happened_kind).collect());
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.tickets()
                    .call_history(s, h, &key, window, only.as_deref())
            }),
            |t| {
                taken(t.items.len(), t.more, asked)?;
                from::took_ticket_event(t)
            },
        )
    }

    fn notes(&mut self, key: &TicketKey, window: Window) -> Got<Took<Comment>> {
        let entry = Entry::of("tickets.notes", vec![("key", as_key(key))]);
        let key = to::ticket_key(key);
        let asked = Some(window);
        let window = to::window(&window);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_notes(s, h, &key, window)),
            |t| {
                taken(t.items.len(), t.more, asked)?;
                from::took_comment(t)
            },
        )
    }

    fn note_edits(&mut self, id: &CommentId, bound: Bound) -> Got<Whole<Edit>> {
        let entry = Entry::of(
            "tickets.note_edits",
            vec![
                ("id", as_text(id.as_str())),
                ("bound", as_number(bound.get())),
            ],
        );
        let id = id.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_note_edits(s, h, &id, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::edit)
            },
        )
    }

    fn blockers(&mut self, key: &TicketKey) -> Got<Whole<Blocker>> {
        let entry = Entry::of("tickets.blockers", vec![("key", as_key(key))]);
        let key = to::ticket_key(key);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_blockers(s, h, &key)),
            |l| from::whole(l, from::blocker),
        )
    }

    fn parts(&mut self, key: &TicketKey) -> Got<Whole<Part>> {
        let entry = Entry::of("tickets.parts", vec![("key", as_key(key))]);
        let key = to::ticket_key(key);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_parts(s, h, &key)),
            |l| from::whole(l, from::part),
        )
    }

    fn closed_since(
        &mut self,
        filter: &Filter,
        since: At,
        bound: Bound,
    ) -> Got<Whole<ClosedTicket>> {
        let entry = Entry::of(
            "tickets.closed_since",
            vec![
                ("since", as_datetime(since)),
                ("bound", as_number(bound.get())),
            ],
        )
        .with(words::filter(filter));
        let filter = to::filter(filter);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.tickets()
                    .call_closed_since(s, h, &filter, since.secs(), bound.get())
            }),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::closed_ticket)
            },
        )
    }

    fn search(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> Got<Took<TicketDigest>> {
        let entry = Entry::of(
            "tickets.search",
            vec![
                ("words", as_text(words)),
                ("open", open.map(|b| b.to_string()).into_iter().collect()),
                ("first", as_number(first.get())),
            ],
        );
        let words = words.to_string();
        let within = to::within(&within);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.tickets()
                    .call_search(s, h, &words, within, open, first.get())
            }),
            |t| {
                at_most(t.items.len(), first.get())?;
                from::took_ticket_digest(t)
            },
        )
    }

    fn filed_by(&mut self, by: &AccountId, since: At, bound: Bound) -> Got<Whole<Filed>> {
        let entry = Entry::of(
            "tickets.filed_by",
            vec![
                ("by", as_text(by.as_str())),
                ("since", as_datetime(since)),
                ("bound", as_number(bound.get())),
            ],
        );
        let by = by.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.tickets()
                    .call_filed_by(s, h, &by, since.secs(), bound.get())
            }),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::filed)
            },
        )
    }

    fn find_marked(
        &mut self,
        mark: &Mark,
        kind: &MarkerKind,
        key: &MarkerKey,
        open: Option<bool>,
    ) -> Got<Whole<TicketKey>> {
        let entry = Entry::of(
            "tickets.find_marked",
            vec![
                ("key", as_text(key.as_str())),
                ("open", open.map(|b| b.to_string()).into_iter().collect()),
            ],
        );
        let mark = to::mark(mark);
        let kind = to::marker_kind(kind);
        let key = key.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_find_marked(s, h, &mark, &kind, &key, open)),
            |l| from::whole(l, from::ticket_key),
        )
    }

    fn kinds(&mut self) -> Got<Whole<Kind>> {
        let entry = Entry::of("tickets.kinds", vec![]);
        self.0.ask(
            &entry,
            Box::new(|g, s, h| g.tickets().call_kinds(s, h)),
            |l| from::whole(l, from::kind),
        )
    }

    fn marks(&mut self, bound: Bound) -> Got<Whole<MarkHeld>> {
        let entry = Entry::of("tickets.marks", vec![("bound", as_number(bound.get()))]);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_marks(s, h, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::mark_held)
            },
        )
    }

    fn targets(&mut self, bound: Bound) -> Got<Whole<Target>> {
        let entry = Entry::of("tickets.targets", vec![("bound", as_number(bound.get()))]);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_targets(s, h, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::target)
            },
        )
    }

    fn members(&mut self, target: &TargetId, bound: Bound) -> Got<Whole<TicketDigest>> {
        let entry = Entry::of(
            "tickets.members",
            vec![
                ("target", as_text(target.as_str())),
                ("bound", as_number(bound.get())),
            ],
        );
        let target = target.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_members(s, h, &target, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::ticket_digest)
            },
        )
    }

    fn changed(&mut self, since: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
        let entry = Entry::of(
            "tickets.changed",
            vec![(
                "since",
                since.map(|v| v.as_str().to_string()).into_iter().collect(),
            )],
        );
        let since = since.map(|t| t.as_str().to_string());
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_changed(s, h, since.as_ref())),
            |(changed, token)| Ok((changed, ChangeToken::new(token))),
        )
    }

    fn delta(&mut self, from_: Option<&Cursor>, bound: Bound) -> Got<TicketDelta> {
        let entry = Entry::of(
            "tickets.delta",
            vec![
                (
                    "from",
                    from_.map(|v| v.as_str().to_string()).into_iter().collect(),
                ),
                ("bound", as_number(bound.get())),
            ],
        );
        let cursor = from_.map(|c| c.as_str().to_string());
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_delta(s, h, cursor.as_ref(), bound.get())),
            |d| {
                at_most(d.tickets.len().saturating_add(d.notes.len()), bound.get())?;
                from::ticket_delta(d)
            },
        )
    }

    fn new_ticket_link(&self, title: &str, text: &str) -> WebLink {
        let entry = Entry::of(
            "tickets.new_ticket_link",
            vec![("title", as_text(title)), ("text", as_text(text))],
        );
        let (title, text) = (title.to_string(), text.to_string());
        let link = self
            .0
            .raw(
                Some(&entry),
                Box::new(move |g, s, h| {
                    g.tickets()
                        .call_new_ticket_link(s, h, &title, &text)
                        .map(Ok)
                }),
            )
            .ok()
            .and_then(Result::ok)
            .and_then(|l| from::web_link(l).ok());
        match link {
            Some(link) => link,
            None => WebLink::new(NO_LINK).expect("NO_LINK keeps the rule"),
        }
    }
}

/// The first part a step asks, in the ports' order (`Step`): where a step
/// that never started, or whose answer did not read, stopped.
fn first_part(step: &Step) -> Option<StepPart> {
    if step.note.is_some() || !step.markers.is_empty() {
        return Some(StepPart::Note);
    }
    step.unmark
        .first()
        .cloned()
        .map(StepPart::Unmark)
        .or_else(|| step.mark.first().cloned().map(StepPart::Mark))
        .or(step.close.as_ref().map(|_| StepPart::Close))
}

/// A tickets write handle over the adapter's `ticket-writes` resource,
/// beside the read handle of the same actor and caller: the write resource
/// holds its own trait's methods alone (10.2, Q-12), so every read rides
/// the handle the site opened with it, and the reports of the two are
/// taken together.
struct TicketWritesHandle<T: 'static> {
    writes: Handle<T>,
    reads: TicketsHandle<T>,
}

impl<T: Given + Send + 'static> TicketWritesHandle<T> {
    /// A call of the write resource that answers nothing but how it went.
    fn did(&mut self, entry: &Entry, call: Call<'_, T, ()>) -> Did {
        self.writes.ask(entry, call, Ok)
    }
}

impl<T: Given + Send + 'static> Reports for TicketWritesHandle<T> {
    fn take_reports(&mut self) -> Vec<Report> {
        let mut reports = self.reads.take_reports();
        reports.extend(self.writes.reports(Box::new(|g, s, h| {
            g.ticket_writes().call_take_reports(s, h).map(Ok)
        })));
        reports
    }
}

impl<T: Given + Send + 'static> Cites for TicketWritesHandle<T> {
    fn cite(&self, what: &Cite) -> String {
        self.reads.cite(what)
    }

    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.reads.link(what)
    }
}

impl<T: Given + Send + 'static> Tickets for TicketWritesHandle<T> {
    fn ticket(&mut self, key: &TicketKey, depth: Depth, history: Option<Window>) -> Got<Ticket> {
        self.reads.ticket(key, depth, history)
    }

    fn what_is(&mut self, number: NonZeroU64) -> Got<Item> {
        self.reads.what_is(number)
    }

    fn what_are(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Item>)> {
        self.reads.what_are(numbers)
    }

    fn list(&mut self, filter: &Filter, bound: Bound) -> Got<Whole<TicketDigest>> {
        self.reads.list(filter, bound)
    }

    fn recent(&mut self, filter: &Filter, first: NonZeroU32) -> Got<Took<TicketDigest>> {
        self.reads.recent(filter, first)
    }

    fn recently_closed(&mut self, first: NonZeroU32) -> Got<Took<ClosedTicket>> {
        self.reads.recently_closed(first)
    }

    fn count(&mut self, filter: &Filter) -> Got<u64> {
        self.reads.count(filter)
    }

    fn several(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<TicketDigest>)> {
        self.reads.several(keys)
    }

    fn several_with_closers(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<WithCloser>)> {
        self.reads.several_with_closers(keys)
    }

    fn history(
        &mut self,
        key: &TicketKey,
        window: Window,
        only: Option<&[HappenedKind]>,
    ) -> Got<Took<TicketEvent>> {
        self.reads.history(key, window, only)
    }

    fn notes(&mut self, key: &TicketKey, window: Window) -> Got<Took<Comment>> {
        self.reads.notes(key, window)
    }

    fn note_edits(&mut self, id: &CommentId, bound: Bound) -> Got<Whole<Edit>> {
        self.reads.note_edits(id, bound)
    }

    fn blockers(&mut self, key: &TicketKey) -> Got<Whole<Blocker>> {
        self.reads.blockers(key)
    }

    fn parts(&mut self, key: &TicketKey) -> Got<Whole<Part>> {
        self.reads.parts(key)
    }

    fn closed_since(
        &mut self,
        filter: &Filter,
        since: At,
        bound: Bound,
    ) -> Got<Whole<ClosedTicket>> {
        self.reads.closed_since(filter, since, bound)
    }

    fn search(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> Got<Took<TicketDigest>> {
        self.reads.search(words, within, open, first)
    }

    fn filed_by(&mut self, by: &AccountId, since: At, bound: Bound) -> Got<Whole<Filed>> {
        self.reads.filed_by(by, since, bound)
    }

    fn find_marked(
        &mut self,
        mark: &Mark,
        kind: &MarkerKind,
        key: &MarkerKey,
        open: Option<bool>,
    ) -> Got<Whole<TicketKey>> {
        self.reads.find_marked(mark, kind, key, open)
    }

    fn kinds(&mut self) -> Got<Whole<Kind>> {
        self.reads.kinds()
    }

    fn marks(&mut self, bound: Bound) -> Got<Whole<MarkHeld>> {
        self.reads.marks(bound)
    }

    fn targets(&mut self, bound: Bound) -> Got<Whole<Target>> {
        self.reads.targets(bound)
    }

    fn members(&mut self, target: &TargetId, bound: Bound) -> Got<Whole<TicketDigest>> {
        self.reads.members(target, bound)
    }

    fn changed(&mut self, since: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
        self.reads.changed(since)
    }

    fn delta(&mut self, from_: Option<&Cursor>, bound: Bound) -> Got<TicketDelta> {
        self.reads.delta(from_, bound)
    }

    fn new_ticket_link(&self, title: &str, text: &str) -> WebLink {
        self.reads.new_ticket_link(title, text)
    }
}

impl<T: Given + Send + 'static> TicketWrites for TicketWritesHandle<T> {
    /// The answer of a step that never started, or whose answer did not
    /// read: nothing applied, stopped at the first part it asked.
    fn apply(
        &mut self,
        key: &TicketKey,
        step: &Step,
    ) -> (Applied<StepPart>, Option<Posted<CommentId>>) {
        let entry = Entry::of("ticket-writes.apply", vec![("key", as_key(key))]).issue(key);
        let asked = first_part(step);
        let stopped = |why: Outcome| {
            let mut out = Applied::default();
            out.stopped = asked.map(|part| (part, why.clone()));
            (out, None)
        };
        if let Err(o) = past(self.writes.until) {
            return stopped(o);
        }
        if let Err(o) = self.writes.confirm() {
            return stopped(o);
        }
        let key = to::ticket_key(key);
        let step = to::step(step);
        match self.writes.raw(
            Some(&entry),
            Box::new(move |g, s, h| g.ticket_writes().call_apply(s, h, &key, &step).map(Ok)),
        ) {
            Ok(Ok((applied, posted))) => {
                let posted = match posted.map(from::posted_comment_id).transpose() {
                    Ok(posted) => posted,
                    Err(o) => return stopped(o),
                };
                match from::applied_step_part(applied) {
                    Ok(applied) => (applied, posted),
                    Err(o) => stopped(o),
                }
            }
            // The method answers no outcome; an answer that carries one
            // does not read.
            Ok(Err(_)) => stopped(from::MALFORMED),
            Err(fault) => stopped(self.writes.failed_at(&fault)),
        }
    }

    fn prepare(&mut self) -> Result<(), Unprepared> {
        let entry = Entry::of("ticket-writes.prepare", vec![]);
        past(self.writes.until).map_err(Unprepared::from)?;
        self.writes.confirm().map_err(Unprepared::from)?;
        match self.writes.raw(
            Some(&entry),
            Box::new(|g, s, h| g.ticket_writes().call_prepare(s, h).map(Ok)),
        ) {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(u))) => {
                from::unprepared(u).map_or_else(|why| Err(Unprepared::from(why)), Err)
            }
            // The method answers no outcome; an answer that carries one
            // does not read.
            Ok(Err(_)) => Err(Unprepared::from(from::MALFORMED)),
            Err(fault) => Err(Unprepared::from(self.writes.failed_at(&fault))),
        }
    }

    fn prepare_one(&mut self, mark: &Mark) -> Did {
        let entry = Entry::of("ticket-writes.prepare_one", vec![]);
        let mark = to::mark(mark);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_prepare_one(s, h, &mark)),
        )
    }

    fn ensure_mark(&mut self, spec: &MarkSpec) -> Did {
        let entry = Entry::of("ticket-writes.ensure_mark", vec![]);
        let spec = to::mark_spec(spec);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_ensure_mark(s, h, &spec)),
        )
    }

    fn mark(&mut self, key: &TicketKey, mark: &Mark) -> Did {
        let entry = Entry::of("ticket-writes.mark", vec![("key", as_key(key))]).issue(key);
        let key = to::ticket_key(key);
        let mark = to::mark(mark);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_mark(s, h, &key, &mark)),
        )
    }

    fn unmark(&mut self, key: &TicketKey, mark: &Mark) -> Did {
        let entry = Entry::of("ticket-writes.unmark", vec![("key", as_key(key))]).issue(key);
        let key = to::ticket_key(key);
        let mark = to::mark(mark);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_unmark(s, h, &key, &mark)),
        )
    }

    fn close(&mut self, key: &TicketKey, reason: &CloseReason) -> Did {
        let entry = Entry::of("ticket-writes.close", vec![("key", as_key(key))]).issue(key);
        let key = to::ticket_key(key);
        let reason = to::close_reason(reason);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_close(s, h, &key, &reason)),
        )
    }

    fn close_at(&mut self, key: &TicketKey, reason: &CloseReason) -> Closed {
        let entry = Entry::of("ticket-writes.close_at", vec![("key", as_key(key))]).issue(key);
        let key = to::ticket_key(key);
        let reason = to::close_reason(reason);
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_close_at(s, h, &key, &reason)),
            |t| Ok(t.map(At::new)),
        )
    }

    fn note(&mut self, key: &TicketKey, body: &str, markers: &[Marker]) -> Got<Posted<CommentId>> {
        let entry = Entry::of(
            "ticket-writes.note",
            vec![("key", as_key(key)), ("body", as_text(body))],
        )
        .issue(key);
        let key = to::ticket_key(key);
        let body = body.to_string();
        let markers: Vec<w::Marker> = markers.iter().map(to::marker).collect();
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_note(s, h, &key, &body, &markers)),
            from::posted_comment_id,
        )
    }

    fn file(&mut self, new: &NewTicket) -> Got<Posted<TicketKey>> {
        let entry = Entry::of("ticket-writes.file", vec![]);
        let new = to::new_ticket(new);
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_file(s, h, &new)),
            from::posted_ticket_key,
        )
    }

    fn edit(
        &mut self,
        key: &TicketKey,
        title: Option<&str>,
        text: Option<&str>,
        markers: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink> {
        let entry = Entry::of(
            "ticket-writes.edit",
            vec![
                ("key", as_key(key)),
                ("title", title.map(str::to_string).into_iter().collect()),
                ("text", text.map(str::to_string).into_iter().collect()),
            ],
        )
        .issue(key);
        let key = to::ticket_key(key);
        let title = title.map(str::to_string);
        let text = text.map(str::to_string);
        let markers = to::marker_edit(markers);
        let since = since.as_str().to_string();
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.ticket_writes().call_edit(
                    s,
                    h,
                    &key,
                    title.as_deref(),
                    text.as_deref(),
                    &markers,
                    &since,
                )
            }),
            from::web_link,
        )
    }

    fn reopen(&mut self, key: &TicketKey) -> Did {
        let entry = Entry::of("ticket-writes.reopen", vec![("key", as_key(key))]).issue(key);
        let key = to::ticket_key(key);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_reopen(s, h, &key)),
        )
    }

    fn set_kind(&mut self, key: &TicketKey, kind: Option<&Kind>) -> Did {
        let entry = Entry::of("ticket-writes.set_kind", vec![("key", as_key(key))]).issue(key);
        let key = to::ticket_key(key);
        let kind = kind.map(to::kind);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_set_kind(s, h, &key, kind.as_ref())),
        )
    }

    fn set_priority(&mut self, key: &TicketKey, p: Priority) -> Did {
        let entry = Entry::of("ticket-writes.set_priority", vec![("key", as_key(key))]).issue(key);
        let key = to::ticket_key(key);
        let p = to::priority(&p);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_set_priority(s, h, &key, p)),
        )
    }

    fn wait_on(&mut self, key: &TicketKey, on: &Item) -> Did {
        let entry = Entry::of("ticket-writes.wait_on", vec![("key", as_key(key))]).issue(key);
        let key = to::ticket_key(key);
        let on = to::item(on);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_wait_on(s, h, &key, &on)),
        )
    }

    fn stop_waiting(&mut self, key: &TicketKey, on: &Item) -> Did {
        let entry = Entry::of("ticket-writes.stop_waiting", vec![("key", as_key(key))]).issue(key);
        let key = to::ticket_key(key);
        let on = to::item(on);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_stop_waiting(s, h, &key, &on)),
        )
    }

    fn assign(&mut self, key: &TicketKey, who: &AccountId) -> Did {
        let entry = Entry::of(
            "ticket-writes.assign",
            vec![("key", as_key(key)), ("who", as_text(who.as_str()))],
        )
        .issue(key);
        let key = to::ticket_key(key);
        let who = who.as_str().to_string();
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_assign(s, h, &key, &who)),
        )
    }

    fn add_part(&mut self, parent: &TicketKey, child: &TicketKey) -> Did {
        let entry = Entry::of(
            "ticket-writes.add_part",
            vec![("parent", as_key(parent)), ("child", as_key(child))],
        );
        let parent = to::ticket_key(parent);
        let child = to::ticket_key(child);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_add_part(s, h, &parent, &child)),
        )
    }

    fn remove_part(&mut self, parent: &TicketKey, child: &TicketKey) -> Did {
        let entry = Entry::of(
            "ticket-writes.remove_part",
            vec![("parent", as_key(parent)), ("child", as_key(child))],
        );
        let parent = to::ticket_key(parent);
        let child = to::ticket_key(child);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_remove_part(s, h, &parent, &child)),
        )
    }

    fn new_target(&mut self, title: &str, due: Option<At>) -> Got<TargetId> {
        let entry = Entry::of(
            "ticket-writes.new_target",
            vec![
                ("title", as_text(title)),
                ("due", due.map(as_datetime).unwrap_or_default()),
            ],
        );
        let title = title.to_string();
        let due = due.map(|a| a.secs());
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_new_target(s, h, &title, due)),
            |t| Ok(TargetId::new(t)),
        )
    }

    fn edit_target(&mut self, id: &TargetId, edit: &TargetEdit) -> Did {
        let entry = Entry::of(
            "ticket-writes.edit_target",
            vec![("id", as_text(id.as_str()))],
        );
        let id = id.as_str().to_string();
        let edit = to::target_edit(edit);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_edit_target(s, h, &id, &edit)),
        )
    }

    fn set_target(&mut self, key: &TicketKey, target: Option<&TargetId>) -> Did {
        let entry = Entry::of(
            "ticket-writes.set_target",
            vec![
                ("key", as_key(key)),
                (
                    "target",
                    target.map(|v| v.as_str().to_string()).into_iter().collect(),
                ),
            ],
        )
        .issue(key);
        let key = to::ticket_key(key);
        let target = target.map(|t| t.as_str().to_string());
        self.did(
            &entry,
            Box::new(move |g, s, h| {
                g.ticket_writes()
                    .call_set_target(s, h, &key, target.as_ref())
            }),
        )
    }
}

/// A blueprints read handle over the adapter's `blueprints` resource.
struct BlueprintsHandle<T: 'static>(Handle<T>);

fn nos(nos: &[BlueprintNo]) -> Vec<String> {
    nos.iter().map(|n| to::blueprint_no(*n)).collect()
}

fn ids(ids: &[CommentId]) -> Vec<String> {
    ids.iter().map(|i| i.as_str().to_string()).collect()
}

/// One item's edits, held to `bound` and read.
fn edits(answer: Result<Vec<w::Edit>, w::Outcome>, bound: Bound) -> Got<Whole<Edit>> {
    let l = answer.map_err(from::outcome)?;
    at_most(l.len(), bound.get())?;
    from::whole(l, from::edit)
}

impl<T: Given + Send + 'static> Reports for BlueprintsHandle<T> {
    fn take_reports(&mut self) -> Vec<Report> {
        self.0.reports(Box::new(|g, s, h| {
            g.blueprints().call_take_reports(s, h).map(Ok)
        }))
    }
}

impl<T: Given + Send + 'static> Cites for BlueprintsHandle<T> {
    fn cite(&self, what: &Cite) -> String {
        self.0
            .cite(what, |g, s, h, what| g.blueprints().call_cite(s, h, what))
    }

    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.0
            .link(what, |g, s, h, what| g.blueprints().call_link(s, h, what))
    }
}

impl<T: Http + Given + Send + 'static> Blueprints for BlueprintsHandle<T> {
    fn blueprint(&mut self, no: BlueprintNo, depth: Depth) -> Got<Blueprint> {
        let entry = Entry::of("blueprints.blueprint", vec![("no", as_number(no.get()))]);
        let asked = depth.notes();
        let no = to::blueprint_no(no);
        let depth = to::depth(&depth);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.blueprints().call_blueprint(s, h, &no, depth)),
            |b| {
                taken(b.comments.items.len(), b.comments.more, asked)?;
                from::blueprint(b)
            },
        )
    }

    fn several(
        &mut self,
        nos_: &[BlueprintNo],
        depth: Depth,
    ) -> Vec<(BlueprintNo, Got<Blueprint>)> {
        let entry = Entry::of(
            "blueprints.several",
            vec![("nos", nos_.iter().map(|n| n.get().to_string()).collect())],
        );
        let asked = nos(nos_);
        let window = depth.notes();
        let depth = to::depth(&depth);
        self.0.each(
            &entry,
            nos_,
            Box::new(move |g, s, h| g.blueprints().call_several(s, h, &asked, depth).map(Ok)),
            |(n, b)| {
                let b = b.map_err(from::outcome).and_then(|b| {
                    taken(b.comments.items.len(), b.comments.more, window)?;
                    from::blueprint(b)
                });
                Ok((from::blueprint_no(&n)?, b))
            },
        )
    }

    fn comments(&mut self, no: BlueprintNo, bound: Bound) -> Got<Whole<Comment>> {
        let entry = Entry::of(
            "blueprints.comments",
            vec![
                ("no", as_number(no.get())),
                ("bound", as_number(bound.get())),
            ],
        );
        let no = to::blueprint_no(no);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.blueprints().call_comments(s, h, &no, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::comment)
            },
        )
    }

    fn comments_by_id(&mut self, ids_: &[CommentId]) -> Vec<(CommentId, Got<Comment>)> {
        let entry = Entry::of(
            "blueprints.comments_by_id",
            vec![("ids", ids_.iter().map(|c| c.as_str().to_string()).collect())],
        );
        let asked = ids(ids_);
        self.0.each(
            &entry,
            ids_,
            Box::new(move |g, s, h| g.blueprints().call_comments_by_id(s, h, &asked).map(Ok)),
            |(id, c)| {
                Ok((
                    CommentId::new(id),
                    c.map_err(from::outcome).and_then(from::comment),
                ))
            },
        )
    }

    fn body_edits(&mut self, no: BlueprintNo, bound: Bound) -> Got<Whole<Edit>> {
        let entry = Entry::of(
            "blueprints.body_edits",
            vec![
                ("no", as_number(no.get())),
                ("bound", as_number(bound.get())),
            ],
        );
        let no = to::blueprint_no(no);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.blueprints().call_body_edits(s, h, &no, bound.get())),
            |l| edits(Ok(l), bound),
        )
    }

    fn comment_edits(&mut self, id: &CommentId, bound: Bound) -> Got<Whole<Edit>> {
        let entry = Entry::of(
            "blueprints.comment_edits",
            vec![
                ("id", as_text(id.as_str())),
                ("bound", as_number(bound.get())),
            ],
        );
        let id = id.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.blueprints().call_comment_edits(s, h, &id, bound.get())),
            |l| edits(Ok(l), bound),
        )
    }

    fn body_edits_of(
        &mut self,
        nos_: &[BlueprintNo],
        bound: Bound,
    ) -> Vec<(BlueprintNo, Got<Whole<Edit>>)> {
        let entry = Entry::of(
            "blueprints.body_edits_of",
            vec![
                ("nos", nos_.iter().map(|n| n.get().to_string()).collect()),
                ("bound", as_number(bound.get())),
            ],
        );
        let asked = nos(nos_);
        self.0.each(
            &entry,
            nos_,
            Box::new(move |g, s, h| {
                g.blueprints()
                    .call_body_edits_of(s, h, &asked, bound.get())
                    .map(Ok)
            }),
            |(n, l)| Ok((from::blueprint_no(&n)?, edits(l, bound))),
        )
    }

    /// The read's own failure is the read's; each number's is its own, as
    /// `body_edits_of` gives it.
    fn body_edits_together(
        &mut self,
        nos_: &[BlueprintNo],
        bound: Bound,
    ) -> Got<Vec<(BlueprintNo, Got<Whole<Edit>>)>> {
        let entry = Entry::of(
            "blueprints.body_edits_together",
            vec![
                ("nos", nos_.iter().map(|n| n.get().to_string()).collect()),
                ("bound", as_number(bound.get())),
            ],
        );
        let asked = nos(nos_);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.blueprints()
                    .call_body_edits_together(s, h, &asked, bound.get())
            }),
            |answered| {
                Ok(matched(nos_, answered, |(n, l)| {
                    Ok((from::blueprint_no(&n)?, edits(l, bound)))
                }))
            },
        )
    }

    fn comment_edits_of(
        &mut self,
        ids_: &[CommentId],
        bound: Bound,
    ) -> Vec<(CommentId, Got<Whole<Edit>>)> {
        let entry = Entry::of(
            "blueprints.comment_edits_of",
            vec![
                ("ids", ids_.iter().map(|c| c.as_str().to_string()).collect()),
                ("bound", as_number(bound.get())),
            ],
        );
        let asked = ids(ids_);
        self.0.each(
            &entry,
            ids_,
            Box::new(move |g, s, h| {
                g.blueprints()
                    .call_comment_edits_of(s, h, &asked, bound.get())
                    .map(Ok)
            }),
            |(id, l)| Ok((CommentId::new(id), edits(l, bound))),
        )
    }

    fn search(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> Got<Took<BlueprintHit>> {
        let entry = Entry::of(
            "blueprints.search",
            vec![
                ("words", as_text(words)),
                ("open", open.map(|b| b.to_string()).into_iter().collect()),
                ("first", as_number(first.get())),
            ],
        );
        let words = words.to_string();
        let within = to::within(&within);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.blueprints()
                    .call_search(s, h, &words, within, open, first.get())
            }),
            |t| {
                at_most(t.items.len(), first.get())?;
                from::took_blueprint_hit(t)
            },
        )
    }

    fn attachments(&mut self, no: BlueprintNo) -> Got<Whole<Attachment>> {
        let entry = Entry::of("blueprints.attachments", vec![("no", as_number(no.get()))]);
        let no = to::blueprint_no(no);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.blueprints().call_attachments(s, h, &no)),
            |l| from::whole(l, from::attachment),
        )
    }

    /// The method has no failure: a call that gave no answer, or an answer
    /// any of whose items does not read, gives none. How it gave none is
    /// read through `failed_at`, as a read reads it.
    fn attachments_in(&self, text: &str) -> Vec<Attachment> {
        let entry = Entry::of("blueprints.attachments_in", vec![("text", as_text(text))]);
        let text = text.to_string();
        match self.0.raw(
            Some(&entry),
            Box::new(move |g, s, h| g.blueprints().call_attachments_in(s, h, &text).map(Ok)),
        ) {
            Ok(Ok(found)) => from::list(found, from::attachment).unwrap_or_default(),
            Ok(Err(_)) => Vec::new(),
            Err(fault) => {
                self.0.failed_at(&fault);
                Vec::new()
            }
        }
    }

    /// A sink (10.2): the adapter answers the request that fetches the
    /// attachment, and the shim sends it and writes the answer into
    /// `into`, at most `limit` bytes (`Handle::sink`).
    fn fetch(&mut self, a: &AttachmentId, limit: u64, into: &mut dyn std::io::Write) -> Did {
        let entry = Entry::of(
            "blueprints.fetch",
            vec![("a", as_text(a.as_str())), ("limit", as_number(limit))],
        );
        let a = a.as_str().to_string();
        let most = limit.to_string();
        let req = self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.blueprints().call_fetch(s, h, &a, &most)),
            Ok,
        )?;
        self.0.sink(&entry, req, limit, into)
    }

    fn changed(&mut self, since: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
        let entry = Entry::of(
            "blueprints.changed",
            vec![(
                "since",
                since.map(|v| v.as_str().to_string()).into_iter().collect(),
            )],
        );
        let since = since.map(|t| t.as_str().to_string());
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.blueprints().call_changed(s, h, since.as_ref())),
            |(changed, token)| Ok((changed, ChangeToken::new(token))),
        )
    }

    fn delta(&mut self, from_: Option<&Cursor>, bound: Bound) -> Got<BlueprintDelta> {
        let entry = Entry::of(
            "blueprints.delta",
            vec![
                (
                    "from",
                    from_.map(|v| v.as_str().to_string()).into_iter().collect(),
                ),
                ("bound", as_number(bound.get())),
            ],
        );
        let cursor = from_.map(|c| c.as_str().to_string());
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.blueprints()
                    .call_delta(s, h, cursor.as_ref(), bound.get())
            }),
            |d| {
                at_most(
                    d.blueprints.len().saturating_add(d.comments.len()),
                    bound.get(),
                )?;
                from::blueprint_delta(d)
            },
        )
    }
}

/// The in tree rule of a comment's edit (`blueprint_writes`): the comment
/// as read is the factory's own, a bot of the bot id read as `Ours`. A
/// failed read is its own outcome; a comment that names no author, or
/// another, is `Forbidden`.
fn own_comment(read: Got<Comment>, bot: NonZeroU64) -> Got<()> {
    let id = bot.to_string();
    let own = read?.author.is_some_and(|a| {
        a.kind == tehas_ports::AccountKind::Ours
            && a.id.as_ref().map(AccountId::as_str) == Some(&id)
    });
    if own {
        Ok(())
    } else {
        Err(Outcome::Forbidden)
    }
}

/// A blueprints write handle over the adapter's `blueprint-writes`
/// resource, beside the read handle of the same actor and caller, as the
/// tickets write handle stands beside its reads (10.2, Q-12).
struct BlueprintWritesHandle<T: 'static> {
    writes: Handle<T>,
    reads: BlueprintsHandle<T>,
}

impl<T: Given + Send + 'static> Reports for BlueprintWritesHandle<T> {
    fn take_reports(&mut self) -> Vec<Report> {
        let mut reports = self.reads.take_reports();
        reports.extend(self.writes.reports(Box::new(|g, s, h| {
            g.blueprint_writes().call_take_reports(s, h).map(Ok)
        })));
        reports
    }
}

impl<T: Given + Send + 'static> Cites for BlueprintWritesHandle<T> {
    fn cite(&self, what: &Cite) -> String {
        self.reads.cite(what)
    }

    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.reads.link(what)
    }
}

impl<T: Http + Given + Send + 'static> Blueprints for BlueprintWritesHandle<T> {
    fn blueprint(&mut self, no: BlueprintNo, depth: Depth) -> Got<Blueprint> {
        self.reads.blueprint(no, depth)
    }

    fn several(&mut self, nos: &[BlueprintNo], depth: Depth) -> Vec<(BlueprintNo, Got<Blueprint>)> {
        self.reads.several(nos, depth)
    }

    fn comments(&mut self, no: BlueprintNo, bound: Bound) -> Got<Whole<Comment>> {
        self.reads.comments(no, bound)
    }

    fn comments_by_id(&mut self, ids: &[CommentId]) -> Vec<(CommentId, Got<Comment>)> {
        self.reads.comments_by_id(ids)
    }

    fn body_edits(&mut self, no: BlueprintNo, bound: Bound) -> Got<Whole<Edit>> {
        self.reads.body_edits(no, bound)
    }

    fn comment_edits(&mut self, id: &CommentId, bound: Bound) -> Got<Whole<Edit>> {
        self.reads.comment_edits(id, bound)
    }

    fn body_edits_of(
        &mut self,
        nos: &[BlueprintNo],
        bound: Bound,
    ) -> Vec<(BlueprintNo, Got<Whole<Edit>>)> {
        self.reads.body_edits_of(nos, bound)
    }

    fn body_edits_together(
        &mut self,
        nos: &[BlueprintNo],
        bound: Bound,
    ) -> Got<Vec<(BlueprintNo, Got<Whole<Edit>>)>> {
        self.reads.body_edits_together(nos, bound)
    }

    fn comment_edits_of(
        &mut self,
        ids: &[CommentId],
        bound: Bound,
    ) -> Vec<(CommentId, Got<Whole<Edit>>)> {
        self.reads.comment_edits_of(ids, bound)
    }

    fn search(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> Got<Took<BlueprintHit>> {
        self.reads.search(words, within, open, first)
    }

    fn attachments(&mut self, no: BlueprintNo) -> Got<Whole<Attachment>> {
        self.reads.attachments(no)
    }

    fn attachments_in(&self, text: &str) -> Vec<Attachment> {
        self.reads.attachments_in(text)
    }

    fn fetch(&mut self, a: &AttachmentId, limit: u64, into: &mut dyn std::io::Write) -> Did {
        self.reads.fetch(a, limit, into)
    }

    fn changed(&mut self, since: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
        self.reads.changed(since)
    }

    fn delta(&mut self, from_: Option<&Cursor>, bound: Bound) -> Got<BlueprintDelta> {
        self.reads.delta(from_, bound)
    }
}

impl<T: Http + Given + Send + 'static> BlueprintWrites for BlueprintWritesHandle<T> {
    fn open(&mut self, new: &NewBlueprint) -> Got<Posted<BlueprintNo>> {
        let entry = Entry::of("blueprint-writes.open", vec![]);
        let new = to::new_blueprint(new);
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.blueprint_writes().call_open_blueprint(s, h, &new)),
            from::posted_blueprint_no,
        )
    }

    fn edit(
        &mut self,
        no: BlueprintNo,
        title: Option<&str>,
        body: Option<&str>,
        markers: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink> {
        let entry = Entry::of(
            "blueprint-writes.edit",
            vec![
                ("no", as_number(no.get())),
                ("title", title.map(str::to_string).into_iter().collect()),
                ("body", body.map(str::to_string).into_iter().collect()),
            ],
        );
        let no = to::blueprint_no(no);
        let title = title.map(str::to_string);
        let body = body.map(str::to_string);
        let markers = to::marker_edit(markers);
        let since = since.as_str().to_string();
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.blueprint_writes().call_edit(
                    s,
                    h,
                    &no,
                    title.as_deref(),
                    body.as_deref(),
                    &markers,
                    &since,
                )
            }),
            from::web_link,
        )
    }

    fn comment(
        &mut self,
        no: BlueprintNo,
        body: &str,
        markers: &[Marker],
    ) -> Got<Posted<CommentId>> {
        let entry = Entry::of(
            "blueprint-writes.comment",
            vec![("no", as_number(no.get())), ("body", as_text(body))],
        );
        let no = to::blueprint_no(no);
        let body = body.to_string();
        let markers: Vec<w::Marker> = markers.iter().map(to::marker).collect();
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.blueprint_writes()
                    .call_comment(s, h, &no, &body, &markers)
            }),
            from::posted_comment_id,
        )
    }

    fn edit_comment(
        &mut self,
        id: &CommentId,
        body: &str,
        markers: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink> {
        let entry = Entry::of(
            "blueprint-writes.edit_comment",
            vec![("id", as_text(id.as_str())), ("body", as_text(body))],
        )
        .own(self.writes.bot);
        // The factory edits its own comments alone, as in tree: the
        // handle is the factory's and knows the bot id, and the comment,
        // read first on the read side, is the factory's. Else nothing is
        // sent. The pin is held first, as for every write, so a wrong pin
        // spends no read of the author.
        let bot = match self.writes.bot {
            Some(bot) if self.writes.ours => bot,
            _ => return Err(Outcome::Forbidden),
        };
        past(self.writes.until)?;
        self.writes.confirm()?;
        let read = self.reads.comments_by_id(std::slice::from_ref(id));
        let read = read.into_iter().find(|(k, _)| k == id).map(|(_, c)| c);
        own_comment(
            read.unwrap_or(Err(Outcome::Unread(Unread::Inconsistent))),
            bot,
        )?;
        let id = id.as_str().to_string();
        let body = body.to_string();
        let markers = to::marker_edit(markers);
        let since = since.as_str().to_string();
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.blueprint_writes()
                    .call_edit_comment(s, h, &id, &body, &markers, &since)
            }),
            from::web_link,
        )
    }

    fn close(&mut self, no: BlueprintNo, done: bool) -> Did {
        let entry = Entry::of(
            "blueprint-writes.close",
            vec![
                ("no", as_number(no.get())),
                ("done", vec![done.to_string()]),
            ],
        );
        let no = to::blueprint_no(no);
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.blueprint_writes().call_close(s, h, &no, done)),
            Ok,
        )
    }
}

/// A code host read handle over the adapter's `code-host` resource, and
/// the id on record its push remote is held to (#3437): a push is a
/// write. None beside a write handle, which holds the push to its own
/// pin, and on a site with nothing on record.
struct CodeHostHandle<T: 'static>(Handle<T>, Option<ProjectId>);

impl<T: Given + Send + 'static> Reports for CodeHostHandle<T> {
    fn take_reports(&mut self) -> Vec<Report> {
        self.0.reports(Box::new(|g, s, h| {
            g.code_host().call_take_reports(s, h).map(Ok)
        }))
    }
}

impl<T: Given + Send + 'static> Cites for CodeHostHandle<T> {
    fn cite(&self, what: &Cite) -> String {
        self.0
            .cite(what, |g, s, h, what| g.code_host().call_cite(s, h, what))
    }

    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.0
            .link(what, |g, s, h, what| g.code_host().call_link(s, h, what))
    }
}

fn commit(text: String) -> Got<CommitId> {
    CommitId::new(text).map_err(|_| from::MALFORMED)
}

/// The host a remote names, with its port, read by a grammar over the
/// whole text. Only three forms are taken:
///
/// - `https://HOST[:PORT]/PATH`
/// - `ssh://[USER@]HOST[:PORT]/PATH`
/// - `USER@HOST:PATH`, where the user tells git it is not a local path
///
/// A USER is letters, digits and `._-`; a HOST is letters, digits, `.` and
/// `-` and does not begin with `.`; a PORT is one to five digits; a PATH is
/// segments of letters, digits and `._-` joined by single `/`, with one
/// trailing `/` allowed and no segment of dots alone. No part begins with
/// `-`, which ssh would read as an option. Every other text is `None`:
/// git and ssh read more of a remote than its authority (an `@[` or a
/// percent escape in the path moves the host), so only a text that leaves
/// them nothing to read another way is judged. That leaves one `@` at
/// most, and only before the host.
fn remote_authority(text: &str) -> Option<String> {
    let (authority, path) = if let Some(rest) = text.strip_prefix("https://") {
        let (authority, path) = rest.split_once('/')?;
        (host_port(authority)?, path)
    } else if let Some(rest) = text.strip_prefix("ssh://") {
        let (authority, path) = rest.split_once('/')?;
        let host = match authority.split_once('@') {
            Some((user, host)) if remote_word(user, b"._-") => host,
            Some(_) => return None,
            None => authority,
        };
        (host_port(host)?, path)
    } else {
        let (user, rest) = text.split_once('@')?;
        let (host, path) = rest.split_once(':')?;
        if !remote_word(user, b"._-") || !remote_host(host) {
            return None;
        }
        (host.to_ascii_lowercase(), path)
    };
    remote_path(path).then_some(authority)
}

/// Whether a part of a remote is one or more letters, digits and `more`,
/// and does not begin with `-`.
fn remote_word(part: &str, more: &[u8]) -> bool {
    !part.is_empty()
        && !part.starts_with('-')
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || more.contains(&b))
}

fn remote_host(host: &str) -> bool {
    remote_word(host, b".-") && !host.starts_with('.')
}

/// A host and its port, lower cased: the gate's rule compares the port
/// too, so it is kept.
fn host_port(authority: &str) -> Option<String> {
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let port_ok =
        port.is_none_or(|p| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()));
    (remote_host(host) && port_ok).then(|| authority.to_ascii_lowercase())
}

fn remote_path(path: &str) -> bool {
    let path = path.strip_suffix('/').unwrap_or(path);
    path.split('/')
        .all(|seg| remote_word(seg, b"._-") && seg.bytes().any(|b| b != b'.'))
}

/// Whether a remote's text names a host this host may serve. Each allowed
/// host is made an origin and asked of the gate's own rule, so a remote
/// passes by the rule that lets a request leave the host, and a form that
/// rule cannot name exactly (a port that is not the scheme's, an IP
/// literal, a trailing dot) is refused with it.
fn remote_holds(hosts: &[String], text: &str) -> bool {
    let Some(authority) = remote_authority(text) else {
        return false;
    };
    let Ok(url) = Url::parse(&format!("https://{authority}")) else {
        return false;
    };
    hosts.iter().any(|host| {
        grant::Origin::new(
            host,
            &format!("https://{host}"),
            false,
            &["GET"],
            grant::Body::None,
        )
        .is_ok_and(|origin| origin.holds(&url))
    })
}

impl<T: Http + Given + Send + 'static> CodeHost for CodeHostHandle<T> {
    fn facts(&mut self) -> Got<Facts> {
        let entry = Entry::of("code-host.facts", vec![]);
        self.0.ask(
            &entry,
            Box::new(|g, s, h| g.code_host().call_facts(s, h)),
            from::facts,
        )
    }

    fn branch(&mut self, name: &Branch) -> Got<Option<CommitId>> {
        let entry = Entry::of("code-host.branch", vec![("name", as_text(name.as_str()))])
            .with(Some(words::branch_ref(name)));
        let name = name.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_branch(s, h, &name)),
            |c| c.map(commit).transpose(),
        )
    }

    fn compare(&mut self, base: &CommitId, head: &CommitId) -> Got<Compared> {
        let entry = Entry::of(
            "code-host.compare",
            vec![
                ("base", as_text(base.as_str())),
                ("head", as_text(head.as_str())),
            ],
        );
        let (base, head) = (base.as_str().to_string(), head.as_str().to_string());
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_compare(s, h, &base, &head)),
            from::compared,
        )
    }

    /// An answer past `limit` is `Unread(TooLarge)`: the adapter was asked
    /// for at most `limit` bytes. The bytes are in the host before the
    /// check: wasmtime 51 copies a `list<u8>` whole as it lifts it, and its
    /// lazy `WasmList` is read only after the export's post-return, which
    /// may free it. `ANSWER` caps the copy.
    fn file(&mut self, path: &RepoPath, at: &Rev, limit: u64) -> Got<Vec<u8>> {
        let entry = Entry::of(
            "code-host.file",
            vec![
                ("path", as_text(path.as_str())),
                ("limit", as_number(limit)),
            ],
        );
        let path = path.as_str().to_string();
        let at = to::rev(at);
        let most = limit.to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_file(s, h, &path, &at, &most)),
            |bytes| {
                if u64::try_from(bytes.len()).map_or(true, |n| n > limit) {
                    Err(Outcome::Unread(tehas_ports::Unread::TooLarge))
                } else {
                    Ok(bytes)
                }
            },
        )
    }

    fn changes(&mut self, filter: &ChangeFilter, bound: Bound) -> Got<Whole<ChangeDigest>> {
        let entry = Entry::of("code-host.changes", vec![("bound", as_number(bound.get()))])
            .with(words::change_filter(filter));
        let filter = to::change_filter(filter);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_changes(s, h, &filter, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::change_digest)
            },
        )
    }

    fn change(&mut self, no: ChangeNo, bound: Bound) -> Got<Change> {
        let entry = Entry::of(
            "code-host.change",
            vec![
                ("no", as_number(no.get())),
                ("bound", as_number(bound.get())),
            ],
        );
        let no = no.get().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_change(s, h, &no, bound.get())),
            |c| {
                for len in [c.files.len(), c.reviews.len(), c.comments.len()] {
                    at_most(len, bound.get())?;
                }
                from::change(c)
            },
        )
    }

    fn changed_files(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<ChangedFile>> {
        let entry = Entry::of(
            "code-host.changed_files",
            vec![
                ("no", as_number(no.get())),
                ("bound", as_number(bound.get())),
            ],
        );
        let no = no.get().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_changed_files(s, h, &no, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::changed_file)
            },
        )
    }

    fn activity(&mut self, no: ChangeNo, window: Window) -> Got<Took<ChangeEvent>> {
        let entry = Entry::of("code-host.activity", vec![("no", as_number(no.get()))]);
        let no = no.get().to_string();
        let asked = Some(window);
        let window = to::window(&window);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_activity(s, h, &no, window)),
            |t| {
                taken(t.items.len(), t.more, asked)?;
                from::took_change_event(t)
            },
        )
    }

    fn reviews(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<ChangeReview>> {
        let entry = Entry::of(
            "code-host.reviews",
            vec![
                ("no", as_number(no.get())),
                ("bound", as_number(bound.get())),
            ],
        );
        let no = no.get().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_reviews(s, h, &no, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::change_review)
            },
        )
    }

    fn review_comments(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<ReviewComment>> {
        let entry = Entry::of(
            "code-host.review_comments",
            vec![
                ("no", as_number(no.get())),
                ("bound", as_number(bound.get())),
            ],
        );
        let no = no.get().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_review_comments(s, h, &no, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::review_comment)
            },
        )
    }

    fn conversation(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<Comment>> {
        let entry = Entry::of(
            "code-host.conversation",
            vec![
                ("no", as_number(no.get())),
                ("bound", as_number(bound.get())),
            ],
        );
        let no = no.get().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_conversation(s, h, &no, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::comment)
            },
        )
    }

    fn may_write(&mut self, who: &Login) -> Got<bool> {
        let entry = Entry::of("code-host.may_write", vec![("who", as_text(who.as_str()))]);
        let who = who.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_may_write(s, h, &who)),
            Ok,
        )
    }

    fn checks(&mut self, at: &CommitId, name: Option<&str>) -> Got<Checks> {
        let entry = Entry::of(
            "code-host.checks",
            vec![
                ("at", as_text(at.as_str())),
                ("name", name.map(str::to_string).into_iter().collect()),
            ],
        );
        let at = at.as_str().to_string();
        let name = name.map(str::to_string);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_checks(s, h, &at, name.as_deref())),
            from::checks,
        )
    }

    fn branch_checks(
        &mut self,
        branch: &Branch,
        name: Option<&str>,
    ) -> Got<Option<(CommitId, Checks)>> {
        let entry = Entry::of(
            "code-host.branch_checks",
            vec![
                ("branch", as_text(branch.as_str())),
                ("name", name.map(str::to_string).into_iter().collect()),
            ],
        );
        let branch = branch.as_str().to_string();
        let name = name.map(str::to_string);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.code_host()
                    .call_branch_checks(s, h, &branch, name.as_deref())
            }),
            |found| {
                found
                    .map(|(head, checks)| Ok((commit(head)?, from::checks(checks)?)))
                    .transpose()
            },
        )
    }

    fn tags(&mut self, bound: Bound) -> Got<Whole<Tag>> {
        let entry = Entry::of("code-host.tags", vec![("bound", as_number(bound.get()))]);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_tags(s, h, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::tag)
            },
        )
    }

    fn recent_tags(&mut self, first: NonZeroU32) -> Got<Took<Tag>> {
        let entry = Entry::of(
            "code-host.recent_tags",
            vec![("first", as_number(first.get()))],
        );
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_recent_tags(s, h, first.get())),
            |t| {
                at_most(t.items.len(), first.get())?;
                from::took_tag(t)
            },
        )
    }

    fn resolve_tag(&mut self, name: &TagName) -> Got<CommitId> {
        let entry = Entry::of(
            "code-host.resolve_tag",
            vec![("name", as_text(name.as_str()))],
        )
        .with(Some(words::tag_ref(name)));
        let name = name.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_resolve_tag(s, h, &name)),
            commit,
        )
    }

    fn releases(&mut self, bound: Bound) -> Got<Whole<Release>> {
        let entry = Entry::of(
            "code-host.releases",
            vec![("bound", as_number(bound.get()))],
        );
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_releases(s, h, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::release)
            },
        )
    }

    fn recent_releases(&mut self, first: NonZeroU32) -> Got<Took<Release>> {
        let entry = Entry::of(
            "code-host.recent_releases",
            vec![("first", as_number(first.get()))],
        );
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_recent_releases(s, h, first.get())),
            |t| {
                at_most(t.items.len(), first.get())?;
                from::took_release(t)
            },
        )
    }

    fn latest_release(&mut self) -> Got<Option<Release>> {
        let entry = Entry::of("code-host.latest_release", vec![]);
        self.0.ask(
            &entry,
            Box::new(|g, s, h| g.code_host().call_latest_release(s, h)),
            |r| r.map(from::release).transpose(),
        )
    }

    fn release(&mut self, tag: &TagName) -> Got<Release> {
        let entry = Entry::of("code-host.release", vec![("tag", as_text(tag.as_str()))]);
        let tag = tag.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_release(s, h, &tag)),
            from::release,
        )
    }

    /// A sink (10.2): the adapter answers the request that fetches the
    /// release file, and the shim sends it and writes the answer into
    /// `into`, at most `limit` bytes (`Handle::sink`).
    fn download(
        &mut self,
        tag: &TagName,
        file: &FileName,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> Did {
        let entry = Entry::of(
            "code-host.download",
            vec![
                ("tag", as_text(tag.as_str())),
                ("file", as_text(file.as_str())),
                ("limit", as_number(limit)),
            ],
        );
        let tag = tag.as_str().to_string();
        let file = file.as_str().to_string();
        let most = limit.to_string();
        let req = self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_download(s, h, &tag, &file, &most)),
            Ok,
        )?;
        self.0.sink(&entry, req, limit, into)
    }

    /// A sink, as `download`: the request that fetches the tarball.
    fn archive(&mut self, at: &CommitId, limit: u64, into: &mut dyn std::io::Write) -> Did {
        let entry = Entry::of(
            "code-host.archive",
            vec![("at", as_text(at.as_str())), ("limit", as_number(limit))],
        );
        let at = at.as_str().to_string();
        let most = limit.to_string();
        let req = self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_archive(s, h, &at, &most)),
            Ok,
        )?;
        self.0.sink(&entry, req, limit, into)
    }

    fn changed(&mut self, since: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
        let entry = Entry::of(
            "code-host.changed",
            vec![(
                "since",
                since.map(|v| v.as_str().to_string()).into_iter().collect(),
            )],
        );
        let since = since.map(|t| t.as_str().to_string());
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_changed(s, h, since.as_ref())),
            |(changed, token)| Ok((changed, ChangeToken::new(token))),
        )
    }

    fn delta(&mut self, from_: Option<&Cursor>, bound: Bound) -> Got<ChangeDelta> {
        let entry = Entry::of(
            "code-host.delta",
            vec![
                (
                    "from",
                    from_.map(|v| v.as_str().to_string()).into_iter().collect(),
                ),
                ("bound", as_number(bound.get())),
            ],
        );
        let cursor = from_.map(|c| c.as_str().to_string());
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_delta(s, h, cursor.as_ref(), bound.get())),
            |d| {
                at_most(
                    d.changes.len().saturating_add(d.comments.len()),
                    bound.get(),
                )?;
                from::change_delta(d)
            },
        )
    }

    /// The URL alone crosses: the credential is the host's to fill
    /// (10.2), and no secret crosses into the adapter, so the remote
    /// answered here holds none. The host of the URL must be one the site
    /// names before the answer leaves the host: the credential is the
    /// site's, and the remote is read with it, so a URL of another host
    /// answers the refusal outcome and crosses nowhere. A push remote of a
    /// pinned handle confirms the project's id first, once, as a write
    /// handle's first write does.
    fn remote(&mut self, access: Access) -> Got<Remote> {
        let entry = Entry::of("code-host.remote", vec![]);
        if let (Access::Push, Some(id)) = (access, self.1.clone()) {
            if !self.0.confirmed.get() {
                let facts = self.facts();
                self.0.held(&id, facts)?;
            }
        }
        let access = to::access(access);
        let remote = self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_remote(s, h, access)),
            |url| from::git_remote(url).map(Remote::new),
        )?;
        let hosts = self.0.remote_hosts();
        if !remote_holds(&hosts, remote.url.as_str()) {
            return Err(refuse_remote(
                &hosts,
                remote.url.as_str(),
                &mut std::io::stderr(),
            ));
        }
        Ok(remote)
    }
}

/// The words the host says when it refuses a remote on a port.
const REMOTE_PORT: &str =
    "the code host remote names a port other than the default, which is not supported";

/// The refusal of a remote that does not hold. A remote the grammar reads
/// with a port other than the default, which would hold on the site's
/// hosts without it, is refused for the port alone, because an origin names
/// no port, so the host says that on `out`; any other is refused unsaid.
fn refuse_remote(hosts: &[String], text: &str, out: &mut dyn std::io::Write) -> Outcome {
    let port_alone = remote_authority(text).is_some_and(|authority| {
        authority.split_once(':').is_some_and(|(host, port)| {
            port.parse::<u32>().is_ok_and(|port| port != 443)
                && remote_holds(hosts, &format!("https://{host}/r"))
        })
    });
    if port_alone {
        let _ = writeln!(out, "tehas-adapter: {REMOTE_PORT}; the remote is refused");
    }
    Outcome::Refused(Refusal::Invalid)
}

/// A code host write handle over the adapter's `code-host-writes`
/// resource, beside the read handle of the same actor and caller, as the
/// tickets write handle stands beside its reads (10.2, Q-12).
struct CodeHostWritesHandle<T: 'static> {
    writes: Handle<T>,
    reads: CodeHostHandle<T>,
}

impl<T: Given + Send + 'static> Reports for CodeHostWritesHandle<T> {
    fn take_reports(&mut self) -> Vec<Report> {
        let mut reports = self.reads.take_reports();
        reports.extend(self.writes.reports(Box::new(|g, s, h| {
            g.code_host_writes().call_take_reports(s, h).map(Ok)
        })));
        reports
    }
}

impl<T: Given + Send + 'static> Cites for CodeHostWritesHandle<T> {
    fn cite(&self, what: &Cite) -> String {
        self.reads.cite(what)
    }

    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.reads.link(what)
    }
}

impl<T: Http + Given + Send + 'static> CodeHost for CodeHostWritesHandle<T> {
    fn facts(&mut self) -> Got<Facts> {
        self.reads.facts()
    }

    fn branch(&mut self, name: &Branch) -> Got<Option<CommitId>> {
        self.reads.branch(name)
    }

    fn compare(&mut self, base: &CommitId, head: &CommitId) -> Got<Compared> {
        self.reads.compare(base, head)
    }

    fn file(&mut self, path: &RepoPath, at: &Rev, limit: u64) -> Got<Vec<u8>> {
        self.reads.file(path, at, limit)
    }

    fn changes(&mut self, filter: &ChangeFilter, bound: Bound) -> Got<Whole<ChangeDigest>> {
        self.reads.changes(filter, bound)
    }

    fn change(&mut self, no: ChangeNo, bound: Bound) -> Got<Change> {
        self.reads.change(no, bound)
    }

    fn changed_files(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<ChangedFile>> {
        self.reads.changed_files(no, bound)
    }

    fn activity(&mut self, no: ChangeNo, window: Window) -> Got<Took<ChangeEvent>> {
        self.reads.activity(no, window)
    }

    fn reviews(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<ChangeReview>> {
        self.reads.reviews(no, bound)
    }

    fn review_comments(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<ReviewComment>> {
        self.reads.review_comments(no, bound)
    }

    fn conversation(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<Comment>> {
        self.reads.conversation(no, bound)
    }

    fn may_write(&mut self, who: &Login) -> Got<bool> {
        self.reads.may_write(who)
    }

    fn checks(&mut self, at: &CommitId, name: Option<&str>) -> Got<Checks> {
        self.reads.checks(at, name)
    }

    fn branch_checks(
        &mut self,
        branch: &Branch,
        name: Option<&str>,
    ) -> Got<Option<(CommitId, Checks)>> {
        self.reads.branch_checks(branch, name)
    }

    fn tags(&mut self, bound: Bound) -> Got<Whole<Tag>> {
        self.reads.tags(bound)
    }

    fn recent_tags(&mut self, first: NonZeroU32) -> Got<Took<Tag>> {
        self.reads.recent_tags(first)
    }

    fn resolve_tag(&mut self, name: &TagName) -> Got<CommitId> {
        self.reads.resolve_tag(name)
    }

    fn releases(&mut self, bound: Bound) -> Got<Whole<Release>> {
        self.reads.releases(bound)
    }

    fn recent_releases(&mut self, first: NonZeroU32) -> Got<Took<Release>> {
        self.reads.recent_releases(first)
    }

    fn latest_release(&mut self) -> Got<Option<Release>> {
        self.reads.latest_release()
    }

    fn release(&mut self, tag: &TagName) -> Got<Release> {
        self.reads.release(tag)
    }

    fn download(
        &mut self,
        tag: &TagName,
        file: &FileName,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> Did {
        self.reads.download(tag, file, limit, into)
    }

    fn archive(&mut self, at: &CommitId, limit: u64, into: &mut dyn std::io::Write) -> Did {
        self.reads.archive(at, limit, into)
    }

    fn changed(&mut self, since: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
        self.reads.changed(since)
    }

    fn delta(&mut self, from_: Option<&Cursor>, bound: Bound) -> Got<ChangeDelta> {
        self.reads.delta(from_, bound)
    }

    /// A push remote is held to the write handle's own pin.
    fn remote(&mut self, access: Access) -> Got<Remote> {
        if access == Access::Push {
            self.writes.confirm()?;
        }
        self.reads.remote(access)
    }
}

impl<T: Http + Given + Send + 'static> CodeHostWrites for CodeHostWritesHandle<T> {
    fn open_change(&mut self, new: &NewChange) -> Got<Posted<ChangeNo>> {
        let entry = Entry::of("code-host-writes.open_change", vec![]);
        let new = to::new_change(new);
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host_writes().call_open_change(s, h, &new)),
            from::posted_change_no,
        )
    }

    fn edit_change(
        &mut self,
        no: ChangeNo,
        title: Option<&str>,
        body: Option<&str>,
        markers: &MarkerEdit,
    ) -> Got<WebLink> {
        let entry = Entry::of(
            "code-host-writes.edit_change",
            vec![
                ("no", as_number(no.get())),
                ("title", title.map(str::to_string).into_iter().collect()),
                ("body", body.map(str::to_string).into_iter().collect()),
            ],
        );
        let no = no.get().to_string();
        let title = title.map(str::to_string);
        let body = body.map(str::to_string);
        let markers = to::marker_edit(markers);
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.code_host_writes().call_edit_change(
                    s,
                    h,
                    &no,
                    title.as_deref(),
                    body.as_deref(),
                    &markers,
                )
            }),
            from::web_link,
        )
    }

    fn mark_change(&mut self, no: ChangeNo, mark: &Mark) -> Did {
        let entry = Entry::of(
            "code-host-writes.mark_change",
            vec![("no", as_number(no.get()))],
        );
        let no = no.get().to_string();
        let mark = to::mark(mark);
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host_writes().call_mark_change(s, h, &no, &mark)),
            Ok,
        )
    }

    fn unmark_change(&mut self, no: ChangeNo, mark: &Mark) -> Did {
        let entry = Entry::of(
            "code-host-writes.unmark_change",
            vec![("no", as_number(no.get()))],
        );
        let no = no.get().to_string();
        let mark = to::mark(mark);
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host_writes().call_unmark_change(s, h, &no, &mark)),
            Ok,
        )
    }

    fn comment_change(
        &mut self,
        no: ChangeNo,
        body: &str,
        markers: &[Marker],
    ) -> Got<Posted<CommentId>> {
        let entry = Entry::of(
            "code-host-writes.comment_change",
            vec![("no", as_number(no.get())), ("body", as_text(body))],
        );
        let no = no.get().to_string();
        let body = body.to_string();
        let markers: Vec<w::Marker> = markers.iter().map(to::marker).collect();
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.code_host_writes()
                    .call_comment_change(s, h, &no, &body, &markers)
            }),
            from::posted_comment_id,
        )
    }

    fn close_change(&mut self, no: ChangeNo) -> Did {
        let entry = Entry::of(
            "code-host-writes.close_change",
            vec![("no", as_number(no.get()))],
        );
        let no = no.get().to_string();
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host_writes().call_close_change(s, h, &no)),
            Ok,
        )
    }

    fn merge(&mut self, no: ChangeNo, head: &CommitId, how: MergeHow) -> Did {
        let entry = Entry::of(
            "code-host-writes.merge",
            vec![
                ("no", as_number(no.get())),
                ("head", as_text(head.as_str())),
            ],
        );
        let no = no.get().to_string();
        let head = head.as_str().to_string();
        let how = to::merge_how(how);
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host_writes().call_merge(s, h, &no, &head, how)),
            Ok,
        )
    }

    /// The proposal's files are given for the call alone (`Handle::given`).
    /// The answer of a proposal that never started, one given a file not
    /// whole, or whose answer did not read: nothing applied, stopped at its
    /// first part, the branch.
    fn propose(
        &mut self,
        p: &Proposal,
        files: &dyn Blobs,
    ) -> Result<Proposed, Applied<ProposalPart>> {
        let entry = Entry::of("code-host-writes.propose", vec![]);
        let stopped = |why: Outcome| {
            let mut out = Applied::default();
            out.stopped = Some((ProposalPart::Branch, why));
            out
        };
        past(self.writes.until).map_err(stopped)?;
        self.writes.confirm().map_err(stopped)?;
        let sums: Vec<&Sum> = p.files.iter().map(|(_, sum)| sum).collect();
        let proposal = to::proposal(p);
        match self
            .writes
            .given(
                &entry,
                &sums,
                files,
                Box::new(move |g, s, h| g.code_host_writes().call_propose(s, h, &proposal).map(Ok)),
            )
            .map_err(stopped)?
        {
            Ok(Ok(Ok(proposed))) => from::proposed(proposed).map_err(stopped),
            Ok(Ok(Err(applied))) => {
                from::applied_proposal_part(applied).map_or_else(|o| Err(stopped(o)), Err)
            }
            // The method answers no outcome; an answer that carries one
            // does not read.
            Ok(Err(_)) => Err(stopped(from::MALFORMED)),
            Err(fault) => Err(stopped(self.writes.failed_at(&fault))),
        }
    }

    fn tag(&mut self, name: &TagName, at: &CommitId) -> Did {
        let entry = Entry::of(
            "code-host-writes.tag",
            vec![
                ("name", as_text(name.as_str())),
                ("at", as_text(at.as_str())),
            ],
        );
        let name = name.as_str().to_string();
        let at = at.as_str().to_string();
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host_writes().call_tag(s, h, &name, &at)),
            Ok,
        )
    }

    fn set_status(&mut self, at: &CommitId, status: &Status) -> Did {
        let entry = Entry::of(
            "code-host-writes.set_status",
            vec![("at", as_text(at.as_str()))],
        );
        let at = at.as_str().to_string();
        let status = to::status(status);
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host_writes().call_set_status(s, h, &at, &status)),
            Ok,
        )
    }

    fn new_release(&mut self, new: &NewRelease) -> Got<Posted<ReleaseId>> {
        let entry = Entry::of("code-host-writes.new_release", vec![]);
        let new = to::new_release(new);
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host_writes().call_new_release(s, h, &new)),
            from::posted_release_id,
        )
    }

    /// The file is given for the call alone (`Handle::given`); one not
    /// given whole is refused before the adapter is asked.
    fn upload(
        &mut self,
        release: &ReleaseId,
        name: &FileName,
        file: &Sum,
        files: &dyn Blobs,
    ) -> Did {
        let entry = Entry::of(
            "code-host-writes.upload",
            vec![
                ("release", as_text(release.as_str())),
                ("name", as_text(name.as_str())),
            ],
        );
        past(self.writes.until)?;
        self.writes.confirm()?;
        let id = release.as_str().to_string();
        let name = name.as_str().to_string();
        let sum = to::sum(file);
        match self.writes.given(
            &entry,
            &[file],
            files,
            Box::new(move |g, s, h| g.code_host_writes().call_upload(s, h, &id, &name, &sum)),
        )? {
            Ok(Ok(())) => Ok(()),
            Ok(Err(o)) => Err(from::outcome(o)),
            Err(fault) => Err(self.writes.failed_at(&fault)),
        }
    }

    fn publish_release(&mut self, release: &ReleaseId) -> Did {
        let entry = Entry::of(
            "code-host-writes.publish_release",
            vec![("release", as_text(release.as_str()))],
        );
        let id = release.as_str().to_string();
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host_writes().call_publish_release(s, h, &id)),
            Ok,
        )
    }
}

/// The kind of a wire event: its variant names it, as `Happened::kind`
/// does of a read one. Total, so the windows can count the history before
/// any event is read.
fn wire_kind(what: &w::Happened) -> HappenedKind {
    match what {
        w::Happened::Marked(_) => HappenedKind::Marked,
        w::Happened::Unmarked(_) => HappenedKind::Unmarked,
        w::Happened::Kind(_) => HappenedKind::Kind,
        w::Happened::Priority(_) => HappenedKind::Priority,
        w::Happened::BlockerAdded(_) => HappenedKind::BlockerAdded,
        w::Happened::BlockerRemoved(_) => HappenedKind::BlockerRemoved,
        w::Happened::Assigned(_) => HappenedKind::Assigned,
        w::Happened::Unassigned(_) => HappenedKind::Unassigned,
        w::Happened::Targeted(_) => HappenedKind::Targeted,
        w::Happened::Retitled(_) => HappenedKind::Retitled,
        w::Happened::Closed(_) => HappenedKind::Closed,
        w::Happened::Reopened => HappenedKind::Reopened,
        w::Happened::Unknown => HappenedKind::Unknown,
    }
}

/// A served board's wire item held to the windows its ask named, as the
/// tickets, blueprints and code host handles hold the same lists: its
/// notes, and each blueprint's comments, to the depth's; its history to
/// each kind's window where the ask names any (an event of a kind it does
/// not name is past its window of none), else to `BoardAsk.history` or the
/// depth's; its changes to the changes window. Held on the wire, before
/// the item is read: one past a window is `Unread(Cut)` whether or not it
/// reads, and one within every window that does not read is
/// `Unread(Malformed)`.
fn item_within(item: &w::WorkItem, ask: &BoardAsk) -> Got<()> {
    let notes = ask.depth.notes();
    taken(item.notes.items.len(), item.notes.more, notes)?;
    for b in &item.blueprints {
        taken(b.comments.items.len(), b.comments.more, notes)?;
    }
    let history = &item.ticket.history;
    if ask.history_by_kind.is_empty() {
        taken(
            history.items.len(),
            history.more,
            ask.history.or(ask.depth.history()),
        )?;
    } else {
        // A kind named again is read by its first window alone.
        let window_of = |kind: HappenedKind| {
            ask.history_by_kind
                .iter()
                .find(|(k, _)| *k == kind)
                .map(|(_, w)| *w)
        };
        if history
            .items
            .iter()
            .any(|e| window_of(wire_kind(&e.what)).is_none())
        {
            return Err(CUT);
        }
        let mut whole = true;
        for (kind, asked) in &ask.history_by_kind {
            let window = window_of(*kind).unwrap_or(*asked);
            let of_kind = history.items.iter().filter(|e| wire_kind(&e.what) == *kind);
            at_most(of_kind.count(), most(window))?;
            whole &= matches!(window, Window::Whole(_));
        }
        // Each window read whole holds every event of its kind.
        if whole && history.more {
            return Err(CUT);
        }
    }
    taken(
        item.changes.items.len(),
        item.changes.more,
        ask.changes.map(|(_, window)| window),
    )
}

/// A served board's wire change item held to the change ask, as the code
/// host handle holds the same lists: its files to the bound of files, its
/// siblings to the bound of siblings, the change itself counted where it
/// is open, its activity to the window of activity. A list not asked holds
/// none: its closing blueprints none where the ask does not ask for them,
/// whole where it does. Held on the wire, before the item is read: one
/// past the ask is `Unread(Cut)` whether or not it reads, and one within
/// every bound that does not read is `Unread(Malformed)`.
fn change_within(item: &w::ChangeItem, ask: &ChangeAsk) -> Got<()> {
    let files = item.files.as_ref().map_or(0, |f| f.len());
    at_most(files, ask.files.map_or(0, Bound::get))?;
    if !ask.closing && !item.closing.is_empty() {
        return Err(CUT);
    }
    let itself = u32::from(matches!(item.change.state, w::ChangeState::Open));
    let siblings = ask.siblings.map_or(0, |b| b.get() - itself);
    at_most(item.siblings.len(), siblings)?;
    match &item.activity {
        Some(t) => taken(t.items.len(), t.more, ask.activity),
        None => Ok(()),
    }
}

/// Each item of a served per item read held to its windows on the wire,
/// before any item is read: one that breaks a window answers
/// `Unread(Cut)`, whether or not it reads, as one past its bound does.
fn items_within(items: &mut [(w::TicketKey, Result<w::WorkItem, w::Outcome>)], ask: &BoardAsk) {
    for (_, item) in items {
        if let Ok(i) = item {
            if item_within(i, ask).is_err() {
                *item = Err(w::Outcome::Unread(w::Unread::Cut));
            }
        }
    }
}

/// A board handle over the adapter's `board` resource, which the adapter
/// serves itself. Each list answer is held to the bound asked, and each
/// item to the windows the ask named on the wire, before it is read: an
/// item past a window fails as `Unread(Cut)` whether or not it reads, and
/// one within every window that does not read fails alone, as one past its
/// bound does.
struct BoardHandle<T: 'static>(Handle<T>);

impl<T: Given + Send + 'static> Reports for BoardHandle<T> {
    fn take_reports(&mut self) -> Vec<Report> {
        self.0.reports(Box::new(|g, s, h| {
            g.board().call_take_reports(s, h).map(Ok)
        }))
    }
}

impl<T: Given + Send + 'static> Board for BoardHandle<T> {
    fn open_work(&mut self, ask: &BoardAsk, bound: Bound) -> Got<OpenWork> {
        let entry = Entry::of("board.open_work", vec![("bound", as_number(bound.get()))])
            .with(words::board_ask(ask));
        let held = ask;
        let ask = to::board_ask(ask);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.board().call_open_work(s, h, &ask, bound.get())),
            |mut o| {
                at_most(o.items.len(), bound.get())?;
                items_within(&mut o.items, held);
                from::open_work(o)
            },
        )
    }

    fn work_item(&mut self, key: &TicketKey, ask: &BoardAsk) -> Got<WorkItem> {
        let entry =
            Entry::of("board.work_item", vec![("key", as_key(key))]).with(words::board_ask(ask));
        let held = ask;
        let key = to::ticket_key(key);
        let ask = to::board_ask(ask);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.board().call_work_item(s, h, &key, &ask)),
            |i| {
                item_within(&i, held)?;
                from::work_item(i)
            },
        )
    }

    fn closed_work(
        &mut self,
        ask: &BoardAsk,
        since: At,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        let entry = Entry::of(
            "board.closed_work",
            vec![
                ("since", as_datetime(since)),
                ("bound", as_number(bound.get())),
            ],
        )
        .with(words::board_ask(ask));
        let held = ask;
        let ask = to::board_ask(ask);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| {
                g.board()
                    .call_closed_work(s, h, &ask, since.secs(), bound.get())
            }),
            |mut l| {
                at_most(l.len(), bound.get())?;
                items_within(&mut l, held);
                from::work_items(l)
            },
        )
    }

    fn target_work(
        &mut self,
        ask: &BoardAsk,
        target: &TargetId,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        let entry = Entry::of(
            "board.target_work",
            vec![
                ("target", as_text(target.as_str())),
                ("bound", as_number(bound.get())),
            ],
        );
        let held = ask;
        let ask = to::board_ask(ask);
        let target = target.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.board().call_target_work(s, h, &ask, &target, bound.get())),
            |mut l| {
                at_most(l.len(), bound.get())?;
                items_within(&mut l, held);
                from::work_items(l)
            },
        )
    }

    /// One change past a window fails the read, whether or not it reads,
    /// as one past its bound of files does (`ChangeAsk.files`): the list
    /// has no answer per item.
    fn open_changes(&mut self, ask: &ChangeAsk, bound: Bound) -> Got<Whole<ChangeItem>> {
        let entry = Entry::of(
            "board.open_changes",
            vec![("bound", as_number(bound.get()))],
        )
        .with(words::change_ask(ask));
        let held = ask;
        let ask = to::change_ask(ask);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.board().call_open_changes(s, h, &ask, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                for item in &l {
                    change_within(item, held)?;
                }
                from::whole(l, from::change_item)
            },
        )
    }

    fn as_blockers(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Blocker>)> {
        let entry = Entry::of(
            "board.as_blockers",
            vec![(
                "numbers",
                numbers.iter().map(|n| n.get().to_string()).collect(),
            )],
        );
        let asked: Vec<String> = numbers.iter().map(|n| n.get().to_string()).collect();
        self.0.each(
            &entry,
            numbers,
            Box::new(move |g, s, h| g.board().call_as_blockers(s, h, &asked).map(Ok)),
            |(n, blocker)| {
                Ok((
                    from::nonzero(&n)?,
                    blocker.map_err(from::outcome).and_then(from::blocker),
                ))
            },
        )
    }
}

/// The rule that holds a remote's URL to the site's hosts, on its own: the
/// forms a remote may take, and the forms the gate's origin rule will not
/// name, judged as the gate judges them. And the cap of a served call,
/// held to the poll's bound less one margin.
#[cfg(test)]
mod laws {
    use super::{
        cap, own_comment, refuse_remote, remote_authority, remote_holds, secs, Outcome, Refusal,
        MARGIN, POLL_BOUND, REMOTE_PORT, SERVED_CALL_CAP,
    };
    use std::num::NonZeroU64;
    use tehas_ports as p;

    fn comment_by(author: Option<(p::AccountKind, &str)>) -> p::Got<p::Comment> {
        let mut c = p::Comment::new(
            p::CommentId::new("c1"),
            p::At::new(0),
            p::Revision::new("r1"),
            p::WebLink::new("https://example.com/c1").unwrap(),
        );
        c.author = author.map(|(kind, id)| {
            let mut a = p::Account::new(p::Realm::CodeHost, p::Login::new("tehas-bot"), kind);
            a.id = Some(p::AccountId::new(id));
            a
        });
        Ok(c)
    }

    const BOT: Option<NonZeroU64> = NonZeroU64::new(42);

    #[test]
    fn its_own_comment_is_the_factorys_with_the_bot_id() {
        let bot = BOT.unwrap();
        let own = comment_by(Some((p::AccountKind::Ours, "42")));
        assert_eq!(own_comment(own, bot), Ok(()));
    }

    #[test]
    fn a_comment_with_no_author_is_not_its_own() {
        let bot = BOT.unwrap();
        assert_eq!(own_comment(comment_by(None), bot), Err(Outcome::Forbidden));
    }

    #[test]
    fn a_comment_of_another_author_is_not_its_own() {
        let bot = BOT.unwrap();
        for (kind, id) in [
            (p::AccountKind::Bot, "42"),
            (p::AccountKind::Bot, "43"),
            (p::AccountKind::Person, "42"),
            (p::AccountKind::Unknown, "42"),
            (p::AccountKind::Ours, "43"),
        ] {
            let other = comment_by(Some((kind, id)));
            assert_eq!(
                own_comment(other, bot),
                Err(Outcome::Forbidden),
                "{kind:?} {id}"
            );
        }
    }

    #[test]
    fn a_failed_read_of_the_comment_is_its_own_outcome() {
        let bot = BOT.unwrap();
        let malformed = Outcome::Unread(p::Unread::Malformed);
        assert_eq!(own_comment(Err(malformed.clone()), bot), Err(malformed));
    }

    /// The values are written here, not read from the constants, so a
    /// change of a constant fails the law: spec 10.9 fixes the poll's
    /// bound at 30 seconds and one margin at each hop, and a cap of the
    /// whole poll bound leaves no margin for the way in.
    #[test]
    fn the_cap_of_a_served_call_is_the_poll_bound_less_one_margin() {
        assert_eq!(POLL_BOUND, 30, "the poll's fixed deadline (10.9)");
        assert_eq!(MARGIN, 1, "one margin at each hop (10.9)");
        assert_eq!(SERVED_CALL_CAP, 29, "the cap keeps one margin of the poll");
        assert_eq!(SERVED_CALL_CAP, POLL_BOUND - MARGIN);
        let before = secs();
        let end = cap(None).secs();
        let after = secs();
        assert!(
            end >= before + 29 && end <= after + 29,
            "a call with no deadline of its own ends 29 seconds on: {} past now",
            end - before
        );
    }

    fn hosts(names: &[&str]) -> Vec<String> {
        names.iter().map(|h| (*h).to_string()).collect()
    }

    #[test]
    fn a_remote_of_an_allowed_host_holds() {
        let allowed = hosts(&["good.example", "github.com"]);
        for text in [
            "https://good.example/tehas-app/tehas-factory.git",
            "https://GOOD.example/tehas-app/tehas-factory.git",
            "https://good.example:443/tehas-app/tehas-factory.git",
            "ssh://git@good.example/tehas-app/tehas-factory.git",
            "ssh://good.example/tehas-app/tehas-factory.git",
            "ssh://git@GOOD.example/tehas-app/tehas-factory.git",
            "ssh://git@good.example/o/p.git",
            "git@good.example:tehas-app/tehas-factory.git",
            "https://github.com/o/p.git",
            "ssh://git@github.com/o/p.git",
            "git@github.com:o/p.git",
            "https://github.com:443/o/p.git",
            "ssh://git@github.com:443/o/p.git",
            "https://github.com/o/p/",
            "ssh://git@github.com/o/p",
            "git@github.com:p.git",
            "git@github.com:22/r",
            "ssh://git.user_1@github.com/o.x/p_y-z.git",
        ] {
            assert!(remote_holds(&allowed, text), "the rule refused {text}");
        }
    }

    #[test]
    fn a_remote_the_gate_would_not_name_does_not_hold() {
        let allowed = hosts(&["good.example"]);
        for text in [
            "https://evil.example/tehas-app/tehas-factory.git",
            "https://user@good.example/tehas-app/tehas-factory.git",
            "https://good.example:8443/tehas-app/tehas-factory.git",
            "https://good.example./tehas-app/tehas-factory.git",
            "https://192.0.2.1/tehas-app/tehas-factory.git",
            "https://[::1]/tehas-app/tehas-factory.git",
            "ssh://git@evil.example/tehas-app/tehas-factory.git",
            "git@evil.example:tehas-app/tehas-factory.git",
            "ssh://evil.example/x@good.example/repo.git",
            "ssh://git@evil.example/o/p@good.example",
            "ssh://evil.example?@good.example/",
            "https://good.example\\.evil.example/o/p.git",
            "ssh://evil.example#@good.example/r",
            "ssh://git@good.example@evil.example/r",
            "ssh://good.example%2f@evil.example/r",
            "ssh://git@good.example\\@evil.example/r",
            "ssh://@/r",
            "ssh:///r",
            "https://",
            "git@good.example@evil.example:o/p",
            "git@evil.example/x@good.example:o/p",
            "@good.example:o/p",
            "git@good.example:",
            "git@:o/p",
            "ssh://git@good.example#@evil.example/r",
            "ssh://git@good.example?@evil.example/r",
            "ssh://good.example#x@evil.example/r",
            "ssh://good.example?x@evil.example/r",
            "ssh://-oProxyCommand=x@good.example/r",
            "ssh://-good.example/r",
            "ssh://git@-good.example/r",
            "ssh://git@good.example#/r",
            "ssh://good.example?/r",
            "git@good.example#@evil.example:o/p",
            "git@good.example?@evil.example:o/p",
            "git@good.example#:o/p",
            "git@-good.example:o/p",
            "-git@good.example:o/p",
            "not a remote at all",
            "",
            // `@[` in the path: git takes the bracketed text as the host.
            "git@good.example:o/@[evil.example]:p",
            "ssh://git@good.example/@[evil.example]/r",
            "ssh://git@good.example/%40%5Bevil.example%5D/r",
            "ssh://good.example/x@[evil.example]/r",
            "user@evil.example@good.example:o/p",
            "ssh://user:pass@good.example/r",
            "ssh://git@good.example:/r",
            "ssh://git@good.example:22/r",
            "ssh://git@[good.example]/r",
            "git@[good.example]:o/p",
            "good.example:o/p",
            "https://good.example",
            "https://good.example/",
        ] {
            assert!(!remote_holds(&allowed, text), "the rule let {text} through");
        }
    }

    fn refused(hosts: &[String], text: &str) -> String {
        let mut out = Vec::new();
        assert_eq!(
            refuse_remote(hosts, text, &mut out),
            Outcome::Refused(Refusal::Invalid),
            "{text} is refused as invalid"
        );
        String::from_utf8(out).expect("the words are text")
    }

    /// A remote on a port other than the default, on a host the site
    /// names, is refused, and the host says why; any other refused remote,
    /// a host the site does not name with a port among them, is refused as
    /// before, unsaid.
    #[test]
    fn a_remote_on_a_port_is_refused_with_its_reason() {
        let allowed = hosts(&["ghe.example", "github.com"]);
        for text in [
            "https://ghe.example:8443/o/r.git",
            "ssh://git@ghe.example:2222/o/r.git",
            "ssh://git@github.com:22/o/r",
            "https://ghe.example:65536/o/r.git",
        ] {
            assert!(!remote_holds(&allowed, text), "the rule let {text} through");
            let said = refused(&allowed, text);
            assert!(
                said.contains(REMOTE_PORT),
                "the refusal of {text} says why: {said:?}"
            );
        }
        assert_eq!(
            REMOTE_PORT,
            "the code host remote names a port other than the default, which is not supported"
        );
        for text in [
            "https://evil.example/o/r.git",
            "git@evil.example:o/r.git",
            "https://user@ghe.example/o/r.git",
            "https://evil.example:8443/o/r.git",
            "ssh://git@evil.example:2222/o/r",
            "ssh://git@evil.example:22/o/r",
        ] {
            assert!(!remote_holds(&allowed, text), "the rule let {text} through");
            assert_eq!(refused(&allowed, text), "", "{text} is refused unsaid");
        }
    }

    /// The grammar reads the host and port it holds, lower cased, and the
    /// gate's rule judges them; a port is kept for that rule to judge.
    #[test]
    fn a_remote_in_the_grammar_names_its_host_and_port() {
        for (text, host) in [
            ("https://Good.Example/o/p.git", "good.example"),
            ("https://good.example:8443/o/p.git", "good.example:8443"),
            ("ssh://git@GOOD.example:2222/o/p", "good.example:2222"),
            ("ssh://good.example/o/p.git/", "good.example"),
            ("git@Good.Example:o/p.git", "good.example"),
            ("git@good.example:22/r", "good.example"),
            ("ssh://git@192.0.2.1/r", "192.0.2.1"),
        ] {
            assert_eq!(remote_authority(text).as_deref(), Some(host), "{text}");
        }
    }

    fn none_of(rule: &str, texts: &[&str]) {
        for text in texts {
            assert_eq!(remote_authority(text), None, "{rule}: {text} names a host");
        }
    }

    #[test]
    fn a_character_outside_a_part_names_no_host() {
        let mut texts = Vec::new();
        for c in [
            "@", "[", "]", "%", "?", "#", "\\", ":", "~", " ", "\t", "\n", "\u{0}", "\u{7f}", "=",
            "+", "!", "$", "'", "\"", ";", ",", "*", "é",
        ] {
            texts.push(format!("https://good.example/o{c}x/p.git"));
            texts.push(format!("https://good{c}x.example/o/p.git"));
            texts.push(format!("ssh://git{c}x@good.example/o/p.git"));
            texts.push(format!("ssh://git@good{c}x.example/o/p.git"));
            texts.push(format!("ssh://git@good.example/o{c}x/p.git"));
            texts.push(format!("git{c}x@good.example:o/p.git"));
            texts.push(format!("git@good{c}x.example:o/p.git"));
            texts.push(format!("git@good.example:o{c}x/p.git"));
            texts.push(format!("git@good.example:o/p.git{c}"));
        }
        texts.extend(
            [
                "ssh://git@good.example:22x/r",
                "ssh://git@good.example:123456/r",
                "ssh://git@.good.example/r",
                "git@.good.example:o/p",
                "https://good.example/o//p.git",
                "git@good.example:/o/p.git",
                "git@good.example:~o/p.git",
                "ssh://git@good.example/~o/p.git",
                "ssh://git@good.example//o/p.git",
                "ssh://git@[::1]/r",
                "ssh://git@::1/r",
                "file:///o/p.git",
                "http://good.example/o/p.git",
                "git://good.example/o/p.git",
                "ssh:/good.example/o/p.git",
                "SSH://good.example/o/p.git",
            ]
            .map(String::from),
        );
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        none_of("a character outside a part", &texts);
    }

    #[test]
    fn a_second_at_sign_names_no_host() {
        none_of(
            "a second at sign",
            &[
                "ssh://git@good.example@evil.example/r",
                "ssh://git@good.example/@evil.example/r",
                "ssh://good.example/x@evil.example/r",
                "git@good.example@evil.example:o/p",
                "user@evil.example@good.example:o/p",
                "git@good.example:o/@evil.example",
                "https://good.example/o/p@evil.example",
                "git@@good.example:o/p",
            ],
        );
    }

    #[test]
    fn a_dot_dot_segment_names_no_host() {
        none_of(
            "a dot dot segment",
            &[
                "https://good.example/../p.git",
                "https://good.example/o/..",
                "ssh://git@good.example/o/../p.git",
                "ssh://git@good.example/../",
                "git@good.example:../p.git",
                "git@good.example:o/../../p",
                "git@good.example:./p",
                "git@good.example:..",
            ],
        );
    }

    #[test]
    fn a_remote_ssh_would_read_as_an_option_names_no_host() {
        none_of(
            "a leading dash",
            &[
                "https://-good.example/o/p.git",
                "https://good.example/-o/p.git",
                "https://good.example/o/-p.git",
                "ssh://-good.example/r",
                "ssh://git@-good.example/r",
                "ssh://-git@good.example/r",
                "ssh://git@good.example/-oProxyCommand",
                "ssh://git@good.example/o/-p",
                "git@-good.example:o/p",
                "-git@good.example:o/p",
                "git@good.example:-oProxyCommand",
                "git@good.example:o/-p",
            ],
        );
    }

    #[test]
    fn a_percent_anywhere_names_no_host() {
        none_of(
            "a percent",
            &[
                "https://good.example/o%2Fp.git",
                "https://good%2eexample/o/p.git",
                "ssh://git@good.example/%40%5Bevil.example%5D/r",
                "ssh://git@good.example%40evil.example/r",
                "ssh://git%40good.example@evil.example/r",
                "ssh://git@good.example%2d/r",
                "ssh://git@good.example:22%30/r",
                "git@good.example%40evil:o/p",
                "git%40x@good.example:o/p",
                "git@good.example:o/%40%5Bevil.example%5D",
                "git@good.example:o/p%",
            ],
        );
    }
}
