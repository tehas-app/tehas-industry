//! What Obeya's routes read out of a factory's tickets and releases
//! (tehas-obeya's spec `2026-11-18-obeya.md`, "What Obeya asks industry"),
//! worked out with no network, clock or store (AGENTS.md rule 4): a
//! ticket's row in the list, its state's kind, the millwright's open ask and
//! its actions on the ticket, the preview of its pull request, the releases
//! board and its words, and the checks of a filing.
//!
//! The release rules themselves are `queue::release`'s; this only reads the
//! workshop's copies into them and their answers back out.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::SocketAddr;

use factory_api::Preview;
use queue::milestone::{self as ms, Version};
use queue::release::{self, Board, CAP, Facts, Slot, Slots, Stage};
use queue::ticket::{Ticket, mark_of};
use queue::{Order, Pin, State, View};
use redact::Secret;
use serde::Serialize;
use serde_json::{Value, json};
use settings::secrets::same;
use tehas_ports::WorkItem;

use crate::milestones;
use crate::open_work;
use crate::ticket_chat;
use workshop_auth::Served;
use workshop_sessions::AppLogin;

/// What an annex's grants must hold for each route under its door.
mod grants;
/// The same readers of one ticket as the board reads it for its page.
mod item;
/// The sentences tehas-obeya matches in a refusal, named here with their
/// kinds.
mod says;
pub use grants::{Admit, Asks, Grant, Grants, asks};
pub use item::{item_ask_candidates, item_millwright_acts, item_open_ask, item_open_pulls};
pub use says::{GRANT_REFUSED, KEY_REFUSED, NO_RELEASES, NOT_A_READER, NOT_ON, refusal_kind};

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
        Ticket::Phase(_) => "phase",
        Ticket::NeedsPerson => "needs_person",
        Ticket::InReview => "in_review",
        Ticket::Done => "done",
        Ticket::NotReady => "not_ready",
    }
}

/// The heads of an ask's question and choices in the millwright's comment.
const QUESTION_HEAD: &str = "**The question**";
const OPTIONS_HEAD: &str = "**The answers I see**";

/// The marks of a ticket a cycle or a planning session owns, or whose
/// start is asked for: the millwright reads no answer on it then
/// (millwright's `facts::BUSY`).
const BUSY: [tehas_ports::Mark; 5] = [
    tehas_ports::Mark::State(tehas_ports::State::Running),
    tehas_ports::Mark::Act(tehas_ports::Act::Approve),
    tehas_ports::Mark::Act(tehas_ports::Act::Plan),
    tehas_ports::Mark::State(tehas_ports::State::Planning),
    tehas_ports::Mark::Act(tehas_ports::Act::Refine),
];

/// The accounts whose marked comments are the machine's, as the millwright
/// tells them (millwright's `facts::Factory`): its own login, which writes
/// its decisions, and the factory's, which writes the parks. They are one
/// App unless the factory has one of its own. Either may be `<slug>[bot]`
/// or `<slug>`, as `queue::login::same_login` compares them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    pub millwright: AppLogin,
    pub factory: AppLogin,
}

/// An open ask of the millwright on a ticket: its question and choices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Ask {
    pub question: String,
    pub options: Vec<String>,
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

/// A ticket's state as Obeya reads it: its kind, the sentence and the
/// tone, and for a plugin's phase its label's name as `phase`, so Obeya
/// need not read the sentence for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Shown<'a> {
    pub kind: &'static str,
    pub says: String,
    pub tone: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<&'a str>,
}

/// [`Shown`] of `now`: the one place Obeya's rows and its ticket answer
/// both get a ticket's state from.
pub fn state(now: &Ticket) -> Shown<'_> {
    Shown {
        kind: kind(now),
        says: queue::ticket::says(now),
        tone: ticket_chat::tone(now),
        phase: match now {
            Ticket::Phase(p) => Some(p),
            _ => None,
        },
    }
}

/// The labels a person sees: none of the tehas labels industry knows, nor
/// industry's own. A tehas label it does not know, as a plugin's phase,
/// is shown by its name.
pub fn shown_labels(labels: &BTreeSet<String>) -> Vec<String> {
    labels
        .iter()
        .filter(|l| {
            let tehas = !matches!(
                mark_of(l),
                tehas_ports::Mark::Project(_) | tehas_ports::Mark::Unknown
            );
            let known = l.starts_with("tehas:") && tehas;
            !known && !l.starts_with("industry:")
        })
        .cloned()
        .collect()
}

/// The labels of `item` to show: those of its marks, and every site name
/// no mark can have (`TicketDigest::labels`, tehas's Decided 130), such as
/// `won't fix`. Display alone: nothing decides by the names.
pub fn labels_shown_of(item: &WorkItem) -> BTreeSet<String> {
    let mut labels = open_work::labels_of(item);
    labels.extend(
        (item.ticket.digest.labels.iter())
            .filter(|l| tehas_ports::MarkName::new(l.as_str()).is_err())
            .cloned(),
    );
    labels
}

/// The state of open ticket `n` as the ticket page reads it.
pub fn state_of(item: &WorkItem, view: &View, n: u64, managed: bool) -> Ticket {
    let waits = ticket_chat::waits_of(view, n);
    let unnamed = ticket_chat::unnamed_of(view, n);
    ticket_chat::item_state(item, managed, &waits, unnamed)
}

/// Whether open ticket `n` is urgent, by `queue::release::urgent`.
pub fn urgent_of(item: &WorkItem, view: &View, n: u64, managed: bool) -> bool {
    let now = state_of(item, view, n, managed);
    // An issue the queue does not list, as an epic's own, has no factory
    // state; one that waits for approval adds nothing to urgency.
    let state = view.state(n).cloned().unwrap_or(State::NeedsApproval);
    let labels = open_work::labels_of(item);
    let labels: BTreeSet<&str> = labels.iter().map(String::as_str).collect();
    release::urgent(&now, &state, &labels, None)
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

/// The preview of a ticket's pull request, `{"url", "state"}`, or null: the
/// first of `pulls` the factory lists a preview for. `previews` is none
/// when the factory did not say, or said in a way that did not read, and
/// then no ticket has one: a link to try a change is never guessed. `url`
/// is null unless the preview serves.
pub fn preview_of(previews: Option<&[Preview]>, pulls: &[u64]) -> Value {
    let Some(list) = previews else {
        return Value::Null;
    };
    pulls
        .iter()
        .find_map(|n| list.iter().find(|p| p.number == *n))
        .map_or(Value::Null, |p| json!({ "url": p.url, "state": p.state }))
}

/// What every row of the ticket list is read with: the queue as the last
/// sync read it (`next` its start order), the machine's logins, the logins
/// known to write to the repository, and the factory's previews.
pub struct Rows<'a> {
    pub view: &'a View,
    pub order: &'a Order,
    pub next: &'a [u64],
    pub managed: bool,
    pub machine: &'a Machine,
    pub writers: &'a BTreeSet<String>,
    pub previews: Option<&'a [Preview]>,
}

/// One open ticket as the list shows it.
pub fn ticket_row(n: u64, item: &WorkItem, r: &Rows) -> Value {
    let (view, managed) = (r.view, r.managed);
    let now = state_of(item, view, n, managed);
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
    let pulls = item_open_pulls(item);
    let digest = &item.ticket.digest;
    json!({
        "issue": n,
        "title": digest.title,
        "url": digest.link.as_str(),
        "author": digest.author.as_ref().map(|a| a.login.as_str()),
        "createdAt": open_work::created(item),
        "state": state(&now),
        "hold": hold,
        "waits": ticket_chat::waits_of(view, n),
        "epic": epic,
        "isEpic": view.epics.contains_key(&n),
        "parts": parts,
        "release": view
            .releases
            .get(&n)
            .filter(|v| v.major != ms::NO_VERSION)
            .map(ToString::to_string),
        "queue": view.state(n),
        "place": place(r.next, n),
        "labels": shown_labels(&labels_shown_of(item)),
        "urgent": urgent_of(item, view, n, managed),
        "pinned": pinned(r.order, view, n),
        "asked": item_open_ask(item, n, r.machine, r.writers).is_some(),
        "pulls": pulls,
        "preview": preview_of(r.previews, &pulls),
    })
}

/// The releases a person plans with, as the last milestones pass read them:
/// the slots by version, and each slot's milestone as the pass showed it.
#[derive(Clone, Debug)]
pub struct Releases {
    pub slots: Slots,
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

/// [`Releases`] from the milestones view; None while next and the backlog
/// are not both open, and when a person keeps the milestones by hand:
/// those have no slots. Before any release tag there is no current one,
/// and the slots start at 0.1.
pub fn releases_of(v: &milestones::View) -> Option<Releases> {
    if v.hand {
        return None;
    }
    let latest = ms::standing(&v.latest.iter().cloned().collect::<Vec<_>>()).base();
    let open: BTreeMap<Version, milestones::Shown> = v
        .current
        .iter()
        .chain(v.next.iter())
        .chain(v.later.iter())
        .chain(v.backlog.iter())
        .filter_map(|m| ms::parse_title(&m.title).map(|(ver, _)| (ver, m.clone())))
        .collect();
    let versions: Vec<Version> = open.keys().copied().collect();
    let slots = release::slots(&versions, latest)?;
    let shown = Slot::ALL
        .into_iter()
        .filter_map(|s| {
            let m = open.get(&slots.version(s)?)?;
            Some((s, m.clone()))
        })
        .collect();
    Some(Releases { slots, shown, open })
}

/// The board from the order, the queue's view and the open issues as the
/// last sync read them. Urgency comes from each issue; what has finished
/// in an epic is not in the sync's read, and counts toward no cap anyway.
pub fn board_of(
    order: &Order,
    view: &View,
    open: &BTreeMap<u64, WorkItem>,
    managed: bool,
    slots: &Slots,
) -> Board {
    let urgent = open
        .iter()
        .filter(|(n, item)| urgent_of(item, view, **n, managed))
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

/// An open ticket an answer leaves out because the last sync could not
/// read it, with why in a person's words (`open_work::outcome_clause` with
/// `Speaker::Plain`, which never names the code host's product).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeftOut {
    pub issue: u64,
    pub why: String,
}

/// An answer's `left_out`, the one place both answers decide it: the
/// tickets of `unread` by issue number, each once, given to `put` with the
/// key's name only when there is one. One the answer `shows` as a row is not
/// listed, so no ticket is both, and with none left the key is absent.
pub fn put_left_out(
    unread: &BTreeMap<u64, String>,
    shows: impl Fn(u64) -> bool,
    put: impl FnOnce(&'static str, Vec<LeftOut>),
) {
    let left: Vec<LeftOut> = unread
        .iter()
        .filter(|(n, _)| !shows(**n))
        .map(|(n, why)| LeftOut {
            issue: *n,
            why: why.clone(),
        })
        .collect();
    if !left.is_empty() {
        put("left_out", left);
    }
}

/// The board as Obeya draws it: each slot, current, next and the backlog,
/// with its milestone (none for current before the first release), its
/// load and its cap (next's alone), and its units with their tickets.
/// `chosen` is each issue's last milestone a person put it in, by number.
/// The open tickets the last sync could not read (`unread`, with why) are
/// listed as `left_out`, a key absent when there are none.
pub fn board_json(
    board: &Board,
    r: &Releases,
    view: &View,
    order: &Order,
    chosen: &BTreeMap<u64, u64>,
    unread: &BTreeMap<u64, String>,
) -> Value {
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
    let mut v = json!({
        "slots": slots,
        "basis": release::basis(board),
    });
    let shown: BTreeSet<u64> = Slot::ALL
        .into_iter()
        .flat_map(|s| board.get(s))
        .flat_map(|u| {
            let head = match u.pin {
                Pin::Epic(e) | Pin::Issue(e) => e,
            };
            u.tickets.iter().map(|t| t.issue).chain([head])
        })
        .collect();
    put_left_out(
        unread,
        |n| shown.contains(&n),
        |key, left| {
            v[key] = json!(left);
        },
    );
    v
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

/// Whether `item` is the tracking ticket of a release the millwright keeps
/// (its `millwright-release` skill): a title that names a version `vX.Y.Z`
/// and a text with a `## Parts` section. The tracker carries no mark or
/// marker of its own, so this is the closest sign there is; a person's
/// ticket shaped the same way is left out of the strays too, which only
/// leaves it where it is.
pub fn release_tracker(item: &WorkItem) -> bool {
    let title = item.ticket.digest.title.as_str();
    let named = title.match_indices('v').any(|(i, _)| {
        let mut parts = title[i + 1..].splitn(3, '.');
        let mut number = || {
            parts
                .next()
                .map(|p| p.split(|c: char| !c.is_ascii_digit()).next().unwrap_or(""))
                .is_some_and(|d| !d.is_empty())
        };
        let (a, b) = (number(), number());
        a && b && number()
    });
    named && item.ticket.text.lines().any(|l| l.trim_end() == "## Parts")
}

/// Whether `item` is in an open target of the project's own, not one of
/// industry's naming: a release pass leaves it there. A target whose
/// openness the read does not say counts as open, as 1.x counted any
/// milestone not closed.
pub fn in_own_milestone(item: &WorkItem) -> bool {
    item.ticket
        .digest
        .target
        .as_ref()
        .is_some_and(|t| t.open != Some(false) && ms::parse_title(&t.title).is_none())
}

/// The open tickets a milestones pass never places in a release, of those
/// the last sync read: the releases' tracking tickets, and tickets in a
/// target of the project's own. The control ticket is the pass's own to
/// add, from the factory's settings.
pub fn not_placed(open: &BTreeMap<u64, WorkItem>) -> BTreeSet<u64> {
    open.iter()
        .filter(|(_, i)| release_tracker(i) || in_own_milestone(i))
        .map(|(n, _)| *n)
        .collect()
}

/// The most sub-tickets one filing makes.
pub const SUBS_MAX: usize = 10;
/// The longest draft id Obeya may send: the workshop adds its own prefix
/// and a sub-ticket's place to it, within the person acts' 64.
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
/// one. The person acts' own checks of each title and body follow.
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
                .filter(|n| (1..=factory_api::ISSUE_MAX).contains(n))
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

/// Whether a filing's sub-tickets join its epic's own parts, with no
/// parent of their own: it names an epic and has sub-tickets.
pub fn joins_epic(f: &Filing) -> bool {
    f.epic.is_some() && !f.subs.is_empty()
}

/// The sub-issue links a filing makes, (parent, child), from the numbers
/// filed in order. Sub-tickets joining an epic each go under the epic.
/// Otherwise the first number filed is the ticket: it goes under the epic
/// when there is one, and its sub-tickets go under it.
pub fn sub_links(epic: Option<u64>, joins: bool, filed: &[u64]) -> Vec<(u64, u64)> {
    match (epic, filed.split_first()) {
        (Some(e), _) if joins => filed.iter().map(|n| (e, *n)).collect(),
        (_, None) => Vec::new(),
        (epic, Some((&head, subs))) => epic
            .map(|e| (e, head))
            .into_iter()
            .chain(subs.iter().map(|s| (head, *s)))
            .collect(),
    }
}

/// The address of issue `n` beside the issue at `url`: its last path
/// segment replaced. The tracker gives each new ticket's address, not the
/// epic's, and both live under the same repository.
pub fn sibling_url(url: &str, n: u64) -> String {
    match url.rsplit_once('/') {
        Some((base, _)) => format!("{base}/{n}"),
        None => n.to_string(),
    }
}

/// The draft id of a filing's parent, and of its sub-ticket `i`, in the
/// person acts' store: kept apart from other drafts by a prefix. The parent and the
/// sub-tickets have prefixes of their own, and a sub-ticket's place comes
/// before the draft, so no draft's parent or part can take another's id:
/// draft `a-1` and the first part of draft `a` file apart.
pub fn draft_id(draft: &str, sub: Option<usize>) -> String {
    match sub {
        None => format!("obeya-p-{draft}"),
        Some(i) => format!("obeya-s{i}-{draft}"),
    }
}

/// The heading "Add to the ticket" puts the points agreed in a chat under,
/// in the ticket's own text: a later Refine reads the title and the text,
/// never the comments.
pub const AGREED: &str = "## Agreed in the chat";
/// The longest point "Add to the ticket" adds, in characters.
pub const POINT_MAX: usize = 500;
const POINT_EMPTY: &str = "There is nothing to add.";
const POINT_LONG: &str = "That is too long to add. Keep it to 500 characters.";

/// The point as it is added, one bullet on one line: its runs of white
/// space made one space. Refused, with the sentence, when nothing is left
/// or it is longer than [`POINT_MAX`].
pub fn point_of(raw: &str) -> Result<String, &'static str> {
    let point = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if point.is_empty() {
        Err(POINT_EMPTY)
    } else if point.chars().count() > POINT_MAX {
        Err(POINT_LONG)
    } else {
        Ok(point)
    }
}

/// A line's text after up to three spaces, or None when it is indented
/// further, as code is.
fn unindented(line: &str) -> Option<&str> {
    let line = line.strip_suffix('\r').unwrap_or(line);
    let rest = line.trim_start_matches(' ');
    (line.len() - rest.len() <= 3).then_some(rest)
}

/// The fence a line opens or closes a code block with: its character and
/// how many of it.
fn fence_of(line: &str) -> Option<(char, usize)> {
    let rest = unindented(line)?;
    let c = rest.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = rest.chars().take_while(|x| *x == c).count();
    (n >= 3).then_some((c, n))
}

/// Whether a line is a heading: one to six `#` and then a space or the end.
fn is_heading(line: &str) -> bool {
    let Some(rest) = unindented(line) else {
        return false;
    };
    let hashes = rest.chars().take_while(|c| *c == '#').count();
    (1..=6).contains(&hashes)
        && rest[hashes..]
            .chars()
            .next()
            .is_none_or(char::is_whitespace)
}

fn is_agreed(line: &str) -> bool {
    unindented(line).is_some_and(|l| l.trim_end().eq_ignore_ascii_case(AGREED))
}

/// `body` with `point` added as a bullet under [`AGREED`]. Where the
/// heading is there, the bullet goes after the last line of its section,
/// which ends at the next heading; where it is not, the heading is added at
/// the end, once. A heading inside a code block is not one, and a code
/// block left open at the end is closed before the bullet. Nothing of the
/// existing text changes but the white space at its very end, where the
/// bullet goes after it. Lines end as the body's do.
pub fn append_agreed(body: &str, point: &str) -> String {
    let nl = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let bullet = format!("- {point}");
    let mut fence: Option<(char, usize)> = None;
    // Where the bullet goes: the end of the last line with text in the
    // last section under the heading.
    let mut at: Option<usize> = None;
    let mut ours = false;
    // Where the code block still open, if any, began.
    let mut opened = 0;
    let mut start = 0;
    for raw in body.split_inclusive('\n') {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        let end = start + line.strip_suffix('\r').unwrap_or(line).len();
        start += raw.len();
        let f = fence_of(line);
        match (fence, f) {
            (None, Some(open)) => {
                fence = Some(open);
                opened = end;
            }
            (Some((c, n)), Some((c2, n2)))
                if c == c2
                    && n2 >= n
                    && unindented(line).is_some_and(|l| l.trim_matches(c).trim().is_empty()) =>
            {
                fence = None;
            }
            (None, None) if is_agreed(line) => {
                ours = true;
                at = Some(end);
                continue;
            }
            (None, None) if is_heading(line) => ours = false,
            _ => {}
        }
        if ours && !line.trim().is_empty() {
            at = Some(end);
        }
    }
    // A code block left open runs to the end of the text, and would take
    // in what goes after it: it is closed first, after its last line.
    if let Some((c, n)) = fence
        && at.is_none_or(|at| at >= opened)
    {
        let kept = body.trim_end();
        let close = c.to_string().repeat(n);
        return match at {
            Some(_) => format!("{kept}{nl}{close}{nl}{bullet}{nl}"),
            None => format!("{kept}{nl}{close}{nl}{nl}{AGREED}{nl}{nl}{bullet}{nl}"),
        };
    }
    match at {
        Some(at) if !body[at..].trim().is_empty() => {
            format!("{}{nl}{bullet}{}", &body[..at], &body[at..])
        }
        Some(at) => format!("{}{nl}{bullet}{nl}", &body[..at]),
        None => {
            let kept = body.trim_end();
            if kept.is_empty() {
                format!("{AGREED}{nl}{nl}{bullet}{nl}")
            } else {
                format!("{kept}{nl}{nl}{AGREED}{nl}{nl}{bullet}{nl}")
            }
        }
    }
}

/// Why ticket `n`'s own text is not changed while it is planned or built.
pub fn being_built(n: u64) -> String {
    format!("#{n} is being blueprinted or built. Its text can change once that ends.")
}

/// Why ticket `n`'s text is not changed now, in a sentence, when it is
/// frozen (tehas-obeya A13): it is being planned or
/// built, or it is an epic, or a part of one, with a part being planned or
/// built.
pub fn text_frozen(view: &View, n: u64) -> Option<String> {
    if release::underway(view, n) {
        return Some(being_built(n));
    }
    let epic = view
        .epics
        .values()
        .find(|e| e.epic == n || e.parts.iter().any(|p| p.issue == n))?;
    let busy = epic
        .parts
        .iter()
        .map(|p| p.issue)
        .find(|p| release::underway(view, *p))?;
    Some(format!(
        "#{busy}, a part of epic #{}, is being blueprinted or built. \
         The epic's tickets keep their text until that ends.",
        epic.epic
    ))
}

/// What lets Obeya call the workshop's `/annex/obeya/` routes, and the one
/// origin a frame's code may be posted to. It is here, beside Obeya's
/// sentences, and not in `auth`: the sentence that says Obeya is not on is one of [`says`]. The
/// door checks the key in [`AnnexKeys`]; this keeps it for the workshop's
/// own asks of Obeya. Its `Debug` shows the key as `Secret(..)`.
pub struct ObeyaAccess {
    /// `[annex.obeya] url`.
    pub origin: String,
    key: Secret,
    /// The factories Obeya is on for. None given, none served.
    on: BTreeSet<String>,
    /// Where the workshop asks Obeya itself: its fixed address on the
    /// bridge and `[annex.obeya] listen`'s port. None given, nothing is asked.
    door: Option<SocketAddr>,
}

impl ObeyaAccess {
    pub fn new(origin: String, key: String) -> ObeyaAccess {
        ObeyaAccess {
            origin,
            key: Secret::new(key),
            on: BTreeSet::new(),
            door: None,
        }
    }

    /// The same access, asking Obeya at `door` on the host's bridge.
    pub fn with_door(mut self, door: SocketAddr) -> ObeyaAccess {
        self.door = Some(door);
        self
    }

    /// Where the workshop asks Obeya itself, if it was told.
    pub fn door(&self) -> Option<SocketAddr> {
        self.door
    }

    /// The `Host` an ask of Obeya at its door names: `[annex.obeya] url`'s
    /// authority, the name Obeya is served under.
    pub fn authority(&self) -> &str {
        let rest = self
            .origin
            .split_once("://")
            .map_or(self.origin.as_str(), |(_, r)| r);
        rest.split('/').next().unwrap_or(rest)
    }

    /// The same access for these factories.
    pub fn with_factories(mut self, on: impl IntoIterator<Item = String>) -> ObeyaAccess {
        self.on = on.into_iter().collect();
        self
    }

    /// The factories Obeya is on for, as this run of the workshop read them
    /// when it started.
    pub fn served(&self) -> impl Iterator<Item = &str> {
        self.on.iter().map(String::as_str)
    }

    /// Whether Obeya is on for `factory`.
    pub fn serves(&self, factory: &str) -> bool {
        self.on.contains(factory)
    }

    /// The key, for the workshop's own asks of Obeya: its bridge fragment.
    pub fn key(&self) -> &str {
        self.key.expose()
    }
}

impl Served for ObeyaAccess {
    fn serves(&self, factory: &str) -> bool {
        ObeyaAccess::serves(self, factory)
    }
    fn not_on(&self) -> &'static str {
        says::NOT_ON
    }
}

// The key shows as `Secret(..)` (rule 5).
impl fmt::Debug for ObeyaAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ObeyaAccess")
            .field("origin", &self.origin)
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

/// The door's key table (epic #2155 item 4, #2261): each annex the boot
/// served, with the key read for it at boot and the grants its entry
/// holds (#2271). One key opens one annex's routes: a name with no entry
/// and a wrong key answer alike, so nothing here says which names the
/// table holds. Its `Debug` shows no key.
#[derive(Debug, Default)]
pub struct AnnexKeys {
    keys: BTreeMap<String, Secret>,
    grants: BTreeMap<String, Grants>,
}

impl AnnexKeys {
    pub fn new() -> AnnexKeys {
        AnnexKeys {
            keys: BTreeMap::new(),
            grants: BTreeMap::new(),
        }
    }

    /// The same table with annex `name`'s key read.
    pub fn with_key(mut self, name: String, key: String) -> AnnexKeys {
        self.keys.insert(name, Secret::new(key));
        self
    }

    /// The same table with annex `name` holding `grants`, its entry's
    /// `grants`. An annex given none holds none: every route but the
    /// key's own is refused to it.
    pub fn with_grants(mut self, name: String, grants: Grants) -> AnnexKeys {
        self.grants.insert(name, grants);
        self
    }

    /// What the door does with `asks` for annex `name`, asked with a
    /// person's session or without one. Asked only once [`Self::admits`]
    /// took the key; a name with no grants holds none.
    pub fn admit(&self, name: &str, asks: Asks, person: bool) -> Admit {
        match self.grants.get(name) {
            Some(g) => g.admit(asks, person),
            None => Grants::default().admit(asks, person),
        }
    }

    /// Whether `header` holds the key of annex `name`, in a time that
    /// says neither where the keys differ nor how long either is
    /// ([`same`]). A name with no entry, an empty key, a missing header
    /// and a wrong key all answer false alike.
    pub fn admits(&self, name: Option<&str>, header: Option<&str>) -> bool {
        let (Some(name), Some(header)) = (name, header) else {
            return false;
        };
        self.keys.get(name).is_some_and(|k| {
            !k.expose().is_empty() && same(header.as_bytes(), k.expose().as_bytes())
        })
    }
}
