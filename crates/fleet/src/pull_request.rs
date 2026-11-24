//! The one pull request a rollout opens for the settings branch it pushed.
//!
//! It is opened and left there. Nothing in this crate lands it: AGENTS.md
//! rule 6 keeps that with the operator, who reads the body and decides.
//!
//! The branch, the repository and its default branch are inputs. The push
//! made the branch and read the other two from the checkout, so they are
//! taken as given and never worked out again here, where they could come
//! out different.

use std::fmt;

use github_client::ports::Reach;
use tehas_ports::{Actor, Body, Branch, NewChange, Outcome, Secret, Sent};

use crate::github;
use crate::push::MovedFactory;
use crate::run::Runner;

/// Whether the settings change for this factory: moved, and to a tag that
/// is not the one it had. The push leaves the others out of the commit.
fn changed(m: &MovedFactory) -> bool {
    m.moved && m.from_tag != m.to_tag
}

/// What opening the pull request came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PullOutcome {
    /// Opened, as GitHub answered it.
    Opened { number: u64, url: String },
    /// No factory moved, so nothing was asked of `gh` or GitHub.
    NothingMoved,
}

/// Why no pull request was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PullError {
    /// `gh` is not signed in on this laptop, or GitHub refused its token.
    NoCredential { repo: String, branch: String },
    /// GitHub refused the pull request or did not answer, in the ports'
    /// words. It is not tried again: a second try could open a second pull
    /// request.
    Open {
        repo: String,
        branch: String,
        reason: String,
    },
}

impl PullOutcome {
    pub fn exit_code(&self) -> i32 {
        0
    }
}

impl PullError {
    /// 78 is a setting the operator fixes, as everywhere in industry.
    pub fn exit_code(&self) -> i32 {
        match self {
            PullError::NoCredential { .. } => 78,
            PullError::Open { .. } => 1,
        }
    }
}

impl fmt::Display for PullOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PullOutcome::Opened { number, url } => {
                write!(f, "opened pull request #{number}: {url}")
            }
            PullOutcome::NothingMoved => {
                write!(f, "no factory moved, so no pull request was opened")
            }
        }
    }
}

impl fmt::Display for PullError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PullError::NoCredential { repo, branch } => write!(
                f,
                "no pull request for {branch} on {repo}: gh has no credential GitHub takes, run gh auth login"
            ),
            PullError::Open {
                repo,
                branch,
                reason,
            } => write!(f, "no pull request for {branch} on {repo}: {reason}"),
        }
    }
}

impl std::error::Error for PullError {}

/// The pull request's title.
pub fn title(industry: &str, moved: &[MovedFactory]) -> String {
    let n = moved.iter().filter(|m| changed(m)).count();
    let noun = if n == 1 { "factory" } else { "factories" };
    format!("industry-fleet: move {n} {noun} of {industry} to new tehas releases")
}

/// The pull request's body: a header, then one line per moved factory, so
/// a reviewer reads the change without opening the branch.
pub fn body(industry: &str, moved: &[MovedFactory]) -> String {
    let mut text = format!("industry-fleet moved these factories of {industry}:\n\n");
    for m in moved.iter().filter(|m| changed(m)) {
        text.push_str(&format!(
            "- {}: {} -> {} ({industry})\n",
            m.factory, m.from_tag, m.to_tag
        ));
    }
    text
}

/// Opens one pull request of `branch` against `base` on `repo`, which is
/// `owner/name`: `CodeHostWrites::open_change` as `Actor::Operator`, with
/// the token `gh` is signed in with on this laptop, their standing on
/// GitHub deciding it. The token goes in the request's header and the body
/// in its JSON, never in an argument. It is asked once; an answer that was
/// lost is settled by a read, never by a second request.
pub fn open_pull_request(
    runner: &impl Runner,
    repo: &str,
    base: &str,
    branch: &str,
    industry: &str,
    moved: &[MovedFactory],
) -> Result<PullOutcome, PullError> {
    if !moved.iter().any(changed) {
        return Ok(PullOutcome::NothingMoved);
    }
    let no_credential = || PullError::NoCredential {
        repo: repo.to_owned(),
        branch: branch.to_owned(),
    };
    let failed = |reason: String| PullError::Open {
        repo: repo.to_owned(),
        branch: branch.to_owned(),
        reason,
    };
    let branch_of =
        |name: &str| Branch::new(name).map_err(|_| failed(format!("{name:?} is not a branch")));
    let new = NewChange {
        head: branch_of(branch)?,
        base: branch_of(base)?,
        title: title(industry, moved),
        body: Body::Text(body(industry, moved)),
        draft: false,
        closes: Vec::new(),
    };
    let token = github::ambient_token(runner).ok_or_else(no_credential)?;
    let reach = Reach::Operator(Secret::new(token));
    let opened = github::pass(runner, repo, reach, move |h| {
        h.code_host_writes(&Actor::Operator)?.open_change(&new)
    })
    // No runtime or no site: nothing was sent.
    .map_err(failed)?;
    match opened {
        Ok(posted) => Ok(PullOutcome::Opened {
            number: posted.id.get(),
            url: posted.link.as_str().to_owned(),
        }),
        Err(Outcome::SignedOut) => Err(no_credential()),
        // The request may have reached GitHub before the answer was lost,
        // or GitHub opened it and its answer did not read.
        Err(
            o @ (Outcome::Unavailable {
                sent: Sent::Maybe, ..
            }
            | Outcome::Unread(_)),
        ) => Err(failed(format!("{}; {LOOK}", o.line()))),
        Err(o) => Err(failed(o.line().to_owned())),
    }
}

/// What a reason says when the pull request may exist after all.
const LOOK: &str = "look for one on the branch before trying again";
