//! GitHub, read as a stranger reads it. `Anonymous` holds no token: the gate's
//! question is what a stranger can see, and a credential could see more. The
//! `_as` reads take a bearer for one call, for a caller that reads a private
//! repository (the ticket wizard); the plain reads never send one. No redirect is followed, so a request reaches
//! the one host it was built for.

use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Limited};
use hyper::header::{self, HeaderMap};
use hyper::{Method, Request};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use serde_json::{Value, json};

use crate::draft::encoded;
use crate::gate::Seen;

const API: &str = "https://api.github.com";
const AGENT: &str = "industry-concierge";
const ACCEPT: &str = "application/vnd.github+json";
const TIMEOUT: Duration = Duration::from_secs(20);
const ANSWER_MAX: usize = 16 << 20;
const BODY_CHARS: usize = 4000;
const COMMENT_CHARS: usize = 1000;
const COMMENTS: usize = 5;
const SEARCH_RESULTS: usize = 5;
const WORDS_MIN: usize = 2;
const WORDS_MAX: usize = 80;
/// How long to wait after a refusal that gives no time to wait for.
const WAIT_SECS: i64 = 60;
/// The anonymous allowance renews within the hour, so a later time is wrong.
const WAIT_MAX_SECS: i64 = 3600;

/// What is kept back from tool reads each hour for `factories` factories: the
/// gate's six rounds of each, and four for filings. A stranger's questions
/// must not be able to spend what closes the concierge when it is gone.
pub fn gate_reserve(factories: usize) -> i64 {
    i64::try_from(factories)
        .unwrap_or(i64::MAX / 6)
        .saturating_mul(6)
        .saturating_add(4)
}

/// Who a request to GitHub is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// The gate. It always asks: a wait of this service's own must not turn
    /// into not knowing.
    Gate,
    Read,
    /// A read from GitHub's other allowance, 10 searches a minute, whose
    /// figures say nothing of the 60 calls an hour.
    Search,
}

/// The words of a search, or None. What can remain is letters, digits and
/// single spaces, so no qualifier the model wrote survives. A slash parts two
/// words. Anything else just goes.
pub fn clean_words(s: &str) -> Option<String> {
    let kept: String = s
        .chars()
        .filter_map(|c| {
            if c.is_alphanumeric() {
                Some(c)
            } else if c.is_whitespace() || c == '/' {
                Some(' ')
            } else {
                None
            }
        })
        .collect();
    let words = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    (WORDS_MIN..=WORDS_MAX)
        .contains(&words.chars().count())
        .then_some(words)
}

/// The page size and page to ask, one request only, so that the last page of
/// `comments` comments holds the last five. The allowance is 60 calls an hour.
pub fn last_page(comments: u64) -> (u64, u64) {
    let per = (5..=100u64)
        .rev()
        .find(|p| comments <= *p || comments.is_multiple_of(*p) || comments % p >= COMMENTS as u64)
        .unwrap_or(100);
    (per, comments.div_ceil(per).max(1))
}

fn cut(s: &str, chars: usize) -> String {
    s.chars().take(chars).collect()
}

fn text_of(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn clock() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn number(headers: &HeaderMap, name: &str) -> Option<i64> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
}

/// When GitHub says its allowance renews, if it says.
fn renewal(headers: &HeaderMap, now: i64) -> Option<i64> {
    number(headers, "x-ratelimit-reset")
        .or_else(|| number(headers, "retry-after").map(|secs| now.saturating_add(secs)))
        .map(|until| until.min(now + WAIT_MAX_SECS))
}

/// When to ask again after a refusal, or with the reserve reached.
fn wait_until(headers: &HeaderMap, now: i64) -> i64 {
    renewal(headers, now).unwrap_or(now + WAIT_SECS)
}

/// `http://` to this machine: the only plain address a token may go to.
fn is_loopback(base: &str) -> bool {
    let Some(rest) = base.strip_prefix("http://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    // `user@host` sends the request to the host after the `@`, whatever
    // comes before it.
    if host.contains('@') {
        return false;
    }
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

pub struct Anonymous {
    http: Client<HttpsConnector<HttpConnector>, Empty<Bytes>>,
    base: String,
    /// Tool reads ask GitHub nothing before this time.
    wait: Mutex<i64>,
    /// What tool reads leave of the allowance.
    reserve: i64,
    /// When the allowance renews, if the gate's last question was refused and
    /// GitHub said.
    renews: Mutex<Option<i64>>,
}

impl Default for Anonymous {
    fn default() -> Anonymous {
        Anonymous::new()
    }
}

impl Anonymous {
    pub fn new() -> Anonymous {
        Anonymous::new_at(API)
    }

    /// The same, at another address: the tests' fake GitHub.
    pub fn new_at(base: &str) -> Anonymous {
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_or_http()
            .enable_http1()
            .build();
        Anonymous {
            http: Client::builder(TokioExecutor::new()).build(https),
            base: base.trim_end_matches('/').to_owned(),
            wait: Mutex::new(0),
            reserve: gate_reserve(1),
            renews: Mutex::new(None),
        }
    }

    /// The same, keeping the gate's reserve for `factories` factories.
    pub fn reserving(mut self, factories: usize) -> Anonymous {
        self.reserve = gate_reserve(factories);
        self
    }

    pub fn renews(&self) -> Option<i64> {
        *self.renews.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn waiting(&self) -> bool {
        clock() < *self.wait.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait_for(&self, until: i64) {
        let mut wait = self.wait.lock().unwrap_or_else(|e| e.into_inner());
        *wait = (*wait).max(until);
    }

    /// One GET: its status and body. An error when tool reads are being held
    /// back, or GitHub gave no whole answer. The error is this service's own
    /// words. With a bearer the call neither honours nor sets the anonymous
    /// wait and reserve: a token has its own allowance.
    async fn get(
        &self,
        target: &str,
        ask: Ask,
        bearer: Option<&str>,
    ) -> Result<(u16, Bytes), String> {
        if bearer.is_none() && ask != Ask::Gate && self.waiting() {
            return Err("GitHub's allowance has run out for now".to_owned());
        }
        let mut req = Request::builder()
            .method(Method::GET)
            .uri(format!("{}{target}", self.base))
            .header(header::USER_AGENT, AGENT)
            .header(header::ACCEPT, ACCEPT);
        if let Some(token) = bearer {
            // A token goes out over TLS, or to this machine in a test.
            if !(self.base.starts_with("https://") || is_loopback(&self.base)) {
                return Err("a token is not sent over plain http".to_owned());
            }
            req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let req = req
            .body(Empty::new())
            .map_err(|_| "GitHub could not be asked".to_owned())?;
        tokio::time::timeout(TIMEOUT, async {
            let res = self
                .http
                .request(req)
                .await
                .map_err(|_| "GitHub could not be reached".to_owned())?;
            let status = res.status().as_u16();
            if bearer.is_none() {
                let headers = res.headers();
                let at_reserve = ask != Ask::Search
                    && number(headers, "x-ratelimit-remaining").is_some_and(|n| n <= self.reserve);
                let refused = matches!(status, 403 | 429);
                if refused || at_reserve {
                    self.wait_for(wait_until(headers, clock()));
                }
                if ask == Ask::Gate {
                    let renews = refused.then(|| renewal(headers, clock())).flatten();
                    *self.renews.lock().unwrap_or_else(|e| e.into_inner()) = renews;
                }
            }
            let bytes = Limited::new(res.into_body(), ANSWER_MAX)
                .collect()
                .await
                .map_err(|_| "GitHub's answer broke off".to_owned())?
                .to_bytes();
            Ok((status, bytes))
        })
        .await
        .map_err(|_| "GitHub did not answer in time".to_owned())?
    }

    async fn read(&self, target: &str, ask: Ask, bearer: Option<&str>) -> Result<Value, String> {
        match self.get(target, ask, bearer).await? {
            (200, bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| "GitHub's answer did not read".to_owned()),
            _ => Err("GitHub did not give this".to_owned()),
        }
    }

    /// What a stranger sees of `repo`. Unknown unless GitHub said plainly, and
    /// a repository that is not plainly public is treated as private.
    pub async fn visibility(&self, repo: &str) -> Seen {
        let Ok((status, bytes)) = self.get(&format!("/repos/{repo}"), Ask::Gate, None).await else {
            return Seen::Unknown;
        };
        match status {
            404 => Seen::Private,
            200 => {
                let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
                    return Seen::Unknown;
                };
                match (v["private"].as_bool(), v.get("visibility")) {
                    (Some(false), None) => Seen::Public,
                    (Some(false), Some(said)) if said == "public" => Seen::Public,
                    (Some(_), _) => Seen::Private,
                    (None, _) => Seen::Unknown,
                }
            }
            _ => Seen::Unknown,
        }
    }

    /// Issue or pull request `n`, cut. An issue that is not there is an
    /// answer, not a failure: `exists` is false.
    pub async fn issue(&self, repo: &str, n: u64) -> Result<Value, String> {
        self.issue_as(repo, n, None).await
    }

    /// The same, as the holder of `bearer` when one is given.
    pub async fn issue_as(
        &self,
        repo: &str,
        n: u64,
        bearer: Option<&str>,
    ) -> Result<Value, String> {
        let (status, bytes) = self
            .get(&format!("/repos/{repo}/issues/{n}"), Ask::Read, bearer)
            .await?;
        if matches!(status, 404 | 410) {
            return Ok(json!({"number": n, "exists": false, "note": "no such issue"}));
        }
        if status != 200 {
            return Err("GitHub did not give this".to_owned());
        }
        let issue: Value = serde_json::from_slice(&bytes)
            .map_err(|_| "GitHub's answer did not read".to_owned())?;
        let labels: Vec<&str> = issue["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|l| text_of(&l["name"]))
            .collect();
        let comments = match issue["comments"].as_u64() {
            Some(0) => Vec::new(),
            count => self.comments(repo, n, count.unwrap_or(1), bearer).await?,
        };
        Ok(json!({
            "number": n,
            "exists": true,
            "title": text_of(&issue["title"]),
            "state": text_of(&issue["state"]),
            "labels": labels,
            "body": cut(text_of(&issue["body"]), BODY_CHARS),
            "comments": comments,
            "pull_request": issue.get("pull_request").is_some(),
        }))
    }

    async fn comments(
        &self,
        repo: &str,
        n: u64,
        count: u64,
        bearer: Option<&str>,
    ) -> Result<Vec<Value>, String> {
        let (per, page) = last_page(count);
        let list = self
            .read(
                &format!("/repos/{repo}/issues/{n}/comments?per_page={per}&page={page}"),
                Ask::Read,
                bearer,
            )
            .await?;
        let list = list.as_array().map_or(&[][..], Vec::as_slice);
        Ok(list[list.len().saturating_sub(COMMENTS)..]
            .iter()
            .map(|c| {
                json!({
                    "author": text_of(&c["user"]["login"]),
                    "at": text_of(&c["created_at"]),
                    "text": cut(text_of(&c["body"]), COMMENT_CHARS),
                })
            })
            .collect())
    }

    /// At most five issues of `repo` with `words`. The query is built here,
    /// so it names one repository whatever `words` held.
    pub async fn search(&self, repo: &str, words: &str) -> Result<Value, String> {
        self.search_as(repo, words, None).await
    }

    /// The same, as the holder of `bearer` when one is given.
    pub async fn search_as(
        &self,
        repo: &str,
        words: &str,
        bearer: Option<&str>,
    ) -> Result<Value, String> {
        let words = clean_words(words).ok_or("those words cannot be searched")?;
        let query = encoded(&format!("repo:{repo} is:issue {words}"));
        let found = self
            .read(
                &format!("/search/issues?q={query}&per_page={SEARCH_RESULTS}"),
                Ask::Search,
                bearer,
            )
            .await?;
        let results: Vec<Value> = found["items"]
            .as_array()
            .into_iter()
            .flatten()
            .take(SEARCH_RESULTS)
            .map(|i| {
                json!({
                    "number": i["number"],
                    "title": text_of(&i["title"]),
                    "state": text_of(&i["state"]),
                })
            })
            .collect();
        Ok(json!({"results": results}))
    }
}
