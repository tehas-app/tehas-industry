//! GitHub as the chat reads and writes it. The factory's open tickets are
//! read through tehas's ports (I4 slice 18): `Board::open_work` as the
//! factory's account, each ticket a `WorkItem`, shaped here into the queue's
//! view, and the queue rule's ranking handed to the factory by `tehas order
//! set` (`Orders`). No label of order is written or read here. The
//! milestones went to tehas's ports in I4 slice 19 (`crate::milestones`),
//! and Obeya's reads and writes as a person in slice 20b (the workshop's
//! `ticket_acts`), so no GitHub client is held here. No
//! token is put in a URL, a log line or an error.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::num::NonZeroU32;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use factory_api::OrderShow;
use factory_api::mcp::StatusAnswer;
use factory_read::Factory;
use port_site::callers::WORKSHOP_SYNC;
use port_site::entry::{
    GIT_FILES, SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD, adapter, git_files, label,
};
use port_site::pass::{blocking, own_id};
use port_site::targets::milestone_of;
use queue::Mark as PullMark;
use queue::epoch_of;
pub use queue::split_repo;
use queue::ticket::{self, Hold, Said};
use queue::{BlockedLink, Held, Linked, Note, Notice, Says, held_by, last_marker, links};
use queue::{Epic, Item, Order, Overlap, Picked, State, Unnamed, View};
use redact::Known;
use tehas_ports::{
    Account, AccountKind, Actor, At, BlockerState, BoardAsk, Bound, ChangeNo, ChangeStates,
    Comment, CommentId, Credentials, Depth, GitRemote, Happened, HappenedKind, Item as PortItem,
    Login, Mark, OpenWork, Outcome, Realm, Ref, Refusal, Scope, Site, TicketKey, TicketState,
    Unread, Window, WorkItem,
};

use crate::factory_words;
use crate::holders::{self, Holders, Judged};
use crate::ports::Orders;
use crate::standing;
use crate::tickets::{LabelEvent, Read};
use crate::watch::SiteOf;
use crate::whose_text::{self, Epics, NO_EPIC, NO_LIST};

use queue::ticket::{EPIC, READY, RUNNING};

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

/// The age callers hand to [`open_work`]: the floor between syncs and a
/// minute more, as the lead's ruling 6 of slice 18 gave the kept reads.
/// The seam keeps nothing, so it asks nothing of a read; it stands until
/// those callers hold sites of their own.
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
/// and written through, and whether the site knows the App's bot
/// account (`me`). The seam keeps no reads: every ask is a read.
#[derive(Clone)]
pub struct QueueSite {
    pub site: Arc<dyn Site>,
    pub me: Me,
    pub holders: Holders,
}

impl QueueSite {
    /// The queue of `site`, which knows the App's bot account already (it
    /// was given its id, or tells the factory's account its own way).
    pub fn new(site: Arc<dyn Site>) -> QueueSite {
        QueueSite {
            site,
            me: Me::known(),
            holders: Holders::default(),
        }
    }
}

/// What takes the App's id and login once a sync read them.
type Hand = Arc<dyn Fn(u64, &str) + Send + Sync>;

/// Whether a queue's site knows the App's bot account by its id, so an
/// account is the factory's own (`AccountKind::Ours`) by its type and id.
/// One the workshop could not read at its start is asked again at the start
/// of each sync until it reads ([`ask_me`]); until then no account is the
/// App's, which fails closed.
#[derive(Clone)]
pub struct Me {
    known: Arc<Mutex<bool>>,
    hand: Hand,
}

impl Me {
    /// The site knows it.
    pub fn known() -> Me {
        Me {
            known: Arc::new(Mutex::new(true)),
            hand: Arc::new(|_, _| ()),
        }
    }

    /// The site does not know it yet, and the failure was said. `hand`
    /// gives the program's sites the id, and each place that holds the
    /// login the login, once a sync reads them.
    pub fn unread(hand: impl Fn(u64, &str) + Send + Sync + 'static) -> Me {
        Me {
            known: Arc::new(Mutex::new(false)),
            hand: Arc::new(hand),
        }
    }

    /// Whether the site knows it.
    pub fn is_known(&self) -> bool {
        *self
            .known
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The program is given `id` and `login`, and only then is it known.
    fn learn(&self, id: u64, login: &str) {
        (self.hand)(id, login);
        *self
            .known
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    }
}

/// At the start of a sync: asks `q`'s site for the App's bot account with
/// `Identity::me` under `WORKSHOP_SYNC` while it does not know it, and gives
/// the program the id and the login it reads, so each read after it tells
/// the App by them. Nothing is asked once it is known. A read that fails
/// again is quiet (the first failure was said at the start); the line to
/// say once when it reads is the answer.
pub async fn ask_me(q: &QueueSite) -> Option<String> {
    if q.me.is_known() {
        return None;
    }
    let me = blocking(&q.site, WORKSHOP_SYNC, |h| {
        h.identity(&Actor::Ours(tehas_ports::Scope::Read))?.me()
    })
    .await;
    // An answer that is not the factory's own account is no read of it.
    let me = me.ok()?;
    q.me.learn(own_id(&me)?, me.login.as_str());
    Some("the adapter's app's bot account was read: its own account counts as the adapter's app's again".to_owned())
}

impl fmt::Debug for QueueSite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("QueueSite(..)")
    }
}

/// The open work of `q`'s project as the queue asks it: one pass of
/// `blocking` under `WORKSHOP_SYNC`. Nothing is kept, so every ask is a
/// read of its own, paid for whole. With it, when its read began, in Unix
/// seconds, so what is shown from it is dated by the read. `_max_age`
/// stands for the callers of the kept read: it asks nothing of this one.
pub async fn open_work(q: &QueueSite, _max_age: i64) -> Result<(Arc<OpenWork>, i64), Outcome> {
    let asked = net::now();
    blocking(&q.site, WORKSHOP_SYNC, move |h| {
        Ok((
            Arc::new(
                h.board(&QUEUE_ACTOR)?
                    .open_work(&queue_ask(), open_bound())?,
            ),
            asked,
        ))
    })
    .await
}

/// A failed read in a plain clause for the log and the tab: never the
/// product's words. A spent budget and an outage read as `queue`'s words,
/// so a loop's `queue::Notice` says each once.
pub fn outcome_says(what: &str, o: &Outcome) -> String {
    format!("{what}: {}", outcome_clause(o, Speaker::Operator))
}

/// Who [`outcome_clause`]'s words are for, which decides how they name the
/// code host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    /// Industry's own pages, logs and debug output: the code host by its
    /// name, the adapter's [`label`].
    Operator,
    /// Obeya's wire, whose words are the tracker's whatever it is: "the
    /// code host", never its product.
    Plain,
}

impl Speaker {
    fn host(self) -> &'static str {
        match self {
            Speaker::Operator => label(),
            Speaker::Plain => "the code host",
        }
    }

    fn host_s(self) -> String {
        format!("{}'s", self.host())
    }
}

/// What [`outcome_says`] says of `o`, without what failed, in `speaker`'s
/// words for the code host.
pub fn outcome_clause(o: &Outcome, speaker: Speaker) -> String {
    let host = speaker.host();
    match o {
        Outcome::Spent { until, .. } => queue::spent_named(&speaker.host_s(), until.secs()),
        Outcome::Unavailable { .. } => queue::unreachable_named(host),
        Outcome::SignedOut => format!("{host} no longer takes the adapter's app's token"),
        Outcome::Forbidden => format!("{host} does not allow it"),
        Outcome::NotFound => format!("{host} has no such project"),
        Outcome::Unread(Unread::Cut) => "more than the read takes".to_owned(),
        Outcome::Unread(_) => format!("{} answer could not be read", speaker.host_s()),
        Outcome::Conflict(_) => "it changed meanwhile".to_owned(),
        // The adapter answers these by itself, before anything is sent.
        Outcome::Refused(Refusal::Unsupported | Refusal::ReadOnly) => {
            format!("the adapter does not do it, and {host} was not asked")
        }
        Outcome::Refused(_) => format!("{host} refused it"),
    }
}

/// The number of a ticket of this project; None for another tracker's.
pub fn number_of(key: &TicketKey) -> Option<u64> {
    match key {
        TicketKey::Number(n) => Some(n.get()),
        _ => None,
    }
}

pub(crate) fn number(item: &WorkItem) -> Option<u64> {
    number_of(&item.ticket.digest.key)
}

fn is_open(item: &WorkItem) -> bool {
    item.ticket.digest.state == TicketState::Open
}

/// The labels of a ticket, by name.
pub fn labels_of(item: &WorkItem) -> BTreeSet<String> {
    item.ticket
        .digest
        .marks
        .iter()
        .map(ticket::label_of)
        .filter(|l| !l.is_empty())
        .collect()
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
/// the parts, once [`Epics::settle`] left those that count: this is the
/// epic's shape, not a hold.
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
        .map(|c| c.markers.as_slice())
        .filter(|m| whose_text::on(m, NO_LIST).is_none());
    if let Says::On(mark) = last_marker(texts) {
        return unique(mark);
    }
    if whose_text::on(&epic.ticket.markers, NO_LIST).is_some() {
        return Vec::new();
    }
    unique(list_items(&epic.ticket.text))
}

/// The change of the ticket's own cycle, when it is stuck by the title
/// rule. The marks decide, not the title, which lags until the next pass or
/// poll has written it.
fn stuck_pull(item: &WorkItem) -> Option<u64> {
    let n = number(item)?;
    item.changes
        .items
        .iter()
        .filter(|c| queue::issue_of(c.head.as_str()) == Some(n))
        .find(|c| queue::mark_of(&item.ticket.digest.marks, &c.marks) == PullMark::Halt)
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
                    Ref::Here(on) => BlockedLink {
                        number: match on {
                            PortItem::Ticket(key) => number_of(key),
                            PortItem::Change(no) => Some(no.get()),
                        },
                        open,
                        repo: Some(repo.to_owned()),
                    },
                    Ref::Elsewhere { project, .. } => BlockedLink {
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
pub fn links_of(item: &WorkItem, repo: &str) -> Vec<BlockedLink> {
    linked(item, repo).links
}

/// Each note of a ticket as a hold reads it: its author, its editor and
/// its markers.
pub(crate) fn notes(item: &WorkItem) -> Vec<Note> {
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
    // Before the pull request, which the ticket page does not read
    // (`ticket::phase_of`): a plugin's phase may be the one that reviews
    // the pull request.
    if let Some(p) = ticket::phase_of(marks) {
        return State::Phase(p.to_owned());
    }
    if in_review {
        return State::InReview;
    }
    if marks.contains(&Mark::State(tehas_ports::State::Running))
        && live.is_none_or(|l| l.runs(item, number))
    {
        return State::Running;
    }
    if marks.contains(&Mark::State(tehas_ports::State::Planning)) {
        return State::Planning;
    }
    // As the dispatcher reads it, links before the mark: a link to an open
    // issue holds whatever the marks (`links_ok`). A link the queue cannot
    // name still holds.
    let (mut on, link_unnamed) = links(&linked(item, repo), repo).split();
    // The mark holds, and only a marker tehas counts says on what. Without
    // one, tehas holds the ticket all the same.
    let mut marker_says = None;
    if marks.contains(&Mark::Act(tehas_ports::Act::Block)) {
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
    if ticket::starts(|m| marks.contains(m)) {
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
/// [`queue::to_label`]. A history either of whose windows may be cut
/// is not whole.
pub fn epic_read(item: &WorkItem) -> queue::Read<'_> {
    let epic = Mark::Epic;
    let events = item
        .ticket
        .history
        .items
        .iter()
        .filter(|e| matches!(&e.what, Happened::Marked(m) | Happened::Unmarked(m) if *m == epic))
        .count();
    queue::Read {
        title: &item.ticket.digest.title,
        labelled: item.ticket.digest.marks.contains(&epic),
        events,
        whole: !history_cut(item),
    }
}

/// Whether industry marks this open ticket `epic` now.
pub fn epic_to_label(item: &WorkItem) -> bool {
    is_open(item)
        && whose_text::on(&item.ticket.markers, NO_EPIC).is_none()
        && queue::to_label(&epic_read(item))
}

/// Whether a ticket is an epic: sub-tickets, the mark `epic`, or a title
/// that industry marks `epic` on this sync. A ticket being marked is an epic
/// already, so none of its parts starts on its own in the sync that writes
/// the mark.
pub fn is_epic(item: &WorkItem) -> bool {
    let labelled = item.ticket.digest.marks.contains(&Mark::Epic)
        && whose_text::on(&item.ticket.markers, NO_EPIC).is_none();
    has_sub_issues(item) || labelled || epic_to_label(item)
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
/// are open tickets whose read failed: none of them is placed in the view
/// ([`View::unread`] names them), and a marker that names one still holds,
/// as on an open ticket.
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
            let refreshing = Mark::State(tehas_ports::State::Refreshing);
            let pr = i
                .changes
                .items
                .iter()
                .find(|c| c.marks.contains(&refreshing))?;
            Some((n, pr.no.get()))
        })
        .collect();
    let part_of = |n: &u64| {
        let names = |e: &&u64| parts(by_number[*e]).contains(n);
        epic_numbers.iter().find(names).copied()
    };
    let unread = unread.iter().map(|n| (*n, part_of(n))).collect();
    View {
        epics,
        loose,
        releases,
        working,
        refreshing,
        unread,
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
    let marks = &item.ticket.digest.marks;
    marks.contains(&Mark::State(tehas_ports::State::Running))
        || item
            .changes
            .items
            .iter()
            .any(|c| queue::mark_of(marks, &c.marks) == PullMark::Wip)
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
        milestone_of(&t.id)?,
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
            let label = ticket::label_of(mark);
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
        .filter(|e| e.added && e.label == READY && ticket::releases(e.actor.as_ref()))
        .map(|e| e.at)
        .max()
        .and_then(|t| u64::try_from(t).ok());
    let hold = ticket::hold_live(&said, ready_at)?;
    let posted = said
        .iter()
        .filter(|c| queue::login::same_login(c.author, &hold.by) && ticket::is_hold(c.markers))
        .map(|c| c.at)
        .max()
        .and_then(|t| i64::try_from(t).ok())?;
    Some((hold, posted))
}

/// Of each ticket the syncs read: its hold with when its comment was posted,
/// if it has one, and when a sync read its notes last with none missed. None
/// where only an older workshop did, which kept no such time.
pub type KeptHolds = BTreeMap<u64, (Option<(Hold, i64)>, Option<i64>)>;

/// The id of the note [`recall`] puts on a ticket. No site gives it.
pub const RECALLED: &str = "industry:kept-hold";

/// Whether the read of `item` left out some of its notes.
pub fn notes_cut(item: &WorkItem) -> bool {
    let notes = item.ticket_comments();
    notes.more || notes.items.len() >= COMMENTS_READ
}

/// Puts the hold among `kept` back on `item` when its notes were cut and
/// those read hold nothing: the note that holds it may be one of the rest. A
/// `tehas:ready` put on since releases it, as any hold.
pub fn recall(item: &mut WorkItem, kept: &KeptHolds) {
    let held = number(item).and_then(|n| kept.get(&n)?.0.as_ref());
    let Some((hold, posted)) = held.filter(|_| notes_cut(item) && hold_of(item).is_none()) else {
        return;
    };
    let digest = &item.ticket.digest;
    let mut note = Comment::new(
        CommentId::new(RECALLED),
        At::new(*posted),
        digest.revision.clone(),
        digest.link.clone(),
    );
    let (body, marker) = ticket::hold(&hold.by, &hold.reason, &hold.waited_on);
    note.author = Some(Account::new(
        Realm::CodeHost,
        Login::new(&hold.by),
        AccountKind::Unknown,
    ));
    note.body = body;
    note.markers = vec![marker];
    let same = item.ticket.digest.key.same_item();
    let own = item.blueprints.iter_mut().find(|b| Some(b.no) == same);
    match own {
        Some(b) => b.comments.items.insert(0, note),
        None => item.notes.items.insert(0, note),
    }
}

/// The most tickets one sync reads again with all of their notes, those
/// untried the longest first. The rest wait for the next.
const WHOLE_MAX: usize = 5;
/// How long before a sync kept what it read the read may have been made, in
/// seconds, the difference of the two hosts' clocks with it.
const READ_SLACK: i64 = 10 * 60;

/// Reads again, with all of their notes, those of `items` whose read left out
/// notes no sync has seen: one of those may hold the ticket. Gives those it
/// did not come to or could not reach, for the next sync.
async fn missed(q: &QueueSite, items: &mut [WorkItem], kept: &KeptHolds) -> BTreeSet<u64> {
    let unseen = |item: &WorkItem, n| {
        let read = kept.get(&n).and_then(|(_, at)| *at);
        let first = item.ticket_comments().items.first();
        let since = read
            .zip(first)
            .map(|(at, c)| (at - READ_SLACK, c.created.secs()));
        notes_cut(item) && since.is_none_or(|(at, first)| first > at)
    };
    let open: BTreeSet<u64> = items.iter().filter_map(number).collect();
    let numbered = items.iter_mut().filter_map(|i| Some((number(i)?, i)));
    let mut due: Vec<(u64, _)> = numbered.filter(|(n, i)| unseen(i, *n)).collect();
    let mut left: BTreeSet<u64> = due.iter().map(|(n, _)| *n).collect();
    {
        let mut tried = q.holders.tried();
        tried.retain(|n, _| open.contains(n));
        due.sort_by_key(|(n, _)| (tried.get(n).copied(), *n));
        due.truncate(WHOLE_MAX);
        tried.extend(due.iter().map(|(n, _)| (*n, net::now())));
    }
    if let Some(line) = waiting(left.len() - due.len()) {
        eprintln!("industry-workshop: {line}");
    }
    let keys: Vec<_> = due
        .iter()
        .map(|(_, i)| i.ticket.digest.key.clone())
        .collect();
    if keys.is_empty() {
        return left;
    }
    let got = blocking(&q.site, WORKSHOP_SYNC, move |h| {
        let mut board = h.board(&QUEUE_ACTOR)?;
        let mut ask = queue_ask();
        ask.depth = Depth::All;
        Ok(keys.iter().map(|k| board.work_item(k, &ask)).collect())
    });
    let got: Vec<_> = got.await.unwrap_or_else(|o| vec![Err(o)]);
    for ((n, item), got) in due.into_iter().zip(got) {
        // One past what a read takes will not read on the next sync either.
        let past = matches!(got, Err(Outcome::Unread(Unread::Cut | Unread::TooLarge)));
        if past || got.is_ok() {
            left.remove(&n);
        }
        match got {
            Ok(whole) => *item = whole,
            Err(o) => {
                eprintln!(
                    "industry-workshop: {}",
                    outcome_says(&unlooked(n, past), &o)
                );
            }
        }
    }
    left
}

/// What the log says of #`n`, whose older comments did not read. `past`: they
/// are more than a read takes, or something beside them is, and will be on
/// the next sync too. A hold that a sync saw before stands either way.
fn unlooked(n: u64, past: bool) -> String {
    let then = match past {
        true => "a hold among them that no sync has seen holds nothing",
        false => "the next syncs look again for a hold among them",
    };
    format!("#{n}: its older comments could not all be read, so {then}")
}

/// What the log says of the `n` tickets that a sync did not come to.
fn waiting(n: usize) -> Option<String> {
    let wait = match n {
        0 => return None,
        1 => "1 ticket waits".to_owned(),
        n => format!("{n} tickets wait"),
    };
    let look = "until a sync looks for a hold among older comments";
    Some(format!("{wait} {look}"))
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
            read.notes_cut = notes_cut(i);
            Some(read)
        })
        .collect()
}

/// The project a clone's `origin` names, as the first of `sites` that
/// reads the remote back names it (`Site::project_of`): a site answers for
/// the remotes of its own host alone. `remote` is what `git remote get-url`
/// prints. Asked again every `every` while no site names it: a site names
/// nothing while its adapter is not up, as on a host's start, so that
/// answer is not the last word. `say` is told the reason it waits, once
/// while it stands, in plain words that leave the remote out, since it may
/// carry a credential. Err, in such words too, only for a line that is no
/// git remote, which no second ask makes one.
pub async fn project_of_origin_kept(
    sites: Vec<Arc<dyn Site>>,
    remote: &str,
    every: std::time::Duration,
    mut say: impl FnMut(&str),
) -> Result<String, String> {
    let remote = origin_remote(remote)?;
    let mut said = None;
    loop {
        match ask_origin(sites.clone(), remote.clone()).await {
            Ok(project) => return Ok(project),
            Err(why) => {
                if said.as_ref() != Some(&why) {
                    say(&why);
                    said = Some(why);
                }
            }
        }
        tokio::time::sleep(every).await;
    }
}

/// The git remote `remote` is, as `git remote get-url` prints it.
fn origin_remote(remote: &str) -> Result<GitRemote, String> {
    GitRemote::new(remote.trim()).map_err(|_| "origin is no git remote".to_owned())
}

/// One ask of `sites` for the project `remote` names, the first that names
/// it giving it.
async fn ask_origin(sites: Vec<Arc<dyn Site>>, remote: GitRemote) -> Result<String, String> {
    // A site answers over its host's socket: off the runtime, as a pass.
    let asked =
        tokio::task::spawn_blocking(move || sites.iter().find_map(|site| site.project_of(&remote)));
    let named = match asked.await {
        Ok(named) => named,
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Err(_) => return Err("the adapter was not asked what origin names".to_owned()),
    };
    named
        .map(|project| project.as_str().to_owned())
        .ok_or_else(|| "the adapter names no project of origin".to_owned())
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
    pub stalls: queue::Stalls,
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
    /// The cycles the factory's status says are running; of a stale one the
    /// last count known, where that is the higher.
    pub running: u32,
    /// `running` is all that run: the status was not stale.
    pub runs_whole: bool,
    /// Whether the factory is paused, by its status; none where that does not say.
    pub paused: Option<bool>,
    /// What the factory says holds its starts.
    pub hold: Option<queue::Hold>,
    /// Each open issue's creation, in seconds since the epoch.
    pub created: BTreeMap<u64, i64>,
    /// Each open ticket as read, by number: a ticket page paints first from
    /// it, before it reads the ticket again.
    pub open: BTreeMap<u64, WorkItem>,
    /// Whose hold counts (`holders::judge`).
    pub judged: Judged,
    /// Which epics' texts do not count.
    pub epics: Epics,
    /// Each open ticket whose read failed, with how: it is in no view, and
    /// keeps its kept state (never read as closed). [`outcome_clause`] says
    /// it to a person.
    pub unread: BTreeMap<u64, Outcome>,
    /// The answer the sync read, which the fields pass reads too.
    pub work: Arc<OpenWork>,
    /// When the read of `work` began, in Unix seconds: the time of the
    /// read, so the queue's `generatedAt` and `age` are the read's, not
    /// the sync's.
    pub read_at: i64,
}

/// What the queue of one factory is kept by.
#[derive(Clone, Copy)]
pub struct Rules<'a> {
    /// Its size's `concurrency`.
    pub lanes: u32,
    /// The cycles that ran by the last sync, for a status that does not say
    /// all that run now ([`running`]).
    pub known_running: u32,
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
    pub stalls: &'a queue::Stalls,
    /// The holds the last sync kept (`Store::holds`), for [`recall`].
    pub holds: &'a KeptHolds,
}

/// The factory's status, by the road that its record names now. One that leaves
/// out a fact is refused: taken for an answer it would say that nothing runs.
async fn status(factory: &Factory) -> Result<StatusAnswer, String> {
    let read = async { factory.reads()?.status().await };
    let status = read.await.map_err(|e| {
        let why = factory_words::unread(factory, &e);
        format!("the factory's status could not be read: {why}")
    })?;
    status.answer().cloned().ok_or_else(|| {
        "the factory's status could not be read: it leaves out a fact that the queue rests on"
            .to_owned()
    })
}

/// The cycles of a factory as its status has them.
#[derive(Clone, Copy)]
struct Runs {
    count: u32,
    /// They are all that run. Only then is a slot that they leave free.
    is_whole: bool,
}

/// How many cycles the factory says are running. A stale answer says nothing
/// of now, and over MCP one that could not read all of its cycles is stale:
/// the last count `known` stands then, where it is the higher.
/// An answer without a status, or of another repository, is refused, and
/// the start order is left as it is.
fn running(status: &StatusAnswer, repo: &str, known: u32) -> Result<Runs, String> {
    let status = status.status()?;
    status.health()?;
    if let Some(r) = status.repo.as_deref()
        && !r.is_empty()
        && !r.eq_ignore_ascii_case(repo)
    {
        return Err(format!(
            "the factory's status is of {}, not {repo}: another factory answers where this one is read",
            factory_words::quoted(r)
        ));
    }
    let building = status.queue.building.unwrap_or(0);
    let listed = u32::try_from((status.running() as u64).max(building)).unwrap_or(u32::MAX);
    let is_whole = !status.is_stale();
    Ok(Runs {
        count: if is_whole { listed } else { listed.max(known) },
        is_whole,
    })
}

/// The most decisions one sync reads, the most `factory_decisions` gives.
const DECISIONS: u32 = 200;

/// The newest decision of each issue the factory's dispatcher logged, as
/// the stall rule reads it (`queue::stall`).
async fn decisions(factory: &Factory) -> Result<BTreeMap<u64, queue::Decided>, String> {
    use factory_api::mcp::DecisionKind;
    use queue::{Decided, Said};
    let read = async { factory.reads()?.decisions(DECISIONS).await };
    let read = read.await.map_err(|e| {
        let why = factory_words::unread(factory, &e);
        format!("the factory's decisions could not be read: {why}")
    })?;
    Ok(read
        .newest()
        .into_iter()
        .filter_map(|(n, d)| {
            let said = match d.decision {
                DecisionKind::Skip | DecisionKind::Hold => Said::Refused,
                DecisionKind::Wait => Said::Waits,
                _ => Said::Other,
            };
            let reason = factory_words::kept(d.reason.as_deref().unwrap_or_default());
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
        "the factory refused it on {} syncs running while it was first and a lane was free: {}",
        queue::SYNCS,
        factory_words::quoted(reason)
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
        reason: Some(gate_client::ORDER_REASON.to_owned()),
    };
    if !shown.holds(&asked) {
        return Err(format!(
            "the factory holds another start order than the one sent: {:?}",
            shown.order
        ));
    }
    Ok(shown)
}

/// The epics among the open `items`, as the milestones read them.
pub(crate) fn epics_of(items: &[WorkItem]) -> Vec<crate::milestones::Epic> {
    let epics = items.iter().filter(|i| is_open(i) && is_epic(i));
    let epic = |item: &WorkItem| {
        Some(crate::milestones::Epic {
            number: number(item)?,
            title: title(item),
            milestone: item
                .ticket
                .digest
                .target
                .as_ref()
                .and_then(|t| milestone_of(&t.id)),
            parts: parts(item),
        })
    };
    epics.filter_map(epic).collect()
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
            let named = queue::paths(&i.ticket.text);
            (!named.is_empty()).then_some((n, named))
        })
        .collect()
}

/// The most changed files of one pull request the start hold reads. Past
/// it the pull request may change anything, as the refresh hold reads it
/// (`industry_loop::FILES_MAX`).
pub const FILES_MAX: u32 = 100;

/// The files each of `prs` changes, by change, for the start hold (#824;
/// the lead's ruling 5 of slice 18): only the changes a held ticket's
/// refresh is asked for or runs on, nothing read when there are none. Each
/// change's files are read by themselves, one `CodeHost::changed_files` a
/// change up to [`FILES_MAX`]: the board's `open_changes` by numbers is an
/// ask the adapter host sends nothing for. The read fails closed, for the
/// one change: a change whose files are past the bound, do not read, are not
/// found or are refused (`Refused(Unsupported)` from a site that cannot list
/// them) is left out, so it counts as changing every path and its hold
/// stands. A failure of the site itself (unreachable, late, spent, signed
/// out, forbidden) fails the whole read.
pub async fn pull_files(
    q: &QueueSite,
    prs: &BTreeSet<u64>,
) -> Result<BTreeMap<u64, Vec<String>>, Outcome> {
    let numbers: Vec<ChangeNo> = prs.iter().filter_map(|n| ChangeNo::new(*n)).collect();
    if numbers.is_empty() {
        return Ok(BTreeMap::new());
    }
    let bound = Bound::new(FILES_MAX).unwrap_or(tehas_ports::ALL_MAX);
    blocking(&q.site, WORKSHOP_SYNC, move |h| {
        let mut code = h.code_host(&QUEUE_ACTOR)?;
        let mut out = BTreeMap::new();
        for no in numbers {
            match code.changed_files(no, bound) {
                Ok(files) => {
                    let paths = files.into_items().into_iter();
                    let paths = paths.map(|f| f.path.as_str().to_owned()).collect();
                    out.insert(no.get(), paths);
                }
                Err(Outcome::Unread(_) | Outcome::NotFound | Outcome::Refused(_)) => {}
                Err(o) => return Err(o),
            }
        }
        Ok(out)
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
            reserved.contains(&n) && ticket::starts(|m| marks.contains(m))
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
    let got = blocking(&q.site, WORKSHOP_SYNC, move |h| {
        let mut w = h.ticket_writes(&QUEUE_ACTOR)?;
        let epic = Mark::Epic;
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
/// The factory's status is read first: when it cannot be read, nothing changes.
/// The open tickets are read through the board as the factory's account,
/// on the seam's pass, which keeps nothing; a ticket that did not
/// read is left out of the view alone, never read as closed, and a marker
/// naming it still holds; while one does not read, every ticket that names
/// a path is held ([`unread_holds`]) and the order is never cleared. The
/// factory gets the whole ranking by `tehas
/// order set --only`, so an issue the rule holds back does not start. No
/// mark of order is written or read.
pub async fn sync(
    q: &QueueSite,
    factory: &Factory,
    repo: &str,
    order: &Order,
    rules: &Rules<'_>,
) -> Result<SyncReport, String> {
    let status = status(factory).await?;
    let runs = running(&status, repo, rules.known_running)?;
    let live = Live::of(&status);
    let (decided, decisions_unread) = match decisions(factory).await {
        Ok(d) => (Some(d), None),
        Err(why) => (None, Some(why)),
    };
    let (work, read_at) = open_work(q, OPEN_REUSE)
        .await
        .map_err(|o| outcome_says("the open tickets' read", &o))?;
    let (mut items, unread) = split_work(&work);
    let missed = match rules.managed {
        Some(_) => missed(q, &mut items, rules.holds).await,
        None => BTreeSet::new(),
    };
    let judged = holders::judge(q, &items, rules.markers, net::now()).await;
    let mut epics = Epics::default();
    for item in &mut items {
        ticket::settle(item, &judged.strangers);
        recall(item, rules.holds);
        epics.settle(item, &judged, rules.markers);
    }
    // One that an epic which counts names too moves with that epic.
    for part in items.iter().filter(|i| is_epic(i)).flat_map(parts) {
        epics.left_out.remove(&part);
    }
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
    let stalls = rules.stalls.step(&queue::Seen {
        decided,
        first: picked.ranked.first().copied(),
        free: runs.is_whole && runs.count < rules.lanes,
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
    let next = if runs.is_whole {
        picked.first(rules.lanes, runs.count)
    } else {
        Vec::new()
    };
    let mut tickets = match rules.managed {
        Some(_) => ticket_reads(&items, &view),
        None => Vec::new(),
    };
    for t in &mut tickets {
        t.missed = missed.contains(&t.issue);
    }
    let created = items
        .iter()
        .filter_map(|i| Some((number(i)?, created(i))))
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
        judged,
        epics,
        labelled,
        unlabelled,
        tickets,
        running: runs.count,
        runs_whole: runs.is_whole,
        paused: status.lines().ok().and_then(|l| l.paused),
        hold: status
            .lines()
            .ok()
            .and_then(|l| l.hold)
            .and_then(standing::hold),
        created,
        open,
        unread,
        work,
        read_at,
    })
}

/// The pair of a token into `dir`, when the token made one.
fn write_pair(dir: &Path, files: Result<[(&'static str, String); 2], String>) -> io::Result<()> {
    let files = files.map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    for (name, text) in files {
        settings::write_atomic(&dir.join(name), text.as_bytes(), 0o600)?;
    }
    Ok(())
}

/// The pair goes: a keeper that can hold no token leaves no old one lying
/// about. Files that were never written are the settled state.
fn clear_pair(dir: &Path, names: [&str; 2]) -> io::Result<()> {
    for name in names {
        match fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            r => r?,
        }
    }
    Ok(())
}

/// The opening of a repository's credential port, as the pull keeper asks
/// it: production hands [`pull_port`]; a law hands a port that answers
/// from its own script and records what it was asked.
pub type PortOf = Arc<dyn Fn(&str) -> Result<Box<dyn Credentials>, String> + Send + Sync>;

/// The credential port of `repo` as the road opens it: the vetted entry
/// gates the ride, and the host of `repo`'s row signs the App's assertion
/// from the holder it stands with. Err names why, with no token in it.
pub fn pull_port(repo: &str) -> Result<Box<dyn Credentials>, String> {
    let entry =
        adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD).map_err(|e| format!("{repo}: {e}"))?;
    Ok(Box::new(port_site::sites::Sites::open_credentials(
        repo, &entry,
    )?))
}

/// The credential port of a keeper's loop: when the boot named its rows
/// file, the port opens at the rows and state folder of the run, the ones
/// its sites opened at too (the row's sockets stand beside its rows file),
/// so a keeper asks the same host as every other site of the boot; with no
/// rows named the port is the shipped road, [`pull_port`]. The same vetted
/// entry gates the ride either way. Err names why, with no token in it.
pub fn keeper_port(rows: Option<PathBuf>) -> PortOf {
    match rows {
        None => Arc::new(pull_port),
        Some(rows) => Arc::new(move |repo: &str| {
            let entry = adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD)
                .map_err(|e| format!("{repo}: {e}"))?;
            let port = port_site::sites::Sites::open_credentials_at(
                &rows,
                rows.parent().unwrap_or(Path::new(".")),
                repo,
                &entry,
            )?;
            Ok(Box::new(port))
        }),
    }
}

/// What one check of the pull's `dir` decided. No `Debug`: nothing of a
/// token prints.
pub enum PullPass {
    /// The pair stands on `token` until `until`, the mint's answered end,
    /// asked at `asked`: the second the credential port was last asked for
    /// it. A pass that kept without asking hands the old `asked` back; a
    /// pass that minted answers with its own `now`.
    Holds(String, At, i64),
    /// A failure that passes while the held token lives: pair and token
    /// stay, the line is said once, the next check asks again.
    Passes(String),
    /// The pull stands without a token, in these words. The written pair
    /// went with this pass, so no old token lies about.
    Stands(String),
}

/// What the pull keeper last said of its `dir`: a standing refusal is the
/// shape of the world
/// while the port refuses, not a fault to act on, so the queue's `Notice`
/// says it once while it stands and the working again once after.
#[derive(Default)]
pub struct Stood {
    notice: Notice,
    stood: Option<String>,
}

impl Stood {
    /// The line to log: `why` when the pull stands (none while the same
    /// reason stands already said), None when it holds its token.
    pub fn pass(&mut self, why: Option<&str>) -> Option<String> {
        match why {
            Some(why) if self.stood.as_deref() == Some(why) => None,
            Some(why) => {
                self.stood = Some(why.to_owned());
                self.notice.failed(why)
            }
            None => {
                self.stood = None;
                self.notice.worked().map(str::to_owned)
            }
        }
    }
}

/// One check of the pull's `dir`, at `now` (seconds since the epoch): the
/// row of the settings repository must stand through `sites`, and its
/// credential port must answer a files token over that repository alone.
/// A held token with at least half of its answered life left is kept and
/// asks nothing; when it renews, the new answer's end decides the next
/// time, never a time made up here. While the held token's true end has
/// not come, a failure that passes (a failed open, [`Outcome::Unavailable`],
/// [`Outcome::Spent`], [`Outcome::Unread`]) keeps pair and token and asks
/// again next check; what is not named passing, and every failure past the
/// true end, takes the pair away. The token goes to `scrub` before a write.
/// The pair is the two files git's credential helper reads
/// ([`port_site::entry::git_files`]), which the unit of the pull names.
pub fn pull_pass(
    sites: &SiteOf,
    open: &PortOf,
    dir: &Path,
    scrub: &Known,
    repo: &str,
    held: Option<(&str, At, i64)>,
    now: i64,
) -> PullPass {
    let stood = |why: String| {
        let _ = clear_pair(dir, GIT_FILES);
        PullPass::Stands(format!("{repo}: the settings pull stands: {why}"))
    };
    let passed = |why: String| {
        if held.is_some_and(|(_, until, _)| now < until.secs()) {
            PullPass::Passes(format!("{repo}: the pull stands on its held token: {why}"))
        } else {
            stood(why)
        }
    };
    if let Err(e) = sites(repo) {
        return stood(format!("the settings repository is gone: {e}"));
    }
    if let Some((token, until, asked)) = held
        && now < until.secs()
        && 2 * (until.secs() - now) >= until.secs() - asked
    {
        return PullPass::Holds(token.to_owned(), until, asked);
    }
    let mut port = match open(repo) {
        Ok(port) => port,
        Err(e) => return passed(format!("the credential port: {e}")),
    };
    let minted = match port.mint(Scope::Files) {
        Ok(minted) => minted,
        Err(o) => {
            let why = format!("the mint: {o:?}");
            if matches!(
                o,
                Outcome::Unavailable { .. } | Outcome::Spent { .. } | Outcome::Unread(..)
            ) {
                return passed(why);
            }
            return stood(why);
        }
    };
    if minted.scope != Scope::Files {
        return stood(format!(
            "the mint answered a wider scope: {:?}",
            minted.scope
        ));
    }
    if !minted.project.as_str().eq_ignore_ascii_case(repo) {
        return stood(format!(
            "the mint answered another repository: {}",
            minted.project.as_str()
        ));
    }
    if minted.token.until.secs() <= now {
        return stood("the answered token is past its end".to_owned());
    }
    let token = minted.token.secret.expose();
    if held.is_some_and(|(old, _, _)| old == token) {
        return PullPass::Holds(token.to_owned(), minted.token.until, now);
    }
    scrub.rotate(token);
    if let Err(e) = write_pair(dir, git_files(token)) {
        return stood(format!("{e}"));
    }
    PullPass::Holds(token.to_owned(), minted.token.until, now)
}

#[cfg(test)]
mod tests {
    use super::{unlooked, waiting};

    /// The log names no cause that it does not know, and says nothing of a
    /// hold that a sync saw before.
    #[test]
    fn the_log_says_what_no_sync_has_looked_at() {
        assert_eq!(
            unlooked(7, true),
            "#7: its older comments could not all be read, so a hold among them that no sync has seen holds nothing"
        );
        assert_eq!(
            unlooked(7, false),
            "#7: its older comments could not all be read, so the next syncs look again for a hold among them"
        );
        let wait = "until a sync looks for a hold among older comments";
        assert_eq!(waiting(0), None);
        assert_eq!(waiting(1), Some(format!("1 ticket waits {wait}")));
        assert_eq!(waiting(45), Some(format!("45 tickets wait {wait}")));
    }
}
