//! GitHub as industry asks it from the laptop: the token `gh` is signed
//! in with here, read by nothing else in this crate.
//!
//! The command site, the App, the reach and the API root are cut: they
//! were the built-in GitHub client's, and the client goes. The paths
//! that asked them stop working in the alpha and return on the
//! credential port (I-P17b, I-P18b). A release, a tag and a
//! repository's tarball are read by nothing here either: the reader
//! that asked for them is cut, and the reads come back as a child host
//! over the direct wire.

use std::time::Duration;

use crate::create::Runner;

/// The user agent GitHub requires.
pub const AGENT: &str = "industry";

/// How long one pass of a host command may take: a release's download,
/// the longest, had fifteen minutes in 1.x.
pub const PASS: Duration = Duration::from_secs(15 * 60);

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
