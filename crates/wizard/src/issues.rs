//! A project's issues, read with GET only.
//!
//! A public repository is read as a stranger reads it, through
//! `concierge::github::Anonymous`. A private one is read with an App
//! installation token the caller hands in, on the same paths.

use std::time::Duration;

use bytes::Bytes;
use concierge::github::{Anonymous, clean_words};
use http_body_util::{BodyExt, Empty, Limited};
use hyper::header;
use hyper::{Method, Request};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use serde_json::{Value, json};

use crate::{Secret, valid_repo};

const API: &str = "https://api.github.com";
const TIMEOUT: Duration = Duration::from_secs(20);
const ANSWER_MAX: usize = 4 << 20;
const BODY_CHARS: usize = 4000;
const RESULTS: usize = 5;

pub struct Issues {
    anon: Anonymous,
    http: Client<HttpsConnector<HttpConnector>, Empty<Bytes>>,
    base: String,
}

impl Default for Issues {
    fn default() -> Issues {
        Issues::at(API)
    }
}

impl Issues {
    /// Another address: the tests' fake GitHub.
    pub fn at(base: &str) -> Issues {
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_or_http()
            .enable_http1()
            .build();
        Issues {
            anon: Anonymous::new_at(base),
            http: Client::builder(TokioExecutor::new()).build(https),
            base: base.trim_end_matches('/').to_owned(),
        }
    }

    /// At most five issues of `repo` with `words`: number, title, state.
    /// With a token the repository is read as the App, without one as a
    /// stranger.
    pub async fn search(
        &self,
        repo: &str,
        words: &str,
        token: Option<&Secret>,
    ) -> Result<Value, String> {
        check(repo)?;
        let Some(token) = token else {
            return self.anon.search(repo, words).await;
        };
        let words = clean_words(words).ok_or("those words cannot be searched")?;
        let query = encoded(&format!("repo:{repo} is:issue {words}"));
        let found = self
            .as_app(
                &format!("/search/issues?q={query}&per_page={RESULTS}"),
                token,
            )
            .await?
            .ok_or("GitHub did not give this")?;
        let results: Vec<Value> = found["items"]
            .as_array()
            .into_iter()
            .flatten()
            .take(RESULTS)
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

    /// Issue or pull request `number`. One that is not there is an answer
    /// (`exists` false), not a failure. A private repository's issue comes
    /// without its comments.
    pub async fn get(
        &self,
        repo: &str,
        number: u64,
        token: Option<&Secret>,
    ) -> Result<Value, String> {
        check(repo)?;
        let Some(token) = token else {
            return self.anon.issue(repo, number).await;
        };
        let Some(issue) = self
            .as_app(&format!("/repos/{repo}/issues/{number}"), token)
            .await?
        else {
            return Ok(json!({"number": number, "exists": false, "note": "no such issue"}));
        };
        let labels: Vec<&str> = issue["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|l| text_of(&l["name"]))
            .collect();
        Ok(json!({
            "number": number,
            "exists": true,
            "title": text_of(&issue["title"]),
            "state": text_of(&issue["state"]),
            "labels": labels,
            "body": text_of(&issue["body"]).chars().take(BODY_CHARS).collect::<String>(),
            "pull_request": issue.get("pull_request").is_some(),
        }))
    }

    /// One GET as the App. None when GitHub says the thing is not there.
    async fn as_app(&self, target: &str, token: &Secret) -> Result<Option<Value>, String> {
        let req = Request::builder()
            .method(Method::GET)
            .uri(format!("{}{target}", self.base))
            .header(header::USER_AGENT, "industry-wizard")
            .header(header::ACCEPT, "application/vnd.github+json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token.text()))
            .body(Empty::new())
            .map_err(|_| "GitHub could not be asked".to_owned())?;
        tokio::time::timeout(TIMEOUT, async {
            let res = self
                .http
                .request(req)
                .await
                .map_err(|_| "GitHub could not be reached".to_owned())?;
            let status = res.status().as_u16();
            let bytes = Limited::new(res.into_body(), ANSWER_MAX)
                .collect()
                .await
                .map_err(|_| "GitHub's answer broke off".to_owned())?
                .to_bytes();
            match status {
                200 => serde_json::from_slice(&bytes)
                    .map(Some)
                    .map_err(|_| "GitHub's answer did not read".to_owned()),
                404 | 410 => Ok(None),
                _ => Err("GitHub did not give this".to_owned()),
            }
        })
        .await
        .map_err(|_| "GitHub did not answer in time".to_owned())?
    }
}

fn check(repo: &str) -> Result<(), String> {
    if valid_repo(repo) {
        Ok(())
    } else {
        Err("the repository name is not allowed".to_owned())
    }
}

fn text_of(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn encoded(text: &str) -> String {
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
