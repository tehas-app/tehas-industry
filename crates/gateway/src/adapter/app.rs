//! The GitHub calls the listener makes of its own, in its one named
//! place: the App's installation of the certificate's repository, the token
//! of that installation, the API's root and the web flow's code exchange.
//! The listener has held these names itself since the GitHub client crate
//! left the tree: the mint paths, the exchange's path and the API root are
//! written in the clear here alone, the companion check of the count table
//! counts this file, so any other GitHub path, here or anywhere, is still
//! counted. The App's JSON web token is signed by the holder; what reaches
//! GitHub over the pinned route is the forward's. Nothing here holds a
//! credential: a request carries whatever its caller put on it.

use std::collections::BTreeMap;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::Method;
use hyper::header::HeaderMap;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;

use super::holder::key_pair;

/// GitHub's API root, asked for when a certificate names none.
pub(crate) const API: &str = "https://api.github.com";
/// The web flow's exchange, under GitHub's web root: the one place its
/// path is written.
pub(crate) const WEB_TOKEN_PATH: &str = "/login/oauth/access_token";
/// The one answer of an exchange GitHub may still take as a whole: 20
/// seconds, as every API answer of the old client was bounded.
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(20);
/// An exchange's answer, bounded in bytes as every answer of the listener
/// is: no web host streams past this into the process.
const ANSWER_MAX: usize = 16 << 20;
/// GitHub's error word for a code it does not take: wrong, past its time
/// or used already. The only refusal that is the code's own; every other
/// error word is the client's or the request's, and says the ask was
/// malformed, not that a person stood at the other end.
const CODE_REFUSED: &str = "bad_verification_code";
/// What a refused key is called. Not the secret's name: the settings own
/// that, and an app's key is under one of two names (industry's app or a
/// factory's own).
const WHAT: &str = "the app's private key";

/// The App the listener signs as: its id and its private key, which the
/// settings keep under the name they own. Its installations are looked up
/// per repository, never kept.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct App {
    pub(crate) id: u64,
    pub(crate) pem: String,
}

// The key is left out, so no log line of one holds it.
impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl App {
    /// The app of id `id` whose key is the base64 of its `.pem` file.
    pub(crate) fn from(id: u64, key_b64: &str) -> Result<App, String> {
        if id == 0 {
            return Err("the app's id is not an id".to_owned());
        }
        Ok(App {
            id,
            pem: pem_of_base64(key_b64)?,
        })
    }
}

/// The PEM file whose base64 is `b64`, checked to be an RSA key.
fn pem_of_base64(b64: &str) -> Result<String, String> {
    let pem = STANDARD
        .decode(b64.trim())
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or_else(|| {
            format!("{WHAT}: not the base64 of the app's .pem file (base64 -w0 key.pem)")
        })?;
    key_pair(&pem).map_err(|e| format!("{WHAT}: {e}"))?;
    Ok(pem)
}

/// `repo` as its owner and name, each only letters, digits and `-_.`, so
/// either can go into a URL path as it is.
pub(crate) fn split_repo(repo: &str) -> Result<(&str, &str), String> {
    match repo.split_once('/') {
        Some((owner, name)) if repo_part(owner) && repo_part(name) => Ok((owner, name)),
        _ => Err("a repository is owner/name".to_owned()),
    }
}

/// Whether `s` is one half of `owner/name`: letters, digits and `-_.`, not
/// empty and not a dot or dot-dot.
fn repo_part(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// What a minted token may reach: the repositories of the installation it
/// is minted under (the one repository, named without its owner) and the
/// permissions, as GitHub's mint body takes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Scope {
    pub(crate) repositories: Vec<String>,
    pub(crate) permissions: BTreeMap<String, String>,
}

impl Scope {
    /// The body of the request for a token of this scope, as bytes of
    /// JSON: the one form it is ever sent in.
    pub(crate) fn json(&self) -> String {
        let mut v = serde_json::json!({"permissions": self.permissions});
        if !self.repositories.is_empty() {
            v["repositories"] = serde_json::json!(self.repositories);
        }
        v.to_string()
    }
}

/// The path that answers with the installation of the app on `repo`
/// (`owner/name`).
pub(crate) fn installation_path(repo: &str) -> Result<String, String> {
    repository_path(repo).map(|path| path + "/installation")
}

/// The path that answers with what `repo` (`owner/name`) is.
pub(crate) fn repository_path(repo: &str) -> Result<String, String> {
    split_repo(repo).map(|(o, n)| format!("/repos/{o}/{n}"))
}

/// The path that answers with the App's own record: its slug and its
/// name. It stands written in the clear, this file being the one place
/// the path lives, so the companion check of the count table sees it.
pub(crate) fn app_path() -> String {
    "/app".to_owned()
}

/// The path that answers with the bot account of the App whose slug is
/// `slug`. It is asked without any credential, as the plugin asks it:
/// the login is the slug with `[bot]`, and the answer is a user whose
/// type is `Bot` and whose id is the bot's own, which never changes.
pub(crate) fn bot_path(slug: &str) -> String {
    format!("/users/{slug}[bot]")
}

/// The installation's id in GitHub's answer. An id of zero is none: the
/// listener refuses to mint on a nameless installation.
pub(crate) fn installation_answer(body: &[u8]) -> Result<u64, String> {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["id"].as_u64())
        .filter(|n| *n > 0)
        .ok_or_else(|| "the code host's answer has no installation".to_owned())
}

/// The path, under the API root, an app's JSON web token is posted to for
/// a token of `installation`.
pub(crate) fn access_tokens_path(installation: u64) -> String {
    format!("/app/installations/{installation}/access_tokens")
}

/// Seconds since the epoch of a GitHub time, `YYYY-MM-DDTHH:MM:SSZ`.
pub(crate) fn epoch_of(t: &str) -> Option<u64> {
    let b = t.as_bytes();
    if b.len() != 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[19] != b'Z' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hh, mm, ss) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // Days from the civil date, by Howard Hinnant's algorithm.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hh * 3600 + mm * 60 + ss).ok()
}

/// A token of an installation, as GitHub's answer gave it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct InstallationToken {
    pub(crate) value: String,
    /// GitHub's `expires_at`, as it wrote it, when it wrote one.
    pub(crate) expires_at: Option<String>,
}

// The token is left out, so a log line of one does not hold it.
impl std::fmt::Debug for InstallationToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InstallationToken")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

impl InstallationToken {
    /// When the token expires, in seconds since the epoch.
    pub(crate) fn expires(&self) -> Result<u64, String> {
        self.expires_at
            .as_deref()
            .and_then(epoch_of)
            .ok_or_else(|| "the code host's answer does not say when the token expires".to_owned())
    }
}

/// The token in GitHub's answer to a post to [`access_tokens_path`]. A
/// token that is empty or holds anything but visible ASCII is none: it
/// goes into a header. No error holds the answer, so none can carry a
/// token.
pub(crate) fn installation_token(answer: &[u8]) -> Result<InstallationToken, String> {
    let v: serde_json::Value = serde_json::from_slice(answer)
        .map_err(|_| "the code host's answer with the token could not be read".to_owned())?;
    let value = v["token"]
        .as_str()
        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()))
        .ok_or("the code host's answer has no token")?
        .to_owned();
    Ok(InstallationToken {
        value,
        expires_at: v["expires_at"].as_str().map(str::to_owned),
    })
}

/// What GitHub's web flow answers a code's exchange: the person's token
/// and its time, or an error named in the answer.
#[derive(serde::Deserialize)]
struct Exchanged {
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    error: Option<String>,
}

/// The sign-in's code exchange: `code` and `redirect_uri` go to GitHub as
/// given, with the client's id and secret, in the body of one `POST` to
/// the web flow's exchange at `web`, GitHub's web root, and nowhere else;
/// no redirect is followed, and the answer is read whole.
///
/// It gives the outcome with GitHub's request id, `X-GitHub-Request-Id`,
/// of the answer when GitHub answered with one, whatever the outcome, so
/// the caller can record it. The outcome is the person's token and when it
/// expires, in seconds since the epoch; or None when GitHub refused the
/// code itself: a `2xx` whose error word is the code's alone. Every other
/// answer is an error: a status not of success, read before any error word
/// in the body; an error word of the client's or the request's; an answer
/// that does not read; and a token with no time, which is no short-lived
/// token. No error names the web root, and none holds the secret, the
/// code, the redirect URI or a token.
pub(crate) async fn sign_in_exchange(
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
    let url = format!("{}{WEB_TOKEN_PATH}", web.trim_end_matches('/'));
    let Ok(req) = hyper::Request::builder()
        .method(Method::POST)
        .uri(&url)
        .header(hyper::header::USER_AGENT, agent)
        .header(hyper::header::ACCEPT, "application/json")
        .header(hyper::header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body)))
    else {
        return (Err(format!("{what}: the request could not be made")), None);
    };
    let client = Client::builder(TokioExecutor::new()).build(net::https());
    let answered = match tokio::time::timeout(EXCHANGE_TIMEOUT, client.request(req)).await {
        Err(_) => return (Err(format!("{what}: the answer came too late")), None),
        Ok(Err(_)) => return (Err(format!("{what}: the code host was not reached")), None),
        Ok(Ok(resp)) => {
            let (parts, body) = resp.into_parts();
            let Ok(body) = Limited::new(body, ANSWER_MAX).collect().await else {
                return (Err(format!("{what}: the answer broke off")), None);
            };
            (parts.status.as_u16(), parts.headers, body.to_bytes())
        }
    };
    let id = request_id(&answered.1);
    (exchanged(what, answered.0, &answered.2), id)
}

/// GitHub's request id of an answer, when it gave one worth recording.
fn request_id(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-github-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_graphic()))
        .map(str::to_owned)
}

/// The outcome of the exchange's answer, `status` and `body`: the status
/// first, then GitHub's error word, then the token and its time.
fn exchanged(what: &str, status: u16, body: &[u8]) -> Result<Option<(String, u64)>, String> {
    if !(200..300).contains(&status) {
        return Err(format!("{what}: the code host answered {status}"));
    }
    let read: Option<Exchanged> = serde_json::from_slice(body).ok();
    match read {
        Some(Exchanged {
            error: Some(word), ..
        }) if word == CODE_REFUSED => Ok(None),
        Some(Exchanged { error: Some(_), .. }) => Err(format!(
            "{what}: the code host refused the exchange by an error word other than the code's"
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
                return Err(format!("{what}: the code host's token has no expiry"));
            };
            let now = u64::try_from(net::now()).unwrap_or(0);
            Ok(Some((token, now.saturating_add(left))))
        }
        _ => Err(format!("{what}: the code host's answer has no token")),
    }
}
