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
    ChangeFilter, ChangeItem, ChangeNo, ChangeReview, ChangeStates, ChangedFile, Checks, Cite,
    Cites, CloseReason, Closed, ClosedTicket, CodeHost, CodeHostWrites, Comment, CommentId,
    CommitId, Cursor, Depth, Did, Edit, Facts, FileName, Filed, Filter, GitRemote, Got,
    HappenedKind, Identity, InstanceWords, Item, Join, Kind, LabelNames, Links, Login, Mark,
    MarkHeld, MarkSpec, Marker, MarkerEdit, MarkerKey, MarkerKind, MergeHow, MergeWays, MeterRow,
    Named, NewBlueprint, NewChange, NewTicket, OpenWork, Outcome, Part, PartSince, Passing, Pool,
    PortName, Posted, ProjectId, ProjectName, Proposal, ProposalPart, Proposed, Realm, Refusal,
    Release, Remote, RepoPath, Report, Reports, Rev, ReviewComment, Revision, Runs, Sent, Site,
    SitePage, Standing, Step, StepPart, Sum, Tag, TagName, Target, TargetEdit, TargetId, Ticket,
    TicketDelta, TicketDigest, TicketEvent, TicketKey, TicketWrites, Tickets, Took, Unprepared,
    Unread, Untold, WebLink, Whole, Window, WithCloser, Within, WorkItem,
};
use url::Url;
use wasmtime::component::{
    Component, ComponentNamedList, Func, Instance, Lift, Linker, Lower, ResourceAny, Val,
};
use wasmtime::{ResourceLimiter, Store};

use crate::bindings;
use crate::bindings::exports::tehas::adapter::site::Guest;
use crate::bindings::tehas::adapter::http::{self as wh, Host as Http};
use crate::bindings::tehas::adapter::outcome as w;
use crate::blobs::Given;
use crate::cross::{from, to};
use crate::http::grant;

mod reads;
mod runs;
mod words;

pub use words::spelled_kind_words;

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

/// The two kinds of a batched read, told at the call: what a part that
/// fails as a whole does to the read (Decided 131).
#[derive(Clone, Copy, PartialEq)]
enum PartFails {
    /// The part answers its own keys with its word; the read stands.
    OwnKeys,
    /// Any part that fails as a whole fails the read with its word, at once.
    WholeRead,
}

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

/// The cap of one served call, in seconds (`caller::SERVED_CALL_CAP`). The
/// units pass the poll's remaining seconds in the frame's `until`, so a call
/// whose caller gave no deadline is still bounded, and one whose caller gave
/// a later one is bounded by this too. The call runs to the earlier of its
/// own time and this, in the component as in the gate, and a request inside
/// it is left time enough to end before it.
const SERVED_CALL_CAP: i64 = crate::caller::SERVED_CALL_CAP.as_secs() as i64;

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

/// The cap of one sink call, in seconds (`caller::SINK_CALL_CAP`). The
/// handle's deadline still holds: the call runs to the earlier of the two.
const SINK_CALL_CAP: i64 = crate::caller::SINK_CALL_CAP.as_secs() as i64;

/// The latest time the sink call now entering may run to: the earlier of
/// the deadline it carries and the sink's own bound.
fn sink_cap(until: Option<At>) -> At {
    let host = At::new(secs().saturating_add(SINK_CALL_CAP));
    until.map_or(host, |a| a.min(host))
}

/// The store's data that answers a sink's request: the world's host, and
/// the streaming variant a sink call is answered with. Data without a
/// gate of its own (a fake's, a test store's) takes the default: the
/// answer is read whole, held to `limit` there, and written into `into`
/// at once. The host's own data overrides it and streams its gate's 200
/// answer through the secret check as the bytes come off the wire.
pub trait Sinks: Http {
    fn request_sink(
        &mut self,
        req: wh::Outbound,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> Result<wh::Answer, wh::Error> {
        let mut answer = Http::request(self, req)?;
        if answer.status != 200 {
            return Ok(answer);
        }
        if u64::try_from(answer.body.len()).map_or(true, |n| n > limit) {
            return Err(wh::Error::TooLarge);
        }
        let body = std::mem::take(&mut answer.body);
        into.write_all(&body)
            .map_err(|_| wh::Error::Unavailable(w::Sent::Maybe))?;
        Ok(answer)
    }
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

/// The answers of every key asked when a read is one failure.
fn every<K: Clone, R>(keys: &[K], o: Outcome) -> Vec<(K, Got<R>)> {
    keys.iter().map(|k| (k.clone(), Err(o.clone()))).collect()
}

/// The answers of a call asked of each of `keys`, read, in the order of
/// `keys`: a key the answer leaves out is `Unread`, one it was not asked
/// of is dropped, and an answer that does not read is dropped too. A key
/// answered more often than it was asked is malformed: its rows may differ,
/// and none of them is known to be the one. An answer that names an
/// account `ours` fails every key (`from::batch`).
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
    let over: Vec<bool> = keys
        .iter()
        .map(|k| {
            let rows = read.iter().flatten().filter(|(key, _)| key == k).count();
            rows > 1 && rows > keys.iter().filter(|key| *key == k).count()
        })
        .collect();
    keys.iter()
        .zip(over)
        .map(|(k, over)| {
            if over {
                return (k.clone(), Err(from::MALFORMED));
            }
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
/// host, as an input that does not keep its rule does. A body past the
/// `limit` is the ports' too large: the bytes already passed on stay
/// written, and the caller throws them away with the failed call.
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

// The credential interface, `CREDENTIAL`, comes from the recipe beside
// `SITE`: the component exports it under the full name with its package
// and version, exactly as the site's exports stand under `SITE`, so the
// five credential exports are asked by the name `api/adapter/credential.wit`
// and the world's package line give together (tehas-app/tehas-factory#5179).

/// What one credential export answered, payload and all. The `app`
/// export answers the App's own facts and the `is-group` export the
/// group answer: those two are the component's to answer, and the host
/// passes them on — the fault cured here was the host throwing that
/// answer away and re-reading the facts out of the rows it had taken
/// for the other calls (tehas-app/tehas-factory#5533). The unit answer
/// stands for `mint`, `signed-in` and `app-made`, whose ends the host
/// reads from its own taken words.
#[derive(Debug, PartialEq, Eq)]
pub enum CredentialAnswer {
    /// The component's own answer of the `app` export.
    App {
        grants: Vec<(String, String)>,
        on: Vec<String>,
        here: bool,
    },
    /// The component's own answer of the `is-group` export.
    Group(bool),
    /// The unit answer of the three host-read calls.
    Unit,
}

/// The app-facts record of the `app` export, field by field: the two
/// word lists and the flag. An answer that is not this record, or a
/// list not of its shape, is one the host cannot read.
fn decode_app_facts(fields: &[(String, wasmtime::component::Val)]) -> Option<CredentialAnswer> {
    let get = |name: &str| fields.iter().find(|(k, _)| k == name).map(|(_, v)| v);
    let grants = match get("grants")? {
        wasmtime::component::Val::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let wasmtime::component::Val::Tuple(pair) = item else {
                    return None;
                };
                let [wasmtime::component::Val::String(name), wasmtime::component::Val::String(level)] =
                    pair.as_slice()
                else {
                    return None;
                };
                out.push((name.clone(), level.clone()));
            }
            out
        }
        _ => return None,
    };
    let on = match get("on")? {
        wasmtime::component::Val::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let wasmtime::component::Val::String(name) = item else {
                    return None;
                };
                out.push(name.clone());
            }
            out
        }
        _ => return None,
    };
    let here = match get("here")? {
        wasmtime::component::Val::Bool(b) => *b,
        _ => return None,
    };
    Some(CredentialAnswer::App { grants, on, here })
}

fn decode_credential_result(
    val: &wasmtime::component::Val,
) -> Result<CredentialAnswer, tehas_ports::Outcome> {
    // The five functions of `api/adapter/credential.wit` each give a
    // result. Lifted, `Val::Result` carries the one field of a result:
    // the ok half (a bool for `is-group`, the record for `app`, the
    // unit of the three host-read calls) or the err half, which is the
    // `outcome` variant, each an optional boxed value. Ask which half
    // it is, then read the value inside it: asked for a variant at the
    // top, the result was never read and every call ended unread
    // (tehas-app/tehas-factory#5533).
    let wasmtime::component::Val::Result(res) = val else {
        return Err(tehas_ports::Outcome::Unread(
            tehas_ports::Unread::Inconsistent,
        ));
    };
    match res {
        Err(outcome) => {
            let Some(wasmtime::component::Val::Variant(tag, payload)) = outcome.as_deref() else {
                return Err(tehas_ports::Outcome::Unread(
                    tehas_ports::Unread::Inconsistent,
                ));
            };
            Err(match tag.as_str() {
                "not-found" => tehas_ports::Outcome::NotFound,
                "forbidden" => tehas_ports::Outcome::Forbidden,
                "signed-out" => tehas_ports::Outcome::SignedOut,
                "conflict" => tehas_ports::Outcome::Conflict(tehas_ports::Lost::Changed),
                "refused" => tehas_ports::Outcome::Refused(refusal_of(word(payload.as_deref()))),
                "unread" => tehas_ports::Outcome::Unread(unread_of(word(payload.as_deref()))),
                "spent" => tehas_ports::Outcome::Spent {
                    pool: tehas_ports::Pool::Unknown,
                    until: tehas_ports::At::new(num(payload.as_deref(), "until")),
                },
                "unavailable" => tehas_ports::Outcome::Unavailable {
                    why: passing_of(word_of(payload.as_deref(), "why")),
                    sent: cred_sent_of(word_of(payload.as_deref(), "sent")),
                },
                _ => tehas_ports::Outcome::Unread(tehas_ports::Unread::Inconsistent),
            })
        }
        Ok(ok) => Ok(match ok.as_deref() {
            // The group answer crosses as a plain bool.
            Some(wasmtime::component::Val::Bool(b)) => CredentialAnswer::Group(*b),
            // The unit answer of the three host-read calls, and the
            // app-facts record of the App: told apart by shape.
            None => CredentialAnswer::Unit,
            Some(wasmtime::component::Val::Record(fields)) if fields.is_empty() => {
                CredentialAnswer::Unit
            }
            Some(wasmtime::component::Val::Record(fields)) => decode_app_facts(fields).ok_or(
                tehas_ports::Outcome::Unread(tehas_ports::Unread::Inconsistent),
            )?,
            Some(_) => {
                return Err(tehas_ports::Outcome::Unread(
                    tehas_ports::Unread::Inconsistent,
                ))
            }
        }),
    }
}

/// The first enum word of a payload: a payload that is itself an enum,
/// or the named field of a record that is.
fn word(payload: Option<&wasmtime::component::Val>) -> Option<&str> {
    match payload? {
        wasmtime::component::Val::Enum(tag) => Some(tag.as_str()),
        wasmtime::component::Val::Record(entries) => match entries.first() {
            Some((_, wasmtime::component::Val::Enum(tag))) => Some(tag.as_str()),
            _ => None,
        },
        _ => None,
    }
}

fn word_of<'a>(payload: Option<&'a wasmtime::component::Val>, key: &str) -> Option<&'a str> {
    match payload? {
        wasmtime::component::Val::Record(entries) => match entries.iter().find(|(k, _)| k == key) {
            Some((_, wasmtime::component::Val::Enum(tag))) => Some(tag.as_str()),
            _ => None,
        },
        _ => None,
    }
}

fn num(payload: Option<&wasmtime::component::Val>, key: &str) -> i64 {
    match payload {
        Some(wasmtime::component::Val::Record(entries)) => entries
            .iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, v)| match v {
                wasmtime::component::Val::U64(n) => i64::try_from(*n).ok(),
                wasmtime::component::Val::S64(n) => Some(*n),
                _ => None,
            })
            .unwrap_or_default(),
        _ => 0,
    }
}

fn refusal_of(word: Option<&str>) -> tehas_ports::Refusal {
    match word {
        Some("invalid") => tehas_ports::Refusal::Invalid,
        Some("cycle") => tehas_ports::Refusal::Cycle,
        Some(w) if w == crate::caller::HOST_NOT_MERGEABLE => tehas_ports::Refusal::NotMergeable,
        Some("exists") => tehas_ports::Refusal::Exists,
        Some("read-only") => tehas_ports::Refusal::ReadOnly,
        _ => tehas_ports::Refusal::Unsupported,
    }
}

fn unread_of(word: Option<&str>) -> tehas_ports::Unread {
    match word {
        Some("cut") => tehas_ports::Unread::Cut,
        Some("too-large") => tehas_ports::Unread::TooLarge,
        Some("malformed") => tehas_ports::Unread::Malformed,
        _ => tehas_ports::Unread::Inconsistent,
    }
}

fn passing_of(word: Option<&str>) -> tehas_ports::Passing {
    match word {
        Some("timeout") => tehas_ports::Passing::Timeout,
        Some("unreachable") => tehas_ports::Passing::Unreachable,
        Some("server") => tehas_ports::Passing::Server,
        _ => tehas_ports::Passing::Broken,
    }
}

fn cred_sent_of(word: Option<&str>) -> tehas_ports::Sent {
    match word {
        Some("no") => tehas_ports::Sent::No,
        _ => tehas_ports::Sent::Maybe,
    }
}

/// The pass now entering a call of the adapter: its store is bounded to
/// the earlier of the deadline the call carries and the host's bound of
/// one call (10.9), both for the `http` gate the call runs under and for
/// the epoch that cuts the component there. `until` is the handle's or the
/// site's, the one the ports' deadline laws already hold the call to.
/// `bare` is the mark of the handle the call enters on: the one place it
/// is set is `bound_end`, so no road that bounds an entry can leave the
/// mark out (tehas-app/tehas-factory#5588); the site's own calls, which
/// ride no handle, say false.
fn bound_pass<T: Given>(pass: &mut Pass<T>, until: Option<At>, entry: Option<&Entry>, bare: bool) {
    let end = bound_data(pass.store.data_mut(), until, entry, bare);
    pass.store.set_epoch_deadline(ticks_of(end));
}

/// The bound of a credential export call whose gate call the host has
/// already armed (`Table::credential_call`, `Gate::begin_entry`):
/// every bound `bound_pass` gives, the marks and the deadline, save
/// that the gate keeps its call: neither the ending of it nor a new
/// begin, so the armed call of the credential ports lives from its
/// arming to its answer. No call can meet one left over: each
/// credential call has its own instance and its own gate
/// (tehas-app/tehas-factory#5533).
fn bound_export<T: Given>(pass: &mut Pass<T>, until: Option<At>) {
    let end = cap(until);
    let data = pass.store.data_mut();
    data.owner(None);
    data.stranger(false);
    data.bounded_export(end);
    pass.store.set_epoch_deadline(ticks_of(end));
}

/// The store's data told the bound of the call now entering, the end
/// `bound_pass` arms: its gate holds a request to that end and counts
/// what the call sends from nothing. A request the host makes itself (a
/// sink's) is held and counted so too. `entry` names the port method the
/// call is of and its typed values, so the gate begins that method's call;
/// None where the entry is no port method's call. `bare` is the mark of
/// the handle the call enters on.
fn bound_data<T: Given>(data: &mut T, until: Option<At>, entry: Option<&Entry>, bare: bool) -> At {
    let end = cap(until);
    bound_end(data, end, entry, bare)
}

/// `bound_data` with the end already chosen: a sink call arms the gate
/// to `sink_cap` instead of the served call's bound. Here, and nowhere
/// else, the handle's mark reaches the data: every entry of a handle
/// carries it, set as its call enters, whatever the port method named, so
/// no road can leave it out (tehas-app/tehas-factory#5588).
fn bound_end<T: Given>(data: &mut T, end: At, entry: Option<&Entry>, bare: bool) -> At {
    match entry {
        Some(e) if !e.held => {
            data.owner(e.bot);
            data.stranger(bare);
            data.bounded(end, Some((e.method, &|name: &str| e.value(name))));
        }
        Some(_) => {
            data.owner(None);
            data.stranger(bare);
            data.bounded(end, None);
        }
        None => {
            // No port method's call: the release of a handle is an entry
            // like every other, and the site's own calls ride no handle
            // and say no mark. Where a handle's road reaches here, the
            // mark of its handle rides it too.
            data.owner(None);
            data.stranger(bare);
            data.bounded(end, None);
        }
    }
    end
}

/// The bytes the body writes of the proposal call may carry, counted
/// from the files the call was given. The files ride the tree as their
/// own text, where a quote, a backslash and a line end take two bytes
/// each, so every file counts at twice its length beside its name, with
/// room for its part of the body and for the envelope: a file of
/// quotes alone past half a mebibyte then still fits the bound it
/// arms, where four thirds let it past. A length is a value somebody
/// else wrote, so every step of the count saturates and a huge one
/// meets the bound as the largest number, never as a wrapped small
/// one (tehas-app/tehas-factory#5609).
fn proposal_files_bytes(files: &[(RepoPath, Sum)]) -> u64 {
    files.iter().fold(4096u64, |all, (path, sum)| {
        let file = sum
            .len
            .saturating_mul(2)
            .saturating_add(path.as_str().len() as u64)
            .saturating_add(512);
        all.saturating_add(file)
    })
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
/// A held entry names no method: the call begins with no route. The mark
/// of a stranger's handle rides no entry: it comes from the handle itself
/// as its call enters (`bound_end`), so every road of the handle carries
/// it and none can forget it, whatever the port method named
/// (tehas-app/tehas-factory#5588).
#[derive(Clone)]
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

// The port's entries, one constructor per method and shape, called by the
// port methods: one source per entry. `law_entries` asks these same
// constructors back, with the law's typed samples, for the host's
// route-words law (tehas-app/tehas-factory#5608).

fn en_me() -> Entry {
    Entry::of("identity.me", vec![])
}

fn en_standing(who: &AccountId) -> Entry {
    Entry::of("identity.standing", vec![("who", as_text(who.as_str()))])
}

fn en_account_by_login(login: &Login) -> Entry {
    Entry::of(
        "identity.account_by_login",
        vec![("login", as_text(login.as_str()))],
    )
}

fn en_assignable(who: &AccountId) -> Entry {
    Entry::of("identity.assignable", vec![("who", as_text(who.as_str()))])
}

/// The ticket read: its key, its number where it has one, and the item
/// types of the history when one is asked.
fn en_ticket(key: &TicketKey, history: bool) -> Entry {
    let mut values: words::Words = vec![("key", as_key(key))];
    if let TicketKey::Number(n) = key {
        values.push(("number", as_number(n.get())));
    }
    if history {
        values.extend(words::history_types(None));
    }
    Entry::of("tickets.ticket", values)
}

fn en_what_is(number: NonZeroU64) -> Entry {
    Entry::of("tickets.what_is", vec![("number", as_number(number.get()))])
}

fn en_what_are(numbers: &[NonZeroU64]) -> Entry {
    Entry::of(
        "tickets.what_are",
        vec![(
            "numbers",
            numbers.iter().map(|n| n.get().to_string()).collect(),
        )],
    )
}

fn en_list(filter: &Filter, bound: Bound) -> Entry {
    Entry::of("tickets.list", vec![("bound", as_number(bound.get()))])
        .with(words::list_filter(filter))
}

fn en_recent(filter: &Filter, first: NonZeroU32) -> Entry {
    Entry::of("tickets.recent", vec![("first", as_number(first.get()))])
        .with(words::search_filter(filter))
}

fn en_count(filter: &Filter) -> Entry {
    Entry::of("tickets.count", vec![]).with(words::search_filter(filter))
}

fn en_several(keys_: &[TicketKey]) -> Entry {
    Entry::of(
        "tickets.several",
        vec![("keys", keys_.iter().flat_map(as_key).collect())],
    )
}

fn en_several_with_closers(keys_: &[TicketKey]) -> Entry {
    Entry::of(
        "tickets.several_with_closers",
        vec![("keys", keys_.iter().flat_map(as_key).collect())],
    )
}

fn en_history(key: &TicketKey, only: Option<&[HappenedKind]>) -> Entry {
    Entry::of(
        "tickets.history",
        vec![("key", as_key(key)), ("number", as_key(key))],
    )
    .with(Some(words::history_types(only)))
}

fn en_notes(key: &TicketKey) -> Entry {
    Entry::of("tickets.notes", vec![("key", as_key(key))])
}

fn en_note_edits(id: &CommentId, bound: Bound) -> Entry {
    Entry::of(
        "tickets.note_edits",
        vec![
            ("id", as_text(id.as_str())),
            ("bound", as_number(bound.get())),
        ],
    )
}

fn en_blockers(key: &TicketKey) -> Entry {
    let mut values: words::Words = vec![("key", as_key(key))];
    if let TicketKey::Number(n) = key {
        values.push(("number", as_number(n.get())));
    }
    Entry::of("tickets.blockers", values)
}

fn en_parts(key: &TicketKey) -> Entry {
    let mut values: words::Words = vec![("key", as_key(key))];
    if let TicketKey::Number(n) = key {
        values.push(("number", as_number(n.get())));
    }
    Entry::of("tickets.parts", values)
}

fn en_closed_since(filter: &Filter, since: At, bound: Bound) -> Entry {
    Entry::of(
        "tickets.closed_since",
        vec![
            ("since", as_datetime(since)),
            ("bound", as_number(bound.get())),
        ],
    )
    .with(words::list_filter(filter))
}

fn en_search(words: &str, open: Option<bool>, first: NonZeroU32) -> Entry {
    Entry::of(
        "tickets.search",
        vec![
            ("words", as_text(words)),
            ("open", open.map(|b| b.to_string()).into_iter().collect()),
            ("first", as_number(first.get())),
        ],
    )
}

fn en_filed_by(by: &AccountId, since: At, bound: Bound) -> Entry {
    Entry::of(
        "tickets.filed_by",
        vec![
            ("by", as_text(by.as_str())),
            ("since", as_datetime(since)),
            ("bound", as_number(bound.get())),
        ],
    )
}

fn en_find_marked(key: &MarkerKey, open: Option<bool>) -> Entry {
    Entry::of(
        "tickets.find_marked",
        vec![
            ("key", as_text(key.as_str())),
            ("open", open.map(|b| b.to_string()).into_iter().collect()),
        ],
    )
}

fn en_kinds() -> Entry {
    Entry::of("tickets.kinds", vec![])
}

fn en_marks(bound: Bound) -> Entry {
    Entry::of("tickets.marks", vec![("bound", as_number(bound.get()))])
}

fn en_targets(bound: Bound) -> Entry {
    Entry::of("tickets.targets", vec![("bound", as_number(bound.get()))])
}

fn en_delta(from_: Option<&Cursor>, bound: Bound) -> Entry {
    Entry::of(
        "tickets.delta",
        vec![
            (
                "from",
                from_.map(|v| v.as_str().to_string()).into_iter().collect(),
            ),
            ("bound", as_number(bound.get())),
        ],
    )
}

fn en_new_ticket_link(title: &str, text: &str) -> Entry {
    Entry::of(
        "tickets.new_ticket_link",
        vec![("title", as_text(title)), ("text", as_text(text))],
    )
}

fn en_apply(key: &TicketKey) -> Entry {
    Entry::of("ticket-writes.apply", vec![("key", as_key(key))]).issue(key)
}

fn en_prepare() -> Entry {
    Entry::of("ticket-writes.prepare", vec![])
}

fn en_prepare_one() -> Entry {
    Entry::of("ticket-writes.prepare_one", vec![])
}

fn en_ensure_mark() -> Entry {
    Entry::of("ticket-writes.ensure_mark", vec![])
}

fn en_mark(key: &TicketKey) -> Entry {
    Entry::of("ticket-writes.mark", vec![("key", as_key(key))]).issue(key)
}

fn en_unmark(key: &TicketKey) -> Entry {
    Entry::of("ticket-writes.unmark", vec![("key", as_key(key))]).issue(key)
}

fn en_close(key: &TicketKey) -> Entry {
    Entry::of("ticket-writes.close", vec![("key", as_key(key))]).issue(key)
}

fn en_close_at(key: &TicketKey) -> Entry {
    Entry::of("ticket-writes.close_at", vec![("key", as_key(key))]).issue(key)
}

fn en_note(key: &TicketKey, body: &str) -> Entry {
    Entry::of(
        "ticket-writes.note",
        vec![("key", as_key(key)), ("body", as_text(body))],
    )
    .issue(key)
}

fn en_file() -> Entry {
    Entry::of("ticket-writes.file", vec![])
}

fn en_edit(key: &TicketKey, title: Option<&str>, text: Option<&str>) -> Entry {
    Entry::of(
        "ticket-writes.edit",
        vec![
            ("key", as_key(key)),
            ("title", title.map(str::to_string).into_iter().collect()),
            ("text", text.map(str::to_string).into_iter().collect()),
        ],
    )
    .issue(key)
}

fn en_set_kind(key: &TicketKey) -> Entry {
    Entry::of("ticket-writes.set_kind", vec![("key", as_key(key))]).issue(key)
}

fn en_wait_on(key: &TicketKey) -> Entry {
    Entry::of("ticket-writes.wait_on", vec![("key", as_key(key))]).issue(key)
}

fn en_stop_waiting(key: &TicketKey) -> Entry {
    Entry::of("ticket-writes.stop_waiting", vec![("key", as_key(key))]).issue(key)
}

fn en_assign(key: &TicketKey, who: &AccountId) -> Entry {
    Entry::of(
        "ticket-writes.assign",
        vec![("key", as_key(key)), ("who", as_text(who.as_str()))],
    )
    .issue(key)
}

/// The waiting list of `parent` taking `child`: the intent word beside
/// the two keys, the number of the issue the list is read of.
fn en_add_part(parent: &TicketKey, child: &TicketKey) -> Entry {
    Entry::of(
        "ticket-writes.add_part",
        vec![("parent", as_key(parent)), ("child", as_key(child))],
    )
    .issue(parent)
}

fn en_new_target(title: &str, due: Option<At>) -> Entry {
    Entry::of(
        "ticket-writes.new_target",
        vec![
            ("title", as_text(title)),
            ("due", due.map(as_datetime).unwrap_or_default()),
        ],
    )
}

fn en_edit_target(id: &str) -> Entry {
    Entry::of("ticket-writes.edit_target", vec![("id", as_text(id))])
}

fn en_set_target(key: &TicketKey, target: Option<&TargetId>) -> Entry {
    Entry::of(
        "ticket-writes.set_target",
        vec![
            ("key", as_key(key)),
            (
                "target",
                target.map(|v| v.as_str().to_string()).into_iter().collect(),
            ),
        ],
    )
    .issue(key)
}

fn en_blueprint(no: BlueprintNo) -> Entry {
    Entry::of("blueprints.blueprint", vec![("no", as_number(no.get()))])
}

fn en_bp_several(nos_: &[BlueprintNo]) -> Entry {
    Entry::of(
        "blueprints.several",
        vec![("nos", nos_.iter().map(|n| n.get().to_string()).collect())],
    )
}

fn en_bp_comments(no: BlueprintNo, bound: Bound) -> Entry {
    Entry::of(
        "blueprints.comments",
        vec![
            ("no", as_number(no.get())),
            ("bound", as_number(bound.get())),
        ],
    )
}

fn en_comments_by_id(ids_: &[CommentId]) -> Entry {
    Entry::of(
        "blueprints.comments_by_id",
        vec![("ids", ids_.iter().map(|c| c.as_str().to_string()).collect())],
    )
}

fn en_body_edits(no: BlueprintNo, bound: Bound) -> Entry {
    Entry::of(
        "blueprints.body_edits",
        vec![
            ("no", as_number(no.get())),
            ("bound", as_number(bound.get())),
            ("first", as_number(bound.get())),
        ],
    )
    .with(words::numbers(&[no.get().to_string()]))
}

fn en_body_edits_of(nos_: &[BlueprintNo], bound: Bound) -> Entry {
    Entry::of(
        "blueprints.body_edits_of",
        vec![
            ("nos", nos_.iter().map(|n| n.get().to_string()).collect()),
            ("bound", as_number(bound.get())),
            ("first", as_number(bound.get())),
        ],
    )
}

fn en_body_edits_together(nos_: &[BlueprintNo], bound: Bound) -> Entry {
    Entry::of(
        "blueprints.body_edits_together",
        vec![
            ("nos", nos_.iter().map(|n| n.get().to_string()).collect()),
            ("bound", as_number(bound.get())),
            ("first", as_number(bound.get())),
        ],
    )
}

fn en_bp_search(words: &str, open: Option<bool>, first: NonZeroU32) -> Entry {
    Entry::of(
        "blueprints.search",
        vec![
            ("words", as_text(words)),
            ("open", open.map(|b| b.to_string()).into_iter().collect()),
            ("first", as_number(first.get())),
        ],
    )
}

fn en_attachments(no: BlueprintNo) -> Entry {
    Entry::of("blueprints.attachments", vec![("no", as_number(no.get()))])
}

fn en_attachments_in(text: &str) -> Entry {
    Entry::of("blueprints.attachments_in", vec![("text", as_text(text))])
}

fn en_fetch(a: &str, limit: u64) -> Entry {
    Entry::of(
        "blueprints.fetch",
        vec![("a", as_text(a)), ("limit", as_number(limit))],
    )
}

fn en_bp_delta(from_: Option<&Cursor>, bound: Bound) -> Entry {
    Entry::of(
        "blueprints.delta",
        vec![
            (
                "from",
                from_.map(|v| v.as_str().to_string()).into_iter().collect(),
            ),
            ("bound", as_number(bound.get())),
        ],
    )
}

fn en_open_blueprint() -> Entry {
    Entry::of("blueprint-writes.open", vec![])
}

fn en_bp_edit(no: BlueprintNo, title: Option<&str>, body: Option<&str>) -> Entry {
    Entry::of(
        "blueprint-writes.edit",
        vec![
            ("no", as_number(no.get())),
            ("title", title.map(str::to_string).into_iter().collect()),
            ("body", body.map(str::to_string).into_iter().collect()),
        ],
    )
}

fn en_bp_comment(no: BlueprintNo, body: &str) -> Entry {
    Entry::of(
        "blueprint-writes.comment",
        vec![("no", as_number(no.get())), ("body", as_text(body))],
    )
}

fn en_edit_comment(id: &str, body: &str, bot: Option<NonZeroU64>) -> Entry {
    Entry::of(
        "blueprint-writes.edit_comment",
        vec![("id", as_text(id)), ("body", as_text(body))],
    )
    .own(bot)
}

fn en_facts() -> Entry {
    Entry::of("code-host.facts", vec![])
}

fn en_branch(name: &Branch) -> Entry {
    Entry::of("code-host.branch", vec![("name", as_text(name.as_str()))])
        .with(Some(words::branch_ref(name)))
}

fn en_ch_file(path: &RepoPath, limit: u64) -> Entry {
    Entry::of(
        "code-host.file",
        vec![
            ("path", as_text(path.as_str())),
            ("limit", as_number(limit)),
        ],
    )
}

fn en_changes(filter: &ChangeFilter, bound: Bound) -> Entry {
    Entry::of("code-host.changes", vec![("bound", as_number(bound.get()))])
        .with(words::change_filter(filter))
}

/// One change, read whole: the number the pulls route asks beside the
/// word the shared reads bind it by.
fn en_change(no: ChangeNo, bound: Bound) -> Entry {
    Entry::of(
        "code-host.change",
        vec![
            ("no", as_number(no.get())),
            ("number", as_number(no.get())),
            ("bound", as_number(bound.get())),
        ],
    )
}

fn en_changed_files(no: ChangeNo, bound: Bound) -> Entry {
    Entry::of(
        "code-host.changed_files",
        vec![
            ("no", as_number(no.get())),
            ("bound", as_number(bound.get())),
        ],
    )
}

fn en_activity(no: ChangeNo) -> Entry {
    Entry::of("code-host.activity", vec![("no", as_number(no.get()))])
}

fn en_reviews(no: ChangeNo, bound: Bound) -> Entry {
    Entry::of(
        "code-host.reviews",
        vec![
            ("no", as_number(no.get())),
            ("bound", as_number(bound.get())),
        ],
    )
}

fn en_review_comments(no: ChangeNo, bound: Bound) -> Entry {
    Entry::of(
        "code-host.review_comments",
        vec![
            ("no", as_number(no.get())),
            ("bound", as_number(bound.get())),
        ],
    )
}

fn en_conversation(no: ChangeNo, bound: Bound) -> Entry {
    Entry::of(
        "code-host.conversation",
        vec![
            ("no", as_number(no.get())),
            ("bound", as_number(bound.get())),
        ],
    )
}

fn en_may_write(who: &Login) -> Entry {
    Entry::of("code-host.may_write", vec![("who", as_text(who.as_str()))])
}

fn en_checks(at: &CommitId, name: Option<&str>) -> Entry {
    Entry::of(
        "code-host.checks",
        vec![
            ("at", as_text(at.as_str())),
            ("name", name.map(str::to_string).into_iter().collect()),
        ],
    )
}

/// The checks of a branch: the ref the table asks, made of the branch
/// name as the branch read makes it, beside the check's name.
fn en_branch_checks(branch: &Branch, name: Option<&str>) -> Entry {
    let mut values = words::branch_ref(branch);
    values.push((
        "check",
        name.map(str::to_string)
            .into_iter()
            .collect::<Vec<String>>(),
    ));
    Entry::of("code-host.branch_checks", values)
}

fn en_tags(bound: Bound) -> Entry {
    Entry::of("code-host.tags", vec![("bound", as_number(bound.get()))])
}

fn en_recent_tags(first: NonZeroU32) -> Entry {
    Entry::of(
        "code-host.recent_tags",
        vec![("first", as_number(first.get()))],
    )
}

fn en_resolve_tag(name: &TagName) -> Entry {
    Entry::of(
        "code-host.resolve_tag",
        vec![("name", as_text(name.as_str()))],
    )
    .with(Some(words::tag_ref(name)))
}

fn en_releases(bound: Bound) -> Entry {
    Entry::of(
        "code-host.releases",
        vec![("bound", as_number(bound.get()))],
    )
}

fn en_recent_releases(first: NonZeroU32) -> Entry {
    Entry::of(
        "code-host.recent_releases",
        vec![("first", as_number(first.get()))],
    )
}

fn en_latest_release() -> Entry {
    Entry::of("code-host.latest_release", vec![])
}

fn en_release(tag: &TagName) -> Entry {
    Entry::of("code-host.release", vec![("tag", as_text(tag.as_str()))])
}

fn en_download(tag: &TagName, file: &FileName, limit: u64) -> Entry {
    Entry::of(
        "code-host.download",
        vec![
            ("tag", as_text(tag.as_str())),
            ("file", as_text(file.as_str())),
            ("limit", as_number(limit)),
        ],
    )
}

fn en_archive(at: &CommitId, limit: u64) -> Entry {
    Entry::of(
        "code-host.archive",
        vec![("at", as_text(at.as_str())), ("limit", as_number(limit))],
    )
}

fn en_ch_delta(from_: Option<&Cursor>, bound: Bound) -> Entry {
    Entry::of(
        "code-host.delta",
        vec![
            (
                "from",
                from_.map(|v| v.as_str().to_string()).into_iter().collect(),
            ),
            ("bound", as_number(bound.get())),
        ],
    )
}

fn en_remote() -> Entry {
    Entry::of("code-host.remote", vec![])
}

fn en_diff(no: ChangeNo, limit: u64) -> Entry {
    Entry::of(
        "code-host.diff",
        vec![("no", as_number(no.get())), ("limit", as_number(limit))],
    )
}

fn en_merge_ways() -> Entry {
    Entry::of("code-host.merge_ways", vec![])
}

fn en_open_change() -> Entry {
    Entry::of("code-host-writes.open_change", vec![])
}

fn en_edit_change(no: ChangeNo, title: Option<&str>, body: Option<&str>) -> Entry {
    Entry::of(
        "code-host-writes.edit_change",
        vec![
            ("no", as_number(no.get())),
            ("title", title.map(str::to_string).into_iter().collect()),
            ("body", body.map(str::to_string).into_iter().collect()),
        ],
    )
}

fn en_mark_change(no: ChangeNo) -> Entry {
    Entry::of(
        "code-host-writes.mark_change",
        vec![("no", as_number(no.get()))],
    )
}

fn en_unmark_change(no: ChangeNo) -> Entry {
    Entry::of(
        "code-host-writes.unmark_change",
        vec![("no", as_number(no.get()))],
    )
}

fn en_comment_change(no: ChangeNo, body: &str) -> Entry {
    Entry::of(
        "code-host-writes.comment_change",
        vec![("no", as_number(no.get())), ("body", as_text(body))],
    )
}

fn en_close_change(no: ChangeNo) -> Entry {
    Entry::of(
        "code-host-writes.close_change",
        vec![("no", as_number(no.get()))],
    )
}

fn en_merge(no: ChangeNo, head: &CommitId) -> Entry {
    Entry::of(
        "code-host-writes.merge",
        vec![
            ("no", as_number(no.get())),
            ("head", as_text(head.as_str())),
        ],
    )
}

/// The proposal: the branch of the call as the word the route table binds
/// its moved ref by, in the form the write sends (heads/<branch>, not the
/// refs/heads of a created ref), and the bytes the body writes of the call
/// may carry, counted from the files the call was given by
/// `proposal_files_bytes`.
fn en_propose(branch: &Branch, files: &[(RepoPath, Sum)]) -> Entry {
    Entry::of(
        "code-host-writes.propose",
        vec![
            ("ref", as_text(&format!("heads/{}", branch.as_str()))),
            ("files-bytes", as_number(proposal_files_bytes(files))),
        ],
    )
}

fn en_set_draft(no: ChangeNo, draft: bool) -> Entry {
    Entry::of(
        "code-host-writes.set_draft",
        vec![
            ("no", as_number(no.get())),
            ("draft", vec![draft.to_string()]),
        ],
    )
}

/// The merge of `merge`'s head pin, with its subject where one is given,
/// and, where it drops the head, the change's own branch `dropped` as the
/// word the route table binds the deleted ref by, in the form the write
/// sends (heads/<branch>), as the proposal's: the branch the shim read
/// off the change, never one the adapter names.
fn en_merge_as(
    no: ChangeNo,
    head: &CommitId,
    subject: Option<&str>,
    dropped: Option<&Branch>,
) -> Entry {
    let mut values = vec![
        ("no", as_number(no.get())),
        ("head", as_text(head.as_str())),
    ];
    if let Some(subject) = subject {
        values.push(("subject", as_text(subject)));
    }
    if let Some(branch) = dropped {
        values.push(("ref", as_text(&format!("heads/{}", branch.as_str()))));
    }
    Entry::of("code-host-writes.merge_as", values)
}

fn en_tag(name: &TagName, at: &CommitId) -> Entry {
    Entry::of(
        "code-host-writes.tag",
        vec![
            ("name", as_text(name.as_str())),
            ("at", as_text(at.as_str())),
        ],
    )
}

/// The board's open work: the bound, the ask's filter words, and the
/// item types of the history the ask reads.
fn en_open_work(ask: &BoardAsk, bound: Bound) -> Entry {
    Entry::of("board.open_work", vec![("bound", as_number(bound.get()))])
        .with(words::open_work(ask))
}

/// One work item: its key, its number where it has one, the words of the
/// ask, and for the ask of changes the aliased question of plugin
/// alpha.16: the key's number rides the call as `n0` beside `use0` true,
/// every other alias `0` beside false, the words of the one giver
/// (tehas-app/tehas-factory#5604). A key of no number gives no number
/// word: the ask of changes is held with it, as an entry of a word it
/// cannot give is held.
fn en_work_item(key: &TicketKey, ask: &BoardAsk) -> Entry {
    let mut values: words::Words = vec![("key", as_key(key))];
    if let TicketKey::Number(n) = key {
        values.push(("number", as_number(n.get())));
    }
    let closer = if ask.changes.is_some() {
        by_number_key(key).and_then(|no| words::numbers(&[no]))
    } else {
        Some(Vec::new())
    };
    Entry::of("board.work_item", values)
        .with(words::board_ask(ask))
        .with(closer)
}

fn en_closed_work(ask: &BoardAsk, since: At, bound: Bound) -> Entry {
    Entry::of(
        "board.closed_work",
        vec![
            ("since", as_datetime(since)),
            ("bound", as_number(bound.get())),
        ],
    )
    .with(words::board_ask(ask))
}

/// The work under a target: its milestone word when the target names a
/// milestone number. A target that names none holds the call whole: an
/// entry without the milestone would leave the filter's milestone out,
/// which narrows nothing, and every ticket of the repository would come
/// back as the work of that target. A null would not do either: the code
/// host reads it as the tickets with no milestone.
fn en_target_work(target: &TargetId, bound: Bound) -> Entry {
    let mut values = vec![
        ("target", as_text(target.as_str())),
        ("bound", as_number(bound.get())),
    ];
    let no = target.as_str();
    if no.is_empty() || !no.bytes().all(|b| b.is_ascii_digit()) {
        return Entry::of("board.target_work", values).with(None);
    }
    values.push(("milestone", as_text(no)));
    Entry::of("board.target_work", values)
}

fn en_open_changes(ask: &ChangeAsk, bound: Bound) -> Entry {
    Entry::of(
        "board.open_changes",
        vec![("bound", as_number(bound.get()))],
    )
    .with(words::change_ask(ask))
}

fn en_as_blockers(numbers: &[NonZeroU64]) -> Entry {
    Entry::of(
        "board.as_blockers",
        vec![(
            "numbers",
            numbers.iter().map(|n| n.get().to_string()).collect(),
        )],
    )
}

#[cfg(feature = "law-entries")]
mod law_supply;
#[cfg(feature = "law-entries")]
pub use law_supply::law_entries;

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
    /// The naming the host gave this instance: the project's owner and
    /// name, exactly the words the instance's setting carries. A code
    /// host remote's path is held to them. None until the host names the
    /// instance, or where it names none, which holds no path.
    project: Arc<Mutex<Option<InstanceWords>>>,
    /// The downloads this pass sent itself (`Handle::sink`).
    sunk: Sunk,
    /// The callers that opened a handle of a port the world's `port-name`
    /// does not hold (`unnamed`), with that port.
    unnamed: Unnamed,
}

/// Each caller that opened a handle of a port the world cannot name, and
/// the port: the meter's rows the component could only call the unknown
/// port's are read back as that port's (`Site::meter`).
type Unnamed = Arc<Mutex<Vec<(Caller, PortName)>>>;

/// Whether the world's `port-name` holds no word of `port`, as it holds
/// none of the runs before its next major: a component reports and meters
/// a call of such a port as the unknown port's.
fn unnamed(port: PortName) -> bool {
    port != PortName::Unknown && to::port_name(port) == w::PortName::Unknown
}

/// `row`, where the component could name no port of it, as the one port
/// the world cannot name that its caller opened; as it came where its
/// caller opened none of them, or more than one.
fn named_row(mut row: MeterRow, opened: &[(Caller, PortName)]) -> MeterRow {
    if row.port == PortName::Unknown {
        let mut ports = opened.iter().filter(|(c, _)| *c == row.caller);
        if let (Some((_, port)), None) = (ports.next(), ports.next()) {
            row.port = *port;
        }
    }
    row
}

/// The meter's lines of the requests the shim sends in the component's
/// place: the component answers the request of a sink and never carries
/// it, so its own meter holds none of them.
type Sunk = Arc<Mutex<Vec<MeterRow>>>;

/// `rows` with the calls and points of `row` on the line of its caller,
/// port and pool.
fn metered(rows: &mut Vec<MeterRow>, row: &MeterRow) {
    let line = |r: &&mut MeterRow| (r.caller, r.port, r.pool) == (row.caller, row.port, row.pool);
    match rows.iter_mut().find(line) {
        Some(r) => {
            r.calls = r.calls.saturating_add(row.calls);
            r.points = r.points.saturating_add(row.points);
        }
        None => rows.push(row.clone()),
    }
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

/// A call of the site's exports with the raw instance beside the
/// bindings: an export the host's typed view leaves out (`minor`) is
/// called off the instance itself (`site_func`).
type Reach<'a, T, W> = Box<
    dyn FnOnce(
            &Guest,
            &Instance,
            &mut Store<T>,
            ResourceAny,
        ) -> wasmtime::Result<Result<W, w::Outcome>>
        + 'a,
>;

/// `call` as a `Reach` that leaves the raw instance alone.
fn typed<'a, T: 'static, W: 'a>(call: Call<'a, T, W>) -> Reach<'a, T, W> {
    Box::new(move |g, _, s, h| call(g, s, h))
}

/// The function `name` of the site's interface in `instance`, looked up
/// by its name off the instance itself: `[method]code-host.diff`,
/// `[static]runs.open`. None where the component exports no such
/// function, as one built for an older minor of the world does not.
fn site_func<T>(store: &mut Store<T>, instance: &Instance, name: &str) -> Option<Func> {
    let site = instance.get_export_index(&mut *store, None, SITE)?;
    let func = instance.get_export_index(&mut *store, Some(&site), name)?;
    instance.get_func(&mut *store, func)
}

/// The functions the world's minor 3.1.0 added to the code host's
/// resources (`minor::METHODS`), as the site exports them: a component
/// of the older minor has none, and each port method of them answers
/// `LATER` with nothing sent (`Handle::ask_export`).
const DIFF: &str = "[method]code-host.diff";
const MERGE_WAYS: &str = "[method]code-host.merge-ways";
const SET_DRAFT: &str = "[method]code-host-writes.set-draft";
const MERGE_AS: &str = "[method]code-host-writes.merge-as";

/// A call of the site's function `name` off `instance`, typed by its
/// parameters and its one result as the world writes them: an export the
/// host's typed view leaves out. A function of another type, or none,
/// is the call's fault, as a trap is.
fn reached<T, P, R>(
    store: &mut Store<T>,
    instance: &Instance,
    name: &str,
    params: P,
) -> wasmtime::Result<R>
where
    P: ComponentNamedList + Lower,
    (R,): ComponentNamedList + Lift,
{
    let func = site_func(store, instance, name)
        .ok_or_else(|| wasmtime::format_err!("the site exports no {name}"))?;
    let (answer,) = func.typed::<P, (R,)>(&*store)?.call(&mut *store, params)?;
    Ok(answer)
}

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
            project: Arc::new(Mutex::new(None)),
            sunk: Sunk::default(),
            unnamed: Unnamed::default(),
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
        bound_pass(&mut pass, self.until, None, false);
        let Pass {
            store, instance, ..
        } = &mut *pass;
        let Some(func) = site_func(store, instance, NAMING) else {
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

    /// The pass's data, read from outside the store: the adapter host
    /// reads its own data's gate state through this.
    pub fn with_data<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let pass = lock(&self.pass);
        f(pass.store.data())
    }

    /// The pass's data, written from outside the store: the adapter host
    /// arms its own data for a credential call through this.
    pub fn with_data_mut<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let mut pass = lock(&self.pass);
        f(pass.store.data_mut())
    }

    /// One call of the component's `credential` export, named by its
    /// function word. The call is raw and untyped as the naming is: the
    /// host's own view of the world is written without the export, and
    /// the component that answers the credential calls carries it (the
    /// socket's pass). None where the component has no such export, or
    /// the call trapped; else the export's result, payload and all: the
    /// App's own facts, the group answer, the unit answer of the three
    /// host-read calls, or the ports' outcome read off the variant the
    /// component gave (tehas-app/tehas-factory#5533).
    pub fn credential_call(
        &self,
        name: &str,
    ) -> Option<Result<CredentialAnswer, tehas_ports::Outcome>> {
        let mut pass = lock(&self.pass);
        // The gate call the host armed for this credential export
        // stands: the bound and the deadline are given, no gate call
        // ends and none begins (tehas-app/tehas-factory#5533).
        bound_export(&mut pass, self.until);
        let Pass {
            store, instance, ..
        } = &mut *pass;
        let iface = instance.get_export_index(&mut *store, None, CREDENTIAL)?;
        let fun = instance.get_export_index(&mut *store, Some(&iface), name)?;
        let func = instance.get_func(&mut *store, fun)?;
        let mut results = [Val::Record(Vec::new())];
        if func.call(&mut *store, &[], &mut results).is_err() {
            return None;
        }
        Some(decode_credential_result(&results[0]))
    }

    /// A call of the site's own exports, or None where it gave no answer:
    /// a trap, or an answer past `ANSWER`. No handle holds it, so neither
    /// is counted.
    fn site_call<A>(
        &self,
        call: impl FnOnce(&Guest, &mut Store<T>) -> wasmtime::Result<A>,
    ) -> Option<A> {
        self.site_try(call).ok()
    }

    /// A call of the site's own exports, or the call's own outcome where
    /// it gave no answer: a trap, an answer past `ANSWER`, a cut at the
    /// deadline. No handle holds it, so neither is counted.
    fn site_try<A>(
        &self,
        call: impl FnOnce(&Guest, &mut Store<T>) -> wasmtime::Result<A>,
    ) -> Got<A> {
        let mut pass = lock(&self.pass);
        bound_pass(&mut pass, self.until, None, false);
        let Pass { store, world, .. } = &mut *pass;
        call(world.tehas_adapter_site(), store).map_err(|e| Fault::of(&e).outcome())
    }

    /// The identity handle opened softly beside a code host, under the
    /// same actor and caller: an older plugin with no identity realm
    /// still opens code hosts, and its served yes is refused at
    /// `may_write` for want of the reading (tehas-app/tehas-factory#5587).
    /// The one helper opens it for the read handle and the write handle
    /// alike, since the port gives the write handle the reads too.
    fn identity_beside(&self, by: &Actor, caller: Caller) -> Option<Handle<T>> {
        self.open(PortName::Identity, by, caller, |g, s, by, caller| {
            g.identity().call_open(s, by, caller)
        })
        .ok()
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
        self.open_export(port, by, caller, None, |g, _, s, by, caller| {
            open(g, s, by, caller)
        })
    }

    /// `open` of a resource the host's typed view may leave out: `export`
    /// names its `[static]` open in the site's interface, and `open` is
    /// handed the raw instance to call it off. Where the instance exports
    /// no such function, as a component of an older minor of the world
    /// does not, the open answers `LATER` before anything enters the
    /// component. None names no export: a resource of the typed view.
    fn open_export(
        &self,
        port: PortName,
        by: &Actor,
        caller: Caller,
        export: Option<&str>,
        open: impl FnOnce(
            &Guest,
            &Instance,
            &mut Store<T>,
            &w::Actor,
            &String,
        ) -> wasmtime::Result<Result<ResourceAny, w::Outcome>>,
    ) -> Got<Handle<T>> {
        // The lock is let go before the fault is read: `failed_at` takes
        // it again to ask the store what the call made.
        let opened = {
            let mut pass = lock(&self.pass);
            let Pass {
                store, instance, ..
            } = &mut *pass;
            if export.is_some_and(|name| site_func(store, instance, name).is_none()) {
                return Err(LATER);
            }
            bound_pass(&mut pass, self.until, None, false);
            let Pass {
                store,
                world,
                instance,
            } = &mut *pass;
            open(
                world.tehas_adapter_site(),
                instance,
                &mut *store,
                &to::actor(by),
                &caller.as_str().to_string(),
            )
        };
        if matches!(opened, Ok(Ok(_))) && unnamed(port) {
            let mut seen = self.unnamed.lock().unwrap_or_else(|p| p.into_inner());
            if !seen.contains(&(caller, port)) {
                seen.push((caller, port));
            }
        }
        match opened {
            Ok(Ok(handle)) => Ok(Handle {
                pass: Arc::clone(&self.pass),
                port,
                caller,
                sunk: Arc::clone(&self.sunk),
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
                own: matches!(by, Actor::Ours(_) | Actor::Given(_)),
                untold: None,
                whole: Cell::new(None),
                beside: Vec::new(),
                bare: matches!(by, Actor::Anonymous),
                project: self
                    .project
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone(),
            }),
            Ok(Err(o)) => Err(from::outcome(o)),
            Err(fault) => Err(self.failed_at(&Fault::of(&fault))),
        }
    }

    /// The code host opened softly beside an identity, under the same
    /// actor and caller, the way a code host opens the identity beside it:
    /// the plugin gate holds the identity port alone and asks the
    /// project's public fact of it, which the code host serves. Where the
    /// plugin opens no code host the identity keeps the refusal it holds
    /// today (tehas-app/tehas-factory#5603).
    fn codehost_beside(&self, by: &Actor, caller: Caller) -> Option<Handle<T>> {
        self.open(PortName::CodeHost, by, caller, |g, s, by, caller| {
            g.code_host().call_open(s, by, caller)
        })
        .ok()
    }

    /// The blueprints' read handle, held to what it says it does not tell
    /// (`Handle::tells`).
    fn blueprint_reads(&self, by: &Actor, caller: Caller) -> Got<Handle<T>> {
        let mut h = self.open(PortName::Blueprints, by, caller, |g, s, by, caller| {
            g.blueprints().call_open(s, by, caller)
        })?;
        h.names_untold(reads::BLUEPRINTS_UNTOLD);
        Ok(h)
    }

    /// The code host's read handle, held as `blueprint_reads` holds its own.
    fn code_host_reads(&self, by: &Actor, caller: Caller) -> Got<Handle<T>> {
        let mut h = self.open(PortName::CodeHost, by, caller, |g, s, by, caller| {
            g.code_host().call_open(s, by, caller)
        })?;
        h.names_untold(reads::CODE_HOST_UNTOLD);
        Ok(h)
    }

    /// The handles a served board of the factory's own account is held by:
    /// its records hold what the blueprints and the code host read, and it
    /// has no `untold` of its own. None for any other actor, and none of a
    /// port whose `untold` the component does not export, as one of 3.0.0
    /// does not. One that exports it and does not open the port says
    /// nothing of what its board leaves out, so the board does not open:
    /// `refused` of `unsupported`.
    fn beside_board(&self, by: &Actor, caller: Caller) -> Got<Vec<Handle<T>>> {
        if !matches!(by, Actor::Ours(_) | Actor::Given(_)) {
            return Ok(Vec::new());
        }
        let has = |name| {
            let mut pass = lock(&self.pass);
            let Pass {
                store, instance, ..
            } = &mut *pass;
            site_func(store, instance, name).is_some()
        };
        let mut beside = Vec::new();
        for (name, open) in [
            (
                reads::BLUEPRINTS_UNTOLD,
                Self::blueprint_reads as fn(&Self, &Actor, Caller) -> Got<Handle<T>>,
            ),
            (reads::CODE_HOST_UNTOLD, Self::code_host_reads),
        ] {
            if has(name) {
                beside.push(open(self, by, caller)?);
            }
        }
        Ok(beside)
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

/// The port method of the standing read, the one whose pair of rows the
/// host reads by itself (DS7 3.4, tehas-app/tehas-factory#5243).
pub const STANDING_PORT: &str = "identity.standing";

/// The plan of the standing pair for the standing port method, read off
/// the rows of the vetted entry beside [`Adapter::credential_call`]: the
/// two rows of the standing read, held by the gate by the rows
/// themselves and armed by the host alone, each route naming the place
/// only. The pair goes whole or not at all: where the entry carries no
/// such rows there is no plan, and the call is refused whole, never read
/// as none (tehas-app/tehas-factory#5243).
pub fn standing_plan(reach: &tehas_ports::Reach) -> Option<grant::Call> {
    // The pair goes whole or not at all: the standing read is the two
    // rows of the entry, and any other count of them is no pair, so no
    // plan, and the call is refused whole (tehas-app/tehas-factory#5243).
    let pair: Vec<&tehas_ports::Exact> = reach.exact.iter().filter(|r| r.is_standing()).collect();
    if pair.len() != 2 {
        return None;
    }
    let mut routes = Vec::new();
    for row in pair {
        if matches!(row.method.as_str(), "POST" | "PATCH" | "PUT" | "DELETE") {
            // The standing read asks; it never writes.
            return None;
        }
        routes.push(grant::Route {
            origin: row.origin.clone(),
            method: row.method.clone(),
            path: row.path.clone(),
            vars: Vec::new(),
            query: Vec::new(),
            body: None,
            write: false,
            idempotent: true,
            persisted: None,
        });
    }
    if routes.is_empty() {
        return None;
    }
    Some(grant::Call {
        method: STANDING_PORT.to_string(),
        // The pair are rows of the factory class: the hop carries the
        // factory's token on both, as on every row that says factory.
        credential: grant::Credential::Factory,
        routes,
        writes: 0,
    })
}

/// What the host's own readings of the standing pair gave. The
/// component's served answer is needed beside them and may lower the
/// level and never raise it: the level and the account come from the
/// rows alone
/// (tehas-app/tehas-factory#5243).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StandingRead {
    /// Both rows answered for the asked account, and the row's closed
    /// table turned the taken level word: this is the standing.
    Stands(Standing),
    /// The pair read no standing: a silence on either row, or an
    /// answered id that is not the caller's own argument.
    Silent,
    /// The pair was not read whole: a row of it went nowhere in the
    /// call, or the entry holds no such pair. A refusal, never a
    /// silence dressed as a result.
    Missing,
    /// The account row answered for the asked id and the permission
    /// row was never asked, as for a bot or an organisation: none is
    /// the lowest there is, so the component's word of none decides
    /// none, and no higher word of it stands
    /// (tehas-app/tehas-factory#5243).
    Unasked,
    /// An answer the rows would not take: the call reads unread.
    Unread,
}

/// The host's reading of the standing pair of the call in flight: the
/// account by the id the host armed the call with, then the permission
/// of the login that read took. Both answered ids stand and fall by the
/// comparison with `asked`, the caller's own argument, and the standing
/// is the permission row's closed table turned on the taken level word
/// alone. The component names none of it: its word rides no row
/// (tehas-app/tehas-factory#5243). Where `login` is given, the pair
/// answers for that login too, letter case aside: rows that name
/// another account than the caller asked are a silence, never a right
/// (tehas-app/tehas-factory#5587).
pub fn standing_of(
    reach: &tehas_ports::Reach,
    taken: &tehas_ports::reach::edge::Taken,
    asked: u64,
    login: Option<&str>,
    unread: bool,
) -> StandingRead {
    if unread {
        return StandingRead::Unread;
    }
    let mut account: Option<&tehas_ports::Exact> = None;
    let mut permission: Option<&tehas_ports::Exact> = None;
    for row in reach.exact.iter().filter(|r| r.is_standing()) {
        // The permission row is the one that holds the closed table and
        // the level to turn; the account row is the other. A pair is
        // one of each, whole, or the reading is refused.
        let turns = row
            .answer
            .as_ref()
            .is_some_and(|a| !a.standings.is_empty() && a.take.contains_key("level"));
        if turns && permission.replace(row).is_some() {
            return StandingRead::Missing;
        }
        if !turns && account.replace(row).is_some() {
            return StandingRead::Missing;
        }
    }
    let (Some(account), Some(permission)) = (account, permission) else {
        return StandingRead::Missing;
    };
    // The pair goes as one: a row of it that never went out is a
    // refusal, never a silence dressed as a result. A row that went and
    // answered nothing is the silence that means no access. Save the
    // permission the component never asked beside an account row that
    // answered for the asked id: as for a bot, that is none, not a
    // refusal (tehas-app/tehas-factory#5243).
    let Some(read) = taken.proof(&account.method, &account.path) else {
        return StandingRead::Missing;
    };
    let Some(got) = taken.proof(&permission.method, &permission.path) else {
        return if read.answered && account.account_is_the_asked(taken, asked) {
            StandingRead::Unasked
        } else {
            StandingRead::Missing
        };
    };
    if !read.answered || !got.answered {
        return StandingRead::Silent;
    }
    if !account.account_is_the_asked(taken, asked) || !permission.account_is_the_asked(taken, asked)
    {
        // Both the id the account row answered and the id the
        // permission row answered are the caller's own, or nothing
        // stands for anyone.
        return StandingRead::Silent;
    }
    if login.is_some_and(|want| {
        !taken
            .text("account-login")
            .is_some_and(|said| said.eq_ignore_ascii_case(want))
    }) {
        // The pair answers the login the caller asked, letter case
        // aside: an account that changed hands between the resolve and
        // the pair reads as a silence (tehas-app/tehas-factory#5587).
        return StandingRead::Silent;
    }
    StandingRead::Stands(match permission.standing(taken) {
        tehas_ports::reach::StandingLevel::None => Standing::None,
        tehas_ports::reach::StandingLevel::Read => Standing::Read,
        tehas_ports::reach::StandingLevel::Triage => Standing::Triage,
        tehas_ports::reach::StandingLevel::Write => Standing::Write,
        tehas_ports::reach::StandingLevel::Maintain => Standing::Maintain,
        tehas_ports::reach::StandingLevel::Admin => Standing::Admin,
    })
}

/// The end of the standing call: the host's reading of the pair gives
/// the level, and the served ok of the component may lower it and never
/// raise it: the end is the lower of the two words. A served standing
/// beside a pair that reads none is a lie told by a component that
/// cannot make one stand: the call is refused whole
/// (tehas-app/tehas-factory#5243).
pub fn standing_end(served: Standing, read: StandingRead) -> Got<Standing> {
    match read {
        // The component's word may lower the read level and never
        // raise it, so the end is the lower of the two.
        StandingRead::Stands(standing) => Ok(standing.min(served)),
        StandingRead::Silent if served == Standing::None => Ok(Standing::None),
        StandingRead::Silent | StandingRead::Missing => Err(Outcome::Refused(Refusal::Invalid)),
        // None is the lowest there is: the component's word may lower
        // an unasked permission to none and never raise it.
        StandingRead::Unasked if served == Standing::None => Ok(Standing::None),
        StandingRead::Unasked => Err(Outcome::Refused(Refusal::Invalid)),
        StandingRead::Unread => Err(Outcome::Unread(Unread::Malformed)),
    }
}

/// The store's data answers the adapter's `http` import, the gate of the
/// call in flight, and the shim sends a sink's request through it too; it
/// holds the files a write call is given, which the adapter's `blobs`
/// import reads.
impl<T: AsMut<dyn ResourceLimiter> + Http + Sinks + Given + Send + 'static> Site for Adapter<T> {
    /// The naming of the instance, spoken once by the host before the
    /// instance's first call. It goes raw, not through the bindings:
    /// the host's own view of the world is written without the export
    /// so that a copy built before the naming still instantiates
    /// (`name_repository`, the build recipe); a copy that has no export
    /// to hear it hears nothing and serves as it did.
    fn configure_instance(&self, words: &InstanceWords) {
        // The words stand beside the pass for the rest of the instance's
        // life: each handle opened after the naming carries them, and a
        // code host remote is held to the project they name.
        *self.project.lock().unwrap_or_else(|p| p.into_inner()) = Some(words.clone());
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
        Ok(Box::new(BlueprintsHandle(
            self.blueprint_reads(by, caller)?,
        )))
    }

    /// The write resource, beside the read handle this site opens for the
    /// same actor and caller, as `ticket_writes` pairs them (10.2, Q-12).
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        let reads = self.blueprint_reads(by, caller)?;
        let writes = self.write_open(PortName::Blueprints, by, caller, |g, s, by, caller| {
            g.blueprint_writes().call_open(s, by, caller)
        })?;
        Ok(Box::new(BlueprintWritesHandle {
            writes,
            reads: BlueprintsHandle(reads),
        }))
    }

    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        let h = self.code_host_reads(by, caller)?;
        let standing = self.identity_beside(by, caller);
        Ok(Box::new(CodeHostHandle(h, self.pin.clone(), standing)))
    }

    /// The write resource, beside the read handle this site opens for the
    /// same actor and caller, as `ticket_writes` pairs them (10.2, Q-12).
    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        let reads = self.code_host_reads(by, caller)?;
        let writes = self.write_open(PortName::CodeHost, by, caller, |g, s, by, caller| {
            g.code_host_writes().call_open(s, by, caller)
        })?;
        Ok(Box::new(CodeHostWritesHandle {
            writes,
            reads: CodeHostHandle(reads, None, self.identity_beside(by, caller)),
        }))
    }

    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        // The code host is opened softly beside it, under the same actor
        // and caller, so the identity can answer the public question of
        // the project from the facts the code host serves; where it opens
        // nowhere, the handle keeps the refusal (tehas-app/tehas-factory#5603).
        let beside = self.codehost_beside(by, caller);
        let h = self.open(PortName::Identity, by, caller, |g, s, by, caller| {
            g.identity().call_open(s, by, caller)
        })?;
        Ok(Box::new(IdentityHandle(h, beside)))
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
            Ok(mut h) => {
                h.beside = self.beside_board(by, caller)?;
                Ok(Box::new(BoardHandle(h)))
            }
            Err(o) if o == LATER => Ok(Box::new(Join {
                tickets: self.tickets(by, caller)?,
                blueprints: self.blueprints(by, caller)?,
                code_host: self.code_host(by, caller)?,
                links: Arc::clone(&self.links),
            })),
            Err(o) => Err(o),
        }
    }

    /// The runs resource, which the host's typed view leaves out: opened
    /// off the instance by its name, and refused as unsupported before
    /// anything enters a component that exports none of it.
    fn runs(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Runs + Send>> {
        let h = self.open_export(
            PortName::Runs,
            by,
            caller,
            Some(runs::OPEN),
            |_, i, s, by, caller| runs::open(s, i, by, caller),
        )?;
        Ok(Box::new(runs::RunsHandle(h)))
    }

    /// The adapter's meter, each row read back, none where the call gave
    /// no answer, with the downloads the shim sent itself on their lines.
    /// A view shares its site's meter.
    fn meter(&self) -> Vec<MeterRow> {
        let opened = self
            .unnamed
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let mut rows: Vec<MeterRow> = self
            .site_call(|g, s| g.call_meter(s))
            .map(|rows| {
                rows.into_iter()
                    .map(|r| named_row(from::meter_row(r), &opened))
                    .collect()
            })
            .unwrap_or_default();
        for row in self.sunk.lock().unwrap_or_else(|p| p.into_inner()).iter() {
            metered(&mut rows, row);
        }
        rows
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

    /// The names the adapter answers are held to the text it was given:
    /// each `at + len` inside it, on a character's edge, in order, none
    /// over the next. One name past the rule is the answer's own fault,
    /// and so is a call that gave no answer.
    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        let names = self.site_try(|g, s| g.call_names_in(s, text))?;
        crate::cross::kept_names(names, text)
    }

    /// None where the adapter named no project for the remote, or gave no
    /// answer.
    fn project_of(&self, remote: &GitRemote) -> Option<ProjectName> {
        self.site_call(|g, s| g.call_project_of(s, &remote.as_str().to_string()))
            .flatten()
            .map(ProjectName::new)
    }

    /// None where the adapter has no such page. A link that breaks the
    /// ports' rule is the answer's own fault, and so is a call that gave
    /// no answer.
    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        let page = to::site_page(page);
        self.site_try(|g, s| g.call_page(s, &page))?
            .map(from::web_link)
            .transpose()
    }

    /// A call that gave no answer is true: where the site cannot tell,
    /// the safe side is to hold that the text carries a marker.
    fn holds_marker(&self, text: &str) -> bool {
        self.site_call(|g, s| g.call_holds_marker(s, text))
            .unwrap_or(true)
    }

    /// None where the adapter has no rule for a commit email, or gave no
    /// answer.
    fn commit_email(&self, who: &Account) -> Option<String> {
        let who = to::account(who);
        self.site_call(|g, s| g.call_commit_email(s, &who))
            .flatten()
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
            project: Arc::clone(&self.project),
            sunk: Arc::clone(&self.sunk),
            unnamed: Arc::clone(&self.unnamed),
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
    /// Who opened the handle: the line its downloads are metered on.
    caller: Caller,
    sunk: Sunk,
    handle: ResourceAny,
    until: Option<At>,
    trapped: Cell<u32>,
    past: Cell<u32>,
    /// `bound_pass` of the store's data, kept where the handle is made:
    /// `Drop` may not name the store's `Given`, and the release is armed
    /// as every other entry is.
    arm: fn(&mut Pass<T>, Option<At>, Option<&Entry>, bool),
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
    /// The handle is of the factory's own account: `ours`, or `given`.
    own: bool,
    /// The export that names what the handle's reads do not tell, on a read
    /// handle of the factory's own account whose records hold such a field.
    untold: Option<&'static str>,
    /// Whether the handle's reads tell all, once it has said so
    /// (`Handle::tells`): its answer stays as long as it lives.
    whole: Cell<Option<bool>>,
    /// The handles that answer for this one what its reads do not tell: a
    /// served board's, which has no such export (`Adapter::beside_board`).
    beside: Vec<Handle<T>>,
    /// The handle was opened by no one: a stranger's calls enter bare,
    /// with no credential and no writes (`Given::stranger`).
    bare: bool,
    /// The naming the site carried when the handle opened: the project
    /// its code host remotes are held to. None where the host named none.
    project: Option<InstanceWords>,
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
        // as the calls of its own view, and carries its mark: the
        // release of a handle of nobody is bare like every other entry
        // of it (tehas-app/tehas-factory#5588).
        (self.arm)(&mut pass, self.until, None, self.bare);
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
        self.ask_by(self.until, entry, call, read)
    }

    /// `ask` as one part of a served call that ends by `until`.
    fn ask_by<W, R>(
        &mut self,
        until: Option<At>,
        entry: &Entry,
        call: Call<'_, T, W>,
        read: impl FnOnce(W) -> Got<R>,
    ) -> Got<R> {
        self.ask_export(until, None, entry, typed(call), read)
    }

    /// `ask_by` of an export the host's typed view may leave out: `export`
    /// names it in the site's interface, and `call` is handed the raw
    /// instance to call it off. Where the instance exports no such
    /// function, as a component of an older minor of the world does not,
    /// the call answers `LATER` first: before its deadline is read, before
    /// the pin's question (`confirm`) and before any entry, so nothing is
    /// sent. Past that it is `ask_by`'s call, its bound, deadline, trap
    /// count and `ANSWER` cap all the same. None names no export: a call
    /// of the typed view.
    fn ask_export<W, R>(
        &mut self,
        until: Option<At>,
        export: Option<&str>,
        entry: &Entry,
        call: Reach<'_, T, W>,
        read: impl FnOnce(W) -> Got<R>,
    ) -> Got<R> {
        if let Some(name) = export {
            self.exports(name)?;
        }
        past(until)?;
        let until = self.tells(until)?;
        let until = self.confirm(until)?;
        match self.raw_export(until, Some(entry), call) {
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
    ///
    /// Answers the time the write itself ends by: where the question was
    /// asked, the two share the bound of one served call. With a bound of
    /// its own the write could leave after the caller gave the call up and
    /// looked whether it was made, and the caller would send it again.
    fn confirm(&mut self, until: Option<At>) -> Got<Option<At>> {
        let Some(pin) = &mut self.pin else {
            return Ok(until);
        };
        if self.confirmed.get() {
            return Ok(until);
        }
        let end = Some(cap(until));
        let facts = pin.ask.ask_by(
            end,
            &en_facts(),
            Box::new(|g, s, h| g.code_host().call_facts(s, h)),
            from::facts,
        );
        let id = pin.id.clone();
        self.held(&id, facts)?;
        past(end)?;
        Ok(end)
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

    /// What the host read of the standing pair of the call in flight,
    /// by its two rows and the id the caller itself gave as the
    /// argument, beside the login it asked under where the reading
    /// stands for a login of its own. None where the call armed no pair
    /// at all, which is a refusal in itself
    /// (tehas-app/tehas-factory#5243, tehas-app/tehas-factory#5587).
    fn standing_read(&self, asked: &str, login: Option<&str>) -> Option<StandingRead> {
        let pass = lock(&self.pass);
        pass.store.data().standing_read(asked, login)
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
        self.raw_by(self.until, entry, call)
    }

    /// `raw` as one part of a served call that ends by `until`.
    fn raw_by<W>(
        &self,
        until: Option<At>,
        entry: Option<&Entry>,
        call: Call<'_, T, W>,
    ) -> Result<Result<W, w::Outcome>, Fault> {
        self.raw_export(until, entry, typed(call))
    }

    /// `raw_by` with the raw instance handed to the call beside the
    /// bindings.
    fn raw_export<W>(
        &self,
        until: Option<At>,
        entry: Option<&Entry>,
        call: Reach<'_, T, W>,
    ) -> Result<Result<W, w::Outcome>, Fault> {
        // The handle's actor decides the entry as it enters: the mark of
        // a stranger's handle rides the call from `bound_end`, whatever
        // the port method named.
        let mut pass = lock(&self.pass);
        bound_pass(&mut pass, until, entry, self.bare);
        let Pass {
            store,
            world,
            instance,
        } = &mut *pass;
        call(world.tehas_adapter_site(), instance, store, self.handle).map_err(|e| Fault::of(&e))
    }

    /// `LATER` where the handle's instance exports no function `name` in
    /// the site's interface. The look up enters nothing.
    fn exports(&self, name: &str) -> Got<()> {
        let mut pass = lock(&self.pass);
        let Pass {
            store, instance, ..
        } = &mut *pass;
        site_func(store, instance, name).map(|_| ()).ok_or(LATER)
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
        let until = match past(self.until).and_then(|()| self.tells(self.until)) {
            Ok(until) => until,
            Err(o) => return every(keys, o),
        };
        let answered = match self.raw_by(until, Some(entry), call) {
            Ok(Ok(answered)) => answered,
            Ok(Err(o)) => return every(keys, from::outcome(o)),
            Err(fault) => return every(keys, self.failed_at(&fault)),
        };
        let _bot = from::bot(self.bot);
        matched(keys, answered, read)
    }

    /// A batched read of an aliased document: the keys ten to a port
    /// call, each part on its own entry with its keys' number words from
    /// the one giver, other values and words unchanged, answers joined in
    /// the asked order. `fails` tells its kind: a failed part answers its
    /// own keys, or any part that fails as a whole fails the read with
    /// that word, at once (Decided 131). Parts spend the call's own
    /// hundred requests: past that cap, keys answer its cut (#5604). They
    /// share one bound too, that of a served call, which is what the caller
    /// waits for: a part not asked by then times out with nothing sent, and
    /// the keys read before it keep their answers.
    fn batched<K: Clone + PartialEq, W, R>(
        &mut self,
        entry: &Entry,
        keys: &[K],
        fails: PartFails,
        word: impl Fn(&K) -> Option<String>,
        mut ask: impl FnMut(&[K]) -> Call<'static, T, Vec<W>>,
        read: impl FnMut(W) -> Got<(K, Got<R>)>,
    ) -> Got<Vec<(K, Got<R>)>>
    where
        W: 'static,
    {
        self.batched_export(entry, keys, fails, word, |part| typed(ask(part)), read)
    }

    /// `batched` of an export the host's typed view may leave out: each
    /// part's call is handed the raw instance. Its caller looks first
    /// whether the instance exports it (`exports`).
    fn batched_export<K: Clone + PartialEq, W, R>(
        &mut self,
        entry: &Entry,
        keys: &[K],
        fails: PartFails,
        word: impl Fn(&K) -> Option<String>,
        mut ask: impl FnMut(&[K]) -> Reach<'static, T, Vec<W>>,
        mut read: impl FnMut(W) -> Got<(K, Got<R>)>,
    ) -> Got<Vec<(K, Got<R>)>> {
        past(self.until)?;
        let end = Some(cap(self.until));
        let end = self.tells(end)?;
        let mut out = Vec::with_capacity(keys.len());
        let hundred = grant::Limits::default().call as usize;
        let parts = keys.len().div_ceil(words::ALIASED).min(hundred);
        for part in keys.chunks(words::ALIASED).take(hundred) {
            let nos = part.iter().filter_map(&word).collect::<Vec<_>>();
            let entry = entry.clone().with(words::numbers(&nos));
            let got = match past(end) {
                Err(late) => late,
                Ok(()) => match self.raw_export(end, Some(&entry), ask(part)) {
                    Ok(Ok(answered)) => {
                        let _bot = from::bot(self.bot);
                        out.extend(matched(part, answered, &mut read));
                        continue;
                    }
                    Ok(Err(o)) => from::outcome(o),
                    Err(fault) => self.failed_at(&fault),
                },
            };
            if fails == PartFails::WholeRead {
                return Err(got);
            }
            out.extend(every(part, got));
        }
        let asked = (parts * words::ALIASED).min(keys.len());
        out.extend(keys[asked..].iter().map(|k| (k.clone(), Err(CUT))));
        Ok(out)
    }

    /// The reports of the resource, with this handle's own of its traps,
    /// of its answers past `ANSWER`, and of its writes refused by the pin.
    /// A take the socket did not answer says how it failed: `Err`, and no
    /// rows are invented. A take that traps itself answers `Ok` with the
    /// handle's own counted rows alone: its instance is gone with its
    /// counts, and this take keeps no row of its own.
    fn reports(&mut self, take: Call<'_, T, Vec<w::Report>>) -> Got<Vec<Report>> {
        self.reports_by(typed(take))
    }

    /// `reports` of a resource the host's typed view may leave out, its
    /// take handed the raw instance. A report the component could name
    /// no port of, as one of a port the world's `port-name` does not
    /// hold, is the handle's own port's (`unnamed`).
    fn reports_by(&mut self, take: Reach<'_, T, Vec<w::Report>>) -> Got<Vec<Report>> {
        let mut reports: Vec<Report> = match self.raw_export(self.until, None, take) {
            Ok(Ok(r)) => r.into_iter().map(from::report).collect(),
            Ok(Err(o)) => return Err(from::outcome(o)),
            Err(_) => Vec::new(),
        };
        if unnamed(self.port) {
            for r in reports.iter_mut().filter(|r| r.port == PortName::Unknown) {
                r.port = self.port;
            }
        }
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
        Ok(reports)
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

impl<T: Http + Sinks + Given + Send + 'static> Handle<T> {
    /// A sink's request, sent through the store's `http`, the gate of the
    /// call in flight, on its routes, caps and deadline, and its 200
    /// answer streamed into `into` as it comes (10.2: the component never
    /// holds the bytes, and now neither does the host). Only a 200 answer
    /// carries the file; any other status is read by `refused_status` and
    /// writes nothing. A stream the `limit` cuts short is
    /// `Unread(TooLarge)`, and one a fault cuts short is that fault
    /// (`sink_error`). Either way what was written stays written, and no
    /// answer but `Ok` says the file is whole. A writer that will not take the bytes is
    /// `Unread(Malformed)`, as the ports' fake answers. At or past the
    /// handle's deadline it is not sent. The store's data is told the
    /// sink's bound first, as at every entry: the earlier of the
    /// handle's deadline and the sink's own cap, so the stream is held to
    /// it and counted on its own. It is one call and one point of the
    /// meter, whatever becomes of it and however many redirects it
    /// follows, as the component counts a request it carries itself.
    fn sink(
        &self,
        entry: &Entry,
        req: wh::Outbound,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> Did {
        past(self.until)?;
        let mut row = MeterRow::new(self.caller, self.port, Pool::Calls);
        (row.calls, row.points) = (1, 1);
        metered(
            &mut self.sunk.lock().unwrap_or_else(|p| p.into_inner()),
            &row,
        );
        let mut rec = Recorder { into, broke: false };
        let answer = {
            let mut pass = lock(&self.pass);
            let data = pass.store.data_mut();
            let end = sink_cap(self.until);
            bound_end(data, end, Some(entry), self.bare);
            data.request_sink(req, limit, &mut rec)
        };
        if rec.broke {
            // The writer refused its bytes: whatever the data says the
            // call's end was, the file the caller holds is not whole.
            return Err(Outcome::Unread(Unread::Malformed));
        }
        let answer = answer.map_err(sink_error)?;
        if answer.status != 200 {
            return Err(refused_status(answer.status));
        }
        Ok(())
    }
}

/// The caller's writer a sink's bytes are written through, remembering
/// that it refused: a writer that will not take the bytes is the ports'
/// `Unread(Malformed)`, read after the call from this recorder alone.
struct Recorder<'a> {
    into: &'a mut dyn std::io::Write,
    broke: bool,
}

impl std::io::Write for Recorder<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        match self.into.write(data) {
            Ok(n) => Ok(n),
            Err(e) => {
                self.broke = true;
                Err(e)
            }
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.into.flush()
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
        until: Option<At>,
        entry: &Entry,
        sums: &[&Sum],
        files: &dyn Blobs,
        call: Call<'_, T, W>,
    ) -> Got<Result<Result<W, w::Outcome>, Fault>> {
        let mut pass = lock(&self.pass);
        bound_pass(&mut pass, until, Some(entry), self.bare);
        let Pass { store, world, .. } = &mut *pass;
        store.data_mut().files().give(sums, files)?;
        let answer = call(world.tehas_adapter_site(), &mut *store, self.handle);
        store.data_mut().files().end();
        Ok(answer.map_err(|e| Fault::of(&e)))
    }
}

/// An identity handle over the adapter's `identity` resource, with the
/// code host handle opened softly beside it under the same actor and
/// caller: the plugin gate holds the identity port alone and asks the
/// project's public fact, which is a fact of the code host, so the handle
/// reads it there and answers it itself. Where no code host opened beside
/// it, the public question keeps the refusal the trait gives (tehas-app/
/// tehas-factory#5603).
struct IdentityHandle<T: 'static>(Handle<T>, Option<Handle<T>>);

impl<T: Given + Send + 'static> Reports for IdentityHandle<T> {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.0.reports(Box::new(|g, s, h| {
            g.identity().call_take_reports(s, h).map(Ok)
        }))
    }
}

impl<T: Given + Send + 'static> Identity for IdentityHandle<T> {
    fn me(&mut self) -> Got<Account> {
        let entry = en_me();
        self.0.ask(
            &entry,
            Box::new(|g, s, h| g.identity().call_me(s, h)),
            from::account,
        )
    }

    fn standing(&mut self, who: &AccountId) -> Got<Standing> {
        let entry = en_standing(who);
        let who_asked = who.as_str().to_string();
        // The component still runs the call and its ok is needed: what
        // it says of the account stands for nothing, and its level may
        // lower the host's and never raise it. The
        // id asked is the argument of this very call, the caller's own,
        // carried to the host's reading as it came, never as a word of
        // the component (tehas-app/tehas-factory#5243).
        let asked = who_asked.clone();
        let served = self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.identity().call_standing(s, h, &who_asked)),
            |x| Ok(from::standing(x)),
        )?;
        let read = self
            .0
            .standing_read(&asked, None)
            .unwrap_or(StandingRead::Missing);
        standing_end(served, read)
    }

    fn account_by_login(&mut self, login: &Login) -> Got<Account> {
        let entry = en_account_by_login(login);
        let login = login.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.identity().call_account_by_login(s, h, &login)),
            from::account,
        )
    }

    fn assignable(&mut self, who: &AccountId) -> Got<bool> {
        let entry = en_assignable(who);
        let who = who.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.identity().call_assignable(s, h, &who)),
            Ok,
        )
    }

    /// The public fact of the project, read on the code host that stands
    /// beside this identity: the plugin gate holds the identity port alone
    /// and asks whether everyone may read, since a public project lets
    /// every account the read levels already. A code host that opened
    /// nowhere is the refusal the trait gives, as today; a reading that
    /// fails keeps its own word, so whoever reads the log of the gate sees
    /// that GitHub was not read and not that the host lacks the call
    /// (tehas-app/tehas-factory#5603).
    fn public(&mut self) -> Got<bool> {
        let Some(ch) = &mut self.1 else {
            return Err(Outcome::Refused(Refusal::Unsupported));
        };
        let entry = Entry::of("code-host.facts", vec![]);
        ch.ask(
            &entry,
            Box::new(|g, s, h| g.code_host().call_facts(s, h)),
            from::facts,
        )
        .map(|f| f.public)
    }
}

/// A tickets read handle over the adapter's `tickets` resource.
struct TicketsHandle<T: 'static>(Handle<T>);

fn keys(keys: &[TicketKey]) -> Vec<w::TicketKey> {
    keys.iter().map(to::ticket_key).collect()
}

/// The number text of a key asked by number; a key of no number asks none.
fn by_number_key(k: &TicketKey) -> Option<String> {
    let TicketKey::Number(n) = k else { return None };
    Some(n.get().to_string())
}

impl<T: Given + Send + 'static> Reports for TicketsHandle<T> {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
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
        // Without a window, `Depth::Cut`, the history holds none.
        let asked = history.or(depth.history());
        let entry = en_ticket(key, asked.is_some());
        let key = to::ticket_key(key);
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
        let entry = en_what_is(number).with(words::numbers(&[number.get().to_string()]));
        let number = number.get().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_what_is(s, h, &number)),
            from::item,
        )
    }

    fn what_are(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Item>)> {
        let entry = en_what_are(numbers);
        self.0
            .batched(
                &entry,
                numbers,
                PartFails::OwnKeys,
                |n| Some(n.get().to_string()),
                |part: &[NonZeroU64]| {
                    let asked: Vec<String> = part.iter().map(|n| n.get().to_string()).collect();
                    Box::new(move |g, s, h| g.tickets().call_what_are(s, h, &asked).map(Ok))
                },
                |(n, item)| {
                    Ok((
                        from::nonzero(&n)?,
                        item.map_err(from::outcome).and_then(from::item),
                    ))
                },
            )
            .unwrap_or_else(|o| every(numbers, o))
    }

    fn list(&mut self, filter: &Filter, bound: Bound) -> Got<Whole<TicketDigest>> {
        let entry = en_list(filter, bound);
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
        // The plugin asks the filter itself, as the call's typed argument:
        // the shim gives no filter word of its own, and holds what the
        // plugin does not narrow by.
        let entry = en_recent(filter, first);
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

    fn count(&mut self, filter: &Filter) -> Got<u64> {
        // The plugin asks the filter itself, as in `recent`, and the same
        // of it holds the call.
        let entry = en_count(filter);
        let filter = to::filter(filter);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_count(s, h, &filter)),
            |n| from::decimal(&n),
        )
    }

    fn several(&mut self, keys_: &[TicketKey]) -> Vec<(TicketKey, Got<TicketDigest>)> {
        let entry = en_several(keys_);
        self.0
            .batched(
                &entry,
                keys_,
                PartFails::OwnKeys,
                by_number_key,
                |part: &[TicketKey]| {
                    let asked = keys(part);
                    Box::new(move |g, s, h| g.tickets().call_several(s, h, &asked).map(Ok))
                },
                |(k, d)| {
                    Ok((
                        from::ticket_key(k)?,
                        d.map_err(from::outcome).and_then(from::ticket_digest),
                    ))
                },
            )
            .unwrap_or_else(|o| every(keys_, o))
    }

    fn several_with_closers(&mut self, keys_: &[TicketKey]) -> Vec<(TicketKey, Got<WithCloser>)> {
        let entry = en_several_with_closers(keys_);
        self.0
            .batched(
                &entry,
                keys_,
                PartFails::OwnKeys,
                by_number_key,
                |part: &[TicketKey]| {
                    let asked = keys(part);
                    Box::new(move |g, s, h| {
                        g.tickets().call_several_with_closers(s, h, &asked).map(Ok)
                    })
                },
                |(k, d)| {
                    Ok((
                        from::ticket_key(k)?,
                        d.map_err(from::outcome).and_then(from::with_closer),
                    ))
                },
            )
            .unwrap_or_else(|o| every(keys_, o))
    }

    fn history(
        &mut self,
        key: &TicketKey,
        window: Window,
        only: Option<&[HappenedKind]>,
    ) -> Got<Took<TicketEvent>> {
        let entry = en_history(key, only);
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
        let entry = en_notes(key);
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
        let entry = en_note_edits(id, bound);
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
        let entry = en_blockers(key);
        let key = to::ticket_key(key);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_blockers(s, h, &key)),
            |l| from::whole(l, from::blocker),
        )
    }

    fn parts(&mut self, key: &TicketKey) -> Got<Whole<Part>> {
        let entry = en_parts(key);
        let key = to::ticket_key(key);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_parts(s, h, &key)),
            |l| from::whole(l, from::part),
        )
    }

    fn parts_since(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<PartSince>)> {
        self.0.parts_since(keys)
    }

    fn label_names(&mut self, bound: Bound) -> Got<LabelNames> {
        self.0.label_names(bound)
    }

    fn closed_since(
        &mut self,
        filter: &Filter,
        since: At,
        bound: Bound,
    ) -> Got<Whole<ClosedTicket>> {
        let entry = en_closed_since(filter, since, bound);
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
        let entry = en_search(words, open, first);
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
        let entry = en_filed_by(by, since, bound);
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
        let entry = en_find_marked(key, open);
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
        let entry = en_kinds();
        self.0.ask(
            &entry,
            Box::new(|g, s, h| g.tickets().call_kinds(s, h)),
            |l| from::whole(l, from::kind),
        )
    }

    fn marks(&mut self, bound: Bound) -> Got<Whole<MarkHeld>> {
        let entry = en_marks(bound);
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
        let entry = en_targets(bound);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.tickets().call_targets(s, h, bound.get())),
            |l| {
                at_most(l.len(), bound.get())?;
                from::whole(l, from::target)
            },
        )
    }

    fn delta(&mut self, from_: Option<&Cursor>, bound: Bound) -> Got<TicketDelta> {
        let entry = en_delta(from_, bound);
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
        let entry = en_new_ticket_link(title, text);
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
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        let mut reports = self.reads.take_reports()?;
        reports.extend(self.writes.reports(Box::new(|g, s, h| {
            g.ticket_writes().call_take_reports(s, h).map(Ok)
        }))?);
        Ok(reports)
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

    fn parts_since(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<PartSince>)> {
        self.reads.parts_since(keys)
    }

    fn label_names(&mut self, bound: Bound) -> Got<LabelNames> {
        self.reads.label_names(bound)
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
        let entry = en_apply(key);
        let asked = first_part(step);
        let stopped = |why: Outcome| {
            let mut out = Applied::default();
            out.stopped = asked.map(|part| (part, why.clone()));
            (out, None)
        };
        if let Err(o) = past(self.writes.until) {
            return stopped(o);
        }
        let end = match self.writes.confirm(self.writes.until) {
            Ok(end) => end,
            Err(o) => return stopped(o),
        };
        let key = to::ticket_key(key);
        let step = to::step(step);
        match self.writes.raw_by(
            end,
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
        let entry = en_prepare();
        past(self.writes.until).map_err(Unprepared::from)?;
        let end = (self.writes.confirm(self.writes.until)).map_err(Unprepared::from)?;
        match self.writes.raw_by(
            end,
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
        let entry = en_prepare_one();
        let mark = to::mark(mark);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_prepare_one(s, h, &mark)),
        )
    }

    fn ensure_mark(&mut self, spec: &MarkSpec) -> Did {
        let entry = en_ensure_mark();
        let spec = to::mark_spec(spec);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_ensure_mark(s, h, &spec)),
        )
    }

    fn mark(&mut self, key: &TicketKey, mark: &Mark) -> Did {
        let entry = en_mark(key);
        let key = to::ticket_key(key);
        let mark = to::mark(mark);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_mark(s, h, &key, &mark)),
        )
    }

    fn unmark(&mut self, key: &TicketKey, mark: &Mark) -> Did {
        let entry = en_unmark(key);
        let key = to::ticket_key(key);
        let mark = to::mark(mark);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_unmark(s, h, &key, &mark)),
        )
    }

    fn close(&mut self, key: &TicketKey, reason: &CloseReason) -> Did {
        let entry = en_close(key);
        let key = to::ticket_key(key);
        let reason = to::close_reason(reason);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_close(s, h, &key, &reason)),
        )
    }

    fn close_at(&mut self, key: &TicketKey, reason: &CloseReason) -> Closed {
        let entry = en_close_at(key);
        let key = to::ticket_key(key);
        let reason = to::close_reason(reason);
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_close_at(s, h, &key, &reason)),
            |t| Ok(t.map(At::new)),
        )
    }

    fn note(&mut self, key: &TicketKey, body: &str, markers: &[Marker]) -> Got<Posted<CommentId>> {
        let entry = en_note(key, body);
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
        let entry = en_file();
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
        let entry = en_edit(key, title, text);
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

    fn set_kind(&mut self, key: &TicketKey, kind: Option<&Kind>) -> Did {
        let entry = en_set_kind(key);
        let key = to::ticket_key(key);
        let kind = kind.map(to::kind);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_set_kind(s, h, &key, kind.as_ref())),
        )
    }

    fn wait_on(&mut self, key: &TicketKey, on: &Item) -> Did {
        let entry = en_wait_on(key);
        let key = to::ticket_key(key);
        let on = to::item(on);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_wait_on(s, h, &key, &on)),
        )
    }

    fn stop_waiting(&mut self, key: &TicketKey, on: &Item) -> Did {
        let entry = en_stop_waiting(key);
        let key = to::ticket_key(key);
        let on = to::item(on);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_stop_waiting(s, h, &key, &on)),
        )
    }

    fn assign(&mut self, key: &TicketKey, who: &AccountId) -> Did {
        let entry = en_assign(key, who);
        let key = to::ticket_key(key);
        let who = who.as_str().to_string();
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_assign(s, h, &key, &who)),
        )
    }

    fn add_part(&mut self, parent: &TicketKey, child: &TicketKey) -> Did {
        let entry = en_add_part(parent, child);
        let parent = to::ticket_key(parent);
        let child = to::ticket_key(child);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_add_part(s, h, &parent, &child)),
        )
    }

    fn new_target(&mut self, title: &str, due: Option<At>) -> Got<TargetId> {
        let entry = en_new_target(title, due);
        let title = title.to_string();
        let due = due.map(|a| a.secs());
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_new_target(s, h, &title, due)),
            |t| Ok(TargetId::new(t)),
        )
    }

    fn edit_target(&mut self, id: &TargetId, edit: &TargetEdit) -> Did {
        let entry = en_edit_target(id.as_str());
        let id = id.as_str().to_string();
        let edit = to::target_edit(edit);
        self.did(
            &entry,
            Box::new(move |g, s, h| g.ticket_writes().call_edit_target(s, h, &id, &edit)),
        )
    }

    fn set_target(&mut self, key: &TicketKey, target: Option<&TargetId>) -> Did {
        let entry = en_set_target(key, target);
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
    fn take_reports(&mut self) -> Got<Vec<Report>> {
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

impl<T: Http + Sinks + Given + Send + 'static> Blueprints for BlueprintsHandle<T> {
    fn untold(&self) -> Vec<Untold> {
        self.0.untold_said(reads::BLUEPRINTS_UNTOLD)
    }

    fn blueprint(&mut self, no: BlueprintNo, depth: Depth) -> Got<Blueprint> {
        let entry = en_blueprint(no);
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
        let entry = en_bp_several(nos_);
        let window = depth.notes();
        let depth = to::depth(&depth);
        self.0
            .batched(
                &entry,
                nos_,
                PartFails::OwnKeys,
                |n| Some(n.get().to_string()),
                |part: &[BlueprintNo]| {
                    let asked = nos(part);
                    Box::new(move |g, s, h| {
                        g.blueprints().call_several(s, h, &asked, depth).map(Ok)
                    })
                },
                |(n, b)| {
                    let b = b.map_err(from::outcome).and_then(|b| {
                        taken(b.comments.items.len(), b.comments.more, window)?;
                        from::blueprint(b)
                    });
                    Ok((from::blueprint_no(&n)?, b))
                },
            )
            .unwrap_or_else(|o| every(nos_, o))
    }

    fn comments(&mut self, no: BlueprintNo, bound: Bound) -> Got<Whole<Comment>> {
        let entry = en_bp_comments(no, bound);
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
        let entry = en_comments_by_id(ids_);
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
        let entry = en_body_edits(no, bound);
        let no = to::blueprint_no(no);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.blueprints().call_body_edits(s, h, &no, bound.get())),
            |l| edits(Ok(l), bound),
        )
    }

    fn body_edits_of(
        &mut self,
        nos_: &[BlueprintNo],
        bound: Bound,
    ) -> Vec<(BlueprintNo, Got<Whole<Edit>>)> {
        let entry = en_body_edits_of(nos_, bound);
        self.0
            .batched(
                &entry,
                nos_,
                PartFails::OwnKeys,
                |n| Some(n.get().to_string()),
                |part: &[BlueprintNo]| {
                    let asked = nos(part);
                    Box::new(move |g, s, h| {
                        g.blueprints()
                            .call_body_edits_of(s, h, &asked, bound.get())
                            .map(Ok)
                    })
                },
                |(n, l)| Ok((from::blueprint_no(&n)?, edits(l, bound))),
            )
            .unwrap_or_else(|o| every(nos_, o))
    }

    /// The read's own failure is the read's: a part that fails as a whole
    /// fails the read with its word, at once; a failure naming one number
    /// stays that number's, as `body_edits_of` gives it (Decided 131).
    fn body_edits_together(
        &mut self,
        nos_: &[BlueprintNo],
        bound: Bound,
    ) -> Got<Vec<(BlueprintNo, Got<Whole<Edit>>)>> {
        let entry = en_body_edits_together(nos_, bound);
        self.0.batched(
            &entry,
            nos_,
            PartFails::WholeRead,
            |n| Some(n.get().to_string()),
            |part: &[BlueprintNo]| {
                let asked = nos(part);
                Box::new(move |g, s, h| {
                    g.blueprints()
                        .call_body_edits_together(s, h, &asked, bound.get())
                })
            },
            |(n, l)| Ok((from::blueprint_no(&n)?, edits(l, bound))),
        )
    }

    fn search(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> Got<Took<BlueprintHit>> {
        let entry = en_bp_search(words, open, first);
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
        let entry = en_attachments(no);
        let no = to::blueprint_no(no);
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.blueprints().call_attachments(s, h, &no)),
            |l| from::whole(l, from::attachment),
        )
    }

    /// The files a text links to: the answer, or how the call gave none.
    /// A fault is counted as the handle's own, and no list is invented.
    fn attachments_in(&self, text: &str) -> Got<Vec<Attachment>> {
        let entry = en_attachments_in(text);
        let text = text.to_string();
        match self.0.raw(
            Some(&entry),
            Box::new(move |g, s, h| g.blueprints().call_attachments_in(s, h, &text).map(Ok)),
        ) {
            Ok(Ok(found)) => from::list(found, from::attachment),
            Ok(Err(o)) => Err(from::outcome(o)),
            Err(fault) => Err(self.0.failed_at(&fault)),
        }
    }

    /// A sink (10.2): the adapter answers the request that fetches the
    /// attachment, and the shim sends it and writes the answer into
    /// `into`, at most `limit` bytes (`Handle::sink`).
    fn fetch(&mut self, a: &AttachmentId, limit: u64, into: &mut dyn std::io::Write) -> Did {
        let entry = en_fetch(a.as_str(), limit);
        let a = a.as_str().to_string();
        let most = limit.to_string();
        let req = self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.blueprints().call_fetch(s, h, &a, &most)),
            Ok,
        )?;
        self.0.sink(&entry, req, limit, into)
    }

    fn delta(&mut self, from_: Option<&Cursor>, bound: Bound) -> Got<BlueprintDelta> {
        let entry = en_bp_delta(from_, bound);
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
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        let mut reports = self.reads.take_reports()?;
        reports.extend(self.writes.reports(Box::new(|g, s, h| {
            g.blueprint_writes().call_take_reports(s, h).map(Ok)
        }))?);
        Ok(reports)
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

impl<T: Http + Sinks + Given + Send + 'static> Blueprints for BlueprintWritesHandle<T> {
    fn untold(&self) -> Vec<Untold> {
        self.reads.untold()
    }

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

    fn attachments_in(&self, text: &str) -> Got<Vec<Attachment>> {
        self.reads.attachments_in(text)
    }

    fn fetch(&mut self, a: &AttachmentId, limit: u64, into: &mut dyn std::io::Write) -> Did {
        self.reads.fetch(a, limit, into)
    }

    fn delta(&mut self, from_: Option<&Cursor>, bound: Bound) -> Got<BlueprintDelta> {
        self.reads.delta(from_, bound)
    }
}

impl<T: Http + Sinks + Given + Send + 'static> BlueprintWrites for BlueprintWritesHandle<T> {
    fn open(&mut self, new: &NewBlueprint) -> Got<Posted<BlueprintNo>> {
        let entry = en_open_blueprint();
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
        let entry = en_bp_edit(no, title, body);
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
        let entry = en_bp_comment(no, body);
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
        let entry = en_edit_comment(id.as_str(), body, self.writes.bot);
        // The factory edits its own comments alone, as in tree: the
        // handle is the factory's and knows the bot id, and the comment,
        // read first on the read side, is the factory's. Else nothing is
        // sent. The pin is held first, as for every write, so a wrong pin
        // spends no read of the author.
        let bot = match self.writes.bot {
            Some(bot) if self.writes.ours => bot,
            _ => return Err(Outcome::Forbidden),
        };
        // The read and the edit share the bound of one served call, as a
        // pinned write does with its question (`Handle::confirm`).
        let end = Some(cap(self.writes.until));
        past(end)?;
        self.writes.confirm(end)?;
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
        self.writes.ask_by(
            end,
            &entry,
            Box::new(move |g, s, h| {
                g.blueprint_writes()
                    .call_edit_comment(s, h, &id, &body, &markers, &since)
            }),
            from::web_link,
        )
    }
}

/// A code host read handle over the adapter's `code-host` resource, the
/// id on record its push remote is held to (#3437: a push is a write),
/// and the identity handle its `may_write` reads the standing pair
/// through (tehas-app/tehas-factory#5587), opened beside it by the one
/// helper of both handle makers, with the same actor and caller: the
/// port gives the write handle the reads too, so a yes asked there is
/// answered the same way as on the read handle, never refused for ever
/// for want of the reading. The pin stands None beside a write handle,
/// which holds its pushes to the site's own record. Where the identity
/// port opened no handle, a yes of the component is refused, never
/// passed on.
struct CodeHostHandle<T: 'static>(Handle<T>, Option<ProjectId>, Option<Handle<T>>);

impl<T: Given + Send + 'static> Reports for CodeHostHandle<T> {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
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
/// The remote's authority and its path, read by the grammar over the
/// whole text, or `None` where the grammar reads no remote.
fn remote_form(text: &str) -> Option<(String, &str)> {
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
    remote_path(path).then_some((authority, path))
}

fn remote_authority(text: &str) -> Option<String> {
    remote_form(text).map(|(authority, _)| authority)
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

/// Whether a remote's path is the instance's project: whole, in any
/// case, with one last `.git` and one last `/` let go of. The words are
/// the naming's, exactly as the instance carries them. Where the host
/// named no project the path is held to nothing, as an unnamed site
/// serves as it did.
fn project_holds(project: Option<&InstanceWords>, text: &str) -> bool {
    let Some(project) = project else {
        return true;
    };
    let Some((_, path)) = remote_form(text) else {
        return false;
    };
    let want = format!("{}/{}", project.owner, project.name).to_ascii_lowercase();
    let path = path.strip_suffix('/').unwrap_or(path).to_ascii_lowercase();
    path.strip_suffix(".git").unwrap_or(&path) == want
}

impl<T: Http + Sinks + Given + Send + 'static> CodeHost for CodeHostHandle<T> {
    fn untold(&self) -> Vec<Untold> {
        self.0.untold_said(reads::CODE_HOST_UNTOLD)
    }

    fn facts(&mut self) -> Got<Facts> {
        let entry = en_facts();
        self.0.ask(
            &entry,
            Box::new(|g, s, h| g.code_host().call_facts(s, h)),
            from::facts,
        )
    }

    fn branch(&mut self, name: &Branch) -> Got<Option<CommitId>> {
        let entry = en_branch(name);
        let name = name.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_branch(s, h, &name)),
            |c| c.map(commit).transpose(),
        )
    }

    /// An answer past `limit` is `Unread(TooLarge)`: the adapter was asked
    /// for at most `limit` bytes. The bytes are in the host before the
    /// check: wasmtime 51 copies a `list<u8>` whole as it lifts it, and its
    /// lazy `WasmList` is read only after the export's post-return, which
    /// may free it. `ANSWER` caps the copy.
    fn file(&mut self, path: &RepoPath, at: &Rev, limit: u64) -> Got<Vec<u8>> {
        let entry = en_ch_file(path, limit);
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

    /// The digests the filter takes, asked a hundred parts at most: more
    /// numbers than the parts hold answer the read's cut before any request.
    /// The parts share the bound of one served call, as `Handle::batched`'s.
    fn changes(&mut self, filter: &ChangeFilter, bound: Bound) -> Got<Whole<ChangeDigest>> {
        let hundred = grant::Limits::default().call as usize;
        let nums = &filter.numbers;
        if nums.len() > hundred * words::ALIASED {
            return Err(CUT);
        }
        let parts: Vec<&[ChangeNo]> = if nums.is_empty() {
            vec![&[]]
        } else {
            nums.chunks(words::ALIASED).take(hundred).collect()
        };
        let end = Some(cap(self.0.until));
        let mut all = Vec::new();
        for numbers in parts {
            let mut f = filter.clone();
            f.numbers = numbers.to_vec();
            let entry = en_changes(&f, bound);
            let arg = to::change_filter(&f);
            all.extend(
                self.0
                    .ask_by(
                        end,
                        &entry,
                        Box::new(move |g, s, h| {
                            g.code_host().call_changes(s, h, &arg, bound.get())
                        }),
                        |l| from::whole(l, from::change_digest),
                    )?
                    .into_items(),
            );
        }
        at_most(all.len(), bound.get())?;
        Ok(Whole::new(all))
    }

    fn change(&mut self, no: ChangeNo, bound: Bound) -> Got<Change> {
        let entry = en_change(no, bound);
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
        let entry = en_changed_files(no, bound);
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
        let entry = en_activity(no);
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
        let entry = en_reviews(no, bound);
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
        let entry = en_review_comments(no, bound);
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
        let entry = en_conversation(no, bound);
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

    /// The word of the component may lower and never raise: its no is
    /// the answer whole, asked with no host reading after it, since a
    /// no may never raise anyone. Its yes stands only beside the host's
    /// own reading of the standing pair by the id the resolve gave for
    /// the asked login, and the end is the standing call's served word
    /// and that read as everywhere else: the component that says yes to
    /// the write and read to the standing gets no, neither word raising
    /// the other. Where the handle is not open, or the pair is not
    /// read, the yes is refused and never passed on
    /// (tehas-app/tehas-factory#5587).
    fn may_write(&mut self, who: &Login) -> Got<bool> {
        let entry = en_may_write(who);
        let asked = who.as_str().to_string();
        let served = self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_may_write(s, h, &asked)),
            Ok,
        )?;
        if !served {
            return Ok(false);
        }
        let (said, read) = match self.2.as_mut() {
            None => (Standing::None, StandingRead::Missing),
            Some(idh) => {
                let login = who.as_str().to_string();
                let at = en_account_by_login(who);
                let asked_login = login.clone();
                let account = idh.ask(
                    &at,
                    Box::new(move |g, s, h| g.identity().call_account_by_login(s, h, &asked_login)),
                    from::account,
                )?;
                match account.id {
                    None => (Standing::None, StandingRead::Missing),
                    Some(id) => {
                        let asked_id = id.as_str().to_string();
                        let entry = en_standing(&id);
                        let who_asked = asked_id.clone();
                        // The pair's rows ride this call; the word the
                        // component speaks of the standing lowers the
                        // answer as everywhere else, and never raises it.
                        let said = idh.ask(
                            &entry,
                            Box::new(move |g, s, h| g.identity().call_standing(s, h, &who_asked)),
                            |x| Ok(from::standing(x)),
                        )?;
                        let read = idh
                            .standing_read(&asked_id, Some(&login))
                            .unwrap_or(StandingRead::Missing);
                        (said, read)
                    }
                }
            }
        };
        Ok(standing_end(said, read)? >= Standing::Write)
    }

    fn checks(&mut self, at: &CommitId, name: Option<&str>) -> Got<Checks> {
        let entry = en_checks(at, name);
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
        let entry = en_branch_checks(branch, name);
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
        let entry = en_tags(bound);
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
        let entry = en_recent_tags(first);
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
        let entry = en_resolve_tag(name);
        let name = name.as_str().to_string();
        self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_resolve_tag(s, h, &name)),
            commit,
        )
    }

    fn releases(&mut self, bound: Bound) -> Got<Whole<Release>> {
        let entry = en_releases(bound);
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
        let entry = en_recent_releases(first);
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
        let entry = en_latest_release();
        self.0.ask(
            &entry,
            Box::new(|g, s, h| g.code_host().call_latest_release(s, h)),
            |r| r.map(from::release).transpose(),
        )
    }

    fn release(&mut self, tag: &TagName) -> Got<Release> {
        let entry = en_release(tag);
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
        let entry = en_download(tag, file, limit);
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
        let entry = en_archive(at, limit);
        let at = at.as_str().to_string();
        let most = limit.to_string();
        let req = self.0.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host().call_archive(s, h, &at, &most)),
            Ok,
        )?;
        self.0.sink(&entry, req, limit, into)
    }

    fn delta(&mut self, from_: Option<&Cursor>, bound: Bound) -> Got<ChangeDelta> {
        let entry = en_ch_delta(from_, bound);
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
    /// answers the refusal outcome and crosses nowhere. Its path must be
    /// the instance's project, the naming's words, fetched or pushed
    /// alike: a URL of another project answers the same refusal, on the
    /// spot, before anything is fetched or cloned. A push remote of a
    /// pinned handle confirms the project's id first, once, as a write
    /// handle's first write does.
    fn remote(&mut self, access: Access) -> Got<Remote> {
        let entry = en_remote();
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
        if !project_holds(self.0.project.as_ref(), remote.url.as_str()) {
            return Err(Outcome::Refused(Refusal::Invalid));
        }
        Ok(remote)
    }

    /// A sink, as `download`: the request that fetches the change's diff.
    /// The export is the minor's: a component of the older minor is asked
    /// nothing.
    fn diff(&mut self, no: ChangeNo, limit: u64, into: &mut dyn std::io::Write) -> Did {
        let entry = en_diff(no, limit);
        let no = no.get().to_string();
        let most = limit.to_string();
        let req: wh::Outbound = self.0.ask_export(
            self.0.until,
            Some(DIFF),
            &entry,
            Box::new(move |_, i, s, h| reached(s, i, DIFF, (h, no.as_str(), most.as_str()))),
            Ok,
        )?;
        self.0.sink(&entry, req, limit, into)
    }

    fn merge_ways(&mut self) -> Got<MergeWays> {
        let entry = en_merge_ways();
        self.0.ask_export(
            self.0.until,
            Some(MERGE_WAYS),
            &entry,
            Box::new(|_, i, s, h| reached(s, i, MERGE_WAYS, (h,))),
            from::merge_ways,
        )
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
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        let mut reports = self.reads.take_reports()?;
        reports.extend(self.writes.reports(Box::new(|g, s, h| {
            g.code_host_writes().call_take_reports(s, h).map(Ok)
        }))?);
        Ok(reports)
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

impl<T: Http + Sinks + Given + Send + 'static> CodeHost for CodeHostWritesHandle<T> {
    fn untold(&self) -> Vec<Untold> {
        self.reads.untold()
    }

    fn facts(&mut self) -> Got<Facts> {
        self.reads.facts()
    }

    fn branch(&mut self, name: &Branch) -> Got<Option<CommitId>> {
        self.reads.branch(name)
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

    fn delta(&mut self, from_: Option<&Cursor>, bound: Bound) -> Got<ChangeDelta> {
        self.reads.delta(from_, bound)
    }

    /// A push remote is held to the write handle's own pin.
    fn remote(&mut self, access: Access) -> Got<Remote> {
        if access == Access::Push {
            self.writes.confirm(self.writes.until)?;
        }
        self.reads.remote(access)
    }

    fn diff(&mut self, no: ChangeNo, limit: u64, into: &mut dyn std::io::Write) -> Did {
        self.reads.diff(no, limit, into)
    }

    fn merge_ways(&mut self) -> Got<MergeWays> {
        self.reads.merge_ways()
    }
}

impl<T: Http + Sinks + Given + Send + 'static> CodeHostWrites for CodeHostWritesHandle<T> {
    fn open_change(&mut self, new: &NewChange) -> Got<Posted<ChangeNo>> {
        let entry = en_open_change();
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
        let entry = en_edit_change(no, title, body);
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
        let entry = en_mark_change(no);
        let no = no.get().to_string();
        let mark = to::mark(mark);
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host_writes().call_mark_change(s, h, &no, &mark)),
            Ok,
        )
    }

    fn unmark_change(&mut self, no: ChangeNo, mark: &Mark) -> Did {
        let entry = en_unmark_change(no);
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
        let entry = en_comment_change(no, body);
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
        let entry = en_close_change(no);
        let no = no.get().to_string();
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host_writes().call_close_change(s, h, &no)),
            Ok,
        )
    }

    fn merge(&mut self, no: ChangeNo, head: &CommitId, how: MergeHow) -> Did {
        let entry = en_merge(no, head);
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
        let entry = en_propose(&p.branch, &p.files);
        let stopped = |why: Outcome| {
            let mut out = Applied::default();
            out.stopped = Some((ProposalPart::Branch, why));
            out
        };
        past(self.writes.until).map_err(stopped)?;
        let end = self.writes.confirm(self.writes.until).map_err(stopped)?;
        let sums: Vec<&Sum> = p.files.iter().map(|(_, sum)| sum).collect();
        let proposal = to::proposal(p);
        match self
            .writes
            .given(
                end,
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
        let entry = en_tag(name, at);
        let name = name.as_str().to_string();
        let at = at.as_str().to_string();
        self.writes.ask(
            &entry,
            Box::new(move |g, s, h| g.code_host_writes().call_tag(s, h, &name, &at)),
            Ok,
        )
    }

    fn set_draft(&mut self, no: ChangeNo, draft: bool) -> Did {
        let entry = en_set_draft(no, draft);
        let no = no.get().to_string();
        self.writes.ask_export(
            self.writes.until,
            Some(SET_DRAFT),
            &entry,
            Box::new(move |_, i, s, h| reached(s, i, SET_DRAFT, (h, no.as_str(), draft))),
            Ok,
        )
    }

    /// `LATER` where the component exports no merge-as: the look up
    /// enters nothing.
    fn merges_as(&mut self) -> Did {
        self.writes.exports(MERGE_AS)
    }

    /// `merge`'s head pin, with the base, the subject and the drop of the
    /// head. The export is looked for first: a component of the older minor
    /// is asked nothing, not even the change. The base is the adapter's to
    /// compare. A merge that drops the head
    /// reads the change before it writes: the branch the write deletes is
    /// the change's own head, never one the adapter names, and a head in
    /// another project, or the project's default branch, refuses the merge
    /// `Refused(Invalid)` with nothing written. A branch the answer names
    /// is held to that one (`from::left_branch`): any other is `Unread`,
    /// and the host's log says which it was (`Given::misnamed`).
    fn merge_as(
        &mut self,
        no: ChangeNo,
        head: &CommitId,
        base: &Branch,
        how: MergeHow,
        subject: Option<&str>,
        drop_head: bool,
    ) -> Got<Option<Branch>> {
        self.merges_as()?;
        let dropped = if drop_head {
            let change = self.reads.change(no, tehas_ports::ALL_MAX)?.digest;
            let default = self.reads.facts()?.default_branch;
            if change.from_fork || change.head == default {
                return Err(Outcome::Refused(Refusal::Invalid));
            }
            Some(change.head)
        } else {
            None
        };
        let entry = en_merge_as(no, head, subject, dropped.as_ref());
        let change = no;
        let no = no.get().to_string();
        let head = head.as_str().to_string();
        let base = base.as_str().to_string();
        let how = to::merge_how(how);
        let subject = subject.map(str::to_string);
        let left = self.writes.ask_export(
            self.writes.until,
            Some(MERGE_AS),
            &entry,
            Box::new(move |_, i, s, h| {
                reached(
                    s,
                    i,
                    MERGE_AS,
                    (
                        h,
                        no.as_str(),
                        head.as_str(),
                        base.as_str(),
                        how,
                        subject.as_deref(),
                        drop_head,
                    ),
                )
            }),
            |left| Ok(from::left_branch(left, dropped.as_ref())),
        )?;
        left.map_err(|why| {
            let mut pass = lock(&self.writes.pass);
            pass.store.data_mut().misnamed(change, &why);
            why.outcome()
        })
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
/// depth's; its changes to the changes window, and open changes asked for
/// alone to no `more` at any window. Held on the wire, before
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
    // Open changes come whole or not at all: one left out may be the change
    // that closes the ticket, and nobody would know of it.
    if item.changes.more && matches!(ask.changes, Some((ChangeStates::Open, _))) {
        return Err(CUT);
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

impl<T: Given + Send + 'static> BoardHandle<T> {
    /// `work-item` as one part of a served call that ends by `until`.
    fn item_by(&mut self, until: Option<At>, key: &TicketKey, ask: &BoardAsk) -> Got<WorkItem> {
        let entry = en_work_item(key, ask);
        let held = ask;
        let key = to::ticket_key(key);
        let ask = to::board_ask(ask);
        self.0.ask_by(
            until,
            &entry,
            Box::new(move |g, s, h| g.board().call_work_item(s, h, &key, &ask)),
            |i| {
                item_within(&i, held)?;
                from::work_item(i)
            },
        )
    }
}

impl<T: Given + Send + 'static> Reports for BoardHandle<T> {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.0.reports(Box::new(|g, s, h| {
            g.board().call_take_reports(s, h).map(Ok)
        }))
    }
}

impl<T: Given + Send + 'static> Board for BoardHandle<T> {
    fn open_work(&mut self, ask: &BoardAsk, bound: Bound) -> Got<OpenWork> {
        let entry = en_open_work(ask, bound);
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
        self.item_by(self.0.until, key, ask)
    }

    /// A component that does not export the read, or does not serve this
    /// ask of it, is asked `work-item` of each key, one after the other,
    /// all within the bound of the one served call. A call for each key;
    /// its first caller bounds their number.
    fn work_items(
        &mut self,
        keys: &[TicketKey],
        ask: &BoardAsk,
    ) -> Vec<(TicketKey, Got<WorkItem>)> {
        let end = Some(cap(self.0.until));
        let answers = self.0.work_items(keys, ask);
        if !reads::unserved(&answers) {
            return answers;
        }
        let each = keys.iter().map(|key| {
            let item = self.item_by(end, key, ask);
            let mut item = item.and_then(|item| reads::of_its_key(key, item));
            if let Ok(item) = &mut item {
                item.ticket.mentioned_by.clear();
            }
            (key.clone(), item)
        });
        each.collect()
    }

    fn closed_work(
        &mut self,
        ask: &BoardAsk,
        since: At,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        let entry = en_closed_work(ask, since, bound);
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
        let entry = en_target_work(target, bound);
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
        let entry = en_open_changes(ask, bound);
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
        let entry = en_as_blockers(numbers);
        self.0
            .batched(
                &entry,
                numbers,
                PartFails::OwnKeys,
                |n| Some(n.get().to_string()),
                |part: &[NonZeroU64]| {
                    let asked: Vec<String> = part.iter().map(|n| n.get().to_string()).collect();
                    Box::new(move |g, s, h| g.board().call_as_blockers(s, h, &asked).map(Ok))
                },
                |(n, blocker)| {
                    Ok((
                        from::nonzero(&n)?,
                        blocker.map_err(from::outcome).and_then(from::blocker),
                    ))
                },
            )
            .unwrap_or_else(|o| every(numbers, o))
    }
}

/// The rule that holds a remote's URL to the site's hosts, on its own: the
/// forms a remote may take, and the forms the gate's origin rule will not
/// name, judged as the gate judges them. And the cap of a served call,
/// held to the poll's bound less one margin.
#[cfg(test)]
mod laws {
    use super::{
        bound_data, cap, en_merge_as, en_propose, own_comment, project_holds, proposal_files_bytes,
        refuse_remote, remote_authority, remote_holds, secs, Entry, Outcome, Refusal, DIFF,
        MERGE_AS, MERGE_WAYS, REMOTE_PORT, SERVED_CALL_CAP, SET_DRAFT,
    };
    use crate::caller::{MARGIN, POLL_BOUND};
    use std::num::NonZeroU64;
    use tehas_ports as p;

    /// The functions the shim calls off the instance are what the minor
    /// added to the resources 3.0.0 had, each once.
    #[test]
    fn the_exports_called_off_the_instance_are_the_minors() {
        let named: Vec<String> = crate::minor::METHODS
            .iter()
            .map(|(resource, method)| format!("[method]{resource}.{method}"))
            .collect();
        assert_eq!(
            named,
            [
                super::reads::PARTS_SINCE,
                super::reads::LABEL_NAMES,
                super::reads::BLUEPRINTS_UNTOLD,
                super::reads::CODE_HOST_UNTOLD,
                DIFF,
                MERGE_WAYS,
                SET_DRAFT,
                MERGE_AS,
                super::reads::WORK_ITEMS,
            ]
        );
    }

    /// The merge that drops the head carries the change's own branch as
    /// the ref the route binds the delete by, in the form the write sends;
    /// one that keeps the head carries no ref, and a subject rides only
    /// where one is given.
    #[test]
    fn the_merge_as_entry_binds_the_ref_to_the_branch_it_is_given() {
        let no = p::ChangeNo::new(7).unwrap();
        let head = p::CommitId::new("a".repeat(40)).unwrap();
        let branch = p::Branch::new("work").unwrap();
        let dropping = en_merge_as(no, &head, Some("Land"), Some(&branch));
        assert_eq!(dropping.method, "code-host-writes.merge_as");
        assert_eq!(dropping.value("ref"), Some(vec!["heads/work".to_string()]));
        assert_eq!(dropping.value("subject"), Some(vec!["Land".to_string()]));
        assert_eq!(dropping.value("head"), Some(vec!["a".repeat(40)]));
        let keeping = en_merge_as(no, &head, None, None);
        assert_eq!(keeping.value("ref"), None);
        assert_eq!(keeping.value("subject"), None);
        assert_eq!(keeping.value("no"), Some(vec!["7".to_string()]));
    }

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

    /// The naming the laws hold a remote to.
    fn project(owner: &str, name: &str) -> Option<p::InstanceWords> {
        Some(p::InstanceWords {
            owner: owner.to_string(),
            name: name.to_string(),
        })
    }

    /// The instance's project holds the path whole, in any case, with one
    /// last `.git` or one last `/` let go of.
    #[test]
    fn a_remote_of_the_instance_project_holds() {
        let named = project("tehas-app", "tehas-factory");
        for text in [
            "https://good.example/tehas-app/tehas-factory.git",
            "https://good.example/tehas-app/tehas-factory",
            "https://good.example/tehas-app/tehas-factory/",
            "https://good.example/tehas-app/tehas-factory.git/",
            "https://good.example/Tehas-App/Tehas-Factory.GIT",
            "ssh://git@good.example/TEHAS-APP/tehas-factory.git",
            "git@good.example:tehas-app/Tehas-Factory",
        ] {
            assert!(
                project_holds(named.as_ref(), text),
                "the rule refused {text}"
            );
        }
    }

    /// Another project does not hold, with or without a last `.git`, and
    /// a path of a third segment past the project name is no whole match.
    /// An unnamed site holds its paths to nothing, as it web-words
    /// unwired.
    #[test]
    fn a_remote_of_another_project_does_not_hold() {
        let named = project("tehas-app", "tehas-factory");
        for text in [
            "https://good.example/other/repo.git",
            "https://good.example/other/repo",
            "git@good.example:other/repo.git",
            "ssh://git@good.example/tehas-app/other.git",
            "ssh://git@good.example/other/tehas-factory.git",
            "https://good.example/tehas-app/tehas-factory/extra.git",
            "https://good.example/tehas-app.git",
            "https://good.example/tehas-appx/tehas-factory.git",
            "https://good.example/tehas-app/tehas-factoryx.git",
        ] {
            assert!(
                !project_holds(named.as_ref(), text),
                "the rule let {text} through"
            );
        }
        assert!(
            project_holds(None, "https://good.example/other/repo.git"),
            "an unnamed site holds no path"
        );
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

    /// The data that keeps what the shim told it, in the order it was
    /// told: the laws of the entry's arming read the record.
    #[derive(Default)]
    struct Told {
        files: crate::blobs::Files,
        record: Vec<(&'static str, String)>,
    }

    impl crate::blobs::Given for Told {
        fn files(&mut self) -> &mut crate::blobs::Files {
            &mut self.files
        }
        fn bounded(
            &mut self,
            _end: p::At,
            call: Option<(&str, &dyn Fn(&str) -> Option<Vec<String>>)>,
        ) {
            self.record.push((
                "bounded",
                call.map(|(m, _)| m).unwrap_or("<none>").to_string(),
            ));
        }
        fn owner(&mut self, bot: Option<NonZeroU64>) {
            self.record.push(("owner", format!("{bot:?}")));
        }
        fn stranger(&mut self, bare: bool) {
            self.record.push(("stranger", bare.to_string()));
        }
    }

    /// The shim, which knows the actor, says to the data whether the
    /// entry comes on a stranger's handle, before it names the call:
    /// true for a stranger's entry, false for a known one, and false
    /// again where no entry enters, so no mark outlives its handle.
    #[test]
    fn a_strangers_entry_is_told_to_the_data_before_the_call_is_named() {
        let mut d = Told::default();
        let entry = Entry::of("tickets.read", Vec::new());
        bound_data(&mut d, None, Some(&entry), true);
        let told: Vec<(&str, &str)> = d.record.iter().map(|(n, v)| (*n, v.as_str())).collect();
        assert_eq!(
            told,
            [
                ("owner", "None"),
                ("stranger", "true"),
                ("bounded", "tickets.read")
            ],
            "a stranger's entry is told before the call is named"
        );
        let mut d = Told::default();
        bound_data(
            &mut d,
            None,
            Some(&Entry::of("tickets.read", Vec::new())),
            false,
        );
        let told: Vec<(&str, &str)> = d.record.iter().map(|(n, v)| (*n, v.as_str())).collect();
        assert_eq!(
            told,
            [
                ("owner", "None"),
                ("stranger", "false"),
                ("bounded", "tickets.read")
            ],
            "a known handle's entry says false"
        );
        let mut d = Told::default();
        bound_data(&mut d, None, None, false);
        let told: Vec<(&str, &str)> = d.record.iter().map(|(n, v)| (*n, v.as_str())).collect();
        assert_eq!(
            told,
            [
                ("owner", "None"),
                ("stranger", "false"),
                ("bounded", "<none>")
            ],
            "no entry resets the mark, so none outlives its handle"
        );
    }

    /// A stranger's calls are bare, whatever the port method named: a
    /// held call entering on a stranger's handle carries the stranger's
    /// mark too, though it names no method.
    #[test]
    fn a_strangers_held_call_keeps_the_strangers_mark() {
        let mut d = Told::default();
        let entry = Entry {
            held: true,
            ..Entry::of("tickets.read", Vec::new())
        };
        bound_data(&mut d, None, Some(&entry), true);
        let told: Vec<(&str, &str)> = d.record.iter().map(|(n, v)| (*n, v.as_str())).collect();
        assert_eq!(
            told,
            [
                ("owner", "None"),
                ("stranger", "true"),
                ("bounded", "<none>")
            ],
            "a stranger's held call is bare, whatever the method named"
        );
    }

    #[test]
    fn the_proposal_gives_the_host_the_branch_of_its_call() {
        // The call that opens a change names its branch to the host, in
        // the form the ref update's path takes it, the slash of the name
        // kept: the host fills the path from it and the component names
        // no branch of its own (tehas-app/tehas-factory#5609).
        let branch = p::Branch::new("tehas/7-fix-labels").unwrap();
        let entry = en_propose(&branch, &[]);
        assert_eq!(entry.method, "code-host-writes.propose");
        let refs: Vec<&[String]> = entry
            .values
            .iter()
            .filter(|(k, _)| *k == "ref")
            .map(|(_, v)| v.as_slice())
            .collect();
        assert_eq!(refs, [["heads/tehas/7-fix-labels".to_string()].as_slice()]);
    }

    #[test]
    fn the_count_of_a_proposals_files_holds_twice_their_escaped_text() {
        // The files ride the tree as their own text: a quote, a backslash
        // and a line end double their bytes in the body, so the count the
        // entry gives the host holds twice the length of a file of nothing
        // but quotes past half a mebibyte, where the encoded count of four
        // thirds let it slip under the bound and meet the host's refusal
        // past it. A length is written by somebody else: the count of a
        // huge one saturates at the largest number, never wraps to a
        // small one under the bound (tehas-app/tehas-factory#5609).
        let quotes = (512 << 10) + 1;
        let sum = p::Sum {
            sha256: p::Sha256::new("0".repeat(64)).unwrap(),
            len: quotes,
        };
        let path = p::RepoPath::new("docs/CHANGELOG").unwrap();
        let given = proposal_files_bytes(&[(path.clone(), sum)]);
        assert_eq!(given, 2 * quotes + path.as_str().len() as u64 + 512 + 4096);
        assert!(
            given > quotes * 4 / 3,
            "the encoded count no longer holds it"
        );
        let one = p::Sum {
            sha256: p::Sha256::new("f".repeat(64)).unwrap(),
            len: 1,
        };
        let name = p::RepoPath::new("a").unwrap();
        assert_eq!(
            proposal_files_bytes(&[(name, one)]),
            2 + 1 + 512 + 4096,
            "the room per file and the envelope, nothing the caller did not give"
        );
        assert_eq!(
            proposal_files_bytes(&[]),
            4096,
            "a call of no files carries the envelope alone"
        );
        let huge = p::Sum {
            sha256: p::Sha256::new("0".repeat(64)).unwrap(),
            len: u64::MAX,
        };
        assert_eq!(
            proposal_files_bytes(&[(p::RepoPath::new("a").unwrap(), huge)]),
            u64::MAX,
            "a length written by another saturates, and the bound refuses it"
        );
    }
}
