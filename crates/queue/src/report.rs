//! Why a factory's queue stands still (#1410): the issues that only a person
//! can free, each cycle, and the links that the next sync takes back. It says
//! what it was told and changes nothing.
//!
//! Pure (AGENTS.md rule 4).

use std::collections::{BTreeMap, BTreeSet};

use crate::clock;
use crate::graph::By;
use crate::pick::{State, Unnamed, View};
use crate::plan::{Ask, Pair, Plan, Root, Until, Why};

/// The issues of `view` that something else than an edge holds, each with
/// why: what [`crate::plan`] has to be told. `questions` are the issues that
/// carry the question label; one that is not in `view` is left out.
///
/// An issue that waits on named issues is not here, as its edges say it. A
/// part of two epics is read in both: it is held when either says so.
pub fn held_without_edge(view: &View, questions: &BTreeSet<u64>) -> BTreeMap<u64, Why> {
    let mut held = BTreeMap::new();
    let mut waits = BTreeSet::new();
    for item in view.items() {
        let why = match &item.state {
            State::Held => Why::Person,
            State::Stuck(_) => Why::Stopped,
            State::NeedsApproval if questions.contains(&item.issue) => Why::Question,
            State::NeedsApproval => Why::Approval,
            State::Unnamed(Unnamed::Linked) => Why::Elsewhere,
            State::Unnamed(Unnamed::NoMarker | Unnamed::Edited | Unnamed::InBody)
            | State::Unreadable => Why::Unreadable,
            // It names no issue, so no edge says that it waits.
            State::Waits(on) if on.is_empty() => Why::Unreadable,
            State::Waits(_) => {
                waits.insert(item.issue);
                continue;
            }
            State::Running
            | State::Planning
            | State::Phase(_)
            | State::CanStart
            | State::InReview => continue,
        };
        held.entry(item.issue).or_insert(why);
    }
    held.retain(|issue, _| !waits.contains(issue));
    held
}

/// The issues of `view` that have started: a run, a planning turn or a
/// plugin's phase is on them, or their pull request is open, stopped or not.
/// What they are linked to holds them no more, so [`crate::plan`] has to be
/// told. A part of two epics is read in both: it has started when either says
/// so.
pub fn started(view: &View) -> BTreeSet<u64> {
    let items = view.items().filter(|i| match i.state {
        State::Running | State::Planning | State::Phase(_) | State::InReview | State::Stuck(_) => {
            true
        }
        State::CanStart
        | State::Waits(_)
        | State::Unnamed(_)
        | State::Unreadable
        | State::NeedsApproval
        | State::Held => false,
    });
    items.map(|i| i.issue).collect()
}

/// How many issues a line names of those it counts.
const NAMED: usize = 10;

/// What the report says of the queue as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing waits on a cycle, or on an issue that only a person can free.
    Moving,
    /// Issues wait on what only a person can end.
    DeadEnds,
    /// The queue was not read, or not taken, or no dead end was found but
    /// open issues did not read: they may be one.
    NotRead,
}

/// A cycle, with what stands behind it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Circle {
    pub ask: Ask,
    /// All that wait on it and are not in the cycle that the ask names,
    /// sorted.
    pub holds: Vec<u64>,
}

/// Why one factory's queue stands still, or that it does not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub factory: String,
    /// When the queue was read, in seconds since the epoch.
    pub read_at: i64,
    pub verdict: Verdict,
    /// The held issues that hold another one. Most queues have issues that
    /// only need approval, and those hold nobody up.
    pub roots: Vec<Root>,
    pub cycles: Vec<Circle>,
    /// The links that the next sync removes.
    pub take_back: Vec<Pair>,
    /// The open issues whose read failed, sorted. They are no roots: a person
    /// may have nothing to free there.
    pub unread: Vec<u64>,
    /// Why there is no plan. Then there is no root, no cycle and no link.
    pub not_read: Option<String>,
}

/// The report on `factory`, whose queue was read at `read_at`. `plan` is what
/// [`crate::plan`] gave, or why there is none, and `unread` the open issues
/// whose read failed ([`View::unread`]).
pub fn report(
    factory: &str,
    read_at: i64,
    unread: &BTreeSet<u64>,
    plan: Result<Plan, String>,
) -> Report {
    let (plan, not_read) = match plan {
        Ok(plan) => (plan, None),
        Err(why) => (Plan::default(), Some(why)),
    };
    let mut roots = plan.roots;
    roots.retain(|r| !r.holds.is_empty());
    let dead_ends = plan.dead_ends;
    let cycles: Vec<Circle> = plan
        .asks
        .into_iter()
        .map(|ask| {
            let until = Until::Cycle(ask.cut.from);
            let holds = dead_ends
                .iter()
                .filter(|(n, on)| on.contains(&until) && !ask.cycle.contains(n))
                .map(|(&n, _)| n)
                .collect();
            Circle { ask, holds }
        })
        .collect();
    let verdict = if !roots.is_empty() || !cycles.is_empty() {
        Verdict::DeadEnds
    } else if not_read.is_some() || !unread.is_empty() {
        Verdict::NotRead
    } else {
        Verdict::Moving
    };
    Report {
        factory: factory.to_owned(),
        read_at,
        verdict,
        roots,
        cycles,
        take_back: plan.take_back,
        unread: unread.iter().copied().collect(),
        not_read,
    }
}

/// The report for a person: a line for the queue, then one for each root,
/// each cycle and each link to be taken back, and one for the issues that did
/// not read.
pub fn text(report: &Report) -> String {
    let (factory, at) = (one_line(&report.factory), clock(report.read_at));
    let head = match (&report.not_read, report.verdict) {
        (Some(why), _) => format!("{factory}, at {at}: not read: {}", one_line(why)),
        (None, Verdict::DeadEnds) => format!("{factory}, read at {at}: dead ends"),
        (None, Verdict::Moving) => format!("{factory}, read at {at}: no dead ends"),
        (None, Verdict::NotRead) => format!("{factory}, read at {at}: not read in full"),
    };
    let mut lines = vec![head];
    lines.extend(report.roots.iter().map(root_line));
    lines.extend(report.cycles.iter().map(cycle_line));
    lines.extend(report.take_back.iter().map(|p| {
        format!(
            "- The next sync takes back the link that says #{} waits on #{}",
            p.from, p.on
        )
    }));
    if !report.unread.is_empty() {
        let issues = match report.unread.len() {
            1 => "1 open issue".to_owned(),
            count => format!("{count} open issues"),
        };
        let first = first(&report.unread);
        lines.push(format!("- {issues} did not read: {first}"));
    }
    lines.push(String::new());
    lines.join("\n")
}

/// `s` with each run of white space and control characters as one space.
fn one_line(s: &str) -> String {
    let words = s.split(|c: char| c.is_whitespace() || c.is_control());
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    words.join(" ")
}

/// How many wait on it, and the first of them.
fn waiting(holds: &[u64]) -> String {
    let count = holds.len();
    let wait = if count == 1 {
        "issue waits"
    } else {
        "issues wait"
    };
    format!("{count} {wait} on it: {}", first(holds))
}

/// The first [`NAMED`] of `issues`, and how many more there are.
fn first(issues: &[u64]) -> String {
    let named: Vec<String> = issues.iter().take(NAMED).map(hash).collect();
    let named = named.join(", ");
    match issues.len().saturating_sub(NAMED) {
        0 => named,
        more => format!("{named} and {more} more"),
    }
}

fn root_line(root: &Root) -> String {
    let why = match root.why {
        Why::Question => "asks a question that nobody has answered",
        Why::Person => "is held by a person",
        Why::Elsewhere => {
            "waits on a link to an issue in another repository, or on one that did not read"
        }
        Why::Unreadable => "is held, and no marker that reads says on what",
        Why::Approval => "needs approval",
        Why::Stopped => "has a stopped pull request that needs a person",
    };
    format!("- #{} {why}. {}", root.issue, waiting(&root.holds))
}

fn cycle_line(cycle: &Circle) -> String {
    let Ask {
        cycle: round,
        cut,
        by,
    } = &cycle.ask;
    let Pair { from, on } = cut;
    let by: Vec<&str> = by.iter().map(|by| writer(*by)).collect();
    let by = by.join(" and ");
    let line = if from == on {
        format!("- In a cycle of its own, #{from} waits on itself, said by {by}")
    } else {
        let round: Vec<String> = round.iter().map(hash).collect();
        let round = round.join(" on ");
        format!("- These wait on each other: {round}. To cut: #{from} waits on #{on}, said by {by}")
    };
    if cycle.holds.is_empty() {
        return line;
    }
    format!("{line}. {}", waiting(&cycle.holds))
}

fn writer(by: By) -> &'static str {
    match by {
        By::Marker => "a blocked marker",
        By::PersonLink => "a person's link",
        By::AppLink => "industry's link",
        By::UnknownLink => "a link of an unknown author",
        By::Part => "the epic's own list",
    }
}

fn hash(issue: &u64) -> String {
    format!("#{issue}")
}
