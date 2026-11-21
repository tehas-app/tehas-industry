//! The workshop, as the wizard asks it: trade a frame's code for a session, say
//! who a session is, read a factory's plugin skills, and file a ticket as that
//! person. The workshop holds the
//! person's token and writes to GitHub; the wizard never does.
//!
//! The workshop serves these routes only on the landing site, which it tells by
//! the `Host` header, so every call names the landing site's host while it
//! goes to the workshop's own address on this machine. Each carries the wizard's
//! key, which no error, log line or URL holds.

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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub body: Value,
}

impl Answer {
    /// The workshop's own sentence, when it gave one.
    pub fn error(&self) -> Option<&str> {
        self.body["error"].as_str()
    }
}

pub struct Workshop {
    client: Client<web_kit::Https, Full<Bytes>>,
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
            client: Client::builder(TokioExecutor::new()).build(web_kit::https()),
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
        let mut key = HeaderValue::from_str(self.key.text()).map_err(|_| unreachable())?;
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
