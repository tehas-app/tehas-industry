//! The runs port: the runs of the code host's automation on a project,
//! read only. `Runs`, the handle; `Run`, one run; `RunFilter`, which runs a
//! list takes. No write is here: nothing starts, cancels or reruns a run.

use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

use crate::{Branch, CheckStatus, CommitId, Got, Reports, RunId, Took, WebLink};

/// Which runs a list takes. Every field narrows; the empty filter takes
/// every run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RunFilter {
    /// Runs of this commit.
    pub head_commit: Option<CommitId>,
    /// Runs of this branch.
    pub branch: Option<Branch>,
    /// Runs of the workflow of this name, as the site names it.
    pub workflow: Option<String>,
}

impl RunFilter {
    /// Whether `run` is one this filter takes.
    pub fn takes(&self, run: &Run) -> bool {
        self.head_commit
            .as_ref()
            .is_none_or(|c| *c == run.head_commit)
            && self
                .branch
                .as_ref()
                .is_none_or(|b| run.branch.as_ref() == Some(b))
            && self.workflow.as_ref().is_none_or(|w| *w == run.workflow)
    }
}

/// One run. Its status is a check's: queued, running, or done with a
/// conclusion, so a run that has not finished has none. A site's own
/// word for a conclusion is folded as a check's is, and one it does not
/// fold is `unknown`, never a pass.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Run {
    /// The site's number for it.
    pub id: RunId,
    /// How far it is, and how it ended.
    pub status: CheckStatus,
    /// The commit it ran on.
    pub head_commit: CommitId,
    /// The branch it ran for; None for a run of no branch, such as one of
    /// a tag.
    pub branch: Option<Branch>,
    /// The name of its workflow, as the site names it; empty where the
    /// site names none.
    pub workflow: String,
    /// Where a person opens it; None where the site gives no page.
    pub link: Option<WebLink>,
}

new!(
    Run {
        id: RunId,
        status: CheckStatus,
        head_commit: CommitId
    },
    branch,
    workflow,
    link
);

/// The runs of one project, read only.
pub trait Runs: Reports {
    /// The newest `first` runs the filter takes, newest first by when the
    /// site made each, with `more` when it holds more: one page, as a
    /// site's own list of runs reads it. A caller that wants older runs
    /// asks a larger `first`.
    fn recent(&mut self, filter: &RunFilter, first: NonZeroU32) -> Got<Took<Run>>;
    /// One run, by its number. `not-found` when the project has none of
    /// that number.
    fn run(&mut self, id: RunId) -> Got<Run>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Conclusion;

    fn run(workflow: &str, branch: Option<&str>, commit: &str) -> Run {
        let mut r = Run::new(
            RunId::new(7).unwrap(),
            CheckStatus::Done(Conclusion::Passed),
            CommitId::new(commit).unwrap(),
        );
        r.branch = branch.map(|b| Branch::new(b).unwrap());
        r.workflow = workflow.to_string();
        r
    }

    #[test]
    fn the_empty_filter_takes_every_run() {
        let f = RunFilter::default();
        assert!(f.takes(&run("ci", Some("main"), "abcdef1")));
        assert!(f.takes(&run("", None, "abcdef1")));
    }

    #[test]
    fn each_field_of_a_filter_narrows() {
        let r = run("ci", Some("main"), "abcdef1");
        let main = Some(Branch::new("main").unwrap());
        let mut f = RunFilter {
            branch: main.clone(),
            ..RunFilter::default()
        };
        assert!(f.takes(&r));
        f.workflow = Some("release".to_string());
        assert!(!f.takes(&r));
        f.workflow = Some("ci".to_string());
        f.head_commit = Some(CommitId::new("abcdef2").unwrap());
        assert!(!f.takes(&r));
        f.head_commit = Some(CommitId::new("abcdef1").unwrap());
        assert!(f.takes(&r));
        let on_branch = RunFilter {
            branch: main,
            ..RunFilter::default()
        };
        assert!(!on_branch.takes(&run("ci", None, "abcdef1")));
    }

    #[test]
    fn a_new_run_names_no_branch_workflow_or_page() {
        let r = Run::new(
            RunId::new(1).unwrap(),
            CheckStatus::Queued,
            CommitId::new("abcdef1").unwrap(),
        );
        assert_eq!(r.branch, None);
        assert_eq!(r.workflow, "");
        assert_eq!(r.link, None);
    }
}
