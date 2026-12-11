//! The App's setup on GitHub (I4 slice 22b), what `industry github setup`
//! and `industry github check` ask: the trade of a manifest's code for the
//! App, the App's installations and its own account, the installation on a
//! repository's owner, and whether an owner is an organisation. It is
//! adapter setup, not a port: tehas's ports have no App to make, and a
//! host command asks it once, before any site acts as the App. It was
//! industry-host's `github_setup.rs`, by raw requests through provision.
//!
//! Each call is one request, for a program that is not async, at the API
//! root `api`; the sign-in's code exchange alone is async, at GitHub's web
//! root, for the gateway's `/v1/signin/exchange` (#1773), which bounds it
//! by the factory's deadline. The App's JSON Web Token goes in a request's
//! header alone, the manifest's code in its path alone, and the sign-in's
//! client secret and code in its body alone, never on a command line
//! (AGENTS.md rule 5). An answer that holds the App's key or a token is
//! never said in a reason.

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

/// What GitHub's web flow answers a code's exchange: the person's user
/// token and its time, or an error named in the answer.
#[derive(serde::Deserialize)]
struct Exchanged {
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    error: Option<String>,
}

/// GitHub's error word for a code it does not take: "If the verification
/// code you pass is incorrect, expired, or doesn't match what you received
/// in the first request for authorization you will receive this error"
/// (docs.github.com, "Troubleshooting OAuth app access token request
/// errors", "Bad verification code"). A code used once already is that
/// code, no longer valid. GitHub's docs give the web flow no other word for
/// the code itself.
const CODE_REFUSED: &str = "bad_verification_code";

/// The sign-in's code exchange made for a factory by the gateway, its
/// `POST /v1/signin/exchange` (#1773): "takes the person's authorisation
/// code and the redirect URI, makes the code exchange with the client
/// secret the upstream holds, and answers the person's short-lived token
/// and its expiry" (tehas-factory's operator spec, revision 14, part
/// 10.4). `code` and `redirect_uri` go to GitHub as given, with the
/// client's id and secret, in the body of one `POST` to the web flow's
/// exchange at `web`, GitHub's web root, and nowhere else; no redirect is
/// followed.
///
/// It gives the outcome with GitHub's request id, `X-GitHub-Request-Id`,
/// of the answer when GitHub answered with one, whatever the outcome, so
/// the caller can record it. The outcome is the person's token and when
/// it expires, in seconds since the epoch; or None when GitHub refused the
/// code itself: a `2xx` whose error word is `bad_verification_code` alone,
/// a code wrong, past its time or used. Every other answer is an error:
/// a status not of success, read before any error word in the body; an
/// error word of the client's or the request's (`incorrect_client_credentials`,
/// the gateway's own client refused, `redirect_uri_mismatch`,
/// `unverified_user_email`) or any other; an answer that does not read;
/// and a token with no time, which is no short-lived token. No error
/// holds the secret, the code, the redirect URI or a token.
pub async fn sign_in_exchange(
    web: &str,
    agent: &'static str,
    (client_id, client_secret): (&str, &str),
    code: &str,
    redirect_uri: &str,
) -> (Result<Option<(String, u64)>, String>, Option<String>) {
    let what = "the sign-in's code exchange";
    let body = serde_json::json!({
        "client_id": client_id,
        "client_secret": client_secret,
        "code": code,
        "redirect_uri": redirect_uri,
    })
    .to_string();
    let url = format!("{}/login/oauth/access_token", web.trim_end_matches('/'));
    let http = crate::Http::new(agent);
    let req = http
        .request(Method::POST, &url, "application/json")
        .header(hyper::header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body)));
    let Ok(req) = req else {
        return (Err(format!("{what}: the request could not be made")), None);
    };
    let answer = match http.exchange(req).await {
        Ok(answer) => answer,
        Err(f) => return (Err(failed(what, f)), None),
    };
    let id = answer
        .headers
        .get("x-github-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_graphic()))
        .map(str::to_owned);
    (exchanged(what, answer.status, &answer.body), id)
}

/// The outcome of the exchange's answer, `status` and `body`: the status
/// first, then GitHub's error word, then the token and its time.
fn exchanged(what: &str, status: u16, body: &[u8]) -> Result<Option<(String, u64)>, String> {
    if !(200..300).contains(&status) {
        return Err(format!("{what}: GitHub answered {status}"));
    }
    let read: Option<Exchanged> = serde_json::from_slice(body).ok();
    match read {
        Some(Exchanged {
            error: Some(word), ..
        }) if word == CODE_REFUSED => Ok(None),
        Some(Exchanged { error: Some(_), .. }) => Err(format!(
            "{what}: GitHub refused the exchange by an error word other than the code's"
        )),
        Some(Exchanged {
            access_token: Some(token),
            expires_in,
            error: None,
        }) if !token.is_empty() && token.bytes().all(|b| b.is_ascii_graphic()) => {
            let Some(left) = expires_in
                .and_then(|s| u64::try_from(s).ok())
                .filter(|s| *s > 0)
            else {
                return Err(format!("{what}: GitHub's token has no expiry"));
            };
            let now = u64::try_from(net::now()).unwrap_or(0);
            Ok(Some((token, now.saturating_add(left))))
        }
        _ => Err(format!("{what}: GitHub's answer has no token")),
    }
}
