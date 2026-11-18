//! What Obeya's routes read out of a factory's tickets and releases
//! (tehas-obeya's spec `2026-11-18-obeya.md`, "What Obeya asks industry"),
//! worked out with no network, clock or store (AGENTS.md rule 4): a
//! ticket's row in the list, its state's kind, the millwright's open ask and
//! its actions on the ticket, the releases board and its words, and the
//! checks of a filing.
//!
//! The release rules themselves are `queue::release`'s; this only reads the
//! workshop's copies into them and their answers back out.

use std::collections::{BTreeMap, BTreeSet};

use queue::milestone::{self as ms, Version};
use queue::release::{self, Board, CAP, Facts, Slot, Slots, Stage};
use queue::ticket::Ticket;
use queue::{Order, Pin, State, View};
use serde::Serialize;
use serde_json::{Value, json};

use crate::github;
use crate::milestones;
use crate::ticket_chat;

/// The kind of a ticket's state, the variant of `queue::ticket::Ticket` in
/// snake case, so Obeya need not read the sentence that says it.
pub fn kind(t: &Ticket) -> &'static str {
    match t {
        Ticket::Queued => "queued",
        Ticket::Running => "running",
        Ticket::Planning => "planning",
        Ticket::Refreshing => "refreshing",
        Ticket::Held(_) => "held",
        Ticket::Waits(_) => "waits",
        Ticket::Blocked => "blocked",
        Ticket::Question => "question",
        Ticket::NeedsPerson => "needs_person",
        Ticket::InReview => "in_review",
        Ticket::Done => "done",
        Ticket::NotReady => "not_ready",
    }
}

/// The millwright's marker line: millwright's `marker::line`. The workshop
/// reads it without depending on the millwright's crate.
const MARKER: &str = "<!-- tehas:millwright ";
/// The factory's park marker, which the bot writes and which answers nothing.
const PARK: &str = "<!-- tehas:park ";
/// The heads of an ask's question and choices in the millwright's comment.
const QUESTION_HEAD: &str = "**The question**";
const OPTIONS_HEAD: &str = "**The answers I see**";

/// An open ask of the millwright on a ticket: its question and choices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Ask {
    pub question: String,
    pub options: Vec<String>,
}

fn comments(issue: &Value) -> impl Iterator<Item = &Value> {
    issue["comments"]["nodes"].as_array().into_iter().flatten()
}

fn body(c: &Value) -> &str {
    c["body"].as_str().unwrap_or("")
}

/// The millwright's decision on `n` that a comment's first line names.
fn decision(body: &str, n: u64) -> Option<&str> {
    body.lines()
        .next()?
        .trim_end()
        .strip_prefix(&format!("{MARKER}issue={n} action="))?
        .strip_suffix(" -->")
}

/// Whether any line of `body` is the millwright's or the factory's marker:
/// such a comment is no person's.
fn machine(body: &str) -> bool {
    body.lines().any(|l| {
        let l = l.trim_end();
        l.starts_with(MARKER) || l.starts_with(PARK)
    })
}

/// The quoted block under `head`.
fn quoted(body: &str, head: &str) -> Option<String> {
    let mut got = Vec::new();
    for l in body.lines().skip_while(|l| l.trim_end() != head).skip(1) {
        if let Some(rest) = l.strip_prefix("> ") {
            got.push(rest);
        } else if l == ">" {
            got.push("");
        } else if !got.is_empty() {
            break;
        }
    }
    (!got.is_empty()).then(|| got.join("\n"))
}

/// The list items under `head`, up to the first line that is not one.
fn listed(body: &str, head: &str) -> Vec<String> {
    let mut got = Vec::new();
    for l in body.lines().skip_while(|l| l.trim_end() != head).skip(1) {
        if let Some(rest) = l.strip_prefix("- ") {
            got.push(rest.trim().to_owned());
        } else if !got.is_empty() || !l.trim().is_empty() {
            break;
        }
    }
    got
}

/// The millwright's ask on ticket `n` that no person has answered yet: its
/// newest ask comment with no comment of a person after it. The millwright
/// takes the first person's comment after its ask as the answer, so a
/// comment posted there answers it (millwright's `facts.rs`).
pub fn open_ask(issue: &Value, n: u64) -> Option<Ask> {
    let all: Vec<&Value> = comments(issue).collect();
    let at = all
        .iter()
        .rposition(|c| decision(body(c), n) == Some("ask"))?;
    if all[at + 1..].iter().any(|c| !machine(body(c))) {
        return None;
    }
    let b = body(all[at]);
    Some(Ask {
        question: quoted(b, QUESTION_HEAD).unwrap_or_default(),
        options: listed(b, OPTIONS_HEAD),
    })
}

/// Whether `body` holds a section the millwright writes into a ticket's
/// text: its decisions, or its resume notes.
fn rewritten(body: &str) -> bool {
    body.lines().any(|l| {
        let head = l.trim_start_matches('#');
        head.len() < l.len()
            && (head.trim_start().starts_with("Decisions by millwright")
                || head.trim_start().starts_with("Resume notes"))
    })
}

/// What the millwright did on ticket `n`, oldest first, in Obeya's words:
/// `{"what", "at"}`, told by its marker and never by the login, which it
/// shares with the factory. A section it wrote into the text comes first,
/// with no time, since the text does not say when it was written.
pub fn millwright_acts(issue: &Value, n: u64) -> Vec<Value> {
    let text = rewritten(issue["body"].as_str().unwrap_or(""))
        .then(|| json!({ "what": "The millwright changed the ticket's text.", "at": null }));
    text.into_iter()
        .chain(comments(issue).filter_map(|c| {
            let b = body(c);
            let what = match decision(b, n)? {
                "retry" => "The millwright asked the factory to try again.".to_owned(),
                "change" => {
                    "The millwright asked the factory to try again, working differently.".to_owned()
                }
                "person" => "The millwright left this to a person.".to_owned(),
                "ask" => match quoted(b, QUESTION_HEAD) {
                    Some(q) => format!("The millwright asks: {q}"),
                    None => "The millwright asks a question.".to_owned(),
                },
                _ => return None,
            };
            Some(json!({ "what": what, "at": github::created(c) }))
        }))
        .collect()
}

/// The labels a person sees: none of tehas's or industry's own.
pub fn shown_labels(labels: &BTreeSet<&str>) -> Vec<String> {
    labels
        .iter()
        .filter(|l| !l.starts_with("tehas:") && !l.starts_with("industry:"))
        .map(|l| (*l).to_owned())
        .collect()
}

/// The state of open ticket `n` as the ticket page reads it.
pub fn state_of(issue: &Value, view: &View, n: u64, managed: bool) -> Ticket {
    let waits = ticket_chat::waits_of(view, n);
    let unnamed = ticket_chat::unnamed_of(view, n);
    ticket_chat::state(issue, managed, &waits, unnamed)
}

/// Whether open ticket `n` is urgent, by `queue::release::urgent`.
pub fn urgent_of(issue: &Value, view: &View, n: u64, managed: bool) -> bool {
    let now = state_of(issue, view, n, managed);
    // An issue the queue does not list, as an epic's own, has no factory
    // state; one that waits for approval adds nothing to urgency.
    let state = view.state(n).cloned().unwrap_or(State::NeedsApproval);
    release::urgent(&now, &state, &github::labels_of(issue), None)
}

/// Whether a priority pin names ticket `n` or its epic.
pub fn pinned(order: &Order, view: &View, n: u64) -> bool {
    let epic = ticket_chat::epic_of(view, n).map(|(e, _)| e);
    order.priority.iter().any(|p| match *p {
        Pin::Issue(i) => i == n,
        Pin::Epic(e) => e == n || Some(e) == epic,
    })
}

/// Where ticket `n` stands in line: its place, from 1, in the start order
/// the last sync worked out. None when it is not in it, as work running,
/// waiting or held is not.
pub fn place(next: &[u64], n: u64) -> Option<usize> {
    next.iter().position(|i| *i == n).map(|i| i + 1)
}

/// One open ticket as the list shows it. `next` is the start order of the
/// last sync.
pub fn ticket_row(
    n: u64,
    issue: &Value,
    view: &View,
    order: &Order,
    next: &[u64],
    managed: bool,
) -> Value {
    let now = state_of(issue, view, n, managed);
    let hold = match &now {
        Ticket::Held(h) => json!({ "by": h.by, "reason": h.reason }),
        _ => Value::Null,
    };
    let epic = ticket_chat::epic_of(view, n).map(|(e, part)| json!({ "epic": e, "part": part }));
    let parts: Vec<u64> = view
        .epics
        .get(&n)
        .map(|e| e.parts.iter().map(|p| p.issue).collect())
        .unwrap_or_default();
    json!({
        "issue": n,
        "title": issue["title"].as_str().unwrap_or(""),
        "url": issue["url"].as_str(),
        "author": issue["author"]["login"].as_str(),
        "createdAt": github::created(issue),
        "state": {
            "kind": kind(&now),
            "says": queue::ticket::says(&now),
            "tone": ticket_chat::tone(&now),
        },
        "hold": hold,
        "waits": ticket_chat::waits_of(view, n),
        "epic": epic,
        "isEpic": view.epics.contains_key(&n),
        "parts": parts,
        "release": view.releases.get(&n).map(ToString::to_string),
        "queue": view.state(n),
        "place": place(next, n),
        "labels": shown_labels(&github::labels_of(issue)),
        "urgent": urgent_of(issue, view, n, managed),
        "pinned": pinned(order, view, n),
        "asked": open_ask(issue, n).is_some(),
    })
}

/// The releases a person plans with, as the last milestones pass read them:
/// the slots by version, and each slot's milestone as the pass showed it.
#[derive(Clone, Debug)]
pub struct Releases {
    pub slots: Slots,
    pub live: Option<milestones::Shown>,
    pub shown: BTreeMap<Slot, milestones::Shown>,
    /// Every open milestone of industry's naming, by version.
    open: BTreeMap<Version, milestones::Shown>,
}

impl Releases {
    /// The milestone of version `v`, any open one of industry's naming.
    pub fn milestone(&self, v: Version) -> Option<&milestones::Shown> {
        self.open.get(&v.milestone())
    }
}

/// [`Releases`] from the milestones view; None while it names no release
/// yet or fewer than three open milestones after the live one.
pub fn releases_of(v: &milestones::View) -> Option<Releases> {
    let latest = Version::parse(v.latest.as_deref()?)?;
    let open: BTreeMap<Version, milestones::Shown> = v
        .current
        .iter()
        .chain(v.next.iter())
        .chain(v.later.iter())
        .filter_map(|m| ms::parse_title(&m.title).map(|(ver, _)| (ver, m.clone())))
        .collect();
    let versions: Vec<Version> = open.keys().copied().collect();
    let slots = release::slots(&versions, latest)?;
    let shown = Slot::ALL
        .into_iter()
        .filter_map(|s| open.get(&slots.version(s)).map(|m| (s, m.clone())))
        .collect();
    Some(Releases {
        live: slots.live.and_then(|l| open.get(&l).cloned()),
        slots,
        shown,
        open,
    })
}

/// The board from the order, the queue's view and the open issues as the
/// last sync read them. Urgency comes from each issue; what has finished
/// in an epic is not in the sync's read, and counts toward no cap anyway.
pub fn board_of(
    order: &Order,
    view: &View,
    open: &BTreeMap<u64, Value>,
    managed: bool,
    slots: &Slots,
) -> Board {
    let urgent = open
        .iter()
        .filter(|(n, issue)| urgent_of(issue, view, **n, managed))
        .map(|(n, _)| *n)
        .collect();
    let facts = Facts {
        finished: BTreeMap::new(),
        urgent,
    };
    release::board(order, view, slots, &facts)
}

/// A slot in a sentence.
pub fn slot_words(s: Slot) -> &'static str {
    match s {
        Slot::Current => "the current release",
        Slot::Next => "the next release",
        Slot::Backlog => "the backlog",
    }
}

fn stage_word(s: Stage) -> &'static str {
    match s {
        Stage::Open => "open",
        Stage::Review => "review",
        Stage::Underway => "underway",
        Stage::Finished => "finished",
    }
}

/// The title of the unit `pin` names.
fn title_of(view: &View, pin: &Pin) -> String {
    match *pin {
        Pin::Epic(e) => view.epics.get(&e).map(|e| e.title.clone()),
        Pin::Issue(n) => view.loose.get(&n).map(|i| i.title.clone()),
    }
    .unwrap_or_default()
}

/// The title of ticket `n`, a part or a loose one.
fn ticket_title(view: &View, n: u64) -> String {
    view.loose
        .get(&n)
        .map(|i| i.title.clone())
        .or_else(|| {
            view.epics
                .values()
                .flat_map(|e| &e.parts)
                .find(|p| p.issue == n)
                .map(|p| p.title.clone())
        })
        .unwrap_or_default()
}

/// The board as Obeya draws it: each slot with its milestone, its load and
/// cap, and its units with their tickets. `chosen` is each issue's last
/// milestone a person put it in, by number.
pub fn board_json(
    board: &Board,
    r: &Releases,
    view: &View,
    order: &Order,
    chosen: &BTreeMap<u64, u64>,
) -> Value {
    let shown = |m: Option<&milestones::Shown>| {
        m.map_or(
            Value::Null,
            |m| json!({ "number": m.number, "title": m.title, "version": m.version }),
        )
    };
    let slots: Vec<Value> = Slot::ALL
        .into_iter()
        .map(|s| {
            let m = r.shown.get(&s);
            let number = m.map(|m| m.number);
            let units: Vec<Value> = board
                .get(s)
                .iter()
                .map(|u| {
                    let tickets: Vec<Value> = u
                        .tickets
                        .iter()
                        .map(|t| {
                            json!({
                                "issue": t.issue,
                                "title": ticket_title(view, t.issue),
                                "stage": stage_word(t.stage),
                                "urgent": t.urgent,
                                "chosen": number.is_some() && chosen.get(&t.issue).copied() == number,
                            })
                        })
                        .collect();
                    let head = match u.pin {
                        Pin::Epic(e) | Pin::Issue(e) => e,
                    };
                    json!({
                        "pin": u.pin,
                        "title": title_of(view, &u.pin),
                        "fixed": u.fixed(),
                        "frozen": u.tickets.iter().any(|t| t.stage == Stage::Underway),
                        "urgent": u.urgent(),
                        "pinned": pinned(order, view, head),
                        "tickets": tickets,
                    })
                })
                .collect();
            json!({
                "slot": s,
                "number": number,
                "title": m.map(|m| m.title.as_str()),
                "version": m.map(|m| m.version.as_str()),
                "open": board.load(s),
                "cap": s.capped().then_some(CAP),
                "units": units,
            })
        })
        .collect();
    json!({
        "live": shown(r.live.as_ref()),
        "slots": slots,
        "basis": release::basis(board),
    })
}

/// The unit a person's pin moves: an epic's part or the epic named by its
/// issue moves the epic.
pub fn unit_of(view: &View, pin: &Pin) -> Pin {
    match *pin {
        Pin::Issue(n) if view.epics.contains_key(&n) => Pin::Epic(n),
        Pin::Issue(n) => ticket_chat::epic_of(view, n).map_or(Pin::Issue(n), |(e, _)| Pin::Epic(e)),
        Pin::Epic(_) => pin.clone(),
    }
}

/// Whether a tracker write's failure, as the workshop's GitHub client words
/// it, says the person's sign-in is no longer taken: their token was
/// refused. Such a person signs in again, on every page at once.
pub fn sign_in_refused(failure: &str) -> bool {
    failure.contains("GitHub answered 401 ")
}

/// The most sub-tickets one filing makes.
pub const SUBS_MAX: usize = 10;
/// The longest draft id Obeya may send: the workshop adds its own prefix
/// and a sub-ticket's place to it, within the wizard's 64.
pub const DRAFT_MAX: usize = 48;

/// A filing as Obeya asks for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filing {
    pub draft: String,
    pub problem: bool,
    pub title: String,
    pub body: String,
    pub epic: Option<u64>,
    pub subs: Vec<(String, String)>,
}

/// The filing in a request's JSON, or the sentence that says why it is not
/// one. The wizard's own checks of each title and body follow.
pub fn filing(v: &Value) -> Result<Filing, String> {
    let draft = v["draft"].as_str().unwrap_or("");
    let ok_draft = !draft.is_empty()
        && draft.len() <= DRAFT_MAX
        && draft
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !ok_draft {
        return Err("The draft is not a draft id.".to_owned());
    }
    let problem = match v["kind"].as_str() {
        Some("idea") => false,
        Some("problem") => true,
        _ => return Err("A ticket is an idea or a problem.".to_owned()),
    };
    let (Some(title), Some(body)) = (v["title"].as_str(), v["body"].as_str()) else {
        return Err("A ticket needs a title and a text.".to_owned());
    };
    let epic = match &v["epic"] {
        Value::Null => None,
        e => Some(
            e.as_u64()
                .filter(|n| (1..=ticket_chat::ISSUE_MAX).contains(n))
                .ok_or("The epic is not a ticket number.")?,
        ),
    };
    let subs = match &v["subs"] {
        Value::Null => Vec::new(),
        Value::Array(a) => a
            .iter()
            .map(|s| match (s["title"].as_str(), s["body"].as_str()) {
                (Some(t), Some(b)) => Ok((t.to_owned(), b.to_owned())),
                _ => Err("Each sub-ticket needs a title and a text.".to_owned()),
            })
            .collect::<Result<_, _>>()?,
        _ => return Err("The sub-tickets are not a list.".to_owned()),
    };
    if problem && !subs.is_empty() {
        return Err("A problem is filed as one ticket, with no sub-tickets.".to_owned());
    }
    if subs.len() > SUBS_MAX {
        return Err(format!("At most {SUBS_MAX} sub-tickets are filed at once."));
    }
    Ok(Filing {
        draft: draft.to_owned(),
        problem,
        title: title.to_owned(),
        body: body.to_owned(),
        epic,
        subs,
    })
}

/// The wizard's draft id of a filing's parent, and of its sub-ticket `i`:
/// kept apart from the wizard's own drafts by a prefix. The parent and the
/// sub-tickets have prefixes of their own, and a sub-ticket's place comes
/// before the draft, so no draft's parent or part can take another's id:
/// draft `a-1` and the first part of draft `a` file apart.
pub fn draft_id(draft: &str, sub: Option<usize>) -> String {
    match sub {
        None => format!("obeya-p-{draft}"),
        Some(i) => format!("obeya-s{i}-{draft}"),
    }
}
