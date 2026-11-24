//! GitHub as the chat reads and writes it. The factory's open tickets are
//! read through tehas's ports (I4 slice 18): `Board::open_work` as the
//! factory's account, each ticket a `WorkItem`, shaped here into the queue's
//! view, and the queue rule's ranking handed to the factory by `tehas order
//! set` (`Orders`). No label of order is written or read here. `Gh` stays
//! the App's own client for the milestones (`Forge`), the wizard's token
//! and the sign-in until slices 19 and 20. No token is put in a URL, a log
//! line or an error.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::num::NonZeroU32;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

use factory_api::OrderShow;
use factory_api::mcp::StatusAnswer;
use github_client::app::{App, Scope, epoch_of};
use github_client::legacy;
use github_client::ports::{self, KeptReads, WORKSHOP_SYNC};
use github_client::{Bytes, Client, Method, parse};
pub use github_client::{agent_scope, split_repo};
use queue::blocked::{Held, Link, Linked, Note, Says, held_by, last_marker, links};
use queue::pull::{self, Mark as PullMark};
use queue::ticket::{self, Hold, Said};
use queue::{Epic, Item, Order, Overlap, Picked, State, Unnamed, View};
use serde_json::{Value, json};
use tehas_ports::{
    Account, Actor, BlockerState, BoardAsk, Bound, ChangeAsk, ChangeFilter, ChangeNo, ChangeStates,
    Depth, Happened, HappenedKind, Item as PortItem, Mark, OpenWork, Outcome, Ref, Site, TicketKey,
    TicketState, Unread, Window, WorkItem,
};

use crate::ports::Orders;
use crate::tickets::{LabelEvent, Read};

use queue::ticket::label::{BLOCKED, EPIC, PLANNING, READY, REFRESHING, RUNNING};

const AGENT: &str = "tehas-industry-workshop";

/// How many of a ticket's newest notes the queue reads: the dispatcher
/// reads the newest marker among an issue's last 100 comments, so the same
/// 100 are read here, with when each was made for the hold comments. A
/// ticket with this many may have older ones the read did not see.
pub const COMMENTS_READ: usize = 100;
const NOTES: NonZeroU32 = NonZeroU32::new(100).unwrap();

/// The open changes that close a ticket the queue reads, as 1.x's five.
/// More open ones than this make that ticket `Unread(Cut)` alone.
const CLOSERS: NonZeroU32 = NonZeroU32::new(5).unwrap();

/// How many label events of each kind the queue reads (the lead's ruling 3
/// of slice 18): the newest 100 marks put on and the newest 100 taken off,
/// each in a window of its own, so a burst of one cuts none of the other.
/// A window that holds this many may be cut: a fact older than it reads
/// unknown for that ticket (see [`history_cut`]).
pub const QUEUE_HISTORY: [(HappenedKind, Window); 2] = [
    (HappenedKind::Marked, Window::Last(NOTES)),
    (HappenedKind::Unmarked, Window::Last(NOTES)),
];

/// What the fields pass reads of each ticket's history, in the same answer
/// as the queue (`fields::keep`): the newest 20 changes of its type, whose
/// actor says whether a person set it, and the newest 25 links added, whose
/// actor says whether the App added them. As the 1.x fields read asked.
pub const FIELDS_HISTORY: [(HappenedKind, Window); 2] = [
    (
        HappenedKind::Kind,
        Window::Last(NonZeroU32::new(20).unwrap()),
    ),
    (
        HappenedKind::BlockerAdded,
        Window::Last(NonZeroU32::new(25).unwrap()),
    ),
];

/// The most open tickets one sync reads: 40 pages of 50, as 1.x's queue
/// read. Past it the read fails, never a short queue.
pub const OPEN_MAX: u32 = 2000;

/// How old a kept read of the open tickets may be for a sync, or the
/// milestones' pass, to take it rather than ask GitHub again (the lead's
/// ruling 6 of slice 18): the floor between syncs and a minute more. Every
/// write through a site of the program drops what was kept of the project.
pub const OPEN_REUSE: i64 = 180;

/// Who the queue reads and writes as: the factory's account, whole, as the
/// 1.x queue's installation token.
pub const QUEUE_ACTOR: Actor = Actor::Ours(tehas_ports::Scope::Full);

/// What a sync asks of the board: each open ticket's newest notes, its
/// label events per [`QUEUE_HISTORY`] and the fields pass's
/// [`FIELDS_HISTORY`], and the open changes that close it.
pub fn queue_ask() -> BoardAsk {
    let mut ask = BoardAsk::new(Depth::Last { notes: NOTES });
    ask.history_by_kind = QUEUE_HISTORY
        .iter()
        .chain(&FIELDS_HISTORY)
        .copied()
        .collect();
    ask.changes = Some((ChangeStates::Open, Window::Last(CLOSERS)));
    ask
}

/// The bound of the open tickets' read.
pub fn open_bound() -> Bound {
    Bound::new(OPEN_MAX).unwrap_or(tehas_ports::ALL_MAX)
}

/// A factory's queue on tehas's ports: the site its tickets are read
/// through, on GitHub its kept reads of them, and whether the site knows
/// the App's bot account (`me`).
#[derive(Clone)]
pub struct QueueSite {
    pub site: Arc<dyn Site>,
    pub kept: Option<KeptReads>,
    pub me: Me,
}

impl QueueSite {
    /// The queue of `site`, which knows the App's bot account already (it
    /// was given its id, or tells the factory's account its own way).
    pub fn new(site: Arc<dyn Site>, kept: Option<KeptReads>) -> QueueSite {
        QueueSite {
            site,
            kept,
            me: Me::known(),
        }
    }
}

/// Whether a queue's site knows the App's bot account by its id, so an
/// account is the factory's own (`AccountKind::Ours`) by its type and id.
/// One the workshop could not read at its start is asked again at the start
/// of each sync until it reads ([`ask_me`]); until then no account is the
/// App's, which fails closed.
#[derive(Clone, Debug)]
pub struct Me(Arc<std::sync::Mutex<bool>>);

impl Me {
    /// The site knows it.
    pub fn known() -> Me {
        Me(Arc::new(std::sync::Mutex::new(true)))
    }

    /// The site does not know it yet, and the failure was said.
    pub fn unread() -> Me {
        Me(Arc::new(std::sync::Mutex::new(false)))
    }

    /// Whether the site knows it.
    pub fn is_known(&self) -> bool {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn set_known(&self) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    }
}

/// At the start of a sync: asks `q`'s site for the App's bot account with
/// `Identity::me` under `WORKSHOP_SYNC` while it does not know it, so the
/// site learns its id. Nothing is asked once it is known. A read that fails
/// again is quiet (the first failure was said at the start); the line to
/// say once when it reads is the answer.
pub async fn ask_me(q: &QueueSite) -> Option<String> {
    if q.me.is_known() {
        return None;
    }
    let me = ports::blocking(&q.site, WORKSHOP_SYNC, |h| {
        h.identity(&Actor::Ours(tehas_ports::Scope::Read))?.me()
    })
    .await;
    // The site learns the id from this read; an answer that is not the
    // factory's own account is no read of it.
    match me {
        Ok(a) if a.kind == tehas_ports::AccountKind::Ours => {
            q.me.set_known();
            Some(
                "the App's bot account was read: its own account counts as the App's again"
                    .to_owned(),
            )
        }
        _ => None,
    }
}

impl fmt::Debug for QueueSite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("QueueSite(..)")
    }
}

/// The open work of `q`'s project as the queue asks it: kept while younger
/// than `max_age` seconds when the site keeps reads, else read now. One pass
/// of `ports::blocking` under `WORKSHOP_SYNC`. With it, when its read began,
/// in Unix seconds: a kept read's own time, never the time it was taken
/// again, so what is shown from it is dated by the read.
pub async fn open_work(q: &QueueSite, max_age: i64) -> Result<(Arc<OpenWork>, i64), Outcome> {
    let kept = q.kept.clone();
    let asked = net::now();
    ports::blocking(&q.site, WORKSHOP_SYNC, move |h| match kept {
        Some(k) => {
            let (work, at) = k.open_work(
                &QUEUE_ACTOR,
                h.caller(),
                &queue_ask(),
                open_bound(),
                max_age,
            )?;
            Ok((work, at.unwrap_or(asked)))
        }
        None => Ok((
            Arc::new(
                h.board(&QUEUE_ACTOR)?
                    .open_work(&queue_ask(), open_bound())?,
            ),
            asked,
        )),
    })
    .await
}

/// A failed read in a plain clause for the log and the tab: never GitHub's
/// words. A spent budget reads as `github_client::limit`'s, so a loop's
/// `Notice` says the hold once.
pub fn outcome_says(what: &str, o: &Outcome) -> String {
    match o {
        Outcome::Spent { until, .. } => {
            format!("{what}: {}", github_client::limit::spent(until.secs()))
        }
        Outcome::Unavailable { .. } => format!("{what}: GitHub could not be reached"),
        Outcome::SignedOut => format!("{what}: GitHub no longer takes the App's token"),
        Outcome::Forbidden => format!("{what}: GitHub does not allow it"),
        Outcome::NotFound => format!("{what}: GitHub has no such project"),
        Outcome::Unread(Unread::Cut) => format!("{what}: more than the read takes"),
        Outcome::Unread(_) => format!("{what}: GitHub's answer could not be read"),
        Outcome::Conflict(_) => format!("{what}: it changed meanwhile"),
        Outcome::Refused(_) => format!("{what}: GitHub refused it"),
    }
}

/// The number of a ticket of this project; None for another tracker's.
pub fn number_of(key: &TicketKey) -> Option<u64> {
    match key {
        TicketKey::Number(n) => Some(n.get()),
        _ => None,
    }
}

fn number(item: &WorkItem) -> Option<u64> {
    number_of(&item.ticket.digest.key)
}

fn is_open(item: &WorkItem) -> bool {
    item.ticket.digest.state == TicketState::Open
}

/// The labels of a set of marks, by name, as the adapter's words spell
/// them; a mark with no word is left out.
fn labels_of_marks(marks: &[Mark]) -> BTreeSet<String> {
    marks
        .iter()
        .map(legacy::label_of)
        .filter(|l| !l.is_empty())
        .collect()
}

/// The labels of a ticket, by name.
pub fn labels_of(item: &WorkItem) -> BTreeSet<String> {
    labels_of_marks(&item.ticket.digest.marks)
}

fn carries(item: &WorkItem, label: &str) -> bool {
    item.ticket.digest.marks.contains(&legacy::mark_of(label))
}

/// How many events of `kind` a ticket's history holds.
fn events_of(item: &WorkItem, kind: HappenedKind) -> usize {
    item.ticket
        .history
        .items
        .iter()
        .filter(|e| e.what.kind() == kind)
        .count()
}

/// Whether the window of `kind` of [`QUEUE_HISTORY`] may be cut for this
/// ticket: the history says it held more, and that kind's window is full.
/// A window of another kind that held more cuts none of these.
fn window_full(item: &WorkItem, kind: HappenedKind) -> bool {
    let size = QUEUE_HISTORY
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or(0, |(_, w)| match w {
            Window::Last(n) => usize::try_from(n.get()).unwrap_or(usize::MAX),
            Window::Whole(b) => usize::try_from(b.get()).unwrap_or(usize::MAX),
        });
    item.ticket.history.more && events_of(item, kind) >= size
}

/// The time of the oldest event of each window of [`QUEUE_HISTORY`] that is
/// full for this ticket ([`window_full`]), one a window: an event of that
/// window's kind older than it may be missing. A full window none of whose
/// events is dated may be missing anything, so it counts as cut now.
pub fn cut_windows(item: &WorkItem) -> Vec<i64> {
    QUEUE_HISTORY
        .iter()
        .filter(|(kind, _)| window_full(item, *kind))
        .map(|(kind, _)| {
            item.ticket
                .history
                .items
                .iter()
                .filter(|e| e.what.kind() == *kind)
                .filter_map(|e| Some(e.at?.secs()))
                .min()
                .unwrap_or(i64::MAX)
        })
        .collect()
}

/// Whether a ticket's label history may be cut: either window of
/// [`QUEUE_HISTORY`] is full (the lead's ruling 3 of slice 18). Then a fact
/// older than the window reads unknown for that ticket.
pub fn history_cut(item: &WorkItem) -> bool {
    window_full(item, HappenedKind::Marked) || window_full(item, HappenedKind::Unmarked)
}

/// The `#N` of a body's list items, in order.
fn list_items(body: &str) -> Vec<u64> {
    body.lines()
        .filter(|line| {
            let t = line.trim_start();
            if t.starts_with("- ") || t.starts_with("* ") {
                return true;
            }
            let digits = t.bytes().take_while(u8::is_ascii_digit).count();
            digits > 0 && t[digits..].starts_with(". ")
        })
        .flat_map(|line| {
            line.split('#').skip(1).filter_map(|s| {
                let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
                s[..end].parse::<u64>().ok().filter(|n| *n > 0)
            })
        })
        .collect()
}

fn unique(numbers: Vec<u64>) -> Vec<u64> {
    let mut seen = BTreeSet::new();
    numbers.into_iter().filter(|n| seen.insert(*n)).collect()
}

/// The numbers of a ticket's sub-tickets of this project, in order.
fn sub_tickets(item: &WorkItem) -> Vec<u64> {
    item.ticket
        .parts
        .iter()
        .filter_map(|p| match &p.key {
            Ref::Here(key) => number_of(key),
            Ref::Elsewhere { .. } => None,
        })
        .collect()
}

/// An epic's parts in order, by the rule the adapter's `chain` uses: its
/// sub-issues, else the numbers of its last blocked marker, else the `#N`
/// of its text's list items. As in `chain`, a marker by any account gives
/// the parts: this is the epic's shape, not a hold.
pub fn parts(epic: &WorkItem) -> Vec<u64> {
    let sub = sub_tickets(epic);
    if !sub.is_empty() {
        return unique(sub);
    }
    // A marker that does not read gives no parts, as none does: the list is
    // never cut to what reads.
    let texts = epic
        .ticket_comments()
        .items
        .iter()
        .map(|c| c.markers.as_slice());
    if let Says::On(mark) = last_marker(texts) {
        return unique(mark);
    }
    unique(list_items(&epic.ticket.text))
}

/// The change of the ticket's own cycle, when it is stuck by the title
/// rule. The marks decide, not the title, which lags until the next pass or
/// poll has written it.
fn stuck_pull(item: &WorkItem) -> Option<u64> {
    let n = number(item)?;
    let labels = labels_of(item);
    let issue: BTreeSet<&str> = labels.iter().map(String::as_str).collect();
    item.changes
        .items
        .iter()
        .filter(|c| pull::issue_of(c.head.as_str()) == Some(n))
        .find(|c| {
            let theirs = labels_of_marks(&c.marks);
            let pull: BTreeSet<&str> = theirs.iter().map(String::as_str).collect();
            pull::mark(&issue, &pull) == PullMark::Halt
        })
        .map(|c| c.no.get())
}

/// Where one open ticket stands for the queue. `repo` is the factory's
/// `owner/name`, which a link's blocker is named in; `reserved` is
/// `MW_RESERVED`; `open` the open tickets, which a marker's blocker must be
/// among to hold; `markers` the accounts whose blocked marker tehas counts
/// (its allowed labellers and the millwright). `tehas:running` alone says
/// it runs: see [`state_live`] for the reading against the factory's cycles.
pub fn state(
    item: &WorkItem,
    repo: &str,
    reserved: &BTreeSet<u64>,
    open: &BTreeSet<u64>,
    markers: &BTreeSet<String>,
) -> State {
    state_live(item, repo, reserved, open, markers, None)
}

/// The cycles a `factory_status` answer names, and when the health file
/// they come from was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Live {
    /// The issues its cycles name (`StatusAnswer::cycle_issues`).
    pub issues: BTreeSet<u64>,
    /// Its `time`, in seconds since the epoch.
    pub at: i64,
}

/// How long before a status's `time` a `tehas:running` may have been put
/// on and its cycle still be missing from the status: one poll of the
/// dispatcher, which marks an issue before it starts the cycle.
pub const RUNNING_SLACK: i64 = 120;

impl Live {
    /// The live cycles of a `factory_status` answer, or none when it cannot
    /// say for every cycle or its `time` does not read: then the label
    /// decides.
    pub fn of(status: &StatusAnswer) -> Option<Live> {
        let issues = status.cycle_issues()?;
        let at = status.time().and_then(epoch_of)?;
        Some(Live {
            issues,
            at: i64::try_from(at).ok()?,
        })
    }

    /// Whether `tehas:running` on `item` belongs to a cycle: one the status
    /// names, or one that started too lately for the status to name it. A
    /// mark whose putting on is not among the events read counts as a
    /// cycle's.
    fn runs(&self, item: &WorkItem, number: u64) -> bool {
        if self.issues.contains(&number) {
            return true;
        }
        let added = label_events(item)
            .into_iter()
            .filter(|e| e.added && e.label == RUNNING)
            .map(|e| e.at)
            .max();
        added.is_none_or(|t| t >= self.at - RUNNING_SLACK)
    }
}

/// A ticket's "blocked by" links as the queue reads them: whole, since the
/// board answers a ticket whose blockers it cannot give whole as
/// `Unread(Cut)`. A link to another project is named by that project, and
/// no number of it is read: it holds, and is never one of `repo`'s.
fn linked(item: &WorkItem, repo: &str) -> Linked {
    Linked {
        links: item
            .ticket
            .blockers
            .iter()
            .map(|b| {
                let open = Some(b.state == BlockerState::Open);
                match &b.on {
                    Ref::Here(on) => Link {
                        number: match on {
                            PortItem::Ticket(key) => number_of(key),
                            PortItem::Change(no) => Some(no.get()),
                        },
                        open,
                        repo: Some(repo.to_owned()),
                    },
                    Ref::Elsewhere { project, .. } => Link {
                        number: Some(0),
                        open,
                        repo: Some(format!("elsewhere:{}", project.as_str())),
                    },
                }
            })
            .collect(),
        whole: true,
    }
}

/// The links of a ticket as the field writer reads them (`fields`).
pub fn links_of(item: &WorkItem, repo: &str) -> Vec<Link> {
    linked(item, repo).links
}

/// Each note of a ticket as a hold reads it: its author, its editor and
/// its markers.
fn notes(item: &WorkItem) -> Vec<Note> {
    item.ticket_comments()
        .items
        .iter()
        .map(|c| Note {
            author: c.author.as_ref().map(|a| a.login.as_str().to_owned()),
            edited: c.editor.is_some(),
            editor: c.editor.as_ref().map(|a| a.login.as_str().to_owned()),
            markers: c.markers.clone(),
        })
        .collect()
}

/// [`state`], with `live` the factory's cycles now ([`Live::of`]). A
/// ticket marked `tehas:running` that no cycle names, and that was marked
/// before the status was written, is read by its other marks, so a mark a
/// finished cycle left behind does not keep a startable ticket out of the
/// line (#1094). A cycle that started after the status was written is in
/// no list yet (tehas `host/docs/mcp-server.md`), so a mark put on since
/// keeps the ticket running. With `live` none the mark decides, as the
/// status could not say.
pub fn state_live(
    item: &WorkItem,
    repo: &str,
    reserved: &BTreeSet<u64>,
    open: &BTreeSet<u64>,
    markers: &BTreeSet<String>,
    live: Option<&Live>,
) -> State {
    let number = number(item).unwrap_or(0);
    let marks = &item.ticket.digest.marks;
    let in_review = !item.changes.items.is_empty();
    if let Some(pull) = stuck_pull(item) {
        return State::Stuck(pull);
    }
    // A reservation is a person's choice and says more than the pull
    // request does, so it wins.
    if reserved.contains(&number) {
        return State::Held;
    }
    // Before the pull request and the cross-project hold, which the ticket
    // page does not read (`ticket::phase_of`): a plugin's phase may be the
    // one that reviews the pull request.
    if let Some(p) = ticket::phase_of(marks) {
        return State::Phase(p.to_owned());
    }
    if in_review {
        return State::InReview;
    }
    if carries(item, RUNNING) && live.is_none_or(|l| l.runs(item, number)) {
        return State::Running;
    }
    if carries(item, PLANNING) {
        return State::Planning;
    }
    // Industry's cross-project hold, which moved here with the factory's
    // improvement loop: such a finding is held as one in review is, never
    // marked to start.
    if ticket::industry::held(|m| marks.contains(m)) {
        return State::Held;
    }
    // As the dispatcher reads it, links before the mark: a link to an open
    // issue holds whatever the marks (`links_ok`). A link the queue cannot
    // name still holds.
    let (mut on, link_unnamed) = links(&linked(item, repo), repo).split();
    // The mark holds, and only a marker tehas counts says on what. Without
    // one, tehas holds the ticket all the same.
    let mut marker_says = None;
    if carries(item, BLOCKED) {
        match held_by(&notes(item), &item.ticket.markers, markers) {
            Held::Unnamed(why) => marker_says = Some(State::Unnamed(why)),
            // tehas holds it, and it waits on a person to mend the marker,
            // not on other issues.
            Held::Unreadable => marker_says = Some(State::Unreadable),
            Held::On(by) => on.extend(by.into_iter().filter(|b| open.contains(b))),
        }
    }
    on.sort_unstable();
    on.dedup();
    // What is named comes first, so a person sees the issues to close.
    if !on.is_empty() {
        return State::Waits(on);
    }
    if link_unnamed {
        return State::Unnamed(Unnamed::Linked);
    }
    if let Some(held) = marker_says {
        return held;
    }
    if ticket::label::starts(|m| marks.contains(m)) {
        State::CanStart
    } else {
        State::NeedsApproval
    }
}

fn title(item: &WorkItem) -> String {
    item.ticket.digest.title.clone()
}

/// Whether a ticket has sub-tickets in the read: one shape of an epic, the
/// one the chain reads its parts from. `is_epic` asks it beside the mark.
pub fn has_sub_issues(item: &WorkItem) -> bool {
    !item.ticket.parts.is_empty()
}

/// What the read of `item` says of its `epic` mark, for
/// [`queue::epic::to_label`]. A history either of whose windows may be cut
/// is not whole.
pub fn epic_read(item: &WorkItem) -> queue::epic::Read<'_> {
    let epic = legacy::mark_of(EPIC);
    let events = item
        .ticket
        .history
        .items
        .iter()
        .filter(|e| matches!(&e.what, Happened::Marked(m) | Happened::Unmarked(m) if *m == epic))
        .count();
    queue::epic::Read {
        title: &item.ticket.digest.title,
        labelled: carries(item, EPIC),
        events,
        whole: !history_cut(item),
    }
}

/// Whether industry marks this open ticket `epic` now.
pub fn epic_to_label(item: &WorkItem) -> bool {
    is_open(item) && queue::epic::to_label(&epic_read(item))
}

/// Whether a ticket is an epic: sub-tickets, the mark `epic`, or a title
/// that industry marks `epic` on this sync. The one rule behind the chain:
/// the queue's `view` and the achievements panel both ask it, so the same
/// ticket cannot read as an epic to one and as two loose items to the
/// other. A ticket being marked is an epic already, so none of its parts
/// starts on its own in the sync that writes the mark.
pub fn is_epic(item: &WorkItem) -> bool {
    has_sub_issues(item) || carries(item, EPIC) || epic_to_label(item)
}

/// The queue's view of a factory's open tickets. An epic is an open ticket
/// with sub-tickets or the mark `epic`; a part of an open epic is in that
/// epic (the lowest numbered, when two name it); every other open ticket is
/// loose. Each state is read by [`state`].
pub fn view(
    items: &[WorkItem],
    repo: &str,
    reserved: &BTreeSet<u64>,
    markers: &BTreeSet<String>,
) -> View {
    view_live(items, repo, reserved, markers, None, &BTreeSet::new())
}

/// [`view`], each state read by [`state_live`] against `live`. `unread`
/// are open tickets whose read failed: none of them is in the view, and a
/// marker that names one still holds, as on an open ticket.
pub fn view_live(
    items: &[WorkItem],
    repo: &str,
    reserved: &BTreeSet<u64>,
    markers: &BTreeSet<String>,
    live: Option<&Live>,
    unread: &BTreeSet<u64>,
) -> View {
    let mut by_number: BTreeMap<u64, &WorkItem> = BTreeMap::new();
    for i in items {
        if let Some(n) = number(i)
            && is_open(i)
        {
            by_number.insert(n, i);
        }
    }
    let placed_open: BTreeSet<u64> = by_number.keys().copied().collect();
    let open: BTreeSet<u64> = placed_open.union(unread).copied().collect();
    let epic_numbers: BTreeSet<u64> = by_number
        .iter()
        .filter(|(_, i)| is_epic(i))
        .map(|(n, _)| *n)
        .collect();

    let item = |n: u64| Item {
        issue: n,
        title: title(by_number[&n]),
        state: state_live(by_number[&n], repo, reserved, &open, markers, live),
    };
    let mut placed = BTreeSet::new();
    let mut epics = BTreeMap::new();
    for &e in &epic_numbers {
        let parts = parts(by_number[&e])
            .into_iter()
            .filter(|p| placed_open.contains(p) && !epic_numbers.contains(p) && placed.insert(*p))
            .map(item)
            .collect();
        epics.insert(
            e,
            Epic {
                epic: e,
                title: title(by_number[&e]),
                parts,
            },
        );
    }
    let loose = placed_open
        .iter()
        .filter(|n| !epic_numbers.contains(n) && !placed.contains(n))
        .map(|&n| (n, item(n)))
        .collect();
    let releases = by_number
        .iter()
        .filter_map(|(&n, i)| Some((n, release(i)?)))
        .collect();
    let working = by_number
        .iter()
        .filter(|(_, i)| cycle_works(i))
        .map(|(&n, _)| n)
        .collect();
    let refreshing = by_number
        .iter()
        .filter_map(|(&n, i)| {
            let refreshing = legacy::mark_of(REFRESHING);
            let pr = i
                .changes
                .items
                .iter()
                .find(|c| c.marks.contains(&refreshing))?;
            Some((n, pr.no.get()))
        })
        .collect();
    View {
        epics,
        loose,
        releases,
        working,
        refreshing,
    }
}

/// Puts on `view` each ticket whose open change is among `asked`, the pull
/// requests industry asked a refresh of and the factory took
/// (`wire::refreshes::Ask::pending`), so the overlap hold counts it as
/// running (#824).
pub fn refreshes_asked(view: &mut View, items: &[WorkItem], asked: &BTreeSet<u64>) {
    for i in items {
        let Some(n) = number(i) else {
            continue;
        };
        if let Some(pr) = i
            .changes
            .items
            .iter()
            .map(|c| c.no.get())
            .find(|pr| asked.contains(pr))
        {
            view.refreshing.entry(n).or_insert(pr);
        }
    }
}

/// Whether a cycle works on the ticket now, as its marks and its open
/// changes' say ([`PullMark::Wip`]): for the overlap hold, which `state`
/// alone misses on a ticket in review.
fn cycle_works(item: &WorkItem) -> bool {
    let labels = labels_of(item);
    let issue: BTreeSet<&str> = labels.iter().map(String::as_str).collect();
    carries(item, RUNNING)
        || item.changes.items.iter().any(|c| {
            let theirs = labels_of_marks(&c.marks);
            let pull: BTreeSet<&str> = theirs.iter().map(String::as_str).collect();
            pull::mark(&issue, &pull) == PullMark::Wip
        })
}

/// The open target a ticket is in: its title, due time and the milestone
/// number the adapter reads out of its id. A closed one, or one whose
/// openness the read does not say, counts as none.
fn open_target(item: &WorkItem) -> Option<&tehas_ports::TargetName> {
    item.ticket
        .digest
        .target
        .as_ref()
        .filter(|t| t.open == Some(true))
}

/// The version of the open industry milestone a ticket is in. Any other
/// milestone, and a closed one, counts as none, so a project's own
/// milestones never move its queue.
fn release(item: &WorkItem) -> Option<queue::milestone::Version> {
    queue::milestone::parse_title(&open_target(item)?.title).map(|(v, _)| v)
}

/// Each open ticket's release as the queue ranks it, by who keeps the
/// factory's milestones: none for a factory without releases; the version
/// of an open industry milestone when industry keeps them ([`view`] reads
/// it so); and the rank of an open milestone a person keeps by hand
/// (`queue::milestone::hand_rank`).
pub fn releases(
    items: &[WorkItem],
    mode: settings::Milestones,
) -> BTreeMap<u64, queue::milestone::Version> {
    items
        .iter()
        .filter(|i| is_open(i))
        .filter_map(|i| {
            let n = number(i)?;
            let v = match mode {
                settings::Milestones::None => None,
                settings::Milestones::Industry => release(i),
                settings::Milestones::Hand => hand_release(i),
            }?;
            Some((n, v))
        })
        .collect()
}

/// The rank of the open milestone a ticket is in, when a person keeps the
/// milestones by hand. A closed one counts as none. Its number, the rank's
/// last tie-break, is the adapter's reading of the target's id.
fn hand_release(item: &WorkItem) -> Option<queue::milestone::Version> {
    let t = open_target(item)?;
    Some(queue::milestone::hand_rank(
        &t.title,
        t.due.map(|d| d.secs()),
        ports::milestone_of(&t.id)?,
    ))
}

/// A ticket's creation, in seconds since the epoch.
pub fn created(item: &WorkItem) -> i64 {
    item.ticket.digest.created.secs()
}

/// A ticket's label events, as its history gives them: each mark put on or
/// taken off with a time, by its label. An event with no time, or of a mark
/// with no label, is left out.
pub fn label_events(item: &WorkItem) -> Vec<LabelEvent> {
    item.ticket
        .history
        .items
        .iter()
        .filter_map(|e| {
            let (mark, added) = match &e.what {
                Happened::Marked(m) => (m, true),
                Happened::Unmarked(m) => (m, false),
                _ => return None,
            };
            let label = legacy::label_of(mark);
            if label.is_empty() {
                return None;
            }
            Some(LabelEvent {
                at: e.at?.secs(),
                label,
                added,
                actor: e.by.clone(),
            })
        })
        .collect()
}

/// A ticket's live hold and when its comment was posted: its hold
/// comments, as `queue::ticket::hold_live` reads them, against the newest
/// `tehas:ready` put on in its history. A hold comment someone other than
/// its author edited holds nothing, as a blocked marker edited by another
/// account does not.
pub fn hold_of(item: &WorkItem) -> Option<(Hold, i64)> {
    fn login(a: Option<&Account>) -> Option<&str> {
        a.map(|a| a.login.as_str())
    }
    let said: Vec<Said<'_>> = item
        .ticket_comments()
        .items
        .iter()
        .filter(|c| {
            c.editor.is_none()
                || login(c.editor.as_ref())
                    .zip(login(c.author.as_ref()))
                    .is_some_and(|(e, a)| queue::login::same_login(e, a))
        })
        .filter_map(|c| {
            Some(Said {
                at: u64::try_from(c.created.secs()).ok()?,
                author: login(c.author.as_ref())?,
                markers: &c.markers,
                body: &c.body,
            })
        })
        .collect();
    let ready_at = label_events(item)
        .iter()
        .filter(|e| e.added && e.label == READY)
        .map(|e| e.at)
        .max()
        .and_then(|t| u64::try_from(t).ok());
    let hold = ticket::hold_live(&said, ready_at)?;
    let posted = said
        .iter()
        .filter(|c| c.author == hold.by && ticket::is_hold(c.markers))
        .map(|c| c.at)
        .max()
        .and_then(|t| i64::try_from(t).ok())?;
    Some((hold, posted))
}

/// What a sync reads of each open ticket for a managed factory's ticket
/// state: its labels, label events, live hold, and what it waits on as
/// `view` says; and where its label history may be cut
/// ([`cut_windows`]), when a fact older than a window reads unknown.
pub fn ticket_reads(items: &[WorkItem], view: &View) -> Vec<Read> {
    items
        .iter()
        .filter(|i| is_open(i))
        .filter_map(|i| {
            let n = number(i)?;
            let events = label_events(i);
            let hold = hold_of(i);
            let waits = match view.state(n) {
                Some(State::Waits(on)) => on.clone(),
                _ => Vec::new(),
            };
            let unnamed = crate::ticket_chat::unnamed_of(view, n);
            let mut read = Read::new(n, labels_of(i), events, waits, unnamed, hold);
            read.cut = cut_windows(i);
            Some(read)
        })
        .collect()
}

/// The `owner/name` of a GitHub remote, as `git remote get-url` prints it:
/// `https://github.com/owner/name(.git)` or `git@github.com:owner/name(.git)`.
/// None for any other remote.
pub fn repo_of_remote(url: &str) -> Option<String> {
    let url = url.trim();
    let path = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("git@github.com:"))?;
    let path = path.strip_suffix(".git").unwrap_or(path);
    split_repo(path).ok().map(|_| path.to_owned())
}

/// One page of a connection, as the answer gave it: its nodes, whether it
/// says there is another, and the cursor of that page.
struct Page {
    nodes: Vec<Value>,
    more: bool,
    cursor: Option<String>,
}

/// The nodes of a GraphQL connection, none when it is missing.
fn nodes(v: &Value) -> impl Iterator<Item = &Value> {
    v["nodes"].as_array().into_iter().flatten()
}

/// A GitHub time, `YYYY-MM-DDTHH:MM:SSZ`, of seconds since the epoch: the
/// form `since` takes, and the form [`epoch_of`] reads back. None for a
/// second no UTC date names.
fn github_stamp(seconds: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(seconds, 0).map(|t| t.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// What a token for the wizard may do: read the code, the issues and the
/// repository's metadata, and nothing else.
pub fn wizard_permissions() -> BTreeMap<String, String> {
    [
        ("contents", "read"),
        ("issues", "read"),
        ("metadata", "read"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect()
}

/// GitHub as the one App of the industry, for what is not on tehas's ports
/// yet: the milestones, the wizard's token and the sign-in. The epics the
/// milestones read come from the board, through each factory's
/// [`QueueSite`].
pub struct Gh {
    client: Client,
    queues: BTreeMap<String, QueueSite>,
}

// The client leaves out the key and the token, so a log line of a Gh holds
// neither (rule 5).
impl fmt::Debug for Gh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gh").field("client", &self.client).finish()
    }
}

impl Gh {
    pub fn new(app: App) -> Gh {
        Gh::of(Client::new(AGENT, app))
    }

    fn of(client: Client) -> Gh {
        Gh {
            client,
            queues: BTreeMap::new(),
        }
    }

    /// The same App with each factory's queue site, by its repository
    /// (`owner/name`), which the milestones read the epics through.
    pub fn with_queues(mut self, queues: BTreeMap<String, QueueSite>) -> Gh {
        self.queues = queues;
        self
    }

    /// The same App for a host LLM agent over `repos` (`owner/name`): its own
    /// reads and writes use the tokens of [`agent_scope`], never a wider one.
    pub fn as_agent(self, repos: &[String]) -> Gh {
        let queues = self.queues;
        Gh::of(self.client.as_agent(repos)).with_queues(queues)
    }

    /// The token of this `Gh`'s own work on `repo`: narrowed when it is an
    /// agent's, else the installation's whole.
    async fn act_token(&self, repo: &str) -> Result<String, String> {
        self.client.act_token(repo).await
    }

    /// The same App against another API root, such as a test's fake.
    pub fn with_api(self, api: &str) -> Gh {
        let queues = self.queues;
        Gh::of(self.client.with_api(api)).with_queues(queues)
    }

    /// The epics among `repo`'s open tickets, from a read of the open work
    /// at most `max_age` seconds old (0: read now).
    async fn epics_read(
        &self,
        repo: &str,
        max_age: i64,
    ) -> Result<Vec<crate::milestones::Epic>, String> {
        let q = self
            .queues
            .iter()
            .find(|(r, _)| r.eq_ignore_ascii_case(repo))
            .map(|(_, q)| q)
            .ok_or_else(|| format!("{repo} has no queue site to read its epics through"))?;
        let (work, _) = open_work(q, max_age)
            .await
            .map_err(|o| outcome_says("the epics' read", &o))?;
        epics_of(&work)
    }

    /// A token of the App's installation on `repo`'s owner (`owner/name`),
    /// narrowed to `scope` when given. Kept per owner and scope until five
    /// minutes before it expires.
    pub async fn token_for(&self, repo: &str, scope: Option<&Scope>) -> Result<String, String> {
        self.client.token_for(repo, scope).await
    }

    /// The login the App acts under, `<slug>[bot]`.
    pub async fn login(&self) -> Result<String, String> {
        self.client.login().await
    }

    /// A token for the ticket wizard (spec `2026-11-06-ticket-wizard.md`,
    /// "Private repositories"): for `repo` alone, and able only to read. The
    /// App may write, so the token is narrowed where the key is: the wizard
    /// never holds the key. Gives the token, GitHub's `expires_at` and that
    /// time in seconds.
    pub async fn read_token(&self, repo: &str) -> Result<(String, String, u64), String> {
        let t = self
            .client
            .narrowed_token(repo, wizard_permissions())
            .await
            .map_err(|e| format!("the wizard's token for {repo}: {e}"))?;
        Ok((t.value, t.at, t.expires))
    }

    /// A person's user token for the `code` GitHub's sign-in gave, through
    /// the App's web flow at `web` (`https://github.com`). The secret goes in
    /// the body only, and no error names it or the code.
    pub async fn user_token(
        &self,
        web: &str,
        client_id: &str,
        client_secret: &str,
        code: &str,
    ) -> Result<String, String> {
        let url = format!("{}/login/oauth/access_token", web.trim_end_matches('/'));
        let body = json!({"client_id": client_id, "client_secret": client_secret, "code": code});
        let req = self
            .client
            .request(Method::POST, &url)
            .header("content-type", "application/json")
            .body(Bytes::from(body.to_string()).into())
            .map_err(|_| "the sign-in request could not be made".to_owned())?;
        let (status, answer) = self.client.send(req, "the sign-in").await?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to the sign-in"));
        }
        let v: Value = serde_json::from_slice(&answer)
            .map_err(|_| "GitHub's answer to the sign-in could not be read".to_owned())?;
        if let Some(e) = v["error"].as_str() {
            // GitHub's error is a code such as bad_verification_code.
            let e: String = e
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .take(64)
                .collect();
            return Err(format!("GitHub refused the sign-in: {e}"));
        }
        v["access_token"]
            .as_str()
            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()))
            .map(str::to_owned)
            .ok_or_else(|| "GitHub's answer to the sign-in has no token".to_owned())
    }

    /// The login of the person whose user token `token` is.
    pub async fn user_login(&self, token: &str) -> Result<String, String> {
        let url = format!("{}/user", self.client.api());
        let (status, body) = self.client.ask(Method::GET, &url, token, None).await?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to who signed in"));
        }
        let v: Value = serde_json::from_slice(&body)
            .map_err(|_| "GitHub's answer of who signed in could not be read".to_owned())?;
        v["login"]
            .as_str()
            .filter(|l| queue::login::is_login(l))
            .map(str::to_owned)
            .ok_or_else(|| "GitHub's answer of who signed in has no login".to_owned())
    }

    /// Whether `login` may write to `repo`, as its collaborator permission
    /// says, read as the App: the millwright takes only such a person's
    /// comment as the answer to its ask (millwright's `facts.rs`).
    pub async fn can_write(&self, repo: &str, login: &str) -> Result<bool, String> {
        split_repo(repo)?;
        if !queue::login::is_login(login) {
            return Ok(false);
        }
        let token = self.act_token(repo).await?;
        let url = format!(
            "{}/repos/{repo}/collaborators/{login}/permission",
            self.client.api()
        );
        let (status, body) = self.client.ask(Method::GET, &url, &token, None).await?;
        match status {
            200 => {
                let v: Value = serde_json::from_slice(&body)
                    .map_err(|_| "GitHub's answer of a permission could not be read")?;
                Ok(matches!(v["permission"].as_str(), Some("admin" | "write")))
            }
            // Not a collaborator, or an account GitHub does not know.
            404 => Ok(false),
            s => Err(format!(
                "GitHub answered {s} to a collaborator's permission"
            )),
        }
    }

    /// One REST call as the person whose user token `token` is: the status
    /// and the JSON of the answer, `null` when it has none. `path` starts at
    /// `/repos/`, so the token is never in it. For the wizard's reads and
    /// writes, which GitHub shows as the person's own.
    pub async fn as_person(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value), String> {
        if !path.starts_with("/repos/") {
            return Err(format!("{path:?} is not a repository path"));
        }
        let url = format!("{}{path}", self.client.api());
        let (status, bytes) = self.client.ask(method, &url, token, body).await?;
        Ok((
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }

    /// One page of a GraphQL connection: the ask, its status, its JSON, the
    /// `nodes` of `repository`'s connection and its `pageInfo`. Every
    /// connection read of this module asks through here, so a page that is
    /// refused says so the same way whatever asked for it, and the ceiling on
    /// pages is a property of the reader rather than of the one call site that
    /// remembered to ask. `name` names the query in a reason; a reason never
    /// holds the request, so none of them can carry a token.
    async fn graphql_page(
        &self,
        token: &str,
        query: Value,
        name: &str,
        field: &str,
    ) -> Result<Page, String> {
        let url = format!("{}/graphql", self.client.api());
        let (status, body) = self
            .client
            .ask_named(name, Method::POST, &url, token, Some(query))
            .await
            .map_err(|e| format!("the {name}: {e}"))?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to the {name}"));
        }
        let v: Value = serde_json::from_slice(&body)
            .map_err(|_| format!("GitHub's answer to the {name} could not be read"))?;
        if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
            let why = e["message"].as_str().unwrap_or("no message");
            return Err(format!("the {name} failed: {why}"));
        }
        let issues = &v["data"]["repository"][field];
        Ok(Page {
            // Moved out of the answer, not cloned out of a page kept alive
            // beside it: a page's bodies are the biggest thing the achievements
            // read holds, and a pass keeps them once.
            nodes: issues["nodes"]
                .as_array()
                .cloned()
                .ok_or_else(|| format!("the {name} gave no {field}"))?,
            more: issues["pageInfo"]["hasNextPage"].as_bool() == Some(true),
            // `endCursor` must be a string to be asked with again: a page that
            // says there is another and hands back `null`, or a number, names
            // no page this read can go to.
            cursor: match &issues["pageInfo"]["endCursor"] {
                Value::String(c) => Some(c.clone()),
                Value::Null => None,
                _ => return Err(format!("the {name} gave a cursor that is not text")),
            },
        })
    }

    /// The nodes of one connection, every page of it, bounded by `pages_max`;
    /// `unique` says whether an issue already read is asked for again. Both
    /// reads page from `hasNextPage`/`endCursor`, which the answer supplies,
    /// so without this an answer that repeats - a proxy replaying one page, a
    /// GitHub edge holding a stale payload, a caller's own bug - keeps the
    /// task that runs it asking forever. `pages_max` is this side's own count
    /// of pages, so the ceiling is a property of paging a connection here and
    /// not of whichever reader remembered to ask for it.
    pub(crate) async fn connection(
        &self,
        token: &str,
        query: impl Fn(Value) -> Value,
        name: &str,
        pages_max: usize,
        unique: bool,
    ) -> Result<Vec<Value>, String> {
        self.connection_of("issues", token, query, name, pages_max, unique)
            .await
    }

    /// [`Gh::connection`] of the repository's connection `field`.
    async fn connection_of(
        &self,
        field: &str,
        token: &str,
        query: impl Fn(Value) -> Value,
        name: &str,
        pages_max: usize,
        unique: bool,
    ) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        // The cursors already asked for, and the numbers already kept: an edge
        // can serve the same node twice, which a cursor guard does not catch.
        // Only the achievements read dedupes: it reads a bounded window and a
        // repeat there is a fault, while the queue's read is told to take what
        // it is given.
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut kept: BTreeSet<u64> = BTreeSet::new();
        let mut after = Value::Null;
        for pages in 1..=pages_max {
            let page = self.graphql_page(token, query(after), name, field).await?;
            out.extend(page.nodes.into_iter().filter(|n| {
                if !unique {
                    return true;
                }
                match n["number"].as_u64() {
                    // A node with no number is not one this read can name, so
                    // it is kept as it came rather than dropped for a field a
                    // card does not read.
                    None => true,
                    Some(number) => kept.insert(number),
                }
            }));
            if !page.more {
                return Ok(out);
            }
            // The cursor is asked for before the page bound is reported, so a
            // reason never says "too many pages" of a read stuck on one page.
            let next = match page.cursor {
                Some(c) if seen.insert(c.clone()) => c,
                Some(_) => return Err(format!("the {name} repeated its page")),
                None => return Err(format!("the {name} gave no next page")),
            };
            if pages == pages_max {
                return Err(format!("the {name} gave more than {pages_max} pages"));
            }
            after = Value::from(next);
        }
        unreachable!("the page bound returns")
    }
}

/// `s` as one part of a URL path: anything but a letter, a digit or `-._~/`
/// is percent-encoded.
fn path_part(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

impl Gh {
    /// Whether the branch `branch` (already a path part) holds a bump
    /// industry made: its head is one commit titled as the bump, on a parent
    /// the default branch holds. Anything else is a person's branch.
    async fn is_bump(
        &self,
        token: &str,
        repo: &str,
        default: &str,
        branch: &str,
        bump: &crate::milestones::Bump,
    ) -> Result<bool, String> {
        let head = self
            .client
            .call(
                token,
                Method::GET,
                &format!("/repos/{repo}/git/ref/heads/{branch}"),
                None,
                &[200],
                "the bump branch",
            )
            .await?;
        let sha = parse(&head, "branch", |v| {
            v["object"]["sha"].as_str().map(str::to_owned)
        })?;
        let commit = self
            .client
            .call(
                token,
                Method::GET,
                &format!("/repos/{repo}/git/commits/{sha}"),
                None,
                &[200],
                "the bump branch's commit",
            )
            .await?;
        let (message, parents) = parse(&commit, "commit", |v| {
            let message = v["message"].as_str()?.to_owned();
            let parents: Vec<String> = v["parents"]
                .as_array()?
                .iter()
                .filter_map(|p| p["sha"].as_str().map(str::to_owned))
                .collect();
            Some((message, parents))
        })?;
        let [parent] = parents.as_slice() else {
            return Ok(false);
        };
        if message.trim_end() != bump.title {
            return Ok(false);
        }
        let compared = self
            .client
            .call(
                token,
                Method::GET,
                &format!(
                    "/repos/{repo}/compare/{}...{}",
                    path_part(default),
                    path_part(parent)
                ),
                None,
                &[200],
                "the bump branch's parent",
            )
            .await?;
        let status = parse(&compared, "comparison", |v| {
            v["status"].as_str().map(str::to_owned)
        })?;
        // "identical" or "behind": the parent is the default branch's head or
        // one of its ancestors.
        Ok(matches!(status.as_str(), "identical" | "behind"))
    }
}

/// Every issue of one milestone, open and closed, with what the release
/// rules read of each: its state, why it closed, its type, its labels and
/// the open pull requests that would close it (`closedByPullRequestsReferences`
/// gives open ones only by default), as the queue reads one in review.
pub const MEMBERS_QUERY: &str = "query($owner: String!, $name: String!, $milestone: String!, $after: String) { repository(owner: $owner, name: $name) { issues(first: 100, after: $after, filterBy: {milestoneNumber: $milestone}) { pageInfo { hasNextPage endCursor } nodes { number title state stateReason issueType { name } labels(first: 50) { nodes { name } } closedByPullRequestsReferences(first: 5) { nodes { number } } } } } }";

/// The most pages of a milestone's issues one decision reads.
const MEMBERS_PAGES_MAX: usize = 10;

/// One node of [`MEMBERS_QUERY`]. A node whose number or state does not
/// read stops the read: a release is never decided on an issue it cannot
/// name.
fn member_of(n: &Value) -> Result<crate::milestones::InRelease, String> {
    let issue = n["number"]
        .as_u64()
        .ok_or("the milestone's issues query gave an issue with no number")?;
    let open = match n["state"].as_str() {
        Some("OPEN") => true,
        Some("CLOSED") => false,
        _ => {
            return Err(format!(
                "the milestone's issues query gave #{issue} no state"
            ));
        }
    };
    let title = n["title"].as_str().unwrap_or("").to_owned();
    let labels: BTreeSet<&str> = nodes(&n["labels"])
        .filter_map(|l| l["name"].as_str())
        .collect();
    Ok(crate::milestones::InRelease {
        issue,
        kind: crate::milestones::sort_of(n["issueType"]["name"].as_str(), &title),
        title,
        open,
        completed: !open && n["stateReason"].as_str() == Some("COMPLETED"),
        held: {
            let marks = legacy::marks(labels.iter().copied());
            ticket::industry::held(|m| marks.contains(m))
        },
        open_pull: nodes(&n["closedByPullRequestsReferences"]).find_map(|p| p["number"].as_u64()),
    })
}

impl Gh {
    async fn as_token(&self, repo: &str, who: crate::milestones::As<'_>) -> Result<String, String> {
        match who {
            crate::milestones::As::App => self.act_token(repo).await,
            crate::milestones::As::Person(t) => Ok(t.to_owned()),
        }
    }
}

impl crate::ports::Forge for Gh {
    async fn milestones(&self, repo: &str) -> Result<Vec<crate::milestones::Milestone>, String> {
        split_repo(repo)?;
        let items = self
            .client
            .list(
                repo,
                &format!("/repos/{repo}/milestones?state=all"),
                "list of milestones",
            )
            .await?;
        Ok(items
            .iter()
            .filter_map(|m| {
                Some(crate::milestones::Milestone {
                    number: m["number"].as_u64()?,
                    title: m["title"].as_str()?.to_owned(),
                    open: m["state"].as_str()? == "open",
                    open_issues: m["open_issues"].as_u64().unwrap_or(0),
                    closed_issues: m["closed_issues"].as_u64().unwrap_or(0),
                    due: m["due_on"]
                        .as_str()
                        .and_then(epoch_of)
                        .and_then(|t| i64::try_from(t).ok()),
                })
            })
            .collect())
    }

    async fn tags(&self, repo: &str) -> Result<Vec<String>, String> {
        split_repo(repo)?;
        let items = self
            .client
            .list(repo, &format!("/repos/{repo}/tags?"), "list of tags")
            .await?;
        Ok(items
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_owned))
            .collect())
    }

    async fn epics(&self, repo: &str) -> Result<Vec<crate::milestones::Epic>, String> {
        self.epics_read(repo, 0).await
    }

    async fn recent_epics(&self, repo: &str) -> Result<Vec<crate::milestones::Epic>, String> {
        self.epics_read(repo, OPEN_REUSE).await
    }

    async fn closed(
        &self,
        repo: &str,
        since: i64,
    ) -> Result<Vec<queue::milestone::Closed>, String> {
        split_repo(repo)?;
        let stamp = github_stamp(since).ok_or("the milestones' start is not a GitHub time")?;
        let items = self
            .client
            .list(
                repo,
                &format!("/repos/{repo}/issues?state=closed&since={stamp}"),
                "list of closed issues",
            )
            .await?;
        Ok(items
            .iter()
            .filter(|i| i.get("pull_request").is_none_or(Value::is_null))
            .filter_map(|i| {
                let labels: BTreeSet<&str> = i["labels"]
                    .as_array()
                    .map(|l| l.iter().filter_map(|l| l["name"].as_str()).collect())
                    .unwrap_or_default();
                Some(queue::milestone::Closed {
                    number: i["number"].as_u64()?,
                    title: i["title"].as_str().unwrap_or("").to_owned(),
                    issue_type: i["type"]["name"].as_str().map(str::to_owned),
                    completed: i["state_reason"].as_str() == Some("completed"),
                    is_epic: labels.contains(EPIC)
                        || i["sub_issues_summary"]["total"].as_u64().unwrap_or(0) > 0,
                    in_milestone: !i["milestone"].is_null(),
                    closed_at: i["closed_at"]
                        .as_str()
                        .and_then(epoch_of)
                        .and_then(|t| i64::try_from(t).ok())?,
                })
            })
            .collect())
    }

    async fn closed_in(&self, repo: &str, milestone: u64) -> Result<Vec<(u64, String)>, String> {
        Ok(self
            .closed_held(repo, milestone)
            .await?
            .into_iter()
            .map(|h| (h.issue, h.title))
            .collect())
    }

    async fn closed_held(
        &self,
        repo: &str,
        milestone: u64,
    ) -> Result<Vec<crate::milestones::Held>, String> {
        split_repo(repo)?;
        let items = self
            .client
            .list(
                repo,
                &format!("/repos/{repo}/issues?state=closed&milestone={milestone}"),
                "list of a milestone's closed issues",
            )
            .await?;
        Ok(items
            .iter()
            .filter(|i| i.get("pull_request").is_none_or(Value::is_null))
            .filter(|i| i["state_reason"].as_str() == Some("completed"))
            .filter_map(|i| {
                let title = i["title"].as_str()?.to_owned();
                Some(crate::milestones::Held {
                    issue: i["number"].as_u64()?,
                    kind: crate::milestones::sort_of(i["type"]["name"].as_str(), &title),
                    title,
                })
            })
            .collect())
    }

    async fn make_milestone(
        &self,
        who: crate::milestones::As<'_>,
        repo: &str,
        title: &str,
    ) -> Result<u64, String> {
        split_repo(repo)?;
        let token = self.as_token(repo, who).await?;
        let body = self
            .client
            .call(
                &token,
                Method::POST,
                &format!("/repos/{repo}/milestones"),
                Some(json!({"title": title})),
                &[201],
                "a new milestone",
            )
            .await?;
        parse(&body, "new milestone", |v| v["number"].as_u64())
    }

    async fn edit_milestone(
        &self,
        who: crate::milestones::As<'_>,
        repo: &str,
        number: u64,
        title: Option<&str>,
        open: Option<bool>,
    ) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.as_token(repo, who).await?;
        let mut change = serde_json::Map::new();
        if let Some(t) = title {
            change.insert("title".into(), json!(t));
        }
        if let Some(o) = open {
            change.insert("state".into(), json!(if o { "open" } else { "closed" }));
        }
        self.client
            .call(
                &token,
                Method::PATCH,
                &format!("/repos/{repo}/milestones/{number}"),
                Some(Value::Object(change)),
                &[200],
                &format!("a change of milestone {number}"),
            )
            .await
            .map(|_| ())
    }

    async fn set_milestone(
        &self,
        who: crate::milestones::As<'_>,
        repo: &str,
        issue: u64,
        milestone: u64,
    ) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.as_token(repo, who).await?;
        self.client
            .call(
                &token,
                Method::PATCH,
                &format!("/repos/{repo}/issues/{issue}"),
                Some(json!({"milestone": milestone})),
                &[200],
                &format!("the milestone of #{issue}"),
            )
            .await
            .map(|_| ())
    }

    async fn base(&self, repo: &str, paths: &[String]) -> Result<crate::milestones::Base, String> {
        use base64::Engine as _;
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let r = self
            .client
            .call(
                &token,
                Method::GET,
                &format!("/repos/{repo}"),
                None,
                &[200],
                "the repository",
            )
            .await?;
        let branch = parse(&r, "repository", |v| {
            v["default_branch"].as_str().map(str::to_owned)
        })?;
        let head = self
            .client
            .call(
                &token,
                Method::GET,
                &format!("/repos/{repo}/git/ref/heads/{}", path_part(&branch)),
                None,
                &[200],
                "the default branch",
            )
            .await?;
        let sha = parse(&head, "default branch", |v| {
            v["object"]["sha"].as_str().map(str::to_owned)
        })?;
        let mut files = Vec::new();
        for p in paths {
            let answer = self
                .client
                .call(
                    &token,
                    Method::GET,
                    &format!("/repos/{repo}/contents/{}?ref={sha}", path_part(p)),
                    None,
                    &[200],
                    &format!("the file {p}"),
                )
                .await?;
            let b64 = parse(&answer, "file", |v| {
                v["content"].as_str().map(str::to_owned)
            })?;
            let raw = base64::engine::general_purpose::STANDARD
                .decode(b64.replace(['\n', '\r'], ""))
                .map_err(|_| format!("{p}: GitHub's content is not base64"))?;
            let text = String::from_utf8(raw).map_err(|_| format!("{p}: not UTF-8 text"))?;
            files.push((p.clone(), text));
        }
        Ok(crate::milestones::Base { branch, sha, files })
    }

    async fn open_bump(
        &self,
        who: crate::milestones::As<'_>,
        repo: &str,
        base: &crate::milestones::Base,
        bump: &crate::milestones::Bump,
    ) -> Result<crate::milestones::Opened, String> {
        split_repo(repo)?;
        let token = self.as_token(repo, who).await?;
        let token = token.as_str();
        let commit = self
            .client
            .call(
                token,
                Method::GET,
                &format!("/repos/{repo}/git/commits/{}", base.sha),
                None,
                &[200],
                "the default branch's commit",
            )
            .await?;
        let tree = parse(&commit, "commit", |v| {
            v["tree"]["sha"].as_str().map(str::to_owned)
        })?;
        let entries: Vec<Value> = bump
            .files
            .iter()
            .map(|(path, text)| json!({"path": path, "mode": "100644", "type": "blob", "content": text}))
            .collect();
        let made = self
            .client
            .call(
                token,
                Method::POST,
                &format!("/repos/{repo}/git/trees"),
                Some(json!({"base_tree": tree, "tree": entries})),
                &[201],
                "the bump's tree",
            )
            .await?;
        let new_tree = parse(&made, "tree", |v| v["sha"].as_str().map(str::to_owned))?;
        let made = self
            .client
            .call(
                token,
                Method::POST,
                &format!("/repos/{repo}/git/commits"),
                Some(json!({"message": bump.title, "tree": new_tree, "parents": [base.sha]})),
                &[201],
                "the bump's commit",
            )
            .await?;
        let new_commit = parse(&made, "commit", |v| v["sha"].as_str().map(str::to_owned))?;
        let url = format!("{}/repos/{repo}/git/refs", self.client.api());
        let made = json!({"ref": format!("refs/heads/{}", bump.branch), "sha": new_commit});
        match self
            .client
            .ask(Method::POST, &url, token, Some(made))
            .await?
            .0
        {
            201 => {}
            // The branch is there: GitHub keeps the branch of a pull request
            // closed unmerged, so a press of the same version again finds it.
            // It is moved to the bump unless an open pull request uses it.
            422 => {
                let (owner, _) = split_repo(repo)?;
                let branch = path_part(&bump.branch);
                let open = self
                    .client
                    .call(
                        token,
                        Method::GET,
                        &format!("/repos/{repo}/pulls?state=open&head={owner}:{branch}"),
                        None,
                        &[200],
                        "the bump branch's pull requests",
                    )
                    .await?;
                let using = parse(&open, "list of pull requests", |v| {
                    v.as_array().map(|a| {
                        a.iter()
                            .filter_map(|p| p["number"].as_u64())
                            .collect::<Vec<_>>()
                    })
                })?;
                if let Some(n) = using.first() {
                    return Err(format!(
                        "the branch {} is in open pull request #{n}: merge or close it first",
                        bump.branch
                    ));
                }
                // Only a bump industry made is moved: a person's branch of
                // the same name is theirs, and moving it would lose their
                // work (AGENTS.md rule 2, fail closed).
                if !self
                    .is_bump(token, repo, &base.branch, &branch, bump)
                    .await?
                {
                    return Err(format!(
                        "the branch {} is there and is not a version bump industry made: \
                         rename or delete it first",
                        bump.branch
                    ));
                }
                self.client
                    .call(
                        token,
                        Method::PATCH,
                        &format!("/repos/{repo}/git/refs/heads/{branch}"),
                        Some(json!({"sha": new_commit, "force": true})),
                        &[200],
                        "the move of the bump's branch",
                    )
                    .await?;
            }
            s => return Err(format!("GitHub answered {s} to the bump's branch")),
        }
        let pr = self
            .client
            .call(
                token,
                Method::POST,
                &format!("/repos/{repo}/pulls"),
                Some(json!({"title": bump.title, "head": bump.branch, "base": base.branch, "body": bump.body})),
                &[201],
                "the bump's pull request",
            )
            .await?;
        parse(&pr, "pull request", |v| {
            Some(crate::milestones::Opened {
                number: v["number"].as_u64()?,
                head: Some(new_commit.clone()),
                url: v["html_url"].as_str().map(str::to_owned),
            })
        })
    }

    async fn pull(&self, repo: &str, number: u64) -> Result<crate::milestones::Pull, String> {
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let body = self
            .client
            .call(
                &token,
                Method::GET,
                &format!("/repos/{repo}/pulls/{number}"),
                None,
                &[200],
                &format!("pull request #{number}"),
            )
            .await?;
        parse(&body, "pull request", |v| {
            Some(crate::milestones::Pull {
                open: v["state"].as_str()? == "open",
                merged: v["merged"].as_bool().unwrap_or(false),
                merge_sha: v["merge_commit_sha"].as_str().map(str::to_owned),
                merged_by: v["merged_by"]["login"].as_str().map(str::to_owned),
                head: v["head"]["sha"].as_str().map(str::to_owned),
                mergeable: v["mergeable"].as_bool(),
                mergeable_state: v["mergeable_state"].as_str().map(str::to_owned),
                url: v["html_url"].as_str().map(str::to_owned),
            })
        })
    }

    async fn close_pull(&self, repo: &str, number: u64) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        self.client
            .call(
                &token,
                Method::PATCH,
                &format!("/repos/{repo}/pulls/{number}"),
                Some(json!({"state": "closed"})),
                &[200],
                &format!("the close of pull request #{number}"),
            )
            .await
            .map(|_| ())
    }

    async fn members(
        &self,
        repo: &str,
        milestone: u64,
    ) -> Result<Vec<crate::milestones::InRelease>, String> {
        let (owner, name) = split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let number = milestone.to_string();
        let nodes = self
            .connection(
                &token,
                |after| {
                    json!({
                        "query": MEMBERS_QUERY,
                        "variables": {"owner": owner, "name": name, "milestone": number, "after": after},
                    })
                },
                "milestone's issues query",
                MEMBERS_PAGES_MAX,
                true,
            )
            .await?;
        nodes.iter().map(member_of).collect()
    }

    async fn merge(
        &self,
        token: &str,
        repo: &str,
        number: u64,
        head: &str,
    ) -> Result<crate::milestones::Merge, String> {
        use crate::milestones::Merge;
        split_repo(repo)?;
        // `sha` makes GitHub refuse a head moved since the gate read it.
        let url = format!("{}/repos/{repo}/pulls/{number}/merge", self.client.api());
        let (status, _) = self
            .client
            .ask(Method::PUT, &url, token, Some(json!({"sha": head})))
            .await?;
        Ok(match status {
            200 => Merge::Done,
            409 => Merge::Refused(crate::milestones::BUMP_CHANGED.to_owned()),
            405 => Merge::Refused("The version bump cannot be merged now.".to_owned()),
            403 | 404 => Merge::Refused("Your account cannot merge in this repository.".to_owned()),
            401 => return Err("GitHub answered 401 to the merge".to_owned()),
            s => return Err(format!("GitHub answered {s} to the merge")),
        })
    }

    async fn tag(&self, repo: &str, tag: &str, sha: &str) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let url = format!("{}/repos/{repo}/git/refs", self.client.api());
        let body = json!({"ref": format!("refs/tags/{tag}"), "sha": sha});
        let (status, _) = self
            .client
            .ask(Method::POST, &url, &token, Some(body))
            .await?;
        match status {
            201 => Ok(()),
            // There already: fine when it is on the same commit, as after a
            // restart between the tag and the store's write.
            422 => {
                let there = self
                    .client
                    .call(
                        &token,
                        Method::GET,
                        &format!("/repos/{repo}/git/ref/tags/{}", path_part(tag)),
                        None,
                        &[200],
                        &format!("the tag {tag}"),
                    )
                    .await?;
                let on = parse(&there, "tag", |v| {
                    v["object"]["sha"].as_str().map(str::to_owned)
                })?;
                if on == sha {
                    Ok(())
                } else {
                    Err(format!("the tag {tag} is already on another commit"))
                }
            }
            s => Err(format!("GitHub answered {s} to the tag {tag}")),
        }
    }
}

/// What one sync saw and changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReport {
    pub view: View,
    /// What starts next: the first `lanes - running` of the ranking.
    pub next: Vec<u64>,
    /// The rule's whole ranking, which the factory gets.
    pub ranked: Vec<u64>,
    /// What the overlap hold kept out of the ranking, and why.
    pub held: BTreeMap<u64, Overlap>,
    /// The issues left out of the ranking as stalled, each with the
    /// dispatcher's reason (`queue::stall`).
    pub skipped: BTreeMap<u64, String>,
    /// What this sync learnt of the issues the factory keeps refusing, for
    /// the next sync's [`Rules::stalls`].
    pub stalls: queue::stall::Stalls,
    /// Why the factory's decisions were not read, when they were not: then
    /// nothing is stalled.
    pub decisions_unread: Option<String>,
    /// Why the files of the pull requests being refreshed were not read,
    /// when they were not: their issues then count every path.
    pub files_unread: Option<String>,
    /// The start order the factory said it holds after this sync's `tehas
    /// order set`.
    pub order: OrderShow,
    /// The issues labelled `epic` on this sync, for their marked titles.
    pub labelled: Vec<u64>,
    /// Why each `epic` label this sync meant to write was not written.
    pub unlabelled: Vec<String>,
    /// What was read of each open ticket, for a managed factory's state.
    /// Empty for a factory whose tickets are kept by labels alone.
    pub tickets: Vec<Read>,
    /// The cycles the factory's status says are running.
    pub running: u32,
    /// Each open issue's creation, in seconds since the epoch.
    pub created: BTreeMap<u64, i64>,
    /// Each open ticket as read, by number: a ticket page paints first from
    /// it, before it reads the ticket again.
    pub open: BTreeMap<u64, WorkItem>,
    /// Each open ticket whose read failed, with why: it is in no view, and
    /// keeps its kept state (never read as closed).
    pub unread: BTreeMap<u64, String>,
    /// The answer the sync read, which the fields pass reads too.
    pub work: Arc<OpenWork>,
    /// When the read of `work` began, in Unix seconds: a kept read's own
    /// time when the sync took one, so the queue's `generatedAt` and `age`
    /// are the read's, not the sync's.
    pub read_at: i64,
}

/// What the queue of one factory is kept by.
#[derive(Clone, Copy)]
pub struct Rules<'a> {
    /// Its size's `concurrency`.
    pub lanes: u32,
    /// `MW_RESERVED`, expanded.
    pub reserved: &'a BTreeSet<u64>,
    /// The accounts whose blocked marker tehas counts.
    pub markers: &'a BTreeSet<String>,
    /// The workshop's App login when the factory's tickets are managed, none when
    /// they are kept by labels alone.
    pub managed: Option<&'a str>,
    /// The factory's start order, which gets the whole ranking.
    pub orders: &'a dyn Orders,
    /// The pull requests whose refresh industry asked for and the factory
    /// took, from `industry status --json`: an issue whose paths meet one is
    /// held out of the start order until the refresh is done (#824).
    pub refreshes: &'a BTreeSet<u64>,
    /// Who keeps the factory's milestones, which the queue ranks by
    /// ([`releases`]).
    pub milestones: settings::Milestones,
    /// What the last sync learnt of the issues the factory keeps refusing
    /// (`queue::stall`).
    pub stalls: &'a queue::stall::Stalls,
}

/// How many cycles the factory says are running, from `factory_status`.
/// An answer without a status, or of another repository, is refused, and
/// the start order is left as it is.
fn running(status: &StatusAnswer, repo: &str) -> Result<u32, String> {
    let status = status.status()?;
    status.health()?;
    if let Some(r) = status.repo.as_deref()
        && !r.is_empty()
        && !r.eq_ignore_ascii_case(repo)
    {
        return Err(format!(
            "factory_status is of {r}, not {repo}: the MCP setting names another factory"
        ));
    }
    let building = status.queue.building.unwrap_or(0);
    Ok(u32::try_from((status.running() as u64).max(building)).unwrap_or(u32::MAX))
}

/// The most decisions one sync reads, the most `factory_decisions` gives.
const DECISIONS: u32 = 200;

/// The newest decision of each issue the factory's dispatcher logged, as
/// the stall rule reads it (`queue::stall`).
async fn decisions(mcp: &mcp::Client) -> Result<BTreeMap<u64, queue::stall::Decided>, String> {
    use factory_api::mcp::DecisionKind;
    use queue::stall::{Decided, Said};
    let read = mcp
        .decisions(DECISIONS)
        .await
        .map_err(|e| format!("the factory's decisions could not be read: {e}"))?;
    Ok(read
        .newest()
        .into_iter()
        .filter_map(|(n, d)| {
            let said = match d.decision {
                DecisionKind::Skip | DecisionKind::Hold => Said::Refused,
                DecisionKind::Wait => Said::Waits,
                _ => Said::Other,
            };
            let reason = d.reason.clone().unwrap_or_default();
            Some((
                n,
                Decided {
                    at: d.at()?,
                    said,
                    reason,
                },
            ))
        })
        .collect())
}

/// Why an issue is left out of the start order as stalled, in a clause for
/// the chat.
pub fn stalled_says(reason: &str) -> String {
    format!(
        "the factory refused it on {} syncs running while it was first and a lane was free: {reason}",
        queue::stall::SYNCS
    )
}

/// Why an issue is held for an overlap, in a clause for the chat.
pub fn overlap_says(o: &Overlap) -> String {
    if o.unread {
        return format!(
            "it changes {}, and #{} did not read: the queue cannot say whether #{} changes them too or has work running on them",
            o.shared.join(", "),
            o.with,
            o.with
        );
    }
    if let Some(pr) = o.refresh {
        return format!(
            "it changes {} too, and a refresh of #{pr}, the pull request of #{}, is asked or running",
            o.shared.join(", "),
            o.with
        );
    }
    let what = if o.busy {
        "is in progress"
    } else {
        "goes first"
    };
    format!(
        "it changes {} too, and #{} {what}",
        o.shared.join(", "),
        o.with
    )
}

/// The reason the gate gives every order it sends, so a person reading
/// `tehas order` on the factory knows whose it is.
pub const ORDER_REASON: &str = "industry queue";

/// The issues to send as the start order: the ranking, cut to what tehas
/// takes. Empty when nothing ranks: with `--only` the factory then starts no
/// ready issue, so an issue held for an overlap still waits.
pub fn order_issues(picked: &Picked) -> Vec<u64> {
    picked
        .ranked
        .iter()
        .take(factory_api::ORDER_MAX)
        .copied()
        .collect()
}

/// Whether the queue has nothing to say about this factory's line. Issues held
/// for an overlap say "these wait", and the empty list with `--only` is what
/// keeps them waiting. Nothing ranked and nothing held is a different fact: the
/// queue has no opinion at all, while the factory counts issues as ready by its
/// own labels. An empty order with `--only` would then hold them indefinitely,
/// and tehas never reaches its epic rule for an issue the order holds, so a
/// readied epic is never handed to the millwright, no part of it ever becomes
/// startable, and the factory stays idle however long it waits. A reserved
/// number carrying a ready label says something too: industry keeps reserved
/// numbers out of its queue, tehas has no rule for them, and the order naming no
/// issue is the only thing holding such an issue back. So does an open ticket
/// that did not read (`unread`): the queue cannot say whether the rule would
/// hold it, and with no order the factory would start it by its labels.
fn order_has_nothing_to_say(picked: &Picked, reserved_ready: bool, unread: bool) -> bool {
    picked.ranked.is_empty() && picked.held.is_empty() && !reserved_ready && !unread
}

/// Hands the ranking to a factory with `start-order`, and checks that the
/// factory holds what was sent. The order has no expiry, so it outlasts a
/// restart of the factory or of the workshop's host; each sync sends it
/// again, which the factory takes as no change when it is the same. With
/// nothing to say the sync clears the order instead, which is the only way a
/// factory holding ready issues on an old order starts them again. While an
/// open ticket did not read (`unread`) it never clears: the ranking goes with
/// `--only`, empty or not, so nothing outside it starts. A failure changes
/// nothing more: the factory keeps the order it held.
async fn send_order(
    orders: &dyn Orders,
    picked: &Picked,
    reserved_ready: bool,
    unread: bool,
) -> Result<OrderShow, String> {
    let issues = order_issues(picked);
    if order_has_nothing_to_say(picked, reserved_ready, unread) {
        let shown = orders
            .clear()
            .await
            .map_err(|e| format!("the start order could not be cleared: {e}"))?;
        if shown.order.state != factory_api::OrderState::None {
            return Err(format!(
                "the factory holds a start order after a clear: {:?}",
                shown.order
            ));
        }
        return Ok(shown);
    }
    let shown = orders
        .set(&issues)
        .await
        .map_err(|e| format!("the start order could not be set: {e}"))?;
    let asked = factory_api::OrderSet {
        issues,
        only: true,
        for_seconds: None,
        reason: Some(ORDER_REASON.to_owned()),
    };
    if !shown.holds(&asked) {
        return Err(format!(
            "the factory holds another start order than the one sent: {:?}",
            shown.order
        ));
    }
    Ok(shown)
}

/// The epics among the open work, as the milestones read them. A ticket
/// that did not read fails the read: the milestones never place a release
/// on epics they could not all see.
fn epics_of(work: &OpenWork) -> Result<Vec<crate::milestones::Epic>, String> {
    let mut out = Vec::new();
    for (key, got) in work.items.items() {
        let item = match got {
            Ok(item) => item,
            Err(Outcome::NotFound) => continue,
            Err(o) => {
                let n = number_of(key).map_or_else(String::new, |n| format!(" #{n}"));
                return Err(outcome_says(&format!("the epics' read of{n}"), o));
            }
        };
        let Some(number) = number(item) else {
            continue;
        };
        if !is_open(item) || !is_epic(item) {
            continue;
        }
        out.push(crate::milestones::Epic {
            number,
            title: title(item),
            milestone: item
                .ticket
                .digest
                .target
                .as_ref()
                .and_then(|t| ports::milestone_of(&t.id)),
            parts: parts(item),
        });
    }
    Ok(out)
}

/// The open tickets of an answer that read, and the numbers of those whose
/// read failed, each with why: one failing fails alone (the board's rule).
pub fn split_work(work: &OpenWork) -> (Vec<WorkItem>, BTreeMap<u64, Outcome>) {
    let mut read = Vec::new();
    let mut unread = BTreeMap::new();
    for (key, got) in work.items.items() {
        match got {
            Ok(item) => read.push(item.clone()),
            // Gone between the list and its read: not open.
            Err(Outcome::NotFound) => {}
            Err(o) => {
                if let Some(n) = number_of(key) {
                    unread.insert(n, o.clone());
                }
            }
        }
    }
    (read, unread)
}

/// The paths each open ticket's text names, for the overlap hold.
pub fn issue_paths(items: &[WorkItem]) -> BTreeMap<u64, Vec<String>> {
    items
        .iter()
        .filter_map(|i| {
            let n = number(i)?;
            let named = queue::paths::paths(&i.ticket.text);
            (!named.is_empty()).then_some((n, named))
        })
        .collect()
}

/// The most changed files of one pull request the start hold reads. Past
/// it the pull request may change anything, as the refresh hold reads it
/// (`industry_loop::reviews::FILES_MAX`).
pub const FILES_MAX: u32 = 100;

/// The files each of `prs` changes, by change, for the start hold (#824;
/// the lead's ruling 5 of slice 18): only the changes a held ticket's
/// refresh is asked for or runs on, nothing read when there are none. The
/// board's `open_changes` gives each change's files up to [`FILES_MAX`]; a
/// change past it cuts that answer, and then each change's files are read
/// apart, so only the one past it is left out: it may change anything.
/// The read apart fails closed: a change whose files are past the bound,
/// not found, or refused (`Refused(Unsupported)` from a site that cannot
/// list them) is left out too, so it counts as changing every path and its
/// hold stands; it never fails the whole read.
pub async fn pull_files(
    q: &QueueSite,
    prs: &BTreeSet<u64>,
) -> Result<BTreeMap<u64, Vec<String>>, Outcome> {
    let numbers: Vec<ChangeNo> = prs.iter().filter_map(|n| ChangeNo::new(*n)).collect();
    if numbers.is_empty() {
        return Ok(BTreeMap::new());
    }
    let bound = Bound::new(FILES_MAX).unwrap_or(tehas_ports::ALL_MAX);
    ports::blocking(&q.site, WORKSHOP_SYNC, move |h| {
        let paths = |files: Vec<tehas_ports::ChangedFile>| -> Vec<String> {
            files
                .into_iter()
                .map(|f| f.path.as_str().to_owned())
                .collect()
        };
        let ask = ChangeAsk {
            filter: ChangeFilter {
                states: ChangeStates::All,
                numbers: numbers.clone(),
                ..ChangeFilter::default()
            },
            files: Some(bound),
            closing: false,
            siblings: None,
            activity: None,
        };
        let listed = Bound::new(u32::try_from(numbers.len()).unwrap_or(u32::MAX))
            .unwrap_or(tehas_ports::ALL_MAX);
        match h.board(&QUEUE_ACTOR)?.open_changes(&ask, listed) {
            Ok(items) => Ok(items
                .into_items()
                .into_iter()
                .filter_map(|c| Some((c.change.no.get(), paths(c.files?.into_items()))))
                .collect()),
            Err(Outcome::Unread(Unread::Cut)) => {
                let mut code = h.code_host(&QUEUE_ACTOR)?;
                let mut out = BTreeMap::new();
                for no in numbers {
                    match code.changed_files(no, bound) {
                        Ok(files) => {
                            out.insert(no.get(), paths(files.into_items()));
                        }
                        Err(
                            Outcome::Unread(Unread::Cut) | Outcome::NotFound | Outcome::Refused(_),
                        ) => {}
                        Err(o) => return Err(o),
                    }
                }
                Ok(out)
            }
            Err(o) => Err(o),
        }
    })
    .await
}

/// Adds to `paths` the files of the pull request a refresh is asked for or
/// runs on ([`View::refreshing`]) as paths of its issue, so the start hold
/// meets what the refresh changes and not only what the issue's body names,
/// as the refresh hold and `industry-millwright overlap` read it (#824).
/// `files` are those read ([`pull_files`]): a pull request whose files were
/// not all read may change anything, so its issue counts every path an
/// issue names, and each issue that names one waits.
pub fn refresh_paths(
    paths: &mut BTreeMap<u64, Vec<String>>,
    view: &View,
    files: &BTreeMap<u64, Vec<String>>,
) {
    let every: Vec<String> = paths.values().flatten().cloned().collect();
    for (&issue, pr) in &view.refreshing {
        let more = files.get(pr).unwrap_or(&every);
        if more.is_empty() {
            continue;
        }
        let p = paths.entry(issue).or_default();
        p.extend(more.iter().cloned());
        p.sort();
        p.dedup();
    }
}

/// Holds each ranked ticket that names a path while an open ticket did not
/// read (`unread`): the one that did not read may name the same paths, or
/// have a cycle or a refresh of its pull request running on them, and the
/// read cannot say, so it counts as meeting every path, as
/// [`refresh_paths`] counts a pull request whose files did not read. Each is
/// held with the lowest that did not read. A ticket that names no path is
/// held by none.
pub fn unread_holds(
    picked: &mut Picked,
    paths: &BTreeMap<u64, Vec<String>>,
    unread: &BTreeSet<u64>,
) {
    let Some(&with) = unread.iter().next() else {
        return;
    };
    let held = &mut picked.held;
    picked.ranked.retain(|n| {
        let Some(named) = paths.get(n).filter(|p| !p.is_empty()) else {
            return true;
        };
        held.insert(
            *n,
            Overlap {
                with,
                busy: false,
                shared: named.clone(),
                refresh: None,
                unread: true,
            },
        );
        false
    });
}

/// Whether a number industry reserves is one tehas would start: it carries a
/// mark tehas reads as ready, which is all tehas reads about it. `state`
/// answers Held before it looks at marks, so this is where the two facts
/// meet.
fn reserved_starts(items: &[WorkItem], reserved: &BTreeSet<u64>) -> bool {
    items.iter().any(|i| {
        number(i).is_some_and(|n| {
            let marks = &i.ticket.digest.marks;
            reserved.contains(&n) && ticket::label::starts(|m| marks.contains(m))
        })
    })
}

/// Marks `epic` on each of `numbers`, as the factory's account: that one
/// mark made sure of with `prepare_one` (Decided 127), never a `prepare` of
/// the project's marks (the lead's ruling 4 of slice 18; marks are prepared
/// when a factory is made, adopted or checked), and a mark that could not
/// be made sure of still put on. Each answer by number; a spent budget stops the rest, which
/// the next sync marks.
async fn mark_epics(q: &QueueSite, numbers: Vec<u64>) -> Vec<(u64, Result<(), Outcome>)> {
    if numbers.is_empty() {
        return Vec::new();
    }
    let all = numbers.clone();
    let got = ports::blocking(&q.site, WORKSHOP_SYNC, move |h| {
        let mut w = h.ticket_writes(&QUEUE_ACTOR)?;
        let epic = legacy::mark_of(EPIC);
        // The one mark this pass writes is made sure of first (Decided
        // 127), never the project's whole set; a mark that cannot be made
        // sure of is still put on, and its own answer says what failed.
        let _ = w.prepare_one(&epic);
        let mut out = Vec::new();
        for n in numbers {
            let Some(key) = crate::ticket_chat::key(n) else {
                continue;
            };
            let did = w.mark(&key, &epic);
            let spent = matches!(did, Err(Outcome::Spent { .. }));
            out.push((n, did.map(|_| ())));
            if spent {
                break;
            }
        }
        Ok(out)
    })
    .await;
    match got {
        Ok(out) => out,
        Err(o) => all
            .into_iter()
            .take(1)
            .map(|n| (n, Err(o.clone())))
            .collect(),
    }
}

/// Hands what the queue rule ranks for `order` to the factory, and marks
/// `epic` on each open ticket whose title marks it an epic (`queue::epic`).
/// `factory_status` is read first: when it cannot be read, nothing changes.
/// The open tickets are read through the board as the factory's account,
/// taking a read kept at most [`OPEN_REUSE`] seconds; a ticket that did not
/// read is left out of the view alone, never read as closed, and a marker
/// naming it still holds; while one does not read, every ticket that names
/// a path is held ([`unread_holds`]) and the order is never cleared. The
/// factory gets the whole ranking by `tehas
/// order set --only`, so an issue the rule holds back does not start. No
/// mark of order is written or read.
pub async fn sync(
    q: &QueueSite,
    mcp: &mcp::Client,
    repo: &str,
    order: &Order,
    rules: &Rules<'_>,
) -> Result<SyncReport, String> {
    let status = mcp
        .status()
        .await
        .map_err(|e| format!("the factory's status could not be read: {e}"))?;
    let running = running(&status, repo)?;
    let live = Live::of(&status);
    let (decided, decisions_unread) = match decisions(mcp).await {
        Ok(d) => (Some(d), None),
        Err(why) => (None, Some(why)),
    };
    let (work, read_at) = open_work(q, OPEN_REUSE)
        .await
        .map_err(|o| outcome_says("the open tickets' read", &o))?;
    let (items, unread) = split_work(&work);
    let unread_numbers: BTreeSet<u64> = unread.keys().copied().collect();
    let mut view = view_live(
        &items,
        repo,
        rules.reserved,
        rules.markers,
        live.as_ref(),
        &unread_numbers,
    );
    view.releases = releases(&items, rules.milestones);
    refreshes_asked(&mut view, &items, rules.refreshes);
    // The mark is for people: `view` already reads these tickets as epics.
    // A write that fails is retried on the next sync and keeps nothing else
    // from being put in step.
    let to_mark: Vec<u64> = items
        .iter()
        .filter(|i| epic_to_label(i))
        .filter_map(number)
        .collect();
    let mut labelled = Vec::new();
    let mut unlabelled = Vec::new();
    for (n, did) in mark_epics(q, to_mark).await {
        match did {
            Ok(()) => labelled.push(n),
            Err(o) => unlabelled.push(outcome_says(
                &format!("#{n} could not be marked {EPIC}"),
                &o,
            )),
        }
    }
    // An issue the stored order has not met yet still gets a place in it.
    let order = queue::reconcile(order, &view);
    let mut paths = issue_paths(&items);
    let refreshed: BTreeSet<u64> = view.refreshing.values().copied().collect();
    let (files, files_unread) = match pull_files(q, &refreshed).await {
        Ok(f) => (f, None),
        Err(o) => (
            BTreeMap::new(),
            Some(outcome_says(
                "the files of the pull requests being refreshed could not be read, so each counts as changing every path an issue names",
                &o,
            )),
        ),
    };
    refresh_paths(&mut paths, &view, &files);
    let rank = |stalled: &BTreeMap<u64, String>| {
        let mut picked = queue::rank(&order, &view, rules.lanes, &paths, stalled);
        unread_holds(&mut picked, &paths, &unread_numbers);
        picked
    };
    let mut picked = rank(&rules.stalls.stalled());
    let stalls = rules.stalls.step(&queue::stall::Seen {
        decided,
        first: picked.ranked.first().copied(),
        free: running < rules.lanes,
        updated: items
            .iter()
            .filter_map(|i| Some((number(i)?, i.ticket.digest.updated.secs().to_string())))
            .collect(),
    });
    if stalls.stalled() != rules.stalls.stalled() {
        picked = rank(&stalls.stalled());
    }
    let shown = send_order(
        rules.orders,
        &picked,
        reserved_starts(&items, rules.reserved),
        !unread.is_empty(),
    )
    .await?;
    let next = picked.first(rules.lanes, running);
    let tickets = match rules.managed {
        Some(_) => ticket_reads(&items, &view),
        None => Vec::new(),
    };
    let created = items
        .iter()
        .filter_map(|i| Some((number(i)?, created(i))))
        .collect();
    let unread = unread
        .into_iter()
        .map(|(n, o)| (n, outcome_says(&format!("#{n} could not be read"), &o)))
        .collect();
    let open = items
        .into_iter()
        .filter_map(|i| Some((number(&i)?, i)))
        .collect();
    Ok(SyncReport {
        view,
        next,
        ranked: picked.ranked,
        held: picked.held,
        skipped: picked.skipped,
        stalls,
        decisions_unread,
        files_unread,
        order: shown,
        labelled,
        unlabelled,
        tickets,
        running,
        created,
        open,
        unread,
        work,
        read_at,
    })
}

/// `gh`'s configuration in `dir` (its `GH_CONFIG_DIR`) with `token`. The
/// pi process's `gh` reads it on each call, so a renewed token reaches it
/// without a restart. The files are mode 600 and replaced atomically, so
/// `gh` never reads half of one.
pub fn write_gh_config(dir: &Path, token: &str) -> io::Result<()> {
    // A token is one word; anything else could add lines to the file.
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the token is empty or not one word",
        ));
    }
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    // Version 1 tells gh the hosts file is in its current form. Without it
    // gh migrates the file, which needs the account's name, and an App's
    // installation token cannot give it.
    settings::write_atomic(&dir.join("config.yml"), b"version: \"1\"\n", 0o600)?;
    let hosts = format!("github.com:\n    oauth_token: {token}\n    git_protocol: https\n");
    settings::write_atomic(&dir.join("hosts.yml"), hosts.as_bytes(), 0o600)
}
