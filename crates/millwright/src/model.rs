//! The model, through industry's gateway under millwright's own key (spec,
//! "Why in industry"). One chat request, no tools: the model reads what it
//! is given and answers with text, so it has no token, repository or
//! network.

use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use serde_json::{Value, json};

/// The model's bound. A run decides at most a handful of issues.
pub const TIMEOUT: Duration = Duration::from_secs(1800);
/// The longest answer from the model read whole.
const MODEL_ANSWER_MAX: usize = 4 << 20;

pub trait Model {
    /// The model's name, for the comment.
    fn name(&self) -> &str;
    /// The model's answer to `ask`, as text.
    fn ask(&self, ask: &str) -> impl std::future::Future<Output = Result<String, String>>;
}

pub struct Gateway {
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    url: String,
    key: String,
    model: String,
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
        }
    }
}

impl Model for Gateway {
    fn name(&self) -> &str {
        &self.model
    }

    async fn ask(&self, ask: &str) -> Result<String, String> {
        let body = json!({
            "model": self.model,
            "temperature": 0,
            "messages": [{"role": "user", "content": ask}],
        });
        let auth = HeaderValue::from_str(&format!("Bearer {}", self.key))
            .map_err(|_| "the gateway key is not a header value")?;
        let req = Request::builder()
            .method(Method::POST)
            .uri(&self.url)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, auth)
            .body(Full::new(Bytes::from(body.to_string())))
            .map_err(|e| format!("the model: {e}"))?;
        let res = tokio::time::timeout(TIMEOUT, async {
            let res = self
                .client
                .request(req)
                .await
                .map_err(|e| format!("the gateway: {e}"))?;
            let status = res.status().as_u16();
            let bytes = Limited::new(res.into_body(), MODEL_ANSWER_MAX)
                .collect()
                .await
                .map_err(|_| "the gateway's answer is too long or broke off".to_owned())?
                .to_bytes();
            Ok::<_, String>((status, bytes))
        })
        .await
        .map_err(|_| {
            format!(
                "the model gave no answer in {} minutes",
                TIMEOUT.as_secs() / 60
            )
        })??;
        let (status, bytes) = res;
        if status != 200 {
            return Err(format!("the gateway answered {status}"));
        }
        let v: Value =
            serde_json::from_slice(&bytes).map_err(|_| "the gateway's answer is not JSON")?;
        v["choices"][0]["message"]["content"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "the gateway's answer has no message".to_owned())
    }
}

/// The JSON object in a model's text: the model may wrap it in a fence or
/// a sentence.
pub fn object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    (start < end).then(|| &text[start..=end])
}
