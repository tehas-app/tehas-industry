//! Why a factory's queue stands still (#1410): the issues that only a person
//! can free, each cycle, and the links that a later sync takes back. It says
//! what it was told and changes nothing.
//!
//! Pure (AGENTS.md rule 4).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::clock;
use crate::graph::{By, TooMany};
use crate::pick::{Overlap, State, Unnamed, View};
use crate::plan::{Ask, Pair, Plan, Root, Until, Why};

/// The issues of `view` that something else than an edge holds, each with
/// why: what [`crate::plan`] has to be told. `questions` are the issues that
/// carry the question label; one that is not in `view` is left out.
///
/// An issue that waits on named issues is not here, as its edges say it,
/// unless it has started ([`started`]): then its edges hold nothing. A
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
    // The plan drops the edges of what has started, so there the hold stays.
    let started = started(view);
    held.retain(|issue, _| !waits.contains(issue) || started.contains(issue));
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

/// How many paths a line names of those where issues meet.
const PATHS: usize = 3;

/// The most paths a [`Behind`] keeps.
const KEPT_PATHS: usize = 20;

/// How many places a ticket's page names where a person frees it.
const PLACES: usize = 3;

/// What the report says of the queue as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Nothing waits on a cycle, or on an issue that only a person can free. That says
    /// nothing of whether an issue can start.
    NoDeadEnds,
    /// Issues wait on what only a person can end.
    DeadEnds,
    /// The queue was not read, or not taken, or no dead end was found but
    /// open issues did not read: they may be one.
    NotRead,
}

/// A cycle, with what stands behind it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Circle {
    pub ask: Ask,
    /// All that wait on it and are not in the cycle that the ask names,
    /// sorted.
    pub holds: Vec<u64>,
}

/// What the factory says holds every start of its own, such as a limit of 0
/// cycles or a full disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    /// The factory's word for it. The list is open.
    pub why: String,
    /// Its line on it, for a person, in quotes already.
    pub text: String,
}

/// What the issue is at that others wait behind for a path ([`Behind`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum At {
    /// It runs or is being planned.
    Work,
    /// A refresh of its pull request is asked for or runs.
    Refresh,
    /// It goes first in the start order, and has not started.
    First,
    /// It did not read, so it may change any path.
    Unread,
}

/// The issues that could start and are kept out of the start order, since they
/// name a path that another one may change too. No link says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Behind {
    /// The issue they wait behind.
    pub issue: u64,
    pub at: At,
    /// Sorted.
    pub holds: Vec<u64>,
    /// Where they meet it, sorted, the first [`KEPT_PATHS`].
    pub paths: Vec<String>,
}

/// The overlap holds of a sync, one entry for each issue that others wait
/// behind and what it is at, by its number.
pub fn behind(held: &BTreeMap<u64, Overlap>) -> Vec<Behind> {
    let mut by: BTreeMap<(u64, At), Behind> = BTreeMap::new();
    for (&issue, o) in held {
        let at = match (o.unread, o.refresh, o.busy) {
            (true, _, _) => At::Unread,
            (_, Some(_), _) => At::Refresh,
            (_, _, true) => At::Work,
            _ => At::First,
        };
        let b = by.entry((o.with, at)).or_insert_with(|| Behind {
            issue: o.with,
            at,
            holds: Vec::new(),
            paths: Vec::new(),
        });
        b.holds.push(issue);
        b.paths.extend(o.shared.iter().cloned());
    }
    let mut all: Vec<Behind> = by.into_values().collect();
    for b in &mut all {
        b.paths.sort();
        b.paths.dedup();
        b.paths.truncate(KEPT_PATHS);
    }
    all
}

/// The graphs that have more issues than they take. Each says nothing then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limit {
    /// The one that [`crate::plan`] builds: no cycle is looked for.
    #[serde(default)]
    pub plan: Option<TooMany>,
    /// The one of the start order ([`crate::over`]).
    #[serde(default)]
    pub places: Option<TooMany>,
}

/// Why one factory's queue stands still, or that no issue and no link holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub factory: String,
    /// When the queue was read, in seconds since the epoch.
    pub read_at: i64,
    pub verdict: Verdict,
    /// The held issues that hold another one. Most queues have issues that
    /// only need approval, and those hold nobody up.
    pub roots: Vec<Root>,
    pub cycles: Vec<Circle>,
    /// The links that a later sync removes.
    pub take_back: Vec<Pair>,
    /// The open issues whose read failed, sorted. They are no roots: a person
    /// may have nothing to free there.
    pub unread: Vec<u64>,
    /// Why there is no plan. Then there is no root, no cycle and no link.
    pub not_read: Option<String>,
    /// The links that the code host refused to take back, from the caller.
    /// They change no verdict: such an issue is free once its blocker closes.
    #[serde(default)]
    pub stays: Vec<Pair>,
    /// Whether the factory was paused when the queue was read, from the caller: then it
    /// starts nothing, whatever the verdict. None where that is not known.
    #[serde(default)]
    pub paused: Option<bool>,
    /// What the factory said holds its starts then, from the caller. None where it
    /// named nothing. It changes no verdict.
    #[serde(default)]
    pub hold: Option<Hold>,
    /// The issues that wait behind another one for a path, from the caller
    /// ([`behind`]). They change no verdict: no person has to free them.
    #[serde(default)]
    pub behind: Vec<Behind>,
    /// Which graphs are over their limit, from the caller.
    #[serde(default)]
    pub limit: Limit,
}

/// The report on `factory`, whose queue was read at `read_at`. `plan` is what
/// [`crate::plan`] gave, or why there is none, and `unread` the open issues
/// whose read failed ([`View::unread`]). The caller sets `stays`, `paused`, `hold`,
/// `behind` and `limit`.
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
        Verdict::NoDeadEnds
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
        stays: Vec::new(),
        paused: None,
        hold: None,
        behind: Vec::new(),
        limit: Limit::default(),
    }
}

/// The report for a person: a line for the queue, then one for each root,
/// each cycle and each link to be taken back or refused, and one each for the
/// issues that did not read and for an order that is over its limit.
pub fn text(report: &Report) -> String {
    let (factory, at) = (one_line(&report.factory), clock(report.read_at));
    let head = match (&report.not_read, report.verdict) {
        (Some(why), _) => format!("{factory}, at {at}: not read: {}", one_line(why)),
        (None, Verdict::DeadEnds) => format!("{factory}, read at {at}: dead ends"),
        (None, Verdict::NoDeadEnds) => format!("{factory}, read at {at}: no dead ends"),
        (None, Verdict::NotRead) => format!("{factory}, read at {at}: not read in full"),
    };
    let mut lines = vec![head];
    if report.paused == Some(true) {
        lines.push(
            "- The factory is paused: it starts nothing until a person resumes it".to_owned(),
        );
    }
    // A pause is said above.
    let hold = report.hold.iter().filter(|h| h.why != "pause");
    lines.extend(hold.map(|h| {
        format!(
            "- The factory started nothing then, whatever waits. It says {}",
            one_line(&h.text)
        )
    }));
    lines.extend(report.roots.iter().map(|r| bullet(&root_line(r))));
    lines.extend(report.cycles.iter().map(|c| bullet(&cycle_line(c))));
    lines.extend(report.behind.iter().map(|b| bullet(&behind_line(b))));
    lines.extend(report.take_back.iter().map(|p| {
        format!(
            "- A later sync takes back the link that says #{} waits on #{}",
            p.from, p.on
        )
    }));
    lines.extend(report.stays.iter().map(|p| bullet(&stays_line(p))));
    if !report.unread.is_empty() {
        let issues = match report.unread.len() {
            1 => "1 open issue".to_owned(),
            count => format!("{count} open issues"),
        };
        let first = first(&report.unread);
        lines.push(format!("- {issues} did not read: {first}"));
    }
    // That the plan is over its limit is the reason in the first line.
    let places = Limit {
        plan: None,
        ..report.limit
    };
    lines.extend(limit_line(&places).map(|line| bullet(&line)));
    lines.push(String::new());
    lines.join("\n")
}

fn bullet(line: &str) -> String {
    format!("- {line}")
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

/// A link that industry wants gone and the code host keeps.
pub(crate) fn stays_line(Pair { from, on }: &Pair) -> String {
    format!(
        "The code host refused to take back industry's link that says #{from} waits on #{on}. \
         A person removes it on #{from}"
    )
}

/// What is not done for a queue over its limit. None when it is under.
pub(crate) fn limit_line(limit: &Limit) -> Option<String> {
    let many = limit.plan.or(limit.places)?;
    let plan = limit.plan.map(|_| "no cycle is looked for");
    let places = limit
        .places
        .map(|_| "what others wait on keeps its own place in the order");
    let not_done: Vec<&str> = plan.into_iter().chain(places).collect();
    Some(format!("{many}: {}", not_done.join(", and ")))
}

/// The line for the issues that wait behind another one for a path.
fn behind_line(b: &Behind) -> String {
    let n = b.issue;
    let what = match b.at {
        At::Work => format!("#{n} is in progress"),
        At::Refresh => format!("The pull request of #{n} is being refreshed"),
        At::First => format!("#{n} goes first and has not started"),
        At::Unread => format!("#{n} did not read, so it may change any file"),
    };
    let named: Vec<String> = b.paths.iter().take(PATHS).map(|p| one_line(p)).collect();
    let more = match b.paths.len().saturating_sub(PATHS) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let wait = match b.holds.len() {
        1 => "1 issue waits".to_owned(),
        count => format!("{count} issues wait"),
    };
    let (who, paths) = (first(&b.holds), named.join(", "));
    format!("{what}. {wait} behind it for what both may change, {paths}{more}: {who}")
}

/// The line for a held issue, without what marks it in a list.
pub(crate) fn root_line(root: &Root) -> String {
    let why = root_says(root.why);
    format!("#{} {why}. {}", root.issue, waiting(&root.holds))
}

fn root_says(why: Why) -> &'static str {
    match why {
        Why::Question => "asks a question that nobody has answered",
        Why::Person => "is held by a person",
        Why::Elsewhere => {
            "waits on a link to an issue in another repository, or on one that did not read"
        }
        Why::Unreadable => "is held, and no marker that reads says on what",
        Why::Approval => "needs approval",
        Why::Stopped => "has a stopped pull request that needs a person",
    }
}

/// Where a person frees `issue`, as its own page says it, one sentence for each
/// place. None where the report knows of none: then what it waits on moves by
/// itself, or its own state says what a person does.
pub fn person_at(report: &Report, issue: u64) -> Option<String> {
    let roots = report.roots.iter().filter(|r| r.holds.contains(&issue));
    let roots = roots.map(|r| {
        let why = root_says(r.why);
        format!("It waits on a person at #{}, which {why}.", r.issue)
    });
    let in_it = |c: &&Circle| c.ask.cycle.contains(&issue) || c.holds.contains(&issue);
    let circles = report.cycles.iter().filter(in_it).map(|c| {
        let Pair { from, on } = c.ask.cut;
        format!(
            "It waits on a person at #{from}: issues wait on each other in a circle, and the \
             link to cut says that #{from} waits on #{on}."
        )
    });
    let mut all: Vec<String> = roots.chain(circles).collect();
    let more = all.len().saturating_sub(PLACES);
    all.truncate(PLACES);
    if more > 0 {
        all.push(format!("And on {more} more."));
    }
    (!all.is_empty()).then(|| all.join(" "))
}

pub(crate) fn cycle_line(cycle: &Circle) -> String {
    let Ask {
        cycle: round,
        cut,
        by,
    } = &cycle.ask;
    let Pair { from, on } = cut;
    let by: Vec<&str> = by.iter().map(|by| writer(*by)).collect();
    let by = by.join(" and ");
    let line = if from == on {
        format!("In a cycle of its own, #{from} waits on itself, said by {by}")
    } else {
        let round: Vec<String> = round.iter().map(hash).collect();
        let round = round.join(" on ");
        format!("These wait on each other: {round}. To cut: #{from} waits on #{on}, said by {by}")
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
        By::AppLinkStays => "industry's link, which stays",
    }
}

fn hash(issue: &u64) -> String {
    format!("#{issue}")
}
