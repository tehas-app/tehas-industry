//! The tickets port: tickets, their marks, history, blockers, parts and
//! targets, and its two traits, `Tickets` and `TicketWrites`.

use std::num::{NonZeroU32, NonZeroU64};

use serde::{Deserialize, Serialize};

use crate::mark::unknown_tag;
use crate::{
    unknown, Account, AccountId, Applied, At, Body, Bound, ChangeDigest, ChangeNo, Cites, Closed,
    Comment, CommentId, CommitId, Cursor, Depth, Did, Edit, Got, Item, ItemName, Kind, LabelNames,
    Mark, MarkId, MarkName, MarkSpec, Marker, MarkerEdit, MarkerKey, MarkerKind, Outcome, Posted,
    Priority, ProjectName, Ref, Refusal, Relation, Reports, Revision, StableId, TargetId,
    TicketKey, Took, WebLink, Whole, Window, Within,
};

/// Whether a ticket is open, and why it closed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TicketState {
    /// Open.
    Open,
    /// Closed, for this reason.
    Closed(CloseReason),
}

/// Why a ticket closed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CloseReason {
    /// Its work is done.
    Done,
    /// It will not be done.
    NotPlanned,
    /// Another ticket asks the same.
    Duplicate(TicketKey),
}

/// A ticket's fields without its text, notes or history.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TicketDigest {
    /// The ticket.
    pub key: TicketKey,
    /// Its title.
    pub title: String,
    /// Open, or closed and why.
    pub state: TicketState,
    /// The site's type of ticket, if it has one.
    pub kind: Option<Kind>,
    /// How soon it is to be worked on.
    pub priority: Priority,
    /// The marks it carries now.
    pub marks: Vec<Mark>,
    /// The site's own names of the labels the ticket carries now, every
    /// one, in the site's order: a name no mark can have among them. For
    /// display alone, never a decision input: a caller decides on `marks`
    /// (Decided 130). Empty where the read gave none.
    #[serde(default)]
    pub labels: Vec<String>,
    /// The marks it carries now, each with the id the board read saw, as
    /// the `marks` read answers them: the credit judge checks the pin
    /// against these too (#4020). The answer names each mark the ticket
    /// carries with the id the board saw: on a ticket that carries marks,
    /// an empty list is refused as malformed (#4112). Empty only when the
    /// ticket carries no mark. A decision input unlike `labels`, and a second
    /// look at the same labels: the board's own view, not a new read.
    // Unlike a withheld field, which enforces nothing: a digest without the
    // field reads it empty, so it is refused there too.
    #[serde(default)]
    pub marks_held: Vec<MarkHeld>,
    /// The target, with its title as the site names it now.
    pub target: Option<TargetName>,
    /// Who filed it; None where the site names nobody.
    pub author: Option<Account>,
    /// How its author stands to the project, as the site records it with
    /// the item; None where the site does not say.
    #[serde(default)]
    pub author_relation: Option<Relation>,
    /// The ticket it is a part of: P exactly when the `parts` read of P
    /// holds this ticket. None when it is a part of none.
    #[serde(default)]
    pub parent: Option<Ref<TicketKey>>,
    /// The item's own id on the site, which the adapter promises survives
    /// a move of the item. A law on it: no two items give one. None where
    /// the site names none or the read did not ask; absent is allowed and
    /// proves nothing.
    #[serde(default)]
    pub stable_id: Option<StableId>,
    /// Where the site itself holds the item's page. None where the read
    /// gave none; a caller that must show a page takes `link`.
    #[serde(default)]
    pub url: Option<WebLink>,
    /// The stable id of the ticket this one is a part of, where the site
    /// has one and the read took it. None where it is a part of none, or
    /// where the parent's stable id is unknown: `parent` says which of the
    /// two.
    #[serde(default)]
    pub parent_stable_id: Option<StableId>,
    /// When it was filed.
    pub created: At,
    /// When the site last saw the ticket change, as it records it: a
    /// caller compares it with a time it stored.
    pub updated: At,
    /// Equal revisions mean the ticket did not change. It moves when the
    /// title or the text changes; marks and notes do not move it
    /// (Decided 111).
    pub revision: Revision,
    /// Where a person opens it.
    pub link: WebLink,
}

new!(
    TicketDigest {
        key: TicketKey,
        state: TicketState,
        created: At,
        updated: At,
        revision: Revision,
        link: WebLink
    },
    title,
    kind,
    priority,
    marks,
    labels,
    marks_held,
    target,
    author,
    author_relation,
    parent,
    stable_id,
    url,
    parent_stable_id
);

/// A ticket's target as the site names it now: its id, its title, whether
/// it is open and when it is due. No number: `target-id` is opaque.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TargetName {
    /// The target.
    pub id: TargetId,
    /// Its title.
    pub title: String,
    /// It is open; None where the read did not say.
    #[serde(default)]
    pub open: Option<bool>,
    /// When it is due; None when it has no date or the read did not say.
    #[serde(default)]
    pub due: Option<At>,
}

new!(
    TargetName {
        id: TargetId,
        title: String
    },
    open,
    due
);

/// A ticket, read whole to the depth asked.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Ticket {
    /// Its fields.
    pub digest: TicketDigest,
    /// The ticket's own text, without our markers. Where ticket and
    /// blueprint are one item, the blueprint's body; a caller reads it from
    /// the port it means.
    pub text: String,
    /// The text as the site holds it, our markers in it, whole at every
    /// `depth`. None when the site or the reader gives none. An adapter may
    /// fill it from more than one read of the site, and two reads of one item
    /// may differ in line ends. A rule that compares raw texts from two reads
    /// compares their sums with carriage returns dropped, never the bytes. A
    /// site that keeps one text for every read gives no test the difference to
    /// show.
    #[serde(default)]
    pub raw: Option<String>,
    /// When it closed, if it is closed.
    pub closed: Option<At>,
    /// What closed it, from the newest close in its history.
    pub closer: Option<Closer>,
    /// Its parts, whole at every depth, depth cut included: as the `parts`
    /// read answers. Past the read's bound the ticket is `unread` of `cut`,
    /// never a short list.
    pub parts: Vec<Part>,
    /// What it waits on, whole at every depth as `parts` is: as
    /// the `blockers` read answers.
    pub blockers: Vec<Blocker>,
    /// The accounts it is assigned to.
    pub assignees: Vec<Account>,
    /// Our markers in the ticket's own text, apart from `text`.
    pub markers: Vec<Marker>,
    /// Changes that name this ticket in their text, as the site records it.
    pub mentioned_by: Vec<Ref<ChangeNo>>,
    /// Oldest first. Of two events in one second an addition sorts before a
    /// removal; of two of one kind the later in the site's answer wins.
    /// As much as the read asked: the history window its depth gives, or
    /// the one given beside it. depth cut takes none: empty, with `more`.
    pub history: Took<TicketEvent>,
}

new!(
    Ticket {
        digest: TicketDigest
    },
    text,
    raw,
    closed,
    closer,
    parts,
    blockers,
    assignees,
    markers,
    mentioned_by,
    history
);

/// A part of a ticket, and whether it is open.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Part {
    /// The part. An open one the reader may not see is `elsewhere`, with
    /// the project `unknown/unknown` and the item `unknown`: the item tells
    /// it. There is one entry for each, equal to the next, with no title and
    /// no link.
    pub key: Ref<TicketKey>,
    /// It is open.
    pub open: bool,
    /// Its title; None for a part the reader may not see, as of a
    /// project outside this one.
    #[serde(default)]
    pub title: Option<String>,
    /// Where a person opens it; None where the reader may not see the
    /// part, as for its `title`.
    #[serde(default)]
    pub link: Option<WebLink>,
}

new!(
    Part {
        key: Ref<TicketKey>,
        open: bool
    },
    title,
    link
);

/// Since when a ticket is a part of the parent it has now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PartSince {
    /// The ticket it is a part of now, as its digest's `parent` says, from
    /// the same answer as `since`. None when it is a part of none: then
    /// `since` and `by` are none too.
    pub parent: Option<Ref<TicketKey>>,
    /// When its newest link to that parent was made or, if later, when it
    /// moved into this project. None where the site shows no such link or
    /// gives it no time: no proof that the link is an old one.
    #[serde(default)]
    pub since: Option<At>,
    /// Who made that link or that move. None where `since` is none, and
    /// where the site names nobody.
    #[serde(default)]
    pub by: Option<Account>,
}

new!(PartSince {}, parent, since, by);

/// A blocker may be a change where the site lets a ticket wait on one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Blocker {
    /// What the ticket waits on. An open one the reader may not see is
    /// `elsewhere`, with the project `unknown/unknown` and the item
    /// `unknown`: the item tells it. There is one entry for each, equal to
    /// the next.
    pub on: Ref<Item>,
    /// Its state.
    pub state: BlockerState,
}

new!(Blocker { on: Ref<Item>, state: BlockerState });

/// The state of what a ticket waits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BlockerState {
    /// Open.
    Open,
    /// Closed.
    Closed,
    /// A change, merged.
    Merged,
}

/// Who or what closed a ticket. It may grow: a match on it outside this
/// copy has an arm for the rest, and that arm names no closer.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Closer {
    /// A merged change that said it closes it.
    Change {
        /// The change.
        no: ChangeNo,
        /// It was merged.
        merged: bool,
    },
    /// A commit that said it closes it.
    Commit(CommitId),
    /// An account, by hand.
    Account(Account),
    /// A change of another project that said it closes it: no number of
    /// this project names it, so it is named as the site names it there,
    /// with its link. An adapter answers it with every field the record
    /// names; a field added later is a new version of the world.
    #[non_exhaustive]
    ChangeElsewhere {
        /// The other project.
        project: ProjectName,
        /// The change there, for display.
        item: ItemName,
        /// Where a person opens it.
        link: WebLink,
    },
    /// A closer this copy does not know: it names no closer.
    #[serde(
        untagged,
        deserialize_with = "unknown::read_external",
        serialize_with = "unknown::write_external"
    )]
    Unknown,
}

impl Closer {
    /// A change of another project that closed the ticket.
    pub fn change_elsewhere(project: ProjectName, item: ItemName, link: WebLink) -> Self {
        Self::ChangeElsewhere {
            project,
            item,
            link,
        }
    }
}

/// One event of a ticket's history.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TicketEvent {
    /// What happened.
    pub what: Happened,
    /// None when the site names nobody, as for a deleted account.
    pub by: Option<Account>,
    /// When, if the site says.
    pub at: Option<At>,
    /// For a mark that went on or came off, the site's id of that mark,
    /// as the `marks` read names it: a mark renamed to one of ours keeps
    /// its old id, so it is not ours. None where the site gave no id: the
    /// caller then compares the `marks` read's id for that mark with its
    /// pin, and refuses the mark when they differ or the mark has no pin.
    /// The ticket's current marks carry no ids and prove nothing. A mark
    /// `marks` does not list, or every mark when `marks` cannot be read, is
    /// refused for that read, and so is an event with an id whose mark is
    /// refused.
    #[serde(default)]
    pub mark_id: Option<MarkId>,
    /// The site's own id of this event, None where the site gave none. A
    /// caller that credits an approval treats None as no proof. Two reads
    /// of one event may give different ids where the site keeps an older
    /// form of id, so a rule that compares ids from two reads treats a
    /// mismatch as no proof and refuses.
    #[serde(default)]
    pub event_id: Option<crate::EventId>,
}

new!(TicketEvent { what: Happened }, by, at, mark_id, event_id);

/// What happened to a ticket.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
#[non_exhaustive]
pub enum Happened {
    /// A mark went on.
    Marked(Mark),
    /// A mark came off.
    Unmarked(Mark),
    /// The type was set, or taken off.
    Kind(Option<Kind>),
    /// The priority was set.
    Priority(Priority),
    /// It began to wait on this.
    BlockerAdded(Ref<Item>),
    /// It stopped waiting on this.
    BlockerRemoved(Ref<Item>),
    /// An account was assigned.
    Assigned(Account),
    /// An account was unassigned.
    Unassigned(Account),
    /// The target was set, or taken off.
    Targeted(Option<TargetId>),
    /// The title changed.
    Retitled {
        /// The title before.
        from: String,
        /// The title after.
        to: String,
    },
    /// It closed.
    Closed {
        /// Why.
        reason: CloseReason,
        /// What closed it, if the site says.
        closer: Option<Closer>,
    },
    /// It was reopened.
    Reopened,
    /// An event this copy does not know, and a ticket's move into this
    /// project. A caller takes every event given as this for such a move: an
    /// approval given before it, or in the same second, counts no longer,
    /// and where the event has no time no approval counts. So an adapter
    /// gives as this the move, once the site shows it, and an event of a
    /// case above that it cannot read whole, and nothing else. It leaves out
    /// an event of a sort no case here is about, such as a mention, and one
    /// of a mark that no `mark` can be.
    #[serde(
        untagged,
        deserialize_with = "unknown::read_any",
        serialize_with = "unknown_tag"
    )]
    Unknown,
}

impl Happened {
    /// The kind of this event, as a history read's filter names it.
    pub fn kind(&self) -> HappenedKind {
        match self {
            Happened::Marked(_) => HappenedKind::Marked,
            Happened::Unmarked(_) => HappenedKind::Unmarked,
            Happened::Kind(_) => HappenedKind::Kind,
            Happened::Priority(_) => HappenedKind::Priority,
            Happened::BlockerAdded(_) => HappenedKind::BlockerAdded,
            Happened::BlockerRemoved(_) => HappenedKind::BlockerRemoved,
            Happened::Assigned(_) => HappenedKind::Assigned,
            Happened::Unassigned(_) => HappenedKind::Unassigned,
            Happened::Targeted(_) => HappenedKind::Targeted,
            Happened::Retitled { .. } => HappenedKind::Retitled,
            Happened::Closed { .. } => HappenedKind::Closed,
            Happened::Reopened => HappenedKind::Reopened,
            Happened::Unknown => HappenedKind::Unknown,
        }
    }
}

/// The kind of a `happened`, without its content: what a history read
/// takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum HappenedKind {
    /// A mark went on.
    Marked,
    /// A mark came off.
    Unmarked,
    /// The type was set, or taken off.
    Kind,
    /// The priority was set.
    Priority,
    /// It began to wait on something.
    BlockerAdded,
    /// It stopped waiting on something.
    BlockerRemoved,
    /// An account was assigned.
    Assigned,
    /// An account was unassigned.
    Unassigned,
    /// The target was set, or taken off.
    Targeted,
    /// The title changed.
    Retitled,
    /// It closed.
    Closed,
    /// It was reopened.
    Reopened,
    /// An event this copy does not know: it takes every event given as
    /// happened `unknown`, a ticket's move into this project among them,
    /// each of which ends the approvals before it. An adapter whose site
    /// moves tickets but does not show the move refuses a read that names
    /// this kind, `refused` of `unsupported`: it never answers as if there
    /// was none. One whose site moves no ticket, or files a moved one as new
    /// with nothing from before, has none to give.
    #[serde(other)]
    Unknown,
}

/// A target: a set of tickets with a title and maybe a due date.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Target {
    /// The target.
    pub id: TargetId,
    /// Its title.
    pub title: String,
    /// When it is due, if it has a date.
    pub due: Option<At>,
    /// When it was made.
    pub created: At,
    /// It is open.
    pub open: bool,
    /// How many of its tickets are open.
    pub open_count: u32,
    /// How many of its tickets are closed.
    pub closed_count: u32,
}

new!(
    Target {
        id: TargetId,
        title: String,
        created: At
    },
    due,
    open,
    open_count,
    closed_count
);

/// A change to a target.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TargetEdit {
    /// A new title.
    Retitle(String),
    /// A new due date, or none.
    Due(Option<At>),
    /// Close it.
    Close,
    /// Open it again.
    Reopen,
}

/// Which tickets a list takes. Every field narrows; a filter that narrows
/// nothing takes every ticket.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Filter {
    /// Open or closed tickets alone.
    pub open: Option<bool>,
    /// Tickets carrying every one of these marks.
    pub carrying: Vec<Mark>,
    /// Tickets carrying at least one of these marks. Empty narrows
    /// nothing. Beside `carrying`, a ticket must meet both.
    #[serde(default)]
    pub carrying_any: Vec<Mark>,
    /// Tickets of this type.
    pub kind: Option<Kind>,
    /// Tickets of this target.
    pub target: Option<TargetId>,
    /// Tickets that wait on the named one: the items it blocks. These
    /// are the tickets whose own blockers hold the named ticket.
    pub blocker: Option<TicketKey>,
    /// Tickets that are parts of the named one: its parts. These are the
    /// tickets whose parent is the named ticket.
    pub part: Option<TicketKey>,
    /// Tickets whose text mentions the named one. What the site reads as
    /// a mention of the ticket is the site's own.
    pub mention: Option<TicketKey>,
}

/// A ticket to file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NewTicket {
    /// Its title.
    pub title: String,
    /// Its text.
    pub text: Body,
    /// Our markers, beside the text.
    pub markers: Vec<Marker>,
    /// The marks it carries.
    pub marks: Vec<Mark>,
    /// Its type, if any.
    pub kind: Option<Kind>,
    /// How soon it is to be worked on.
    pub priority: Priority,
    /// Its target, if any.
    pub target: Option<TargetId>,
    /// The ticket it is a part of, if any.
    pub parent: Option<TicketKey>,
}

/// The parts of one press or one decision, applied in this order. The one
/// path by which marks go on and off a ticket, acts included. The note part
/// is written when `note` or `markers` is given: its text, and its markers
/// beside it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Step {
    /// The note's text.
    pub note: Option<String>,
    /// Our markers, beside the note.
    pub markers: Vec<Marker>,
    /// The marks to take off.
    pub unmark: Vec<Mark>,
    /// The marks to put on.
    pub mark: Vec<Mark>,
    /// Close the ticket, for this reason.
    pub close: Option<CloseReason>,
}

/// One part of a `step`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StepPart {
    /// The note, with its markers.
    Note,
    /// A mark taken off.
    Unmark(Mark),
    /// A mark put on.
    Mark(Mark),
    /// The close.
    Close,
}

/// A ticket that closed, with what closed it and its size of work.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ClosedTicket {
    /// Its fields.
    pub digest: TicketDigest,
    /// When it closed.
    pub closed: At,
    /// What closed it, if the site says.
    pub closer: Option<Closer>,
    /// How many parts it has.
    pub part_count: u32,
    /// The merged changes that closed it, with their size. Empty where
    /// tickets are not on the code host: the board's `closed-work` joins
    /// them.
    pub merged: Vec<ChangeDigest>,
}

new!(
    ClosedTicket {
        digest: TicketDigest,
        closed: At
    },
    closer,
    part_count,
    merged
);

/// A ticket's change since a cursor: its digest, its text and its close.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TicketChange {
    /// Its fields.
    pub digest: TicketDigest,
    /// Its text, without our markers.
    pub text: String,
    /// When it closed, if it is closed.
    pub closed: Option<At>,
    /// Its parts, whole, as `parts` answers them. Past the read's bound
    /// the whole delta is `Unread(TooLarge)`.
    #[serde(default)]
    pub parts: Vec<Part>,
}

new!(
    TicketChange {
        digest: TicketDigest
    },
    text,
    closed,
    parts
);

/// Tickets and notes changed since a cursor, and where to read on from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TicketDelta {
    /// The tickets that changed.
    pub tickets: Vec<TicketChange>,
    /// The notes that changed, each with its ticket.
    pub notes: Vec<(TicketKey, Comment)>,
    /// Where the next delta starts: after the last change read. It carries a
    /// change held back that the list went on past.
    pub next: Cursor,
    /// More is still to be read: the bound cut this delta, one is held back
    /// for a later read, or the lists were not read to their end. A component
    /// answers false when nothing is.
    #[serde(default)]
    pub more: bool,
}

new!(TicketDelta { next: Cursor }, tickets, notes, more);

/// A ticket an account filed, as a lost press finds it again.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Filed {
    /// The ticket.
    pub key: TicketKey,
    /// Its title.
    pub title: String,
    /// The first line of its text.
    pub first_line: String,
    /// Where a person opens it.
    pub link: WebLink,
}

new!(
    Filed {
        key: TicketKey,
        link: WebLink
    },
    title,
    first_line
);

/// A ticket's digest with what closed it, as the `several-with-closers`
/// read answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WithCloser {
    /// The digest `several` gives.
    pub digest: TicketDigest,
    /// What closed it: None while it is open or where the site names
    /// nothing.
    #[serde(default)]
    pub closer: Option<Closer>,
    /// The merged changes of this project the site lists as closing it, as
    /// the closed ticket's `merged` holds them: empty while it is open or where
    /// the site lists none.
    #[serde(default)]
    pub merged: Vec<ChangeDigest>,
}

new!(
    WithCloser {
        digest: TicketDigest
    },
    closer,
    merged
);

/// A mark the site holds, with its id, as the `marks` read answers it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct MarkHeld {
    /// The mark, by the name it has now.
    pub mark: Mark,
    /// The site's id of it, which a rename keeps.
    pub id: MarkId,
    /// When the mark was made, if the site says. A rename keeps it.
    #[serde(default)]
    pub created: Option<At>,
}

new!(
    MarkHeld {
        mark: Mark,
        id: MarkId
    },
    created
);

/// The tickets port's reads. A handle is bound to one project, one actor
/// and one caller name.
pub trait Tickets: Reports + Cites {
    /// One ticket, to the depth asked, in one read. Its history is the
    /// window `depth` gives, or `history` when given.
    fn ticket(&mut self, key: &TicketKey, depth: Depth, history: Option<Window>) -> Got<Ticket>;
    /// Whether a number names a ticket or a change, where they share one
    /// number space. `not-found` where neither.
    fn what_is(&mut self, number: NonZeroU64) -> Got<Item>;
    /// `what-is` for several numbers, in one question where the site allows.
    fn what_are(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Item>)>;
    /// The tickets the filter takes, whole. In list order: oldest filed
    /// first, ties broken by key.
    fn list(&mut self, filter: &Filter, bound: Bound) -> Got<Whole<TicketDigest>>;
    /// The newest `first` tickets the filter takes, with `more`: newest
    /// `updated` first, ties in the site's order. This order differs from
    /// window last, which gives the newest oldest first, and from
    /// `list`'s: a snapshot reads the tickets that moved last without
    /// listing every one, so it never ends `unread` of `cut` on a big project.
    fn recent(&mut self, filter: &Filter, first: NonZeroU32) -> Got<Took<TicketDigest>>;
    /// How many tickets the filter takes, as the site counts them: the
    /// figure keeps rising past any list's bound. `refused` of `unsupported`
    /// for a filter the site's count cannot express; `unread` of `inconsistent`
    /// only for an answer that does not add up.
    fn count(&mut self, filter: &Filter) -> Got<u64>;
    /// Several tickets' digests. A key whose number names a change, where
    /// they share one number space, is `not-found`: it is no ticket. A
    /// caller that may hold either asks `what-are` first; an adapter may
    /// answer both from one question and keep the answer for the pass.
    fn several(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<TicketDigest>)>;
    /// `several`, each digest with what closed the ticket, in the same
    /// request: the closer the ticket's `closer` gives, from the newest close
    /// in its history, and None while it is open or where the site names
    /// nothing. With it the merged changes of this project the site lists as
    /// closing it, as `closed-since` lists them, empty while it is open. The
    /// read of the list of a closed ticket can fail `unread` of `cut` past what
    /// one answer holds, or `unread` of `inconsistent` on a disagreeing count,
    /// as in `closed-since`. A key that names a change is `not-found`, as in
    /// `several`.
    fn several_with_closers(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<WithCloser>)>;
    /// A ticket's history, oldest first: the events of the kinds in
    /// `only`, or every event for None. The window counts the events taken.
    fn history(
        &mut self,
        key: &TicketKey,
        window: Window,
        only: Option<&[HappenedKind]>,
    ) -> Got<Took<TicketEvent>>;
    /// Notes on the ticket itself, oldest first, as much as `window` takes.
    /// Where ticket and blueprint are one item, empty: the item's comments
    /// are the blueprint's.
    fn notes(&mut self, key: &TicketKey, window: Window) -> Got<Took<Comment>>;
    /// The edits of a ticket note, oldest first: how a link or a hold is
    /// vouched. Where ticket and blueprint are one item, the same answer as
    /// blueprints' `comment-edits` for that comment.
    fn note_edits(&mut self, id: &CommentId, bound: Bound) -> Got<Whole<Edit>>;
    /// What a ticket waits on.
    fn blockers(&mut self, key: &TicketKey) -> Got<Whole<Blocker>>;
    /// A ticket's parts.
    fn parts(&mut self, key: &TicketKey) -> Got<Whole<Part>>;
    /// Since when each of these tickets is a part of the parent it has now,
    /// by the site's own record of its links: one answer for each key, in
    /// the order asked, and one that fails, fails alone. A ticket that is a
    /// part of none is an answer, never a failure. The newest event of a
    /// link decides: a ticket taken off and linked again is linked since the
    /// last time, and a link to another parent says nothing of this one.
    /// Where the newest event is not the link to the present parent, as
    /// between the two steps of a change of parent, or the site shows no
    /// event yet, as just after a move, `since` is none: never an older
    /// link's time. An adapter that cannot tell that it saw the newest event
    /// answers `unread` of `cut` for that ticket. A key that names nothing,
    /// or a change where they share one number space, is `not-found`; a
    /// ticket that moved to another project is `conflict` of `elsewhere`
    /// where the site says so, else `not-found`. A site that does not record
    /// when a link was made answers each key `refused` of `unsupported`,
    /// with no request. The host asks for at most ten keys in one call and
    /// splits a longer list. Added 2026-12-24.
    fn parts_since(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<PartSince>)> {
        let no = Outcome::Refused(Refusal::Unsupported);
        keys.iter().map(|k| (k.clone(), Err(no.clone()))).collect()
    }
    /// The tickets closed since a time, in list order. The filter narrows
    /// the read: `open` must not ask for open tickets (this read is of
    /// closed ones: `refused` of `invalid`), a kind or a target is `refused` of
    /// `unsupported` where the read cannot express one, and the marks narrow at
    /// the site when the adapter can, so a read bounded by what the marks name
    /// fits its bound when the whole window would not. A caller that wants
    /// every close passes a filter that narrows nothing.
    fn closed_since(
        &mut self,
        filter: &Filter,
        since: At,
        bound: Bound,
    ) -> Got<Whole<ClosedTicket>>;
    /// The first `first` hits in the site's order of relevance, with
    /// `more`: a search is never a whole list, and a common word is not
    /// `unread` of `cut`. `within` asks for titles alone or everything. `words`
    /// are words, never the site's query syntax: the adapter quotes or escapes
    /// every qualifier its site has, so no caller's words can widen the search
    /// past this project or this port's items.
    fn search(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> Got<Took<TicketDigest>>;
    /// Tickets an account filed since a time: a lost press found again.
    fn filed_by(&mut self, by: &AccountId, since: At, bound: Bound) -> Got<Whole<Filed>>;
    /// Tickets carrying `mark` with our marker of `kind` and `key` in any
    /// place a ticket marker can be: the ticket's own text, its notes, and,
    /// where ticket and blueprint are one item, the item's body and
    /// comments. `open` takes open or closed tickets alone, None both: a
    /// caller that must not file a report twice asks None.
    fn find_marked(
        &mut self,
        mark: &Mark,
        kind: &MarkerKind,
        key: &MarkerKey,
        open: Option<bool>,
    ) -> Got<Whole<TicketKey>>;
    /// The site's types of ticket. Never kind unknown: a type this copy
    /// cannot name is not listed and is reported (Decided 120).
    fn kinds(&mut self) -> Got<Whole<Kind>>;
    /// The marks the site holds for the project, each with its id, as the
    /// site names them now: what a caller pins, so a mark renamed to one
    /// of ours is told apart by its id. The id is the site's own and a
    /// rename keeps it: never one made from the name. Each mark once; a
    /// site word this copy does not know is not listed.
    fn marks(&mut self, bound: Bound) -> Got<Whole<MarkHeld>>;
    /// The names of the labels a ticket of the project can carry, as the
    /// site has them now: those of our marks in the site's own spelling, the
    /// project's own, those it takes from a group above it, and those no
    /// mark can have. For display alone, never a decision input: a caller
    /// decides on marks. A name that breaks the rule of `label-name` is
    /// never cut or mended: it is left out and counted in `left-out`. A
    /// project with no label is an answer with both lists empty. More labels
    /// than `bound`, those left out counted too, are `unread` of `cut`,
    /// never a short list: a caller that wants the first few asks for all
    /// and shows the first few. A list that changes while it is read, so
    /// that its pages do not add up, is `unread` of `inconsistent`. A site
    /// that cannot list its labels answers `refused` of `unsupported`. Added
    /// 2026-12-24.
    fn label_names(&mut self, bound: Bound) -> Got<LabelNames> {
        let _ = bound;
        Err(Outcome::Refused(Refusal::Unsupported))
    }
    /// The project's targets, open and closed, whole.
    fn targets(&mut self, bound: Bound) -> Got<Whole<Target>>;
    /// Tickets and notes changed since the cursor, with their text and
    /// close, each list oldest first. `bound` counts both lists together.
    /// Past it, a page of the first changes with `more`, and a `next` that
    /// resumes after the last change of either list: never `unread` of `cut`,
    /// so a long history spreads over passes. A page with `more` holds at most
    /// `bound` changes. It may hold fewer, or none: where the next change is
    /// held back, or where all that was read is passed over. Its `next` may
    /// then be where the read began or another. A change held back comes with
    /// a later read, also after newer ones. A change is held back for less
    /// than a minute after it was last touched, by the site's clock. A caller
    /// that asks again at once may get the same answer until then; it leaves
    /// it to its next run. A change that the site does not answer for in full
    /// waits by reads and not by time. The later ones are given meanwhile
    /// where they can be, and a page given while it waits says `more`; where
    /// nothing can be given, the read may fail instead. It may be left out,
    /// at once or after a few reads. While the sign-in is over or a limit is
    /// spent it waits as long as that lasts.
    fn delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<TicketDelta>;
    /// A link a visitor opens to file a ticket with this text filled in.
    fn new_ticket_link(&self, title: &str, text: &str) -> WebLink;
}

/// What `prepare` could not do.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Unprepared {
    /// The first mark it could not make; None when the site failed before
    /// it tried one.
    pub mark: Option<MarkName>,
    /// Why.
    pub why: Outcome,
}

new!(Unprepared { why: Outcome }, mark);

impl From<Outcome> for Unprepared {
    fn from(why: Outcome) -> Unprepared {
        Unprepared { mark: None, why }
    }
}

/// The tickets port's writes.
pub trait TicketWrites: Tickets {
    /// The parts of one step, in order, with how far it got, and the note's
    /// answer when the note part was applied. The history then names this
    /// handle's account. The journal sends a step part by part instead;
    /// this is for a caller with no journal.
    fn apply(
        &mut self,
        key: &TicketKey,
        step: &Step,
    ) -> (Applied<StepPart>, Option<Posted<CommentId>>);
    /// Make sure the site can carry every mark of the factory. A mark that
    /// cannot be made stops none of the others; the first that failed is
    /// the answer.
    fn prepare(&mut self) -> Result<(), Unprepared>;
    /// Make sure the site can carry this one mark of the factory, as
    /// `prepare` does for each: made, or brought to the colour and text the
    /// adapter's table gives it, whatever the state of the others. A
    /// project's own mark is `ensure-mark`'s: `refused` of `invalid` here.
    /// A component that cannot make one mark alone answers
    /// `refused` of `unsupported` (Decided 127).
    fn prepare_one(&mut self, mark: &Mark) -> Did {
        let _ = mark;
        Err(Outcome::Refused(crate::Refusal::Unsupported))
    }
    /// Make sure a project's own mark exists. Already there is done. Its
    /// colour and text are made to match where the site has them and the
    /// spec gives them; a site without them ignores both, and that is done
    /// too.
    fn ensure_mark(&mut self, spec: &MarkSpec) -> Did;
    /// Put a mark on.
    fn mark(&mut self, key: &TicketKey, mark: &Mark) -> Did;
    /// Take a mark off.
    fn unmark(&mut self, key: &TicketKey, mark: &Mark) -> Did;
    /// Close the ticket. A closed ticket is done and keeps its reason:
    /// closed is closed.
    fn close(&mut self, key: &TicketKey, reason: &CloseReason) -> Did;
    /// Close the ticket and answer the site's own time of it: Some while
    /// the ticket stands closed and the site says one, None where it says
    /// none. The raiser of `ticket.closed` takes the moment from here and
    /// never makes one up. A component that cannot read the time back
    /// closes and answers none.
    fn close_at(&mut self, key: &TicketKey, reason: &CloseReason) -> Closed {
        self.close(key, reason).map(|_| None)
    }
    /// Write a note on the ticket, its markers beside it.
    fn note(&mut self, key: &TicketKey, body: &str, markers: &[Marker]) -> Got<Posted<CommentId>>;
    /// File a new ticket. Its marks are asked, not promised: a site may
    /// drop those the actor may not set and still make the ticket, and the
    /// answer is then a success, never a refusal of a ticket that was made. A
    /// caller that needs the marks reads the ticket back or puts them.
    fn file(&mut self, new: &NewTicket) -> Got<Posted<TicketKey>>;
    /// The ticket's own title and text. `since`: write only if the ticket is
    /// still at this revision, else `conflict` of `changed`. The adapter
    /// reads and compares just before it writes. Where the site has no
    /// conditional write, a change made between the two is replaced, and the
    /// answer says the edit was made. Markers not named in `markers` are
    /// kept.
    fn edit(
        &mut self,
        key: &TicketKey,
        title: Option<&str>,
        text: Option<&str>,
        markers: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink>;
    /// Set the ticket's type, or take it off.
    fn set_kind(&mut self, key: &TicketKey, kind: Option<&Kind>) -> Did;
    /// `key` waits on `on`, a ticket or, where the site lets a ticket wait on
    /// one, a change. `refused` of `cycle` when the site sees a loop; `refused`
    /// of `unsupported` for a change on a site that cannot hold it.
    fn wait_on(&mut self, key: &TicketKey, on: &Item) -> Did;
    /// `key` no longer waits on `on`.
    fn stop_waiting(&mut self, key: &TicketKey, on: &Item) -> Did;
    /// Assign an account of the ticket realm. `refused` of `invalid` when the
    /// site will not assign it here; the dispatcher's claim then stands without
    /// it.
    fn assign(&mut self, key: &TicketKey, who: &AccountId) -> Did;
    /// Make `child` a part of `parent`.
    fn add_part(&mut self, parent: &TicketKey, child: &TicketKey) -> Did;
    /// Make a target. As with `file`, a target that was made is a success,
    /// whatever the site dropped from it.
    fn new_target(&mut self, title: &str, due: Option<At>) -> Got<TargetId>;
    /// Change a target.
    fn edit_target(&mut self, id: &TargetId, edit: &TargetEdit) -> Did;
    /// Set the ticket's target, or take it off.
    fn set_target(&mut self, key: &TicketKey, target: Option<&TargetId>) -> Did;
}
