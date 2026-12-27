//! The host's side of a caller socket (10.2, 10.5, 10.6): one connection
//! answered from a `tehas_ports::Site`, the same frames `site` sends read
//! back into the ports' calls. The adapter host answers each caller this
//! way from the shim over its adapter's instance; a test answers it from
//! the ports' `FakeSite`. Either way the caller reaches its ports through
//! the one path, `site::AdapterSite`, and nothing else.
//!
//! The socket decides the port set, never the frame text: a port the
//! socket does not serve is `Forbidden` before any handle opens (10.5). A
//! handle answers only on its own port. Arguments that do not read are
//! `Refused(Invalid)`; a method no port has is `Refused(Unsupported)`.
//! The token handle a call lends is live on the connection's desk while
//! the call runs and dropped when it ends (10.4, `lend`); one that does
//! not read refuses the call. So are the links a board call carries
//! (10.2): the adapter's `Join` reads them through `Desk::links`. So is
//! the factory's own account id an open carries (`bot`), which the shim
//! reads through `Desk::bot` as the handle opens. So is
//! what core sends beside the token: the call's request id, the calling
//! socket's permission bound and the addresses core resolved. One that
//! does not read refuses the call, and a write level on a socket that
//! serves no writes is `Forbidden`, before anything runs.
//!
//! The actor decides what a handle does, on every socket alike
//! (`scopes`): a port, a write or a push remote that its scope does not
//! allow is `Forbidden` here, whatever the site behind would answer.

use std::collections::{BTreeSet, HashMap};
use std::io::{self, ErrorKind, Read};
use std::net::IpAddr;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::Serialize;
use tehas_ports as p;

use crate::caller::{end_of, ANSWER_WAIT, CALL_WAIT};
use crate::frame::{self, Body, Frame, Item, Kind};
use crate::lend::{
    handle_of, links_of, opens_person, person_of, serves_person, Desk, PERSON_OPEN, RENEW,
    SESSION_CALLER,
};
use crate::operator;
use crate::record;
use crate::room;
use crate::scopes;
use crate::site::{meter_rows, realm_name};
use crate::sockets::{self, Port, Socket};
use crate::typed::{decode, encode};
use crate::words::{dns_name, unservable, Cause, Fault, Keys, Stamp};

/// The host's wall clock, seconds since the epoch, for the whole crate: the
/// component keeps none (10.2, "time is call input"), so the host reads it.
pub(crate) fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// The live connections one served socket holds at a time: past it a
/// connection is closed on sight, so callers past their number cannot
/// make threads on the host without end (10.5).
const MAX_CONNECTIONS: usize = 16;

/// The handles one connection may hold at once: past it `open` is
/// refused, so one caller cannot hold handles on the host without end
/// (10.5). A handle the caller drops frees its place (#4447).
const MAX_HANDLES: usize = 32;

/// The method word of a `call` that lets a handle go (#4447).
const DROP: &str = "drop";

/// The most names a call's addresses are given for, and the most
/// addresses of one name. The stamp's own resolver step caps its answer
/// to the same number, so an answer is capped and never refused as
/// unreadable.
const RESOLVED_NAMES: usize = 8;
pub(crate) const NAME_ADDRESSES: usize = 16;

/// The factory's own account id a call carries (`bot`): a number, 0 being
/// none, as the in tree bot drops it. Any other item is `Refused(Invalid)`.
fn bot_of(body: &Body) -> Result<Option<std::num::NonZeroU64>, p::Outcome> {
    match body.get("bot") {
        None => Ok(None),
        Some(item) => item
            .int()
            .and_then(|n| u64::try_from(n).ok())
            .map(std::num::NonZeroU64::new)
            .ok_or(p::Outcome::Refused(p::Refusal::Invalid)),
    }
}

/// What core sent with a call beside its token, read from its frame: the
/// call's request id, 16 bytes; the calling socket's scope, one word of
/// the credential port's scope set; and the addresses core resolved, a
/// map of at most 8 lower case names to at most 16 addresses each. An
/// entry that does not read is `Refused(Invalid)`. The socket decides,
/// never the frame text: on a socket that serves no writes only the two
/// reading words stand, `read` and `files`, and they answer with read
/// levels alone; any other scope on such a socket is `Forbidden`.
fn stamp_of(body: &Body, serve: sockets::Serve) -> Result<Stamp, p::Outcome> {
    let invalid = || p::Outcome::Refused(p::Refusal::Invalid);
    let request = match body.get("request") {
        None => None,
        Some(item) => Some(
            item.bytes()
                .and_then(|b| <[u8; 16]>::try_from(b).ok())
                .ok_or_else(invalid)?,
        ),
    };
    let scope = match body.get("scope") {
        None => None,
        Some(item) => Some(
            item.text()
                .and_then(crate::words::scope_of)
                .ok_or_else(invalid)?,
        ),
    };
    let port = body.text("port").and_then(Port::parse);
    let resolved = match body.get("resolved") {
        None => Vec::new(),
        Some(item) => resolved_of(&item).ok_or_else(invalid)?,
    };
    match serve.caller() {
        Some(socket) => {
            let writes = sockets::serves(socket, Port::TicketWrites);
            if !writes
                && scope.is_some_and(|scope| !matches!(scope, p::Scope::Read | p::Scope::Files))
            {
                return Err(p::Outcome::Forbidden);
            }
        }
        // The agent's two words are held at the reading of the frame,
        // before any credential of it is read; the stamp keeps what
        // passed, and nothing else ever becomes one.
        None => {
            if scope.is_some_and(|scope| !matches!(scope, p::Scope::Agent | p::Scope::Read)) {
                return Err(p::Outcome::Forbidden);
            }
        }
    }
    Ok(Stamp {
        request,
        scope,
        port,
        resolved,
    })
}

/// The addresses of a call's map, by name, or None where it does not
/// read. The unspecified address, a multicast one and the broadcast
/// address are none an upstream answers at.
fn resolved_of(item: &Item) -> Option<Vec<(String, Vec<IpAddr>)>> {
    let Item::Map(entries) = item else {
        return None;
    };
    if entries.is_empty() || entries.len() > RESOLVED_NAMES {
        return None;
    }
    let mut out: Vec<(String, Vec<IpAddr>)> = Vec::new();
    for (name, list) in entries {
        let list = list.list()?;
        if !dns_name(name)
            || out.iter().any(|(n, _)| n == name)
            || list.is_empty()
            || list.len() > NAME_ADDRESSES
        {
            return None;
        }
        let mut addresses = Vec::new();
        for a in list {
            // Judged and kept in its canonical form: an address of four
            // written in six is the address of four.
            let a: IpAddr = a.text()?.parse::<IpAddr>().ok()?.to_canonical();
            if unservable(a) {
                return None;
            }
            addresses.push(a);
        }
        out.push((name.clone(), addresses));
    }
    Some(out)
}

/// One handle a connection opened, by its port.
enum Open {
    Tickets(Box<dyn p::Tickets + Send>),
    TicketWrites(Box<dyn p::TicketWrites + Send>),
    Blueprints(Box<dyn p::Blueprints + Send>),
    BlueprintWrites(Box<dyn p::BlueprintWrites + Send>),
    CodeHost(Box<dyn p::CodeHost + Send>),
    CodeHostWrites(Box<dyn p::CodeHostWrites + Send>),
    Identity(Box<dyn p::Identity + Send>),
    Board(Box<dyn p::Board + Send>),
    Runs(Box<dyn p::Runs + Send>),
}

impl Open {
    fn port(&self) -> Port {
        match self {
            Open::Tickets(_) => Port::Tickets,
            Open::TicketWrites(_) => Port::TicketWrites,
            Open::Blueprints(_) => Port::Blueprints,
            Open::BlueprintWrites(_) => Port::BlueprintWrites,
            Open::CodeHost(_) => Port::CodeHost,
            Open::CodeHostWrites(_) => Port::CodeHostWrites,
            Open::Identity(_) => Port::Identity,
            Open::Board(_) => Port::Board,
            Open::Runs(_) => Port::Runs,
        }
    }
}

/// A handle and the actor it was opened as: each call on it is held to
/// that actor.
struct Opened {
    by: p::Actor,
    on: Open,
}

/// `Forbidden` where the arguments of this call ask more than `by` may:
/// a remote to push to, more than text on a cycle's ticket or blueprint,
/// or a merge of another's change under the merge grant. The arguments are
/// read as the method reads them, and refused alike where they do not.
fn held_to(by: &p::Actor, on: &mut Open, method: &str, a: &Item) -> Result<(), p::Outcome> {
    let port = on.port();
    let allowed = match (port, method) {
        (Port::CodeHost | Port::CodeHostWrites, "remote") => {
            let (access,): (p::Access,) = arg(a)?;
            access != p::Access::Push || scopes::pushes(by)
        }
        (Port::CodeHostWrites, "merge") if scopes::merges_its_own_alone(by) => {
            let (no, _, _): (p::ChangeNo, p::CommitId, p::MergeHow) = arg(a)?;
            its_own(on, no)?
        }
        (Port::CodeHostWrites, "merge-as") if scopes::merges_its_own_alone(by) => {
            let (no, ..): MergeAs = arg(a)?;
            its_own_as(on, no)?
        }
        _ if !scopes::text_alone(by) => true,
        (Port::TicketWrites, "file") => {
            let (new,): (p::NewTicket,) = arg(a)?;
            scopes::bare_ticket(&new)
        }
        (Port::TicketWrites, "note") => {
            let (_, _, markers): (p::TicketKey, String, Vec<p::Marker>) = arg(a)?;
            markers.is_empty()
        }
        (Port::TicketWrites, "edit") => {
            let (_, _, _, markers, _): (
                p::TicketKey,
                Option<String>,
                Option<String>,
                p::MarkerEdit,
                p::Revision,
            ) = arg(a)?;
            scopes::bare_edit(&markers)
        }
        (Port::BlueprintWrites, "open-blueprint") => {
            let (new,): (p::NewBlueprint,) = arg(a)?;
            new.markers.is_empty()
        }
        (Port::BlueprintWrites, "comment") => {
            let (_, _, markers): (p::BlueprintNo, String, Vec<p::Marker>) = arg(a)?;
            markers.is_empty()
        }
        (Port::BlueprintWrites, "edit") => {
            let (_, _, _, markers, _): (
                p::BlueprintNo,
                Option<String>,
                Option<String>,
                p::MarkerEdit,
                p::Revision,
            ) = arg(a)?;
            scopes::bare_edit(&markers)
        }
        _ => true,
    };
    if allowed {
        Ok(())
    } else {
        Err(p::Outcome::Forbidden)
    }
}

/// The arguments of `merge-as`: the change, the head pin, the base
/// it was checked against, the way, the subject where one is given, and whether the head is dropped.
type MergeAs = (
    p::ChangeNo,
    p::CommitId,
    p::Branch,
    p::MergeHow,
    Option<String>,
    bool,
);

/// Whether a merge of change `no` is of a change the factory's own account
/// opened: the change is read first, and one whose reading fails is not
/// merged.
fn its_own(on: &mut Open, no: p::ChangeNo) -> Result<bool, p::Outcome> {
    let Open::CodeHostWrites(h) = on else {
        return Ok(false);
    };
    let author = h.change(no, p::ALL_MAX)?.digest.author;
    Ok(author.is_some_and(|who| who.kind == p::AccountKind::Ours))
}

/// `its_own` of a merge-as: the handle is asked first whether it can
/// merge so at all, and one that cannot, as a component of the older
/// minor, answers its refusal before the change is read, so nothing
/// reaches the site.
fn its_own_as(on: &mut Open, no: p::ChangeNo) -> Result<bool, p::Outcome> {
    if let Open::CodeHostWrites(h) = on {
        h.merges_as()?;
    }
    its_own(on, no)
}

/// A call's answer: the end's item, and the bytes of a stream sent before
/// it as `chunk` frames.
type Answer = Result<(Item, Vec<u8>), p::Outcome>;

/// The arguments of a call as the method's own types.
fn arg<T: DeserializeOwned>(args: &Item) -> Result<T, p::Outcome> {
    decode(args).map_err(|_| p::Outcome::Refused(p::Refusal::Invalid))
}

/// The `end` body of call `call` that carries `item`, or `Unread(Cut)` where
/// its frame is past the most this call takes: an answer is whole or it is
/// cut, and a longer frame would only break the connection, which tells the
/// caller nothing of why. Of a write the word says as much as the broken
/// line did: it may have reached the site.
fn fitting(call: u64, item: Item, cause: Option<Cause>) -> Result<Body, p::Outcome> {
    let mut entries = vec![("ok".to_string(), item)];
    // What a part of the answer could not be read for, where the cure is the
    // upstream's: a caller that does not know it passes it over.
    if let Some(cause) = cause.filter(|c| c.of_a_query()) {
        entries.push(("cause".to_string(), Item::Text(cause.to_string())));
    }
    let frame = Frame {
        v: frame::PROTOCOL_V,
        // The longest number a frame may have, so any fits that does here.
        seq: u64::MAX,
        call,
        kind: Kind::End,
        body: Body::map(entries),
    };
    if !room::fits(frame.size()) {
        return Err(p::Outcome::Unread(p::Unread::Cut));
    }
    Ok(frame.body)
}

/// `answer`, or the forbidden end where it is a failure and the upstream
/// does not know the call's scope word: the cause rides on such an end
/// alone, and tells the caller that no grant is missing. The end says that
/// nothing was sent, so a failure that may have been sent stays what it is.
fn unserved(answer: Answer, cause: Option<Cause>) -> Answer {
    let unsent = |item: &Item| {
        failed(item).is_some_and(|why| {
            !matches!(
                why,
                p::Outcome::Unavailable {
                    sent: p::Sent::Maybe,
                    ..
                } | p::Outcome::Unread(_)
            )
        })
    };
    match answer {
        Ok((item, _)) if cause == Some(Cause::ScopeNotServed) && unsent(&item) => {
            Err(p::Outcome::Forbidden)
        }
        answer => answer,
    }
}

/// A method's own return, whole, as the end's item, or `Unread(Cut)` where
/// the host may not build it for this call (`room`).
fn out<R: Serialize>(answer: &R) -> Answer {
    if !room::admits(answer) {
        return Err(p::Outcome::Unread(p::Unread::Cut));
    }
    encode(answer)
        .map(|item| (item, Vec::new()))
        .map_err(|_| p::Outcome::Unread(p::Unread::Malformed))
}

/// The outcome of a method whose own answer, whole in the end's item, is a
/// failure: for the record alone, the wire carries the item as it is. A
/// method that answers each of its keys failed where every key did, a write
/// of several parts where one stopped it.
fn failed(answer: &Item) -> Option<p::Outcome> {
    // A mark or a part is named beside its outcome.
    let outcome = |why: &Item| {
        let why = why.list().and_then(<[Item]>::last).unwrap_or(why);
        Some(decode(why).unwrap_or(p::Outcome::Unread(p::Unread::Inconsistent)))
    };
    if let Some(each) = answer.list() {
        let stopped = each.first()?.get("stopped");
        if let Some(why) = stopped.filter(|s| **s != Item::Null) {
            return outcome(why);
        }
        let of_key = |pair: &Item| pair.list().and_then(<[Item]>::last).and_then(failed);
        let first = of_key(each.first()?)?;
        return each
            .iter()
            .all(|pair| of_key(pair).is_some())
            .then_some(first);
    }
    let why = answer.get("Err")?;
    outcome(why.get("stopped").unwrap_or(why))
}

/// A stream's method: the bytes it wrote, and its own answer. Where the
/// call has a live writer, the bytes go out on the line as they come and
/// nothing is held here; where it has none, they are gathered and sent
/// after the answer, as ever. What was written stays written whichever
/// way, whatever the method's own end says (tehas-app/tehas-factory#5174).
fn streamed(
    stream: Option<&mut StreamOut<'_, '_>>,
    run: impl FnOnce(&mut dyn std::io::Write) -> p::Did,
) -> Answer {
    match stream {
        // The bytes go out on the line as they come; the end carries the
        // method's own answer alone.
        Some(line) => {
            let did = run(line);
            line.finish();
            let (item, _) = out(&did)?;
            Ok((item, Vec::new()))
        }
        None => {
            let mut bytes = Vec::new();
            let did = run(&mut bytes);
            let (item, _) = out(&did)?;
            Ok((item, bytes))
        }
    }
}

/// The line's own end of a stream: the writer a sink's bytes are made
/// into, so the file goes out chunk to chunk under the profile's credit
/// instead of being held here until it is whole. A chunk the line will
/// not take breaks the call: the bytes written before it stay written,
/// and the connection ends with the call.
struct StreamOut<'a, 'b> {
    peer: &'b mut Peer<'a>,
    call: u64,
    buf: Vec<u8>,
    /// The chunks sent on this call whose ack has not come home: held
    /// across the writes, so the line runs at its credit instead of one
    /// chunk to an ack.
    unacked: usize,
}

impl StreamOut<'_, '_> {
    /// The call's stream is over: what is left of a chunk goes out, and
    /// every credit owed comes home before the answer's end. A line
    /// already broken is not waited on again.
    fn finish(&mut self) {
        if !self.peer.stream_broke {
            let _ = std::io::Write::flush(self);
        }
    }

    /// One chunk out, waiting for an ack only where the line already
    /// holds the profile's unacked count: the credit is the stream's
    /// across the whole call, so the chunks run ahead of their acks to
    /// the bound of four and no further.
    fn give(&mut self, chunk: Vec<u8>) -> Option<()> {
        while self.unacked >= frame::MAX_UNACKED {
            let ack = self.peer.credit(self.call)?;
            if ack.kind != Kind::Ack || ack.call != self.call {
                return None;
            }
            self.unacked -= 1;
        }
        self.peer.send(Kind::Chunk, self.call, Body::bytes(chunk))?;
        self.unacked += 1;
        Some(())
    }

    /// The line's last credit: every chunk owed comes home before the
    /// answer's end.
    fn drain(&mut self) -> Option<()> {
        while self.unacked > 0 {
            let ack = self.peer.credit(self.call)?;
            if ack.kind != Kind::Ack || ack.call != self.call {
                return None;
            }
            self.unacked -= 1;
        }
        Some(())
    }
}

impl std::io::Write for StreamOut<'_, '_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        while self.buf.len() >= frame::MAX_CHUNK {
            let chunk: Vec<u8> = self.buf.drain(..frame::MAX_CHUNK).collect();
            if self.give(chunk).is_none() {
                self.buf.clear();
                self.peer.stream_broke = true;
                return Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe));
            }
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if !self.buf.is_empty() {
            let chunk = std::mem::take(&mut self.buf);
            if self.give(chunk).is_none() {
                self.peer.stream_broke = true;
                return Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe));
            }
        }
        if self.drain().is_none() {
            self.peer.stream_broke = true;
            return Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe));
        }
        Ok(())
    }
}

/// The files a write sent with its call, by sum: the adapter's `Blobs`.
struct Held(Vec<(p::Sum, Vec<u8>)>);

impl Held {
    fn of(blobs: Option<&Item>) -> Held {
        let mut held = Vec::new();
        for entry in blobs.and_then(Item::list).unwrap_or_default() {
            let sum = entry.get("sum").and_then(|s| decode::<p::Sum>(s).ok());
            let bytes = entry.get("bytes").and_then(Item::bytes);
            if let (Some(sum), Some(bytes)) = (sum, bytes) {
                held.push((sum, bytes.to_vec()));
            }
        }
        Held(held)
    }
}

impl p::Blobs for Held {
    fn open(&self, sum: &p::Sum) -> Option<Box<dyn Read + '_>> {
        self.0
            .iter()
            .find(|(s, _)| s == sum)
            .map(|(_, bytes)| Box::new(bytes.as_slice()) as Box<dyn Read + '_>)
    }
}

fn reports(h: &mut dyn p::Reports, method: &str) -> Answer {
    match method {
        "take-reports" => out(&h.take_reports()),
        _ => Err(p::Outcome::Refused(p::Refusal::Unsupported)),
    }
}

fn cites<H: p::Cites + p::Reports + ?Sized>(h: &mut H, method: &str, a: &Item) -> Answer {
    match method {
        "cite" => {
            let (what,): (p::Cite,) = arg(a)?;
            out(&h.cite(&what))
        }
        "link" => {
            let (what,): (p::Cite,) = arg(a)?;
            out(&h.link(&what))
        }
        "take-reports" => out(&h.take_reports()),
        _ => Err(p::Outcome::Refused(p::Refusal::Unsupported)),
    }
}

fn tickets(h: &mut dyn p::Tickets, method: &str, a: &Item) -> Answer {
    match method {
        "ticket" => {
            let (key, depth, history): (p::TicketKey, p::Depth, Option<p::Window>) = arg(a)?;
            out(&h.ticket(&key, depth, history))
        }
        "what-is" => {
            let (number,) = arg(a)?;
            out(&h.what_is(number))
        }
        "what-are" => {
            let (numbers,): (Vec<_>,) = arg(a)?;
            out(&h.what_are(&numbers))
        }
        "list" => {
            let (filter, bound): (p::Filter, p::Bound) = arg(a)?;
            out(&h.list(&filter, bound))
        }
        "recent" => {
            let (filter, first): (p::Filter, _) = arg(a)?;
            out(&h.recent(&filter, first))
        }
        "count" => {
            let (filter,): (p::Filter,) = arg(a)?;
            out(&h.count(&filter))
        }
        "several" => {
            let (keys,): (Vec<p::TicketKey>,) = arg(a)?;
            out(&h.several(&keys))
        }
        "several-with-closers" => {
            let (keys,): (Vec<p::TicketKey>,) = arg(a)?;
            out(&h.several_with_closers(&keys))
        }
        "history" => {
            let (key, window, only): (p::TicketKey, p::Window, Option<Vec<p::HappenedKind>>) =
                arg(a)?;
            out(&h.history(&key, window, only.as_deref()))
        }
        "notes" => {
            let (key, window): (p::TicketKey, p::Window) = arg(a)?;
            out(&h.notes(&key, window))
        }
        "note-edits" => {
            let (id, bound): (p::CommentId, p::Bound) = arg(a)?;
            out(&h.note_edits(&id, bound))
        }
        "blockers" => {
            let (key,): (p::TicketKey,) = arg(a)?;
            out(&h.blockers(&key))
        }
        "parts" => {
            let (key,): (p::TicketKey,) = arg(a)?;
            out(&h.parts(&key))
        }
        "closed-since" => {
            let (filter, since, bound): (p::Filter, p::At, p::Bound) = arg(a)?;
            out(&h.closed_since(&filter, since, bound))
        }
        "search" => {
            let (words, within, open, first): (String, p::Within, Option<bool>, _) = arg(a)?;
            out(&p::Tickets::search(h, &words, within, open, first))
        }
        "filed-by" => {
            let (by, since, bound): (p::AccountId, p::At, p::Bound) = arg(a)?;
            out(&h.filed_by(&by, since, bound))
        }
        "find-marked" => {
            let (mark, kind, key, open): (p::Mark, p::MarkerKind, p::MarkerKey, Option<bool>) =
                arg(a)?;
            out(&h.find_marked(&mark, &kind, &key, open))
        }
        "kinds" => out(&h.kinds()),
        "parts-since" => {
            let (keys,): (Vec<p::TicketKey>,) = arg(a)?;
            out(&h.parts_since(&keys))
        }
        "label-names" => {
            let (bound,): (p::Bound,) = arg(a)?;
            out(&h.label_names(bound))
        }
        "marks" => {
            let (bound,) = arg(a)?;
            out(&h.marks(bound))
        }
        "targets" => {
            let (bound,) = arg(a)?;
            out(&h.targets(bound))
        }
        "delta" => {
            let (from, bound): (Option<p::Cursor>, p::Bound) = arg(a)?;
            out(&p::Tickets::delta(h, from.as_ref(), bound))
        }
        "new-ticket-link" => {
            let (title, text): (String, String) = arg(a)?;
            out(&h.new_ticket_link(&title, &text))
        }
        _ => cites(h, method, a),
    }
}

fn ticket_writes(h: &mut dyn p::TicketWrites, method: &str, a: &Item) -> Answer {
    match method {
        "apply" => {
            let (key, step): (p::TicketKey, p::Step) = arg(a)?;
            out(&h.apply(&key, &step))
        }
        "prepare" => {
            let answer = h.prepare().map_err(|u| (u.mark, u.why));
            out(&answer)
        }
        "prepare-one" => {
            let (mark,): (p::Mark,) = arg(a)?;
            out(&h.prepare_one(&mark))
        }
        "ensure-mark" => {
            let (spec,): (p::MarkSpec,) = arg(a)?;
            out(&h.ensure_mark(&spec))
        }
        "mark" => {
            let (key, mark): (p::TicketKey, p::Mark) = arg(a)?;
            out(&h.mark(&key, &mark))
        }
        "unmark" => {
            let (key, mark): (p::TicketKey, p::Mark) = arg(a)?;
            out(&h.unmark(&key, &mark))
        }
        "close" => {
            let (key, reason): (p::TicketKey, p::CloseReason) = arg(a)?;
            out(&h.close(&key, &reason))
        }
        "close-at" => {
            let (key, reason): (p::TicketKey, p::CloseReason) = arg(a)?;
            out(&h.close_at(&key, &reason))
        }
        "note" => {
            let (key, body, markers): (p::TicketKey, String, Vec<p::Marker>) = arg(a)?;
            out(&h.note(&key, &body, &markers))
        }
        "file" => {
            let (new,): (p::NewTicket,) = arg(a)?;
            out(&h.file(&new))
        }
        "edit" => {
            let (key, title, text, markers, since): (
                p::TicketKey,
                Option<String>,
                Option<String>,
                p::MarkerEdit,
                p::Revision,
            ) = arg(a)?;
            out(&h.edit(&key, title.as_deref(), text.as_deref(), &markers, &since))
        }
        "set-kind" => {
            let (key, kind): (p::TicketKey, Option<p::Kind>) = arg(a)?;
            out(&h.set_kind(&key, kind.as_ref()))
        }
        "wait-on" => {
            let (key, on): (p::TicketKey, p::Item) = arg(a)?;
            out(&h.wait_on(&key, &on))
        }
        "stop-waiting" => {
            let (key, on): (p::TicketKey, p::Item) = arg(a)?;
            out(&h.stop_waiting(&key, &on))
        }
        "assign" => {
            let (key, who): (p::TicketKey, p::AccountId) = arg(a)?;
            out(&h.assign(&key, &who))
        }
        "add-part" => {
            let (parent, child): (p::TicketKey, p::TicketKey) = arg(a)?;
            out(&h.add_part(&parent, &child))
        }
        "new-target" => {
            let (title, due): (String, Option<p::At>) = arg(a)?;
            out(&h.new_target(&title, due))
        }
        "edit-target" => {
            let (id, edit): (p::TargetId, p::TargetEdit) = arg(a)?;
            out(&h.edit_target(&id, &edit))
        }
        "set-target" => {
            let (key, target): (p::TicketKey, Option<p::TargetId>) = arg(a)?;
            out(&h.set_target(&key, target.as_ref()))
        }
        _ => tickets(h, method, a),
    }
}

fn blueprints(
    h: &mut dyn p::Blueprints,
    method: &str,
    a: &Item,
    stream: Option<&mut StreamOut<'_, '_>>,
) -> Answer {
    match method {
        "untold" => out(&h.untold()),
        "blueprint" => {
            let (no, depth): (p::BlueprintNo, p::Depth) = arg(a)?;
            out(&h.blueprint(no, depth))
        }
        "several" => {
            let (nos, depth): (Vec<p::BlueprintNo>, p::Depth) = arg(a)?;
            out(&p::Blueprints::several(h, &nos, depth))
        }
        "comments" => {
            let (no, bound): (p::BlueprintNo, p::Bound) = arg(a)?;
            out(&h.comments(no, bound))
        }
        "comments-by-id" => {
            let (ids,): (Vec<p::CommentId>,) = arg(a)?;
            out(&h.comments_by_id(&ids))
        }
        "body-edits" => {
            let (no, bound): (p::BlueprintNo, p::Bound) = arg(a)?;
            out(&h.body_edits(no, bound))
        }
        "body-edits-of" => {
            let (nos, bound): (Vec<p::BlueprintNo>, p::Bound) = arg(a)?;
            out(&h.body_edits_of(&nos, bound))
        }
        "body-edits-together" => {
            let (nos, bound): (Vec<p::BlueprintNo>, p::Bound) = arg(a)?;
            out(&h.body_edits_together(&nos, bound))
        }
        "search" => {
            let (words, within, open, first): (String, p::Within, Option<bool>, _) = arg(a)?;
            out(&p::Blueprints::search(h, &words, within, open, first))
        }
        "attachments" => {
            let (no,): (p::BlueprintNo,) = arg(a)?;
            out(&h.attachments(no))
        }
        "attachments-in" => {
            let (text,): (String,) = arg(a)?;
            out(&h.attachments_in(&text))
        }
        "fetch" => {
            let (id, limit): (p::AttachmentId, u64) = arg(a)?;
            streamed(stream, |into| h.fetch(&id, limit, into))
        }
        "delta" => {
            let (from, bound): (Option<p::Cursor>, p::Bound) = arg(a)?;
            out(&p::Blueprints::delta(h, from.as_ref(), bound))
        }
        _ => cites(h, method, a),
    }
}

fn blueprint_writes(
    h: &mut dyn p::BlueprintWrites,
    method: &str,
    a: &Item,
    stream: Option<&mut StreamOut<'_, '_>>,
) -> Answer {
    match method {
        // `open-blueprint`, as the WIT contract writes it: a bare `open`
        // on the wire is the handle-open the host answers before any
        // port's methods.
        "open-blueprint" => {
            let (new,): (p::NewBlueprint,) = arg(a)?;
            out(&h.open(&new))
        }
        "edit" => {
            let (no, title, body, markers, since): (
                p::BlueprintNo,
                Option<String>,
                Option<String>,
                p::MarkerEdit,
                p::Revision,
            ) = arg(a)?;
            out(&h.edit(no, title.as_deref(), body.as_deref(), &markers, &since))
        }
        "comment" => {
            let (no, body, markers): (p::BlueprintNo, String, Vec<p::Marker>) = arg(a)?;
            out(&h.comment(no, &body, &markers))
        }
        "edit-comment" => {
            let (id, body, markers, since): (p::CommentId, String, p::MarkerEdit, p::Revision) =
                arg(a)?;
            out(&h.edit_comment(&id, &body, &markers, &since))
        }
        _ => blueprints(h, method, a, stream),
    }
}

fn code_host(
    h: &mut dyn p::CodeHost,
    method: &str,
    a: &Item,
    stream: Option<&mut StreamOut<'_, '_>>,
) -> Answer {
    match method {
        "untold" => out(&h.untold()),
        "facts" => out(&h.facts()),
        "branch" => {
            let (name,): (p::Branch,) = arg(a)?;
            out(&h.branch(&name))
        }
        "file" => {
            let (path, at, limit): (p::RepoPath, p::Rev, u64) = arg(a)?;
            streamed(stream, |into| {
                let bytes = h.file(&path, &at, limit)?;
                into.write_all(&bytes)
                    .map_err(|_| p::Outcome::Unread(p::Unread::Malformed))?;
                Ok(())
            })
        }
        "changes" => {
            let (filter, bound): (p::ChangeFilter, p::Bound) = arg(a)?;
            out(&h.changes(&filter, bound))
        }
        "change" => {
            let (no, bound): (p::ChangeNo, p::Bound) = arg(a)?;
            out(&h.change(no, bound))
        }
        "changed-files" => {
            let (no, bound): (p::ChangeNo, p::Bound) = arg(a)?;
            out(&h.changed_files(no, bound))
        }
        "activity" => {
            let (no, window): (p::ChangeNo, p::Window) = arg(a)?;
            out(&h.activity(no, window))
        }
        "reviews" => {
            let (no, bound): (p::ChangeNo, p::Bound) = arg(a)?;
            out(&h.reviews(no, bound))
        }
        "review-comments" => {
            let (no, bound): (p::ChangeNo, p::Bound) = arg(a)?;
            out(&h.review_comments(no, bound))
        }
        "conversation" => {
            let (no, bound): (p::ChangeNo, p::Bound) = arg(a)?;
            out(&h.conversation(no, bound))
        }
        "may-write" => {
            let (who,): (p::Login,) = arg(a)?;
            out(&h.may_write(&who))
        }
        "checks" => {
            let (at, name): (p::CommitId, Option<String>) = arg(a)?;
            out(&h.checks(&at, name.as_deref()))
        }
        "branch-checks" => {
            let (branch, name): (p::Branch, Option<String>) = arg(a)?;
            out(&h.branch_checks(&branch, name.as_deref()))
        }
        "tags" => {
            let (bound,) = arg(a)?;
            out(&h.tags(bound))
        }
        "recent-tags" => {
            let (first,) = arg(a)?;
            out(&h.recent_tags(first))
        }
        "resolve-tag" => {
            let (name,): (p::TagName,) = arg(a)?;
            out(&h.resolve_tag(&name))
        }
        "releases" => {
            let (bound,) = arg(a)?;
            out(&h.releases(bound))
        }
        "recent-releases" => {
            let (first,) = arg(a)?;
            out(&h.recent_releases(first))
        }
        "latest-release" => out(&h.latest_release()),
        "release" => {
            let (tag,): (p::TagName,) = arg(a)?;
            out(&h.release(&tag))
        }
        "download" => {
            let (tag, file, limit): (p::TagName, p::FileName, u64) = arg(a)?;
            streamed(stream, |into| h.download(&tag, &file, limit, into))
        }
        "archive" => {
            let (at, limit): (p::CommitId, u64) = arg(a)?;
            streamed(stream, |into| h.archive(&at, limit, into))
        }
        "delta" => {
            let (from, bound): (Option<p::Cursor>, p::Bound) = arg(a)?;
            out(&p::CodeHost::delta(h, from.as_ref(), bound))
        }
        "remote" => {
            let (access,): (p::Access,) = arg(a)?;
            // The URL alone crosses: the credential is core's to fill in
            // (10.2), and no secret crosses the socket.
            out(&h.remote(access).map(|remote| remote.url))
        }
        "diff" => {
            let (no, limit): (p::ChangeNo, u64) = arg(a)?;
            streamed(stream, |into| h.diff(no, limit, into))
        }
        "merge-ways" => out(&h.merge_ways()),
        _ => cites(h, method, a),
    }
}

fn code_host_writes(
    h: &mut dyn p::CodeHostWrites,
    method: &str,
    a: &Item,
    blobs: Option<&Item>,
    stream: Option<&mut StreamOut<'_, '_>>,
) -> Answer {
    match method {
        "open-change" => {
            let (new,): (p::NewChange,) = arg(a)?;
            out(&h.open_change(&new))
        }
        "edit-change" => {
            let (no, title, body, markers): (
                p::ChangeNo,
                Option<String>,
                Option<String>,
                p::MarkerEdit,
            ) = arg(a)?;
            out(&h.edit_change(no, title.as_deref(), body.as_deref(), &markers))
        }
        "mark-change" => {
            let (no, mark): (p::ChangeNo, p::Mark) = arg(a)?;
            out(&h.mark_change(no, &mark))
        }
        "unmark-change" => {
            let (no, mark): (p::ChangeNo, p::Mark) = arg(a)?;
            out(&h.unmark_change(no, &mark))
        }
        "comment-change" => {
            let (no, body, markers): (p::ChangeNo, String, Vec<p::Marker>) = arg(a)?;
            out(&h.comment_change(no, &body, &markers))
        }
        "close-change" => {
            let (no,): (p::ChangeNo,) = arg(a)?;
            out(&h.close_change(no))
        }
        "merge" => {
            let (no, head, how): (p::ChangeNo, p::CommitId, p::MergeHow) = arg(a)?;
            out(&h.merge(no, &head, how))
        }
        "propose" => {
            let (proposal,): (p::Proposal,) = arg(a)?;
            out(&h.propose(&proposal, &Held::of(blobs)))
        }
        "tag" => {
            let (name, at): (p::TagName, p::CommitId) = arg(a)?;
            out(&h.tag(&name, &at))
        }
        "set-draft" => {
            let (no, draft): (p::ChangeNo, bool) = arg(a)?;
            out(&h.set_draft(no, draft))
        }
        "merge-as" => {
            let (no, head, base, how, subject, drop_head): MergeAs = arg(a)?;
            out(&h.merge_as(no, &head, &base, how, subject.as_deref(), drop_head))
        }
        _ => code_host(h, method, a, stream),
    }
}

fn identity(h: &mut dyn p::Identity, method: &str, a: &Item) -> Answer {
    match method {
        "me" => out(&h.me()),
        "standing" => {
            let (who,): (p::AccountId,) = arg(a)?;
            out(&h.standing(&who))
        }
        "account-by-login" => {
            let (login,): (p::Login,) = arg(a)?;
            out(&h.account_by_login(&login))
        }
        "assignable" => {
            let (who,): (p::AccountId,) = arg(a)?;
            out(&h.assignable(&who))
        }
        "public" => out(&h.public()),
        // `token`, `token_over`, `sign_in_link` and `signed_in` left the
        // identity port with the credential port, which answers them
        // from its own rows (tehas-app/tehas-factory#5179): they are no
        // method of this wire.
        _ => reports(h, method),
    }
}

/// The runs handle's reads: a page of the newest runs a filter takes, of
/// at least one, and one run by its number. Nothing here writes.
fn runs(h: &mut dyn p::Runs, method: &str, a: &Item) -> Answer {
    match method {
        "recent" => {
            let (filter, first): (p::RunFilter, std::num::NonZeroU32) = arg(a)?;
            out(&h.recent(&filter, first))
        }
        "run" => {
            let (id,): (p::RunId,) = arg(a)?;
            out(&h.run(id))
        }
        _ => reports(h, method),
    }
}

fn board(h: &mut dyn p::Board, method: &str, a: &Item) -> Answer {
    match method {
        "open-work" => {
            let (ask, bound): (p::BoardAsk, p::Bound) = arg(a)?;
            out(&h.open_work(&ask, bound))
        }
        "work-item" => {
            let (key, ask): (p::TicketKey, p::BoardAsk) = arg(a)?;
            out(&h.work_item(&key, &ask))
        }
        "work-items" => {
            let (keys, ask): (Vec<p::TicketKey>, p::BoardAsk) = arg(a)?;
            out(&h.work_items(&keys, &ask))
        }
        "closed-work" => {
            let (ask, since, bound): (p::BoardAsk, p::At, p::Bound) = arg(a)?;
            out(&h.closed_work(&ask, since, bound))
        }
        "target-work" => {
            let (ask, target, bound): (p::BoardAsk, p::TargetId, p::Bound) = arg(a)?;
            out(&h.target_work(&ask, &target, bound))
        }
        "open-changes" => {
            let (ask, bound): (p::ChangeAsk, p::Bound) = arg(a)?;
            out(&h.open_changes(&ask, bound))
        }
        "as-blockers" => {
            let (numbers,): (Vec<_>,) = arg(a)?;
            out(&h.as_blockers(&numbers))
        }
        _ => reports(h, method),
    }
}

#[cfg(test)]
thread_local! { static METHOD_PANIC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

/// One connection's state: its desk, which holds the frames each way and
/// the token of the call in flight, and the handles it opened.
struct Peer<'a> {
    desk: &'a Desk,
    socket: sockets::Serve,
    site: &'a dyn p::Site,
    /// The host's minter for the mint port: some where the host has an
    /// upstream to mint through, none on the direct path, where the port
    /// answers the refusal the wire gives with no upstream (#4421 G2a).
    minter: Option<&'a dyn crate::credential::Minter>,
    /// The host's answer to the credential port: some on the adapter
    /// host, none where the socket's host answers none of the five
    /// calls (tehas-app/tehas-factory#5179).
    credential: Option<&'a dyn crate::credential::CredentialHost>,
    /// Whether this connection has been answered on the credential port,
    /// and whether it has been answered on any other: the first call
    /// decides what the connection serves, and a connection that asks
    /// the credential port serves nothing else.
    asked_credential: bool,
    served_other: bool,
    /// Set when a credential call has been answered: the host closes
    /// the connection as its end goes out, so the holder's trust never
    /// reaches a second call.
    close_after: bool,
    /// The stamp of the call in flight, kept beside the peer so the mint
    /// branch can name the request and the resolved addresses on the
    /// call's upstream request.
    stamp: Option<Stamp>,
    open: HashMap<u64, Opened>,
    /// The handles this connection opened as a person: a frame may carry
    /// a person's credential on one of these alone, so the socket can
    /// refuse a borrowed credential before anything runs.
    persons: BTreeSet<u64>,
    /// Those of them a dev session's supervisor opened ([`SESSION_CALLER`]).
    sessions: BTreeSet<u64>,
    /// The handle the call in flight runs on, and its port: it stands
    /// out of `open` for the length of the call, so that a stream's line
    /// can reach the peer, and a drop of it read mid call must still be
    /// held until the call has ended.
    in_call: Option<(u64, Port)>,
    next: u64,
    /// The handles dropped while a stream waited for its credit, each
    /// held on this connection and named once: they are freed once that
    /// call has ended, never before, and they are never more than `open`.
    later: BTreeSet<u64>,
    /// Set by a live stream whose line went away: the bytes written
    /// before it stay written, the answer is never sent after it, and
    /// the connection ends with the call (tehas-app/tehas-factory#5174).
    stream_broke: bool,
    record: Option<record::Live>,
}

impl Peer<'_> {
    /// One frame in, waiting no longer than `wait` for its first byte: a
    /// caller that goes silent, at its first frame or mid-exchange, is
    /// closed rather than held (10.5).
    fn recv(&mut self, wait: Duration) -> Option<Frame> {
        self.desk.recv(wait)
    }

    fn send(&mut self, kind: Kind, call: u64, body: Body) -> Option<()> {
        self.desk.send(kind, call, body)
    }

    fn stream(&mut self, call: u64, bytes: &[u8]) -> Option<()> {
        if bytes.is_empty() {
            // No chunk goes out and no credit is owed: the line streams.
            return self.desk.stream(call, bytes);
        }
        // The chunks go out under the profile's credit, a wait at a
        // time: `credit` waits for the acks and lets drops through while
        // it does (#4447). The count is held here, as the wait reads the
        // acks here; the line's own credit sees only what goes out.
        let mut unacked = 0usize;
        for chunk in bytes.chunks(frame::MAX_CHUNK) {
            while unacked >= frame::MAX_UNACKED {
                let ack = self.credit(call)?;
                if ack.kind != Kind::Ack || ack.call != call {
                    return None;
                }
                unacked -= 1;
            }
            self.send(Kind::Chunk, call, Body::bytes(chunk.to_vec()))?;
            unacked += 1;
        }
        // The last credit is owed before the end: every chunk is acked.
        while unacked > 0 {
            let ack = self.credit(call)?;
            if ack.kind != Kind::Ack || ack.call != call {
                return None;
            }
            unacked -= 1;
        }
        Some(())
    }

    /// One call with the token it lent and the links it carried, if any,
    /// and what core sent beside the token, live on the desk while it
    /// runs and dropped when it ends, and the last cause the call failed
    /// for on the upstream path. A token, links or stamp entry that does
    /// not read refuses the call before anything runs.
    fn lent(&mut self, call: u64, body: &Body) -> (Answer, Option<Cause>) {
        let invalid = || p::Outcome::Refused(p::Refusal::Invalid);
        // The agent's socket holds its own two laws before anything of
        // the call is read: it knows the scope words of the agent alone
        // (or none, as the preflight of `realms` carries none), and it
        // carries no person's credential at all. A frame that breaks
        // either is refused here, before the token or the person member
        // is read and before the desk holds aught.
        if self.socket == sockets::Serve::Agent {
            if body.get("person").is_some() {
                return (Err(p::Outcome::Forbidden), None);
            }
            if let Some(item) = body.get("scope") {
                if !item
                    .text()
                    .is_some_and(|word| sockets::AGENT_SCOPES.contains(&word))
                {
                    return (Err(p::Outcome::Forbidden), None);
                }
            }
            // A frame of no scope word stands as the `realms` preflight
            // alone: any other call of no word ends Forbidden here.
            if body.get("scope").is_none()
                && (body.text("port"), body.text("method")) != (Some("site"), Some("realms"))
            {
                return (Err(p::Outcome::Forbidden), None);
            }
        }
        // The most this call's `end` may be: what the call names, held to
        // its socket's own; the bound of every frame where it names none.
        if let Some(most) = body.get(frame::MOST) {
            let most = most.int().and_then(|n| usize::try_from(n).ok());
            let Some(most) = most.filter(|n| *n > 0) else {
                return (Err(invalid()), None);
            };
            room::set_most(most.min(self.socket.most()));
        }
        // A call carries one credential: the factory's token, or a
        // person's, never both. A person's is judged whole here, before
        // the desk holds it and before the call is answered.
        let person = match (body.get("token"), body.get("person")) {
            (Some(_), Some(_)) => return (Err(invalid()), None),
            (None, Some(item)) => match person_of(&item) {
                Some(person) => Some(person),
                None => return (Err(invalid()), None),
            },
            _ => None,
        };
        if person.is_some() {
            if let Err(outcome) = self.person_law(body) {
                return (Err(outcome), None);
            }
        }
        let carried = match body.get("token") {
            None => Ok(None),
            Some(item) => handle_of(&item).map(Some).ok_or_else(invalid),
        }
        .and_then(|lent| match body.get("links") {
            None => Ok((lent, None)),
            Some(item) => links_of(&item).map(|l| (lent, Some(l))).ok_or_else(invalid),
        })
        .and_then(|(lent, links)| Ok((lent, links, bot_of(body)?)))
        .and_then(|(lent, links, bot)| Ok((lent, links, bot, stamp_of(body, self.socket)?)));
        let (lent, links, bot, stamp) = match carried {
            Ok(carried) => carried,
            Err(outcome) => return (Err(outcome), None),
        };
        self.stamp = Some(stamp.clone());
        self.desk.open(
            call,
            lent,
            links,
            bot,
            stamp,
            person.map(|(_, token, _)| token),
        );
        self.stream_broke = false;
        let answer = self.answer(body, call);
        let cause = self.desk.close();
        (self.said_to_a_session(body, answer), cause)
    }

    /// A failed call that the host's rule of a person's call refused whole,
    /// as the container of a person's session hears it: not served, where
    /// the component can only say that its input was not valid. Every
    /// other caller of a person's call hears the component's own word.
    fn said_to_a_session(&self, body: &Body, answer: Answer) -> Answer {
        let handle = body.int("handle").and_then(|n| u64::try_from(n).ok());
        let session = handle.is_some_and(|n| self.sessions.contains(&n));
        let no = match &answer {
            Ok((item, _)) => failed(item).is_some(),
            Err(_) => true,
        };
        if session && no && self.desk.person_refused() {
            return Err(p::Outcome::Refused(p::Refusal::Unsupported));
        }
        answer
    }

    /// A frame that carries a person's credential is judged whole before
    /// anything of the call runs: it comes on the console socket alone,
    /// and it asks one of the methods a person serves, or the
    /// open of a handle on a port of that list. An open names no handle yet; a
    /// call names one this connection opened as a person, and no other:
    /// a handle that is not one is not what was agreed. Another socket,
    /// another method: forbidden.
    fn person_law(&self, body: &Body) -> Result<(), p::Outcome> {
        let invalid = || p::Outcome::Refused(p::Refusal::Invalid);
        let port = body
            .text("port")
            .and_then(Port::parse)
            .ok_or_else(invalid)?;
        let method = body.text("method").unwrap_or_default();
        if self.socket.caller() != Some(Socket::Console) {
            return Err(p::Outcome::Forbidden);
        }
        if method == PERSON_OPEN {
            if !opens_person(port.name()) {
                return Err(p::Outcome::Forbidden);
            }
        } else {
            if !serves_person(port.name(), method) {
                return Err(p::Outcome::Forbidden);
            }
            let handle = body
                .int("handle")
                .and_then(|n| u64::try_from(n).ok())
                .ok_or_else(invalid)?;
            if !self.persons.contains(&handle) {
                return Err(invalid());
            }
        }
        Ok(())
    }

    /// The next frame a stream waits on for its credit, within one
    /// `ANSWER_WAIT` of the wait's start however many drops come in it
    /// (10.5). A drop that comes first keeps only the number it names,
    /// and only if this connection holds it, until the call has ended, so
    /// it cancels nothing the call holds.
    fn credit(&mut self, call: u64) -> Option<Frame> {
        let deadline = Instant::now() + ANSWER_WAIT;
        loop {
            let left = deadline.checked_duration_since(Instant::now())?;
            if left.is_zero() {
                return None;
            }
            let frame = self.recv(left)?;
            if frame.call != call && is_drop(&frame) {
                // The drop's call closed on the line with its frame:
                // it is answered by nothing.
                if let Some(handle) = self.held(&frame.body) {
                    self.later.insert(handle);
                }
                continue;
            }
            return Some(frame);
        }
    }

    /// The handle a drop names (#4447), if this connection holds it on
    /// the port the drop names: any other number, or one held on another
    /// port, is nothing.
    fn held(&self, body: &Body) -> Option<u64> {
        let port = body.text("port").and_then(Port::parse)?;
        let handle = body.int("handle").and_then(|n| u64::try_from(n).ok())?;
        let in_call = self
            .in_call
            .is_some_and(|(number, on)| number == handle && on == port);
        (in_call || self.open.get(&handle).is_some_and(|o| o.on.port() == port)).then_some(handle)
    }

    /// A drop (#4447): the handle it names, if held, is removed, which
    /// frees its place and releases what stands behind it (the shim's
    /// resource in the adapter host). It answers nothing either way,
    /// needs no pin and spends nothing, and `next` moves on as ever, so
    /// no number is given twice.
    fn let_go(&mut self, body: &Body) {
        if let Some(handle) = self.held(body) {
            self.open.remove(&handle);
            self.persons.remove(&handle);
            self.sessions.remove(&handle);
        }
    }

    /// The drops held through a call's stream, applied once it has ended.
    fn settle(&mut self) {
        for handle in std::mem::take(&mut self.later) {
            self.open.remove(&handle);
            self.persons.remove(&handle);
            self.sessions.remove(&handle);
        }
    }

    /// One call: its answer, from the site or the handle it names. The
    /// call's number rides its stream, which goes out as the method runs.
    fn answer(&mut self, body: &Body, call: u64) -> Answer {
        // 10.6: a call carries its clock keys with it, and they hold on
        // the host's side as on the caller's: at or past the earlier of
        // the two, the call is not made and answers the ports' timeout
        // with nothing sent. One entered before it runs to that time and
        // no further: the adapter host bounds the component with it.
        let at = [body.int("until"), body.int("deadline")]
            .into_iter()
            .flatten()
            .min()
            .map(p::At::new);
        if at.is_some_and(|at| at.secs() <= now_secs()) {
            return Err(p::Outcome::Unavailable {
                why: p::Passing::Timeout,
                sent: p::Sent::No,
            });
        }
        if let Some(at) = at {
            let left = u64::try_from(at.secs().saturating_sub(now_secs())).unwrap_or(0);
            room::set_left(Duration::from_secs(left));
        }
        let port = body
            .text("port")
            .and_then(Port::parse)
            .ok_or(p::Outcome::Refused(p::Refusal::Unsupported))?;
        if !self.socket.serves(port) {
            return Err(p::Outcome::Forbidden);
        }
        let method = body.text("method").unwrap_or_default().to_string();
        let args = body.get("args").unwrap_or(Item::Null);
        if port == Port::Credential {
            // The first call decides: a connection that asks the
            // credential port serves nothing else, and one that has
            // served anything else never asks it (10.5, #5179).
            if self.served_other {
                return Err(p::Outcome::Forbidden);
            }
            self.asked_credential = true;
            self.close_after = true;
            return self.credential_call(&method, &args, body, at);
        }
        if self.asked_credential {
            return Err(p::Outcome::Forbidden);
        }
        self.served_other = true;
        if port == Port::Site {
            return self.site_call(&method, &args);
        }
        if port == Port::Mint {
            // The mint is no handle's port: it has no open and no
            // handle, and its method is the cycle mint alone (#4421 G2a).
            return self.mint(&method, &args, at);
        }
        if method == "open" {
            return self.open(port, body, at);
        }
        let handle = body
            .int("handle")
            .and_then(|n| u64::try_from(n).ok())
            .ok_or(p::Outcome::Refused(p::Refusal::Invalid))?;
        // The handle leaves the map for the call: a stream writes to the
        // line while its method runs, and the writer reaches the peer
        // that the map itself holds.
        let Some(mut open) = self.open.remove(&handle) else {
            return Err(p::Outcome::Refused(p::Refusal::Invalid));
        };
        if open.on.port() != port {
            // A handle answers on its own port alone.
            self.open.insert(handle, open);
            return Err(p::Outcome::Forbidden);
        }
        self.in_call = Some((handle, port));
        let blobs = body.get("blobs");
        // The handle goes back on every way out; a panic is resumed
        // after the restore, and the wire bytes of a good call stand.
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            #[cfg(test)]
            if METHOD_PANIC.with(|switch| switch.get()) {
                panic!("law: the method of the handle panics");
            }
            // A sink's bytes go out on the line as the handle's read makes
            // them: the file never stands whole in this process (10.2).
            let mut out = StreamOut {
                peer: self,
                call,
                buf: Vec::new(),
                unacked: 0,
            };
            let Opened { by, on } = &mut open;
            held_to(by, on, &method, &args)?;
            // A word that is no write of the actor's is asked of the
            // port's reads alone, and one that is no read is refused.
            let read = match scopes::writes(by, port) {
                scopes::Writes::All => false,
                scopes::Writes::Only(writes) => !writes.contains(&method.as_str()),
            };
            let no_write = |answer: Answer| match answer {
                Err(p::Outcome::Refused(p::Refusal::Unsupported)) => Err(p::Outcome::Forbidden),
                read => read,
            };
            match on {
                Open::Tickets(h) => tickets(h.as_mut(), &method, &args),
                Open::TicketWrites(h) if read => no_write(tickets(h.as_mut(), &method, &args)),
                Open::TicketWrites(h) => ticket_writes(h.as_mut(), &method, &args),
                Open::Blueprints(h) => blueprints(h.as_mut(), &method, &args, Some(&mut out)),
                Open::BlueprintWrites(h) if read => {
                    no_write(blueprints(h.as_mut(), &method, &args, Some(&mut out)))
                }
                Open::BlueprintWrites(h) => {
                    blueprint_writes(h.as_mut(), &method, &args, Some(&mut out))
                }
                Open::CodeHost(h) => code_host(h.as_mut(), &method, &args, Some(&mut out)),
                Open::CodeHostWrites(h) if read => {
                    no_write(code_host(h.as_mut(), &method, &args, Some(&mut out)))
                }
                Open::CodeHostWrites(h) => {
                    code_host_writes(h.as_mut(), &method, &args, blobs.as_ref(), Some(&mut out))
                }
                Open::Identity(h) => identity(h.as_mut(), &method, &args),
                Open::Board(h) => board(h.as_mut(), &method, &args),
                Open::Runs(h) => runs(h.as_mut(), &method, &args),
            }
        }));
        self.in_call = None;
        self.open.insert(handle, open);
        ran.unwrap_or_else(|payload| std::panic::resume_unwind(payload))
    }

    /// One credential call: the frame's method and typed arguments, and
    /// the `for` entry, read together and handed to the host's answer.
    /// A host that answers the port on this socket none at all is
    /// Forbidden, as a port the socket does not serve is; a method of
    /// no word, and arguments that do not read, are refused before
    /// anything runs (tehas-app/tehas-factory#5179).
    fn credential_call(
        &mut self,
        method: &str,
        args: &Item,
        body: &Body,
        at: Option<p::At>,
    ) -> Answer {
        let refused = |r| Err(p::Outcome::Refused(r));
        // The agent's socket holds no answer to the credential port: the
        // port is not its table's, and the host gives this peer no desk.
        let Some(socket) = self.socket.caller() else {
            return Err(p::Outcome::Forbidden);
        };
        let Some(host) = self.credential else {
            return Err(p::Outcome::Forbidden);
        };
        let Some(method) = crate::credential::Method::parse(method) else {
            return refused(p::Refusal::Unsupported);
        };
        let Some(args) = crate::credential::Args::read(method, args) else {
            return refused(p::Refusal::Invalid);
        };
        // A credential call names its stamp as every call does; the
        // desk does not answer with it, so it is checked and kept.
        self.stamp
            .as_ref()
            .ok_or(p::Outcome::Refused(p::Refusal::Invalid))?;
        host.credential(socket, method, &args, body.text("for"), at, self.desk)
            .map(|item| (item, Vec::new()))
    }

    /// The cycle mint (#4421 G2a): the host makes the one request of its
    /// upstream and hands the token back over the socket. On the direct
    /// path the host has no upstream and answers the port with the
    /// refusal its wire gives with none: nothing else on the connection
    /// changes, and the minted lender answers its ports as before.
    fn mint(&self, method: &str, args: &Item, at: Option<p::At>) -> Answer {
        if method != "cycle" {
            return Err(p::Outcome::Refused(p::Refusal::Unsupported));
        }
        let Some(minter) = self.minter else {
            // The direct path's named refusal: the same unsent end the
            // host's own minter gives with no upstream, made by the one
            // function that owns the mint's ends (#4421 G2a).
            return Err(crate::credential::outcome(Fault::Unavailable(p::Sent::No)));
        };
        let (read_only,): (bool,) = arg(args)?;
        let stamp = self
            .stamp
            .as_ref()
            .ok_or(p::Outcome::Refused(p::Refusal::Invalid))?;
        match minter.cycle(read_only, stamp, at.map(|a| a.secs())) {
            Ok(token) => Ok((crate::credential::item(&token), Vec::new())),
            Err(fault) => {
                if let Fault::Upstream(_, cause) = &fault {
                    // The named cause rides the failed end, as it
                    // does for any request of the call that failed on
                    // the upstream path (10.7).
                    let mut keys = self.desk.clone();
                    keys.failed(*cause);
                }
                Err(crate::credential::outcome(fault))
            }
        }
    }

    fn site_call(&self, method: &str, args: &Item) -> Answer {
        match method {
            "realms" => {
                let words = self
                    .site
                    .realms()
                    .iter()
                    .map(|r| Item::Text(realm_name(*r).to_string()))
                    .collect();
                Ok((Item::List(words), Vec::new()))
            }
            "mark-name" => {
                let (mark,): (p::Mark,) = arg(args)?;
                Ok((Item::Text(self.site.mark_name(&mark)), Vec::new()))
            }
            "marker-text" => {
                let (marker,): (p::Marker,) = arg(args)?;
                Ok((Item::Text(self.site.marker_text(&marker)), Vec::new()))
            }
            "meter" => {
                // The host's own count is the truth of what crossed
                // (10.5): reads on a handle and writes the site refused
                // before running are counted there as the site counts
                // them, and nowhere else.
                Ok((meter_rows(&self.site.meter()), Vec::new()))
            }
            "names-in" => {
                let (text,): (String,) = arg(args)?;
                out(&self.site.names_in(&text))
            }
            "read-names" => {
                let (text,): (String,) = arg(args)?;
                out(&self.site.read_names(&text)?)
            }
            "project-of" => {
                let (remote,): (p::GitRemote,) = arg(args)?;
                out(&self.site.project_of(&remote))
            }
            "page" => {
                let (page,): (p::SitePage,) = arg(args)?;
                out(&self.site.page(&page))
            }
            "read-page" => {
                let (page,): (p::SitePage,) = arg(args)?;
                out(&self.site.read_page(&page)?)
            }
            "holds-marker" => {
                let (text,): (String,) = arg(args)?;
                out(&self.site.holds_marker(&text))
            }
            "commit-email" => {
                let (who,): (p::Account,) = arg(args)?;
                out(&self.site.commit_email(&who))
            }
            _ => Err(p::Outcome::Refused(p::Refusal::Unsupported)),
        }
    }

    /// A handle opened on the site, or on the view `until` names when the
    /// call carries one, so the deadline holds on the host's side too.
    /// Past the bound of `MAX_HANDLES` on this connection an open is
    /// refused with nothing spent, never held on the host for ever.
    fn open(&mut self, port: Port, body: &Body, at: Option<p::At>) -> Answer {
        if self.open.len() >= MAX_HANDLES {
            return Err(p::Outcome::Unavailable {
                why: p::Passing::Server,
                sent: p::Sent::No,
            });
        }
        let by: p::Actor = body
            .get("by")
            .and_then(|by| decode(&by).ok())
            .ok_or(p::Outcome::Refused(p::Refusal::Invalid))?;
        if self.socket == sockets::Serve::Agent {
            // The host holds the actor of its own socket, word and
            // actor agreed, before the site.
            let ours = match by {
                p::Actor::Ours(scope @ (p::Scope::Agent | p::Scope::Read)) => scope,
                _ => return Err(p::Outcome::Forbidden),
            };
            let word = self.stamp.as_ref().and_then(|s| s.scope);
            if word.is_some_and(|w| w != ours) {
                return Err(p::Outcome::Forbidden);
            }
        }
        if !scopes::opens(&by, port) {
            return Err(p::Outcome::Forbidden);
        }
        let caller = crate::typed::caller(body.text("caller").unwrap_or_default());
        let view;
        let site: &dyn p::Site = match at {
            Some(until) => {
                view = self.site.until(until);
                view.as_ref()
            }
            None => self.site,
        };
        let open = match port {
            Port::Tickets => Open::Tickets(site.tickets(&by, caller)?),
            Port::TicketWrites => Open::TicketWrites(site.ticket_writes(&by, caller)?),
            Port::Blueprints => Open::Blueprints(site.blueprints(&by, caller)?),
            Port::BlueprintWrites => Open::BlueprintWrites(site.blueprint_writes(&by, caller)?),
            Port::CodeHost => Open::CodeHost(site.code_host(&by, caller)?),
            Port::CodeHostWrites => Open::CodeHostWrites(site.code_host_writes(&by, caller)?),
            Port::Identity => Open::Identity(site.identity(&by, caller)?),
            Port::Board => Open::Board(site.board(&by, caller)?),
            Port::Runs => Open::Runs(site.runs(&by, caller)?),
            Port::Site | Port::Mint | Port::Credential => {
                return Err(p::Outcome::Refused(p::Refusal::Unsupported))
            }
        };
        let handle = self.next;
        self.next += 1;
        if matches!(by, p::Actor::Person(_)) {
            self.persons.insert(handle);
            if caller == p::Caller::new(SESSION_CALLER) {
                self.sessions.insert(handle);
            }
        }
        self.open.insert(handle, Opened { by, on: open });
        Ok((Item::Int(handle as i64), Vec::new()))
    }
}

/// Answer one caller's connection on `socket` from `site` until the caller
/// closes it or breaks the profile, which closes it from this end.
pub fn answer(stream: UnixStream, socket: Socket, site: &dyn p::Site, desk: &Desk) {
    answer_with(stream, socket, site, desk, None);
}

/// As [`answer`], with the host's `mint` for the cycle mint port: `Some`
/// where the host has an upstream to mint through, `None` on the direct
/// path, where the port answers the refusal the wire gives with no
/// upstream and every other frame is byte equal to what `answer` gives
/// (#4421 G2a).
pub fn answer_with(
    stream: UnixStream,
    socket: Socket,
    site: &dyn p::Site,
    desk: &Desk,
    mint: Option<&dyn crate::credential::Minter>,
) {
    answer_credentials(stream, socket, site, desk, mint, None);
}

/// As [`answer_with`], with the host's answer to the credential port:
/// `Some` on the adapter host, whose peer check admits the instance's
/// own processes, none elsewhere. A connection that asks the credential
/// port is closed when its call ends: the holder's questions are asked
/// inside that call alone (tehas-app/tehas-factory#5179).
pub fn answer_credentials(
    stream: UnixStream,
    socket: Socket,
    site: &dyn p::Site,
    desk: &Desk,
    mint: Option<&dyn crate::credential::Minter>,
    credential: Option<&dyn crate::credential::CredentialHost>,
) {
    answer_at(
        stream,
        sockets::Serve::Caller(socket),
        site,
        desk,
        mint,
        credential,
    );
}

/// As [`answer_credentials`], on the one socket of a child host: its
/// caller is the command that started it, which reads whole lists on
/// whichever socket the child bound ([`sockets::Serve::Child`]). The
/// service never answers by this.
pub fn answer_child(
    stream: UnixStream,
    socket: Socket,
    site: &dyn p::Site,
    desk: &Desk,
    mint: Option<&dyn crate::credential::Minter>,
    credential: Option<&dyn crate::credential::CredentialHost>,
) {
    answer_at(
        stream,
        sockets::Serve::Child(socket),
        site,
        desk,
        mint,
        credential,
    );
}

/// Answer one agent connection: the socket the host binds in the folder
/// of the agent's own where the unit names the agent's uids, and whose
/// peer check admits those and root alone. The connection is given no
/// minter and no credential answer: the agent's socket serves neither
/// port, on any frame, and holds no mint or credential material of its
/// own. The scope words it knows are the agent's two, held before any
/// credential of a frame is read.
pub fn answer_agent(stream: UnixStream, site: &dyn p::Site, desk: &Desk) {
    answer_at(stream, sockets::Serve::Agent, site, desk, None, None);
}

fn answer_at(
    stream: UnixStream,
    socket: sockets::Serve,
    site: &dyn p::Site,
    desk: &Desk,
    mint: Option<&dyn crate::credential::Minter>,
    credential: Option<&dyn crate::credential::CredentialHost>,
) {
    desk.attach(stream);
    let mut peer = Peer {
        desk,
        socket,
        site,
        minter: mint,
        credential,
        asked_credential: false,
        served_other: false,
        close_after: false,
        stamp: None,
        open: HashMap::new(),
        persons: BTreeSet::new(),
        sessions: BTreeSet::new(),
        in_call: None,
        next: 0,
        later: BTreeSet::new(),
        stream_broke: false,
        record: record::Live::opened(),
    };
    peer.serve();
    // The handles go first, then the connection, whoever else holds the
    // desk.
    drop(peer);
    desk.detach();
}

impl Peer<'_> {
    /// The calls of the connection, one after another, until the caller
    /// closes it or breaks the profile.
    fn serve(&mut self) {
        while let Some(frame) = self.recv(CALL_WAIT) {
            if frame.kind != Kind::Call {
                // Nothing but a call opens an exchange from the caller's end.
                return;
            }
            let call = frame.call;
            if is_drop(&frame) {
                // The one call with no `end`: it is answered by nothing,
                // and its call closed on the line with the frame.
                self.let_go(&frame.body);
                continue;
            }
            let metered = self.record.as_ref().map(|_| meter_sum(self.site));
            let room = room::Open::on(self.socket);
            let (answer, cause) = self.lent(call, &frame.body);
            let answer = unserved(answer, cause);
            // What the record says of an answer is read before its item goes
            // into the frame.
            let answer = answer.and_then(|(item, bytes)| {
                let failed = failed(&item);
                Ok((fitting(call, item, cause)?, bytes, failed))
            });
            if self.desk.broken() || self.stream_broke {
                // A renewal left the connection out of step, or a live
                // stream lost its line: closed, unanswered. What the
                // stream wrote before it broke stays written.
                self.settle();
                return;
            }
            let failed = match &answer {
                Ok((_, _, failed)) => failed.clone(),
                Err(why) => Some(why.clone()),
            };
            let word = failed.map_or("ok".to_string(), |why| {
                end_of(&why, None)
                    .text("outcome")
                    .unwrap_or_default()
                    .to_string()
            });
            let sent = match answer {
                Ok((end, bytes, _)) => self
                    .stream(call, &bytes)
                    .and_then(|()| self.send(Kind::End, call, end)),
                Err(outcome) => {
                    // The upstream path's cause, in the host's own
                    // words, rides an unavailable end (10.7): a timeout
                    // carries the call's last upstream cause, if any.
                    // The not-served cause rides a refused end too:
                    // that refusal's word says an answer is not to be
                    // had yet, and the cause names the industry beside
                    // the host as the thing to upgrade. A reader that
                    // does not know the cause passes over it. A
                    // forbidden end carries the causes that refuse
                    // the ask, which say what a person has to change.
                    let cause = cause
                        .filter(|c| match &outcome {
                            p::Outcome::Unavailable { .. } => true,
                            p::Outcome::Forbidden => c.refuses(),
                            p::Outcome::Refused(p::Refusal::Unsupported) => *c == Cause::NotServed,
                            p::Outcome::Unread(_) => c.of_a_query(),
                            _ => false,
                        })
                        .map(|c| c.to_string());
                    // A credential call's refusal says the host took it,
                    // so its caller never reads it as a host that knows
                    // no credential port (tehas-app/tehas-factory#5226).
                    let end = if let Some(bytes) = room::over() {
                        crate::caller::long_end_of(&outcome, bytes)
                    } else if self.asked_credential {
                        crate::caller::taken_end_of(&outcome, cause.as_deref())
                    } else {
                        end_of(&outcome, cause.as_deref())
                    };
                    self.send(Kind::End, call, end)
                }
            };
            drop(room);
            if sent.is_none() {
                return;
            }
            if let (Some(live), Some(metered)) = (&self.record, metered) {
                let body = &frame.body;
                live.line(
                    now_secs(),
                    [
                        body.text("port").unwrap_or("site"),
                        body.text("method").unwrap_or_default(),
                        self.socket.name().trim_end_matches(".sock"),
                        &word,
                    ],
                    u32::try_from(meter_sum(self.site).saturating_sub(metered)).unwrap_or(u32::MAX),
                );
            }
            self.settle();
            if self.close_after {
                // The credential call's end went out: the host closes,
                // so the holder's trust ends with the call it was
                // asked in (#5179).
                return;
            }
        }
    }
}

/// Whether `frame` is a call that lets a handle go.
fn is_drop(frame: &Frame) -> bool {
    frame.kind == Kind::Call && frame.body.text("method") == Some(DROP)
}

fn meter_sum(site: &dyn p::Site) -> u64 {
    site.meter().iter().map(|row| u64::from(row.calls)).sum()
}

/// The five caller sockets of one directory, each answered from one site:
/// what the adapter host serves, and what a test hands a program under
/// test as its operator-given source. The sockets go when it is dropped.
pub struct Served {
    dir: PathBuf,
}

impl Served {
    /// Bind the five sockets in `dir` and answer every connection on its
    /// own thread from `site`, at most `MAX_CONNECTIONS` of them live on
    /// one socket: past the bound a connection is closed on sight, so no
    /// caller makes threads on the host without end (10.5).
    pub fn start(dir: &Path, site: Arc<dyn p::Site>) -> io::Result<Served> {
        Served::start_making(dir, move |_: &Desk| site.clone(), None, None)
    }

    /// As [`Served::start`], each connection answered from the site
    /// `make` gives for its desk, as the adapter host makes one instance
    /// for each connection: a site so made reads the links of each call
    /// from that desk (`Desk::links`).
    pub fn start_with(
        dir: &Path,
        make: impl Fn(&Desk) -> Arc<dyn p::Site> + Send + Sync + 'static,
    ) -> io::Result<Served> {
        Served::start_making(dir, make, None, None)
    }

    /// As [`Served::start`], with the host's minter for the mint port:
    /// every socket answers a mint call as `minter` answers it, where
    /// [`Served::start`] leaves the port with its no-upstream refusal.
    /// The law that runs a program's ask of the token command over the
    /// port gives its fake minter here (tehas-app/tehas-factory#5237).
    pub fn start_minting(
        dir: &Path,
        site: Arc<dyn p::Site>,
        minter: Arc<dyn crate::credential::Minter>,
    ) -> io::Result<Served> {
        Served::start_making(dir, move |_: &Desk| site.clone(), Some(minter), None)
    }

    /// As [`Served::start_with`], with `credential` answering the
    /// credential port in place of the laws' own answer: a test world
    /// that stands for the adapter host of a direct road answers the
    /// calls its programs make as the host's desk answers them.
    #[cfg(any(feature = "test-ports", test))]
    pub fn start_crediting(
        dir: &Path,
        make: impl Fn(&Desk) -> Arc<dyn p::Site> + Send + Sync + 'static,
        credential: Arc<dyn crate::credential::CredentialHost>,
    ) -> io::Result<Served> {
        Served::start_making(dir, make, None, Some(credential))
    }

    fn start_making(
        dir: &Path,
        make: impl Fn(&Desk) -> Arc<dyn p::Site> + Send + Sync + 'static,
        mint: Option<Arc<dyn crate::credential::Minter>>,
        credential: Option<Arc<dyn crate::credential::CredentialHost>>,
    ) -> io::Result<Served> {
        let make: Arc<Make> = Arc::new(make);
        for (socket, listener) in sockets::bind(dir)?.into_bound() {
            let make = make.clone();
            let mint = mint.clone();
            let credential = credential.clone();
            let live = Arc::new(AtomicUsize::new(0));
            std::thread::spawn(move || accept(&listener, socket, &make, mint, credential, live));
        }
        Ok(Served {
            dir: dir.to_path_buf(),
        })
    }

    /// The directory the sockets are in: the address a caller is given.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// For a test: `site` served in a directory of its own under the
    /// temporary directory, short enough for a socket's path.
    pub fn temp(site: Arc<dyn p::Site>) -> io::Result<Served> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ad-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        // The host's own directory: no group or other may write to it,
        // whatever the umask.
        std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
            .create(&dir)?;
        // The whole directory is this helper's: a bind that fails takes
        // it away too, so no folder stands without a guard to end it.
        Served::start(&dir, site).inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&dir);
        })
    }

    /// The name and value a program under test is given, so it takes its
    /// ports from this directory by the one path it takes them on a host.
    pub fn env(&self) -> (&'static str, &Path) {
        (operator::SOCK_DIR, &self.dir)
    }

    /// The site of `socket`'s caller here, reached as a program reaches
    /// it, with no id on record: it pins nothing of its own, and the
    /// served site answers its writes as it would any caller's.
    pub fn site(&self, socket: Socket) -> Arc<dyn p::Site> {
        operator::site_at(&self.dir, socket, Ok(None))
    }

    /// The site of `socket`'s caller, holding the served directory for as
    /// long as the site lives: what a test hands logic that takes a site.
    pub fn into_site(self, socket: Socket) -> ServedSite {
        ServedSite {
            site: self.site(socket),
            _served: self,
        }
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        // The folder goes whole, sockets and all: what a run left in it
        // must not outlive the guard, on the failure path as on the
        // passing one.
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A caller's site over a served directory it holds: every method is the
/// caller's site's own.
pub struct ServedSite {
    site: Arc<dyn p::Site>,
    _served: Served,
}

impl p::Site for ServedSite {
    fn realms(&self) -> &[p::Realm] {
        self.site.realms()
    }
    fn tickets(&self, by: &p::Actor, c: p::Caller) -> p::Got<Box<dyn p::Tickets + Send>> {
        self.site.tickets(by, c)
    }
    fn ticket_writes(
        &self,
        by: &p::Actor,
        c: p::Caller,
    ) -> p::Got<Box<dyn p::TicketWrites + Send>> {
        self.site.ticket_writes(by, c)
    }
    fn blueprints(&self, by: &p::Actor, c: p::Caller) -> p::Got<Box<dyn p::Blueprints + Send>> {
        self.site.blueprints(by, c)
    }
    fn blueprint_writes(
        &self,
        by: &p::Actor,
        c: p::Caller,
    ) -> p::Got<Box<dyn p::BlueprintWrites + Send>> {
        self.site.blueprint_writes(by, c)
    }
    fn code_host(&self, by: &p::Actor, c: p::Caller) -> p::Got<Box<dyn p::CodeHost + Send>> {
        self.site.code_host(by, c)
    }
    fn code_host_writes(
        &self,
        by: &p::Actor,
        c: p::Caller,
    ) -> p::Got<Box<dyn p::CodeHostWrites + Send>> {
        self.site.code_host_writes(by, c)
    }
    fn identity(&self, by: &p::Actor, c: p::Caller) -> p::Got<Box<dyn p::Identity + Send>> {
        self.site.identity(by, c)
    }
    fn board(&self, by: &p::Actor, c: p::Caller) -> p::Got<Box<dyn p::Board + Send>> {
        self.site.board(by, c)
    }
    fn runs(&self, by: &p::Actor, c: p::Caller) -> p::Got<Box<dyn p::Runs + Send>> {
        self.site.runs(by, c)
    }
    fn meter(&self) -> Vec<p::MeterRow> {
        self.site.meter()
    }
    fn mark_name(&self, mark: &p::Mark) -> String {
        self.site.mark_name(mark)
    }
    fn marker_text(&self, marker: &p::Marker) -> String {
        self.site.marker_text(marker)
    }
    fn read_names(&self, text: &str) -> p::Got<Vec<p::Named>> {
        self.site.read_names(text)
    }
    fn project_of(&self, remote: &p::GitRemote) -> Option<p::ProjectName> {
        self.site.project_of(remote)
    }
    fn read_page(&self, page: &p::SitePage) -> p::Got<Option<p::WebLink>> {
        self.site.read_page(page)
    }
    fn holds_marker(&self, text: &str) -> bool {
        self.site.holds_marker(text)
    }
    fn commit_email(&self, who: &p::Account) -> Option<String> {
        self.site.commit_email(who)
    }
    fn until(&self, until: p::At) -> Arc<dyn p::Site> {
        self.site.until(until)
    }
}

/// What makes the site of one connection from its desk.
type Make = dyn Fn(&Desk) -> Arc<dyn p::Site> + Send + Sync;

fn accept(
    listener: &UnixListener,
    socket: Socket,
    make: &Arc<Make>,
    mint: Option<Arc<dyn crate::credential::Minter>>,
    given: Option<Arc<dyn crate::credential::CredentialHost>>,
    live: Arc<AtomicUsize>,
) {
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                if live.fetch_add(1, Ordering::Relaxed) >= MAX_CONNECTIONS {
                    // Past the bound: refused, closed unread, so the
                    // caller reads the close and connects nowhere.
                    live.fetch_sub(1, Ordering::Relaxed);
                    continue;
                }
                let make = make.clone();
                let mint = mint.clone();
                let given = given.clone();
                let live = live.clone();
                std::thread::spawn(move || {
                    let desk = Desk::new(RENEW);
                    let site = make(&desk);
                    #[cfg(any(feature = "test-ports", test))]
                    SERVING.with(|s| *s.borrow_mut() = Some(desk.clone()));
                    // A served socket answers what its table promises, so
                    // the builds that read their sockets' port sets wire
                    // the laws' credential host; the others answer the
                    // port as they did before it was served anywhere. A
                    // host a test world gave answers in their place.
                    #[cfg(any(feature = "test-ports", test))]
                    let credential: Option<
                        &dyn crate::credential::CredentialHost,
                    > = Some(given.as_deref().unwrap_or(&LawCred));
                    #[cfg(not(any(feature = "test-ports", test)))]
                    let credential: Option<
                        &dyn crate::credential::CredentialHost,
                    > = given.as_deref();
                    answer_credentials(
                        stream,
                        socket,
                        site.as_ref(),
                        &desk,
                        mint.as_deref(),
                        credential,
                    );
                    // The thread is the connection: when it ends, one
                    // place frees up on this socket.
                    live.fetch_sub(1, Ordering::Relaxed);
                });
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return,
        }
    }
}

#[cfg(any(feature = "test-ports", test))]
thread_local! {
    /// The desk of the connection this thread serves.
    static SERVING: std::cell::RefCell<Option<Desk>> = const { std::cell::RefCell::new(None) };
}

/// For a law: `site` behind an industry that does not know the query of `op`,
/// each call of it ended as the gate ends it, with the cause beside it.
#[cfg(any(feature = "test-ports", test))]
pub fn not_knowing(
    site: p::fake::Faulty<p::fake::FakeSite>,
    op: p::fake::Op,
) -> p::fake::Faulty<p::fake::FakeSite> {
    let met = |_: &p::fake::World| {
        SERVING.with(|desk| {
            if let Some(mut desk) = desk.borrow().clone() {
                crate::words::Keys::failed(&mut desk, Cause::UnknownQuery);
            }
        })
    };
    let site = site.on(op, p::fake::Fault::UnreachableMaybe);
    (1..=20).fold(site, |site, n| site.when(op, n, met))
}

/// For a law: `served` behind a host that takes every call and answers all
/// but `method`'s: from the first of those on, its connection says nothing.
#[cfg(any(feature = "test-ports", test))]
pub struct Hung {
    dir: PathBuf,
    asked: Arc<AtomicUsize>,
    _served: Served,
}

#[cfg(any(feature = "test-ports", test))]
impl Hung {
    pub fn on(served: Served, socket: Socket, method: &'static str) -> io::Result<Hung> {
        use std::io::Write as _;
        let dir = served.dir().with_extension("h");
        std::fs::create_dir(&dir)?;
        let listener = UnixListener::bind(dir.join(socket.name()))?;
        let asked = Arc::new(AtomicUsize::new(0));
        let (count, host) = (asked.clone(), served.dir().join(socket.name()));
        std::thread::spawn(move || {
            for caller in listener.incoming().flatten() {
                let count = count.clone();
                let hung = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let Ok(host) = UnixStream::connect(&host) else {
                    return;
                };
                let (Ok(mut from), Ok(mut to)) = (host.try_clone(), caller.try_clone()) else {
                    return;
                };
                let held = hung.clone();
                std::thread::spawn(move || {
                    let mut bytes = [0; 4096];
                    while let Ok(n @ 1..) = from.read(&mut bytes) {
                        if held.load(Ordering::SeqCst) || to.write_all(&bytes[..n]).is_err() {
                            return;
                        }
                    }
                });
                let (mut caller, mut host) = (caller, host);
                std::thread::spawn(move || {
                    let mut bytes = [0; 65536];
                    // The method's word as the profile writes it, with its
                    // length, so no longer word holds it.
                    let word = [&[0x60 | method.len() as u8], method.as_bytes()].concat();
                    while let Ok(n @ 1..) = caller.read(&mut bytes) {
                        if bytes[..n].windows(word.len()).any(|w| w == word.as_slice()) {
                            hung.store(true, Ordering::SeqCst);
                            count.fetch_add(1, Ordering::SeqCst);
                        }
                        if host.write_all(&bytes[..n]).is_err() {
                            return;
                        }
                    }
                    // The caller gave up: the host reads its close too.
                    let _ = host.shutdown(std::net::Shutdown::Both);
                });
            }
        });
        Ok(Hung {
            dir,
            asked,
            _served: served,
        })
    }

    /// The directory a program under test is given (`operator::SOCK_DIR`).
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// How often the method was asked.
    pub fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

#[cfg(any(feature = "test-ports", test))]
impl Drop for Hung {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The laws' answer to the credential port, wired into [`accept`] by the
/// builds that read their sockets' port sets: the sign-in is the call the
/// table rules answered on every socket that serves the port at all, the
/// plugin gate among them, so a served socket answers what its table
/// promises and the other four stay the desk's alone
/// (tehas-app/tehas-factory#5179). The mains' laws of their sockets' port
/// sets read the table through this answer; the desk's own laws of the
/// rest are the adapter crate's.
#[cfg(any(feature = "test-ports", test))]
struct LawCred;

#[cfg(any(feature = "test-ports", test))]
impl crate::credential::CredentialHost for LawCred {
    fn credential(
        &self,
        _socket: Socket,
        method: crate::credential::Method,
        _args: &crate::credential::Args,
        _for_project: Option<&str>,
        _at: Option<p::At>,
        _desk: &Desk,
    ) -> Result<Item, p::Outcome> {
        match method {
            crate::credential::Method::SignedIn => {
                Ok(crate::credential::end_signed_in(&p::SignedIn::new(
                    p::Account::new(
                        p::Realm::CodeHost,
                        p::Login::new("law"),
                        p::AccountKind::Person,
                    ),
                    p::Token::new(p::Secret::new("law-token"), p::At::new(4_000_000_000)),
                )))
            }
            _ => Err(p::Outcome::Forbidden),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{Calls, Connection as Direction, MAX_UNACKED};
    use std::io::Write as _;
    use tehas_ports::fake::{FakeSite, World};
    use tehas_ports::{Credentials as _, Site as _};

    /// A failure that may have been sent stays what it is, whatever the
    /// cause: the forbidden end of an upstream that does not know the word
    /// says that nothing was.
    #[test]
    fn a_failure_that_may_have_been_sent_is_not_made_forbidden() {
        let cause = Some(Cause::ScopeNotServed);
        let unavailable = |sent| p::Outcome::Unavailable {
            why: p::Passing::Broken,
            sent,
        };
        for (why, stays) in [
            (p::Outcome::Forbidden, false),
            (unavailable(p::Sent::No), false),
            (unavailable(p::Sent::Maybe), true),
            (p::Outcome::Unread(p::Unread::Malformed), true),
        ] {
            let item = encode(&Err::<(), _>(why.clone())).expect("encodes");
            let got = unserved(Ok((item.clone(), Vec::new())), cause);
            let want = if stays {
                Ok((item, Vec::new()))
            } else {
                Err(p::Outcome::Forbidden)
            };
            assert_eq!(got, want, "{why:?}");
        }
    }

    /// The write words `scopes::may` reads are the words each write
    /// port's dispatch answers as writes: none of them is a read of the
    /// port, and each is a word its write dispatch knows. A word dropped
    /// from a list, or one the dispatch stops knowing, fails here.
    #[test]
    fn the_write_words_of_the_scopes_are_the_dispatchs_writes() {
        let site = FakeSite::new(&World::same_item());
        let by = p::Actor::Ours(p::Scope::Full);
        let caller = p::Caller::new("serve");
        let unsupported = Err(p::Outcome::Refused(p::Refusal::Unsupported));
        let knows = |answer: &Answer| *answer != unsupported;
        let mut tickets_w = site.ticket_writes(&by, caller).expect("open");
        for word in scopes::TICKET_WRITE_WORDS {
            assert_eq!(
                tickets(tickets_w.as_mut(), word, &Item::Null),
                unsupported,
                "{word}"
            );
            assert!(
                knows(&ticket_writes(tickets_w.as_mut(), word, &Item::Null)),
                "{word}"
            );
        }
        let mut blueprints_w = site.blueprint_writes(&by, caller).expect("open");
        for word in scopes::BLUEPRINT_WRITE_WORDS {
            let read = blueprints(blueprints_w.as_mut(), word, &Item::Null, None);
            assert_eq!(read, unsupported, "{word}");
            let write = blueprint_writes(blueprints_w.as_mut(), word, &Item::Null, None);
            assert!(knows(&write), "{word}");
        }
        let mut changes_w = site.code_host_writes(&by, caller).expect("open");
        for word in scopes::CODE_HOST_WRITE_WORDS {
            let read = code_host(changes_w.as_mut(), word, &Item::Null, None);
            assert_eq!(read, unsupported, "{word}");
            let write = code_host_writes(changes_w.as_mut(), word, &Item::Null, None, None);
            assert!(knows(&write), "{word}");
        }
    }

    /// A handle as `open` keeps it, for a law that makes its peer itself.
    fn opened(by: &p::Actor, on: Open) -> Opened {
        Opened { by: by.clone(), on }
    }

    /// The caller's end of a pair, writing frames by hand.
    struct Caller {
        stream: UnixStream,
        out: Direction,
        in_bound: Direction,
        calls: Calls,
        next: u64,
    }

    impl Caller {
        fn put(&mut self, kind: Kind, call: u64, body: Body) {
            let frame = Frame {
                v: frame::PROTOCOL_V,
                seq: self.out.next_seq(),
                call,
                kind,
                body,
            };
            self.out.take(&frame, &mut self.calls).expect("in profile");
            self.stream
                .write_all(&frame::encode(&frame))
                .expect("the frame goes out");
        }

        /// A drop of `handle` on `port`, its body padded by `pad` bytes.
        fn drop_of(&mut self, port: &str, handle: i64, pad: usize) {
            self.next += 1;
            let call = self.next;
            let body = Body::map(vec![
                ("port".to_string(), Item::Text(port.to_string())),
                ("method".to_string(), Item::Text(DROP.to_string())),
                ("handle".to_string(), Item::Int(handle)),
                ("pad".to_string(), Item::Text("x".repeat(pad))),
            ]);
            self.put(Kind::Call, call, body);
            self.calls.close(call);
        }

        /// One frame in, held to the profile.
        fn take(&mut self) -> Frame {
            let mut head = [0u8; 4];
            self.stream.read_exact(&mut head).expect("a frame");
            let mut buffer = vec![0u8; 4 + u32::from_be_bytes(head) as usize];
            buffer[..4].copy_from_slice(&head);
            self.stream.read_exact(&mut buffer[4..]).expect("whole");
            let frame = frame::decode(&buffer).expect("one frame");
            self.in_bound
                .take(&frame, &mut self.calls)
                .expect("in profile");
            frame
        }

        fn chunk(&mut self) {
            assert_eq!(self.take().kind, Kind::Chunk);
        }
    }

    const CHUNKS: usize = 7;

    /// A stream of call 0 on a connection that holds one code host handle,
    /// number 0: `during` runs while the stream waits for its credit, then
    /// every chunk is acked. What the stream ended with comes back with
    /// the drops the call's end left held, and whether the handle is
    /// still open.
    fn through_credit(
        site: &FakeSite,
        during: impl FnOnce(&mut Caller),
    ) -> (Option<()>, BTreeSet<u64>, bool) {
        let (host, theirs) = UnixStream::pair().expect("a pair");
        let desk = Desk::new(RENEW);
        desk.attach(host);
        let mut peer = Peer {
            desk: &desk,
            socket: sockets::Serve::Caller(Socket::Dispatch),
            site,
            minter: None,
            stamp: None,
            open: HashMap::new(),
            persons: BTreeSet::new(),
            sessions: BTreeSet::new(),
            in_call: None,
            next: 1,
            later: Default::default(),
            stream_broke: false,
            record: None,
            credential: None,
            asked_credential: false,
            served_other: false,
            close_after: false,
        };
        let by = p::Actor::Ours(p::Scope::Full);
        let handle = site
            .code_host(&by, p::Caller::new("test.serve"))
            .expect("a handle");
        peer.open.insert(0, opened(&by, Open::CodeHost(handle)));
        let mut caller = Caller {
            stream: theirs,
            out: Direction::new(),
            in_bound: Direction::new(),
            calls: Calls::new(),
            next: 0,
        };
        let bytes = vec![7u8; CHUNKS * frame::MAX_CHUNK];
        let ended = std::thread::scope(|s| {
            let server = s.spawn(|| peer.stream(0, &bytes));
            for _ in 0..MAX_UNACKED {
                caller.chunk();
            }
            during(&mut caller);
            for _ in 0..CHUNKS {
                caller.put(Kind::Ack, 0, Body::empty());
            }
            for _ in MAX_UNACKED..CHUNKS {
                caller.chunk();
            }
            server.join().expect("the host's side ends")
        });
        let later = std::mem::take(&mut peer.later);
        (ended, later, peer.open.contains_key(&0))
    }

    #[test]
    fn drops_of_numbers_not_held_during_credit_store_nothing() {
        // More drops than the bound of handles, each padded, none of a
        // number this connection holds on the port named: the host keeps
        // none of them while the stream waits, and the stream ends whole.
        let site = FakeSite::new(&World::same_item());
        let (ended, later, held) = through_credit(&site, |c| {
            for n in 0..(MAX_HANDLES as i64 * 4) {
                c.drop_of("code-host", 1000 + n, 64 << 10);
            }
            c.drop_of("tickets", 0, 64 << 10);
        });
        assert_eq!(ended, Some(()), "the stream ends whole");
        assert_eq!(later.len(), 0, "nothing is stored");
        assert!(held, "the held handle stays");
    }

    #[test]
    fn a_number_dropped_twice_during_credit_is_stored_once_and_held_until_the_call_ends() {
        let site = FakeSite::new(&World::same_item());
        let (ended, later, held) = through_credit(&site, |c| {
            c.drop_of("code-host", 0, 0);
            c.drop_of("code-host", 0, 0);
        });
        assert_eq!(ended, Some(()), "the stream ends whole");
        assert_eq!(later.len(), 1, "the number is stored once");
        assert!(
            held,
            "the handle is held through its call, not freed at once"
        );
    }

    /// The host's end of a sink's stream: the download goes out on the
    /// line as the handle reads it, chunk frames going out and being
    /// acked before the call ends, and what the caller reassembles is
    /// the fake's own file byte for byte. The answer carries no bytes:
    /// the file never stands whole on either side (10.2).
    #[test]
    fn a_sinks_answer_goes_out_chunk_by_chunk_before_the_call_ends() {
        let whole: Vec<u8> = (0..(2 * frame::MAX_CHUNK + 1000))
            .map(|i| (i % 251) as u8)
            .collect();
        let world = World::split().release("v1", &[("tehas.tar.gz", &whole)]);
        let site = FakeSite::new(&world);
        let (host, theirs) = UnixStream::pair().expect("a pair");
        let desk = Desk::new(RENEW);
        desk.attach(host);
        let mut peer = Peer {
            desk: &desk,
            socket: sockets::Serve::Caller(Socket::Dispatch),
            site: &site,
            minter: None,
            stamp: None,
            open: HashMap::new(),
            persons: BTreeSet::new(),
            sessions: BTreeSet::new(),
            in_call: None,
            next: 1,
            later: Default::default(),
            stream_broke: false,
            record: None,
            credential: None,
            asked_credential: false,
            served_other: false,
            close_after: false,
        };
        let by = p::Actor::Ours(p::Scope::Full);
        let handle = site
            .code_host(&by, p::Caller::new("test.serve"))
            .expect("a handle");
        peer.open.insert(0, opened(&by, Open::CodeHost(handle)));
        let mut caller = Caller {
            stream: theirs,
            out: Direction::new(),
            in_bound: Direction::new(),
            calls: Calls::new(),
            next: 0,
        };
        let args = encode(&(
            p::TagName::new("v1").expect("a tag"),
            p::FileName::new("tehas.tar.gz").expect("a name"),
            1u64 << 20,
        ))
        .expect("an ask in the subset");
        let body = Body::map(vec![
            ("port".to_string(), Item::Text("code-host".to_string())),
            ("method".to_string(), Item::Text("download".to_string())),
            ("handle".to_string(), Item::Int(0)),
            ("args".to_string(), args),
        ]);
        let (answer, have, chunks) = std::thread::scope(|s| {
            let server = s.spawn(|| peer.answer(&body, 0));
            let mut have = Vec::new();
            let mut chunks = 0;
            // The chunks are read off the line as they come: every one
            // of them is read and acked before the call's end is known.
            loop {
                let frame = caller.take();
                assert_eq!(frame.kind, Kind::Chunk, "the end came before its stream");
                have.extend_from_slice(frame.body.item_of().bytes().expect("chunk bytes"));
                chunks += 1;
                caller.put(Kind::Ack, 0, Body::empty());
                if have.len() == whole.len() {
                    break;
                }
            }
            let answer = server.join().expect("the call ends");
            (answer, have, chunks)
        });
        assert_eq!(chunks, 3, "the file crossed as a stream of three chunks");
        assert_eq!(have, whole, "the file read back byte for byte");
        let (item, bytes) = answer.expect("the call answered");
        assert!(bytes.is_empty(), "the answer carries no bytes of its own");
        let did: p::Did = decode(&item).expect("the method's answer");
        assert_eq!(did, Ok(()), "the answer is the download's own");
        assert!(!peer.stream_broke, "the line held to the end");
    }

    /// The thread of a connection whose caller asks and does not read ends
    /// with the time of the frame, and its place on the socket is free.
    #[test]
    fn a_connection_whose_caller_does_not_read_ends() {
        let world = World::same_item().ticket(7, |t| t.text(&"w".repeat(400_000)));
        let site = FakeSite::new(&world);
        let (host, theirs) = UnixStream::pair().expect("a pair");
        let desk = Desk::sending(RENEW, std::time::Duration::from_secs(1));
        desk.attach(host);
        let mut peer = Peer {
            desk: &desk,
            socket: sockets::Serve::Caller(Socket::Dispatch),
            site: &site,
            minter: None,
            stamp: None,
            open: HashMap::new(),
            persons: BTreeSet::new(),
            sessions: BTreeSet::new(),
            in_call: None,
            next: 1,
            later: Default::default(),
            stream_broke: false,
            record: None,
            credential: None,
            asked_credential: false,
            served_other: false,
            close_after: false,
        };
        let by = p::Actor::Ours(p::Scope::Full);
        let handle = site
            .tickets(&by, p::Caller::new("test.serve"))
            .expect("a handle");
        peer.open.insert(0, opened(&by, Open::Tickets(handle)));
        let mut caller = Caller {
            stream: theirs,
            out: Direction::new(),
            in_bound: Direction::new(),
            calls: Calls::new(),
            next: 0,
        };
        let key = p::TicketKey::Number(std::num::NonZeroU64::new(7).expect("a number"));
        let args = encode(&(key, p::Depth::All, None::<p::Window>)).expect("an ask");
        let (ended, end) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(|| {
                peer.serve();
                let _ = ended.send(());
            });
            let members = vec![("args".to_string(), args)];
            caller.put(Kind::Call, 1, call_body("tickets", "ticket", 0, members));
            // The first bytes show that the whole answer is on its way.
            let mut head = [0u8; 4];
            caller.stream.read_exact(&mut head).expect("an answer");
            let long = u32::from_be_bytes(head) as usize;
            if long < 700_000 {
                let mut rest = vec![0u8; long];
                let _ = caller.stream.read_exact(&mut rest);
                let _ = caller.stream.shutdown(std::net::Shutdown::Both);
                panic!("no long answer: {}", String::from_utf8_lossy(&rest));
            }
            let over = end.recv_timeout(std::time::Duration::from_secs(10));
            drop(caller);
            assert!(over.is_ok(), "the connection's thread waits on");
        });
    }

    /// The same handle answers a later good call after a panic in its method.
    #[test]
    fn a_panic_in_a_methods_call_gives_the_handle_back() {
        let site = FakeSite::new(&World::same_item());
        let desk = Desk::new(RENEW);
        let mut peer = Peer {
            desk: &desk,
            socket: sockets::Serve::Caller(Socket::Dispatch),
            site: &site,
            minter: None,
            stamp: None,
            open: HashMap::new(),
            persons: BTreeSet::new(),
            sessions: BTreeSet::new(),
            in_call: None,
            next: 1,
            later: Default::default(),
            stream_broke: false,
            record: None,
            credential: None,
            asked_credential: false,
            served_other: false,
            close_after: false,
        };
        let actor = p::Actor::Ours(p::Scope::Full);
        let handle = site.identity(&actor, p::Caller::new("serve"));
        peer.open
            .insert(0, opened(&actor, Open::Identity(handle.expect("open"))));
        let body = Body::map(vec![
            ("port".to_string(), Item::Text("identity".to_string())),
            ("method".to_string(), Item::Text("me".to_string())),
            ("handle".to_string(), Item::Int(0)),
        ]);
        let before = peer.answer(&body, 1).expect("answers before the panic");
        METHOD_PANIC.with(|switch| switch.set(true));
        let boom = std::panic::AssertUnwindSafe(|| peer.answer(&body, 2));
        let panicked = std::panic::catch_unwind(boom);
        METHOD_PANIC.with(|switch| switch.set(false));
        assert!(panicked.is_err(), "the law's panic was swallowed");
        assert_eq!(peer.answer(&body, 3).expect("good again"), before);
    }

    /// A merge that sets its subject or drops its head under the merge
    /// grant is held to a change the cycle's own account opened, as `merge`
    /// is: one of another account's is `Forbidden` and writes nothing, and one whose five
    /// arguments do not read is refused as invalid before anything is
    /// read or written.
    #[test]
    fn a_merge_as_under_the_merge_grant_is_held_to_the_cycles_own_change() {
        let world =
            World::new()
                .change(50, "work", |c| c.title("work"))
                .change(51, "theirs", |c| c.title("theirs").author("alice"));
        let site = FakeSite::new(&world);
        let desk = Desk::new(RENEW);
        let mut peer = Peer {
            desk: &desk,
            socket: sockets::Serve::Caller(Socket::Console),
            site: &site,
            minter: None,
            stamp: None,
            open: HashMap::new(),
            persons: BTreeSet::new(),
            sessions: BTreeSet::new(),
            in_call: None,
            next: 1,
            later: Default::default(),
            stream_broke: false,
            record: None,
            credential: None,
            asked_credential: false,
            served_other: false,
            close_after: false,
        };
        let actor = p::Actor::Ours(p::Scope::CycleMerge);
        let handle = site.code_host_writes(&actor, p::Caller::new("serve"));
        peer.open.insert(
            0,
            opened(&actor, Open::CodeHostWrites(handle.expect("open"))),
        );
        let call = |args: Item| {
            Body::map(vec![
                (
                    "port".to_string(),
                    Item::Text("code-host-writes".to_string()),
                ),
                ("method".to_string(), Item::Text("merge-as".to_string())),
                ("handle".to_string(), Item::Int(0)),
                ("args".to_string(), args),
            ])
        };
        let no = p::ChangeNo::new(51).expect("a number");
        let head = world.head("theirs").expect("a head");
        let theirs = encode(&(no, &head, "main", p::MergeHow::Squash, None::<String>, true))
            .expect("the arguments cross");
        let (wrote, sent) = (world.wrote().len(), world.sent());
        assert_eq!(
            peer.answer(&call(theirs), 1).map(|(item, _)| item),
            Err(p::Outcome::Forbidden),
            "another's change is not merged under the grant"
        );
        assert_eq!(world.wrote().len(), wrote, "nothing was written");
        assert_eq!(world.head("theirs"), Some(head.clone()), "its branch stays");
        let three = encode(&(no, &head, p::MergeHow::Squash)).expect("the arguments cross");
        let baseless = encode(&(no, &head, p::MergeHow::Squash, None::<String>, true))
            .expect("the arguments cross");
        let sent_before = world.sent();
        for (args, what) in [(three, "three arguments"), (baseless, "one with no base")] {
            assert_eq!(
                peer.answer(&call(args), 2).map(|(item, _)| item),
                Err(p::Outcome::Refused(p::Refusal::Invalid)),
                "{what} is no merge-as"
            );
        }
        assert_eq!(world.sent(), sent_before, "nothing was read");
        assert!(sent_before > sent, "the change was read to judge it");
    }

    /// A merge that names the change's branch, still standing, is the answer of its
    /// call, and no failure in the record's eyes: the branch crosses as
    /// the handle gave it, the first time and asked again.
    #[test]
    fn a_merge_as_that_names_the_changes_branch_is_an_answer_and_no_failure() {
        let world = World::new().change(50, "work", |c| c.title("work"));
        let site = FakeSite::new(&world);
        let actor = p::Actor::Ours(p::Scope::CycleMerge);
        let mut h = site
            .code_host_writes(&actor, p::Caller::new("serve"))
            .expect("open");
        let no = p::ChangeNo::new(50).expect("a number");
        let head = world.head("work").expect("a head");
        let mut asked = |drop_head: bool| {
            let args = encode(&(
                no,
                &head,
                "main",
                p::MergeHow::Squash,
                None::<String>,
                drop_head,
            ))
            .expect("the arguments cross");
            let (item, bytes) =
                code_host_writes(h.as_mut(), "merge-as", &args, None, None).expect("an answer");
            assert!(bytes.is_empty(), "the answer carries no bytes of its own");
            assert_eq!(failed(&item), None, "a merge done is no failure");
            decode::<p::Got<Option<p::Branch>>>(&item).expect("the method's answer")
        };
        assert_eq!(asked(false), Ok(None));
        world.push("work", "more work", tehas_ports::fake::OPERATOR);
        let work = p::Branch::new("work").expect("a branch");
        assert_eq!(asked(true), Ok(Some(work.clone())));
        assert_eq!(asked(true), Ok(Some(work)));
    }

    /// The caller's lender for these laws: a credential call asks the
    /// host for its answer, and lends nothing of its own.
    struct NoLend;
    impl crate::site::Lender for NoLend {
        fn lend(&self) -> Option<p::Token> {
            None
        }
    }

    /// The App's long-lived credentials a caller of these laws holds,
    /// counted: what it gives is fixed, and each of its questions is
    /// counted as the holder answers it.
    struct Holder {
        assertion: Option<p::Token>,
        client: Option<p::Client>,
        asked: std::sync::Mutex<(u32, u32)>,
    }

    impl Holder {
        fn holding(assertion: Option<&str>, client: Option<&str>) -> Self {
            Holder {
                assertion: assertion
                    .map(|s| p::Token::new(p::Secret::new(s), p::At::new(4_000_000_000))),
                client: client
                    .map(|c| p::Client::new(c.to_string(), p::Secret::new(format!("{c}-secret")))),
                asked: std::sync::Mutex::new((0, 0)),
            }
        }
    }

    impl p::CredentialHolder for Holder {
        fn assertion(&self) -> Option<p::Token> {
            self.asked.lock().unwrap().0 += 1;
            self.assertion.clone()
        }
        fn client(&self) -> Option<p::Client> {
            self.asked.lock().unwrap().1 += 1;
            self.client.clone()
        }
    }

    /// The host's answer to the credential port, of the laws' own: it
    /// records every call it is asked and, where it asks, puts the
    /// caller's holder questions to the call's desk, recording what came
    /// back. In its plain mode it answers `is-group` alone; in its full
    /// mode it answers all five, the shape of each answer read back
    /// elsewhere (the laws here assert only the end's arm).
    struct CredDesk {
        seen: std::sync::Mutex<Vec<(String, Option<String>)>>,
        asks_holder: bool,
        answers_all: bool,
        got_app: std::sync::Mutex<Option<String>>,
        got_app_twice: std::sync::Mutex<Option<bool>>,
        got_client: std::sync::Mutex<Option<String>>,
    }

    impl CredDesk {
        fn plain() -> Self {
            CredDesk {
                seen: std::sync::Mutex::new(Vec::new()),
                asks_holder: false,
                answers_all: false,
                got_app: std::sync::Mutex::new(None),
                got_app_twice: std::sync::Mutex::new(None),
                got_client: std::sync::Mutex::new(None),
            }
        }
        fn asking() -> Self {
            CredDesk {
                asks_holder: true,
                ..CredDesk::plain()
            }
        }
        fn full() -> Self {
            CredDesk {
                answers_all: true,
                ..CredDesk::plain()
            }
        }
    }

    impl crate::credential::CredentialHost for CredDesk {
        fn credential(
            &self,
            _socket: Socket,
            method: crate::credential::Method,
            args: &crate::credential::Args,
            for_project: Option<&str>,
            _at: Option<p::At>,
            desk: &Desk,
        ) -> Result<Item, p::Outcome> {
            self.seen
                .lock()
                .unwrap()
                .push((method.word().to_string(), for_project.map(str::to_string)));
            if self.asks_holder {
                let by = Instant::now() + Duration::from_secs(10);
                let mut keys = desk.clone();
                let once = keys.app(by);
                let twice = keys.app(by);
                *self.got_app.lock().unwrap() = once.map(|t| t.secret.expose().to_string());
                *self.got_app_twice.lock().unwrap() = Some(twice.is_some());
                *self.got_client.lock().unwrap() = keys.client(by).map(|c| c.id.clone());
            }
            match method {
                crate::credential::Method::IsGroup => {
                    Ok(Item::Bool(args.name.as_deref() == Some("tehas-bot")))
                }
                _ if self.answers_all => Ok(Item::Bool(true)),
                _ => Err(p::Outcome::Refused(p::Refusal::Unsupported)),
            }
        }
    }

    /// A socket directory of the laws: made 0700, and taken away whole
    /// with everything in it when it goes out of scope, so a law that
    /// fails part way leaves no folder behind.
    struct SockDir {
        dir: PathBuf,
    }

    impl SockDir {
        fn new() -> SockDir {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "ad-{}-c{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            // The host's own directory: no group or other may write to
            // it, whatever the umask.
            std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
                .create(&dir)
                .expect("the socket directory");
            SockDir { dir }
        }
    }

    impl Drop for SockDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// One socket of a directory of the laws, answered from the fake site
    /// and the credential desk `cred`: the caller works on the path
    /// inside `ask`, and the answer says whether the host closed the
    /// connection once the call's end went out, which it must, so the
    /// holder's trust never reaches a second call
    /// (tehas-app/tehas-factory#5179).
    fn socket_answered_by(
        socket: Socket,
        cred: Option<&dyn crate::credential::CredentialHost>,
        calls: usize,
        ask: impl FnOnce(&Path),
    ) -> bool {
        let socks = SockDir::new();
        let dir = &socks.dir;
        let listener = sockets::bind(dir)
            .expect("the sockets bind")
            .into_bound()
            .into_iter()
            .find(|(bound, _)| *bound == socket)
            .map(|(_, listener)| listener)
            .expect("the socket the law asks");
        let world = World::same_item();
        let site = FakeSite::new(&world);
        let closed = std::thread::scope(|s| {
            let host = s.spawn(|| {
                // One connection answered per call the law makes: the
                // loop ends when every one of them has closed.
                for _ in 0..calls {
                    let (stream, _) = listener.accept().expect("a connection");
                    let desk = Desk::new(RENEW);
                    answer_credentials(stream, socket, &site, &desk, None, cred);
                }
            });
            ask(dir);
            // The answer loop returns only when the connection ends:
            // its end is the host's own witness that it closed.
            host.join().is_ok()
        });
        closed
    }

    #[test]
    fn a_credential_call_is_answered_by_the_host_and_its_connection_closes_with_it() {
        let desk = CredDesk::plain();
        let closed = socket_answered_by(Socket::PluginGate, Some(&desk), 2, |dir| {
            let mut creds = crate::credential::AdapterCredentials::new(
                dir,
                Socket::PluginGate,
                Arc::new(NoLend),
                None,
            );
            assert_eq!(
                creds.is_group(&p::Login::new("tehas-bot")),
                Ok(true),
                "the host's answer, read back as a truth"
            );
            assert_eq!(
                creds.is_group(&p::Login::new("stranger")),
                Ok(false),
                "every call is a connection of its own"
            );
        });
        assert!(closed, "the host closed the connection as the end went out");
        assert_eq!(
            desk.seen.lock().unwrap().as_slice(),
            &[
                ("is-group".to_string(), None),
                ("is-group".to_string(), None),
            ],
            "the frames name the method, and no `for` rides a nameless caller"
        );
    }

    /// The host's own refusal of a credential call says it took the
    /// call, so its caller never reads it as a host with no credential
    /// port and does the work itself (tehas-app/tehas-factory#5226).
    #[test]
    fn a_refused_credential_call_says_the_host_took_it() {
        let desk = CredDesk::plain();
        let closed = socket_answered_by(Socket::PluginGate, Some(&desk), 1, |dir| {
            let mut creds = crate::credential::AdapterCredentials::new(
                dir,
                Socket::PluginGate,
                Arc::new(NoLend),
                None,
            );
            assert_eq!(
                creds.mint(p::Scope::Full).err(),
                Some(p::Outcome::Refused(p::Refusal::Unsupported)),
                "the desk's refusal"
            );
            assert_eq!(creds.untaken(), None, "the host took the call");
        });
        assert!(closed, "one call, one connection, closed");
    }

    #[test]
    fn the_host_asks_the_holders_questions_inside_the_call_and_each_once() {
        let holder = Arc::new(Holder::holding(Some("assertion-bytes"), Some("client-id")));
        let desk = CredDesk::asking();
        let closed = socket_answered_by(Socket::PluginGate, Some(&desk), 1, |dir| {
            let mut creds = crate::credential::AdapterCredentials::new(
                dir,
                Socket::PluginGate,
                Arc::new(NoLend),
                Some(holder.clone()),
            );
            assert_eq!(creds.is_group(&p::Login::new("tehas-bot")), Ok(true));
        });
        assert!(closed, "one call, one connection, closed");
        assert_eq!(
            desk.got_app.lock().unwrap().as_deref(),
            Some("assertion-bytes"),
            "the assertion the holder signed comes back to the host"
        );
        assert_eq!(
            *desk.got_app_twice.lock().unwrap(),
            Some(false),
            "the same question is asked once a call"
        );
        assert_eq!(
            desk.got_client.lock().unwrap().as_deref(),
            Some("client-id"),
            "the client rides the same call's callback frames"
        );
        assert_eq!(
            *holder.asked.lock().unwrap(),
            (1, 1),
            "the holder is asked each kind once, never twice"
        );
    }

    #[test]
    fn a_caller_with_no_holder_refuses_the_hosts_questions() {
        let desk = CredDesk::asking();
        let closed = socket_answered_by(Socket::PluginGate, Some(&desk), 1, |dir| {
            let mut creds = crate::credential::AdapterCredentials::new(
                dir,
                Socket::PluginGate,
                Arc::new(NoLend),
                None,
            );
            assert_eq!(creds.is_group(&p::Login::new("tehas-bot")), Ok(true));
        });
        assert!(closed);
        assert!(
            desk.got_app.lock().unwrap().is_none() && desk.got_client.lock().unwrap().is_none(),
            "a caller with no holder answers refused, and the host keeps nothing"
        );
    }

    #[test]
    fn a_host_that_answers_none_of_the_five_refuses_the_port_before_anything_runs() {
        let closed = socket_answered_by(Socket::PluginGate, None, 1, |dir| {
            let mut creds = crate::credential::AdapterCredentials::new(
                dir,
                Socket::PluginGate,
                Arc::new(NoLend),
                None,
            );
            assert_eq!(
                creds.is_group(&p::Login::new("tehas-bot")),
                Err(p::Outcome::Forbidden),
                "a port the host does not answer is Forbidden, as one the socket does not serve is"
            );
        });
        assert!(closed);
    }

    #[test]
    fn the_for_entry_rides_the_frame_of_a_named_project_alone() {
        let desk = CredDesk::plain();
        socket_answered_by(Socket::PluginGate, Some(&desk), 2, |dir| {
            let mut named = crate::credential::AdapterCredentials::new(
                dir,
                Socket::PluginGate,
                Arc::new(NoLend),
                None,
            )
            .of(&p::RepoName::new("acme/widgets").expect("a repository"));
            let mut own = crate::credential::AdapterCredentials::new(
                dir,
                Socket::PluginGate,
                Arc::new(NoLend),
                None,
            );
            assert!(named.is_group(&p::Login::new("tehas-bot")).is_ok());
            assert!(own.is_group(&p::Login::new("tehas-bot")).is_ok());
        });
        assert_eq!(
            desk.seen.lock().unwrap().as_slice(),
            &[
                ("is-group".to_string(), Some("acme/widgets".to_string())),
                ("is-group".to_string(), None),
            ],
            "the `for` entry rides the frame of the caller that names a project, and no other"
        );
    }

    /// The credential port's five calls, in the order the laws walk them.
    const FIVE: [crate::credential::Method; 5] = [
        crate::credential::Method::App,
        crate::credential::Method::IsGroup,
        crate::credential::Method::Mint,
        crate::credential::Method::SignedIn,
        crate::credential::Method::AppMade,
    ];

    /// The frame arguments of one method: `app` takes nothing,
    /// `is-group` a name, `mint` a scope, `signed-in` a code and a
    /// back, `app-made` an app-made code.
    fn credential_args(method: crate::credential::Method) -> crate::credential::Args {
        use crate::credential::Method;
        crate::credential::Args {
            scope: matches!(method, Method::Mint).then_some(p::Scope::Read),
            name: matches!(method, Method::IsGroup).then(|| "tehas-bot".to_string()),
            code: matches!(method, Method::SignedIn | Method::AppMade)
                .then(|| p::Secret::new("law-code")),
            back: matches!(method, Method::SignedIn).then(|| "https://back.test/".to_string()),
        }
    }

    /// One credential call of `method` on `socket` of `dir`, a connection
    /// of its own as every credential call is: the end the host gave.
    fn credential_end(
        dir: &Path,
        socket: Socket,
        method: crate::credential::Method,
    ) -> Result<crate::caller::End, p::Outcome> {
        use crate::caller::Connection;
        let mut conn = Connection::connect(dir, socket).expect("the host is up");
        conn.call(
            Port::Credential,
            method.word(),
            vec![("args".to_string(), credential_args(method).item())],
            None,
            None,
            &mut |_| None,
        )
    }

    #[test]
    fn the_cycle_and_console_sockets_answer_all_five_credential_calls() {
        // The answered half of the socket rule: the table holds the
        // credential port on the cycle's and the console's sockets, and
        // each of the five calls served there comes back answered
        // (tehas-app/tehas-factory#5179). The reading of each answer is
        // the laws' elsewhere: the rule holds to the end's arm.
        for socket in [Socket::Cycle, Socket::Console] {
            let desk = CredDesk::full();
            let closed = socket_answered_by(socket, Some(&desk), 5, |dir| {
                for method in FIVE {
                    let ended = credential_end(dir, socket, method);
                    assert!(
                        matches!(ended, Ok(crate::caller::End::Answer(_))),
                        "the {socket:?}'s {} call came back {ended:?}",
                        method.word()
                    );
                }
            });
            assert!(closed, "each {socket:?} connection closed with its end");
            assert_eq!(
                desk.seen.lock().unwrap().len(),
                5,
                "every call of the five reached the desk on the {socket:?}"
            );
        }
    }

    #[test]
    fn the_dispatch_and_mcp_sockets_refuse_the_credential_port_whole() {
        // The refused half of the rule: those sockets serve the port not
        // at all, and the refusal runs before the desk is asked, so the
        // stub's record stays empty (tehas-app/tehas-factory#5179).
        for socket in [Socket::Dispatch, Socket::Mcp] {
            let desk = CredDesk::plain();
            let closed = socket_answered_by(socket, Some(&desk), 5, |dir| {
                for method in FIVE {
                    let ended = credential_end(dir, socket, method);
                    assert_eq!(
                        ended,
                        Ok(crate::caller::End::Outcome(p::Outcome::Forbidden, None)),
                        "the {socket:?} refuses the credential port's every call",
                    );
                }
            });
            assert!(closed, "each {socket:?} connection closed with its end");
            assert!(
                desk.seen.lock().unwrap().is_empty(),
                "nothing of the refused calls reached the desk on the {socket:?}"
            );
        }
    }

    /// The peer of one gate-socket connection, held by hand so a law
    /// can set what its earlier calls served.
    fn gate_peer<'a>(
        site: &'a dyn p::Site,
        desk: &'a Desk,
        credential: Option<&'a dyn crate::credential::CredentialHost>,
    ) -> Peer<'a> {
        Peer {
            desk,
            socket: sockets::Serve::Caller(Socket::PluginGate),
            site,
            minter: None,
            credential,
            asked_credential: false,
            served_other: false,
            close_after: false,
            stamp: None,
            open: HashMap::new(),
            persons: BTreeSet::new(),
            sessions: BTreeSet::new(),
            in_call: None,
            next: 1,
            later: BTreeSet::new(),
            stream_broke: false,
            record: None,
        }
    }

    fn credential_frame(method: &str, args: Item) -> Body {
        Body::map(vec![
            ("port".to_string(), Item::Text("credential".to_string())),
            ("method".to_string(), Item::Text(method.to_string())),
            ("args".to_string(), args),
        ])
    }

    #[test]
    fn the_first_call_decides_what_the_connection_serves() {
        let site = FakeSite::new(&World::same_item());
        let desk = Desk::new(RENEW);
        let stub = CredDesk::plain();
        let mut peer = gate_peer(&site, &desk, Some(&stub));
        // A connection that asked the credential port serves nothing
        // else on it: every other port is Forbidden afterwards.
        peer.asked_credential = true;
        let realms = Body::map(vec![
            ("port".to_string(), Item::Text("site".to_string())),
            ("method".to_string(), Item::Text("realms".to_string())),
        ]);
        let (answer, _) = peer.lent(1, &realms);
        assert_eq!(
            answer.map(|(item, _)| item),
            Err(p::Outcome::Forbidden),
            "the credential call's connection answers no handle's port"
        );
        // And the other way round: one that served a handle's port
        // never asks the credential one.
        let mut peer = gate_peer(&site, &desk, Some(&stub));
        peer.served_other = true;
        let (answer, _) = peer.lent(
            2,
            &credential_frame(
                "is-group",
                Item::Map(vec![(
                    "name".to_string(),
                    Item::Text("tehas-bot".to_string()),
                )]),
            ),
        );
        assert_eq!(
            answer.map(|(item, _)| item),
            Err(p::Outcome::Forbidden),
            "no credential call ever opens on a connection that served another port"
        );
        assert!(
            stub.seen.lock().unwrap().is_empty(),
            "the refused calls asked nothing of the host"
        );
    }

    /// The world of the person laws: one person the calls may open a
    /// handle as, beside the plain world.
    fn person_world() -> World {
        World::same_item().person("law-person", "law-person")
    }

    /// One connection's peer on `socket`, and the number of a handle it
    /// opened as the person `law-person` on `port`: opened through the
    /// peer's own open, as every handle of a connection is.
    fn person_peer<'a>(
        site: &'a dyn p::Site,
        desk: &'a Desk,
        socket: Socket,
        port: Port,
    ) -> (Peer<'a>, u64) {
        person_peer_of(site, desk, socket, port, "test.serve")
    }

    /// [`person_peer`], its handle opened by the caller name `caller`.
    fn person_peer_of<'a>(
        site: &'a dyn p::Site,
        desk: &'a Desk,
        socket: Socket,
        port: Port,
        caller: &str,
    ) -> (Peer<'a>, u64) {
        let mut peer = Peer {
            desk,
            socket: sockets::Serve::Caller(socket),
            site,
            minter: None,
            credential: None,
            asked_credential: false,
            served_other: false,
            close_after: false,
            stamp: None,
            open: HashMap::new(),
            persons: BTreeSet::new(),
            sessions: BTreeSet::new(),
            in_call: None,
            next: 1,
            later: BTreeSet::new(),
            stream_broke: false,
            record: None,
        };
        let by = crate::typed::encode(&p::Actor::Person(p::PersonKey::new("law-person")))
            .expect("the actor crosses");
        let body = Body::map(vec![
            ("by".to_string(), by),
            ("caller".to_string(), Item::Text(caller.to_string())),
        ]);
        let number = match peer.open(port, &body, None) {
            Ok((Item::Int(n), _)) if n >= 0 => n as u64,
            other => panic!("the open answered {other:?}"),
        };
        (peer, number)
    }

    /// The person member a frame carries, as the caller's side writes it.
    fn person_member(secret: &str) -> Item {
        Item::Map(vec![
            ("id".to_string(), Item::Int(0)),
            ("secret".to_string(), Item::Text(secret.to_string())),
            ("until".to_string(), Item::Int(now_secs() + 3600)),
            ("who".to_string(), Item::Text("7".to_string())),
        ])
    }

    /// One call frame carrying `members` beside its port, method and
    /// handle.
    fn call_body(port: &str, method: &str, handle: u64, mut members: Vec<(String, Item)>) -> Body {
        let mut body = vec![
            ("port".to_string(), Item::Text(port.to_string())),
            ("method".to_string(), Item::Text(method.to_string())),
            ("handle".to_string(), Item::Int(handle as i64)),
        ];
        body.append(&mut members);
        Body::map(body)
    }

    /// A call the host's rule of a person's call refused whole is told as
    /// not served to a dev session, whose supervisor opens its handles by
    /// its own caller name, and to nobody else: any other caller of a
    /// person's call hears the component's own word, as does the session
    /// where the rule refused nothing.
    #[test]
    fn a_call_the_host_refused_a_person_is_not_served_to_a_session_alone() {
        let world = person_world();
        let site = FakeSite::new(&world);
        let desk = Desk::new(RENEW);
        let word = || Err(p::Outcome::Refused(p::Refusal::Invalid));
        let typed = || {
            let got: p::Got<()> = Err(p::Outcome::Refused(p::Refusal::Invalid));
            Ok((encode(&got).expect("encodes"), Vec::new()))
        };
        let not_served = Err(p::Outcome::Refused(p::Refusal::Unsupported));
        for (caller, session) in [(SESSION_CALLER, true), ("console", false)] {
            let (mut peer, handle) =
                person_peer_of(&site, &desk, Socket::Console, Port::Identity, caller);
            let frame = call_body("identity", "me", handle, Vec::new());
            // The rule refused nothing of this call.
            desk.open(1, None, None, None, Stamp::default(), None);
            assert_eq!(peer.said_to_a_session(&frame, word()), word(), "{caller}");
            assert_eq!(peer.said_to_a_session(&frame, typed()), typed());
            desk.refused_person();
            for failed in [word(), typed()] {
                let want = if session {
                    not_served.clone()
                } else {
                    failed.clone()
                };
                assert_eq!(peer.said_to_a_session(&frame, failed), want, "{caller}");
            }
            // An answer that is no failure stands.
            let fine = Ok((Item::Int(1), Vec::new()));
            assert_eq!(peer.said_to_a_session(&frame, fine.clone()), fine);
            peer.let_go(&frame);
            assert!(peer.sessions.is_empty(), "a handle that is gone stays");
        }
    }

    #[test]
    fn a_frame_carrying_both_credentials_is_refused_before_anything_runs() {
        let world = person_world();
        let site = FakeSite::new(&world);
        let desk = Desk::new(RENEW);
        let (mut peer, handle) = person_peer(&site, &desk, Socket::Console, Port::Identity);
        let before = site.meter().len();
        let mut members = vec![("person".to_string(), person_member("both-person"))];
        let token = Item::Map(vec![
            ("id".to_string(), Item::Int(0)),
            ("secret".to_string(), Item::Text("both-factory".to_string())),
            ("until".to_string(), Item::Int(now_secs() + 3600)),
        ]);
        members.push(("token".to_string(), token));
        let body = call_body("identity", "me", handle, members);
        let (answer, _) = peer.lent(1, &body);
        assert_eq!(
            answer.map(|(item, _)| item),
            Err(p::Outcome::Refused(p::Refusal::Invalid)),
            "a call carries one credential, never two"
        );
        assert_eq!(site.meter().len(), before, "the call was never made");
    }

    #[test]
    fn a_persons_credential_on_a_factory_handle_is_refused() {
        let world = World::same_item();
        let site = FakeSite::new(&world);
        let desk = Desk::new(RENEW);
        // A handle opened as the factory: the person's credential has no
        // handle of theirs to ride.
        let mut peer = gate_peer(&site, &desk, None);
        peer.socket = sockets::Serve::Caller(Socket::Console);
        let by = crate::typed::encode(&p::Actor::Ours(p::Scope::Full)).expect("the actor crosses");
        let body = Body::map(vec![
            ("by".to_string(), by),
            ("caller".to_string(), Item::Text("test.serve".to_string())),
        ]);
        let handle = match peer.open(Port::Tickets, &body, None) {
            Ok((Item::Int(n), _)) if n >= 0 => n as u64,
            other => panic!("the open answered {other:?}"),
        };
        let before = site.meter().len();
        let frame = call_body(
            "tickets",
            "what-is",
            handle,
            vec![("person".to_string(), person_member("borrowed-person"))],
        );
        let (answer, _) = peer.lent(1, &frame);
        assert_eq!(
            answer.map(|(item, _)| item),
            Err(p::Outcome::Refused(p::Refusal::Invalid)),
            "a person's credential belongs to a handle opened as that person alone"
        );
        assert_eq!(site.meter().len(), before, "the call was never made");
    }

    /// The very same frame off the console's socket: the method is on the
    /// list, every one of them in turn, and the socket is not the
    /// console's. The agent's socket has a law of its own below.
    #[test]
    fn a_persons_credential_off_the_console_socket_is_forbidden() {
        let world = person_world();
        let site = FakeSite::new(&world);
        let desk = Desk::new(RENEW);
        for socket in [
            Socket::Cycle,
            Socket::Dispatch,
            Socket::Mcp,
            Socket::PluginGate,
        ] {
            for (port, method) in crate::lend::PERSON_METHODS {
                let on = Port::parse(port).expect("a port of the list");
                let (mut peer, handle) = person_peer(&site, &desk, Socket::Console, on);
                peer.socket = sockets::Serve::Caller(socket);
                let before = site.meter().len();
                for method in [method, crate::lend::PERSON_OPEN] {
                    let person = ("person".to_string(), person_member("wrong-socket"));
                    let frame = call_body(port, method, handle, vec![person]);
                    let (answer, _) = peer.lent(1, &frame);
                    assert_eq!(
                        answer.map(|(item, _)| item),
                        Err(p::Outcome::Forbidden),
                        "{}: {port}.{method}",
                        socket.name()
                    );
                }
                assert_eq!(site.meter().len(), before, "the call was never made");
            }
        }
    }

    /// Every method word this file answers, on any port, read from its own
    /// match arms, so a method added later is in the law below unasked.
    fn world_words() -> BTreeSet<&'static str> {
        let source = include_str!("serve.rs");
        let (host, _) = source
            .split_once("\n#[cfg(test)]\nmod tests {")
            .expect("the tests stand last");
        let mut words: BTreeSet<&str> = host
            .lines()
            .filter_map(|l| l.trim_start().strip_prefix('"')?.split_once("\" =>"))
            .map(|(word, _)| word)
            .collect();
        for known in ["me", "ensure-mark", "comment-change", "run", "work-item"] {
            assert!(words.contains(known), "the arms no longer read: {known}");
        }
        assert!(words.len() > 100, "only {} words read", words.len());
        words.extend(["cycle", "is-group", "app", "", "Me"]);
        words
    }

    /// Every word of the world on every port: under a person's credential
    /// it is served exactly when the pair is on the list, or opens a
    /// port of it, and anything else is refused before the site is asked:
    /// the mint, the credentials, the site and the board among them.
    #[test]
    fn every_port_and_method_is_served_to_a_person_exactly_when_listed() {
        let world = person_world();
        let site = FakeSite::new(&world);
        let desk = Desk::new(RENEW);
        let words = world_words();
        let mut served = 0;
        for port in [
            Port::Site,
            Port::Tickets,
            Port::TicketWrites,
            Port::Blueprints,
            Port::BlueprintWrites,
            Port::CodeHost,
            Port::CodeHostWrites,
            Port::Identity,
            Port::Board,
            Port::Runs,
            Port::Mint,
            Port::Credential,
        ] {
            // The four a person has no handle of are asked on another's.
            let on = match port {
                Port::Site | Port::Board | Port::Mint | Port::Credential => Port::Identity,
                port => port,
            };
            for &method in &words {
                let (mut peer, handle) = person_peer(&site, &desk, Socket::Console, on);
                let before = site.meter().len();
                let person = ("person".to_string(), person_member("of-the-world"));
                let frame = call_body(port.name(), method, handle, vec![person]);
                let (answer, _) = peer.lent(1, &frame);
                let listed = crate::lend::PERSON_METHODS.contains(&(port.name(), method));
                let at = format!("{}.{method}: {answer:?}", port.name());
                if listed {
                    served += 1;
                    assert!(!matches!(answer, Err(p::Outcome::Forbidden)), "{at}");
                } else {
                    assert!(matches!(answer, Err(p::Outcome::Forbidden)), "{at}");
                    assert_eq!(site.meter().len(), before, "{at}: the site was asked");
                }
                assert!(desk.person().is_none(), "{at}: the token stayed");
            }
        }
        assert_eq!(served, crate::lend::PERSON_METHODS.len());
    }

    /// No read of the board is a person's: the open and the read of one item
    /// are forbidden, with their credential on the frame and without it, and
    /// the site is never asked, so it is the same where the component
    /// leaves the board to the host. The operator reads the board on the
    /// same socket.
    #[test]
    fn a_person_reads_no_board_and_the_operator_does() {
        let world = person_world().ticket(1, |t| t.title("one"));
        let site = FakeSite::new(&world);
        let desk = Desk::new(RENEW);
        let (mut peer, own) = person_peer(&site, &desk, Socket::Console, Port::Tickets);
        let open = |by: p::Actor, person: bool| {
            let mut members = vec![
                ("port".to_string(), Item::Text("board".to_string())),
                ("method".to_string(), Item::Text("open".to_string())),
                (
                    "by".to_string(),
                    crate::typed::encode(&by).expect("the actor crosses"),
                ),
                ("caller".to_string(), Item::Text("test.serve".to_string())),
            ];
            if person {
                members.push(("person".to_string(), person_member("no-board")));
            }
            Body::map(members)
        };
        let ask = p::BoardAsk::new(p::Depth::All);
        let args = crate::typed::encode(&(world.key(1), ask)).expect("the ask crosses");
        let read = |handle: u64, person: bool| {
            let mut members = vec![("args".to_string(), args.clone())];
            if person {
                members.push(("person".to_string(), person_member("no-board")));
            }
            call_body("board", "work-item", handle, members)
        };
        let person = p::Actor::Person(p::PersonKey::new("law-person"));
        let (asked, sent) = (site.meter().len(), world.sent());
        for frame in [
            open(person.clone(), true),
            open(person, false),
            read(own, true),
            read(own, false),
        ] {
            let (answer, _) = peer.lent(1, &frame);
            assert_eq!(answer.map(|(i, _)| i), Err(p::Outcome::Forbidden));
        }
        assert_eq!((site.meter().len(), world.sent()), (asked, sent));
        let handle = match peer.lent(2, &open(p::Actor::Operator, false)).0 {
            Ok((Item::Int(n), _)) => u64::try_from(n).expect("a handle's number"),
            other => panic!("the operator's open answered {other:?}"),
        };
        let (answer, _) = peer.lent(3, &read(handle, false));
        let (item, _) = answer.expect("the operator reads the item");
        assert!(failed(&item).is_none(), "{item:?}");
        assert!(world.sent() > sent, "the site was asked");
    }

    #[test]
    fn a_method_off_the_list_is_forbidden_before_anything_is_sent() {
        let world = person_world();
        let site = FakeSite::new(&world);
        let desk = Desk::new(RENEW);
        let (mut peer, handle) = person_peer(&site, &desk, Socket::Console, Port::Tickets);
        let before = site.meter().len();
        let frame = call_body(
            "tickets",
            "changes",
            handle,
            vec![("person".to_string(), person_member("off-list"))],
        );
        let (answer, _) = peer.lent(1, &frame);
        assert_eq!(
            answer.map(|(item, _)| item),
            Err(p::Outcome::Forbidden),
            "the list is served and nothing else"
        );
        assert_eq!(site.meter().len(), before, "the call was never made");
    }

    #[test]
    fn the_listed_methods_are_answered_under_a_persons_credential() {
        let world = person_world();
        let site = FakeSite::new(&world);
        let desk = Desk::new(RENEW);
        let before = site.meter().len();
        for (n, (port, method)) in crate::lend::PERSON_METHODS.iter().enumerate() {
            let parsed = Port::parse(port).expect("a port of the list");
            let (mut peer, handle) = person_peer(&site, &desk, Socket::Console, parsed);
            let frame = call_body(
                port,
                method,
                handle,
                vec![(
                    "person".to_string(),
                    person_member(&format!("law-person-{n}")),
                )],
            );
            let (answer, _) = peer.lent(n as u64 + 1, &frame);
            assert!(
                !matches!(answer, Err(p::Outcome::Forbidden)),
                "{port}.{method} is on the list: {answer:?}"
            );
            assert!(
                desk.person().is_none(),
                "{port}.{method}: the person's token went with the call's end"
            );
        }
        assert!(
            site.meter().len() > before,
            "the listed methods reached the site their call names"
        );
    }

    #[test]
    fn a_credential_frame_of_no_word_or_of_unreadable_arguments_is_refused_before_the_host() {
        let site = FakeSite::new(&World::same_item());
        let desk = Desk::new(RENEW);
        let stub = CredDesk::plain();
        let mut peer = gate_peer(&site, &desk, Some(&stub));
        let (answer, _) = peer.lent(1, &credential_frame("token", Item::Map(vec![])));
        assert_eq!(
            answer.map(|(item, _)| item),
            Err(p::Outcome::Refused(p::Refusal::Unsupported)),
            "the old words are gone: no method of that word stands"
        );
        let (answer, _) = peer.lent(2, &credential_frame("is-group", Item::Map(vec![])));
        assert_eq!(
            answer.map(|(item, _)| item),
            Err(p::Outcome::Refused(p::Refusal::Invalid)),
            "an argument of the method's own list that does not read refuses the call"
        );
        assert!(
            stub.seen.lock().unwrap().is_empty(),
            "both refusals ran before the host was asked"
        );
    }

    /// The peer of one agent-socket connection: the host's own socket,
    /// answered with no minter and no credential desk, as
    /// [`answer_agent`] gives every agent connection.
    fn agent_peer<'a>(site: &'a dyn p::Site, desk: &'a Desk) -> Peer<'a> {
        Peer {
            desk,
            socket: sockets::Serve::Agent,
            site,
            minter: None,
            credential: None,
            asked_credential: false,
            served_other: false,
            close_after: false,
            stamp: None,
            open: HashMap::new(),
            persons: BTreeSet::new(),
            sessions: BTreeSet::new(),
            in_call: None,
            next: 1,
            later: BTreeSet::new(),
            stream_broke: false,
            record: None,
        }
    }

    /// A site frame of `port` and `method`, with `members` beside them.
    fn agent_body(port: &str, method: &str, members: Vec<(String, Item)>) -> Body {
        let mut body = vec![
            ("port".to_string(), Item::Text(port.to_string())),
            ("method".to_string(), Item::Text(method.to_string())),
        ];
        let mut members = members;
        body.append(&mut members);
        Body::map(body)
    }

    /// The socket decides the port set, never the frame: the agent's
    /// socket serves the settled nine and no other port, and a call of
    /// an unserved one ends Forbidden before the site sees aught. What
    /// it serves it answers whole: an open of a tickets handle comes
    /// back as a handle.
    #[test]
    fn the_agents_socket_serves_the_settled_ports_and_no_other() {
        let site = FakeSite::new(&World::same_item());
        let desk = Desk::new(RENEW);
        let settled = [
            "site",
            "tickets",
            "ticket-writes",
            "blueprints",
            "blueprint-writes",
            "code-host",
            "code-host-writes",
            "identity",
            "board",
        ];
        for port in [
            "site",
            "tickets",
            "ticket-writes",
            "blueprints",
            "blueprint-writes",
            "code-host",
            "code-host-writes",
            "identity",
            "board",
            "mint",
            "credential",
        ] {
            let mut peer = agent_peer(&site, &desk);
            let before = site.meter().len();
            let word = ("scope".to_string(), Item::Text("agent".to_string()));
            let (answer, _) = peer.lent(1, &agent_body(port, "realms", vec![word]));
            if settled.contains(&port) {
                assert!(
                    !matches!(answer, Err(p::Outcome::Forbidden)),
                    "{port} is one of the agent's ports: {answer:?}"
                );
            } else {
                assert_eq!(
                    answer.map(|(item, _)| item),
                    Err(p::Outcome::Forbidden),
                    "the agent's socket serves no {port}"
                );
                assert_eq!(site.meter().len(), before, "the {port} call ran nothing");
            }
        }
        let mut peer = agent_peer(&site, &desk);
        let by = crate::typed::encode(&p::Actor::Ours(p::Scope::Agent)).expect("the actor crosses");
        let (answer, _) = peer.lent(
            2,
            &agent_body(
                "tickets",
                "open",
                vec![
                    ("scope".to_string(), Item::Text("agent".to_string())),
                    ("by".to_string(), by),
                    ("caller".to_string(), Item::Text("test.serve".to_string())),
                ],
            ),
        );
        assert!(
            matches!(answer, Ok((Item::Int(_), _))),
            "an open on a served port is answered: {answer:?}"
        );
    }

    /// The scope words the socket knows are exactly the settled ones:
    /// the agent's two stand, absence stands (the preflight of `realms`
    /// stamps nothing, and absence widens nothing), and every other
    /// word the host knows or does not know ends Forbidden before the
    /// site sees aught.
    #[test]
    fn the_scope_words_of_the_agents_socket_are_the_settled_ones() {
        let site = FakeSite::new(&World::same_item());
        let desk = Desk::new(RENEW);
        let mut peer = agent_peer(&site, &desk);
        let (answer, _) = peer.lent(1, &agent_body("site", "realms", Vec::new()));
        assert!(
            answer.is_ok(),
            "a frame of no scope word is answered: {answer:?}"
        );
        for word in sockets::AGENT_SCOPES {
            let mut peer = agent_peer(&site, &desk);
            let (answer, _) = peer.lent(
                1,
                &agent_body(
                    "site",
                    "realms",
                    vec![("scope".to_string(), Item::Text(word.to_string()))],
                ),
            );
            assert!(
                answer.is_ok(),
                "{word} is one of the agent's two words: {answer:?}"
            );
        }
        for word in [
            "full",
            "cycle",
            "cycle-merge",
            "session",
            "files",
            "zebra",
            "READ",
            "",
        ] {
            let mut peer = agent_peer(&site, &desk);
            let before = site.meter().len();
            let (answer, _) = peer.lent(
                1,
                &agent_body(
                    "site",
                    "realms",
                    vec![("scope".to_string(), Item::Text(word.to_string()))],
                ),
            );
            assert_eq!(
                answer.map(|(item, _)| item),
                Err(p::Outcome::Forbidden),
                "the host holds the scope: {word:?} is no agent's word"
            );
            assert_eq!(site.meter().len(), before, "the refused word ran nothing");
        }
    }

    /// A person's credential is refused on the agent's socket whole,
    /// before the frame's person member is read: the call is never made,
    /// the desk never holds the credential, and the refusal names none
    /// of its material.
    #[test]
    fn a_persons_credential_is_refused_on_the_agents_socket_before_anything_runs() {
        let world = person_world();
        let site = FakeSite::new(&world);
        let desk = Desk::new(RENEW);
        let mut peer = agent_peer(&site, &desk);
        let before = site.meter().len();
        let frame = agent_body(
            "identity",
            "me",
            vec![
                ("handle".to_string(), Item::Int(0)),
                ("person".to_string(), person_member("agent-borrowed")),
            ],
        );
        let (answer, _) = peer.lent(1, &frame);
        let shown = format!("{answer:?}");
        assert_eq!(
            answer.map(|(item, _)| item),
            Err(p::Outcome::Forbidden),
            "a person's credential is refused on the agent's socket whole"
        );
        assert_eq!(site.meter().len(), before, "the call was never made");
        assert!(
            desk.person().is_none(),
            "no credential of the frame was held"
        );
        assert!(
            !shown.contains("agent-borrowed"),
            "the refusal carries no credential material: {shown}"
        );
    }

    /// The agent's connection is given no mint and no credential answer
    /// by construction: both end as the plain Forbidden of an unserved
    /// port, not as the direct path's named refusal.
    #[test]
    fn the_agents_connection_holds_no_mint_and_no_credential_answer() {
        let site = FakeSite::new(&World::same_item());
        let desk = Desk::new(RENEW);
        let mut peer = agent_peer(&site, &desk);
        let (answer, _) = peer.lent(1, &agent_body("mint", "cycle", Vec::new()));
        assert_eq!(
            answer.map(|(item, _)| item),
            Err(p::Outcome::Forbidden),
            "no mint stands on the agent's socket"
        );
        let mut peer = agent_peer(&site, &desk);
        let (answer, _) = peer.lent(
            2,
            &credential_frame(
                "is-group",
                Item::Map(vec![(
                    "name".to_string(),
                    Item::Text("tehas-bot".to_string()),
                )]),
            ),
        );
        assert_eq!(
            answer.map(|(item, _)| item),
            Err(p::Outcome::Forbidden),
            "no credential call stands on the agent's socket"
        );
    }
    fn agent_open_forbidden(word: Option<&str>, by: &p::Actor, port: &str) {
        let by_item = crate::typed::encode(by).expect("the actor crosses");
        let mut members = vec![("by".to_string(), by_item)];
        if let Some(w) = word {
            members.push(("scope".to_string(), Item::Text(w.to_string())));
        }
        let desk = Desk::new(RENEW);
        let site = FakeSite::new(&World::same_item());
        let before = site.meter().len();
        let mut peer = agent_peer(&site, &desk);
        let (answer, _) = peer.lent(1, &agent_body(port, "open", members.clone()));
        assert_eq!(answer.map(|(i, _)| i), Err(p::Outcome::Forbidden));
        assert_eq!(site.meter().len(), before, "the refused open ran nothing");
        // A site that answers every open in another way shows that the
        // refusal is the host's own and no word of the site.
        let site = operator::Unreached {
            why: "the site is asked".to_string(),
        };
        let mut peer = agent_peer(&site, &desk);
        let (answer, _) = peer.lent(1, &agent_body(port, "open", members));
        assert_eq!(answer.map(|(i, _)| i), Err(p::Outcome::Forbidden));
    }

    fn ours(scope: p::Scope) -> p::Actor {
        p::Actor::Ours(scope)
    }

    fn person_actor() -> p::Actor {
        p::Actor::Person(p::PersonKey::new("law-person"))
    }

    #[test]
    fn the_full_actor_opens_nothing_on_the_agents_socket() {
        agent_open_forbidden(Some("agent"), &ours(p::Scope::Full), "ticket-writes");
    }

    #[test]
    fn the_cycle_actor_opens_nothing_on_the_agents_socket() {
        agent_open_forbidden(Some("agent"), &ours(p::Scope::Cycle), "ticket-writes");
    }

    #[test]
    fn the_cycle_merge_actor_opens_nothing_on_the_agents_socket() {
        agent_open_forbidden(Some("agent"), &ours(p::Scope::CycleMerge), "ticket-writes");
    }

    #[test]
    fn the_session_actor_opens_nothing_on_the_agents_socket() {
        agent_open_forbidden(Some("agent"), &ours(p::Scope::Session), "ticket-writes");
    }

    #[test]
    fn the_files_actor_opens_nothing_on_the_agents_socket() {
        agent_open_forbidden(Some("agent"), &ours(p::Scope::Files), "ticket-writes");
    }

    #[test]
    fn the_person_actor_opens_nothing_on_the_agents_socket() {
        agent_open_forbidden(Some("agent"), &person_actor(), "ticket-writes");
    }

    #[test]
    fn the_agents_word_and_actor_must_agree() {
        agent_open_forbidden(Some("read"), &ours(p::Scope::Agent), "tickets");
        agent_open_forbidden(Some("agent"), &ours(p::Scope::Read), "tickets");
    }

    #[test]
    fn the_read_actor_opens_no_ticket_writes() {
        agent_open_forbidden(Some("read"), &ours(p::Scope::Read), "ticket-writes");
    }

    #[test]
    fn the_read_actor_opens_no_blueprint_writes() {
        agent_open_forbidden(Some("read"), &ours(p::Scope::Read), "blueprint-writes");
    }

    #[test]
    fn the_read_actor_opens_no_code_host_writes() {
        agent_open_forbidden(Some("read"), &ours(p::Scope::Read), "code-host-writes");
    }

    /// A frame of no scope word is refused outside the realms preflight.
    #[test]
    fn the_agents_socket_admits_no_word_but_the_realms_preflight() {
        agent_open_forbidden(None, &ours(p::Scope::Agent), "ticket-writes");
    }

    /// A scratch directory of the law's own, for the host's file.
    fn live_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tehas-live-calls-{tag}-{}", now_secs()));
        std::fs::create_dir_all(&dir).expect("a scratch dir");
        dir
    }

    /// The record of served calls: an answered call leaves its line and
    /// a refused call leaves a line whose outcome is not the good word;
    /// the requests column is what the site's meter counted over the
    /// call, the caller is the socket's plain word, and the file stands
    /// at mode 0600.
    #[test]
    fn an_answered_call_leaves_its_line_and_a_refused_call_a_not_good_one() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = live_dir("lines");
        let path = dir.join("live-calls.tsv");
        let site = FakeSite::new(&World::same_item());
        let (host, theirs) = UnixStream::pair().expect("a pair");
        let desk = Desk::new(RENEW);
        desk.attach(host);
        let mut peer = Peer {
            desk: &desk,
            socket: sockets::Serve::Caller(Socket::Dispatch),
            site: &site,
            minter: None,
            stamp: None,
            open: HashMap::new(),
            persons: BTreeSet::new(),
            sessions: BTreeSet::new(),
            in_call: None,
            next: 1,
            later: Default::default(),
            stream_broke: false,
            credential: None,
            asked_credential: false,
            served_other: false,
            close_after: false,
            record: Some(record::Live {
                path: path.clone(),
                held: None,
            }),
        };
        let by = p::Actor::Ours(p::Scope::Full);
        let handle = site
            .identity(&by, p::Caller::new("test.serve"))
            .expect("a handle");
        peer.open.insert(0, opened(&by, Open::Identity(handle)));
        let mut caller = Caller {
            stream: theirs,
            out: Direction::new(),
            in_bound: Direction::new(),
            calls: Calls::new(),
            next: 0,
        };
        std::thread::scope(|s| {
            s.spawn(|| peer.serve());
            caller.put(Kind::Call, 1, call_body("identity", "me", 0, vec![]));
            assert_eq!(caller.take().kind, Kind::End, "the good answer ended");
            caller.put(
                Kind::Call,
                2,
                call_body("site", "no-such-method", 0, vec![]),
            );
            assert_eq!(caller.take().kind, Kind::End, "the refusal ended");
            drop(caller);
        });
        let whole = std::fs::read_to_string(&path).expect("the record");
        let lines: Vec<Vec<&str>> = whole
            .lines()
            .map(|line| line.split('\t').collect())
            .collect();
        let mode = std::fs::metadata(&path)
            .expect("the file")
            .permissions()
            .mode();
        std::fs::remove_dir_all(&dir).expect("the scratch goes");
        assert_eq!(lines.len(), 2, "one line per answered call");
        assert_eq!(
            &lines[0][1..],
            ["identity", "me", "dispatch", "ok", "1"],
            "the answered call, the socket's plain word, and the one request the meter counted"
        );
        assert_eq!(
            &lines[1][1..5],
            ["site", "no-such-method", "dispatch", "refused"],
            "the refused call names its own outcome, not a bare failure"
        );
        assert_eq!(mode & 0o777, 0o600, "the record is the host's file alone");
    }

    /// The word of the line is the method's own outcome: its answer crosses
    /// whole, an error too, and only a good one may date a row of the ledger.
    #[test]
    fn the_record_names_the_outcome_of_a_method_that_failed() {
        use crate::caller::Connection;
        use p::fake::{BlueprintsOp, CodeHostOp, Fault, Faulty, Op, TicketsOp};
        let by = p::Actor::Ours(p::Scope::Full);
        let number = |n| std::num::NonZeroU64::new(n).expect("no zero");
        let world = World::same_item().ticket(7, |t| t.text("Fix it."));
        let site = Faulty::new(FakeSite::new(&world))
            .on(Op::Tickets(TicketsOp::Count), Fault::Forbidden)
            .on(Op::CodeHost(CodeHostOp::Download), Fault::SignedOut)
            .on(Op::Blueprints(BlueprintsOp::Several), Fault::Unreachable);
        let dir = live_dir("outcomes");
        let path = dir.join("live-calls.tsv");
        let (host, theirs) = UnixStream::pair().expect("a pair");
        let c = p::Caller::new("test.serve");
        let desk = Desk::new(RENEW);
        desk.attach(host);
        let handles = [
            (0, Open::Tickets(site.tickets(&by, c).expect("a handle"))),
            (1, Open::CodeHost(site.code_host(&by, c).expect("a handle"))),
            (
                2,
                Open::Blueprints(site.blueprints(&by, c).expect("a handle")),
            ),
            (
                3,
                Open::TicketWrites(site.ticket_writes(&by, c).expect("a handle")),
            ),
            (
                4,
                Open::CodeHostWrites(site.code_host_writes(&by, c).expect("a handle")),
            ),
        ];
        let open = HashMap::from(handles.map(|(n, on)| (n, opened(&by, on))));
        let mut peer = Peer {
            desk: &desk,
            socket: sockets::Serve::Caller(Socket::Dispatch),
            site: &site,
            minter: None,
            stamp: None,
            open,
            persons: BTreeSet::new(),
            sessions: BTreeSet::new(),
            in_call: None,
            next: 5,
            later: Default::default(),
            stream_broke: false,
            credential: None,
            asked_credential: false,
            served_other: false,
            close_after: false,
            record: Some(record::Live {
                path: path.clone(),
                held: None,
            }),
        };
        let nos = |list: &[u64]| -> Vec<_> { list.iter().map(|n| number(*n)).collect() };
        let file = (
            p::TagName::new("v1").expect("a tag"),
            p::FileName::new("a.txt").expect("a name"),
            9_u64,
        );
        let blueprints = [p::BlueprintNo::new(7), p::BlueprintNo::new(8)];
        let branch = p::Branch::new("bump").expect("a branch");
        let step = |close| p::Step {
            note: None,
            markers: vec![],
            unmark: vec![],
            mark: vec![],
            close,
        };
        let [there, gone] = [7, 99].map(|n| p::TicketKey::Number(number(n)));
        let (idle, close) = (step(None), step(Some(p::CloseReason::Done)));
        // Its base is a commit the site does not have.
        let proposal = p::Proposal {
            base: p::CommitId::new("0".repeat(40)).expect("a commit"),
            branch: branch.clone(),
            files: vec![],
            message: "Bump".into(),
            change: p::NewChange {
                head: branch,
                base: p::Branch::new("main").expect("a branch"),
                title: "Bump".into(),
                body: p::Body::Text("A proposal.".into()),
                draft: false,
                closes: vec![],
            },
            takeover: p::Takeover::Never,
        };
        let asked = [
            ("tickets", "what-is", 0, encode(&(number(7),))),
            ("tickets", "what-is", 0, encode(&(number(99),))),
            ("tickets", "what-are", 0, encode(&(nos(&[7, 99]),))),
            ("tickets", "what-are", 0, encode(&(nos(&[98, 99]),))),
            ("tickets", "count", 0, encode(&(p::Filter::default(),))),
            ("code-host", "download", 1, encode(&file)),
            (
                "blueprints",
                "several",
                2,
                encode(&(blueprints, p::Depth::Cut { notes: 0 })),
            ),
            ("ticket-writes", "apply", 3, encode(&(there, idle))),
            ("ticket-writes", "apply", 3, encode(&(gone, close))),
            ("code-host-writes", "propose", 4, encode(&(proposal,))),
        ];
        let mut ends = Vec::new();
        std::thread::scope(|s| {
            s.spawn(|| peer.serve());
            let mut caller = Connection::over(theirs, now_secs);
            for (port, method, handle, args) in asked {
                let entries = vec![
                    ("handle".to_string(), Item::Int(handle)),
                    ("args".to_string(), args.expect("the arguments cross")),
                ];
                let port = Port::parse(port).expect("a port");
                ends.push(caller.call(port, method, entries, None, None, &mut |_| None));
            }
            drop(caller);
        });
        let whole = std::fs::read_to_string(&path).expect("the record");
        std::fs::remove_dir_all(&dir).expect("the scratch goes");
        // The wire is as it was: each failure crosses inside a good end.
        for end in ends {
            assert!(matches!(end, Ok(crate::caller::End::Answer(_))), "{end:?}");
        }
        let said: Vec<(&str, &str)> = whole
            .lines()
            .map(|line| line.split('\t').collect::<Vec<_>>())
            .map(|words| (words[2], words[4]))
            .collect();
        assert_eq!(
            said,
            [
                ("what-is", "ok"),
                ("what-is", "not-found"),
                ("what-are", "ok"),
                ("what-are", "not-found"),
                ("count", "forbidden"),
                ("download", "signed-out"),
                ("several", "unavailable"),
                ("apply", "ok"),
                ("apply", "not-found"),
                ("propose", "refused"),
            ]
        );
    }

    /// The record turns over once, and no word leaves it off: past five
    /// megabytes the file becomes `.1` of its name, replacing the older
    /// turn, and a new line begins the new file; with no word in the
    /// environment there is no record to open.
    #[test]
    fn the_record_turns_over_once_and_the_word_off_leaves_it_off() {
        assert!(record::Live::opened().is_none(), "no word, no record");
        let dir = live_dir("turn");
        let path = dir.join("live-calls.tsv");
        let turned = dir.join("live-calls.tsv.1");
        std::fs::write(&path, "x".repeat(5 * 1024 * 1024 + 1)).expect("a full record");
        std::fs::write(&turned, "old").expect("an older turn");
        record::Live { path, held: None }.line(0, ["tickets", "list", "dispatch", "ok"], 1);
        let fresh = std::fs::read_to_string(dir.join("live-calls.tsv")).expect("the new file");
        let turn = std::fs::read_to_string(&turned).expect("the turn");
        std::fs::remove_dir_all(&dir).expect("the scratch goes");
        assert_eq!(
            fresh.lines().count(),
            1,
            "the new file holds the new line alone"
        );
        assert_eq!(
            turn.len(),
            5 * 1024 * 1024 + 1,
            "the full file turned onto the older one"
        );
    }
}
