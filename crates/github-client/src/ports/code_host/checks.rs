//! `CodeHost::checks` on GitHub: a commit's check runs and its commit
//! statuses, each read whole in REST pages, folded into one list of checks,
//! and what they add up to by the ports' `Overall::of`.
//!
//! GitHub keeps two kinds of check on a commit. A check run belongs to an
//! App and a check suite (one workflow's run of the commit): every run is
//! read (`filter=all`), whatever GitHub's own `filter=latest` would fold,
//! which may take one job name across two workflows for one. The ports'
//! law (Decided 129 as amended by tehas#3251) holds the newest run of each
//! App, workflow, event and name where GitHub's workflow runs place the
//! suite, the newest by its start, then the larger id, one not started the
//! newest: a newer run of one workflow and event, such as a scheduled run
//! or a re-run, supersedes the older. A run waits when its status is not
//! `completed` or `in_progress`, and a run that waits and names no start
//! is not started. Where any run of the group that does not wait names no
//! start, the whole group is ordered by id alone, since ids rise with
//! creation, so a newer failure with no start is never read as older. A
//! suite no workflow run places keeps the newest of each App, suite and
//! name, by GitHub's run id, which grows.
//!
//! The workflow runs are read where one App has two runs of one name, in
//! one suite or several; a name with a single run per App folds the same
//! either way. The trigger looks at each name's runs alone, so the read of
//! every name and the read of one name place that name's suites alike. A
//! re-run keeps its workflow run's id and raises `run_attempt`, and GitHub
//! lists the run once, at its latest attempt's suite: each earlier
//! attempt's suite is read from the run's attempts and placed in the run's
//! workflow and event. The workflow pages and the attempts together are
//! bounded (`PLACE_READS_MAX`), and past it the answer is `Unread(Cut)`.
//!
//! A failed workflow read fails the answer. The port says such a read is
//! `Forbidden` where it is refused, else `Unread`. This adapter reads that
//! as a rule for the answers the workflow read gives of itself: a refusal
//! is `Forbidden`, and any other answer that cannot place the suites, a
//! 404 or 422 among them, is `Unread`. An outage (`Unavailable`), a spent
//! budget (`Spent`) and a sign-out (`SignedOut`) are outcomes of the whole
//! adapter (R6), and stay as any read gives them.
//!
//! Two limits of the amended law as this adapter reads it; the port does
//! not name them. A check run's writer sets its `started_at`, so a run
//! that says it started in the far future stays the newest of its
//! workflow and event wherever every run of it that does not wait names
//! a start. And the key has no branch, so one commit's runs of
//! one workflow and event on two branches (two pull requests of one sha)
//! fold together: a later pass from another branch or pull request
//! supersedes a failure.
//!
//! A commit status belongs to a context; the combined status gives the
//! newest state of each context, held as a check named by its context.
//! Nothing is folded across Apps, workflows, events or kinds: two Apps' or
//! two workflows' runs of one name, and a context of a run's name, are
//! each held, and `Overall::of` reads every one, so no pass hides
//! another's failure. A list past the bound is `Unread(Cut)`, never a
//! partial verdict.
//!
//! Every page must say the same total and hold nothing twice: a commit
//! whose checks changed while they were read is `Unread(Inconsistent)`. A
//! failure of any read fails the whole answer.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use tehas_ports::{
    ALL_MAX, At, Check, CheckStatus, Checks, CommitId, Conclusion, Outcome, Overall, Unread,
};

use super::super::REST_PAGE;
use super::super::identity::read;
use super::super::pools::Asked;
use super::super::site::Handle;
use super::super::wire::Ask;
use super::changes::at;
use crate::{Answer, Method, encoded};

#[derive(Deserialize)]
struct RunsPage {
    total_count: u64,
    check_runs: Vec<Run>,
}

#[derive(Deserialize)]
struct Run {
    id: u64,
    name: String,
    status: String,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    started_at: Option<String>,
    #[serde(default)]
    app: Option<App>,
    #[serde(default)]
    check_suite: Option<Suite>,
}

/// The check suite a run belongs to: one workflow's run of a commit.
#[derive(Deserialize)]
struct Suite {
    id: u64,
}

#[derive(Deserialize)]
struct App {
    id: u64,
}

#[derive(Deserialize)]
struct WorkflowsPage {
    total_count: u64,
    workflow_runs: Vec<WorkflowRun>,
}

/// One workflow's run of the commit, or one attempt of it: the workflow,
/// the event that started it, the check suite its jobs run in and which
/// attempt it is. A re-run keeps the run's id and raises its attempt;
/// GitHub lists the run once, at its latest attempt.
#[derive(Deserialize)]
struct WorkflowRun {
    id: u64,
    workflow_id: u64,
    event: String,
    #[serde(default)]
    check_suite_id: Option<u64>,
    #[serde(default)]
    run_attempt: Option<u32>,
}

/// The most requests one placing of the suites makes: the workflow runs'
/// pages and each earlier attempt of a re-run. Past it the answer is
/// `Unread(Cut)`: asked before each page, so short pages stop at the
/// bound, and before any attempt is read.
const PLACE_READS_MAX: u64 = 20;

/// A suite's workflow and event, by the suite's id.
type Places = BTreeMap<u64, (u64, String)>;

/// Where a run is folded with others of its App and name: by its workflow
/// and event where a workflow run places its suite, else by its suite.
#[derive(PartialEq, Eq)]
enum Place {
    Workflow(u64, String),
    Suite(Option<u64>),
}

#[derive(Deserialize)]
struct StatusPage {
    total_count: u64,
    statuses: Vec<Status>,
}

#[derive(Deserialize)]
struct Status {
    context: String,
    state: String,
}

/// The path of page `page` of the runs on `at` of `owner/name`, named
/// `check` when given, as `checks` asks it.
pub(crate) fn runs_path(
    owner: &str,
    name: &str,
    at: &CommitId,
    check: Option<&str>,
    page: u32,
) -> String {
    let named = check
        .map(|n| format!("&check_name={}", encoded(n)))
        .unwrap_or_default();
    format!(
        "/repos/{owner}/{name}/commits/{}/check-runs?filter=all&per_page={REST_PAGE}&page={page}{named}",
        at.as_str()
    )
}

/// The path of page `page` of the workflow runs on `at` of `owner/name`,
/// as `checks` asks it to place the suites.
fn workflows_path(owner: &str, name: &str, at: &CommitId, page: u32) -> String {
    format!(
        "/repos/{owner}/{name}/actions/runs?head_sha={}&exclude_pull_requests=true&per_page={REST_PAGE}&page={page}",
        at.as_str()
    )
}

/// The path of attempt `attempt` of workflow run `run` of `owner/name`.
fn attempt_path(owner: &str, name: &str, run: u64, attempt: u32) -> String {
    format!("/repos/{owner}/{name}/actions/runs/{run}/attempts/{attempt}")
}

/// The path of page `page` of the combined status of `at` on
/// `owner/name`, as `checks` asks it.
pub(crate) fn statuses_path(owner: &str, name: &str, at: &CommitId, page: u32) -> String {
    format!(
        "/repos/{owner}/{name}/commits/{}/status?per_page={REST_PAGE}&page={page}",
        at.as_str()
    )
}

/// GitHub's conclusion in the port's words: a success or a neutral end
/// passes; a skip is a skip; a failure, a time out and a run that could not
/// start fail; a cancel is a cancel; any other word, and a finished run that
/// names none, is `Unknown`, never a pass.
pub(crate) fn conclusion(word: Option<&str>) -> Conclusion {
    match word {
        Some("success" | "neutral") => Conclusion::Passed,
        Some("skipped") => Conclusion::Skipped,
        Some("failure" | "timed_out" | "startup_failure") => Conclusion::Failed,
        Some("cancelled") => Conclusion::Cancelled,
        _ => Conclusion::Unknown,
    }
}

/// How far a run is: done with its conclusion, running, or else waiting
/// (`queued`, `requested`, `waiting`, `pending`, or a word not known yet,
/// which is never read as done).
fn run_status(run: &Run) -> CheckStatus {
    match run.status.as_str() {
        "completed" => CheckStatus::Done(conclusion(run.conclusion.as_deref())),
        "in_progress" => CheckStatus::Running,
        _ => CheckStatus::Queued,
    }
}

/// Whether one App has two runs of one name, in one suite or several:
/// only then can placing the suites change which run is the newest. It
/// looks at each name's runs alone, so the read of every name and the read
/// of one place the suites of a name alike.
fn needs_places(runs: &[Run]) -> bool {
    let mut seen = BTreeSet::new();
    runs.iter()
        .any(|r| !seen.insert((r.app.as_ref().map(|a| a.id), r.name.as_str())))
}

/// Places `suite` in `place`; a suite already in another place is an
/// answer that disagrees with itself.
fn place(places: &mut Places, suite: u64, place: &(u64, String)) -> Result<(), Outcome> {
    if places.entry(suite).or_insert_with(|| place.clone()) != place {
        return Err(Outcome::Unread(Unread::Inconsistent));
    }
    Ok(())
}

/// Whether a run waits, its status any word but `completed` and
/// `in_progress` as `run_status` reads it, and its start if it names one.
fn start(run: &Run) -> Result<(bool, Option<At>), Outcome> {
    let at = run.started_at.as_deref().map(at).transpose()?;
    Ok((matches!(run_status(run), CheckStatus::Queued), at))
}

/// The newest of one group's runs, the first met at a tie. In a workflow
/// and event, where any run that does not wait names no start, the larger
/// id, since ids rise with creation; else a waiting run with no start
/// first, then by start, then the larger id. In a suite, the larger id.
fn newest(place: &Place, group: Vec<Run>) -> Result<Run, Outcome> {
    let starts = match place {
        Place::Workflow(..) if group.len() > 1 => {
            group.iter().map(start).collect::<Result<Vec<_>, _>>()?
        }
        _ => Vec::new(),
    };
    let by_id = starts.is_empty() || starts.iter().any(|(waits, at)| !waits && at.is_none());
    let rank = |i: usize, run: &Run| {
        let (waits, at) = if by_id { (false, None) } else { starts[i] };
        (waits && at.is_none(), at, run.id)
    };
    let mut best = 0;
    for (i, run) in group.iter().enumerate().skip(1) {
        if rank(i, run) > rank(best, &group[best]) {
            best = i;
        }
    }
    group
        .into_iter()
        .nth(best)
        .ok_or(Outcome::Unread(Unread::Inconsistent))
}

/// The newest run of each App, place and name, in the order each was first
/// met, as `newest` ranks the runs of one.
fn fold(runs: Vec<Run>, places: &Places) -> Result<Vec<Run>, Outcome> {
    let mut groups: Vec<(Place, Vec<Run>)> = Vec::new();
    for run in runs {
        let suite = run.check_suite.as_ref().map(|c| c.id);
        let place = match suite.and_then(|s| places.get(&s)) {
            Some((workflow, event)) => Place::Workflow(*workflow, event.clone()),
            None => Place::Suite(suite),
        };
        let app = run.app.as_ref().map(|a| a.id);
        let kept = groups.iter_mut().find(|(p, g)| {
            *p == place
                && g.first()
                    .is_some_and(|r| r.name == run.name && r.app.as_ref().map(|a| a.id) == app)
        });
        match kept {
            Some((_, group)) => group.push(run),
            None => groups.push((place, vec![run])),
        }
    }
    groups
        .into_iter()
        .map(|(place, group)| newest(&place, group))
        .collect()
}

/// A failure of a workflow read: refused is `Forbidden`; an outage, a
/// spent budget, a sign-out and an unread answer are what any read gives,
/// outcomes of the whole adapter; any other answer cannot place the
/// suites, `Unread(Inconsistent)`.
fn unplaced(outcome: Outcome) -> Outcome {
    match outcome {
        Outcome::Forbidden
        | Outcome::Unread(_)
        | Outcome::Unavailable { .. }
        | Outcome::Spent { .. }
        | Outcome::SignedOut => outcome,
        _ => Outcome::Unread(Unread::Inconsistent),
    }
}

/// A commit status's state in the port's words, as `Checks` folds it:
/// `success` passes, `failure` and `error` fail, `pending` is not done
/// (`Running`), any other word is done in a way not known, never a pass.
pub(crate) fn status_state(state: &str) -> CheckStatus {
    match state {
        "success" => CheckStatus::Done(Conclusion::Passed),
        "failure" | "error" => CheckStatus::Done(Conclusion::Failed),
        "pending" => CheckStatus::Running,
        _ => CheckStatus::Done(Conclusion::Unknown),
    }
}

impl Handle {
    /// One page of a checks read: GitHub's answer when it is done. GitHub
    /// answers 422 for a commit the repository does not hold: `NotFound`.
    fn checks_page(&mut self, path: String) -> Result<Answer, Outcome> {
        let answer = self.send_as_actor(Asked::Read, Ask::new(Method::GET, path))?;
        if answer.status == 422 {
            return Err(Outcome::NotFound);
        }
        self.judged(&answer, Asked::Read)?;
        Ok(answer)
    }

    /// The commit's check runs, every one read, the newest of each App,
    /// place and name kept (`fold`).
    fn runs_of(
        &mut self,
        owner: &str,
        repo: &str,
        at: &CommitId,
        name: Option<&str>,
    ) -> Result<Vec<Run>, Outcome> {
        let mut runs: Vec<Run> = Vec::new();
        let mut ids = BTreeSet::new();
        let mut total = None;
        for page in 1u32.. {
            let answer = self.checks_page(runs_path(owner, repo, at, name, page))?;
            let read: RunsPage = read(&answer.body)?;
            if read.total_count > u64::from(ALL_MAX.get()) {
                return Err(Outcome::Unread(Unread::Cut));
            }
            if *total.get_or_insert(read.total_count) != read.total_count {
                return Err(Outcome::Unread(Unread::Inconsistent));
            }
            let empty = read.check_runs.is_empty();
            for run in read.check_runs {
                if !ids.insert(run.id) {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                runs.push(run);
            }
            let held = runs.len() as u64;
            if held == read.total_count {
                break;
            }
            if held > read.total_count || empty {
                return Err(Outcome::Unread(Unread::Inconsistent));
            }
        }
        let places = if needs_places(&runs) {
            self.places_of(owner, repo, at)?
        } else {
            Places::new()
        };
        fold(runs, &places)
    }

    /// The workflow and event of each suite the commit's workflow runs
    /// place, every run read to the bound, and of each earlier attempt of a
    /// re-run, whose suite the list does not name.
    fn places_of(&mut self, owner: &str, repo: &str, at: &CommitId) -> Result<Places, Outcome> {
        let mut places = Places::new();
        let mut ids = BTreeSet::new();
        let mut total = None;
        let mut reads: u64 = 0;
        let mut reruns: Vec<(u64, u32, (u64, String))> = Vec::new();
        for page in 1u32.. {
            reads += 1;
            if reads > PLACE_READS_MAX {
                return Err(Outcome::Unread(Unread::Cut));
            }
            let answer = self
                .rest_get(workflows_path(owner, repo, at, page))
                .map_err(unplaced)?;
            let read: WorkflowsPage = read(&answer.body)?;
            if read.total_count > u64::from(ALL_MAX.get()) {
                return Err(Outcome::Unread(Unread::Cut));
            }
            if *total.get_or_insert(read.total_count) != read.total_count {
                return Err(Outcome::Unread(Unread::Inconsistent));
            }
            let empty = read.workflow_runs.is_empty();
            for run in read.workflow_runs {
                if !ids.insert(run.id) {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                let home = (run.workflow_id, run.event);
                if let Some(suite) = run.check_suite_id {
                    place(&mut places, suite, &home)?;
                }
                let attempt = run.run_attempt.unwrap_or(1);
                if attempt > 1 {
                    reruns.push((run.id, attempt, home));
                }
            }
            let held = ids.len() as u64;
            if held == read.total_count {
                break;
            }
            if held > read.total_count || empty {
                return Err(Outcome::Unread(Unread::Inconsistent));
            }
        }
        let earlier: u64 = reruns.iter().map(|(_, a, _)| u64::from(a - 1)).sum();
        if reads + earlier > PLACE_READS_MAX {
            return Err(Outcome::Unread(Unread::Cut));
        }
        for (id, latest, home) in reruns {
            for attempt in 1..latest {
                let answer = self
                    .rest_get(attempt_path(owner, repo, id, attempt))
                    .map_err(unplaced)?;
                let read: WorkflowRun = read(&answer.body)?;
                if read.id != id
                    || read.run_attempt != Some(attempt)
                    || (read.workflow_id, &read.event) != (home.0, &home.1)
                {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                if let Some(suite) = read.check_suite_id {
                    place(&mut places, suite, &home)?;
                }
            }
        }
        Ok(places)
    }

    /// The commit's combined status, whole: the newest state of each
    /// context.
    fn statuses_of(
        &mut self,
        owner: &str,
        repo: &str,
        at: &CommitId,
    ) -> Result<Vec<Status>, Outcome> {
        let mut statuses: Vec<Status> = Vec::new();
        let mut contexts = BTreeSet::new();
        let mut total = None;
        for page in 1u32.. {
            let answer = self.checks_page(statuses_path(owner, repo, at, page))?;
            let read: StatusPage = read(&answer.body)?;
            if read.total_count > u64::from(ALL_MAX.get()) {
                return Err(Outcome::Unread(Unread::Cut));
            }
            if *total.get_or_insert(read.total_count) != read.total_count {
                return Err(Outcome::Unread(Unread::Inconsistent));
            }
            let empty = read.statuses.is_empty();
            for status in read.statuses {
                if !contexts.insert(status.context.clone()) {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                statuses.push(status);
            }
            let held = statuses.len() as u64;
            if held == read.total_count {
                break;
            }
            if held > read.total_count || empty {
                return Err(Outcome::Unread(Unread::Inconsistent));
            }
        }
        Ok(statuses)
    }

    /// The runs' REST pages, then the statuses' REST pages: two calls for
    /// a commit with up to a hundred of each, and the workflow runs' pages
    /// and earlier attempts between them where one App has two runs of one
    /// name. Asked by name, the runs of that name and the status of that
    /// context alone.
    pub(super) fn checks_of(
        &mut self,
        at: &CommitId,
        name: Option<&str>,
    ) -> Result<Checks, Outcome> {
        let (owner, repo) = (self.shared.owner.clone(), self.shared.name.clone());
        let runs = self.runs_of(&owner, &repo, at, name)?;
        let statuses = self.statuses_of(&owner, &repo, at)?;
        let mut checks = Checks::default();
        checks.runs = runs
            .iter()
            .map(|r| Check::new(r.name.clone(), run_status(r)))
            .chain(
                statuses
                    .iter()
                    .filter(|s| name.is_none_or(|n| s.context == n))
                    .map(|s| Check::new(s.context.clone(), status_state(&s.state))),
            )
            .collect();
        checks.overall = Overall::of(&checks.runs);
        Ok(checks)
    }
}
