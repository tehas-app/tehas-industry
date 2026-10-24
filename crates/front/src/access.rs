//! Who gets in: a signed-in visitor whose GitHub account can read the
//! project's repository, checked with the bot's token and kept ten minutes.
//! When GitHub cannot be reached and no fresh answer is kept, the visitor
//! is refused.
//!
//! The check is the repository's collaborator permission for the
//! visitor's login. A permission of read or more lets them in. Without one,
//! a public repository still lets any signed-in account in. Anything else,
//! an answer the proxy does not understand included, is a refusal.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;

/// How long an answer is kept, in seconds.
pub const FRESH: i64 = 600;
/// The most answers kept; past it the stale ones go.
const KEPT_MAX: usize = 10_000;

/// What the collaborator permission says about a login.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// Read or more.
    Read,
    /// None, or no such collaborator.
    None,
}

/// GitHub could not be asked, or did not answer in a way that can be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreachable;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allowed,
    Denied,
    /// GitHub could not tell: refused, and not kept.
    Unknown,
}

/// The decision from what GitHub said. `private` is asked only when the
/// permission is none.
pub fn verdict(
    permission: Result<Permission, Unreachable>,
    private: Option<Result<bool, Unreachable>>,
) -> Verdict {
    match (permission, private) {
        (Err(_), _) => Verdict::Unknown,
        (Ok(Permission::Read), _) => Verdict::Allowed,
        (Ok(Permission::None), Some(Ok(false))) => Verdict::Allowed,
        (Ok(Permission::None), Some(Ok(true))) => Verdict::Denied,
        (Ok(Permission::None), _) => Verdict::Unknown,
    }
}

/// `GET /repos/{repo}/collaborators/{login}/permission`, read.
pub fn permission_from(status: u16, body: &[u8]) -> Result<Permission, Unreachable> {
    match status {
        200 => {
            let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| Unreachable)?;
            match v.get("permission").and_then(|p| p.as_str()) {
                Some("admin" | "maintain" | "write" | "triage" | "read") => Ok(Permission::Read),
                Some("none") => Ok(Permission::None),
                _ => Err(Unreachable),
            }
        }
        // Not a collaborator, or no such account.
        404 => Ok(Permission::None),
        _ => Err(Unreachable),
    }
}

/// `GET /repos/{repo}`, read: whether the repository is private.
pub fn private_from(status: u16, body: &[u8]) -> Result<bool, Unreachable> {
    match status {
        200 => {
            let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| Unreachable)?;
            v.get("private")
                .and_then(|p| p.as_bool())
                .ok_or(Unreachable)
        }
        // The bot cannot see it: nobody is let in through it being public.
        404 => Ok(true),
        _ => Err(Unreachable),
    }
}

/// `POST /app/installations/{id}/access_tokens`, read: the new token.
pub fn installation_token_from(status: u16, body: &[u8]) -> Result<String, Unreachable> {
    if status != 201 {
        return Err(Unreachable);
    }
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| Unreachable)?;
    v.get("token")
        .and_then(|t| t.as_str())
        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()))
        .map(str::to_owned)
        .ok_or(Unreachable)
}

/// How long an installation token made at some moment is used: 50 minutes
/// of the hour GitHub gives it, so none runs out in the middle of a check.
pub const TOKEN_USE: u64 = 50 * 60;

/// Whether a token made at `made` may still be used at `now`.
pub fn fresh(made: u64, now: u64) -> bool {
    now >= made && now - made < TOKEN_USE
}

/// What the proxy asks GitHub.
pub trait GitHub: Send + Sync {
    /// The collaborator permission of `login` on `repo`, with the bot's token.
    fn permission(
        &self,
        repo: &str,
        login: &str,
    ) -> impl Future<Output = Result<Permission, Unreachable>> + Send;

    /// Whether `repo` is private, with the bot's token.
    fn private(&self, repo: &str) -> impl Future<Output = Result<bool, Unreachable>> + Send;

    /// The login of the visitor who came back from GitHub with `code`. The
    /// visitor's own token is used for this and then dropped.
    fn sign_in(&self, code: &str) -> impl Future<Output = Result<String, String>> + Send;
}

/// The answers kept, by repository and login.
#[derive(Default)]
pub struct Cache {
    answers: HashMap<(String, String), (bool, i64)>,
}

impl Cache {
    fn key(repo: &str, login: &str) -> (String, String) {
        (repo.to_ascii_lowercase(), login.to_ascii_lowercase())
    }

    /// A fresh answer: whether `login` may read `repo`.
    pub fn get(&self, repo: &str, login: &str, now: i64) -> Option<bool> {
        self.answers
            .get(&Self::key(repo, login))
            .filter(|(_, at)| now - at < FRESH && now >= *at)
            .map(|(allowed, _)| *allowed)
    }

    pub fn put(&mut self, repo: &str, login: &str, allowed: bool, now: i64) {
        if self.answers.len() >= KEPT_MAX {
            self.answers.retain(|_, (_, at)| now - *at < FRESH);
        }
        if self.answers.len() < KEPT_MAX {
            self.answers.insert(Self::key(repo, login), (allowed, now));
        }
    }
}

/// Whether `login` may in to a project whose repository is `repo`, at `now`.
pub async fn check<G: GitHub>(
    github: &G,
    cache: &Mutex<Cache>,
    repo: &str,
    login: &str,
    now: i64,
) -> Verdict {
    let kept = cache.lock().expect("cache lock").get(repo, login, now);
    match kept {
        Some(true) => return Verdict::Allowed,
        Some(false) => return Verdict::Denied,
        None => {}
    }
    let permission = github.permission(repo, login).await;
    let private = match permission {
        Ok(Permission::None) => Some(github.private(repo).await),
        _ => None,
    };
    let v = verdict(permission, private);
    match v {
        Verdict::Allowed => cache
            .lock()
            .expect("cache lock")
            .put(repo, login, true, now),
        Verdict::Denied => cache
            .lock()
            .expect("cache lock")
            .put(repo, login, false, now),
        Verdict::Unknown => {}
    }
    v
}
