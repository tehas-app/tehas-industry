//! industry-wizard: the ticket wizard (spec `2026-11-06-ticket-wizard.md`).
//! A signed-in person shapes a feature or a bug with a chat that knows the
//! project, and files it only when they press "File it on GitHub".
//!
//! The model matches an idea against a project's code, docs, memory and
//! issues with the reading tools, and every one of them only reads. Its one
//! other tool writes the draft to the wizard's own store. The checkout is
//! the one place that runs `git`, and it never puts a token in an argument
//! or in the repository's configuration. Filing goes to the workshop, which
//! writes it with the person's own token: the wizard never holds one. The
//! wizard holds no App key either: its reads use a short-lived token that
//! the workshop mints for one factory's repository and that can only read.

use std::sync::Arc;

// Generated whole by `cargo xtask web`, with a preload list for every
// script; the pages use only some of them.
#[allow(dead_code)]
mod assets;
mod checkout;
pub mod config;
pub mod decide;
mod issues;
mod memory;
mod read;
mod store;
pub mod tools;
pub mod turn;
pub mod web;
mod workshop;

// What the wizard keeps, and the workshop as it asks it: the two things
// the service is built from that are not the model's to reach. The answer
// is read loose at the seam and typed beside it: `Standing`, `ReadToken`
// and `Filed` name the shapes the wizard reads of it (IND-G4a,
// tehas-obeya#329).
pub use store::{Line, Offer, Stale, Store, TicketVersion, Walked, Who};
pub use workshop::{Answer, Filed, ReadToken, Standing, Workshop};

/// The names a child (git, vipune) is given from the wizard's
/// environment, when it has them. The list is an allowlist (G10 N8-4,
/// #2011): a variable outside it reaches no child, so a new secret
/// under a new name reaches none until a person names it here. The
/// proxy and certificate names are written out, both cases of the
/// proxy ones: forgetting them would break git in transit, and adding
/// a name to this list is a design of its own. The askpass and prompt
/// settings git is given are named at the git call, outside this list.
///
/// `ALL_PROXY` joined the list on its own design (#2295): git reads it
/// through curl, so a person routed by it alone would lose the proxy in
/// transit. It is the host's way out, not the wizard's secret. A proxy
/// address can carry a user and password, and the child needs them to
/// pass that proxy, so it is given whole, as the other proxy names are.
pub const CHILD_ENV: [&str; 14] = [
    "PATH",
    "HOME",
    "LANG",
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "GIT_SSL_CAINFO",
];

/// How the environment of a child is looked at: `child_env_by` reads
/// the names of `CHILD_ENV` through one of these, the wizard's own or
/// a test's.
pub type ChildEnv<'a> = dyn Fn(&str) -> Option<String> + Send + Sync + 'a;

/// `cmd` started from an empty environment and given exactly the names
/// of `CHILD_ENV` that `look` answers for. A child of the wizard holds
/// no other variable.
pub fn child_env_by(
    cmd: &mut tokio::process::Command,
    mut look: impl FnMut(&str) -> Option<String>,
) -> &mut tokio::process::Command {
    cmd.env_clear();
    for name in CHILD_ENV {
        if let Some(value) = look(name) {
            cmd.env(name, value);
        }
    }
    cmd
}

/// `child_env_by` against the wizard's own environment.
pub fn child_env(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    child_env_by(cmd, |name| std::env::var(name).ok())
}

/// Spawns tries made of one `cmd` after the first, when the binary is busy.
const SPAWN_RETRIES: u32 = 3;
const SPAWN_GAP: std::time::Duration = std::time::Duration::from_millis(20);

/// Starts `cmd`. A binary another process still holds open for writing
/// (`ETXTBSY`, as just after it was written) is tried again a few times.
/// A failure logs `what` and the error's kind only: the arguments and the
/// environment can hold what a person typed.
pub async fn spawn(
    cmd: &mut tokio::process::Command,
    what: &str,
) -> std::io::Result<tokio::process::Child> {
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Ok(child) => return Ok(child),
            Err(e)
                if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < SPAWN_RETRIES =>
            {
                tries += 1;
                tokio::time::sleep(SPAWN_GAP).await;
            }
            Err(e) => {
                eprintln!("wizard: {what} could not be started: {:?}", e.kind());
                return Err(e);
            }
        }
    }
}

/// A token or a key: redact's, whose `Debug` is `Secret(..)` and which has
/// no `Display`, so it does not reach a log by accident.
pub use redact::Secret;

/// `owner/name` as GitHub allows it, and nothing else. A repository named
/// anywhere in this crate has passed this, so it cannot be a flag, a path
/// that climbs or a second URL.
pub fn valid_repo(repo: &str) -> bool {
    let part = |s: &str| {
        !s.is_empty()
            && s.len() <= 100
            && !s.starts_with('.')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    match repo.split_once('/') {
        Some((owner, name)) => part(owner) && part(name),
        None => false,
    }
}

/// How long before it expires a token is asked again, in seconds.
pub const RENEW_BEFORE: u64 = 5 * 60;

/// One factory's read token, which the workshop mints for that factory's
/// repository alone ([`workshop::Workshop::token`]). Kept in memory only, and
/// used until [`RENEW_BEFORE`] before it expires. The workshop mints one only
/// for a person's session, so it is asked with the last session that called
/// on this factory ([`Token::offer`]); until one has, and once the workshop
/// no longer takes it, nothing is asked. With no token, every read is a
/// stranger's: it fails on a private repository, and nothing widens.
#[derive(Default)]
pub struct Token {
    source: Option<(Arc<workshop::Workshop>, String)>,
    /// The token and when it expires, in seconds. Held across an ask, so two
    /// callers ask once.
    held: tokio::sync::Mutex<Option<(Arc<Secret>, u64)>>,
    /// The session the next ask goes with.
    session: std::sync::Mutex<Option<Secret>>,
}

impl Token {
    /// The token the workshop mints for `factory`.
    pub fn from_workshop(workshop: Arc<workshop::Workshop>, factory: &str) -> Token {
        Token {
            source: Some((workshop, factory.to_owned())),
            ..Token::default()
        }
    }

    /// A session the workshop just took for this factory: the next ask goes
    /// with it. True when there was none before, so nothing could be asked.
    pub fn offer(&self, session: &str) -> bool {
        let mut s = self.session.lock().unwrap_or_else(|e| e.into_inner());
        let first = s.is_none();
        *s = Some(Secret::new(session));
        first
    }

    /// The token to use now.
    pub async fn get(&self) -> Option<Arc<Secret>> {
        self.get_at(u64::try_from(net::now()).unwrap_or(0)).await
    }

    /// The token to use at `now`, in seconds: the one held while it has more
    /// than [`RENEW_BEFORE`] left, else a new one from the workshop.
    pub async fn get_at(&self, now: u64) -> Option<Arc<Secret>> {
        let (workshop, factory) = self.source.as_ref()?;
        let mut held = self.held.lock().await;
        if let Some((t, expires)) = &*held
            && now.saturating_add(RENEW_BEFORE) < *expires
        {
            return Some(Arc::clone(t));
        }
        *held = None;
        let session = self
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|s| s.expose().to_owned())?;
        let (t, expires) = match workshop.token(factory, &session).await {
            Ok(got) => got,
            Err(e) => {
                if e == workshop::SESSION_GONE {
                    let mut s = self.session.lock().unwrap_or_else(|e| e.into_inner());
                    if s.as_ref().is_some_and(|s| s.expose() == session) {
                        *s = None;
                    }
                }
                return None;
            }
        };
        if now.saturating_add(RENEW_BEFORE) >= expires {
            return None;
        }
        let t = Arc::new(t);
        *held = Some((Arc::clone(&t), expires));
        Some(t)
    }
}
