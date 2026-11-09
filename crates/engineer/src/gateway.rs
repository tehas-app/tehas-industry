//! The models, through industry's gateway under the engineer's own key,
//! `INDUSTRY_ENGINEER_GATEWAY_KEY` (spec, "Settings"), so its calls are
//! counted with the rest of the model traffic. One chat request per
//! question, no tools, the answer constrained to a JSON schema.

use std::future::Future;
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

/// The bound of one question. The replay measured about 9 s per run.
pub const TIMEOUT: Duration = Duration::from_secs(300);
/// The longest answer from the gateway read whole.
const ANSWER_MAX: usize = 1 << 20;

/// A model's answer, and the tokens the question cost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub text: String,
    pub tokens: u64,
}

/// A model the engineer asks. The tests give a fake.
pub trait Model {
    /// The model's name, as the settings and the gateway name it.
    fn name(&self) -> &str;
    /// The model's answer to `ask`, constrained to `schema`. An error is the
    /// gateway or the model not answering: the cycle waits for the next
    /// pass.
    fn ask(&self, ask: &str, schema: &Value) -> impl Future<Output = Result<Answer, String>>;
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

    async fn ask(&self, ask: &str, schema: &Value) -> Result<Answer, String> {
        let body = json!({
            "model": self.model,
            "temperature": 0,
            "messages": [{"role": "user", "content": ask}],
            "response_format": {
                "type": "json_schema",
                "json_schema": {"name": "answer", "strict": true, "schema": schema},
            },
        });
        let auth = HeaderValue::from_str(&format!("Bearer {}", self.key))
            .map_err(|_| "the gateway key is not a header value")?;
        let req = Request::builder()
            .method(Method::POST)
            .uri(&self.url)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, auth)
            .body(Full::new(Bytes::from(body.to_string())))
            .map_err(|e| format!("{}: {e}", self.model))?;
        let (status, bytes) = tokio::time::timeout(TIMEOUT, async {
            let res = self
                .client
                .request(req)
                .await
                .map_err(|e| format!("the gateway: {e}"))?;
            let status = res.status().as_u16();
            let bytes = Limited::new(res.into_body(), ANSWER_MAX)
                .collect()
                .await
                .map_err(|_| "the gateway's answer is too long or broke off".to_owned())?
                .to_bytes();
            Ok::<_, String>((status, bytes))
        })
        .await
        .map_err(|_| format!("{} gave no answer in {} s", self.model, TIMEOUT.as_secs()))??;
        if status != 200 {
            return Err(format!("the gateway answered {status} for {}", self.model));
        }
        let v: Value =
            serde_json::from_slice(&bytes).map_err(|_| "the gateway's answer is not JSON")?;
        let text = v["choices"][0]["message"]["content"]
            .as_str()
            .ok_or("the gateway's answer has no message")?
            .to_owned();
        // A server that reports no usage is counted at about four bytes a
        // token, so the day's limit still holds.
        let tokens = v["usage"]["total_tokens"]
            .as_u64()
            .unwrap_or(((ask.len() + text.len()) / 4) as u64);
        Ok(Answer { text, tokens })
    }
}
