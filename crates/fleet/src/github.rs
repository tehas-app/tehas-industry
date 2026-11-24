//! GitHub as the operator's laptop asks it: through github-client's ports
//! (I4 slice 22c), one site per repository, each made by the runner
//! (`Runner::code_host_site`), so a test gives tehas's fake `World` in its
//! place. The site acts as the operator, with the token `gh` is signed in
//! with here, or as a stranger when it has none. The token travels only in
//! a request's header, never in an argument, an environment value, a log or
//! a file (AGENTS.md rule 5).
//!
//! What a rollout asks of GitHub is named through this module too: whether
//! the planned release may roll out (`check`), the push of the moved tags
//! to the settings repository (`push_moved`) and the pull request for that
//! branch (`open_pull_request`).

use std::sync::Arc;
use std::time::Duration;

use github_client::ports::{self, Handles, Reach};
use tehas_ports::{Got, Secret, Site};

use crate::run::Runner;

pub use crate::pull_request::{PullError, PullOutcome, body, open_pull_request, title};
pub use crate::push::{ASKPASS, MovedFactory, PushError, PushOutcome, branch, push_moved};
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

/// Who the laptop reads as: the operator, with the token `gh` is signed
/// in with here, or a stranger when it has none.
pub fn ambient<R: Runner>(r: &R) -> Reach {
    match ambient_token(r) {
        Some(t) => Reach::Operator(Secret::new(t)),
        None => Reach::Anonymous,
    }
}

/// How long one pass of the laptop's may take: two release reads, or the
/// one pull request.
pub const PASS: Duration = Duration::from_secs(60);

/// The site of `repo` acting as `reach`, on the API root the runner names:
/// what `Runner::code_host_site` gives unless a test gives its own.
pub fn site<R: Runner + ?Sized>(r: &R, repo: &str, reach: Reach) -> Result<Arc<dyn Site>, String> {
    ports::command_site(AGENT, repo, reach, Some(&r.github_api()), PASS)
}

/// One pass of the laptop over `repo`'s site as `reach`, `run` given its
/// handles, counted under the fleet's caller. Err: no runtime or no site
/// could be made, why; then nothing was sent.
pub(crate) fn pass<R, T>(
    r: &R,
    repo: &str,
    reach: Reach,
    run: impl FnOnce(&Handles) -> Got<T> + Send + 'static,
) -> Result<Got<T>, String>
where
    R: Runner,
    T: Send + 'static,
{
    ports::on_own_runtime(|| r.code_host_site(repo, reach), ports::FLEET, run)
}
