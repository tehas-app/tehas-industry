//! GitHub's API as the industry's one GitHub App: the one HTTPS client
//! industry's programs reach GitHub with. It looks up the App's installation
//! on each owner, mints installation tokens with [`app`], narrowed to a
//! scope when asked, and keeps each until shortly before it expires, bounds every request in time and size, and keeps the key and the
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
//! repository and downloads its tarball. [`limit`] is how the App's client
//! holds its requests on an installation whose rate limit GitHub says is
//! spent, [`meter`] what its requests cost, by caller, and [`cache`] the
//! reads it keeps for a short time.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub use bytes::Bytes;
pub use http_body_util::Full;
use http_body_util::{BodyExt, Limited};
pub use hyper::Method;
pub use hyper::Request;
use hyper::header;
pub use hyper::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use hyper_util::rt::TokioExecutor;
use serde_json::Value;

pub use app::{App, Scope};

pub mod anonymous;
pub mod app;
pub mod cache;
pub mod download;
pub mod legacy;
pub mod limit;
pub mod meter;
pub mod ports;
pub mod releases;
pub mod repo;
// The App's setup (slice 22b): adapter setup, not a port, named through
// `app`.
mod setup;

/// What this process's requests on installations cost: one count for every
/// client of the process, so a summary says what the process spent.
static METER: Mutex<meter::Meter> = Mutex::new(meter::Meter::new());

/// What each caller of this process spent on `owner`'s `budget` in the
/// current window, by name.
pub fn usage(owner: &str, budget: limit::Budget) -> BTreeMap<String, meter::Use> {
    METER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .usage(owner, budget)
}

/// GitHub's API root.
pub const API: &str = "https://api.github.com";
const TIMEOUT: Duration = Duration::from_secs(20);
const ANSWER_MAX: usize = 16 << 20;
/// The longest one download through the ports may take, as long as 1.x's.
const DOWNLOAD_TIME: Duration = Duration::from_secs(15 * 60);
/// A kept installation token is minted again this long before it expires.
const RENEW_BEFORE: u64 = 5 * 60;
/// How many pages of a REST list are read before giving up: 10 pages of 100
/// is more than one pass needs.
pub const REST_PAGES_MAX: usize = 10;

/// Why a mutation did not go through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteFailure {
    /// GitHub refused it for good: the same request is refused again until
    /// what it names changes ([`refusal`]).
    Refused(String),
    /// Anything else: the network, a 5xx, a rate limit, an answer that does
    /// not read. Worth trying again.
    Failed(String),
}

impl WriteFailure {
    /// The reason, either way.
    pub fn into_reason(self) -> String {
        match self {
            WriteFailure::Refused(r) | WriteFailure::Failed(r) => r,
        }
    }
}

/// Whether GitHub's answer `body`, with HTTP `status`, refuses a request for
/// good: a 422, or a GraphQL answer whose every error is a validation
/// refusal (of type `UNPROCESSABLE`, or a message that holds "Validation
/// failed:"), as GitHub answers a "blocked by" link that would make a cycle.
/// GitHub puts the phrase after its own words, as in "An error occurred while
/// adding the blocking issue to the issue. Validation failed: ...".
/// A rate limit, a 5xx, a timeout or an error of any other kind is not:
/// those are tried again. Pure.
pub fn refusal(status: u16, body: &Value) -> bool {
    if status == 422 {
        return true;
    }
    if status != 200 {
        return false;
    }
    let Some(errors) = body["errors"].as_array().filter(|e| !e.is_empty()) else {
        return false;
    };
    errors.iter().all(|e| {
        e["type"].as_str() == Some("UNPROCESSABLE")
            || e["message"]
                .as_str()
                .is_some_and(|m| m.contains("Validation failed:"))
    })
}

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
    match repo.split_once('/') {
        Some((owner, name)) if repo_part(owner) && repo_part(name) => Ok((owner, name)),
        _ => Err(format!("{repo:?} is not owner/name")),
    }
}

/// Whether `s` can be one half of `owner/name`, or an app's slug.
pub(crate) fn repo_part(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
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
    http: hyper_util::client::legacy::Client<net::Https, Full<Bytes>>,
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
        let https = net::https();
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
        self.exchange_within(req, TIMEOUT)
            .await
            .map_err(|f| match f {
                ports::Fault::BrokeOff => Failure::BrokeOff,
                ports::Fault::Late => Failure::Late,
                _ => Failure::Unreached,
            })
    }

    /// [`Http::exchange`] within `within`, at most 20 seconds, telling a
    /// request that never went out (no connection) from one that may have
    /// reached GitHub: the ports' adapter answers the two apart.
    pub(crate) async fn exchange_within(
        &self,
        req: Request<Full<Bytes>>,
        within: Duration,
    ) -> Result<Answer, ports::Fault> {
        let answer = async {
            let resp = self.http.request(req).await.map_err(|e| {
                if e.is_connect() {
                    ports::Fault::NotSent
                } else {
                    ports::Fault::Lost
                }
            })?;
            let (parts, body) = resp.into_parts();
            let body = Limited::new(body, ANSWER_MAX)
                .collect()
                .await
                .map_err(|_| ports::Fault::BrokeOff)?
                .to_bytes();
            Ok(Answer {
                status: parts.status.as_u16(),
                headers: parts.headers,
                body,
            })
        };
        tokio::time::timeout(within.min(TIMEOUT), answer)
            .await
            .map_err(|_| ports::Fault::Late)?
    }

    /// [`Http::exchange_within`] for a download: a body of at most `most`
    /// bytes, read as it comes. Past `most` it stops with the rest unread:
    /// `TooLarge`. Only a 2xx body is the download; a redirect's or a
    /// refusal's is held to the API's bound, as any answer is. Within
    /// `within`, at most 15 minutes, since a release file takes longer than
    /// an API answer. The body is held in memory whole, so `most` is what
    /// a download may cost.
    pub(crate) async fn exchange_up_to(
        &self,
        req: Request<Full<Bytes>>,
        within: Duration,
        most: u64,
    ) -> Result<Answer, ports::Fault> {
        let answer = async {
            let resp = self.http.request(req).await.map_err(|e| {
                if e.is_connect() {
                    ports::Fault::NotSent
                } else {
                    ports::Fault::Lost
                }
            })?;
            let (parts, mut body) = resp.into_parts();
            let most = body_most(parts.status, most);
            // Sized once from what the answer says it holds, never past
            // `most`, so a large file is not copied as the buffer grows.
            let said = parts
                .headers
                .get(header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let mut bytes = Vec::with_capacity(usize::try_from(said.min(most)).unwrap_or(0));
            while let Some(frame) = body.frame().await {
                let frame = frame.map_err(|_| ports::Fault::BrokeOff)?;
                if let Ok(data) = frame.into_data() {
                    if (bytes.len() + data.len()) as u64 > most {
                        return Err(ports::Fault::TooLarge);
                    }
                    bytes.extend_from_slice(&data);
                }
            }
            Ok(Answer {
                status: parts.status.as_u16(),
                headers: parts.headers,
                body: Bytes::from(bytes),
            })
        };
        tokio::time::timeout(within.min(DOWNLOAD_TIME), answer)
            .await
            .map_err(|_| ports::Fault::Late)?
    }
}

/// The most bytes of a download's answer with `status` that are read: the
/// caller's `most` for the file itself, a 2xx, and the API's own bound for
/// any other, so a refusal past a small limit is still read as a refusal.
pub(crate) fn body_most(status: hyper::StatusCode, most: u64) -> u64 {
    if status.is_success() {
        most
    } else {
        ANSWER_MAX as u64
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

/// A token in hand: its value, GitHub's `expires_at` as it wrote it, and that
/// time in seconds since the epoch.
#[derive(Clone)]
pub struct Token {
    pub value: String,
    pub at: String,
    pub expires: u64,
}

// The token is left out, so a log line of one does not hold it (rule 5).
impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Token")
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// What a host LLM agent's token may do: [`Scope::agents`] over the names of
/// those of `repos` (`owner/name`) that `owner` has, which are the
/// repositories of the installation the token is of.
pub fn agent_scope(repos: &[String], owner: &str) -> Scope {
    let mut names: Vec<String> = repos
        .iter()
        .filter_map(|r| split_repo(r).ok())
        .filter(|(o, _)| *o == owner)
        .map(|(_, n)| n.to_owned())
        .collect();
    names.sort();
    names.dedup();
    Scope::agents(&names)
}

/// GitHub as the industry's one App: its installation on each owner is
/// looked up once, and its tokens are kept per owner and scope.
pub struct Client {
    http: Http,
    api: String,
    app: App,
    /// The installation of each owner, looked up once.
    installations: Mutex<BTreeMap<String, u64>>,
    /// The tokens of [`Client::token_for`], by owner and scope.
    tokens: Mutex<BTreeMap<(String, String), Token>>,
    /// The repositories (`owner/name`) a host LLM agent may work over, when
    /// this client is an agent's: every token its own reads and writes use is
    /// then narrowed to [`agent_scope`].
    agent_repos: Option<Vec<String>>,
    /// Until when each owner's installation is held on each budget, in
    /// seconds since the epoch: GitHub said it was spent.
    holds: Mutex<BTreeMap<(String, limit::Budget), i64>>,
    /// The clock the holds are read against, in seconds since the epoch.
    clock: Box<dyn Fn() -> i64 + Send + Sync>,
    /// Counts the requests that may have changed something on GitHub, so a
    /// caller that keeps a read can tell whether it is still what GitHub
    /// holds.
    writes: AtomicU64,
    /// The reads kept for a short time, and each repository's writes.
    cache: cache::Cache,
}

// The key and the tokens are left out, so a log line of a client holds
// none (rule 5).
impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("api", &self.api)
            .field("app", &self.app)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// The App `app`; `agent` is the program's name, sent as the user agent
    /// GitHub requires.
    pub fn new(agent: &'static str, app: App) -> Client {
        Client {
            http: Http::new(agent),
            api: API.to_owned(),
            app,
            installations: Mutex::default(),
            tokens: Mutex::default(),
            agent_repos: None,
            holds: Mutex::default(),
            clock: Box::new(net::now),
            writes: AtomicU64::new(0),
            cache: cache::Cache::default(),
        }
    }

    /// The same App against another API root, such as a test's fake.
    pub fn with_api(mut self, api: &str) -> Client {
        api.trim_end_matches('/').clone_into(&mut self.api);
        self
    }

    /// The same App with `clock` for when a rate limit hold ends, so a
    /// test can move past GitHub's reset without waiting for it.
    pub fn with_clock(mut self, clock: impl Fn() -> i64 + Send + Sync + 'static) -> Client {
        self.clock = Box::new(clock);
        self
    }

    /// The same App for a host LLM agent over `repos` (`owner/name`): its own
    /// reads and writes use the tokens of [`agent_scope`], never a wider one.
    pub fn as_agent(mut self, repos: &[String]) -> Client {
        self.agent_repos = Some(repos.to_vec());
        self
    }

    /// Forget the installation and every token kept for `repo`'s owner, so
    /// the next call looks the installation up and mints again: for after
    /// GitHub refused a kept token or installation. Everything else stays.
    pub fn forget(&self, repo: &str) {
        let Ok((owner, _)) = split_repo(repo) else {
            return;
        };
        if let Ok(mut i) = self.installations.lock() {
            i.remove(owner);
        }
        if let Ok(mut t) = self.tokens.lock() {
            t.retain(|(o, _), _| o != owner);
        }
    }

    /// The API root, with no trailing `/`.
    pub fn api(&self) -> &str {
        &self.api
    }

    /// How many requests that may change something on GitHub this client
    /// has sent: every one but a `GET`, a GraphQL request sent through
    /// [`Client::ask`] (the readers page queries through it) and a GraphQL
    /// query sent through [`Client::graphql`]. While the count stays the
    /// same, a read kept with it holds every write this client made.
    pub fn writes(&self) -> u64 {
        self.writes.load(Ordering::Relaxed)
    }

    /// The owners whose kept installation token `token` is. Empty for any
    /// other token: the App's JSON Web Token and a person's token have
    /// budgets of their own, and are never held.
    fn owners_of(&self, token: &str) -> Vec<String> {
        let Ok(tokens) = self.tokens.lock() else {
            return Vec::new();
        };
        let mut owners: Vec<String> = tokens
            .iter()
            .filter(|(_, t)| t.value == token)
            .map(|((owner, _), _)| owner.clone())
            .collect();
        owners.dedup();
        owners
    }

    /// Until when `owners`' installation is held on `budget` at `now`, if it
    /// is. A hold that has run out is dropped.
    fn held(&self, owners: &[String], budget: limit::Budget, now: i64) -> Option<i64> {
        let mut holds = self.holds.lock().unwrap_or_else(|e| e.into_inner());
        holds.retain(|_, until| *until > now);
        owners
            .iter()
            .filter_map(|o| holds.get(&(o.clone(), budget)).copied())
            .max()
    }

    fn hold(&self, owners: &[String], budget: limit::Budget, until: i64) {
        let mut holds = self.holds.lock().unwrap_or_else(|e| e.into_inner());
        for o in owners {
            let kept = holds.entry((o.clone(), budget)).or_insert(until);
            *kept = (*kept).max(until);
        }
    }

    /// The App's JSON Web Token, now.
    fn jwt(&self) -> Result<String, String> {
        app::jwt(
            self.app.id,
            &self.app.pem,
            u64::try_from(net::now()).unwrap_or(0),
        )
    }

    /// The token of this client's own work on `repo`: narrowed when it is an
    /// agent's, else the installation's whole.
    pub async fn act_token(&self, repo: &str) -> Result<String, String> {
        let scope = match (&self.agent_repos, split_repo(repo)) {
            (Some(repos), Ok((owner, _))) => Some(agent_scope(repos, owner)),
            _ => None,
        };
        self.token_for(repo, scope.as_ref()).await
    }

    /// A token of the App's installation on `repo`'s owner (`owner/name`),
    /// narrowed to `scope` when given. Kept per owner and scope until five
    /// minutes before it expires.
    pub async fn token_for(&self, repo: &str, scope: Option<&Scope>) -> Result<String, String> {
        self.scoped_token(repo, scope).await.map(|t| t.value)
    }

    /// [`Client::token_for`], with when the token expires.
    pub async fn scoped_token(&self, repo: &str, scope: Option<&Scope>) -> Result<Token, String> {
        let (owner, _) = split_repo(repo)?;
        let key = (
            owner.to_owned(),
            scope.map(|s| s.json().to_string()).unwrap_or_default(),
        );
        let now = u64::try_from(net::now()).unwrap_or(0);
        if let Some(t) = self
            .tokens
            .lock()
            .map_err(|_| "the token lock is poisoned")?
            .get(&key)
            && now + RENEW_BEFORE < t.expires
        {
            return Ok(t.clone());
        }
        let installation = self.installation_of(repo).await?;
        let t = self.mint(installation, scope).await?;
        self.tokens
            .lock()
            .map_err(|_| "the token lock is poisoned")?
            .insert(key, t.clone());
        Ok(t)
    }

    /// The installation of the App on `repo`'s owner, looked up once.
    pub async fn installation_of(&self, repo: &str) -> Result<u64, String> {
        let path = app::installation_path(repo)?;
        let (owner, _) = split_repo(repo)?;
        if let Some(n) = self
            .installations
            .lock()
            .map_err(|_| "the installations lock is poisoned")?
            .get(owner)
        {
            return Ok(*n);
        }
        let url = format!("{}{path}", self.api);
        let (status, body) = self.ask(Method::GET, &url, &self.jwt()?, None).await?;
        if status != 200 {
            return Err(format!(
                "GitHub did not give the App's installation on {owner} ({status})"
            ));
        }
        let n = app::installation_answer(&body)?;
        self.installations
            .lock()
            .map_err(|_| "the installations lock is poisoned")?
            .insert(owner.to_owned(), n);
        Ok(n)
    }

    /// Posts the App's JSON Web Token to GitHub's mint for `installation`,
    /// narrowed to `scope` when given.
    async fn mint(&self, installation: u64, scope: Option<&Scope>) -> Result<Token, String> {
        let (path, body) = app::token_request(installation, scope);
        let url = format!("{}{path}", self.api);
        let (status, answer) = self.ask(Method::POST, &url, &self.jwt()?, body).await?;
        if status == 422
            && let Some(s) = scope.filter(|s| !s.repositories.is_empty())
        {
            return Err(format!(
                "GitHub refused the repositories {}; the App is probably not installed on all of them",
                s.repositories.join(", ")
            ));
        }
        if status != 201 {
            return Err(format!(
                "GitHub did not give the App's installation token ({status})"
            ));
        }
        let minted = app::installation_token(&answer)?;
        let expires = minted.expires()?;
        Ok(Token {
            value: minted.value,
            at: minted.expires_at.unwrap_or_default(),
            expires,
        })
    }

    /// The login the App acts under, `<slug>[bot]`.
    pub async fn login(&self) -> Result<String, String> {
        let url = format!("{}/app", self.api);
        let (status, body) = self.ask(Method::GET, &url, &self.jwt()?, None).await?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to who the App is"));
        }
        app::login_answer(&body)
    }

    /// One request at `path` under the API root as the App itself, with its
    /// JSON Web Token (`GET /app/installations`, say), that must answer 200.
    pub async fn as_app(&self, method: Method, path: &str, what: &str) -> Result<Bytes, String> {
        let jwt = self.jwt()?;
        self.call(&jwt, method, path, None, &[200], what).await
    }

    /// A token for the repository `repo` (`owner/name`) alone, with
    /// `permissions` alone: narrowed here, where the key is, so whoever is
    /// handed it never holds the key. Kept as [`Client::token_for`] keeps one.
    pub async fn narrowed_token(
        &self,
        repo: &str,
        permissions: BTreeMap<String, String>,
    ) -> Result<Token, String> {
        let (_, name) = split_repo(repo)?;
        let scope = Scope {
            repositories: vec![name.to_owned()],
            permissions,
        };
        self.scoped_token(repo, Some(&scope)).await
    }

    /// Sends `req` with the bounds every request here has: an answer of at
    /// most 16 MiB within 20 seconds. `what` names the request in a reason.
    pub async fn send(
        &self,
        req: Request<Full<Bytes>>,
        what: &str,
    ) -> Result<(u16, Bytes), String> {
        self.http
            .exchange(req)
            .await
            .map(|a| (a.status, a.body))
            .map_err(|f| failed(what, f))
    }

    /// A request for GitHub's JSON with its user agent: for a call that is
    /// not to the API, such as the web flow of a sign-in.
    pub fn request(&self, method: Method, url: &str) -> hyper::http::request::Builder {
        self.http.request(method, url, "application/json")
    }

    /// One API request at `url` with `token`: its status and its body. The
    /// URL holds no token, so a reason may name it; the token is a sensitive
    /// header. Counted under a name made of its method and path
    /// ([`meter::rest_name`]); [`Client::ask_named`] names it.
    pub async fn ask(
        &self,
        method: Method,
        url: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<(u16, Bytes), String> {
        self.ask_named("", method, url, token, body).await
    }

    /// [`Client::ask`], counted under `name`, the caller's name for the
    /// request (a query's name, say). Its digits are counted as one
    /// ([`meter::counted_name`]), so a name may hold an issue's number.
    pub async fn ask_named(
        &self,
        name: &str,
        method: Method,
        url: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<(u16, Bytes), String> {
        self.exchange_api(name, method, url, token, body, None)
            .await
            .map(|a| (a.status, a.body))
    }

    /// [`Client::ask_named`], with `If-None-Match: tag` when given, and the
    /// whole answer.
    async fn exchange_api(
        &self,
        name: &str,
        method: Method,
        url: &str,
        token: &str,
        body: Option<Value>,
        tag: Option<&str>,
    ) -> Result<Answer, String> {
        let path = url.strip_prefix(&self.api).unwrap_or(url);
        let what = format!("{method} {path}");
        let counted = if name.is_empty() {
            meter::rest_name(method.as_str(), path)
        } else {
            meter::counted_name(name)
        };
        let budget = limit::Budget::of(path);
        let writes = method != Method::GET && budget != limit::Budget::Graphql;
        // A query is asked its cost too; a mutation costs 1.
        let mut body = body;
        let mut costed = false;
        if budget == limit::Budget::Graphql
            && let Some(b) = body.as_mut()
            && let Some(q) = b["query"].as_str().and_then(meter::with_cost)
        {
            b["query"] = Value::String(q);
            costed = true;
        }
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
        if let Some(t) = tag {
            req = req.header(header::IF_NONE_MATCH, t);
        }
        let req = req
            .body(Full::new(Bytes::from(
                body.map(|b| b.to_string()).unwrap_or_default(),
            )))
            .map_err(|_| format!("{what}: the request could not be made"))?;
        let owners = self.owners_of(token);
        if !owners.is_empty()
            && let Some(until) = self.held(&owners, budget, (self.clock)())
        {
            return Err(format!("{what}: {}", limit::spent(until)));
        }
        // A write to a repository: nothing kept of it is served again. The
        // generation moves on before the request goes, so no read from
        // before it is served, and again once the answer is back, whatever
        // it says, so a read that began while the write was out, and may
        // have seen the repository before it, is not served either.
        let wrote = if writes { cache::repo_of(path) } else { None };
        if writes {
            self.writes.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(repo) = &wrote {
            self.cache.wrote(repo);
        }
        let answer = self.http.exchange(req).await;
        if let Some(repo) = &wrote {
            self.cache.wrote(repo);
        }
        let answer = answer.map_err(|f| failed(&what, f))?;
        if let Some(owner) = owners.first() {
            let said = limit::said(&answer, budget, (self.clock)());
            let points = match said {
                limit::Said::Refused(_) => 0,
                _ if costed => meter::cost_of(&answer.body).unwrap_or(1),
                _ if answer.status == 304 => 0,
                _ => 1,
            };
            self.count(
                owner,
                budget,
                meter::who(token),
                &counted,
                meter::Use {
                    calls: 1,
                    points,
                    hits: u64::from(answer.status == 304),
                },
                meter::Headers::of(&answer.headers),
            );
            match said {
                limit::Said::Refused(until) => {
                    self.hold(&owners, budget, until);
                    return Err(format!("{what}: {}", limit::spent(until)));
                }
                limit::Said::Last(until) => self.hold(&owners, budget, until),
                limit::Said::Nothing => {}
            }
        }
        Ok(answer)
    }

    /// `repo`'s generation: it moves on with each write this client makes
    /// to the repository. A read kept with the generation it began under is
    /// served only while the generation is the same ([`cache`]).
    pub fn generation(&self, repo: &str) -> u64 {
        self.cache.generation(repo)
    }

    /// A write to `repo` made some other way than through this client: what
    /// is kept of it is not served again.
    pub fn wrote(&self, repo: &str) {
        self.cache.wrote(repo);
    }

    /// The read of `name` and `part` on `repo`, kept when it began under
    /// the repository's generation still current and younger than
    /// `max_age`. It is not counted: [`Client::served`] counts a kept read
    /// the caller used.
    pub fn kept(
        &self,
        repo: &str,
        name: &str,
        part: &str,
        max_age: std::time::Duration,
    ) -> Option<cache::Kept> {
        self.cache.get(repo, name, part, max_age)
    }

    /// Keeps `value`, the read of `name` and `part` on `repo` that began at
    /// `at` under `generation`, from [`Client::generation`] before it.
    pub fn keep(
        &self,
        repo: &str,
        name: &str,
        part: &str,
        generation: u64,
        at: std::time::Instant,
        value: Value,
    ) {
        self.cache.put(repo, name, part, generation, at, value);
    }

    /// Counts a kept read of `name` on `repo` the caller used: a hit, with
    /// no call and no cost.
    pub fn served(&self, repo: &str, name: &str) {
        if let Ok((owner, _)) = split_repo(repo) {
            self.count(
                owner,
                limit::Budget::Graphql,
                ("app".to_owned(), "the app"),
                &meter::counted_name(name),
                meter::Use {
                    calls: 0,
                    points: 0,
                    hits: 1,
                },
                None,
            );
        }
    }

    /// One GraphQL query on `repo` as [`Client::graphql`], served from what
    /// is kept while that is younger than `max_age` and nothing was written
    /// to the repository since it was read. Kept by its name and variables.
    pub async fn graphql_kept(
        &self,
        repo: &str,
        query: Value,
        name: &str,
        max_age: std::time::Duration,
    ) -> Result<std::sync::Arc<Value>, String> {
        let part = query["variables"].to_string();
        if let Some(k) = self.kept(repo, name, &part, max_age) {
            self.served(repo, name);
            return Ok(k.value);
        }
        let generation = self.generation(repo);
        let at = std::time::Instant::now();
        let data = self.graphql(repo, query, name).await?;
        self.keep(repo, name, &part, generation, at, data.clone());
        Ok(std::sync::Arc::new(data))
    }

    /// Counts what one request, or one read served without one, spent, and
    /// logs what the count says to.
    fn count(
        &self,
        owner: &str,
        budget: limit::Budget,
        who: (String, &'static str),
        name: &str,
        spent: meter::Use,
        headers: Option<meter::Headers>,
    ) {
        let lines = METER.lock().unwrap_or_else(|e| e.into_inner()).record_as(
            owner,
            budget,
            (&who.0, who.1),
            name,
            spent,
            headers,
            net::now(),
        );
        for line in lines {
            eprintln!("{}: {line}", self.http.agent);
        }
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

    /// Every item of a REST list on `repo` whose first page is `first` (with
    /// its own `?`), as the App, bounded by [`REST_PAGES_MAX`].
    pub async fn list(&self, repo: &str, first: &str, what: &str) -> Result<Vec<Value>, String> {
        let token = self.act_token(repo).await?;
        let mut out = Vec::new();
        let owner = split_repo(repo)?.0;
        for page in 1..=REST_PAGES_MAX {
            let url = format!("{}{first}&per_page=100&page={page}", self.api);
            // Asked with the ETag of the last answer: a 304 costs nothing,
            // and GitHub says by it that the list is as it was.
            let key = format!("{owner} {url}");
            let taggable = cache::taggable(&url);
            let last = taggable.then(|| self.cache.tag(&key)).flatten();
            let answer = self
                .exchange_api(
                    "",
                    Method::GET,
                    &url,
                    &token,
                    None,
                    last.as_ref().map(|(t, _)| t.as_str()),
                )
                .await?;
            let body = match (answer.status, last) {
                (304, Some((_, kept))) => kept,
                (200, _) => {
                    if taggable
                        && let Some(tag) = answer
                            .headers
                            .get(header::ETAG)
                            .and_then(|v| v.to_str().ok())
                    {
                        self.cache.put_tag(&key, tag, answer.body.clone());
                    }
                    answer.body
                }
                (status, _) => return Err(format!("GitHub answered {status} to the {what}")),
            };
            let items = parse(&body, what, |v| v.as_array().cloned())?;
            let last = items.len() < 100;
            out.extend(items);
            if last {
                return Ok(out);
            }
        }
        Err(format!("the {what} gave more than {REST_PAGES_MAX} pages"))
    }

    /// One GraphQL request on `repo` as the App, its `data` as GitHub
    /// answered it. `name` names it in a reason, which never holds the
    /// request.
    pub async fn graphql(&self, repo: &str, query: Value, name: &str) -> Result<Value, String> {
        self.graphql_answer(repo, query, name)
            .await
            .map_err(WriteFailure::into_reason)
    }

    /// One GraphQL mutation on `repo` as the App, as [`Client::graphql`],
    /// with a refusal told apart from a failure: see [`refusal`].
    pub async fn mutation(
        &self,
        repo: &str,
        query: Value,
        name: &str,
    ) -> Result<Value, WriteFailure> {
        self.graphql_answer(repo, query, name).await
    }

    async fn graphql_answer(
        &self,
        repo: &str,
        query: Value,
        name: &str,
    ) -> Result<Value, WriteFailure> {
        let token = self.act_token(repo).await.map_err(WriteFailure::Failed)?;
        // A read and a mutation both come through here.
        if query["query"]
            .as_str()
            .is_none_or(|q| q.trim_start().starts_with("mutation"))
        {
            self.writes.fetch_add(1, Ordering::Relaxed);
        }
        let mutation = query["query"]
            .as_str()
            .is_none_or(|q| q.trim_start().starts_with("mutation"));
        let url = format!("{}/graphql", self.api);
        let asked_cost = query["query"]
            .as_str()
            .is_some_and(|q| q.contains("rateLimit"));
        // As a REST write: before it goes, and again once its answer is back.
        if mutation {
            self.cache.wrote(repo);
        }
        let answered = self
            .ask_named(name, Method::POST, &url, &token, Some(query))
            .await;
        if mutation {
            self.cache.wrote(repo);
        }
        let (status, body) =
            answered.map_err(|e| WriteFailure::Failed(format!("the {name}: {e}")))?;
        if status != 200 {
            let why = format!("GitHub answered {status} to the {name}");
            return Err(if refusal(status, &Value::Null) {
                WriteFailure::Refused(why)
            } else {
                WriteFailure::Failed(why)
            });
        }
        let mut v: Value = serde_json::from_slice(&body).map_err(|_| {
            WriteFailure::Failed(format!("GitHub's answer to the {name} could not be read"))
        })?;
        if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
            let why = e["message"].as_str().unwrap_or("no message");
            let why = format!("the {name} failed: {why}");
            return Err(if refusal(status, &v) {
                WriteFailure::Refused(why)
            } else {
                WriteFailure::Failed(why)
            });
        }
        match v.get_mut("data").map(Value::take) {
            Some(mut d) if d.is_object() => {
                // The cost this client asked for is its own, not the caller's.
                if !asked_cost && let Some(m) = d.as_object_mut() {
                    m.remove("rateLimit");
                }
                Ok(d)
            }
            _ => Err(WriteFailure::Failed(format!("the {name} gave no data"))),
        }
    }
}

/// `what`'s reason for a request that got no whole answer.
fn failed(what: &str, f: Failure) -> String {
    match f {
        Failure::Unreached => format!("{what}: GitHub could not be reached"),
        Failure::BrokeOff => format!("{what}: GitHub's answer could not be read"),
        Failure::Late => format!("{what}: GitHub did not answer in time"),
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
