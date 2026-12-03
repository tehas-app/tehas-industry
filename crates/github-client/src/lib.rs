//! Industry's GitHub adapter: tehas's ports answered for GitHub
//! ([`ports`]), the one way industry's programs reach GitHub. Beside the
//! ports: the App's key and token words ([`app`], with the App's setup on
//! GitHub, which is not a port), how a spent rate limit is said
//! ([`limit`]), the stranger's reader the ticket wizard keeps until 2.1
//! ([`anonymous::Anonymous`]), and, for the workspace's
//! tests, the fake GitHub ([`fake`], behind its feature). [`Http`] is the
//! transport under all of them: TLS, no redirect followed but a
//! download's, every answer bounded in time and size, and no credential of
//! its own. The key and every token stay out of every error and log line
//! (AGENTS.md rule 5).
//!
//! The App's own client of 1.x (`Client`), its cache, its releases' and one
//! repository's reads went at I4 slice 23, when nothing called them: the
//! ports read and write all of it.

use std::fmt;
use std::time::Duration;

pub(crate) use bytes::Bytes;
pub(crate) use http_body_util::Full;
use http_body_util::{BodyExt, Limited};
pub(crate) use hyper::Method;
pub(crate) use hyper::Request;
use hyper::header;
pub(crate) use hyper::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use hyper_util::rt::TokioExecutor;

pub use app::App;
pub(crate) use app::Scope;

pub mod anonymous;
pub mod app;
// The fake GitHub of the workspace's tests, behind the `fake` feature that
// only dev-dependencies turn on (I4 slice 23, moved from the testing crate).
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod limit;
pub(crate) mod meter;
pub mod ports;
// The App's setup (slice 22b): adapter setup, not a port, named through
// `app`.
mod setup;
#[cfg(test)]
mod tests;

/// GitHub's API root.
pub const API: &str = "https://api.github.com";
const TIMEOUT: Duration = Duration::from_secs(20);
const ANSWER_MAX: usize = 16 << 20;
/// The longest one download through the ports may take, as long as 1.x's.
const DOWNLOAD_TIME: Duration = Duration::from_secs(15 * 60);
/// `text` as one part of a URL's query.
pub(crate) fn encoded(text: &str) -> String {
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

/// The repository path of a GitHub remote, as `git remote get-url` prints
/// it, before any validation: what follows one of GitHub's five own
/// prefixes, `git@github.com:`, `ssh://git@github.com/`,
/// `ssh://git@ssh.github.com:443/` and `ssh://git@ssh.github.com/` (the
/// forms GitHub documents for SSH over HTTPS) and `https://github.com/`.
/// None for any other remote. The path keeps a trailing slash and a
/// `.git` as they came; the caller trims them and validates the halves
/// with [`split_repo`] or its own rule.
pub fn remote_repo_path(remote: &str) -> Option<&str> {
    remote
        .strip_prefix("git@github.com:")
        .or_else(|| remote.strip_prefix("ssh://git@github.com/"))
        .or_else(|| remote.strip_prefix("ssh://git@ssh.github.com:443/"))
        .or_else(|| remote.strip_prefix("ssh://git@ssh.github.com/"))
        .or_else(|| remote.strip_prefix("https://github.com/"))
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
pub(crate) struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Bytes,
}

/// Why a request got no whole answer. It names no URL and no header, so a
/// caller words it in its own reasons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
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
pub(crate) struct Http {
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
pub(crate) fn exchange_blocking(
    agent: &'static str,
    req: Request<Full<Bytes>>,
) -> Result<Answer, Failure> {
    blocking(async { Http::new(agent).exchange(req).await }).unwrap_or(Err(Failure::Unreached))
}

/// Runs `work` to its end, for a program that is not async: on a thread and a
/// runtime of its own, so it may be called from inside another runtime too.
/// Nothing is kept between calls, so a connection never outlives the runtime
/// it was made on. None when no runtime could be made or `work` panicked.
/// Public for `provision::downloads::fetch`, which must run its GET the
/// same way: from a `#[tokio::main]` program, where building a runtime of
/// one's own panics.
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
