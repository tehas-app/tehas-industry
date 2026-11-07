//! The GitHub App the wizard reads private repositories as, the way the
//! concierge holds its own: an ID, an installation and a private key in
//! Secrets. Its installation token lasts an hour and is minted again well
//! before, off any turn's path. It reads; filing is the workshop's.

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

use crate::Secret;

const API: &str = "https://api.github.com";
const AGENT: &str = "industry-wizard";
const TIMEOUT: Duration = Duration::from_secs(30);
/// What the wizard asks its tokens for. The App is the workshop's, which may
/// write; a token asked with this body can only read, whatever the App may.
pub const READ_ONLY: &[u8] =
    br#"{"permissions":{"contents":"read","issues":"read","metadata":"read"}}"#;
const ANSWER_MAX: usize = 64 << 10;
/// How often a token is minted. GitHub's last an hour.
pub const RENEW: Duration = Duration::from_secs(30 * 60);

pub struct App {
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    api: String,
    id: u64,
    installation: u64,
    pem: String,
}

impl App {
    pub fn new(id: u64, installation: u64, pem: String) -> App {
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_or_http()
            .enable_http1()
            .build();
        App {
            client: Client::builder(TokioExecutor::new()).build(https),
            api: API.to_owned(),
            id,
            installation,
            pem,
        }
    }

    /// The same App against another API root, such as a test's fake.
    pub fn with_api(mut self, api: &str) -> App {
        api.trim_end_matches('/').clone_into(&mut self.api);
        self
    }

    /// A new installation token. No error holds the key or a token.
    pub async fn mint(&self) -> Result<Secret, String> {
        let jwt = github_app::jwt(self.id, &self.pem, github_app::now())?;
        let mut auth = HeaderValue::from_str(&format!("Bearer {jwt}"))
            .map_err(|_| "the App's token could not be sent".to_owned())?;
        auth.set_sensitive(true);
        let req = Request::builder()
            .method(Method::POST)
            .uri(format!(
                "{}/app/installations/{}/access_tokens",
                self.api, self.installation
            ))
            .header(header::AUTHORIZATION, auth)
            .header(header::USER_AGENT, AGENT)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Full::new(Bytes::from_static(READ_ONLY)))
            .map_err(|_| "the token request could not be made".to_owned())?;
        let unreachable = || "GitHub could not be reached for the App's token".to_owned();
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
        .map_err(|_| unreachable())??;
        if status != 201 {
            return Err(format!(
                "GitHub did not give the App's installation token ({status})"
            ));
        }
        let v: Value = serde_json::from_slice(&bytes)
            .map_err(|_| "GitHub's answer with the token could not be read".to_owned())?;
        v["token"]
            .as_str()
            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()))
            .map(Secret::new)
            .ok_or_else(|| "GitHub's answer has no token".to_owned())
    }
}
