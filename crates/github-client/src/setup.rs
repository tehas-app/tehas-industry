//! The App's setup on GitHub (I4 slice 22b), what `industry github setup`
//! and `industry github check` ask: the trade of a manifest's code for the
//! App, the App's installations and its own account, the installation on a
//! repository's owner, and whether an owner is an organisation. It is
//! adapter setup, not a port: tehas's ports have no App to make, and a
//! host command asks it once, before any site acts as the App. It was
//! industry-host's `github_setup.rs`, by raw requests through provision.
//!
//! Each call is one request, for a program that is not async, at the API
//! root `api`. The App's JSON Web Token goes in a request's header alone,
//! and the manifest's code in its path alone, never on a command line
//! (AGENTS.md rule 5). An answer that holds the App's key is never said in
//! a reason.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;

use crate::{Answer, App, Bytes, Failure, Full, Method, app, exchange_blocking};

/// The App GitHub made from a manifest. The key and the client secret are
/// left out of its `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Converted {
    pub id: u64,
    pub slug: String,
    pub owner: String,
    pub pem: String,
    pub client_id: String,
    pub client_secret: String,
}

impl fmt::Debug for Converted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Converted")
            .field("id", &self.id)
            .field("slug", &self.slug)
            .field("owner", &self.owner)
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

/// The App's own account and what it may do, from `GET /app`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppInfo {
    /// Its slug: its login is `<slug>[bot]`.
    pub slug: String,
    /// Each permission it holds, and its level (`read`, `write`, ...).
    pub permissions: BTreeMap<String, String>,
}

/// The App's installation on a repository's owner, as GitHub answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installation {
    /// Installed: the installation's ID.
    On(u64),
    /// GitHub's 404: the App is not installed on the owner.
    Missing,
}

/// What kind of account an owner is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerKind {
    Organisation,
    Person,
}

/// A reason for a request that got no whole answer.
fn failed(what: &str, f: Failure) -> String {
    match f {
        Failure::Unreached => format!("{what}: GitHub could not be reached"),
        Failure::BrokeOff => format!("{what}: GitHub's answer could not be read"),
        Failure::Late => format!("{what}: GitHub did not answer in time"),
    }
}

/// One request at `path` under `api`, as the App when `app` is given (its
/// JSON Web Token as a bearer), else with no credential.
fn ask(
    api: &str,
    agent: &'static str,
    method: Method,
    path: &str,
    app: Option<&App>,
    what: &str,
) -> Result<Answer, String> {
    let url = format!("{}{path}", api.trim_end_matches('/'));
    let mut req = crate::Http::new(agent).request(method, &url, "application/vnd.github+json");
    if let Some(app) = app {
        let jwt = app::jwt(app.id, &app.pem, u64::try_from(net::now()).unwrap_or(0))?;
        let mut auth = crate::HeaderValue::from_str(&format!("Bearer {jwt}"))
            .map_err(|_| format!("{what}: the App's token could not be sent"))?;
        auth.set_sensitive(true);
        req = req.header(crate::AUTHORIZATION, auth);
    }
    let req = req
        .body(Full::new(Bytes::new()))
        .map_err(|_| format!("{what}: the request could not be made"))?;
    exchange_blocking(agent, req).map_err(|f| failed(what, f))
}

/// The body of an answer that must be `ok`.
fn body_of(answer: Answer, ok: u16, what: &str) -> Result<Bytes, String> {
    if answer.status == ok {
        Ok(answer.body)
    } else {
        Err(format!("GitHub answered {} to {what}", answer.status))
    }
}

/// Trade the manifest's `code` for the App:
/// `POST /app-manifests/{code}/conversions`, which takes no credential.
/// Only GitHub's own refusal names its status; the answer holds the key,
/// so what goes wrong is said without it. A key that does not read as one
/// is no App.
pub fn convert(api: &str, agent: &'static str, code: &str) -> Result<Converted, String> {
    let what = "the app from the code";
    let a_code = (1..=100).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !a_code {
        return Err("that is not a code GitHub gives".to_owned());
    }
    let path = format!("/app-manifests/{code}/conversions");
    let answer = ask(api, agent, Method::POST, &path, None, what)?;
    if answer.status != 201 {
        return Err(format!(
            "{what}: GitHub answered {}. A code works once and lasts an hour: run sudo industry github setup again",
            answer.status
        ));
    }
    let v: Value = serde_json::from_slice(&answer.body)
        .map_err(|_| format!("{what}: GitHub's answer could not be read"))?;
    let text = |k: &str| {
        v[k].as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("{what}: GitHub's answer has no {k}"))
    };
    let c = Converted {
        id: v["id"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("{what}: GitHub's answer has no id"))?,
        slug: text("slug")?,
        owner: v["owner"]["login"].as_str().unwrap_or_default().to_owned(),
        pem: text("pem")?,
        client_id: text("client_id")?,
        client_secret: text("client_secret")?,
    };
    app::key_pair(&c.pem).map_err(|e| format!("{what}: {e}"))?;
    Ok(c)
}

/// The App's installations, each id with the account it is on:
/// `GET /app/installations` as the App.
pub fn installations(
    api: &str,
    agent: &'static str,
    app: &App,
) -> Result<Vec<(u64, String)>, String> {
    let what = "the app's installations";
    let answer = ask(
        api,
        agent,
        Method::GET,
        "/app/installations",
        Some(app),
        what,
    )?;
    let body = body_of(answer, 200, what)?;
    let v: Value = serde_json::from_slice(&body)
        .map_err(|_| format!("{what}: GitHub's answer could not be read"))?;
    let list = v
        .as_array()
        .ok_or_else(|| format!("{what}: GitHub's answer is not a list"))?;
    Ok(list
        .iter()
        .filter_map(|i| {
            let id = i["id"].as_u64().filter(|n| *n > 0)?;
            let account = i["account"]["login"].as_str().unwrap_or_default();
            Some((id, account.to_owned()))
        })
        .collect())
}

/// The App's slug and the permissions it holds: `GET /app` as the App.
pub fn app_info(api: &str, agent: &'static str, app: &App) -> Result<AppInfo, String> {
    let what = "the app";
    let answer = ask(api, agent, Method::GET, "/app", Some(app), what)?;
    let body = body_of(answer, 200, what)?;
    let login = app::login_answer(&body).map_err(|e| format!("{what}: {e}"))?;
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    Ok(AppInfo {
        slug: login.trim_end_matches("[bot]").to_owned(),
        permissions: v["permissions"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, level)| (k.clone(), level.as_str().unwrap_or_default().to_owned()))
            .collect(),
    })
}

/// The login the App acts under, `<slug>[bot]`: `GET /app` as the App.
pub fn login(api: &str, agent: &'static str, app: &App) -> Result<String, String> {
    let what = "who the App is";
    let answer = ask(api, agent, Method::GET, "/app", Some(app), what)?;
    let body = body_of(answer, 200, what).map_err(|e| format!("the app's login: {e}"))?;
    app::login_answer(&body).map_err(|e| format!("the app's login: {e}"))
}

/// The App's installation on `repo`'s owner (`owner/name`), asked as the
/// App: `Missing` for an owner the App is not installed on. Any other
/// status is a reason that ends with it in brackets.
pub fn installation(
    api: &str,
    agent: &'static str,
    app: &App,
    repo: &str,
) -> Result<Installation, String> {
    let path = app::installation_path(repo)?;
    let owner = repo.split_once('/').map(|(o, _)| o).unwrap_or_default();
    let what = format!("the app's installation on {owner}");
    let answer = ask(api, agent, Method::GET, &path, Some(app), &what)?;
    match answer.status {
        200 => app::installation_answer(&answer.body)
            .map(Installation::On)
            .map_err(|e| format!("{what}: {e}")),
        404 => Ok(Installation::Missing),
        status => Err(format!(
            "{what}: GitHub did not give the App's installation on {owner} ({status})"
        )),
    }
}

/// Whether `owner` is an organisation or a person, by GitHub's public
/// answer, asked with no credential. None when it could not say. `owner`
/// is a login the caller has checked.
pub fn owner_kind(api: &str, agent: &'static str, owner: &str) -> Option<OwnerKind> {
    let path = format!("/users/{}", crate::encoded(owner));
    let answer = ask(api, agent, Method::GET, &path, None, "the owner").ok()?;
    if answer.status != 200 {
        return None;
    }
    let v: Value = serde_json::from_slice(&answer.body).ok()?;
    match v["type"].as_str()? {
        "Organization" => Some(OwnerKind::Organisation),
        "User" => Some(OwnerKind::Person),
        _ => None,
    }
}
