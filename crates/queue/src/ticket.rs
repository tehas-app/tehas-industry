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
/// fails it until it is named or dropped here. Labels tehas dropped that an
/// older supported factory still reads are in [`OLDER`](label::OLDER).
pub mod label {
    pub const READY: &str = "tehas:ready";
    pub const URGENT: &str = "tehas:urgent";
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
    /// The one label the queue sets and clears.
    pub const NEXT: &str = "tehas:next";
    pub const BLOCKED: &str = "tehas:blocked";
    pub const REFRESHING: &str = "tehas:refreshing";
    pub const ALL_HANDS: &str = "tehas:all-hands";
    pub const EPIC: &str = "epic";
    pub const FINISH: &str = "tehas:finish";

    /// Every label above but those in [`OLDER`], in the order of
    /// `labels.tsv`.
    pub const ALL: [&str; 19] = [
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
        BLOCKED,
        REFRESHING,
        ALL_HANDS,
        EPIC,
        FINISH,
    ];

    /// Labels tehas v0.29.0 dropped for `tehas order` (`start-order`), which
    /// factories before it still read. They go once `factory_api::LOWEST`
    /// is v0.29.0 or later (#1029).
    pub const OLDER: [&str; 2] = [URGENT, NEXT];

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

    /// Whether the dispatcher starts an issue with `labels` once nothing it
    /// waits on is open: it carries `tehas:ready`, or `tehas:blocked` in no
    /// other flow.
    pub fn starts(mut has: impl FnMut(&str) -> bool) -> bool {
        has(READY) || (has(BLOCKED) && !FLOWS.iter().any(|f| has(f)))
    }
}

/// Labels industry owns, apart from tehas's: [`label::ALL`] is pinned to the
/// vendored `labels.tsv`, and these are not in it (plan
/// `docs/plans/2026-11-09-refactoring.md`, part 7). Each is named once here.
pub mod industry {
    /// A finding of industry's cycle findings, filed in the backlog.
    pub const IMPROVEMENT: &str = "tehas:improvement";
    /// A finding whose text names another repository of the stack.
    pub const CROSS_PROJECT: &str = "cross-project";

    /// Every label above.
    pub const ALL: [&str; 2] = [IMPROVEMENT, CROSS_PROJECT];

    /// The cross-project hold: a finding about another repository of the
    /// stack never starts on its own, whoever readied it. A person moves it
    /// to the repository it is about, or takes one of the two labels off.
    pub fn held(mut has: impl FnMut(&str) -> bool) -> bool {
        has(IMPROVEMENT) && has(CROSS_PROJECT)
    }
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
    /// Waits for these open tickets: the blocked marker tehas counts, or an
    /// earlier part of its epic.
    Waits(Vec<u64>),
    /// The factory holds it on a blocker nobody here can name: a link to
    /// another repository, or a marker or a link list that does not read.
    Blocked,
    /// A question waits for an answer.
    Question,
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
    /// Answers the question that waits, with one of its choices.
    Answer {
        choice: String,
    },
    /// "Add to logbook": a message from the chat, as a comment.
    Log {
        text: String,
    },
}

/// What one action does: the labels to add and remove, and the one comment
/// to post, all as the person who acted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    pub add: Vec<&'static str>,
    pub remove: Vec<&'static str>,
    pub comment: String,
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
/// writes, else the person `actor` names. An event with no actor (a deleted
/// account) is the factory's: nobody can be named for it.
pub fn source_of(label: &str, actor: Option<&str>, app: &str) -> Source {
    match actor {
        Some(a) if settings::same_login(a, app) => Source::App,
        _ if FACTORY_LABELS.contains(&label) => Source::Factory,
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
pub fn act(now: &Ticket, action: &Action, by: &str) -> Result<Step, String> {
    if let Some(why) = locked(now) {
        return Err(why);
    }
    let step = |add: Vec<&'static str>, remove: Vec<&'static str>, comment: String| {
        Ok(Step {
            add,
            remove,
            comment,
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
        Action::Top => match now {
            Ticket::Done => Err("This ticket is done.".into()),
            _ => step(
                vec![],
                vec![],
                format!("{by} moved this to the top of the queue."),
            ),
        },
        Action::Answer { choice } => match now {
            Ticket::Question if !choice.trim().is_empty() => {
                step(vec![], vec![], format!("{by} answered: {}", choice.trim()))
            }
            Ticket::Question => Err("Pick one of the answers.".into()),
            _ => Err("No question waits for an answer.".into()),
        },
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
                    step(vec![PLAN], vec![], format!("{by} asked for a plan."))
                }
                (Action::Refine, Ticket::NotReady | Ticket::Queued) => {
                    step(vec![REFINE], vec![], format!("{by} asked to refine this."))
                }
                (_, Ticket::Held(_)) => Err("It is held. Release it first.".into()),
                (_, Ticket::Question) => Err("A question waits for an answer first.".into()),
                (_, Ticket::NeedsPerson) => Err("It stopped. Try it again first.".into()),
                (_, Ticket::InReview) => Err("Its pull request waits for a merge.".into()),
                _ => Err("This ticket is done.".into()),
            }
        }
    }
}

/// Why a ticket the factory holds on an unnamed blocker cannot be started.
pub const BLOCKED_WHY: &str = "It is blocked on a ticket that cannot be named here: a link to \
another repository, or a blocked marker or link list that does not read. It can be assigned \
to be worked on once that is mended or closes.";

/// Why nothing may be logged now, or `None`: work runs on the ticket.
pub fn locked(now: &Ticket) -> Option<String> {
    let what = match now {
        Ticket::Running => "A cycle runs on it",
        Ticket::Planning => "A planning turn runs on it",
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
        Ticket::Planning => "Being planned".into(),
        Ticket::Refreshing => "Its pull request is being refreshed".into(),
        Ticket::Held(h) => format!("Held: {}", h.reason),
        Ticket::Waits(on) => format!("Waits on {}", tickets(on)),
        Ticket::Blocked => "Blocked on a ticket not named here".into(),
        Ticket::Question => "Waiting on an answer".into(),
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
        (PLAN, true) => format!("{who} asked for a plan"),
        (REFINE, true) => format!("{who} asked to refine this"),
        (label::URGENT, true) => format!("{who} made this urgent"),
        (label::URGENT, false) => format!("{who} made this no longer urgent"),
        (label::NEXT, true) => "this is next in the queue".into(),
        (label::NEXT, false) => "this is no longer next".into(),
        (BLOCKED, true) => format!("{who} set this to wait on other tickets"),
        (BLOCKED, false) => format!("{who} set this to wait on nothing"),
        (label::LEAN, true) => format!("{who} chose the lean driver"),
        (RUNNING, true) => "the factory started work".into(),
        (RUNNING, false) => "the factory stopped work".into(),
        (PLANNING, true) => "the factory started planning".into(),
        (PLANNING, false) => "the planning turn ended".into(),
        (REFRESHING, true) => "the factory started refreshing the pull request".into(),
        (REFRESHING, false) => "the refresh ended".into(),
        (QUESTION, true) => "waiting on an answer".into(),
        (QUESTION, false) => "the question was answered".into(),
        (NEEDS_PERSON, true) => "the factory stopped and needs a person".into(),
        (NEEDS_PERSON, false) => format!("{who} picked this up again"),
        (AWAITING_MERGE, true) => "the pull request waits for a merge".into(),
        (SHIPPED, true) => "shipped".into(),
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

/// The live hold among an issue's comments, as `(at, author, body)` in any
/// order: the latest hold comment whose author is the person it names, unless
/// `tehas:ready` was added after it (`ready_at`, the latest such time).
pub fn hold_live(comments: &[(u64, &str, &str)], ready_at: Option<u64>) -> Option<Hold> {
    let (at, hold) = comments
        .iter()
        .filter_map(|&(at, author, body)| {
            parse_hold(body).filter(|h| h.by == author).map(|h| (at, h))
        })
        .max_by_key(|(at, _)| *at)?;
    match ready_at {
        Some(r) if r > at => None,
        _ => Some(hold),
    }
}

fn parse_hold(body: &str) -> Option<Hold> {
    let mut lines = body.lines();
    let marker = lines
        .next()?
        .strip_prefix(HOLD_MARKER)?
        .strip_suffix("-->")?;
    let mut by = None;
    let mut waited_on = Vec::new();
    for part in marker.split_whitespace() {
        if let Some(b) = part.strip_prefix("by=") {
            by = Some(b.to_owned());
            continue;
        }
        let w = part.strip_prefix("waited_on=")?;
        waited_on = w
            .split(',')
            .map(|n| n.parse::<u64>().ok())
            .collect::<Option<Vec<_>>>()?;
    }
    let by = by.filter(|b| !b.is_empty())?;
    let said = lines.next()?.strip_prefix(&format!("Held by {by}: "))?;
    let reason = match said.find(" It waited on ") {
        Some(i) => &said[..i],
        None => said,
    };
    Some(Hold {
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
