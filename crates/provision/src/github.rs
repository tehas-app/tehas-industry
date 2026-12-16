//! GitHub as industry asks it from the host and the laptop: through
//! github-client's ports (I4 slice 22b), one site per repository, each
//! made by the runner (`Runner::code_host_site`), so a test gives tehas's
//! fake `World` in its place.
//!
//! A release, a tag and a repository's tarball are read by nothing here
//! yet: the reader that asked for them is cut, and the reads come back as
//! a child host over the direct wire. What stands is the site itself, the
//! stranger's view of a repository, and this machine's own sign-in.

use std::sync::Arc;
use std::time::Duration;

use github_client::ports;
use tehas_ports::{Actor, Facts, Got, Secret, Site};

pub use github_client::app::App;
pub use github_client::ports::Reach;

use crate::create::Runner;

/// The user agent GitHub requires.
pub const AGENT: &str = "industry";

/// How long one pass of a host command may take: a release's download,
/// the longest, had fifteen minutes in 1.x.
pub const PASS: Duration = Duration::from_secs(15 * 60);

/// The site of `repo` acting as `reach`, as a host command makes it: on
/// the API root the runner names. What `Runner::code_host_site` gives
/// unless a test gives its own.
pub fn site<R: Runner + ?Sized>(r: &R, repo: &str, reach: Reach) -> Result<Arc<dyn Site>, String> {
    ports::command_site(AGENT, repo, reach, Some(&r.github_api()), PASS)
}

/// What GitHub shows a stranger of `repo`: `CodeHost::facts` as
/// `Actor::Anonymous`, with no credential, so it sees no more than a
/// stranger does. Err: no site could be made: why.
pub fn stranger_facts<R: Runner + ?Sized>(r: &R, repo: &str) -> Result<Got<Facts>, String> {
    ports::on_own_runtime(
        || r.code_host_site(repo, Reach::Anonymous),
        ports::HOST,
        |h| h.code_host(&Actor::Anonymous)?.facts(),
    )
}

/// Whether a stranger can read `repo`: GitHub shows it with no credential.
/// Any other answer, or none, counts as private.
pub fn is_public<R: Runner + ?Sized>(r: &R, repo: &str) -> bool {
    stranger_facts(r, repo).is_ok_and(|got| got.is_ok_and(|f| f.public))
}

/// How long `gh auth token` may take to say this machine's token.
const AMBIENT_BOUND: Duration = Duration::from_secs(20);

/// The token `gh` is signed in with on this machine, for a program run as
/// the operator: it travels in a request's header like any other, never on
/// a command line. None when `gh` has no sign-in, so the reads go as a
/// stranger's, which a public repository answers.
pub fn ambient_token<R: Runner + ?Sized>(r: &R) -> Option<String> {
    let args = ["auth".to_owned(), "token".to_owned()];
    let out = r.ask_within("gh", &args, AMBIENT_BOUND).ok()?;
    if !out.ok() {
        return None;
    }
    let token = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (!token.is_empty()).then_some(token)
}

/// Who a laptop reads as: the operator, with the token `gh` is signed in
/// with here, or a stranger when it has none.
pub fn ambient<R: Runner + ?Sized>(r: &R) -> Reach {
    match ambient_token(r) {
        Some(t) => Reach::Operator(Secret::new(t)),
        None => Reach::Anonymous,
    }
}
