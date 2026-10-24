//! GitHub, as the proxy asks it: the OAuth app for who the visitor is, and
//! the bot (a user's token, or an app's installation token) for what they
//! may read. No token is logged.

use std::sync::Mutex;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;

use crate::access::{self, GitHub, Permission, Unreachable};
use crate::secrets::{Bot, Secret};
use crate::util::encode;

const API: &str = "https://api.github.com";
pub const AUTHORIZE: &str = "https://github.com/login/oauth/authorize";
const ACCESS_TOKEN: &str = "https://github.com/login/oauth/access_token";
const TIMEOUT: Duration = Duration::from_secs(10);
const ANSWER_MAX: usize = 1 << 20;
const AGENT: &str = "tehas-industry-front";

/// A GitHub login: letters, digits and single hyphens, up to 39.
pub fn is_login(s: &str) -> bool {
    (1..=39).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !s.starts_with('-')
}

pub struct Api {
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    client_id: String,
    client_secret: Secret,
    bot: Bot,
    /// The app's installation token and when it was made.
    made: Mutex<Option<(Secret, u64)>>,
    redirect_uri: String,
}

impl Api {
    pub fn new(client_id: &str, client_secret: Secret, bot: Bot, redirect_uri: &str) -> Api {
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_only()
            .enable_http1()
            .build();
        Api {
            client: Client::builder(TokioExecutor::new()).build(https),
            client_id: client_id.to_owned(),
            client_secret,
            bot,
            made: Mutex::new(None),
            redirect_uri: redirect_uri.to_owned(),
        }
    }

    /// The bot's token: the user's, or an installation token of the app,
    /// made again when the one in hand is no longer fresh.
    async fn bot_token(&self) -> Result<String, Unreachable> {
        let app = match &self.bot {
            Bot::Token(t) => return Ok(t.expose().to_owned()),
            Bot::App(app) => app,
        };
        let now = github_app::now();
        if let Some((t, made)) = &*self.made.lock().map_err(|_| Unreachable)?
            && access::fresh(*made, now)
        {
            return Ok(t.expose().to_owned());
        }
        let jwt = github_app::jwt(app.id, &app.pem, now).map_err(|_| Unreachable)?;
        let url = format!("{API}/app/installations/{}/access_tokens", app.installation);
        let (status, body) = self.ask(Method::POST, &url, &jwt, None).await?;
        let token = access::installation_token_from(status, &body)?;
        *self.made.lock().map_err(|_| Unreachable)? = Some((Secret::new(&token), now));
        Ok(token)
    }

    async fn ask(
        &self,
        method: Method,
        url: &str,
        token: &str,
        body: Option<String>,
    ) -> Result<(u16, Bytes), Unreachable> {
        let mut req = Request::builder()
            .method(method)
            .uri(url)
            .header(header::USER_AGENT, AGENT)
            .header(header::ACCEPT, "application/json");
        if !token.is_empty() {
            let v = HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| Unreachable)?;
            req = req.header(header::AUTHORIZATION, v);
        }
        if body.is_some() {
            req = req.header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        }
        let req = req
            .body(Full::new(Bytes::from(body.unwrap_or_default())))
            .map_err(|_| Unreachable)?;
        let answer = async {
            let resp = self.client.request(req).await.map_err(|_| Unreachable)?;
            let status = resp.status().as_u16();
            let body = Limited::new(resp.into_body(), ANSWER_MAX)
                .collect()
                .await
                .map_err(|_| Unreachable)?
                .to_bytes();
            Ok((status, body))
        };
        tokio::time::timeout(TIMEOUT, answer)
            .await
            .map_err(|_| Unreachable)?
    }
}

impl GitHub for Api {
    async fn permission(&self, repo: &str, login: &str) -> Result<Permission, Unreachable> {
        if !is_login(login) {
            return Ok(Permission::None);
        }
        let url = format!("{API}/repos/{repo}/collaborators/{login}/permission");
        let token = self.bot_token().await?;
        let (status, body) = self.ask(Method::GET, &url, &token, None).await?;
        access::permission_from(status, &body)
    }

    async fn private(&self, repo: &str) -> Result<bool, Unreachable> {
        let url = format!("{API}/repos/{repo}");
        let token = self.bot_token().await?;
        let (status, body) = self.ask(Method::GET, &url, &token, None).await?;
        access::private_from(status, &body)
    }

    async fn sign_in(&self, code: &str) -> Result<String, String> {
        let form = format!(
            "client_id={}&client_secret={}&code={}&redirect_uri={}",
            encode(&self.client_id),
            encode(self.client_secret.expose()),
            encode(code),
            encode(&self.redirect_uri)
        );
        let (status, body) = self
            .ask(Method::POST, ACCESS_TOKEN, "", Some(form))
            .await
            .map_err(|_| "GitHub could not be reached".to_owned())?;
        let v: serde_json::Value = serde_json::from_slice(&body)
            .map_err(|_| format!("GitHub's answer to the code ({status}) could not be read"))?;
        let Some(token) = v.get("access_token").and_then(|t| t.as_str()) else {
            // GitHub's error names are fixed words, not secrets.
            let why = v
                .get("error")
                .and_then(|e| e.as_str())
                .unwrap_or("no token");
            return Err(format!("GitHub refused the code: {why}"));
        };
        let token = Secret::new(token);
        let (status, body) = self
            .ask(Method::GET, &format!("{API}/user"), token.expose(), None)
            .await
            .map_err(|_| "GitHub could not be reached".to_owned())?;
        if status != 200 {
            return Err(format!("GitHub did not say who signed in ({status})"));
        }
        let v: serde_json::Value = serde_json::from_slice(&body)
            .map_err(|_| "GitHub's answer about the account could not be read".to_owned())?;
        match v.get("login").and_then(|l| l.as_str()) {
            Some(login) if is_login(login) => Ok(login.to_owned()),
            _ => Err("GitHub's answer has no login".to_owned()),
        }
    }
}
