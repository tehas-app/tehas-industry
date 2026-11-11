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

use github_client::Http;
use github_client::repo::Repo;
use serde_json::{Value, json};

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
    /// GitHub refused the pull request or did not answer. It is not tried
    /// again: a second try could open a second pull request.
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

/// How much of GitHub's own message a reason keeps.
const MESSAGE_MAX: usize = 200;

/// Opens one pull request of `branch` against `base` on `repo`, which is
/// `owner/name`, through `github-client` with the token `gh` is signed in
/// with on this laptop. The token goes in the request's header and the body
/// in its JSON, never in an argument. The request is sent once.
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
    let token = github::ambient_token(runner).ok_or_else(no_credential)?;
    let request = json!({
        "title": title(industry, moved),
        "head": branch,
        "base": base,
        "body": body(industry, moved),
    });
    let api = runner.github_api();
    let (status, answer) = github::blocking(async {
        let http = Http::new(github::AGENT);
        Repo {
            http: &http,
            api: &api,
            repo,
            token: Some(&token),
        }
        .post("/pulls", &request, "the pull request")
        .await
    })
    // The request may have reached GitHub before the answer was lost.
    .map_err(|e| failed(format!("{e}; {LOOK}")))?;
    if status == 401 {
        return Err(no_credential());
    }
    if status != 201 {
        return Err(failed(refused(status, &answer)));
    }
    let opened: Option<(u64, String)> = serde_json::from_slice::<Value>(&answer)
        .ok()
        .and_then(|v| Some((v["number"].as_u64()?, v["html_url"].as_str()?.to_owned())));
    match opened {
        Some((number, url)) if number_of(&url) == Some(number) => {
            Ok(PullOutcome::Opened { number, url })
        }
        // GitHub said it worked, so the pull request is there: say so, so
        // nobody runs it again into a second one.
        _ => Err(failed(format!(
            "GitHub opened it but named no pull request address; {LOOK}"
        ))),
    }
}

/// What a reason says when the pull request may exist after all.
const LOOK: &str = "look for one on the branch before trying again";

/// GitHub's refusal as a reason: its status and the start of its message.
fn refused(status: u16, answer: &[u8]) -> String {
    let message = serde_json::from_slice::<Value>(answer)
        .ok()
        .and_then(|v| v["message"].as_str().map(str::to_owned));
    match message {
        Some(m) if !m.trim().is_empty() => {
            let m: String = m.trim().chars().take(MESSAGE_MAX).collect();
            format!("GitHub answered {status}: {m}")
        }
        _ => format!("GitHub answered {status}"),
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
