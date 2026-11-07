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

use crate::push::MovedFactory;
use crate::run::Runner;

/// The exit status `gh` gives when it has no credential.
const GH_NO_AUTH: i32 = 4;

/// Whether the settings change for this factory: moved, and to a tag that
/// is not the one it had. The push leaves the others out of the commit.
fn changed(m: &MovedFactory) -> bool {
    m.moved && m.from_tag != m.to_tag
}

/// What opening the pull request came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PullOutcome {
    /// Opened, as `gh` printed it.
    Opened { number: u64, url: String },
    /// No factory moved, so no pull request was opened and no `gh` ran.
    NothingMoved,
}

/// Why no pull request was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PullError {
    /// `gh` is not signed in on this laptop.
    NoCredential { repo: String, branch: String },
    /// `gh` ran and failed, or did not run. It is not tried again: a second
    /// try could open a second pull request.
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
                "no pull request for {branch} on {repo}: gh has no credential, run gh auth login"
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
/// `owner/name`. The body goes on standard input, never in an argument.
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
    let args: Vec<String> = [
        "pr",
        "create",
        "--repo",
        repo,
        "--head",
        branch,
        "--base",
        base,
        "--title",
        &title(industry, moved),
        "--body-file",
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let failed = |reason: String| PullError::Open {
        repo: repo.to_owned(),
        branch: branch.to_owned(),
        reason,
    };
    let out = runner
        .input("gh", &args, body(industry, moved).as_bytes())
        .map_err(|e| failed(format!("gh did not run: {e}")))?;
    if out.status == Some(GH_NO_AUTH) {
        return Err(PullError::NoCredential {
            repo: repo.to_owned(),
            branch: branch.to_owned(),
        });
    }
    if !out.ok() {
        return Err(failed(out.failure()));
    }
    let url = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .rfind(|l| l.starts_with("https://"))
        .unwrap_or("")
        .to_owned();
    match number_of(&url) {
        Some(number) => Ok(PullOutcome::Opened { number, url }),
        // gh said it worked, so the pull request may be there: say so, so
        // nobody runs it again into a second one.
        None => Err(failed(format!(
            "gh printed no pull request address ({:?}); look for one on the branch before trying again",
            String::from_utf8_lossy(&out.stdout).trim()
        ))),
    }
}

/// The number at the end of `https://host/owner/name/pull/<n>`.
fn number_of(url: &str) -> Option<u64> {
    let (rest, n) = url.rsplit_once('/')?;
    if !rest.ends_with("/pull") {
        return None;
    }
    n.parse().ok()
}
