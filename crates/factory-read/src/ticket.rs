//! The runs of one ticket: which is its last, whether it is at work, and whether that is
//! known, how old the word is and what was cut off. This is the one place that decides it,
//! for either road and every page.
//!
//! The factory's list has the runs that ended. A cycle at work is in the status alone, and
//! becomes a run when it ends, so one says nothing without the other. A run in the list
//! without an end has no end on record, which never says that it works.

use std::fmt;

use chrono::{DateTime, TimeDelta, Utc};
use factory_api::mcp::{Session, SessionLines, SessionLog};
use serde_json::json;

use crate::answers::{Unread, damaged};
use crate::pages::{FactoryStatus, RunsPage};
use crate::reads::ReadError;
use crate::time;

/// The log that each cycle at work has.
const CONSOLE: &str = "console";

/// What the factory's answers leave open of a ticket's runs, each with its age or its count.
/// The first three are of the status, the last three of what is listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// The status does not say which cycles run.
    NoCycles,
    /// It names no cycle of the ticket, and is from this time, or of no time.
    OldCycles(Option<DateTime<Utc>>),
    /// It names the cycle at work, and is from this time, or of no time.
    OldAtWork(Option<DateTime<Utc>>),
    /// It names no cycle, which can mean that the factory could not read them.
    MaybeUnread,
    /// The list of runs is more than ten minutes old.
    OldList,
    /// The factory left this many runs out of it as damaged, newer ones among them.
    CutList(u64),
}

/// `at` in words, or that there is no time.
struct Since<'a>(&'a Option<DateTime<Utc>>);

impl fmt::Display for Since<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(at) => write!(f, "at {}", time::text(*at)),
            None => f.write_str("at a time it does not give"),
        }
    }
}

impl fmt::Display for Doubt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Doubt::NoCycles => f.write_str("the factory did not say which cycles run"),
            Doubt::OldCycles(at) => {
                write!(f, "the factory last said {} which cycles run", Since(at))
            }
            Doubt::OldAtWork(at) => write!(
                f,
                "the factory last said {} that this run is at work, and it may have ended since",
                Since(at)
            ),
            Doubt::MaybeUnread => f.write_str(
                "the factory may not have been able to read which cycles run, so a newer run of \
                 the ticket may be missing",
            ),
            Doubt::OldList => f.write_str(
                "the factory's list of runs is old, so a newer run of the ticket may be missing",
            ),
            Doubt::CutList(n) => write!(
                f,
                "the factory left {n} damaged run(s) out of its list, so a newer run of the \
                 ticket may be missing"
            ),
        }
    }
}

impl Doubt {
    /// Whether no run can be called the last one: the status has no word on a cycle.
    fn hides_the_last(&self) -> bool {
        matches!(self, Doubt::NoCycles | Doubt::OldCycles(_))
    }

    /// Whether it is of the list alone.
    fn is_of_the_list(&self) -> bool {
        matches!(self, Doubt::OldList | Doubt::CutList(_))
    }
}

/// What an empty list of cycles in a status says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoneNamed {
    /// That none runs: a list that could not be read is left out.
    NoneRuns,
    /// That, or that the list could not be read, where the status is stale.
    OrUnread,
}

/// The runs of one ticket. What is asked of them comes with the doubts it has, so no page
/// can show the one without holding the other.
#[derive(Clone, Debug, PartialEq)]
pub struct TicketRuns {
    /// Newest first, each run as the factory gave it. Before them stands the cycle at work,
    /// with its id, its issue, its start and the name of its console.
    lines: SessionLines,
    /// The id of the cycle at work.
    at_work: Option<String>,
    doubts: Vec<Doubt>,
}

/// The last run of a ticket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastRun {
    pub id: String,
    /// Whether it is at work, as the status says.
    pub live: bool,
    /// Its logs, where the list names them.
    pub logs: Option<Vec<SessionLog>>,
}

/// A cycle at work, which is no run yet.
struct AtWork {
    /// The id that its log is read by.
    id: String,
    /// When it began, as the factory says it.
    began: String,
    start: DateTime<Utc>,
}

impl AtWork {
    /// Whether one of `runs` is what this cycle became when it ended. The run has an id of
    /// its own, with a start that is somewhat later, so it is told by its start: an issue
    /// has one cycle at a time. A run that says no kind is a work run, as elsewhere.
    fn has_ended_in(&self, runs: &SessionLines) -> bool {
        runs.sessions.iter().any(|run| {
            let start = run["started"].as_str().and_then(time::read);
            let is_work = run["kind"].as_str().is_none_or(|kind| kind == "work");
            is_work && start.is_some_and(|start| start >= self.start)
        })
    }
}

/// The cycle of `issue` that runs by `status`. One whose start does not read has no id,
/// and is an error.
fn at_work(status: &FactoryStatus, issue: u64) -> Result<Option<AtWork>, Unread> {
    let own = status
        .cycles
        .iter()
        .flatten()
        .filter(|c| c.issue == Some(issue) && c.running == Some(true));
    let mut newest: Option<AtWork> = None;
    for cycle in own {
        let began = cycle.started_at.clone().unwrap_or_default();
        let id = time::running_id(issue, &began);
        let (Some(id), Some(start)) = (id, time::read(&began)) else {
            return Err(damaged("status", "the start of a cycle at work"));
        };
        if newest.as_ref().is_none_or(|n| start > n.start) {
            newest = Some(AtWork { id, began, start });
        }
    }
    Ok(newest)
}

/// What `status` leaves open of a ticket, of which it names a cycle `at_work` or none. That
/// it is `stale` does not say that the cycles are old: it is so too where only the queue's
/// count is.
fn doubt_of_status(
    status: &FactoryStatus,
    at_work: bool,
    says: NoneNamed,
    now: DateTime<Utc>,
) -> Option<Doubt> {
    const OLD: TimeDelta = TimeDelta::minutes(10);
    if status.cycles.is_none() {
        return Some(Doubt::NoCycles);
    }
    if !status.stale {
        return None;
    }
    let is_old = status.time.is_none_or(|at| (now - at).abs() > OLD);
    match (is_old, at_work) {
        (true, true) => Some(Doubt::OldAtWork(status.time)),
        (true, false) => Some(Doubt::OldCycles(status.time)),
        (false, false) if says == NoneNamed::OrUnread => Some(Doubt::MaybeUnread),
        (false, _) => None,
    }
}

impl TicketRuns {
    /// `lines` with the cycle `at_work` among them, and all that is in doubt of them.
    pub fn new(lines: SessionLines, at_work: Option<String>, doubts: Vec<Doubt>) -> TicketRuns {
        TicketRuns {
            lines,
            at_work,
            doubts,
        }
    }

    /// The runs of `issue` by a `status` and a `page` of its runs, the status read first.
    pub(crate) fn of(
        issue: u64,
        status: &FactoryStatus,
        says: NoneNamed,
        page: RunsPage<SessionLines>,
        now: DateTime<Utc>,
    ) -> Result<TicketRuns, Unread> {
        let mut lines = page.runs;
        let of_another =
            |run: &serde_json::Value| run["issue"].as_u64().is_some_and(|n| n != issue);
        lines.sessions.retain(|run| !of_another(run));
        let at_work = at_work(status, issue)?.filter(|cycle| !cycle.has_ended_in(&lines));
        let of_status = doubt_of_status(status, at_work.is_some(), says, now);
        let of_list = [
            page.stale.then_some(Doubt::OldList),
            (page.left_out > 0).then_some(Doubt::CutList(page.left_out)),
        ];
        let doubts = of_status.into_iter().chain(of_list.into_iter().flatten());
        let id = at_work.map(|AtWork { id, began, .. }| {
            let line = json!({"id": id, "kind": "work", "issue": issue, "started": began,
                              "logs": [{"file": CONSOLE}]});
            lines.sessions.insert(0, line);
            id
        });
        Ok(TicketRuns::new(lines, id, doubts.collect()))
    }

    /// The ticket's last run with what is in doubt of its being so, or none when it has
    /// none. An error where it is not known. What the list lacks is no doubt of a cycle at
    /// work: that one is the last whatever is missing before it.
    pub fn last(&self) -> Result<Option<(LastRun, Vec<Doubt>)>, ReadError> {
        let is_of_it = |d: &&Doubt| self.at_work.is_none() || !d.is_of_the_list();
        let doubts: Vec<Doubt> = self.doubts.iter().filter(is_of_it).cloned().collect();
        let not_known = |d: &Doubt| Err(ReadError::NotKnown(d.clone()));
        if let Some(hides) = doubts.iter().find(|d| d.hides_the_last()) {
            return not_known(hides);
        }
        let Some(line) = self.lines.sessions.first() else {
            // That it has none is said of a whole list alone.
            return doubts.first().map_or(Ok(None), not_known);
        };
        let run: Option<Session> = serde_json::from_value(line.clone()).ok();
        let run = run.and_then(|run| Some((run.id.filter(|id| !id.is_empty())?, run.logs)));
        let (id, logs) = run.ok_or_else(|| damaged("runs", "the newest run"))?;
        let live = self.at_work.as_ref() == Some(&id);
        Ok(Some((LastRun { id, live, logs }, doubts)))
    }

    /// The runs, and all that is in doubt of them.
    pub fn list(self) -> (SessionLines, Vec<Doubt>) {
        (self.lines, self.doubts)
    }
}

#[cfg(test)]
mod tests;
