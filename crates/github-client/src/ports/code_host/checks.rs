//! `CodeHost::checks` on GitHub: a commit's check runs, the newest of each
//! name alone, read whole in REST pages, and what they add up to by the
//! ports' `Overall::of`.
//!
//! GitHub's `filter=latest` gives the newest run of each name of each App;
//! two Apps may run checks of one name, so the newest of a name is held
//! again here, by GitHub's run id, which grows. Every page must say the
//! same total and no run twice: a commit whose runs changed while they were
//! read is `Unread(Inconsistent)`.

use std::collections::BTreeSet;

use serde::Deserialize;
use tehas_ports::{
    ALL_MAX, Check, CheckStatus, Checks, CommitId, Conclusion, Outcome, Overall, Unread,
};

use super::super::identity::read;
use super::super::pools::Asked;
use super::super::site::Handle;
use super::super::wire::Ask;
use crate::{Method, encoded};

/// How many runs one page asks for.
const PAGE: u32 = 100;

#[derive(Deserialize)]
struct Page {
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
        "/repos/{owner}/{name}/commits/{}/check-runs?filter=latest&per_page={PAGE}&page={page}{named}",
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
fn status(run: &Run) -> CheckStatus {
    match run.status.as_str() {
        "completed" => CheckStatus::Done(conclusion(run.conclusion.as_deref())),
        "in_progress" => CheckStatus::Running,
        _ => CheckStatus::Queued,
    }
}

impl Handle {
    /// One REST call a page of a hundred, read whole up to `ALL_MAX` runs.
    /// GitHub answers 422 for a commit the repository does not hold:
    /// `NotFound`.
    pub(super) fn checks_of(
        &mut self,
        at: &CommitId,
        name: Option<&str>,
    ) -> Result<Checks, Outcome> {
        let (owner, repo) = (self.shared.owner.clone(), self.shared.name.clone());
        let mut runs: Vec<Run> = Vec::new();
        let mut ids = BTreeSet::new();
        let mut total = None;
        for page in 1u32.. {
            let path = runs_path(&owner, &repo, at, name, page);
            let answer = self.send_as_actor(Asked::Read, Ask::new(Method::GET, path))?;
            if answer.status == 422 {
                return Err(Outcome::NotFound);
            }
            self.judged(&answer, Asked::Read)?;
            let read: Page = read(&answer.body)?;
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
        // The newest run of each name, in the order GitHub gave them.
        let mut newest: Vec<Run> = Vec::new();
        for run in runs {
            match newest.iter_mut().find(|r| r.name == run.name) {
                Some(kept) if kept.id < run.id => *kept = run,
                Some(_) => {}
                None => newest.push(run),
            }
        }
        let mut checks = Checks::default();
        checks.runs = newest
            .iter()
            .map(|r| Check::new(r.name.clone(), status(r)))
            .collect();
        checks.overall = Overall::of(&checks.runs);
        Ok(checks)
    }
}
