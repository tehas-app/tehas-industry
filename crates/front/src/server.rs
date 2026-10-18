//! The proxy itself: the sign-in service at `login.<domain>`, and each
//! factory's names, through the login unless the factory is public, to its
//! machine.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Empty, Full, Limited};
use hyper::body::Incoming;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioIo};
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use settings::{Exposed, LOGIN_NAME};
use tokio::net::TcpListener;

use crate::access::{self, Cache, GitHub, Verdict};
use crate::cookie;
use crate::github::AUTHORIZE;
use crate::health;
use crate::machine::{Kept, Machines};
use crate::route::{EdgeName, Route, host_name, route};
use crate::session::Sessions;
use crate::token;
use crate::util::{encode, html, is_local_path, param, same};

type Out = BoxBody<Bytes, hyper::Error>;
/// The seconds since the epoch. A function, so tests can move the clock.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// Where the proxy finishes a sign-in on a factory's name.
pub const SIGNIN_PATH: &str = "/_industry/signin";
const FORM_MAX: usize = 4096;
const HEALTH_TIMEOUT: Duration = Duration::from_secs(5);
const HEALTH_MAX: usize = 64 << 10;

/// The ports tehas publishes on a factory's machine: the docs server
/// (dashboard) and the edge router (tehas `host/edge/`).
pub const DASHBOARD_PORT: u16 = 8080;
pub const EDGE_PORT: u16 = 8081;

pub struct Options {
    pub domain: String,
    pub client_id: String,
    pub factories: BTreeMap<String, Exposed>,
    pub dashboard_port: u16,
    pub edge_port: u16,
    pub clock: Clock,
}

pub struct Front<G, M> {
    options: Options,
    github: G,
    machines: M,
    key: hmac::Key,
    random: SystemRandom,
    sessions: Mutex<Sessions>,
    cache: Mutex<Cache>,
    kept: Mutex<Kept>,
    client: Client<HttpConnector, Out>,
}

impl<G: GitHub + 'static, M: Machines + 'static> Front<G, M> {
    /// The proxy, with a new key for the Protolab tokens: tokens made
    /// before a restart stop working, as the sessions do.
    pub fn new(options: Options, github: G, machines: M) -> Result<Arc<Self>, String> {
        let random = SystemRandom::new();
        let key = hmac::Key::generate(hmac::HMAC_SHA256, &random)
            .map_err(|_| "no random key could be made".to_owned())?;
        let mut http = HttpConnector::new();
        http.set_connect_timeout(Some(Duration::from_secs(5)));
        Ok(Arc::new(Front {
            options,
            github,
            machines,
            key,
            random,
            sessions: Mutex::new(Sessions::default()),
            cache: Mutex::new(Cache::default()),
            kept: Mutex::new(Kept::default()),
            client: Client::builder(TokioExecutor::new()).build(http),
        }))
    }

    /// Answer connections on `listener` for ever.
    pub async fn serve(self: Arc<Self>, listener: TcpListener) {
        loop {
            let (stream, _) = match listener.accept().await {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("accept: {e}");
                    continue;
                }
            };
            let front = Arc::clone(&self);
            tokio::spawn(async move {
                let service = hyper::service::service_fn(move |req| Arc::clone(&front).handle(req));
                // A connection the visitor dropped is not the proxy's error.
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    }

    fn now(&self) -> i64 {
        (self.options.clock)()
    }

    /// A new id: 32 random bytes in hex.
    fn id(&self) -> Option<String> {
        let mut b = [0u8; 32];
        self.random.fill(&mut b).ok()?;
        Some(crate::util::hex(&b))
    }

    pub async fn handle(
        self: Arc<Self>,
        req: Request<Incoming>,
    ) -> Result<Response<Out>, Infallible> {
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .map(host_name)
            .unwrap_or_default();
        let now = self.now();
        let r = route(&host, &self.options.domain, &self.options.factories);
        Ok(match r {
            Route::Unknown => page(StatusCode::NOT_FOUND, "No such address."),
            Route::Login => self.login_service(req, now).await,
            Route::Dashboard { project } => self.factory(req, &host, &project, None, now).await,
            Route::Edge { project, name } => {
                self.factory(req, &host, &project, Some(name), now).await
            }
        })
    }

    // --- A factory's names ---------------------------------------------------

    async fn factory(
        &self,
        req: Request<Incoming>,
        host: &str,
        project: &str,
        edge: Option<EdgeName>,
        now: i64,
    ) -> Response<Out> {
        let Some(exposed) = self.options.factories.get(project) else {
            return page(StatusCode::NOT_FOUND, "No such address.");
        };
        let port = match edge {
            None => self.options.dashboard_port,
            Some(_) => self.options.edge_port,
        };
        if exposed.public {
            return self.forward(req, host, project, port, None).await;
        }
        let path = req.uri().path().to_owned();
        let query = req
            .uri()
            .query()
            .map(|q| format!("?{q}"))
            .unwrap_or_default();
        if edge.is_none() && (path == "/health" || path == "/healthz") {
            return self.health(host, project).await;
        }
        if path == SIGNIN_PATH {
            return self.finish_signin(&req, host, now);
        }

        // A Protolab ticket's files, by their signed path.
        let mut wanted = path.clone();
        if let Some(EdgeName::Ticket(n)) = edge
            && let Some((tok, rest)) = token::split(&path)
        {
            if token::verify(&self.key, tok, project, n, now) {
                if rest.is_empty() {
                    return redirect(&format!("/t/{tok}/{query}"), None);
                }
                return self.forward(req, host, project, port, Some(rest)).await;
            }
            wanted = if rest.is_empty() {
                "/".into()
            } else {
                rest.into()
            };
        }

        let ids = cookie::values(
            req.headers()
                .get_all(header::COOKIE)
                .iter()
                .filter_map(|v| v.to_str().ok()),
            cookie::SESSION,
        );
        let login = {
            let sessions = self.sessions.lock().expect("sessions lock");
            ids.iter()
                .find_map(|id| sessions.name(id, host, now).map(str::to_owned))
        };
        let Some(login) = login else {
            return self.to_login(req.method(), host, &format!("{wanted}{query}"));
        };
        match access::check(&self.github, &self.cache, &exposed.repo, &login, now).await {
            Verdict::Allowed => {}
            Verdict::Denied => {
                eprintln!("refused {login} at {project}: cannot read {}", exposed.repo);
                return page(
                    StatusCode::FORBIDDEN,
                    &format!(
                        "The GitHub account {login} cannot read {}, so this page is not shown to it.",
                        exposed.repo
                    ),
                );
            }
            Verdict::Unknown => {
                eprintln!("refused {login} at {project}: GitHub could not tell");
                return page(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "GitHub could not be asked whether your account may read this project. Try again in a minute.",
                );
            }
        }
        if let Some(EdgeName::Ticket(n)) = edge {
            let tok = token::sign(&self.key, project, n, now + token::LIFE);
            return redirect(&format!("/t/{tok}{wanted}{query}"), None);
        }
        self.forward(req, host, project, port, None).await
    }

    /// Off to the sign-in service, which sends the visitor back here.
    fn to_login(&self, method: &Method, host: &str, path_and_query: &str) -> Response<Out> {
        if method != Method::GET && method != Method::HEAD {
            return page(
                StatusCode::UNAUTHORIZED,
                "Sign in first: open this project's page in the browser.",
            );
        }
        let to = format!("https://{host}{path_and_query}");
        redirect(
            &format!(
                "https://{LOGIN_NAME}.{}/start?to={}",
                self.options.domain,
                encode(&to)
            ),
            None,
        )
    }

    /// `/_industry/signin?code=..&to=..`: the one-time code from the
    /// sign-in service becomes this name's session.
    fn finish_signin(&self, req: &Request<Incoming>, host: &str, now: i64) -> Response<Out> {
        if req.method() != Method::GET {
            return page(StatusCode::METHOD_NOT_ALLOWED, "Not here.");
        }
        let query = req.uri().query().unwrap_or("");
        let to = param(query, "to")
            .filter(|t| is_local_path(t))
            .unwrap_or_else(|| "/".into());
        let (Some(code), Some(id)) = (param(query, "code"), self.id()) else {
            return page(StatusCode::BAD_REQUEST, "This sign-in link is not whole.");
        };
        let left = self
            .sessions
            .lock()
            .expect("sessions lock")
            .redeem(&code, host, &id, now);
        match left {
            Some(left) => redirect(&to, Some(cookie::set(cookie::SESSION, &id, left))),
            None => page(
                StatusCode::BAD_REQUEST,
                "This sign-in link was used already or is too old. Open the page you wanted again.",
            ),
        }
    }

    /// `/health` of a private dashboard: the status and one word, without
    /// the login, so monitors keep working. The reasons stay behind the
    /// login at `/live/health.json`.
    async fn health(&self, host: &str, project: &str) -> Response<Out> {
        let answer = async {
            let addr = self.address(project).await.ok()?;
            let req = Request::builder()
                .uri(format!(
                    "http://{}/health",
                    SocketAddr::new(addr, self.options.dashboard_port)
                ))
                .header(header::HOST, host)
                .body(Empty::new().map_err(|never| match never {}).boxed())
                .ok()?;
            let resp = self.client.request(req).await.ok()?;
            let status = resp.status().as_u16();
            let body = Limited::new(resp.into_body(), HEALTH_MAX)
                .collect()
                .await
                .ok()?
                .to_bytes();
            Some((status, body))
        };
        let answer = tokio::time::timeout(HEALTH_TIMEOUT, answer)
            .await
            .ok()
            .flatten();
        let (status, word) = health::word(answer.as_ref().map(|(s, b)| (*s, b.as_ref())));
        let mut resp = text(status, word);
        resp.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        resp
    }

    async fn address(&self, project: &str) -> std::io::Result<std::net::IpAddr> {
        let now = self.now();
        if let Some(a) = self.kept.lock().expect("kept lock").get(project, now) {
            return Ok(a);
        }
        let a = self.machines.address(project).await?;
        self.kept.lock().expect("kept lock").put(project, a, now);
        Ok(a)
    }

    /// The request to the factory's machine, without the proxy's cookies,
    /// and its answer back as it comes.
    async fn forward(
        &self,
        req: Request<Incoming>,
        host: &str,
        project: &str,
        port: u16,
        path: Option<&str>,
    ) -> Response<Out> {
        let addr = match self.address(project).await {
            Ok(a) => a,
            Err(e) => {
                eprintln!("{project}: no address: {e}");
                return page(
                    StatusCode::BAD_GATEWAY,
                    "This project's factory is not running, or cannot be reached.",
                );
            }
        };
        let (parts, body) = req.into_parts();
        let path = path.unwrap_or(parts.uri.path());
        let query = parts
            .uri
            .query()
            .map(|q| format!("?{q}"))
            .unwrap_or_default();
        let uri = format!("http://{}{path}{query}", SocketAddr::new(addr, port));
        let mut out = Request::builder().method(parts.method.clone()).uri(uri);
        let headers = out.headers_mut().expect("a new request");
        copy_headers(&parts.headers, headers);
        // The edge router picks by the name asked for.
        if let Ok(h) = HeaderValue::from_str(host) {
            headers.insert(header::HOST, h);
        }
        headers.remove(header::COOKIE);
        for v in parts.headers.get_all(header::COOKIE) {
            if let Some(kept) = v.to_str().ok().and_then(cookie::strip)
                && let Ok(v) = HeaderValue::from_str(&kept)
            {
                headers.append(header::COOKIE, v);
            }
        }
        let out = match out.body(body.boxed()) {
            Ok(r) => r,
            Err(_) => return page(StatusCode::BAD_REQUEST, "This request cannot be forwarded."),
        };
        let resp = match self.client.request(out).await {
            Ok(r) => r,
            Err(e) => {
                if e.is_connect() {
                    self.kept.lock().expect("kept lock").forget(project);
                }
                eprintln!("{project}: port {port}: no answer");
                return page(
                    StatusCode::BAD_GATEWAY,
                    "This project's factory did not answer.",
                );
            }
        };
        let (rparts, rbody) = resp.into_parts();
        let mut builder = Response::builder().status(rparts.status);
        let headers = builder.headers_mut().expect("a new response");
        copy_headers(&rparts.headers, headers);
        headers.remove(header::SET_COOKIE);
        for v in rparts.headers.get_all(header::SET_COOKIE) {
            if !v.to_str().is_ok_and(cookie::sets_ours) {
                headers.append(header::SET_COOKIE, v.clone());
            }
        }
        builder.body(rbody.boxed()).expect("parts from a response")
    }

    // --- login.<domain> ---------------------------------------------------------

    fn login_session(&self, headers: &HeaderMap, now: i64) -> Option<(String, String, String)> {
        let ids = cookie::values(
            headers
                .get_all(header::COOKIE)
                .iter()
                .filter_map(|v| v.to_str().ok()),
            cookie::LOGIN_SESSION,
        );
        let sessions = self.sessions.lock().expect("sessions lock");
        ids.into_iter().find_map(|id| {
            let l = sessions.login(&id, now)?;
            Some((l.login.clone(), l.csrf.clone(), id))
        })
    }

    async fn login_service(&self, req: Request<Incoming>, now: i64) -> Response<Out> {
        let path = req.uri().path().to_owned();
        let query = req.uri().query().unwrap_or("").to_owned();
        match (req.method().clone(), path.as_str()) {
            (_, "/health" | "/healthz") => text(StatusCode::OK, "ok"),
            (Method::GET, "/") => self.signed_in_page(req.headers(), now),
            (Method::GET, "/start") => {
                let session = self.login_session(req.headers(), now);
                self.start(&query, session.map(|s| s.2), now)
            }
            (Method::GET, "/callback") => self.callback(&query, now).await,
            (Method::POST, "/signout") => self.sign_out(req, now).await,
            (_, "/signout") => page(
                StatusCode::METHOD_NOT_ALLOWED,
                "Signing out takes the button on the sign-in page.",
            ),
            _ => page(StatusCode::NOT_FOUND, "No such page."),
        }
    }

    fn signed_in_page(&self, headers: &HeaderMap, now: i64) -> Response<Out> {
        let Some((login, csrf, _)) = self.login_session(headers, now) else {
            return page(StatusCode::OK, "You are not signed in.");
        };
        let body = format!(
            "<p>Signed in with GitHub as {}.</p>\
             <form method=\"post\" action=\"/signout\">\
             <input type=\"hidden\" name=\"token\" value=\"{}\">\
             <button type=\"submit\">Sign out</button></form>",
            html(&login),
            html(&csrf)
        );
        html_page(StatusCode::OK, &body, None)
    }

    /// Where `to`, a full URL, may send a visitor back to: a name of a
    /// private factory, and a path on it.
    fn target(&self, to: &str) -> Option<(String, String)> {
        let rest = to.strip_prefix("https://")?;
        let (host, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let r = route(host, &self.options.domain, &self.options.factories);
        let project = r.project()?;
        let private = self
            .options
            .factories
            .get(project)
            .is_some_and(|f| !f.public);
        (private && is_local_path(path) && host == host_name(host))
            .then(|| (host.to_owned(), path.to_owned()))
    }

    /// Back to `host` with a one-time code for sign-in `login_id`.
    fn back(
        &self,
        host: &str,
        path: &str,
        login_id: &str,
        now: i64,
        cookie: Option<String>,
    ) -> Response<Out> {
        let Some(code) = self.id() else {
            return page(
                StatusCode::INTERNAL_SERVER_ERROR,
                "No random code could be made.",
            );
        };
        if !self
            .sessions
            .lock()
            .expect("sessions lock")
            .add_code(&code, host, login_id, now)
        {
            return page(
                StatusCode::SERVICE_UNAVAILABLE,
                "Too many sign-ins at once. Try again.",
            );
        }
        redirect(
            &format!(
                "https://{host}{SIGNIN_PATH}?code={code}&to={}",
                encode(path)
            ),
            cookie,
        )
    }

    /// `/start?to=<url>`: back at once for a visitor signed in here,
    /// otherwise to GitHub first.
    fn start(&self, query: &str, login_id: Option<String>, now: i64) -> Response<Out> {
        let Some((host, path)) = param(query, "to").and_then(|t| self.target(&t)) else {
            return page(
                StatusCode::BAD_REQUEST,
                "There is nothing to sign in to at that address.",
            );
        };
        if let Some(id) = login_id {
            return self.back(&host, &path, &id, now, None);
        }
        let Some(state) = self.id() else {
            return page(
                StatusCode::INTERNAL_SERVER_ERROR,
                "No random code could be made.",
            );
        };
        if !self.sessions.lock().expect("sessions lock").add_state(
            &state,
            &format!("https://{host}{path}"),
            now,
        ) {
            return page(
                StatusCode::SERVICE_UNAVAILABLE,
                "Too many sign-ins at once. Try again.",
            );
        }
        let callback = format!("https://{LOGIN_NAME}.{}/callback", self.options.domain);
        // No scope: the app learns who the visitor is and nothing more.
        redirect(
            &format!(
                "{AUTHORIZE}?client_id={}&redirect_uri={}&state={state}&allow_signup=false",
                encode(&self.options.client_id),
                encode(&callback)
            ),
            None,
        )
    }

    /// `/callback?code=..&state=..`: GitHub sends the visitor back here.
    async fn callback(&self, query: &str, now: i64) -> Response<Out> {
        let to = param(query, "state").and_then(|s| {
            self.sessions
                .lock()
                .expect("sessions lock")
                .take_state(&s, now)
        });
        let (Some(to), Some(code)) = (to, param(query, "code")) else {
            return page(
                StatusCode::BAD_REQUEST,
                "This sign-in took too long or was used already. Open the page you wanted again.",
            );
        };
        let Some((host, path)) = self.target(&to) else {
            return page(
                StatusCode::BAD_REQUEST,
                "There is nothing to sign in to at that address.",
            );
        };
        let login = match self.github.sign_in(&code).await {
            Ok(l) => l,
            Err(why) => {
                eprintln!("sign-in failed: {why}");
                return page(
                    StatusCode::BAD_GATEWAY,
                    "Signing in with GitHub did not work. Try again.",
                );
            }
        };
        let (Some(id), Some(csrf)) = (self.id(), self.id()) else {
            return page(
                StatusCode::INTERNAL_SERVER_ERROR,
                "No random code could be made.",
            );
        };
        if !self
            .sessions
            .lock()
            .expect("sessions lock")
            .open_login(&id, &login, &csrf, now)
        {
            return page(
                StatusCode::SERVICE_UNAVAILABLE,
                "Too many sign-ins at once. Try again.",
            );
        }
        eprintln!("signed in: {login}");
        let set = cookie::set(cookie::LOGIN_SESSION, &id, crate::session::LOGIN_LIFE);
        self.back(&host, &path, &id, now, Some(set))
    }

    /// `POST /signout` with the form's token: the sign-in here and every
    /// name's session that came from it end.
    async fn sign_out(&self, req: Request<Incoming>, now: i64) -> Response<Out> {
        let session = self.login_session(req.headers(), now);
        let body = match Limited::new(req.into_body(), FORM_MAX).collect().await {
            Ok(b) => b.to_bytes(),
            Err(_) => return page(StatusCode::PAYLOAD_TOO_LARGE, "Too much."),
        };
        let token = std::str::from_utf8(&body)
            .ok()
            .and_then(|b| param(b, "token"))
            .unwrap_or_default();
        let Some((login, csrf, id)) = session else {
            return page(StatusCode::OK, "You are not signed in.");
        };
        if !same(token.as_bytes(), csrf.as_bytes()) {
            return page(
                StatusCode::FORBIDDEN,
                "Signing out takes the button on the sign-in page.",
            );
        }
        self.sessions
            .lock()
            .expect("sessions lock")
            .close_login(&id);
        eprintln!("signed out: {login}");
        html_page(
            StatusCode::OK,
            "<p>Signed out.</p>",
            Some(cookie::clear(cookie::LOGIN_SESSION)),
        )
    }
}

/// Headers that belong to one connection, not to the message.
const HOP: [&str; 9] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

fn copy_headers(from: &HeaderMap, to: &mut HeaderMap) {
    for (name, value) in from {
        if name == header::HOST || HOP.contains(&name.as_str()) {
            continue;
        }
        to.append(name.clone(), value.clone());
    }
}

fn full(s: String) -> Out {
    Full::new(Bytes::from(s))
        .map_err(|never| match never {})
        .boxed()
}

fn text(status: StatusCode, word: &str) -> Response<Out> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(full(format!("{word}\n")))
        .expect("a valid response")
}

/// The proxy's own pages: no script, not framed, not kept.
fn html_page(status: StatusCode, body: &str, set_cookie: Option<String>) -> Response<Out> {
    let mut b = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; form-action 'self'; frame-ancestors 'none'",
        )
        .header(header::X_FRAME_OPTIONS, "DENY")
        .header(header::REFERRER_POLICY, "no-referrer");
    if let Some(c) = set_cookie {
        b = b.header(header::SET_COOKIE, c);
    }
    b.body(full(format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>Sign in</title><body>{body}</body></html>\n"
    )))
    .expect("a valid response")
}

fn page(status: StatusCode, message: &str) -> Response<Out> {
    html_page(status, &format!("<p>{}</p>", html(message)), None)
}

fn redirect(location: &str, set_cookie: Option<String>) -> Response<Out> {
    let mut b = Response::builder()
        .status(StatusCode::SEE_OTHER)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::REFERRER_POLICY, "no-referrer");
    match HeaderValue::from_str(location) {
        Ok(l) => b = b.header(header::LOCATION, l),
        Err(_) => return page(StatusCode::BAD_REQUEST, "Not an address."),
    }
    if let Some(c) = set_cookie {
        b = b.header(header::SET_COOKIE, c);
    }
    b.body(full(String::new())).expect("a valid response")
}
