//! `CodeHost::checks` on GitHub: a commit's check runs and its commit
//! statuses, each read whole in REST pages, folded into one list of checks,
//! and what they add up to by the ports' `Overall::of`.
//!
//! GitHub keeps two kinds of check on a commit. A check run belongs to an
//! App and a check suite (one workflow's run of the commit): every run is
//! read (`filter=all`), and the newest of each App, suite and name, by
//! GitHub's run id, which grows, is held. That is the ports' law (Decided
//! 129), read here whatever GitHub's own `filter=latest` would fold, which
//! may take one job name across two workflows for one. A commit status
//! belongs to a context; the combined status gives the newest state of
//! each context, held as a check named by its context. Nothing is folded
//! across Apps, suites or kinds: two Apps' or two workflows' runs of one
//! name, and a context of a run's name, are each held, and `Overall::of`
//! reads every one, so no pass hides another's failure. A list past the
//! bound is `Unread(Cut)`, never a partial verdict.
//!
//! Every page must say the same total and hold nothing twice: a commit
//! whose checks changed while they were read is `Unread(Inconsistent)`. A
//! failure of either read fails the whole answer.

use std::collections::BTreeSet;

use serde::Deserialize;
use tehas_ports::{
    ALL_MAX, Check, CheckStatus, Checks, CommitId, Conclusion, Outcome, Overall, Unread,
};

use super::super::identity::read;
use super::super::pools::Asked;
use super::super::site::Handle;
use super::super::wire::Ask;
use crate::{Answer, Method, encoded};

/// How many runs or statuses one page asks for.
const PAGE: u32 = 100;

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
        "/repos/{owner}/{name}/commits/{}/check-runs?filter=all&per_page={PAGE}&page={page}{named}",
        at.as_str()
    )
}

/// The path of page `page` of the combined status of `at` on
/// `owner/name`, as `checks` asks it.
pub(crate) fn statuses_path(owner: &str, name: &str, at: &CommitId, page: u32) -> String {
    format!(
        "/repos/{owner}/{name}/commits/{}/status?per_page={PAGE}&page={page}",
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
    /// check suite and name kept.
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
        // The ports' law (Decided 129): the newest run of each App, check
        // suite and name. Two workflows of one App may each have a job of
        // one name (`test`), and a passing one must never hide a failing
        // one; a rerun in one suite folds to its newest. Decided 129's
        // amendment (tehas#3251: a newer run of one workflow and event
        // supersedes) is a written departure until the beta
        // (docs/architecture.md, R2).
        let mut newest: Vec<Run> = Vec::new();
        for run in runs {
            let app = run.app.as_ref().map(|a| a.id);
            let suite = run.check_suite.as_ref().map(|c| c.id);
            let same = |r: &&mut Run| {
                r.name == run.name
                    && r.app.as_ref().map(|a| a.id) == app
                    && r.check_suite.as_ref().map(|c| c.id) == suite
            };
            match newest.iter_mut().find(same) {
                Some(kept) if kept.id < run.id => *kept = run,
                Some(_) => {}
                None => newest.push(run),
            }
        }
        Ok(newest)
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
    /// a commit with up to a hundred of each. Asked by name, the runs of
    /// that name and the status of that context alone.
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
