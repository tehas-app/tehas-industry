//! The installation tokens the adapter listener mints (#1773 part c), as
//! "What an upstream must do, version 1" (tehas-factory's operator spec,
//! part 10.4) asks: for the `adapter` class, "narrowed to the certificate's
//! one repository" and "no wider than `Tehas-Permissions`", and for the
//! cycle's push credential, `POST /v1/mint/cycle`, "a token for the
//! certificate's repository, no wider than the bound, with its expiry, or
//! refuses".
//!
//! A mint is two requests of the gateway's own to GitHub's API, as industry's
//! App, whose JSON web token github-client signs: the App's installation on
//! the factory's repository ([`app::installation_path`]), then a token of
//! it ([`app::access_tokens_path`]) whose body names the one repository and
//! exactly the permissions `Tehas-Permissions` names ([`Scope::json`]). The
//! installation's own grant, in the first answer, is read before the mint:
//! a name it lacks, or a level above its own, is refused with `403` and
//! `Tehas-Upstream-Error: permissions`, and nothing is minted, never a
//! narrower token minted in its place. A token GitHub answers wider than
//! asked, beside the `metadata: read` it always adds, or for another
//! repository, is not used. The cycle's credential is bounded first by the
//! cycle's own upper bound, [`CYCLE_BOUND`], the factory's `narrowed()`.
//!
//! Every failure of a mint is the gateway's own and named: GitHub's refusal
//! or failure of either request (any status but success, or an answer that
//! does not read) is a `502` with `mint`, the deadline and the call's bound
//! are the forward's (`deadline`, `timeout`), and so is a failure to reach
//! GitHub at all. Nothing goes upstream without a token.
//!
//! An `adapter` token is kept, in memory alone, per factory, its
//! repository and its exact permission set, the order sent aside, until
//! [`KEPT_LEFT`] before its expiry, the spec's ten minutes: a token of one
//! factory or set never serves another, and none is kept past its expiry.
//! A cycle's credential is handed to the factory, so it is minted for each
//! request and never kept. No token, JSON web token or key is ever written
//! to an answer but the cycle's own, a record or a log line; none of the
//! types that hold one prints it.

use std::collections::HashMap;
use std::sync::Mutex;

use bytes::Bytes;
use chrono::{DateTime, Utc};
use github_client::app::{self, App, InstallationToken, Scope};
use http_body_util::Full;
use hyper::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue, USER_AGENT};
use hyper::{Method, Request, StatusCode};

use super::forward::{self, Failure, Supplier};
use super::gate::{Level, Permissions};

/// A kept token serves no request with fewer seconds than this left: the
/// spec's ten minutes, after which the factory's own host mints anew.
pub(crate) const KEPT_LEFT: u64 = 600;
/// The most tokens kept at once; past it the keep starts over.
const KEPT_MAX: usize = 256;
/// The upper bound of the cycle's credential: the factory's `narrowed()`
/// (10.4, "The cycle's credential keeps today's bound"), `contents` and
/// `pull_requests` written and `issues` read. Nothing else is minted on
/// `mint/cycle`.
pub(crate) const CYCLE_BOUND: [(&str, Level); 3] = [
    ("contents", Level::Write),
    ("pull_requests", Level::Write),
    ("issues", Level::Read),
];
/// The `User-Agent` of the gateway's own requests, which GitHub needs.
const AGENT: &str = "tehas-industry-gateway";

const MINT: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    "mint",
    "GitHub refused or failed the installation token's mint",
);
const PERMISSIONS: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "permissions",
    "Tehas-Permissions asks more than the App's installation grants",
);
const CYCLE: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "permissions",
    "Tehas-Permissions asks more than the cycle's bound",
);

/// The key of a kept token: the factory, its repository and the exact
/// permission set, sorted.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    factory: String,
    repo: String,
    permissions: Vec<(String, Level)>,
}

/// A kept token: the `Authorization` it goes in, marked sensitive, and
/// its expiry in seconds since the epoch. No `Debug`: nothing prints it.
struct Kept {
    credential: HeaderValue,
    until: u64,
}

/// A token minted, with the request id of GitHub's answer to the mint.
pub(crate) struct Minted {
    pub(crate) token: InstallationToken,
    pub(crate) until: u64,
    pub(crate) supplier_request_id: Option<String>,
}

/// What mints: industry's App, when the settings give its key, and the
/// host of GitHub's API; and the `adapter` tokens kept.
pub(crate) struct Minter {
    app: Option<App>,
    api: String,
    kept: Mutex<HashMap<Key, Kept>>,
}

/// Seconds since the epoch, now.
fn epoch() -> u64 {
    u64::try_from(net::now()).unwrap_or(0)
}

impl Minter {
    /// The minter of `app` at GitHub's API host `api`. With no app it mints
    /// nothing, and the routes that need a mint are not served.
    pub(crate) fn new(app: Option<App>, api: &str) -> Minter {
        Minter {
            app,
            api: api.to_owned(),
            kept: Mutex::new(HashMap::new()),
        }
    }

    /// Whether it mints: an App is set.
    pub(crate) fn mints(&self) -> bool {
        self.app.is_some()
    }

    /// The host of GitHub's API, the one host `adapter` attaches a token
    /// for.
    pub(crate) fn api(&self) -> &str {
        &self.api
    }

    /// The `Authorization` of an `adapter` request of `factory` on `repo`:
    /// a kept token of exactly `permissions`, or one minted by `deadline`
    /// and kept.
    pub(crate) async fn adapter(
        &self,
        supplier: &Supplier,
        (factory, repo): (&str, &str),
        permissions: &Permissions,
        deadline: DateTime<Utc>,
    ) -> Result<HeaderValue, Failure> {
        let mut sorted = permissions.pairs().to_vec();
        sorted.sort();
        let key = Key {
            factory: factory.to_owned(),
            repo: repo.to_owned(),
            permissions: sorted,
        };
        if let Some(credential) = self.kept(&key, epoch()) {
            return Ok(credential);
        }
        let minted =
            forward::bounded(deadline, Utc::now(), self.mint(supplier, repo, permissions)).await?;
        let credential = bearer(&minted.token.value).ok_or(MINT)?;
        self.keep(key, &credential, minted.until, epoch());
        Ok(credential)
    }

    /// The cycle's credential of `repo`: no wider than [`CYCLE_BOUND`] and
    /// `permissions`, minted by `deadline` and never kept.
    pub(crate) async fn cycle(
        &self,
        supplier: &Supplier,
        repo: &str,
        permissions: &Permissions,
        deadline: DateTime<Utc>,
    ) -> Result<Minted, Failure> {
        let within = permissions.pairs().iter().all(|(name, level)| {
            CYCLE_BOUND
                .iter()
                .any(|(n, bound)| n == name && level <= bound)
        });
        if !within {
            return Err(CYCLE);
        }
        forward::bounded(deadline, Utc::now(), self.mint(supplier, repo, permissions)).await
    }

    /// A kept token of `key` with more than [`KEPT_LEFT`] left at `now`.
    fn kept(&self, key: &Key, now: u64) -> Option<HeaderValue> {
        let kept = self.kept.lock().ok()?;
        kept.get(key)
            .filter(|k| k.until > now.saturating_add(KEPT_LEFT))
            .map(|k| k.credential.clone())
    }

    /// Keep `credential` under `key` until `until`, at `now`, dropping what
    /// has too little left first; a token too close to its expiry is not
    /// kept.
    fn keep(&self, key: Key, credential: &HeaderValue, until: u64, now: u64) {
        let fresh = now.saturating_add(KEPT_LEFT);
        if until <= fresh {
            return;
        }
        let Ok(mut kept) = self.kept.lock() else {
            return;
        };
        kept.retain(|_, k| k.until > fresh);
        if kept.len() >= KEPT_MAX {
            kept.clear();
        }
        kept.insert(
            key,
            Kept {
                credential: credential.clone(),
                until,
            },
        );
    }

    /// The two requests of a mint: the installation of `repo` and its grant,
    /// then a token of exactly `permissions` over `repo` alone.
    async fn mint(
        &self,
        supplier: &Supplier,
        repo: &str,
        permissions: &Permissions,
    ) -> Result<Minted, Failure> {
        let app = self.app.as_ref().ok_or(MINT)?;
        let (_, name) = github_client::split_repo(repo).map_err(|_| MINT)?;
        let jwt = app::jwt(app.id, &app.pem, epoch()).map_err(|_| MINT)?;
        let jwt = bearer(&jwt).ok_or(MINT)?;
        let path = app::installation_path(repo).map_err(|_| MINT)?;
        let found = forward::own(supplier, &self.api, ask(Method::GET, &path, &jwt, None)?).await?;
        if !found.status.is_success() {
            return Err(MINT);
        }
        let installation = app::installation_answer(&found.body).map_err(|_| MINT)?;
        if !granted(&found.body, permissions) {
            return Err(PERMISSIONS);
        }
        let scope = Scope {
            repositories: vec![name.to_owned()],
            permissions: permissions
                .pairs()
                .iter()
                .map(|(n, l)| (n.clone(), l.word().to_owned()))
                .collect(),
        };
        let path = app::access_tokens_path(installation);
        let body = scope.json().to_string();
        let answer = forward::own(
            supplier,
            &self.api,
            ask(Method::POST, &path, &jwt, Some(body))?,
        )
        .await?;
        if !answer.status.is_success() || !narrow(&answer.body, permissions, name) {
            return Err(MINT);
        }
        let token = app::installation_token(&answer.body).map_err(|_| MINT)?;
        let until = token.expires().map_err(|_| MINT)?;
        Ok(Minted {
            token,
            until,
            supplier_request_id: answer.supplier_request_id,
        })
    }
}

/// `Bearer <token>` as a header value marked sensitive, or None for a
/// token no header can hold.
fn bearer(token: &str) -> Option<HeaderValue> {
    let mut v = HeaderValue::from_str(&format!("Bearer {token}")).ok()?;
    v.set_sensitive(true);
    Some(v)
}

/// One of the gateway's own requests to GitHub's API, as the App.
fn ask(
    method: Method,
    path: &str,
    jwt: &HeaderValue,
    body: Option<String>,
) -> Result<Request<Full<Bytes>>, Failure> {
    let json = body.is_some();
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .body(Full::new(Bytes::from(body.unwrap_or_default())))
        .map_err(|_| MINT)?;
    let headers = request.headers_mut();
    headers.insert(AUTHORIZATION, jwt.clone());
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/vnd.github+json"),
    );
    headers.insert(USER_AGENT, HeaderValue::from_static(AGENT));
    if json {
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    }
    Ok(request)
}

/// The rank of a level as GitHub writes it, `admin` above `write` above
/// `read`; None for a level it does not name.
fn rank(level: &str) -> Option<u8> {
    match level {
        "read" => Some(1),
        "write" => Some(2),
        "admin" => Some(3),
        _ => None,
    }
}

fn rank_of(level: Level) -> u8 {
    match level {
        Level::Read => 1,
        Level::Write => 2,
    }
}

/// The grant of an installation, `permissions` in GitHub's answer to its
/// look up, by name.
fn grant(answer: &[u8]) -> HashMap<String, u8> {
    let read: Result<serde_json::Map<String, serde_json::Value>, _> =
        serde_json::from_slice(answer);
    let Some(serde_json::Value::Object(p)) = read.ok().and_then(|mut v| v.remove("permissions"))
    else {
        return HashMap::new();
    };
    p.into_iter()
        .filter_map(|(n, l)| Some((n, rank(l.as_str()?)?)))
        .collect()
}

/// Whether the installation of `answer` grants each of `asked` at its
/// level or above. An answer with no grant grants nothing.
fn granted(answer: &[u8], asked: &Permissions) -> bool {
    let held = grant(answer);
    asked
        .pairs()
        .iter()
        .all(|(name, level)| held.get(name).is_some_and(|h| *h >= rank_of(*level)))
}

/// Whether the token of `answer`, GitHub's answer to the mint, reaches no
/// more than `asked` (beside the `metadata: read` GitHub always adds) and
/// no repository but `name`. What the answer does not say is GitHub's to
/// have narrowed as asked.
fn narrow(answer: &[u8], asked: &Permissions, name: &str) -> bool {
    let Ok(serde_json::Value::Object(v)) = serde_json::from_slice(answer) else {
        return false;
    };
    let permissions_ok = match v.get("permissions") {
        None => true,
        Some(serde_json::Value::Object(p)) => p.iter().all(|(n, l)| {
            let Some(got) = l.as_str().and_then(rank) else {
                return false;
            };
            let asked = asked
                .pairs()
                .iter()
                .find(|(a, _)| a == n)
                .map_or(0, |(_, level)| rank_of(*level));
            got <= asked || (n == "metadata" && got == 1)
        }),
        Some(_) => false,
    };
    let repositories_ok = match v.get("repositories") {
        None => true,
        Some(serde_json::Value::Array(r)) => r.iter().all(|r| {
            r.get("name")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        }),
        Some(_) => false,
    };
    permissions_ok && repositories_ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(pairs: &[(&str, Level)]) -> Permissions {
        let text: Vec<String> = pairs
            .iter()
            .map(|(n, l)| format!("{n}:{}", l.word()))
            .collect();
        Permissions::parse(text.join(" ").as_bytes()).unwrap()
    }

    #[test]
    fn a_grant_covers_its_level_and_below_alone() {
        let answer =
            br#"{"id":7,"permissions":{"contents":"write","issues":"read","admin_x":"admin"}}"#;
        assert!(granted(
            answer,
            &asked(&[("contents", Level::Read), ("issues", Level::Read)])
        ));
        assert!(granted(answer, &asked(&[("admin_x", Level::Write)])));
        assert!(!granted(answer, &asked(&[("issues", Level::Write)])));
        assert!(!granted(answer, &asked(&[("checks", Level::Read)])));
        assert!(!granted(br#"{"id":7}"#, &asked(&[("issues", Level::Read)])));
        assert!(!granted(b"not json", &asked(&[("issues", Level::Read)])));
    }

    #[test]
    fn a_token_answered_wider_than_asked_is_not_narrow() {
        let set = asked(&[("issues", Level::Read)]);
        assert!(narrow(br#"{"token":"t"}"#, &set, "web"));
        assert!(narrow(
            br#"{"token":"t","permissions":{"issues":"read","metadata":"read"},"repositories":[{"name":"Web"}]}"#,
            &set,
            "web"
        ));
        for wide in [
            br#"{"permissions":{"issues":"write"}}"#.as_slice(),
            br#"{"permissions":{"issues":"read","contents":"read"}}"#,
            br#"{"permissions":{"metadata":"write"}}"#,
            br#"{"permissions":{"issues":"maybe"}}"#,
            br#"{"permissions":"all"}"#,
            br#"{"repositories":[{"name":"other"}]}"#,
            br#"{"repositories":[{"id":1}]}"#,
            br#"{"repositories":"all"}"#,
            b"[]",
        ] {
            assert!(
                !narrow(wide, &set, "web"),
                "{}",
                String::from_utf8_lossy(wide)
            );
        }
    }

    #[test]
    fn the_cycle_bound_is_the_factorys_narrowed() {
        let bound: Vec<(&str, &str)> = CYCLE_BOUND.iter().map(|(n, l)| (*n, l.word())).collect();
        assert_eq!(
            bound,
            [
                ("contents", "write"),
                ("pull_requests", "write"),
                ("issues", "read")
            ]
        );
    }

    #[test]
    fn a_token_is_kept_by_its_whole_key_and_not_near_its_expiry() {
        let minter = Minter::new(None, "api.test");
        let key = |factory: &str, set: &[(&str, Level)]| Key {
            factory: factory.to_owned(),
            repo: "acme/web".to_owned(),
            permissions: set.iter().map(|(n, l)| ((*n).to_owned(), *l)).collect(),
        };
        let now = 1_000_000;
        let value = bearer("kept-1").unwrap();
        let issues = [("issues", Level::Read)];
        minter.keep(key("acme", &issues), &value, now + 3600, now);
        assert!(minter.kept(&key("acme", &issues), now).is_some());
        assert!(minter.kept(&key("beta", &issues), now).is_none());
        let written = [("issues", Level::Write)];
        assert!(minter.kept(&key("acme", &written), now).is_none());
        // Within the margin before its expiry it serves nothing.
        assert!(minter.kept(&key("acme", &issues), now + 3000).is_none());
        // A token with too little left is never kept.
        let contents = [("contents", Level::Read)];
        minter.keep(key("acme", &contents), &value, now + KEPT_LEFT, now);
        assert!(minter.kept(&key("acme", &contents), now).is_none());
    }

    #[test]
    fn a_minted_token_prints_nothing() {
        let value = bearer("secret-token").unwrap();
        assert!(value.is_sensitive());
        assert!(!format!("{value:?}").contains("secret-token"));
    }
}
