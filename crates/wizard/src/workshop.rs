//! The workshop, as the wizard asks it: trade a frame's code for a session, say
//! who a session is, read a factory's plugin skills, and file a ticket as that
//! person. The workshop holds the
//! person's token and writes to GitHub; the wizard never does.
//!
//! The workshop serves these routes only on the landing site, which it tells by
//! the `Host` header, so every call names the landing site's host while it
//! goes to the workshop's own address on this machine. Each carries the wizard's
//! key, which no error, log line or URL holds.

use std::fmt;
use std::time::Duration;

use bytes::Bytes;
use factory_api::{ChatHost, PluginSkills};
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request};
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use serde_json::{Value, json};

use crate::Secret;

/// Filing waits on GitHub through the workshop, so it gets more than a read.
const TIMEOUT: Duration = Duration::from_secs(60);
const ANSWER_MAX: usize = 1 << 20;
/// A turn waits this long for the factory's skills, then runs without them.
const SKILLS_WAIT: Duration = Duration::from_secs(10);
pub const KEY_HEADER: &str = "x-industry-wizard";
pub const SESSION_HEADER: &str = "x-industry-session";
/// The workshop refused a token ask with 401: the session it was asked with
/// has ended, or the key is wrong.
pub const SESSION_GONE: &str = "the workshop does not take the session";

/// What the workshop answered: its status and its JSON, or `{}`.
#[derive(Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub body: Value,
}

// The `token` route's body holds the read token: its Debug shows
// `Secret(..)` in its place, and the body itself stays the wire.
impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut body = self.body.clone();
        if let Some(t) = body.get_mut("token") {
            *t = Value::String("Secret(..)".to_owned());
        }
        f.debug_struct("Answer")
            .field("status", &self.status)
            .field("body", &body)
            .finish()
    }
}

/// What the workshop's `who` route answers of a person and a factory's
/// repository, typed (IND-G4a, tehas-obeya#329): the four fields the
/// wizard reads, as plain Rust types. The loose [`Answer::body`] stays
/// the wire: the loose reads take their fields from it as they did, and
/// this reads beside it. A standing field missing or of another shape
/// than the route writes is refused typed, exactly what the loose read
/// fails closed over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    /// The person's account, as answered: the wizard's loose gate
    /// lowercases it before using it as a store key, and a caller of
    /// [`Answer::standing`] does its own. Never empty: the wizard's read
    /// refuses an empty one, and so does this.
    pub login: String,
    pub can_read: bool,
    pub can_file: bool,
    /// One of the two words of [`wire::Visibility`], which the
    /// workshop's `who` route writes.
    pub visibility: wire::Visibility,
}

/// The read token as the workshop's `token` route answers it: the secret
/// and when it ends, in seconds, what [`Workshop::token`] reads.
/// `expires_at`, which the route answers beside them, is no field here:
/// the wizard never reads it, only has the body pass it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadToken {
    pub token: Secret,
    pub expires: u64,
}

/// The issue a filing opened, as the workshop's `file` route answers it
/// and [`Workshop::file`]'s press reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filed {
    pub number: u64,
    pub url: String,
}

impl Answer {
    /// The workshop's own sentence, when it gave one: a refusal's `title`
    /// (the one error shape, #2093), else its `error`, which is all a
    /// workshop writes until its own refusals move to the shape.
    pub fn error(&self) -> Option<&str> {
        self.body["title"]
            .as_str()
            .or_else(|| self.body["error"].as_str())
    }

    /// The standing the workshop's `who` route answered, typed. [`None`]
    /// for a body that is not one: a field missing, empty as a login, or
    /// of another shape than the route writes.
    pub fn standing(&self) -> Option<Standing> {
        let b = &self.body;
        Some(Standing {
            login: b["login"].as_str().filter(|l| !l.is_empty())?.to_owned(),
            can_read: b["can_read"].as_bool()?,
            can_file: b["can_file"].as_bool()?,
            visibility: wire::Visibility::of(b["visibility"].as_str()?)?,
        })
    }

    /// The read token the workshop answered, typed: what [`Workshop::token`]
    /// reads of the body, required the way it requires it.
    pub fn token(&self) -> Option<ReadToken> {
        let b = &self.body;
        Some(ReadToken {
            token: Secret::new(
                b["token"]
                    .as_str()
                    .filter(|t| !t.is_empty() && t.bytes().all(|c| c.is_ascii_graphic()))?,
            ),
            expires: b["expires"].as_u64()?,
        })
    }

    /// The issue a filing opened, typed. The press reads an issue's number
    /// only above zero, and the workshop answers the url it was given.
    /// Stricter than the press, which makes do with an empty url: a body
    /// without one answers [`None`].
    pub fn filed(&self) -> Option<Filed> {
        let b = &self.body;
        Some(Filed {
            number: b["number"].as_u64().filter(|n| *n > 0)?,
            url: b["url"].as_str()?.to_owned(),
        })
    }

    /// The session a take opened, when the workshop answered one.
    pub fn session(&self) -> Option<&str> {
        self.body["session"].as_str()
    }
}

pub struct Workshop {
    client: Client<net::Https, Full<Bytes>>,
    base: String,
    host: HeaderValue,
    /// The landing site's origin, where the frame's pop-up signs in.
    landing: String,
    key: Secret,
}

/// The host and port of an origin, as a `Host` header names it.
pub fn authority(origin: &str) -> Option<&str> {
    let (scheme, rest) = origin.split_once("://")?;
    (matches!(scheme, "http" | "https") && !rest.is_empty() && !rest.contains(['/', '?', '#', '@']))
        .then_some(rest)
}

impl Workshop {
    /// The workshop at `base` (`http://127.0.0.1:8490`), as the landing site at
    /// origin `landing` (`http://industry.example.org`), with the wizard's
    /// key.
    pub fn new(base: &str, landing: &str, key: Secret) -> Result<Workshop, String> {
        let host = authority(landing)
            .and_then(|a| HeaderValue::from_str(a).ok())
            .ok_or("the landing site is not an origin")?;
        Ok(Workshop {
            // The wizard's key rides on every call: plain http goes only
            // to a local address.
            client: Client::builder(TokioExecutor::new()).build(net::https()),
            base: base.trim_end_matches('/').to_owned(),
            host,
            landing: landing.to_owned(),
            key,
        })
    }

    /// The landing site's origin, as the config names it.
    pub fn landing(&self) -> &str {
        &self.landing
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        session: Option<&str>,
        body: Option<Value>,
    ) -> Result<Answer, String> {
        let unreachable = || "workshop could not be reached".to_owned();
        let mut key = HeaderValue::from_str(self.key.expose()).map_err(|_| unreachable())?;
        key.set_sensitive(true);
        let mut req = Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.base))
            .header(header::HOST, self.host.clone())
            .header(KEY_HEADER, key);
        if let Some(s) = session {
            let mut s = HeaderValue::from_str(s).map_err(|_| "the session is not one")?;
            s.set_sensitive(true);
            req = req.header(SESSION_HEADER, s);
        }
        let req = match body {
            Some(b) => req
                .header(header::CONTENT_TYPE, "application/json")
                .body(Full::new(Bytes::from(b.to_string()))),
            None => req.body(Full::new(Bytes::new())),
        }
        .map_err(|_| unreachable())?;
        let (status, bytes) = tokio::time::timeout(TIMEOUT, async {
            let res = self.client.request(req).await.map_err(|_| unreachable())?;
            let status = res.status().as_u16();
            let bytes = Limited::new(res.into_body(), ANSWER_MAX)
                .collect()
                .await
                .map_err(|_| unreachable())?
                .to_bytes();
            Ok::<_, String>((status, bytes))
        })
        .await
        .map_err(|_| "workshop did not answer in time".to_owned())??;
        let body = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
        Ok(Answer { status, body })
    }

    /// The session the frame's one-use code and verifier open.
    pub async fn take(&self, code: &str, verifier: &str) -> Result<Answer, String> {
        let body = json!({"code": code, "verifier": verifier});
        self.call(Method::POST, "/wizard/take", None, Some(body))
            .await
    }

    /// A token that reads `factory`'s repository and nothing else, and when
    /// it expires in seconds, asked with a person's `session`: the workshop
    /// mints none on the key alone. It mints it with the App's key, which the
    /// wizard never holds. The token is in the answer's body only. The error
    /// of a session the workshop no longer takes is [`SESSION_GONE`].
    pub async fn token(&self, factory: &str, session: &str) -> Result<(Secret, u64), String> {
        let body = json!({"factory": factory});
        let a = self
            .call(Method::POST, "/wizard/token", Some(session), Some(body))
            .await?;
        if a.status == 401 {
            return Err(SESSION_GONE.to_owned());
        }
        if a.status != 200 {
            return Err(format!("the workshop gave no token ({})", a.status));
        }
        let token = a.body["token"]
            .as_str()
            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()))
            .ok_or("the workshop's answer has no token")?;
        let expires = a.body["expires"]
            .as_u64()
            .ok_or("the workshop's answer does not say when the token expires")?;
        Ok((Secret::new(token), expires))
    }

    /// Who the session is, and what they may do on `factory`'s repository.
    pub async fn who(&self, session: &str, factory: &str) -> Result<Answer, String> {
        let path = format!("/wizard/who?factory={factory}");
        self.call(Method::GET, &path, Some(session), None).await
    }

    /// The plugin skills `factory`'s people granted the wizard. The same
    /// for every person, so no session goes with it.
    pub async fn skills(&self, factory: &str) -> Result<PluginSkills, String> {
        let path = format!("/wizard/skills?factory={factory}&chat=wizard");
        let a = tokio::time::timeout(SKILLS_WAIT, self.call(Method::GET, &path, None, None))
            .await
            .map_err(|_| "workshop did not answer in time".to_owned())??;
        if a.status != 200 {
            return Err(format!("the workshop gave no skills ({})", a.status));
        }
        let s: PluginSkills = serde_json::from_value(a.body)
            .map_err(|e| format!("the workshop's skills do not read: {e}"))?;
        if s.chat != ChatHost::Wizard.word() {
            return Err("the workshop's skills are another chat's".to_owned());
        }
        Ok(s)
    }

    /// Files the ticket as the session's person. The workshop files one issue per
    /// person and draft, however often it is asked.
    pub async fn file(
        &self,
        session: &str,
        factory: &str,
        draft: &str,
        title: &str,
        body: &str,
    ) -> Result<Answer, String> {
        let body = json!({"factory": factory, "draft": draft, "title": title, "body": body});
        self.call(Method::POST, "/wizard/file", Some(session), Some(body))
            .await
    }
}
