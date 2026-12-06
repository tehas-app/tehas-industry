//! A person's user access tokens of the App, by GitHub's device flow
//! (#1846, spec tehas-docs `outputs/2026-11-26-sandbox-spec.md`, "Acting
//! as the person"): a sandbox acts on GitHub as the person, with a token
//! that can do only what both the person and the App may.
//!
//! The person approves the App once, by the device flow: [`PersonTokens::start`]
//! gives the code they type and where, and [`PersonTokens::poll`] asks
//! until they have answered. The access token lasts about eight hours, its
//! refresh token about six months. The refresh token is kept, sealed, per
//! login ([`Kept`]), and is the one thing written; [`PersonTokens::fresh`]
//! trades it for a new access token, and GitHub rotates it each time. A
//! refresh token GitHub no longer takes, revoked or past its time, is
//! forgotten, and the person is asked again ([`Fresh::AskAgain`]).
//!
//! The token proves the login: a grant whose token is not of the login
//! asked for, a person's own account in any case of its letters, is no
//! grant, and nothing of it is kept. Never a token of the person's own
//! tools: agent code in a sandbox can read what it is given.
//!
//! Tokens are held as `Secret`s from GitHub's answer on: never on an
//! argument list or in an environment, never in a log line or a recording.
//! Nothing calls this yet: the front door (#1847) asks it, and hands an
//! access token to a sandbox before [`due`] says the one it holds runs out.

mod kept;

pub use kept::Kept;

use std::path::Path;
use std::sync::{Arc, Mutex};

use tehas_ports::{AccountKind, Actor, At, Got, Login, Outcome, Secret, Token, WebLink};

use super::bridge::blocking;
use super::callers;
use super::identity::device::Answered;
use super::identity::login;
use super::keyring::Keyring;
use super::site::{GitHub, Options};
use tehas_ports::PersonKey;

/// An access token is renewed once it has this many seconds or fewer
/// left: ten minutes, as the factory keeps its own tokens fresh, room for
/// a refresh GitHub answers late and for a push under way when it is
/// handed over.
pub const RENEW_LEFT: u32 = 600;

/// Whether `access` is to be renewed at `now`: it has [`RENEW_LEFT`]
/// seconds or fewer left.
pub fn due(access: &Token, now: At) -> bool {
    access.until.secs() <= now.secs().saturating_add(i64::from(RENEW_LEFT))
}

/// The App's side of the device flow and of a user token's refresh.
#[derive(Clone)]
pub struct DeviceClient {
    /// Where the device flow starts and codes and tokens are traded, with
    /// no trailing `/`: `https://github.com`, or a test's stand-in.
    pub exchange: String,
    /// The App's client id: the device flow sends it alone.
    pub id: String,
    /// The App's client secret: sent in a refresh alone.
    pub secret: Secret,
}

// The secret is left out (rule 5).
impl std::fmt::Debug for DeviceClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceClient")
            .field("exchange", &self.exchange)
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// A started device flow.
#[derive(Debug, Clone)]
pub struct DeviceCode {
    /// The code the person types: letters, digits and hyphens.
    pub user_code: String,
    /// Where they type it.
    pub link: WebLink,
    /// When the flow stops taking an answer.
    pub until: At,
    /// The least seconds between two polls. GitHub's `slow_down` adds to
    /// it for the rest of the flow, and [`PersonTokens::poll`] keeps the
    /// longer wait here.
    pub every: u32,
    /// The flow's own code, which polls send: a secret.
    pub(crate) device: Secret,
}

/// What a poll came to.
#[derive(Debug)]
pub enum Polled {
    /// The person has not answered yet: poll again after `every` seconds.
    Waiting { every: u32 },
    /// The person said yes: their access token. Its refresh token is
    /// kept.
    Granted(Token),
    /// The person said no.
    Denied,
    /// The flow is past its time: start another.
    Expired,
    /// The token is of another account than the login: nothing is kept.
    NotThem,
}

/// What a fresh access token came to.
#[derive(Debug)]
pub enum Fresh {
    /// A new access token. The refresh token kept is the new one.
    Token(Token),
    /// No refresh token is kept, or GitHub no longer takes it: the person
    /// approves the App again, by the device flow.
    AskAgain,
}

/// Why no answer came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenFault {
    /// GitHub's outcome: not reached, a refusal of the App's client, an
    /// answer that does not read. `Refused(Unsupported)` is an App with
    /// the device flow off, or whose user tokens never expire.
    GitHub(Outcome),
    /// The login is no GitHub login, or the kept token cannot be read or
    /// written: said in words that hold no secret.
    Kept(String),
}

/// A person's user access tokens of the App: the device flow, the refresh,
/// and the refresh tokens kept sealed per login.
pub struct PersonTokens {
    site: Arc<GitHub>,
    client: DeviceClient,
    kept: Kept,
    /// One refresh at a time: GitHub rotates a refresh token, so two at
    /// once would spend it twice and the second would ask the person
    /// again.
    one: Arc<Mutex<()>>,
}

// The client's secret and the key are left out (rule 5).
impl std::fmt::Debug for PersonTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PersonTokens")
            .field("client", &self.client)
            .field("kept", &self.kept)
            .finish_non_exhaustive()
    }
}

/// The person's tokens of the App of `client`, kept sealed with `key` (32
/// bytes as hex) in `dir`, which is made the owner's alone. `repo` is the
/// project its requests are counted under; `api` is GitHub's API root, or
/// a stand-in's in tests. Built on the program's runtime, which drives its
/// requests.
pub fn person_tokens(
    agent: &'static str,
    repo: &str,
    api: Option<&str>,
    client: DeviceClient,
    dir: &Path,
    key: &Secret,
) -> Result<PersonTokens, String> {
    let keyring = Arc::new(Keyring::new(|_: &PersonKey, _: Option<&str>| {}));
    let mut options = Options::new(agent, repo, keyring);
    if let Some(api) = api {
        options.api = api.to_owned();
    }
    let site = GitHub::new(options)?;
    let kept = Kept::open(dir, key)?;
    Ok(PersonTokens::over(site, client, kept))
}

fn lock(m: &Mutex<()>) -> std::sync::MutexGuard<'_, ()> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether `account` is the person `login` names, its case aside.
fn is_them(account: &tehas_ports::Account, login_of: &Login) -> bool {
    account.kind == AccountKind::Person && account.login == login(login_of.as_str()).0
}

impl PersonTokens {
    /// The tokens over a site of the caller's making.
    pub(crate) fn over(site: Arc<GitHub>, client: DeviceClient, kept: Kept) -> PersonTokens {
        PersonTokens {
            site,
            client,
            kept,
            one: Arc::new(Mutex::new(())),
        }
    }

    /// A device flow started: what the person is shown.
    pub async fn start(&self) -> Got<DeviceCode> {
        let client = self.client.clone();
        blocking(&self.site, callers::SANDBOX, move |pass| {
            pass.handle(&Actor::Anonymous)?.device_start(&client)
        })
        .await
    }

    /// One poll of `code`, for the person `login` names. A grant is
    /// checked to be of that login, and its refresh token kept. While the
    /// person has not answered, `code.every` is the wait before the next
    /// poll, longer from GitHub's first `slow_down` on.
    pub async fn poll(&self, login: &Login, code: &mut DeviceCode) -> Result<Polled, TokenFault> {
        self.kept.file_of(login).map_err(TokenFault::Kept)?;
        let (client, flow, kept, one, who) = (
            self.client.clone(),
            code.clone(),
            self.kept.clone(),
            Arc::clone(&self.one),
            login.clone(),
        );
        let got = blocking(&self.site, callers::SANDBOX, move |pass| {
            let _one = lock(&one);
            let answered = pass
                .handle(&Actor::Anonymous)?
                .device_poll(&client, &flow)?;
            Ok(match answered {
                Answered::Pair {
                    account,
                    access,
                    refresh,
                } if is_them(&account, &who) => {
                    kept.keep(&who, &refresh).map(|()| Polled::Granted(access))
                }
                Answered::Pair { .. } => Ok(Polled::NotThem),
                Answered::Waiting(every) => Ok(Polled::Waiting { every }),
                Answered::Denied => Ok(Polled::Denied),
                Answered::Expired | Answered::Gone => Ok(Polled::Expired),
            })
        })
        .await;
        let polled = got.map_err(TokenFault::GitHub)?.map_err(TokenFault::Kept)?;
        if let Polled::Waiting { every } = polled {
            code.every = every;
        }
        Ok(polled)
    }

    /// A new access token for the person `login` names, from the refresh
    /// token kept for them, which GitHub replaces with a new one. With none
    /// kept, one past its time, one GitHub no longer takes, or one that
    /// turns out to be another account's, the person is asked again, and
    /// nothing of theirs is kept.
    pub async fn fresh(&self, login: &Login) -> Result<Fresh, TokenFault> {
        self.kept.file_of(login).map_err(TokenFault::Kept)?;
        let (client, kept, one, who) = (
            self.client.clone(),
            self.kept.clone(),
            Arc::clone(&self.one),
            login.clone(),
        );
        let got = blocking(&self.site, callers::SANDBOX, move |pass| {
            let _one = lock(&one);
            let refresh = match kept.take(&who) {
                Ok(Some(refresh)) => refresh,
                Ok(None) => return Ok(Ok(Fresh::AskAgain)),
                Err(e) => return Ok(Err(e)),
            };
            if refresh.until.secs() <= net::now() {
                return Ok(kept.forget(&who).map(|()| Fresh::AskAgain));
            }
            let answered = pass
                .handle(&Actor::Anonymous)?
                .device_refresh(&client, &refresh.secret)?;
            Ok(match answered {
                Answered::Pair {
                    account,
                    access,
                    refresh,
                } if is_them(&account, &who) => {
                    kept.keep(&who, &refresh).map(|()| Fresh::Token(access))
                }
                _ => kept.forget(&who).map(|()| Fresh::AskAgain),
            })
        })
        .await;
        got.map_err(TokenFault::GitHub)?.map_err(TokenFault::Kept)
    }

    /// The person's refresh token forgotten: their next connection asks
    /// again.
    pub fn forget(&self, login: &Login) -> Result<(), String> {
        let _one = lock(&self.one);
        self.kept.forget(login)
    }
}
