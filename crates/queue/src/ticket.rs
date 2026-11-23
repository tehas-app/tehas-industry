//! A ticket's one state, and what each action on it changes (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "How state changes").
//!
//! Pure (AGENTS.md rule 4): the caller reads the labels, the hold comments
//! and the blockers from GitHub, and applies the labels and the comment a
//! [`Step`] names, as the person who acted. tehas reads the same labels, so
//! nothing here may give one of its labels a meaning tehas does not. The
//! labels industry owns are in [`industry`].

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

pub use label::{
    AWAITING_MERGE, BLOCKED, NEEDS_PERSON, PLAN, PLANNING, QUESTION, READY, REFINE, REFRESHING,
    RUNNING, SHIPPED,
};

/// tehas's labels, each named once. tehas owns them and lists them in
/// `host/labels.tsv`, which the pull step vendors to `vendor/tehas/`; a test
/// holds [`ALL`](label::ALL) to that file, so a label tehas adds or drops
/// fails it until it is named or dropped here.
pub mod label {
    pub const READY: &str = "tehas:ready";
    pub const RUNNING: &str = "tehas:running";
    pub const AWAITING_MERGE: &str = "tehas:awaiting-merge";
    pub const SHIPPED: &str = "tehas:shipped";
    /// On the control issue: stops all dispatch.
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
    /// A finding of industry's cycle findings, filed in the backlog. tehas
    /// lists it since v1.0.0-beta.7.
    pub const IMPROVEMENT: &str = "tehas:improvement";

    // ALL and NAMED come from one list of the consts, so a name cannot be
    // paired with another const's label. The consts above stay plain items:
    // the surface generator reads ESCALATED and BLOCKED from the source.
    macro_rules! listed {
        ($($name:ident),+ $(,)?) => {
            /// Every label above, in the order of `labels.tsv`.
            pub const ALL: [&str; 20] = [$($name),+];
            /// Each label of [`ALL`] by the name of its const, for [`crate::fill`].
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

    /// The flows the dispatcher keeps a `tehas:blocked` issue out of its
    /// ready list for. A lone `tehas:blocked` starts once its blockers
    /// close, as if it carried `tehas:ready`.
    pub const FLOWS: [&str; 7] = [
        RUNNING,
        AWAITING_MERGE,
        QUESTION,
        PLANNING,
        REFRESHING,
        PLAN,
        REFINE,
    ];

    /// The labels that say a cycle has run on an issue. `tehas:planning` is
    /// not one: a ticket may be withdrawn between planning turns.
    pub const CYCLE: [&str; 4] = [RUNNING, REFRESHING, AWAITING_MERGE, SHIPPED];

    /// How the label of a plugin's phase of the ticket flow begins:
    /// `tehas:p-<plugin>-<phase>`. Plugins add phases industry does not
    /// know, so such a label is shown by its name, never dropped.
    pub const PHASE: &str = "tehas:p-";

    /// The first label of a plugin's phase among `labels`, in their order.
    pub fn phase<'a>(labels: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
        labels.into_iter().find(|l| l.starts_with(PHASE))
    }

    /// Whether the dispatcher starts an issue with `labels` once nothing it
    /// waits on is open: it carries `tehas:ready`, or `tehas:blocked` in no
    /// other flow.
    pub fn starts(mut has: impl FnMut(&str) -> bool) -> bool {
        has(READY) || (has(BLOCKED) && !FLOWS.iter().any(|f| has(f)))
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
        panic!("a label placeholder names no const of queue::ticket::label");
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

/// Labels industry owns, apart from tehas's: [`label::ALL`] is pinned to the
/// vendored `labels.tsv`, and these are not in it (plan
/// `docs/plans/2026-11-09-refactoring.md`, part 7). Each is named once here.
pub mod industry {
    /// A finding of industry's cycle findings, filed in the backlog. tehas
    /// lists the label itself now, so it is named once, in [`label`].
    pub use super::label::IMPROVEMENT;
    /// A finding whose text names another repository of the stack.
    pub const CROSS_PROJECT: &str = "cross-project";

    /// Every public label industry owns and tehas does not list
    /// (`docs/contract.md`). The labels below it are not in it: whether
    /// they are public is the owner's, and om's are building.
    pub const ALL: [&str; 1] = [CROSS_PROJECT];

    /// An issue the concierge filed for an anonymous visitor. It is the
    /// service's own name, `settings::CONCIERGE`; queue does not depend on
    /// settings, so a settings test holds the two equal.
    pub const CONCIERGE: &str = "concierge";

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

    /// The component a finding is about, `component:<component>`.
    pub fn component(component: &str) -> String {
        format!("component:{component}")
    }

    /// How bad a finding is, `severity:<severity>`.
    pub fn severity(severity: &str) -> String {
        format!("severity:{severity}")
    }

    /// The cross-project hold: a finding about another repository of the
    /// stack never starts on its own, whoever readied it. A person moves it
    /// to the repository it is about, or takes one of the two labels off.
    pub fn held(mut has: impl FnMut(&str) -> bool) -> bool {
        has(IMPROVEMENT) && has(CROSS_PROJECT)
    }
}

/// The plugin's phase an issue stands in, by its labels: the one answer
/// [`read`] and the queue's reading of an issue both ask, so the ticket
/// page, Obeya and the queue agree on it. A label of tehas's own flow says
/// more (a run, a planning turn, a refresh, shipped, a person needed, a
/// question, a pull request that waits for a merge), so with any of them
/// on there is none. A phase says more than what only the queue sees, its
/// cross-project hold and an open pull request that closes the issue,
/// which the ticket page does not read; neither starts a phase.
pub fn phase_of<'a>(labels: &BTreeSet<&'a str>) -> Option<&'a str> {
    let flow = [
        RUNNING,
        PLANNING,
        REFRESHING,
        SHIPPED,
        NEEDS_PERSON,
        QUESTION,
        AWAITING_MERGE,
    ];
    if flow.iter().any(|l| labels.contains(l)) {
        return None;
    }
    label::phase(labels.iter().copied())
}

/// How a hold comment begins. What follows on the line is `by=<login>` and,
/// when it waited on tickets, `waited_on=<n>,<n>`.
pub const HOLD_MARKER: &str = "<!-- industry:hold";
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
    Refine,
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
    /// "Add to logbook": a message from the chat, as a comment.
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
/// to post, all as the person who acted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    pub add: Vec<&'static str>,
    pub remove: Vec<&'static str>,
    pub comment: String,
    /// Close the issue with this reason, after the comment and the labels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub close: Option<Reason>,
}

/// The labels only the factory writes. One of them read on sync moves the
/// state and is never written back by industry.
pub const FACTORY_LABELS: [&str; 7] = [
    RUNNING,
    PLANNING,
    REFRESHING,
    AWAITING_MERGE,
    SHIPPED,
    QUESTION,
    NEEDS_PERSON,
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
}

/// Who changed `label`: the workshop's App when `actor` is `app` (either form of
/// its login, `<slug>` or `<slug>[bot]`), the factory for a label only it
/// writes or for any other App (`<slug>[bot]`), else the person `actor`
/// names. An App is never a person: a plugin acts as the factory's bot
/// (tehas 2.1), and what it does is not an allowed person's act. An event
/// with no actor (a deleted account) is the factory's: nobody can be named
/// for it.
pub fn source_of(label: &str, actor: Option<&str>, app: &str) -> Source {
    match actor {
        Some(a) if crate::login::same_login(a, app) => Source::App,
        _ if FACTORY_LABELS.contains(&label) => Source::Factory,
        Some(a) if a.ends_with("[bot]") => Source::Factory,
        Some(a) if !a.is_empty() => Source::Person(a.to_owned()),
        _ => Source::Factory,
    }
}

/// The state, from the issue's labels, what it waits on that is still open,
/// whether the factory holds it on a blocker nobody can name (`unnamed`, from
/// `queue::blocked`), and its live hold. A hold counts only while
/// `tehas:ready` is off, since tehas starts a ready ticket whatever a comment
/// says.
pub fn read(labels: &BTreeSet<&str>, waits: &[u64], unnamed: bool, hold: Option<&Hold>) -> Ticket {
    let has = |l: &str| labels.contains(l);
    if has(SHIPPED) {
        return Ticket::Done;
    }
    if has(REFRESHING) {
        return Ticket::Refreshing;
    }
    if has(RUNNING) {
        return Ticket::Running;
    }
    if has(PLANNING) {
        return Ticket::Planning;
    }
    if let Some(h) = hold
        && !has(READY)
    {
        return Ticket::Held(h.clone());
    }
    if has(NEEDS_PERSON) {
        return Ticket::NeedsPerson;
    }
    if has(QUESTION) {
        return Ticket::Question;
    }
    if has(AWAITING_MERGE) {
        return Ticket::InReview;
    }
    if let Some(p) = phase_of(labels) {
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
            close: None,
        })
    };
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
            _ => step(
                vec![],
                vec![],
                format!("{by} moved this to the top of the queue."),
            ),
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
            step(vec![], remove, hold_comment(by, reason, &waited_on))
        }
        Action::Release => match now {
            Ticket::Held(h) => {
                let add = if h.waited_on.is_empty() {
                    vec![READY]
                } else {
                    vec![READY, BLOCKED]
                };
                step(add, vec![], format!("{by} released the hold."))
            }
            _ => Err("It is not held.".into()),
        },
        Action::Start | Action::Retry | Action::Plan | Action::Refine => {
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
                (Action::Start, Ticket::NotReady) => step(
                    vec![READY],
                    vec![],
                    format!("{by} assigned this to be worked on."),
                ),
                (Action::Start, Ticket::Queued) => Err("It is assigned already.".into()),
                (Action::Retry, Ticket::NeedsPerson) => step(
                    vec![READY],
                    vec![],
                    format!("{by} asked the factory to try again."),
                ),
                (Action::Retry, _) => Err("Only a stopped ticket can be tried again.".into()),
                (Action::Plan, Ticket::NotReady | Ticket::Queued) => {
                    step(vec![PLAN], vec![], format!("{by} asked for a blueprint."))
                }
                (Action::Refine, Ticket::NotReady | Ticket::Queued) => {
                    step(vec![REFINE], vec![], format!("{by} asked to refine this."))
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
/// line ([`label::starts`] reads a lone `tehas:blocked` as ready).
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

/// Whether the person who filed a ticket may still withdraw it (spec
/// `2026-11-06-ticket-wizard.md`, "Walking back"): until production starts,
/// and never while a planning turn or a refresh runs. A question waits
/// between planning turns, so it counts as planning that is not running.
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

/// The comment a hold posts. The marker line lets [`hold_live`] find it
/// again when the store is lost; the rest stands on its own for someone
/// reading GitHub without industry, so it names `tehas:ready`.
pub fn hold_comment(by: &str, reason: &str, waited_on: &[u64]) -> String {
    let on: Vec<String> = waited_on.iter().map(u64::to_string).collect();
    let marker = if on.is_empty() {
        format!("{HOLD_MARKER} by={by} -->")
    } else {
        format!("{HOLD_MARKER} by={by} waited_on={} -->", on.join(","))
    };
    let waited = if on.is_empty() {
        String::new()
    } else {
        format!(" It waited on {}.", tickets(waited_on))
    };
    format!("{marker}\nHeld by {by}: {reason}{waited}\n\nAdd `{READY}` again to release it.")
}

/// Whether a comment is a hold comment: its first line that is not blank,
/// with any quote marks (`>`) and spaces before it taken off, begins with
/// [`HOLD_MARKER`]. Such a comment holds, whether or not the rest of it
/// reads (see [`hold_live`]).
pub fn is_hold_comment(body: &str) -> bool {
    body.lines()
        .map(|l| l.trim_start_matches(|c: char| c == '>' || c.is_whitespace()))
        .find(|l| !l.is_empty())
        .is_some_and(|l| l.starts_with(HOLD_MARKER))
}

/// The live hold among an issue's comments, as `(at, author, body)` in any
/// order: the latest hold comment ([`is_hold_comment`]), unless
/// `tehas:ready` was added after it (`ready_at`, the latest such time).
///
/// A hold comment that does not read as [`hold_comment`] writes it, or that
/// names another account than its author, still holds (#1269): a person who
/// meant to hold the ticket is obeyed, never ignored. Its hold is its
/// author's, and its reason says what did not read, so the page and the
/// millwright's report show it. It is released as any hold is.
pub fn hold_live(comments: &[(u64, &str, &str)], ready_at: Option<u64>) -> Option<Hold> {
    let (at, hold) = comments
        .iter()
        .filter(|(_, _, body)| is_hold_comment(body))
        .map(|&(at, author, body)| (at, hold_of(author, body)))
        .max_by_key(|(at, _)| *at)?;
    match ready_at {
        Some(r) if r > at => None,
        _ => Some(hold),
    }
}

/// The hold a hold comment by `author` makes.
fn hold_of(author: &str, body: &str) -> Hold {
    let why = match parse_hold(body) {
        Ok(h) if h.by == author => return h,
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

/// A hold comment as [`hold_comment`] writes it, or what in it does not
/// read.
fn parse_hold(body: &str) -> Result<Hold, &'static str> {
    let mut lines = body.lines();
    let marker = lines
        .next()
        .and_then(|l| l.strip_prefix(HOLD_MARKER))
        .ok_or("its first line is not the marker")?
        .strip_suffix("-->")
        .ok_or("the marker does not end in `-->`")?;
    let mut by = None;
    let mut waited_on = Vec::new();
    for part in marker.split_whitespace() {
        if let Some(b) = part.strip_prefix("by=") {
            by = Some(b.to_owned());
            continue;
        }
        let w = part
            .strip_prefix("waited_on=")
            .ok_or("the marker holds a word other than `by=` and `waited_on=`")?;
        waited_on = w
            .split(',')
            .map(|n| n.parse::<u64>().ok())
            .collect::<Option<Vec<_>>>()
            .ok_or("`waited_on=` is not a list of numbers")?;
    }
    let by = by
        .filter(|b| !b.is_empty())
        .ok_or("the marker names nobody in `by=`")?;
    let said = lines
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
