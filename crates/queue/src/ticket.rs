//! A ticket's one state, and what each action on it changes (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "How state changes").
//!
//! Pure (AGENTS.md rule 4): the caller reads the marks, the hold markers
//! and the blockers from GitHub, and applies the labels, the comment and
//! the markers a [`Step`] names, as the person who acted. The rules read
//! tehas-ports' `Mark` and `Marker`; how GitHub spells each is [`mark_of`]
//! and [`label_of`], beside the consts, held to the vendored table by the
//! same law as the adapter's words table. tehas reads the same marks, so
//! nothing here may
//! give one of its marks a meaning tehas does not. The labels industry owns
//! are named here beside tehas's: [`INDUSTRY_OM`], [`FROM_MILLWRIGHT`],
//! [`UNTRIAGED`], [`SECURITY`], [`BUG`] and [`URGENT`], with [`om`],
//! [`component`], [`severity`] and [`mark`].

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use tehas_ports::{Account, AccountKind, Act, Mark, MarkName, Marker, MarkerKind, State, WorkItem};

pub use industry::{
    BUG, FROM_MILLWRIGHT, OM as INDUSTRY_OM, SECURITY, SEVERITIES, UNTRIAGED, URGENT, component,
    mark, om, ours, severity,
};
pub use label::{
    AWAITING_MERGE, BLOCKED, CLASSIC, CYCLE, EPIC, ESCALATED, FINISH, FLOWS, IMPROVEMENT, LEAN,
    NEEDS_PERSON, PAUSE, PHASE, PLAN, PLANNING, PRODUCTION, QUESTION, READY, REFINE, REFINED,
    REFRESHING, REPLACED, RUNNING, SHIPPED, filled, filled_len, is_named, label_of, mark_of, phase,
    starts,
};

/// tehas's labels as GitHub spells them, each named once: the words
/// [`crate::fill`] puts in a text, and what the writers not yet on the
/// ports send by name. What each means is its `Mark`, which the rules below
/// read. The adapter's words table, built from tehas's vendored table, maps
/// a label to its mark, and its tests hold each const here to that table.
mod label {
    use tehas_ports::{Act, Choice, Mark, MarkName, State};

    pub const READY: &str = "tehas:ready";
    pub const RUNNING: &str = "tehas:running";
    pub const AWAITING_MERGE: &str = "tehas:awaiting-merge";
    pub const SHIPPED: &str = "tehas:shipped";
    /// The retired pause label: tehas 2.0 pauses on the host flag alone,
    /// and tehas does not delete the label from repositories.
    pub const PAUSE: &str = "tehas:pause";
    /// A cycle parked and a person is needed.
    pub const NEEDS_PERSON: &str = "needs-human-attention";
    pub const QUESTION: &str = "tehas:question";
    pub const PLAN: &str = "tehas:plan";
    pub const REFINE: &str = "tehas:refine";
    pub const PLANNING: &str = "tehas:planning";
    pub const REPLACED: &str = "tehas:replaced";
    pub const REFINED: &str = "tehas:refined";
    /// The millwright left the issue to a person.
    pub const ESCALATED: &str = "tehas:millwright-escalated";
    pub const LEAN: &str = "tehas:lean";
    /// The classic driver for one issue, where the lean one is the default.
    pub const CLASSIC: &str = "tehas:classic";
    pub const BLOCKED: &str = "tehas:blocked";
    pub const REFRESHING: &str = "tehas:refreshing";
    pub const EPIC: &str = "epic";
    pub const FINISH: &str = "tehas:finish";
    /// A cycle finding in the backlog, tehas's proposal state. tehas lists
    /// it since v1.0.0-beta.7; industry files none of its own since 2.0.
    pub const IMPROVEMENT: &str = "tehas:improvement";

    // NAMED comes from one list of the consts, so a name cannot be paired
    // with another const's label. It stays words, not marks: `fill` builds a
    // text when it is compiled, which no table lookup can. The consts above
    // stay plain items: the surface generator reads ESCALATED and BLOCKED
    // from the source.
    macro_rules! listed {
        ($($name:ident),+ $(,)?) => {
            /// Each label above by the name of its const, for [`crate::fill`].
            const NAMED: [(&str, &str); 20] = [$((stringify!($name), $name)),+];
        };
    }
    listed!(
        READY,
        RUNNING,
        AWAITING_MERGE,
        SHIPPED,
        PAUSE,
        NEEDS_PERSON,
        QUESTION,
        PLAN,
        REFINE,
        PLANNING,
        REPLACED,
        REFINED,
        ESCALATED,
        LEAN,
        CLASSIC,
        BLOCKED,
        REFRESHING,
        EPIC,
        FINISH,
        IMPROVEMENT,
    );

    /// Each label const beside its mark: the pairs tehas's vendored table
    /// holds, the adapter's words table built from it, and its law
    /// (`the_queues_labels_are_the_adapters_words`) holds each const here
    /// to that table. `PAUSE` is no pair: rc.1 stopped creating the pause
    /// label, the table has no row for it, so its name reads as a project's
    /// own mark and its mark has no label, as the adapter reads them.
    const MARKED: [(&str, Mark); 19] = [
        (READY, Mark::Act(Act::Approve)),
        (RUNNING, Mark::State(State::Running)),
        (AWAITING_MERGE, Mark::State(State::AwaitingMerge)),
        (SHIPPED, Mark::State(State::Shipped)),
        (NEEDS_PERSON, Mark::State(State::NeedsPerson)),
        (QUESTION, Mark::State(State::Question)),
        (PLAN, Mark::Act(Act::Plan)),
        (REFINE, Mark::Act(Act::Refine)),
        (PLANNING, Mark::State(State::Planning)),
        (REPLACED, Mark::State(State::Replaced)),
        (REFINED, Mark::State(State::Refined)),
        (ESCALATED, Mark::State(State::Escalated)),
        (LEAN, Mark::Choice(Choice::Lean)),
        (CLASSIC, Mark::Choice(Choice::Classic)),
        (BLOCKED, Mark::Act(Act::Block)),
        (REFRESHING, Mark::State(State::Refreshing)),
        (EPIC, Mark::Epic),
        (FINISH, Mark::Act(Act::Finish)),
        (IMPROVEMENT, Mark::State(State::Proposal)),
    ];

    /// Whether `label` is one of the names above, spelled as it is.
    pub fn is_named(label: &str) -> bool {
        NAMED.iter().any(|(_, name)| *name == label)
    }

    /// The mark a label is: a const's, whatever the ASCII case of its name,
    /// as the table matches one; a project's own mark by its name for any
    /// other name the ports can carry; and `Mark::Unknown`, which
    /// authorises nothing, for a name no mark can have.
    pub fn mark_of(label: &str) -> Mark {
        MARKED
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(label))
            .map(|(_, mark)| mark.clone())
            .or_else(|| MarkName::new(label).ok().map(Mark::Project))
            .unwrap_or(Mark::Unknown)
    }

    /// The label a mark is on GitHub: a project's own mark by its name, a
    /// const for its mark, and `""` for a mark no label is, which is never
    /// written.
    pub fn label_of(mark: &Mark) -> String {
        match mark {
            Mark::Project(name) => name.as_str().to_owned(),
            _ => MARKED
                .iter()
                .find(|(_, m)| *m == *mark)
                .map(|(name, _)| (*name).to_owned())
                .unwrap_or_default(),
        }
    }

    /// The flows the dispatcher keeps a blocked issue (`Act::Block`) out of
    /// its ready list for. A lone block starts once its blockers close, as
    /// if it were approved.
    pub const FLOWS: [Mark; 7] = [
        Mark::State(State::Running),
        Mark::State(State::AwaitingMerge),
        Mark::State(State::Question),
        Mark::State(State::Planning),
        Mark::State(State::Refreshing),
        Mark::Act(Act::Plan),
        Mark::Act(Act::Refine),
    ];

    /// The marks that say a cycle has run on an issue. Planning is not one:
    /// a ticket may be withdrawn between planning turns.
    pub const CYCLE: [Mark; 4] = [
        Mark::State(State::Running),
        Mark::State(State::Refreshing),
        Mark::State(State::AwaitingMerge),
        Mark::State(State::Shipped),
    ];

    /// How the label of a plugin's phase of the ticket flow begins:
    /// `tehas:p-<plugin>-<phase>`. Plugins add phases industry does not
    /// know, so such a label is a project's own mark to the ports, and is
    /// shown by its name, never dropped.
    pub const PHASE: &str = "tehas:p-";
    /// The ticket flow's production phase, spelled as GitHub spells it:
    /// a [`PHASE`] label of the core, the phase word being `production`.
    pub const PRODUCTION: &str = "tehas:p-production";

    /// The first mark of a plugin's phase among `marks`, in their order, by
    /// its name.
    pub fn phase(marks: &[Mark]) -> Option<&str> {
        marks.iter().find_map(|m| match m {
            Mark::Project(name) if name.as_str().starts_with(PHASE) => Some(name.as_str()),
            _ => None,
        })
    }

    /// Whether the dispatcher starts an issue with the marks `has` answers
    /// for once nothing it waits on is open: it is approved, or blocked in
    /// no other flow.
    pub fn starts(mut has: impl FnMut(&Mark) -> bool) -> bool {
        has(&Mark::Act(Act::Approve))
            || (has(&Mark::Act(Act::Block)) && !FLOWS.iter().any(&mut has))
    }

    /// How a placeholder for a label begins, in a text [`crate::fill`] fills.
    const OPEN: &[u8] = b"{label::";
    /// What a near miss begins with, in any case: `{label`, `{Label`.
    const NEAR: &[u8] = b"{label";

    const fn starts_at(text: &[u8], at: usize, part: &[u8]) -> bool {
        if at + part.len() > text.len() {
            return false;
        }
        let mut i = 0;
        while i < part.len() {
            if text[at + i] != part[i] {
                return false;
            }
            i += 1;
        }
        true
    }

    const fn near_at(text: &[u8], at: usize) -> bool {
        if at + NEAR.len() > text.len() {
            return false;
        }
        let mut i = 0;
        while i < NEAR.len() {
            if text[at + i].to_ascii_lowercase() != NEAR[i] {
                return false;
            }
            i += 1;
        }
        true
    }

    /// The placeholder at `at` in `text`: its length and its label. One
    /// that names no label, and anything else that begins like one
    /// (`{label:X}`, `{Label::X}`, `{label}`), stops the build.
    const fn placeholder(text: &[u8], at: usize) -> Option<(usize, &'static str)> {
        if !near_at(text, at) {
            return None;
        }
        if !starts_at(text, at, OPEN) {
            panic!("a label placeholder is not written {{label::NAME}}");
        }
        let start = at + OPEN.len();
        let mut end = start;
        while end < text.len() && text[end] != b'}' {
            end += 1;
        }
        let mut i = 0;
        while i < NAMED.len() {
            let name = NAMED[i].0.as_bytes();
            if end < text.len() && name.len() == end - start && starts_at(text, start, name) {
                return Some((end + 1 - at, NAMED[i].1));
            }
            i += 1;
        }
        panic!("a label placeholder names no label const of queue::ticket");
    }

    /// The length of `text` filled, for [`crate::fill`].
    #[doc(hidden)]
    pub const fn filled_len(text: &str) -> usize {
        let text = text.as_bytes();
        let (mut at, mut n) = (0, 0);
        while at < text.len() {
            match placeholder(text, at) {
                Some((len, label)) => {
                    at += len;
                    n += label.len();
                }
                None => {
                    at += 1;
                    n += 1;
                }
            }
        }
        n
    }

    /// `text` filled, for [`crate::fill`].
    #[doc(hidden)]
    pub const fn filled<const N: usize>(text: &str) -> [u8; N] {
        let text = text.as_bytes();
        let mut out = [0u8; N];
        let (mut at, mut n) = (0, 0);
        while at < text.len() {
            match placeholder(text, at) {
                Some((len, label)) => {
                    let label = label.as_bytes();
                    let mut i = 0;
                    while i < label.len() {
                        out[n + i] = label[i];
                        i += 1;
                    }
                    at += len;
                    n += label.len();
                }
                None => {
                    out[n] = text[at];
                    at += 1;
                    n += 1;
                }
            }
        }
        out
    }
}

/// Labels industry owns, apart from tehas's: each is a project's own mark
/// to the ports ([`mark`]), never one of tehas's, which the
/// adapter's tests hold (plan `docs/plans/2026-11-09-refactoring.md`, part
/// 7). Each is named once here. The writers that file with them move onto
/// `ensure_mark` and `mark` with their own slices of I4 (12 for the
/// millwright's findings, 21 for om).
mod industry {
    use tehas_ports::{Mark, MarkName};

    /// A field report of tehas-om. Its priority goes beside it, as [`om`].
    pub const OM: &str = "om";

    /// A field report's priority label, `om:<priority>`.
    pub fn om(priority: &str) -> String {
        format!("{OM}:{priority}")
    }

    /// A finding millwright filed in the backlog, for triage to read.
    pub const FROM_MILLWRIGHT: &str = "from:millwright";
    /// A finding nobody has triaged yet.
    pub const UNTRIAGED: &str = "untriaged";
    /// A finding about security.
    pub const SECURITY: &str = "security";
    /// A problem: the label, and the issue type of that name, either of
    /// which makes a ticket urgent.
    pub const BUG: &str = "bug";
    /// A ticket a person marked urgent.
    pub const URGENT: &str = "urgent";

    /// The component a finding is about, `component:<component>`.
    pub fn component(component: &str) -> String {
        format!("component:{component}")
    }

    /// How bad a finding can be.
    pub const SEVERITIES: [&str; 4] = ["critical", "high", "medium", "low"];

    /// Whether `label` is a name tehas or industry marks with, spelled as it
    /// is, `components` being the ones the settings name. No other name is,
    /// whatever it begins with.
    pub fn ours(label: &str, components: &[String]) -> bool {
        super::is_named(label)
            || [OM, FROM_MILLWRIGHT, UNTRIAGED, SECURITY, BUG, URGENT].contains(&label)
            || SEVERITIES.iter().any(|s| severity(s) == label)
            || components.iter().any(|c| component(c) == label)
    }

    /// How bad a finding is, `severity:<severity>`.
    pub fn severity(severity: &str) -> String {
        format!("severity:{severity}")
    }

    /// One of industry's labels as a mark: a project's own, by its name.
    /// `Mark::Unknown`, which authorises nothing, for a name no mark can
    /// have; a test holds every label here to the rule.
    pub fn mark(label: &str) -> Mark {
        MarkName::new(label).map_or(Mark::Unknown, Mark::Project)
    }
}

/// The plugin's phase an issue stands in, by its marks: the one answer
/// [`read`] and the queue's reading of an issue both ask, so the ticket
/// page, Obeya and the queue agree on it. A state of tehas's own flow says
/// more (a run, a planning turn, a refresh, shipped, a person needed, a
/// question, a pull request that waits for a merge), so with any of them
/// on there is none. A phase says more than what only the queue sees, an
/// open pull request that closes the issue, which the ticket page does not
/// read; it starts no phase.
pub fn phase_of(marks: &[Mark]) -> Option<&str> {
    let flow = [
        State::Running,
        State::Planning,
        State::Refreshing,
        State::Shipped,
        State::NeedsPerson,
        State::Question,
        State::AwaitingMerge,
    ];
    if flow.iter().any(|f| marks.contains(&Mark::State(*f))) {
        return None;
    }
    label::phase(marks)
}

/// The name of industry's hold marker, a project marker on a comment: its
/// fields are [`HOLD_BY`], the login that held it, and, when it waited on
/// tickets, [`HOLD_WAITED_ON`], their numbers with commas between.
pub const HOLD: &str = "industry:hold";
/// The hold marker's field naming who held it.
pub const HOLD_BY: &str = "by";
/// The hold marker's field naming what it waited on.
pub const HOLD_WAITED_ON: &str = "waited_on";
/// The name of the millwright's own question, a project marker: 1.0 wrote
/// it as the millwright's marker with `asked=` alone, which the adapter
/// reads as this name, its key `asked=` and the question's key.
pub const ASKED: &str = "industry:asked";
/// The name of om's marker on an issue it filed, a project marker: 1.0
/// wrote it as `tehas-om` with [`OM_FINGERPRINT`], which the adapter reads
/// as this name, found by that field.
pub const OM: &str = "industry:om";
/// The field of om's marker, and of its key, that holds the fingerprint.
pub const OM_FINGERPRINT: &str = "fingerprint";
/// The longest reason a hold takes, in characters.
pub const REASON_MAX: usize = 300;

/// Where a ticket stands, in one word for the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ticket {
    /// Assigned to be worked on, not started.
    Queued,
    Running,
    Planning,
    Refreshing,
    Held(Hold),
    /// Waits for these open tickets: the blocked marker tehas counts names
    /// them, or a "blocked by" link does. An epic's order is no wait.
    Waits(Vec<u64>),
    /// The factory holds it on a blocker nobody here can name: a link to
    /// another repository, or a marker or a link list that does not read.
    Blocked,
    /// A question waits for an answer.
    Question,
    /// In a plugin's phase of the ticket flow, by its label's name.
    Phase(String),
    /// The factory stopped and needs a person.
    NeedsPerson,
    /// The pull request waits for a merge.
    InReview,
    Done,
    /// Nobody assigned it yet.
    NotReady,
}

/// A live hold, as its comment says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    pub by: String,
    pub reason: String,
    /// What it waited on when it was held: a release sets it waiting again.
    pub waited_on: Vec<u64>,
}

/// What a person pressed on the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Action {
    Start,
    Hold {
        reason: String,
    },
    Release,
    /// Moves it in the queue order: no label, only the comment.
    Top,
    Retry,
    Plan,
    /// Answers the question that waits with the word of one of its
    /// choices (`factory_api::factory::Choice`), by the factory's `tehas
    /// answer`. It is the press as the chats and the pending record keep it;
    /// nothing of it is written on the tracker, so [`act`] refuses it.
    Answer {
        choice: String,
    },
    /// The person's own words to the planner while its question waits: a
    /// comment, which tehas passes to the planner as a reply on its next
    /// turn.
    Reply {
        text: String,
    },
    /// "Add to logbook": the person's own text, as a comment.
    Log {
        text: String,
    },
    /// Closes the ticket on the tracker, with GitHub's reason, the ticket it
    /// duplicates (for a duplicate alone) and a note posted before it
    /// closes. Decided by [`close`], which needs more than the state.
    Close {
        reason: Reason,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
}

/// Why a ticket is closed, in GitHub's words for an issue's state reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Completed,
    NotPlanned,
    Duplicate,
}

impl Reason {
    /// Every reason, in the order a page offers them.
    pub const ALL: [Reason; 3] = [Reason::Completed, Reason::NotPlanned, Reason::Duplicate];

    /// The state reason GitHub takes.
    pub fn word(self) -> &'static str {
        match self {
            Reason::Completed => "completed",
            Reason::NotPlanned => "not_planned",
            Reason::Duplicate => "duplicate",
        }
    }
}

/// The longest note a close takes, in characters.
pub const NOTE_MAX: usize = 2000;
/// The longest reply to the planner, in characters.
pub const REPLY_MAX: usize = 4000;

/// What one action does: the labels to add and remove, and the one comment
/// to post with its markers, all as the person who acted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    pub add: Vec<&'static str>,
    pub remove: Vec<&'static str>,
    pub comment: String,
    /// The markers the comment carries, written by the adapter.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    /// Close the issue with this reason, after the comment and the labels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub close: Option<Reason>,
}

impl Step {
    /// A close and what comes after it: the comment and the close first, and then
    /// the labels it takes off, in a step of their own. The adapter takes a bounded
    /// number of writes in one step and does nothing of one that has more. In this
    /// order a step that fails leaves no open ticket without its labels.
    pub fn close_first(mut self) -> (Step, Step) {
        let after = Step {
            add: Vec::new(),
            remove: std::mem::take(&mut self.remove),
            comment: String::new(),
            markers: Vec::new(),
            close: None,
        };
        (self, after)
    }
}

/// The marks only the factory writes. One of them read on sync moves the
/// state and is never written back by industry.
pub const FACTORY_MARKS: [Mark; 7] = [
    Mark::State(State::Running),
    Mark::State(State::Planning),
    Mark::State(State::Refreshing),
    Mark::State(State::AwaitingMerge),
    Mark::State(State::Shipped),
    Mark::State(State::Question),
    Mark::State(State::NeedsPerson),
];

/// Who or what made a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    /// The factory, by one of its own labels.
    Factory,
    /// A person, by their login.
    Person(String),
    /// The workshop's own App: what the queue writes.
    App,
    /// Another program's account (an App that is not the factory's own),
    /// by its login: never a person, and not the factory (I4 slice 18).
    Bot(String),
}

/// Who changed `mark`, by the account the site names (`by`): the workshop's
/// App when it is the factory's own account (`AccountKind::Ours`, which the
/// site tells by the account's type and id, never its login), the factory
/// for a mark only it writes, another program for any other bot, else the
/// person it names. A program is never a person: what it does is not an
/// allowed person's act. An event with no account (a deleted one), or one
/// with no login, is the factory's: nobody can be named for it.
///
/// It compares marks, not a label's id: the label-pin rule of tehas-ports
/// (a consumer refuses a pinned mark that `Tickets::marks` does not list or
/// cannot read, refuses an event whose mark is refused before comparing
/// ids, and otherwise compares the id with its pin) applies where a label
/// event is read with its `mark_id`, the Board read of slice 9.
pub fn source_of(mark: &Mark, by: Option<&Account>) -> Source {
    let login = by.map(|a| a.login.as_str()).filter(|l| !l.is_empty());
    match (by.map(|a| &a.kind), login) {
        (Some(AccountKind::Ours), _) => Source::App,
        _ if FACTORY_MARKS.contains(mark) => Source::Factory,
        (Some(AccountKind::Bot), Some(l)) => Source::Bot(l.to_owned()),
        (Some(_), Some(l)) => Source::Person(l.to_owned()),
        _ => Source::Factory,
    }
}

/// The state, from the issue's marks, what it waits on that is still open,
/// whether the factory holds it on a blocker nobody can name (`unnamed`, from
/// `queue::blocked`), and its live hold. A hold counts only while the
/// ticket is not approved, since tehas starts an approved ticket whatever a
/// comment says.
pub fn read(marks: &[Mark], waits: &[u64], unnamed: bool, hold: Option<&Hold>) -> Ticket {
    let has = |m: &Mark| marks.contains(m);
    let is = |s: State| has(&Mark::State(s));
    if is(State::Shipped) {
        return Ticket::Done;
    }
    if is(State::Refreshing) {
        return Ticket::Refreshing;
    }
    if is(State::Running) {
        return Ticket::Running;
    }
    if is(State::Planning) {
        return Ticket::Planning;
    }
    if let Some(h) = hold
        && !has(&Mark::Act(Act::Approve))
    {
        return Ticket::Held(h.clone());
    }
    if is(State::NeedsPerson) {
        return Ticket::NeedsPerson;
    }
    if is(State::Question) {
        return Ticket::Question;
    }
    if is(State::AwaitingMerge) {
        return Ticket::InReview;
    }
    if let Some(p) = phase_of(marks) {
        return Ticket::Phase(p.to_owned());
    }
    if !waits.is_empty() {
        return Ticket::Waits(waits.to_vec());
    }
    if unnamed {
        return Ticket::Blocked;
    }
    if label::starts(has) {
        Ticket::Queued
    } else {
        Ticket::NotReady
    }
}

/// The words a press writes after the login of the person who pressed, where
/// its comment is a sentence of industry's own with none of the person's
/// words. None for the others: a hold's comment is known by its marker
/// ([`is_hold`]), and the rest are the person's words or are written nowhere.
fn press_words(a: &Action) -> Option<&'static str> {
    match a {
        Action::Start => Some("assigned this to be worked on."),
        Action::Release => Some("released the hold."),
        Action::Top => Some("moved this to the top of the queue."),
        Action::Retry => Some("asked the factory to try again."),
        Action::Plan => Some("asked for a blueprint."),
        Action::Hold { .. }
        | Action::Answer { .. }
        | Action::Reply { .. }
        | Action::Log { .. }
        | Action::Close { .. } => None,
    }
}

/// The sentence of a press that is no more. Comments with it stand on
/// tickets, and are no words of the person who pressed.
const REFINE_WORDS: &str = "asked to refine this.";

/// The presses with a sentence of their own ([`press_words`]).
const PRESSES: [Action; 5] = [
    Action::Start,
    Action::Release,
    Action::Top,
    Action::Retry,
    Action::Plan,
];

/// Whether `text`, a comment `author` wrote, is a press in the workshop and no
/// words of theirs: the whole of it is a sentence [`act`] writes, or wrote
/// ([`REFINE_WORDS`]), with the author's own login in it. A hold is known by
/// its marker ([`is_hold`]).
pub fn is_press(author: &str, text: &str) -> bool {
    let written = PRESSES.iter().filter_map(press_words);
    written.chain([REFINE_WORDS]).any(|words| {
        text.trim()
            .strip_suffix(words)
            .and_then(|by| by.strip_suffix(' '))
            .is_some_and(|by| crate::login::same_login(by, author))
    })
}

/// What `action` by `by` does to a ticket that stands at `now`, or the plain
/// sentence the page shows when it may not.
///
/// A close is decided here from the state alone; the server decides it with
/// [`close`] and what it read of the queue and the tracker.
pub fn act(now: &Ticket, action: &Action, by: &str) -> Result<Step, String> {
    if let Action::Close { reason, of, note } = action {
        let c = Closing {
            number: 0,
            open: *now != Ticket::Done,
            underway: matches!(now, Ticket::Running | Ticket::Planning | Ticket::Refreshing),
            open_parts: 0,
            pull: None,
            of_found: true,
        };
        return close(now, &c, *reason, *of, note.as_deref(), by).map(|c| c.step);
    }
    if let Some(why) = locked(now) {
        return Err(why);
    }
    let step = |add: Vec<&'static str>, remove: Vec<&'static str>, comment: String| {
        Ok(Step {
            add,
            remove,
            comment,
            markers: Vec::new(),
            close: None,
        })
    };
    let pressed = || format!("{by} {}", press_words(action).unwrap_or_default());
    match action {
        Action::Log { text } => {
            let text = text.trim();
            if text.is_empty() {
                return Err("There is nothing to add to the logbook.".into());
            }
            step(vec![], vec![], text.to_owned())
        }
        Action::Close { .. } => unreachable!("decided above"),
        Action::Top => match now {
            Ticket::Done => Err("This ticket is done.".into()),
            _ => step(vec![], vec![], pressed()),
        },
        Action::Answer { .. } => Err(ANSWER_UNWRITTEN.into()),
        Action::Reply { text } => {
            let text = text.trim();
            match now {
                Ticket::Question if text.is_empty() => Err("There is nothing to reply.".into()),
                Ticket::Question if text.chars().count() > REPLY_MAX => {
                    Err(format!("A reply is at most {REPLY_MAX} characters."))
                }
                Ticket::Question => step(vec![], vec![], text.to_owned()),
                _ => Err("No question of the planner waits for a reply.".into()),
            }
        }
        Action::Hold { reason } => {
            let reason = reason.trim();
            if reason.is_empty() {
                return Err("Say why it is held.".into());
            }
            if reason.contains('\n') || reason.chars().count() > REASON_MAX {
                return Err(format!(
                    "A reason is one line of at most {REASON_MAX} characters."
                ));
            }
            let waited_on = match now {
                Ticket::Waits(on) => on.clone(),
                Ticket::NotReady
                | Ticket::Queued
                | Ticket::Blocked
                | Ticket::Question
                | Ticket::NeedsPerson => Vec::new(),
                Ticket::Held(_) => return Err("It is held already.".into()),
                Ticket::InReview => {
                    return Err("Its pull request waits for a merge; it cannot be held.".into());
                }
                Ticket::Phase(p) => return Err(in_phase(p)),
                _ => return Err("This ticket is done.".into()),
            };
            let remove = if waited_on.is_empty() {
                vec![READY]
            } else {
                vec![READY, BLOCKED]
            };
            let (comment, marker) = hold(by, reason, &waited_on);
            Ok(Step {
                markers: vec![marker],
                ..step(vec![], remove, comment)?
            })
        }
        Action::Release => match now {
            Ticket::Held(h) => {
                let add = if h.waited_on.is_empty() {
                    vec![READY]
                } else {
                    vec![READY, BLOCKED]
                };
                step(add, vec![], pressed())
            }
            _ => Err("It is not held.".into()),
        },
        Action::Start | Action::Retry | Action::Plan => {
            if let Ticket::Waits(on) = now {
                return Err(format!(
                    "It waits on {}. It can be assigned to be worked on once they close.",
                    tickets(on)
                ));
            }
            if *now == Ticket::Blocked {
                return Err(BLOCKED_WHY.into());
            }
            match (action, now) {
                (Action::Start, Ticket::NotReady) => step(vec![READY], vec![], pressed()),
                (Action::Start, Ticket::Queued) => Err("It is assigned already.".into()),
                (Action::Retry, Ticket::NeedsPerson) => step(vec![READY], vec![], pressed()),
                (Action::Retry, _) => Err("Only a stopped ticket can be tried again.".into()),
                (Action::Plan, Ticket::NotReady | Ticket::Queued) => {
                    step(vec![PLAN], vec![], pressed())
                }
                (_, Ticket::Held(_)) => Err("It is held. Release it first.".into()),
                (_, Ticket::Question) => Err("A question waits for an answer first.".into()),
                (_, Ticket::NeedsPerson) => Err("It stopped. Try it again first.".into()),
                (_, Ticket::InReview) => Err("Its pull request waits for a merge.".into()),
                (_, Ticket::Phase(p)) => Err(in_phase(p)),
                _ => Err("This ticket is done.".into()),
            }
        }
    }
}

/// What closing a ticket needs beyond its state, read by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closing {
    pub number: u64,
    /// The issue is open on the tracker.
    pub open: bool,
    /// It is being planned or built, or a cycle works on its pull request
    /// (`release::underway`).
    pub underway: bool,
    /// When it is an epic, how many of its parts are open.
    pub open_parts: usize,
    /// Its open pull request, which closing leaves as it is.
    pub pull: Option<u64>,
    /// The ticket a duplicate names is an issue of the same repository.
    pub of_found: bool,
}

/// A close as it is written, and what the answer says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closed {
    pub step: Step,
    pub said: String,
}

/// The labels a close takes off, so the ticket does not start again on its
/// own if someone reopens it: the ones a press puts on to send it down the
/// line ([`starts`] reads a lone `tehas:blocked` as ready), and a
/// `tehas:refine` left from before, which no press puts on any more.
pub const CLOSE_REMOVES: [&str; 4] = [READY, BLOCKED, PLAN, REFINE];

/// What closing ticket `c.number` as `reason` by `by` does, or the sentence
/// that says why it may not. Work in progress is never pulled: a ticket
/// being worked on is closed once that ends. An epic closes after its
/// parts. A held ticket may be closed, and one in review too, its pull
/// request left open.
pub fn close(
    now: &Ticket,
    c: &Closing,
    reason: Reason,
    of: Option<u64>,
    note: Option<&str>,
    by: &str,
) -> Result<Closed, String> {
    let n = c.number;
    if !c.open {
        return Err("It is closed already.".into());
    }
    if c.underway || matches!(now, Ticket::Running | Ticket::Planning | Ticket::Refreshing) {
        return Err(format!(
            "#{n} is being worked on. It can be closed once that ends."
        ));
    }
    if c.open_parts > 0 {
        let parts = if c.open_parts == 1 {
            "1 open ticket".to_owned()
        } else {
            format!("{} open tickets", c.open_parts)
        };
        return Err(format!("Epic #{n} has {parts}. Close them first."));
    }
    let note = note.map(str::trim).filter(|t| !t.is_empty());
    if note.is_some_and(|t| t.chars().count() > NOTE_MAX) {
        return Err(format!("A note is at most {NOTE_MAX} characters."));
    }
    let of = match (reason, of) {
        (Reason::Duplicate, None) => return Err("Name the ticket it duplicates.".into()),
        (Reason::Duplicate, Some(m)) if m == n => {
            return Err(format!("#{n} cannot duplicate itself."));
        }
        (Reason::Duplicate, Some(m)) if !c.of_found => {
            return Err(format!("There is no ticket #{m} here."));
        }
        (Reason::Duplicate, Some(m)) => Some(m),
        (_, Some(_)) => return Err("Only a duplicate names another ticket.".into()),
        (_, None) => None,
    };
    let how = match (reason, of) {
        (Reason::Duplicate, Some(m)) => format!("as a duplicate of #{m}"),
        (Reason::NotPlanned, _) => "as not planned".to_owned(),
        _ => "as completed".to_owned(),
    };
    let mut lines: Vec<String> = Vec::new();
    // GitHub marks the duplicate from a comment that begins so.
    if let Some(m) = of {
        lines.push(format!("Duplicate of #{m}."));
    }
    lines.extend(note.map(str::to_owned));
    lines.push(format!("{by} closed this {how}."));
    let mut said = format!("#{n} is closed {how}.");
    if let Some(p) = c.pull {
        said.push_str(&format!(" Its pull request #{p} stays open."));
    }
    Ok(Closed {
        step: Step {
            add: vec![],
            remove: CLOSE_REMOVES.to_vec(),
            comment: lines.join("\n\n"),
            markers: Vec::new(),
            close: Some(reason),
        },
        said,
    })
}

/// Why an answer is not written on the tracker: it goes to the factory's
/// `tehas answer`, by the word of its choice.
pub const ANSWER_UNWRITTEN: &str =
    "An answer goes to the factory by its choice's word, not to the tracker.";

/// Why a ticket the factory holds on an unnamed blocker cannot be started.
pub const BLOCKED_WHY: &str = "It is blocked on a ticket that cannot be named here: a link to \
another repository, or a blocked marker or link list that does not read. It can be assigned \
to be worked on once that is mended or closes.";

/// Why a ticket in a plugin's phase cannot be started, held or planned:
/// the factory moves it on, by the plugin's own steps.
fn in_phase(phase: &str) -> String {
    format!("It is in {phase}, which the factory moves on.")
}

/// Why nothing may be logged now, or `None`: work runs on the ticket.
pub fn locked(now: &Ticket) -> Option<String> {
    let what = match now {
        Ticket::Running => "A cycle runs on it",
        Ticket::Planning => "A blueprint turn runs on it",
        Ticket::Refreshing => "Its pull request is being refreshed",
        _ => return None,
    };
    Some(format!(
        "{what}. Nothing can be added to the logbook until it stops."
    ))
}

/// Whether the person who filed a ticket may still withdraw it: until
/// production starts, and never while a planning turn or a refresh runs. A
/// question waits between planning turns, so it counts as planning that is
/// not running.
pub fn may_withdraw(now: &Ticket, has_pr: bool, cycle_started: bool) -> bool {
    !has_pr
        && !cycle_started
        && matches!(
            now,
            Ticket::NotReady
                | Ticket::Queued
                | Ticket::Held(_)
                | Ticket::Waits(_)
                | Ticket::Blocked
                | Ticket::Question
        )
}

/// Whether the filed text may be edited: the ticket page's lock.
pub fn may_change(now: &Ticket) -> bool {
    locked(now).is_none()
}

/// The state in a few plain words for the page's head.
pub fn says(now: &Ticket) -> String {
    match now {
        Ticket::Queued => "Assigned to be worked on".into(),
        Ticket::Running => "Being worked on".into(),
        Ticket::Planning => "Being blueprinted".into(),
        Ticket::Refreshing => "Its pull request is being refreshed".into(),
        Ticket::Held(h) => format!("Held: {}", h.reason),
        Ticket::Waits(on) => format!("Waits on {}", tickets(on)),
        Ticket::Blocked => "Blocked on a ticket not named here".into(),
        Ticket::Question => "Waiting on an answer".into(),
        Ticket::Phase(l) => format!("In {l}"),
        Ticket::NeedsPerson => "Stopped, needs a person".into(),
        Ticket::InReview => "Waiting for a merge".into(),
        Ticket::Done => "Done".into(),
        Ticket::NotReady => "Not assigned".into(),
    }
}

/// A label change in plain words, never the label: what the page and the
/// assistant say. `by` is the person who changed it, `None` the factory.
pub fn words(label: &str, added: bool, by: Option<&str>) -> String {
    let who = by.unwrap_or("someone");
    match (label, added) {
        (READY, true) => format!("{who} assigned this to be worked on"),
        (READY, false) => format!("{who} took this off the line"),
        (PLAN, true) => format!("{who} asked for a blueprint"),
        (REFINE, true) => format!("{who} asked to refine this"),
        (BLOCKED, true) => format!("{who} set this to wait on other tickets"),
        (BLOCKED, false) => format!("{who} set this to wait on nothing"),
        (label::LEAN, true) => format!("{who} chose the lean driver"),
        (RUNNING, true) => "the factory started work".into(),
        (RUNNING, false) => "the factory stopped work".into(),
        (PLANNING, true) => "the factory started the blueprint".into(),
        (PLANNING, false) => "the blueprint turn ended".into(),
        (REFRESHING, true) => "the factory started refreshing the pull request".into(),
        (REFRESHING, false) => "the refresh ended".into(),
        (QUESTION, true) => "waiting on an answer".into(),
        (QUESTION, false) => "the question was answered".into(),
        (NEEDS_PERSON, true) => "the factory stopped and needs a person".into(),
        (NEEDS_PERSON, false) => format!("{who} picked this up again"),
        (AWAITING_MERGE, true) => "the pull request waits for a merge".into(),
        (SHIPPED, true) => "shipped".into(),
        (l, true) if l.starts_with(label::PHASE) => format!("the factory moved this to {l}"),
        (l, false) if l.starts_with(label::PHASE) => format!("this left {l}"),
        (_, true) => format!("{who} added a mark"),
        (_, false) => format!("{who} took a mark off"),
    }
}

/// The comment a hold posts and its marker. The marker lets [`hold_live`]
/// find it again when the store is lost; the text stands on its own for
/// someone reading GitHub without industry, so it names `tehas:ready`.
pub fn hold(by: &str, reason: &str, waited_on: &[u64]) -> (String, Marker) {
    let waited = if waited_on.is_empty() {
        String::new()
    } else {
        format!(" It waited on {}.", tickets(waited_on))
    };
    let text = format!("Held by {by}: {reason}{waited}\n\nAdd `{READY}` again to release it.");
    (text, hold_marker(by, waited_on))
}

/// The hold marker for a hold by `by` that waited on `waited_on`.
pub fn hold_marker(by: &str, waited_on: &[u64]) -> Marker {
    let mut fields = vec![(HOLD_BY.to_owned(), by.to_owned())];
    if !waited_on.is_empty() {
        let on: Vec<String> = waited_on.iter().map(u64::to_string).collect();
        fields.push((HOLD_WAITED_ON.to_owned(), on.join(",")));
    }
    Marker::Project {
        name: hold_name(),
        key: None,
        fields,
    }
}

fn hold_name() -> MarkName {
    // HOLD keeps the rule of a mark's name; a test holds it.
    MarkName::new(HOLD).unwrap_or_else(|_| unreachable!("{HOLD} is a mark name"))
}

/// The hold marker among a comment's markers: one of [`HOLD`], read or
/// unreadable. A comment with one holds, whether or not it reads (see
/// [`hold_live`]).
fn hold_in(markers: &[Marker]) -> Option<&Marker> {
    markers.iter().find(|m| match m {
        Marker::Project { name, .. } => name.as_str() == HOLD,
        Marker::Unreadable {
            kind: MarkerKind::Project(name),
            ..
        } => name.as_str() == HOLD,
        _ => false,
    })
}

/// Whether a comment's markers make it a hold comment.
pub fn is_hold(markers: &[Marker]) -> bool {
    hold_in(markers).is_some()
}

/// The name a hold's marker is read with when its author's hold does not
/// count. It is written nowhere.
const UNCOUNTED: &str = "industry:hold-uncounted";

/// `markers` as they read when the hold among them does not count.
pub fn uncounted(markers: &[Marker]) -> Vec<Marker> {
    let mut out = markers.to_vec();
    for m in &mut out {
        if hold_in(std::slice::from_ref(m)).is_some()
            && let Ok(name) = MarkName::new(UNCOUNTED)
        {
            *m = Marker::Project {
                name,
                key: None,
                fields: Vec::new(),
            };
        }
    }
    out
}

/// The login of `a` in lower case, when it may be a person's: a program's
/// right cannot be asked for by its login, so what it writes always counts.
pub fn person(a: Option<&Account>) -> Option<String> {
    let a = a.filter(|a| !matches!(a.kind, AccountKind::Ours | AccountKind::Bot))?;
    Some(a.login.as_str().to_ascii_lowercase())
}

/// The people whose comments hold `item`, in lower case.
pub fn holders(item: &WorkItem) -> BTreeSet<String> {
    let notes = item.ticket_comments().items.iter();
    notes
        .filter(|c| is_hold(&c.markers))
        .filter_map(|c| person(c.author.as_ref()))
        .collect()
}

/// Takes the hold off each comment of `item` that one of `strangers` (in
/// lower case) wrote, so every reader of the ticket reads the same. The
/// comment stays.
pub fn settle(item: &mut WorkItem, strangers: &BTreeSet<String>) {
    let plans = item.blueprints.iter_mut().map(|b| &mut b.comments);
    let all = plans.chain([&mut item.notes]).flat_map(|t| &mut t.items);
    for c in all {
        if person(c.author.as_ref()).is_some_and(|l| strangers.contains(&l)) {
            c.markers = uncounted(&c.markers);
        }
    }
}

/// Whether `tehas:ready` ends a hold when `by` put it on: a person's word
/// does, and a program's does not, nor one of nobody the site names. The
/// site lets only a person who may set labels put it on.
pub fn releases(by: Option<&Account>) -> bool {
    by.is_some_and(|a| a.kind == AccountKind::Person)
}

/// Whether a comment's markers say its hold does not count ([`uncounted`]).
pub fn is_uncounted(markers: &[Marker]) -> bool {
    markers
        .iter()
        .any(|m| matches!(m, Marker::Project { name, .. } if name.as_str() == UNCOUNTED))
}

/// Whether a comment of `item` holds nothing by [`settle`].
pub fn has_uncounted(item: &WorkItem) -> bool {
    let mut notes = item.ticket_comments().items.iter();
    notes.any(|c| is_uncounted(&c.markers))
}

/// One comment as a hold reads it: when it was posted, its author, its
/// markers and its text without them, as the adapter read it.
#[derive(Clone, Copy, Debug)]
pub struct Said<'a> {
    pub at: u64,
    pub author: &'a str,
    pub markers: &'a [Marker],
    pub body: &'a str,
}

/// The live hold among an issue's comments, in any order: the latest hold
/// comment ([`is_hold`]), unless `tehas:ready` was added after it
/// (`ready_at`, the latest such time).
///
/// A hold comment whose marker or text does not read as [`hold`] writes
/// it, or that names another account than its author, still holds (#1269):
/// a person who meant to hold the ticket is obeyed, never ignored. Its hold
/// is its author's, and its reason says what did not read, so the page and
/// the millwright's report show it. It is released as any hold is.
pub fn hold_live(comments: &[Said<'_>], ready_at: Option<u64>) -> Option<Hold> {
    let (at, hold) = comments
        .iter()
        .filter_map(|c| Some((c.at, hold_of(c.author, hold_in(c.markers)?, c.body))))
        .max_by_key(|(at, _)| *at)?;
    match ready_at {
        Some(r) if r > at => None,
        _ => Some(hold),
    }
}

/// The hold a hold comment by `author` makes.
fn hold_of(author: &str, marker: &Marker, body: &str) -> Hold {
    let why = match parse_hold(marker, body) {
        Ok(h) if crate::login::same_login(&h.by, author) => return h,
        Ok(h) => format!("it names {}, but {author} wrote it", h.by),
        Err(why) => why.to_owned(),
    };
    Hold {
        by: author.to_owned(),
        reason: format!(
            "a hold comment that does not read ({why}); it holds as written until `{READY}` is added after it"
        ),
        waited_on: Vec::new(),
    }
}

/// A hold as [`hold`] writes it, from its marker and the comment's text, or
/// what in them does not read.
fn parse_hold(marker: &Marker, body: &str) -> Result<Hold, &'static str> {
    let Marker::Project { fields, .. } = marker else {
        return Err("its marker line does not read");
    };
    let mut by = None;
    let mut waited_on = Vec::new();
    for (name, value) in fields {
        match name.as_str() {
            HOLD_BY => by = Some(value.clone()),
            HOLD_WAITED_ON => {
                waited_on = value
                    .split(',')
                    .map(|n| n.parse::<u64>().ok())
                    .collect::<Option<Vec<_>>>()
                    .ok_or("`waited_on=` is not a list of numbers")?;
            }
            _ => return Err("the marker holds a word other than `by=` and `waited_on=`"),
        }
    }
    let by = by
        .filter(|b| !b.is_empty())
        .ok_or("the marker names nobody in `by=`")?;
    let said = body
        .lines()
        .next()
        .and_then(|l| l.strip_prefix(&format!("Held by {by}: ")))
        .ok_or("its second line does not begin `Held by <login>: `")?;
    let reason = match said.find(" It waited on ") {
        Some(i) => &said[..i],
        None => said,
    };
    Ok(Hold {
        by,
        reason: reason.to_owned(),
        waited_on,
    })
}

/// "#1", "#1 and #2", "#1, #2 and #3".
fn tickets(on: &[u64]) -> String {
    let names: Vec<String> = on.iter().map(|n| format!("#{n}")).collect();
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// How a ticket ended, in words, from the columns of a tickets index row:
/// whether it is a pull request, its state and state reason, whether it
/// merged, and its labels as a JSON list. A list that does not parse names
/// no label.
pub fn resolution(
    pull: bool,
    state: &str,
    reason: Option<&str>,
    merged: bool,
    labels: &str,
) -> String {
    let has = |l: &str| {
        serde_json::from_str::<Vec<String>>(labels).is_ok_and(|v| v.iter().any(|x| x == l))
    };
    match (pull, state) {
        (true, _) if merged => "merged",
        (true, "closed") => "closed without merging",
        (false, "closed") if has(SHIPPED) => "shipped: a merged pull request closed it",
        (false, "closed") if reason == Some("not_planned") => "closed as not planned",
        (false, "closed") => "closed",
        (_, _) if has(NEEDS_PERSON) => "open, parked",
        (true, _) if has(AWAITING_MERGE) => "open, awaiting merge",
        _ => "open",
    }
    .to_owned()
}
