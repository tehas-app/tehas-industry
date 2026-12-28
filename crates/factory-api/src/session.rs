//! A person's sandbox on a factory, as `tehas session` keeps it
//! (tehas-factory #3427 and #3428, the interface posted on #3424; epic
//! tehas-industry #1843): the arguments of its commands, what each prints,
//! and what its exit says. [`crate::factory::Factory`]'s `session_*`
//! methods run them. Building: tehas lists the word [`SESSIONS`] only
//! once it ships, and a factory without it has no sessions.
//!
//! The person's token goes on the command's standard input and nowhere
//! else: no argument, no reason, no log line holds it.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::V1;
use crate::factory::{LOGIN_MAX, Output, words};

/// `tehas session`: start, token, attach, check, save and end. Building
/// on tehas's side (`building=sessions` until it ships), so it is in
/// neither [`crate::NEEDED`] nor [`crate::OPTIONAL`], which hold the words
/// of tehas's vendored list.
pub const SESSIONS: &str = "sessions";

/// The longest `--author` taken: a name and an address.
pub const AUTHOR_MAX: usize = 320;
/// The longest token taken. GitHub's user access tokens are far shorter.
pub const TOKEN_MAX: usize = 1024;
/// The longest session name taken back on an argument list.
const NAME_MAX: usize = 100;

/// A sandbox running on a factory, as `tehas status --json` lists it
/// under `sessions`. What else tehas says of it (`attached`) industry does
/// not read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub name: String,
    pub login: String,
    pub since: DateTime<Utc>,
}

/// `tehas session start --json`: the session that runs for the login.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStarted {
    pub(crate) api: V1,
    /// The factory's name for it; opaque to a caller.
    pub name: String,
    pub login: String,
    /// False when one already ran for the login: it took the new token.
    pub new: bool,
    pub since: DateTime<Utc>,
}

/// `tehas session check --json`: whether the clone holds anything that is
/// not on GitHub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCheck {
    pub(crate) api: V1,
    pub name: String,
    pub clean: bool,
    pub changes: u32,
    pub stashes: u32,
    pub unpushed: Vec<String>,
}

/// `tehas session save --json`: the work pushed as the person, and the
/// session ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSaved {
    pub(crate) api: V1,
    pub name: String,
    /// The rescue branch, `sandbox/<login>/<date>`, that the changes and
    /// stashes went to as one commit.
    pub branch: String,
    /// Every branch pushed; empty for a clean session.
    pub pushed: Vec<String>,
    pub ended: bool,
}

/// `tehas session end --json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionEnded {
    pub(crate) api: V1,
    pub name: String,
    pub ended: bool,
}

/// Why `tehas session start` started nothing and asks the caller to wait:
/// its `"wait"` word on an exit 3.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionWait {
    /// No room in the factory's machine (`tehas.slice`).
    Full,
    /// The login's session is being saved or ended.
    Ending,
    /// A word this does not know, or none.
    Other(String),
}

/// What `tehas session start` printed on an exit 3.
#[derive(Deserialize, Serialize)]
pub(crate) struct WaitAnswer {
    pub(crate) api: V1,
    pub(crate) wait: String,
}

impl SessionWait {
    pub(crate) fn word(&self) -> &str {
        match self {
            SessionWait::Full => "full",
            SessionWait::Ending => "ending",
            SessionWait::Other(w) => w,
        }
    }

    fn of(word: &str) -> SessionWait {
        match word {
            "full" => SessionWait::Full,
            "ending" => SessionWait::Ending,
            other => SessionWait::Other(other.to_owned()),
        }
    }
}

/// Why a session command did not give its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionFailure {
    /// `start` started nothing, and says why (exit 3).
    Wait(SessionWait),
    /// No such session runs (exit 3 from `token` and `check`).
    Gone,
    /// `end` refused a session that holds work, without `--discard`
    /// (exit 3).
    Unclean,
    /// What industry would have sent is not what tehas takes, and nothing
    /// ran; or tehas refused it (exit 64).
    Refused(String),
    /// The factory has sessions off (exit 78).
    Off(String),
    /// It did not run, failed (exit 1, which leaves the session as it
    /// was), or its answer did not read.
    Failed(String),
}

impl std::fmt::Display for SessionFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SessionFailure::Wait(w) => write!(f, "tehas session: wait, {}", w.word()),
            SessionFailure::Gone => f.write_str("tehas session: no such session runs"),
            SessionFailure::Unclean => f.write_str("tehas session: the session holds work"),
            SessionFailure::Refused(why)
            | SessionFailure::Off(why)
            | SessionFailure::Failed(why) => write!(f, "tehas session: {why}"),
        }
    }
}

/// Whether `login` is an account name as tehas takes one on a command, in
/// `--login` and in `--by`. The rule is tehas's own, so it stands here and
/// not in the queue's.
pub(crate) fn login_ok(login: &str) -> bool {
    (1..=LOGIN_MAX).contains(&login.len())
        && !login.starts_with('-')
        && login
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Whether `author` is git's `Name <email>`, with no control character
/// and nothing that reads as a flag.
pub(crate) fn author_ok(author: &str) -> bool {
    let Some((name, rest)) = author.split_once(" <") else {
        return false;
    };
    (1..=AUTHOR_MAX).contains(&author.len())
        && !name.trim().is_empty()
        && !author.starts_with('-')
        && rest.ends_with('>')
        && rest.len() > 1
        && !author.chars().any(char::is_control)
}

/// Whether `token` is one line of printable ASCII, as a GitHub token is.
/// The bytes are never shown, so a refusal says only that.
pub(crate) fn token_ok(token: &[u8]) -> bool {
    (1..=TOKEN_MAX).contains(&token.len()) && token.iter().all(|b| b.is_ascii_graphic())
}

/// Whether `name`, the factory's name for a session, may go back on an
/// argument list: plain letters, digits, `.`, `_` and `-`, never first.
pub(crate) fn name_ok(name: &str) -> bool {
    (1..=NAME_MAX).contains(&name.len())
        && !name.starts_with(['-', '.'])
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// The arguments after `tehas` for `tehas session start --login <login>
/// --author <author> --json`; the token goes on standard input. None for a
/// login or an author tehas would refuse.
pub fn session_start_args(login: &str, author: &str) -> Option<Vec<String>> {
    (login_ok(login) && author_ok(author)).then(|| {
        words(&[
            "session", "start", "--login", login, "--author", author, "--json",
        ])
    })
}

/// The arguments after `tehas` for `tehas session token <name> --json`;
/// the token goes on standard input.
pub fn session_token_args(name: &str) -> Option<Vec<String>> {
    name_ok(name).then(|| words(&["session", "token", name, "--json"]))
}

/// The arguments after `tehas` for `tehas session attach <name>`, a
/// terminal into the session, for the front door (#1847) to run over its
/// own terminal.
pub fn session_attach_args(name: &str) -> Option<Vec<String>> {
    name_ok(name).then(|| words(&["session", "attach", name]))
}

/// The arguments after `tehas` for `tehas session check <name> --json`.
pub fn session_check_args(name: &str) -> Option<Vec<String>> {
    name_ok(name).then(|| words(&["session", "check", name, "--json"]))
}

/// The arguments after `tehas` for `tehas session save <name> --json`.
pub fn session_save_args(name: &str) -> Option<Vec<String>> {
    name_ok(name).then(|| words(&["session", "save", name, "--json"]))
}

/// The arguments after `tehas` for `tehas session end <name> [--discard]
/// --json`.
pub fn session_end_args(name: &str, discard: bool) -> Option<Vec<String>> {
    name_ok(name).then(|| {
        let mut w = words(&["session", "end", name]);
        if discard {
            w.push("--discard".to_owned());
        }
        w.push("--json".to_owned());
        w
    })
}

/// The answer of a session command that exited 0, read as `T`.
pub(crate) fn answer<T: serde::de::DeserializeOwned>(out: &Output) -> Result<T, SessionFailure> {
    let text = std::str::from_utf8(&out.stdout)
        .map_err(|_| SessionFailure::Failed("its answer is not UTF-8".to_owned()))?;
    serde_json::from_str(text.trim())
        .map_err(|e| SessionFailure::Failed(crate::Error::from(e).to_string()))
}

/// What an exit other than 0 and 3 says, the same for every session
/// command: 64 refused, 78 off, anything else failed.
pub(crate) fn other_exit(out: &Output) -> SessionFailure {
    match out.status {
        Some(64) => SessionFailure::Refused(out.failure()),
        Some(78) => SessionFailure::Off(out.failure()),
        _ => SessionFailure::Failed(out.failure()),
    }
}

/// What `tehas session start` said.
pub(crate) fn started(out: &Output) -> Result<SessionStarted, SessionFailure> {
    if out.ok() {
        return answer(out);
    }
    if out.not_yet() {
        let wait = answer::<WaitAnswer>(out)
            .map(|w| SessionWait::of(&w.wait))
            .unwrap_or_else(|_| SessionWait::Other(String::new()));
        return Err(SessionFailure::Wait(wait));
    }
    Err(other_exit(out))
}
