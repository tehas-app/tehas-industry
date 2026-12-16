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
use crate::lend::{handle_of, links_of, Desk, RENEW};
use crate::operator;
use crate::site::{meter_rows, realm_name};
use crate::sockets::{self, Port, Socket};
use crate::typed::{decode, encode};
use crate::words::{dns_name, unservable, Cause, Fault, Keys, Stamp};

/// The host's wall clock, seconds since the epoch: the component keeps no
/// clock of its own, so the call's deadline is read here and in the shim.
fn now_secs() -> i64 {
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

/// The most permissions a call's bound names.
const BOUND_ENTRIES: usize = 16;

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
/// call's request id, 16 bytes; the calling socket's permission bound, a
/// map of at most 16 permissions, each `[a-z_]{1,40}`, to `read` or
/// `write`; and the addresses core resolved, a map of at most 8 lower
/// case names to at most 16 addresses each. An entry that does not read
/// is `Refused(Invalid)`. The socket decides, never the frame text: a
/// write level on a socket that serves no writes is `Forbidden`.
fn stamp_of(body: &Body, socket: Socket) -> Result<Stamp, p::Outcome> {
    let invalid = || p::Outcome::Refused(p::Refusal::Invalid);
    let request = match body.get("request") {
        None => None,
        Some(item) => Some(
            item.bytes()
                .and_then(|b| <[u8; 16]>::try_from(b).ok())
                .ok_or_else(invalid)?,
        ),
    };
    let bound = match body.get("permissions") {
        None => None,
        Some(item) => Some(bound_of(&item).ok_or_else(invalid)?),
    };
    let resolved = match body.get("resolved") {
        None => Vec::new(),
        Some(item) => resolved_of(&item).ok_or_else(invalid)?,
    };
    let writes = sockets::serves(socket, Port::TicketWrites);
    if !writes && bound.iter().flatten().any(|(_, level)| level != "read") {
        return Err(p::Outcome::Forbidden);
    }
    Ok(Stamp {
        request,
        bound,
        resolved,
    })
}

/// The pairs of a bound's map, or None where it does not read.
fn bound_of(item: &Item) -> Option<Vec<(String, String)>> {
    let Item::Map(entries) = item else {
        return None;
    };
    if entries.is_empty() || entries.len() > BOUND_ENTRIES {
        return None;
    }
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (name, level) in entries {
        let named = (1..=40).contains(&name.len())
            && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
        let level = level.text().filter(|l| matches!(*l, "read" | "write"))?;
        if !named || pairs.iter().any(|(n, _)| n == name) {
            return None;
        }
        pairs.push((name.clone(), level.to_string()));
    }
    Some(pairs)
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
        }
    }
}

/// A call's answer: the end's item, and the bytes of a stream sent before
/// it as `chunk` frames.
type Answer = Result<(Item, Vec<u8>), p::Outcome>;

/// The arguments of a call as the method's own types.
fn arg<T: DeserializeOwned>(args: &Item) -> Result<T, p::Outcome> {
    decode(args).map_err(|_| p::Outcome::Refused(p::Refusal::Invalid))
}

/// A method's own return, whole, as the end's item.
fn out<R: Serialize>(answer: &R) -> Answer {
    encode(answer)
        .map(|item| (item, Vec::new()))
        .map_err(|_| p::Outcome::Unread(p::Unread::Malformed))
}

/// A stream's method: the bytes it wrote, and its own answer.
fn streamed(run: impl FnOnce(&mut Vec<u8>) -> p::Did) -> Answer {
    let mut bytes = Vec::new();
    let did = run(&mut bytes);
    let (item, _) = out(&did)?;
    Ok((item, bytes))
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
        "recently-closed" => {
            let (first,) = arg(a)?;
            out(&h.recently_closed(first))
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
        "marks" => {
            let (bound,) = arg(a)?;
            out(&h.marks(bound))
        }
        "targets" => {
            let (bound,) = arg(a)?;
            out(&h.targets(bound))
        }
        "members" => {
            let (target, bound): (p::TargetId, p::Bound) = arg(a)?;
            out(&h.members(&target, bound))
        }
        "changed" => {
            let (since,): (Option<p::ChangeToken>,) = arg(a)?;
            out(&p::Tickets::changed(h, since.as_ref()))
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
        "reopen" => {
            let (key,): (p::TicketKey,) = arg(a)?;
            out(&h.reopen(&key))
        }
        "set-kind" => {
            let (key, kind): (p::TicketKey, Option<p::Kind>) = arg(a)?;
            out(&h.set_kind(&key, kind.as_ref()))
        }
        "set-priority" => {
            let (key, priority): (p::TicketKey, p::Priority) = arg(a)?;
            out(&h.set_priority(&key, priority))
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
        "remove-part" => {
            let (parent, child): (p::TicketKey, p::TicketKey) = arg(a)?;
            out(&h.remove_part(&parent, &child))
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

fn blueprints(h: &mut dyn p::Blueprints, method: &str, a: &Item) -> Answer {
    match method {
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
        "comment-edits" => {
            let (id, bound): (p::CommentId, p::Bound) = arg(a)?;
            out(&h.comment_edits(&id, bound))
        }
        "body-edits-of" => {
            let (nos, bound): (Vec<p::BlueprintNo>, p::Bound) = arg(a)?;
            out(&h.body_edits_of(&nos, bound))
        }
        "body-edits-together" => {
            let (nos, bound): (Vec<p::BlueprintNo>, p::Bound) = arg(a)?;
            out(&h.body_edits_together(&nos, bound))
        }
        "comment-edits-of" => {
            let (ids, bound): (Vec<p::CommentId>, p::Bound) = arg(a)?;
            out(&h.comment_edits_of(&ids, bound))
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
            streamed(|into| h.fetch(&id, limit, into))
        }
        "changed" => {
            let (since,): (Option<p::ChangeToken>,) = arg(a)?;
            out(&p::Blueprints::changed(h, since.as_ref()))
        }
        "delta" => {
            let (from, bound): (Option<p::Cursor>, p::Bound) = arg(a)?;
            out(&p::Blueprints::delta(h, from.as_ref(), bound))
        }
        _ => cites(h, method, a),
    }
}

fn blueprint_writes(h: &mut dyn p::BlueprintWrites, method: &str, a: &Item) -> Answer {
    match method {
        "open" => {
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
        "close" => {
            let (no, done): (p::BlueprintNo, bool) = arg(a)?;
            out(&h.close(no, done))
        }
        _ => blueprints(h, method, a),
    }
}

fn code_host(h: &mut dyn p::CodeHost, method: &str, a: &Item) -> Answer {
    match method {
        "facts" => out(&h.facts()),
        "branch" => {
            let (name,): (p::Branch,) = arg(a)?;
            out(&h.branch(&name))
        }
        "compare" => {
            let (base, head): (p::CommitId, p::CommitId) = arg(a)?;
            out(&h.compare(&base, &head))
        }
        "file" => {
            let (path, at, limit): (p::RepoPath, p::Rev, u64) = arg(a)?;
            streamed(|into| {
                let bytes = h.file(&path, &at, limit)?;
                into.extend_from_slice(&bytes);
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
            streamed(|into| h.download(&tag, &file, limit, into))
        }
        "archive" => {
            let (at, limit): (p::CommitId, u64) = arg(a)?;
            streamed(|into| h.archive(&at, limit, into))
        }
        "changed" => {
            let (since,): (Option<p::ChangeToken>,) = arg(a)?;
            out(&p::CodeHost::changed(h, since.as_ref()))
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
        _ => cites(h, method, a),
    }
}

fn code_host_writes(
    h: &mut dyn p::CodeHostWrites,
    method: &str,
    a: &Item,
    blobs: Option<&Item>,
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
        "set-status" => {
            let (at, status): (p::CommitId, p::Status) = arg(a)?;
            out(&h.set_status(&at, &status))
        }
        "new-release" => {
            let (new,): (p::NewRelease,) = arg(a)?;
            out(&h.new_release(&new))
        }
        "upload" => {
            let (release, name, file): (p::ReleaseId, p::FileName, p::Sum) = arg(a)?;
            out(&h.upload(&release, &name, &file, &Held::of(blobs)))
        }
        "publish-release" => {
            let (release,): (p::ReleaseId,) = arg(a)?;
            out(&h.publish_release(&release))
        }
        _ => code_host(h, method, a),
    }
}

fn identity(h: &mut dyn p::Identity, method: &str, a: &Item) -> Answer {
    match method {
        "me" => out(&h.me()),
        "standing" => {
            let (who,): (p::AccountId,) = arg(a)?;
            out(&h.standing(&who))
        }
        "account" => {
            let (who,): (p::AccountId,) = arg(a)?;
            out(&h.account(&who))
        }
        "account-by-login" => {
            let (login,): (p::Login,) = arg(a)?;
            out(&h.account_by_login(&login))
        }
        "is-organisation" => {
            let (name,): (p::Login,) = arg(a)?;
            out(&h.is_organisation(&name))
        }
        "assignable" => {
            let (who,): (p::AccountId,) = arg(a)?;
            out(&h.assignable(&who))
        }
        "sign-in-link" => {
            let (state,): (p::SignInState,) = arg(a)?;
            out(&h.sign_in_link(&state))
        }
        "public" => out(&h.public()),
        // `token`, `token_over` and `signed_in` carry a secret, which never
        // crosses the socket (10.2): they are no method of the wire.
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

/// One connection's state: its desk, which holds the frames each way and
/// the token of the call in flight, and the handles it opened.
struct Peer<'a> {
    desk: &'a Desk,
    socket: Socket,
    site: &'a dyn p::Site,
    /// The host's minter for the mint port: some where the host has an
    /// upstream to mint through, none on the direct path, where the port
    /// answers the refusal the wire gives with no upstream (#4421 G2a).
    minter: Option<&'a dyn crate::mint::Minter>,
    /// The stamp of the call in flight, kept beside the peer so the mint
    /// branch can name the request and the resolved addresses on the
    /// call's upstream request.
    stamp: Option<Stamp>,
    open: HashMap<u64, Open>,
    next: u64,
    /// The handles dropped while a stream waited for its credit, each
    /// held on this connection and named once: they are freed once that
    /// call has ended, never before, and they are never more than `open`.
    later: BTreeSet<u64>,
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
        self.desk.open(call, lent, links, bot, stamp);
        let answer = self.answer(body);
        let cause = self.desk.close();
        (answer, cause)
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
        self.open
            .get(&handle)
            .is_some_and(|o| o.port() == port)
            .then_some(handle)
    }

    /// A drop (#4447): the handle it names, if held, is removed, which
    /// frees its place and releases what stands behind it (the shim's
    /// resource in the adapter host). It answers nothing either way,
    /// needs no pin and spends nothing, and `next` moves on as ever, so
    /// no number is given twice.
    fn let_go(&mut self, body: &Body) {
        if let Some(handle) = self.held(body) {
            self.open.remove(&handle);
        }
    }

    /// The drops held through a call's stream, applied once it has ended.
    fn settle(&mut self) {
        for handle in std::mem::take(&mut self.later) {
            self.open.remove(&handle);
        }
    }

    /// One call: its answer, from the site or the handle it names.
    fn answer(&mut self, body: &Body) -> Answer {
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
        let port = body
            .text("port")
            .and_then(Port::parse)
            .ok_or(p::Outcome::Refused(p::Refusal::Unsupported))?;
        if !sockets::serves(self.socket, port) {
            return Err(p::Outcome::Forbidden);
        }
        let method = body.text("method").unwrap_or_default().to_string();
        let args = body.get("args").unwrap_or(Item::Null);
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
        let Some(open) = self.open.get_mut(&handle) else {
            return Err(p::Outcome::Refused(p::Refusal::Invalid));
        };
        if open.port() != port {
            // A handle answers on its own port alone.
            return Err(p::Outcome::Forbidden);
        }
        let blobs = body.get("blobs");
        match open {
            Open::Tickets(h) => tickets(h.as_mut(), &method, &args),
            Open::TicketWrites(h) => ticket_writes(h.as_mut(), &method, &args),
            Open::Blueprints(h) => blueprints(h.as_mut(), &method, &args),
            Open::BlueprintWrites(h) => blueprint_writes(h.as_mut(), &method, &args),
            Open::CodeHost(h) => code_host(h.as_mut(), &method, &args),
            Open::CodeHostWrites(h) => code_host_writes(h.as_mut(), &method, &args, blobs.as_ref()),
            Open::Identity(h) => identity(h.as_mut(), &method, &args),
            Open::Board(h) => board(h.as_mut(), &method, &args),
        }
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
            return Err(crate::mint::outcome(Fault::Unavailable(p::Sent::No)));
        };
        let (read_only,): (bool,) = arg(args)?;
        let stamp = self
            .stamp
            .as_ref()
            .ok_or(p::Outcome::Refused(p::Refusal::Invalid))?;
        match minter.cycle(read_only, stamp, at.map(|a| a.secs())) {
            Ok(token) => Ok((crate::mint::item(&token), Vec::new())),
            Err(fault) => {
                if let Fault::Upstream(_, cause) = &fault {
                    // The named cause rides the unavailable end, as it
                    // does for any request of the call that failed on
                    // the upstream path (10.7).
                    let mut keys = self.desk.clone();
                    keys.failed(*cause);
                }
                Err(crate::mint::outcome(fault))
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
            Port::Site | Port::Mint => return Err(p::Outcome::Refused(p::Refusal::Unsupported)),
        };
        let handle = self.next;
        self.next += 1;
        self.open.insert(handle, open);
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
    mint: Option<&dyn crate::mint::Minter>,
) {
    desk.attach(stream);
    let mut peer = Peer {
        desk,
        socket,
        site,
        minter: mint,
        stamp: None,
        open: HashMap::new(),
        next: 0,
        later: BTreeSet::new(),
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
            let (answer, cause) = self.lent(call, &frame.body);
            if self.desk.broken() {
                // A renewal left the connection out of step: closed,
                // unanswered.
                return;
            }
            let sent = match answer {
                Ok((item, bytes)) => self.stream(call, &bytes).and_then(|()| {
                    self.send(Kind::End, call, Body::map(vec![("ok".to_string(), item)]))
                }),
                Err(outcome) => {
                    // The upstream path's cause, in the host's own words,
                    // rides an unavailable end alone (10.7). A timeout
                    // ends unavailable too: it carries the call's last
                    // upstream cause, if any, and none where no request
                    // of the call failed on the upstream path.
                    let cause = cause
                        .filter(|_| matches!(outcome, p::Outcome::Unavailable { .. }))
                        .map(|c| c.to_string());
                    self.send(Kind::End, call, end_of(&outcome, cause.as_deref()))
                }
            };
            if sent.is_none() {
                return;
            }
            self.settle();
        }
    }
}

/// Whether `frame` is a call that lets a handle go.
fn is_drop(frame: &Frame) -> bool {
    frame.kind == Kind::Call && frame.body.text("method") == Some(DROP)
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
        Served::start_with(dir, move |_: &Desk| site.clone())
    }

    /// As [`Served::start`], each connection answered from the site
    /// `make` gives for its desk, as the adapter host makes one instance
    /// for each connection: a site so made reads the links of each call
    /// from that desk (`Desk::links`).
    pub fn start_with(
        dir: &Path,
        make: impl Fn(&Desk) -> Arc<dyn p::Site> + Send + Sync + 'static,
    ) -> io::Result<Served> {
        let make: Arc<Make> = Arc::new(make);
        for (socket, listener) in sockets::bind(dir)?.into_bound() {
            let make = make.clone();
            let live = Arc::new(AtomicUsize::new(0));
            std::thread::spawn(move || accept(&listener, socket, &make, live));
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
        Served::start(&dir, site)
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
        for name in sockets::NAMES {
            let _ = std::fs::remove_file(self.dir.join(name));
        }
        let _ = std::fs::remove_dir(&self.dir);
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
    fn meter(&self) -> Vec<p::MeterRow> {
        self.site.meter()
    }
    fn mark_name(&self, mark: &p::Mark) -> String {
        self.site.mark_name(mark)
    }
    fn marker_text(&self, marker: &p::Marker) -> String {
        self.site.marker_text(marker)
    }
    fn until(&self, until: p::At) -> Arc<dyn p::Site> {
        self.site.until(until)
    }
}

/// What makes the site of one connection from its desk.
type Make = dyn Fn(&Desk) -> Arc<dyn p::Site> + Send + Sync;

fn accept(listener: &UnixListener, socket: Socket, make: &Arc<Make>, live: Arc<AtomicUsize>) {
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
                let live = live.clone();
                std::thread::spawn(move || {
                    let desk = Desk::new(RENEW);
                    let site = make(&desk);
                    answer(stream, socket, site.as_ref(), &desk);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{Calls, Connection as Direction, MAX_UNACKED};
    use std::io::Write as _;
    use tehas_ports::fake::{FakeSite, World};
    use tehas_ports::Site as _;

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

        fn chunk(&mut self) {
            let mut head = [0u8; 4];
            self.stream.read_exact(&mut head).expect("a frame");
            let mut buffer = vec![0u8; 4 + u32::from_be_bytes(head) as usize];
            buffer[..4].copy_from_slice(&head);
            self.stream.read_exact(&mut buffer[4..]).expect("whole");
            let frame = frame::decode(&buffer).expect("one frame");
            self.in_bound
                .take(&frame, &mut self.calls)
                .expect("in profile");
            assert_eq!(frame.kind, Kind::Chunk);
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
            socket: Socket::Dispatch,
            site,
            minter: None,
            stamp: None,
            open: HashMap::new(),
            next: 1,
            later: Default::default(),
        };
        let by = p::Actor::Ours(p::Scope::Full);
        let handle = site
            .code_host(&by, p::Caller::new("test.serve"))
            .expect("a handle");
        peer.open.insert(0, Open::CodeHost(handle));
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
}
