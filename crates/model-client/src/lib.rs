//! The one client of industry's model gateway. A caller asks under its own
//! key, so its calls are counted with the rest of the model traffic.
//!
//! [`chat`] is a conversation with tools, for the bots a visitor or a person
//! talks to. [`prompt`] is one question answered with text, for the services
//! that read what they are given and decide.
//!
//! The key goes in one header, marked sensitive, and in no error.

use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use serde_json::Value;

pub mod chat;
pub mod prompt;

pub use chat::{Answer, CALLS_KEPT, Call, Failure, Model, USAGE_MISSING};
pub use prompt::{Prompt, Reply};

/// How long a question waits unless the caller sets its own bound.
pub const TIMEOUT: Duration = Duration::from_secs(120);
/// The longest answer read whole unless the caller sets its own.
pub const ANSWER_MAX: usize = 1 << 20;

pub struct Gateway {
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    url: String,
    key: String,
    model: String,
    timeout: Duration,
    answer_max: usize,
}

/// Why a request got no answer to read.
#[derive(Debug)]
enum Error {
    /// The key cannot be a header value.
    Key,
    /// The request could not be made or sent. The words are hyper's.
    Send(String),
    /// The gateway answered with this status.
    Status(u16),
    /// No answer within the bound.
    Timeout,
}

impl Gateway {
    /// The gateway at `url`, pool `pool`, as the caller whose key is `key`.
    pub fn new(url: &str, pool: &str, key: String, model: &str) -> Gateway {
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_or_http()
            .enable_http1()
            .build();
        Gateway {
            client: Client::builder(TokioExecutor::new()).build(https),
            url: format!("{}/{pool}/v1/chat/completions", url.trim_end_matches('/')),
            key,
            model: model.to_owned(),
            timeout: TIMEOUT,
            answer_max: ANSWER_MAX,
        }
    }

    /// The same with another bound on one question.
    pub fn timeout(mut self, timeout: Duration) -> Gateway {
        self.timeout = timeout;
        self
    }

    /// The same with another bound on the answer's size.
    pub fn answer_max(mut self, bytes: usize) -> Gateway {
        self.answer_max = bytes;
        self
    }

    /// The model's name, as the settings and the gateway name it.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// `body` posted to the pool. A 200's body, or `None` when it was too
    /// long or broke off: the model ran, and what to make of that is the
    /// caller's.
    async fn post(&self, body: &Value) -> Result<Option<Bytes>, Error> {
        let mut auth =
            HeaderValue::from_str(&format!("Bearer {}", self.key)).map_err(|_| Error::Key)?;
        auth.set_sensitive(true);
        let req = Request::builder()
            .method(Method::POST)
            .uri(&self.url)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, auth)
            .body(Full::new(Bytes::from(body.to_string())))
            .map_err(|e| Error::Send(e.to_string()))?;
        tokio::time::timeout(self.timeout, async {
            let res = self
                .client
                .request(req)
                .await
                .map_err(|e| Error::Send(e.to_string()))?;
            let status = res.status().as_u16();
            if status != 200 {
                return Err(Error::Status(status));
            }
            let bytes = Limited::new(res.into_body(), self.answer_max)
                .collect()
                .await;
            Ok(bytes.ok().map(|b| b.to_bytes()))
        })
        .await
        .map_err(|_| Error::Timeout)?
    }
}
