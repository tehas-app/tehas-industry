//! Why a factory's queue stands still (#1410): the issues that only a person
//! can free, each cycle, and the links that the next sync takes back. It says
//! what it was told and changes nothing.
//!
//! Pure (AGENTS.md rule 4).

use std::collections::{BTreeMap, BTreeSet};

use crate::clock;
use crate::graph::By;
use crate::pick::{State, Unnamed, View};
use crate::plan::{Ask, Pair, Plan, Root, Why};

/// The issues of `view` that something else than an edge holds, each with
/// why: what [`crate::plan`] has to be told. `questions` are the issues that
/// carry the question label; one that is not in `view` is left out.
///
/// An issue that waits on named issues is not here, as its edges say it. A
/// part of two epics is read in both: it is held when either says so.
pub fn held_without_edge(view: &View, questions: &BTreeSet<u64>) -> BTreeMap<u64, Why> {
    let mut held = BTreeMap::new();
    let mut waits = BTreeSet::new();
    let parts = view.epics.values().flat_map(|e| &e.parts);
    for item in view.loose.values().chain(parts) {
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

/// How many of the issues that wait on a root its line names.
const NAMED: usize = 10;

/// What the report says of the queue as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing waits on a cycle, or on an issue that only a person can free.
    Moving,
    /// Issues wait on what only a person can end.
    DeadEnds,
    /// The queue was not read, or not taken, so nothing is known of it.
    NotRead,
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
    pub asks: Vec<Ask>,
    /// The links that the next sync removes.
    pub take_back: Vec<Pair>,
    /// Why there is no plan. Then the lists above are empty.
    pub not_read: Option<String>,
}

/// The report on `factory`, whose queue was read at `read_at`. `plan` is what
/// [`crate::plan`] gave, or why there is none.
pub fn report(factory: &str, read_at: i64, plan: Result<Plan, String>) -> Report {
    let (plan, not_read) = match plan {
        Ok(plan) => (plan, None),
        Err(why) => (Plan::default(), Some(why)),
    };
    let mut roots = plan.roots;
    roots.retain(|r| !r.holds.is_empty());
    let verdict = if not_read.is_some() {
        Verdict::NotRead
    } else if roots.is_empty() && plan.asks.is_empty() {
        Verdict::Moving
    } else {
        Verdict::DeadEnds
    };
    Report {
        factory: factory.to_owned(),
        read_at,
        verdict,
        roots,
        asks: plan.asks,
        take_back: plan.take_back,
        not_read,
    }
}

/// The report for a person: a line for the queue, then one for each root,
/// each cycle and each link to be taken back.
pub fn text(report: &Report) -> String {
    let (factory, at) = (&report.factory, clock(report.read_at));
    if let Some(why) = &report.not_read {
        return format!("{factory}, at {at}: not read: {why}\n");
    }
    let found = match report.verdict {
        Verdict::DeadEnds => "dead ends",
        Verdict::Moving => "no dead ends",
        Verdict::NotRead => "not read",
    };
    let mut lines = vec![format!("{factory}, read at {at}: {found}")];
    lines.extend(report.roots.iter().map(root_line));
    lines.extend(report.asks.iter().map(ask_line));
    lines.extend(report.take_back.iter().map(|p| {
        format!(
            "- The next sync takes back the link that says #{} waits on #{}",
            p.from, p.on
        )
    }));
    lines.push(String::new());
    lines.join("\n")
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
    let count = root.holds.len();
    let wait = if count == 1 {
        "issue waits"
    } else {
        "issues wait"
    };
    let first: Vec<String> = root.holds.iter().take(NAMED).map(hash).collect();
    let more = match count.saturating_sub(NAMED) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let first = first.join(", ");
    format!(
        "- #{} {why}. {count} {wait} on it: {first}{more}",
        root.issue
    )
}

fn ask_line(ask: &Ask) -> String {
    let Pair { from, on } = ask.cut;
    let by: Vec<&str> = ask.by.iter().map(|by| writer(*by)).collect();
    let by = by.join(" and ");
    if from == on {
        return format!("- #{from} waits on itself, said by {by}");
    }
    let round: Vec<String> = ask.cycle.iter().map(hash).collect();
    let round = round.join(" on ");
    format!("- These wait on each other: {round}. To cut: #{from} waits on #{on}, said by {by}")
}

fn writer(by: By) -> &'static str {
    match by {
        By::Marker => "a blocked marker",
        By::PersonLink => "a person's link",
        By::AppLink => "industry's link",
        By::UnknownLink => "a link of an unknown author",
    }
}

fn hash(issue: &u64) -> String {
    format!("#{issue}")
}
