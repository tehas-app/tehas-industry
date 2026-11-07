//! industry-wizard: the ticket wizard (spec `2026-11-06-ticket-wizard.md`).
//! A signed-in person shapes a feature or a bug with a chat that knows the
//! project, and files it only when they press "File it on GitHub".
//!
//! The model matches an idea against a project's code, docs, memory and
//! issues with the reading tools, and every one of them only reads. Its one
//! other tool writes the draft to the wizard's own store. The checkout is
//! the one place that runs `git`, and it never puts a token in an argument
//! or in the repository's configuration. Filing goes to the workshop, which
//! writes it with the person's own token: the wizard never holds one.

use std::sync::{Arc, RwLock};

pub mod app;
pub mod checkout;
pub mod config;
pub mod decide;
pub mod issues;
pub mod memory;
pub mod read;
pub mod store;
pub mod tools;
pub mod turn;
pub mod web;
pub mod workshop;

/// The variables that hold the wizard's secrets, which no child process it
/// runs (git, vipune) is given.
pub const SECRET_ENV: [&str; 2] = [settings::WIZARD_KEY, config::APP_KEY];

/// `cmd` without the wizard's secrets in its environment.
pub fn scrubbed(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    for name in SECRET_ENV {
        cmd.env_remove(name);
    }
    cmd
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

/// A token. No `Debug` and no `Display`, so it does not reach a log by
/// accident.
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Secret {
        Secret(text.into())
    }

    pub fn text(&self) -> &str {
        &self.0
    }
}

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

/// The App's installation token as it is now, which a background task
/// renews. Empty until the first one is minted.
#[derive(Default)]
pub struct Token(RwLock<Option<Arc<Secret>>>);

impl Token {
    pub fn get(&self) -> Option<Arc<Secret>> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set(&self, token: Secret) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(token));
    }
}
