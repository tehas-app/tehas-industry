//! GitHub's API as a GitHub App, through one of its installations: the one
//! HTTPS client industry's programs reach GitHub with. It mints the
//! installation token with `github-app` and keeps it until shortly before it
//! expires, bounds every request in time and size, and keeps the key and the
//! token out of every error and log line (AGENTS.md rule 5).
//!
//! What a program reads or writes through it (the queue's issues, labels,
//! milestones) stays the program's own; what any program would ask the same
//! way lives here. [`Http`] is the transport under the App's [`Client`], and
//! holds no credential: [`anonymous::Anonymous`] reads GitHub through it alone,
//! as a stranger does (the concierge, and the ticket wizard's reads).
//! [`download`] is the one path that follows a redirect, for the files
//! GitHub keeps in its storage, [`releases`] reads and downloads a
//! repository's releases with it, and [`repo`] reads and writes one
//! repository and downloads its tarball.

use std::fmt;
use std::sync::Mutex;
use std::time::Duration;

pub use bytes::Bytes;
pub use http_body_util::Full;
use http_body_util::{BodyExt, Limited};
pub use hyper::Method;
pub use hyper::Request;
use hyper::header;
pub use hyper::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use hyper_util::rt::TokioExecutor;
use serde_json::{Value, json};

pub mod anonymous;
pub mod download;
pub mod releases;
pub mod repo;

/// GitHub's API root.
pub const API: &str = "https://api.github.com";
const TIMEOUT: Duration = Duration::from_secs(20);
const ANSWER_MAX: usize = 16 << 20;
/// A kept installation token is minted again this long before it expires.
const RENEW_BEFORE: u64 = 5 * 60;
/// How many pages of a REST list are read before giving up: 10 pages of 100
/// is more than one pass needs.
pub const REST_PAGES_MAX: usize = 10;
/// How many pages of closed pull requests [`Client::merged_pulls`] reads.
pub const MERGED_PAGES_MAX: u32 = 20;

/// `text` as one part of a URL's query.
pub fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `repo` as its owner and name, each only letters, digits and `-_.`, so
/// either can go into a URL path as it is.
pub fn split_repo(repo: &str) -> Result<(&str, &str), String> {
    let ok = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    match repo.split_once('/') {
        Some((owner, name)) if ok(owner) && ok(name) => Ok((owner, name)),
        _ => Err(format!("{repo:?} is not owner/name")),
    }
}

/// What GitHub answered to one request, read whole.
pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Bytes,
}

/// Why a request got no whole answer. It names no URL and no header, so a
/// caller words it in its own reasons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// GitHub could not be reached.
    Unreached,
    /// The answer broke off, or ran past 16 MiB.
    BrokeOff,
    /// No whole answer within 20 seconds.
    Late,
}

/// The one HTTPS setup every request to GitHub goes through: TLS with the
/// web's roots, no redirect followed (so a request reaches the one host it
/// was built for; only [`Http::download`] follows one), and every answer
/// bounded in time and size. It holds no credential; a request carries
/// whatever its caller put on it.
pub struct Http {
    http: hyper_util::client::legacy::Client<web_kit::Https, Full<Bytes>>,
    agent: &'static str,
}

impl fmt::Debug for Http {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Http").field("agent", &self.agent).finish()
    }
}

impl Http {
    /// `agent` is the program's name, sent as the user agent GitHub
    /// requires.
    pub fn new(agent: &'static str) -> Http {
        let https = web_kit::https();
        Http {
            http: hyper_util::client::legacy::Client::builder(TokioExecutor::new()).build(https),
            agent,
        }
    }

    /// A request at `url` with the user agent and `accept`, the media type
    /// asked for.
    pub fn request(
        &self,
        method: Method,
        url: &str,
        accept: &'static str,
    ) -> hyper::http::request::Builder {
        Request::builder()
            .method(method)
            .uri(url)
            .header(header::USER_AGENT, self.agent)
            .header(header::ACCEPT, accept)
    }

    /// Sends `req` and reads the answer whole: at most 16 MiB within 20
    /// seconds.
    pub async fn exchange(&self, req: Request<Full<Bytes>>) -> Result<Answer, Failure> {
        let answer = async {
            let resp = self
                .http
                .request(req)
                .await
                .map_err(|_| Failure::Unreached)?;
            let (parts, body) = resp.into_parts();
            let body = Limited::new(body, ANSWER_MAX)
                .collect()
                .await
                .map_err(|_| Failure::BrokeOff)?
                .to_bytes();
            Ok(Answer {
                status: parts.status.as_u16(),
                headers: parts.headers,
                body,
            })
        };
        tokio::time::timeout(TIMEOUT, answer)
            .await
            .map_err(|_| Failure::Late)?
    }
}

/// Sends `req` and reads the answer whole, for a program that is not async,
/// as [`blocking`] runs it.
pub fn exchange_blocking(
    agent: &'static str,
    req: Request<Full<Bytes>>,
) -> Result<Answer, Failure> {
    blocking(async { Http::new(agent).exchange(req).await }).unwrap_or(Err(Failure::Unreached))
}

/// Runs `work` to its end, for a program that is not async: on a thread and a
/// runtime of its own, so it may be called from inside another runtime too.
/// Nothing is kept between calls, so a connection never outlives the runtime
/// it was made on. None when no runtime could be made or `work` panicked.
pub fn blocking<T: Send>(work: impl Future<Output = T> + Send) -> Option<T> {
    std::thread::scope(|s| {
        s.spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()?;
            Some(rt.block_on(work))
        })
        .join()
        .ok()
        .flatten()
    })
}

/// A token in hand and when GitHub says it expires.
struct Kept {
    value: String,
    expires: u64,
}

/// GitHub as an App, through one of its installations.
pub struct Client {
    http: Http,
    api: String,
    app_id: u64,
    installation: u64,
    pem: String,
    token: Mutex<Option<Kept>>,
}

// The key and the token are left out, so a log line of a client holds
// neither (rule 5).
impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("api", &self.api)
            .field("app_id", &self.app_id)
            .field("installation", &self.installation)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// The App `app_id` with its key `pem`, through `installation`; `agent`
    /// is the program's name, sent as the user agent GitHub requires.
    pub fn new(agent: &'static str, app_id: u64, installation: u64, pem: String) -> Client {
        Client {
            http: Http::new(agent),
            api: API.to_owned(),
            app_id,
            installation,
            pem,
            token: Mutex::new(None),
        }
    }

    /// The same App against another API root, such as a test's fake.
    pub fn with_api(mut self, api: &str) -> Client {
        api.trim_end_matches('/').clone_into(&mut self.api);
        self
    }

    /// The API root, with no trailing `/`.
    pub fn api(&self) -> &str {
        &self.api
    }

    /// Posts the App's JSON Web Token to GitHub's mint, with `body` to narrow
    /// the token when there is one.
    async fn mint(&self, body: Option<Value>) -> Result<github_app::InstallationToken, String> {
        let jwt = github_app::jwt(self.app_id, &self.pem, github_app::now())?;
        let url = format!(
            "{}{}",
            self.api,
            github_app::access_tokens_path(self.installation)
        );
        let (status, answer) = self.ask(Method::POST, &url, &jwt, body).await?;
        if status != 201 {
            return Err(format!(
                "GitHub did not give the App's installation token ({status})"
            ));
        }
        github_app::installation_token(&answer)
    }

    /// The installation token, minted with the App's JWT and kept until five
    /// minutes before it expires.
    pub async fn token(&self) -> Result<String, String> {
        let now = github_app::now();
        if let Some(t) = &*self
            .token
            .lock()
            .map_err(|_| "the token lock is poisoned")?
            && now + RENEW_BEFORE < t.expires
        {
            return Ok(t.value.clone());
        }
        let minted = self.mint(None).await?;
        let expires = minted.expires()?;
        *self
            .token
            .lock()
            .map_err(|_| "the token lock is poisoned")? = Some(Kept {
            value: minted.value.clone(),
            expires,
        });
        Ok(minted.value)
    }

    /// A token for the repository `name` alone, with `permissions` alone:
    /// narrowed here, where the key is, so whoever is handed it never holds
    /// the key. Not kept. Gives the token, GitHub's `expires_at` and that time
    /// in seconds.
    pub async fn narrowed_token(
        &self,
        name: &str,
        permissions: Value,
    ) -> Result<(String, String, u64), String> {
        let minted = self
            .mint(Some(json!({
                "repositories": [name],
                "permissions": permissions,
            })))
            .await?;
        let expires = minted.expires()?;
        let at = minted.expires_at.unwrap_or_default();
        Ok((minted.value, at, expires))
    }

    /// Sends `req` with the bounds every request here has: an answer of at
    /// most 16 MiB within 20 seconds. `what` names the request in a reason.
    pub async fn send(
        &self,
        req: Request<Full<Bytes>>,
        what: &str,
    ) -> Result<(u16, Bytes), String> {
        match self.http.exchange(req).await {
            Ok(a) => Ok((a.status, a.body)),
            Err(Failure::Unreached) => Err(format!("{what}: GitHub could not be reached")),
            Err(Failure::BrokeOff) => Err(format!("{what}: GitHub's answer could not be read")),
            Err(Failure::Late) => Err(format!("{what}: GitHub did not answer in time")),
        }
    }

    /// A request for GitHub's JSON with its user agent: for a call that is
    /// not to the API, such as the web flow of a sign-in.
    pub fn request(&self, method: Method, url: &str) -> hyper::http::request::Builder {
        self.http.request(method, url, "application/json")
    }

    /// One API request at `url` with `token`: its status and its body. The
    /// URL holds no token, so a reason may name it; the token is a sensitive
    /// header.
    pub async fn ask(
        &self,
        method: Method,
        url: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<(u16, Bytes), String> {
        let what = format!("{method} {}", url.strip_prefix(&self.api).unwrap_or(url));
        let mut auth = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| format!("{what}: the token is not a header value"))?;
        auth.set_sensitive(true);
        let mut req = self
            .http
            .request(method, url, "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28")
            .header(header::AUTHORIZATION, auth);
        if body.is_some() {
            req = req.header(header::CONTENT_TYPE, "application/json");
        }
        let req = req
            .body(Full::new(Bytes::from(
                body.map(|b| b.to_string()).unwrap_or_default(),
            )))
            .map_err(|_| format!("{what}: the request could not be made"))?;
        self.send(req, &what).await
    }

    /// One request at `path` under the API root that must answer one of
    /// `ok`, with its body.
    pub async fn call(
        &self,
        token: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
        ok: &[u16],
        what: &str,
    ) -> Result<Bytes, String> {
        let url = format!("{}{path}", self.api);
        let (status, answer) = self.ask(method, &url, token, body).await?;
        if ok.contains(&status) {
            Ok(answer)
        } else {
            Err(format!("GitHub answered {status} to {what}"))
        }
    }

    /// Every item of a REST list whose first page is `first` (with its own
    /// `?`), as the App, bounded by [`REST_PAGES_MAX`].
    pub async fn list(&self, first: &str, what: &str) -> Result<Vec<Value>, String> {
        let token = self.token().await?;
        let mut out = Vec::new();
        for page in 1..=REST_PAGES_MAX {
            let url = format!("{}{first}&per_page=100&page={page}", self.api);
            let (status, body) = self.ask(Method::GET, &url, &token, None).await?;
            if status != 200 {
                return Err(format!("GitHub answered {status} to the {what}"));
            }
            let items = parse(&body, what, |v| v.as_array().cloned())?;
            let last = items.len() < 100;
            out.extend(items);
            if last {
                return Ok(out);
            }
        }
        Err(format!("the {what} gave more than {REST_PAGES_MAX} pages"))
    }

    /// One GraphQL request as the App, its `data` as GitHub answered it.
    /// `name` names it in a reason, which never holds the request.
    pub async fn graphql(&self, query: Value, name: &str) -> Result<Value, String> {
        let token = self.token().await?;
        let url = format!("{}/graphql", self.api);
        let (status, body) = self
            .ask(Method::POST, &url, &token, Some(query))
            .await
            .map_err(|e| format!("the {name}: {e}"))?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to the {name}"));
        }
        let mut v: Value = serde_json::from_slice(&body)
            .map_err(|_| format!("GitHub's answer to the {name} could not be read"))?;
        if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
            let why = e["message"].as_str().unwrap_or("no message");
            return Err(format!("the {name} failed: {why}"));
        }
        match v.get_mut("data").map(Value::take) {
            Some(d) if d.is_object() => Ok(d),
            _ => Err(format!("the {name} gave no data")),
        }
    }

    /// The pull requests of `repo` merged at or after `since` (seconds since
    /// the epoch), newest update first, as GitHub's REST list gives them. The
    /// list is sorted by update, and a merge updates one, so the pages stop
    /// at the first one updated before `since`. A list longer than
    /// [`MERGED_PAGES_MAX`] pages is a failed read, not a part of one.
    pub async fn merged_pulls(&self, repo: &str, since: i64) -> Result<Vec<Value>, String> {
        split_repo(repo)?;
        let token = self.token().await?;
        let since_u = u64::try_from(since).unwrap_or(0);
        let mut out = Vec::new();
        for page in 1..=MERGED_PAGES_MAX {
            let url = format!(
                "{}/repos/{repo}/pulls?state=closed&sort=updated&direction=desc&per_page=100&page={page}",
                self.api
            );
            let (status, body) = self.ask(Method::GET, &url, &token, None).await?;
            if status != 200 {
                return Err(format!(
                    "GitHub answered {status} to the list of closed pull requests"
                ));
            }
            let v: Value = serde_json::from_slice(&body)
                .map_err(|_| "the list of closed pull requests could not be read".to_owned())?;
            let items = v
                .as_array()
                .ok_or("the list of closed pull requests is not a list")?;
            let mut older = false;
            for p in items {
                let updated = p["updated_at"].as_str().and_then(github_app::epoch_of);
                if updated.is_some_and(|u| u < since_u) {
                    older = true;
                    break;
                }
                if p["merged_at"]
                    .as_str()
                    .and_then(github_app::epoch_of)
                    .is_some_and(|m| m >= since_u)
                {
                    out.push(p.clone());
                }
            }
            if older || items.len() < 100 {
                return Ok(out);
            }
        }
        Err(format!(
            "the list of closed pull requests runs past {MERGED_PAGES_MAX} pages"
        ))
    }
}

/// `f` of the JSON in `body`: GitHub's `what`, or why it could not be read.
pub fn parse<T>(
    body: &Bytes,
    what: &str,
    f: impl FnOnce(&Value) -> Option<T>,
) -> Result<T, String> {
    let v: Value =
        serde_json::from_slice(body).map_err(|_| format!("GitHub's {what} could not be read"))?;
    f(&v).ok_or_else(|| format!("GitHub's {what} is not as expected"))
}
