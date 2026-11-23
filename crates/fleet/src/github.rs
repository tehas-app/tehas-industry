//! GitHub as the operator's laptop asks it: through `github-client`, the one
//! HTTPS client industry's programs reach GitHub with, with the token `gh`
//! is signed in with here. The token travels only in a request's header,
//! never in an argument, an environment value, a log or a file (AGENTS.md
//! rule 5).
//!
//! What a rollout asks of GitHub is named through this module too: whether
//! the planned release may roll out (`check`), the push of the moved tags
//! to the settings repository (`push_moved`) and the pull request for that
//! branch (`open_pull_request`).

use crate::run::Runner;

pub use crate::pull_request::{PullError, PullOutcome, body, open_pull_request, title};
pub use crate::push::{
    ASKPASS, MovedFactory, PushError, PushOutcome, branch, commit_message, push_moved,
};
pub use crate::releases::{Checked, Refusal, check, may_roll_out};

/// The user agent GitHub requires.
pub const AGENT: &str = "industry-fleet";

/// `gh auth token`'s arguments.
pub fn token_read() -> Vec<String> {
    vec!["auth".to_owned(), "token".to_owned()]
}

/// A token is one word of visible ascii.
pub fn is_token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic())
}

/// The token `gh` is signed in with on this laptop. None when `gh` did not
/// run, has no sign-in, or printed something that is not a token, so a read
/// goes as a stranger's and a write stops.
pub fn ambient_token<R: Runner>(r: &R) -> Option<String> {
    let out = r
        .ask_env(
            "gh",
            &token_read(),
            &[("GH_PROMPT_DISABLED".to_owned(), "1".to_owned())],
        )
        .ok()?;
    if !out.ok() {
        return None;
    }
    let token = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    is_token(&token).then_some(token)
}

/// `work` run to its end from this program, which is not async.
pub fn blocking<T: Send>(
    work: impl Future<Output = Result<T, String>> + Send,
) -> Result<T, String> {
    github_client::blocking(work).unwrap_or_else(|| Err("GitHub could not be asked".to_owned()))
}
