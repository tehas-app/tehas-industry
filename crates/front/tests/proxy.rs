//! The proxy end to end on this machine: a fake GitHub, a fake Incus that
//! points at two local servers standing in for a factory's docs server and
//! edge router, and real HTTP between them.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use front::access::{GitHub, Permission, Unreachable};
use front::machine::Machines;
use front::server::{Front, Options};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::{self, HeaderMap};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioIo};
use settings::Exposed;
use tokio::net::TcpListener;

const DOMAIN: &str = "example.org";

struct FakeGitHub {
    permission: Mutex<Result<Permission, Unreachable>>,
    private: Mutex<Result<bool, Unreachable>>,
}

struct Gh(Arc<FakeGitHub>);

impl GitHub for Gh {
    async fn permission(&self, _: &str, _: &str) -> Result<Permission, Unreachable> {
        *self.0.permission.lock().unwrap()
    }
    async fn private(&self, _: &str) -> Result<bool, Unreachable> {
        *self.0.private.lock().unwrap()
    }
    async fn sign_in(&self, code: &str) -> Result<String, String> {
        match code {
            "good" => Ok("visitor".into()),
            _ => Err("bad code".into()),
        }
    }
}

struct FakeIncus {
    up: AtomicBool,
}

struct Inc(Arc<FakeIncus>);

impl Machines for Inc {
    async fn address(&self, _: &str) -> io::Result<IpAddr> {
        if self.0.up.load(Ordering::SeqCst) {
            Ok("127.0.0.1".parse().unwrap())
        } else {
            Err(io::Error::other("not running"))
        }
    }
}

/// A factory's server: says who it is, and what it was sent.
async fn upstream(who: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let service =
                    hyper::service::service_fn(move |req: Request<Incoming>| async move {
                        let cookie: Vec<String> = req
                            .headers()
                            .get_all(header::COOKIE)
                            .iter()
                            .map(|v| v.to_str().unwrap().to_owned())
                            .collect();
                        let host = req.headers()[header::HOST].to_str().unwrap().to_owned();
                        let body = if req.uri().path() == "/health" {
                            r#"{"status":"warn","checks":{"secret":"reasons"}}"#.to_owned()
                        } else {
                            serde_json::json!({
                                "who": who,
                                "host": host,
                                "path": req.uri().path_and_query().unwrap().as_str(),
                                "cookie": cookie,
                            })
                            .to_string()
                        };
                        Ok::<_, Infallible>(
                            Response::builder()
                                .header(
                                    header::SET_COOKIE,
                                    "__Host-industry=tossed; Path=/; Secure",
                                )
                                .header(header::SET_COOKIE, "app=1; Path=/")
                                .body(Full::new(Bytes::from(body)))
                                .unwrap(),
                        )
                    });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    port
}

struct World {
    addr: SocketAddr,
    clock: Arc<AtomicI64>,
    github: Arc<FakeGitHub>,
    incus: Arc<FakeIncus>,
    client: Client<HttpConnector, Full<Bytes>>,
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Answer {
    fn location(&self) -> &str {
        self.headers[header::LOCATION].to_str().unwrap()
    }

    fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("not JSON: {}", self.body))
    }

    /// `name=value` of the cookie set, if one is.
    fn set_cookie(&self, name: &str) -> Option<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .map(|v| v.to_str().unwrap())
            .find(|v| v.starts_with(&format!("{name}=")))
            .map(|v| v.split(';').next().unwrap().to_owned())
    }
}

impl World {
    async fn new() -> World {
        let dashboard_port = upstream("dashboard").await;
        let edge_port = upstream("edge").await;
        let mut factories = BTreeMap::new();
        factories.insert(
            "acme".to_owned(),
            Exposed {
                repo: "janit/acme".into(),
                public: false,
            },
        );
        factories.insert(
            "tehas-tehas".to_owned(),
            Exposed {
                repo: "janit/tehas".into(),
                public: true,
            },
        );
        let clock = Arc::new(AtomicI64::new(1_000_000));
        let c = Arc::clone(&clock);
        let github = Arc::new(FakeGitHub {
            permission: Mutex::new(Ok(Permission::Read)),
            private: Mutex::new(Ok(true)),
        });
        let incus = Arc::new(FakeIncus {
            up: AtomicBool::new(true),
        });
        let front = Front::new(
            Options {
                domain: DOMAIN.into(),
                client_id: "Ov23liTest".into(),
                factories,
                dashboard_port,
                edge_port,
                clock: Arc::new(move || c.load(Ordering::SeqCst)),
            },
            Gh(Arc::clone(&github)),
            Inc(Arc::clone(&incus)),
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(front.serve(listener));
        World {
            addr,
            clock,
            github,
            incus,
            client: Client::builder(TokioExecutor::new()).build_http(),
        }
    }

    async fn ask(&self, method: Method, url: &str, cookie: &[&str], body: &str) -> Answer {
        let (host, path) = url
            .strip_prefix("https://")
            .unwrap()
            .split_once('/')
            .map(|(h, p)| (h, format!("/{p}")))
            .unwrap();
        let mut req = Request::builder()
            .method(method)
            .uri(format!("http://{}{path}", self.addr))
            .header(header::HOST, host);
        if !cookie.is_empty() {
            req = req.header(header::COOKIE, cookie.join("; "));
        }
        if !body.is_empty() {
            req = req.header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        }
        let resp = self
            .client
            .request(req.body(Full::new(Bytes::from(body.to_owned()))).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        Answer {
            status,
            headers,
            body: String::from_utf8_lossy(&body).into_owned(),
        }
    }

    async fn get(&self, url: &str, cookie: &[&str]) -> Answer {
        self.ask(Method::GET, url, cookie, "").await
    }

    /// Sign in at GitHub, through the sign-in service: its cookie.
    async fn github_sign_in(&self, url: &str) -> (String, Answer) {
        let a = self.get(url, &[]).await;
        assert_eq!(a.status, StatusCode::SEE_OTHER);
        let start = self.get(a.location(), &[]).await;
        assert_eq!(start.status, StatusCode::SEE_OTHER);
        assert!(
            start
                .location()
                .starts_with("https://github.com/login/oauth/authorize?client_id=Ov23liTest&redirect_uri=https%3A%2F%2Flogin.example.org%2Fcallback&state="),
            "{}",
            start.location()
        );
        assert!(!start.location().contains("scope"), "no scope asked for");
        let state = start
            .location()
            .split("state=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap();
        let back = self
            .get(
                &format!("https://login.example.org/callback?code=good&state={state}"),
                &[],
            )
            .await;
        assert_eq!(back.status, StatusCode::SEE_OTHER, "{}", back.body);
        let login = back
            .set_cookie("__Host-industry-login")
            .expect("the login cookie");
        (login, back)
    }

    /// Follow a redirect back to a factory's name: that name's cookie.
    async fn finish(&self, back: &Answer) -> (String, String) {
        assert!(
            back.location().contains("/_industry/signin?code="),
            "{}",
            back.location()
        );
        let a = self.get(back.location(), &[]).await;
        assert_eq!(a.status, StatusCode::SEE_OTHER, "{}", a.body);
        (
            a.set_cookie("__Host-industry").expect("a session"),
            a.location().to_owned(),
        )
    }

    /// A signed-in visitor at `url`'s name: the login cookie and the name's.
    async fn signed_in(&self, url: &str) -> (String, String) {
        let (login, back) = self.github_sign_in(url).await;
        let (session, _) = self.finish(&back).await;
        (login, session)
    }
}

#[tokio::test]
async fn a_visitor_signs_in_and_reaches_the_dashboard_without_the_proxys_cookies() {
    let w = World::new().await;
    let first = w
        .get("https://acme.example.org/live/status.json?x=1", &[])
        .await;
    assert_eq!(first.status, StatusCode::SEE_OTHER);
    assert_eq!(
        first.location(),
        "https://login.example.org/start?to=https%3A%2F%2Facme.example.org%2Flive%2Fstatus.json%3Fx%3D1"
    );

    let (login, back) = w
        .github_sign_in("https://acme.example.org/live/status.json?x=1")
        .await;
    let set = back
        .headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(set.contains("Secure") && set.contains("HttpOnly") && set.contains("SameSite=Lax"));
    let (session, to) = w.finish(&back).await;
    assert_eq!(to, "/live/status.json?x=1");

    // The code was good once.
    let again = w.get(back.location(), &[]).await;
    assert_eq!(again.status, StatusCode::BAD_REQUEST);

    let a = w
        .get(
            "https://acme.example.org/live/status.json?x=1",
            &[&session, &login, "app=1"],
        )
        .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    let j = a.json();
    assert_eq!(j["who"], "dashboard");
    assert_eq!(j["host"], "acme.example.org");
    assert_eq!(j["path"], "/live/status.json?x=1");
    assert_eq!(
        j["cookie"],
        serde_json::json!(["app=1"]),
        "the proxy's cookies stripped"
    );
    assert_eq!(
        a.set_cookie("__Host-industry"),
        None,
        "a factory cannot set the proxy's cookie"
    );
    assert_eq!(a.set_cookie("app").as_deref(), Some("app=1"));
}

#[tokio::test]
async fn each_name_has_its_own_session_and_a_preview_never_sees_it() {
    let w = World::new().await;
    let (login, dash) = w.signed_in("https://acme.example.org/").await;

    // The dashboard's session is no good at a preview's name.
    let a = w.get("https://uat-3.acme.example.org/app", &[&dash]).await;
    assert_eq!(a.status, StatusCode::SEE_OTHER);
    // Signed in at GitHub already: straight back, no prompt.
    let start = w.get(a.location(), &[&login]).await;
    assert_eq!(start.status, StatusCode::SEE_OTHER);
    assert!(
        start
            .location()
            .starts_with("https://uat-3.acme.example.org/_industry/signin?code=")
    );
    let (preview, to) = w.finish(&start).await;
    assert_eq!(to, "/app");
    assert_ne!(preview, dash);

    let a = w
        .get(
            "https://uat-3.acme.example.org/app",
            &[&preview, "theme=dark"],
        )
        .await;
    assert_eq!(a.status, StatusCode::OK);
    let j = a.json();
    assert_eq!(j["who"], "edge");
    assert_eq!(j["host"], "uat-3.acme.example.org");
    assert_eq!(j["cookie"], serde_json::json!(["theme=dark"]));

    // Only the proxy's cookie: none at all reaches the preview.
    let a = w
        .get("https://uat-3.acme.example.org/app", &[&preview])
        .await;
    assert_eq!(a.json()["cookie"], serde_json::json!([]));
}

#[tokio::test]
async fn sign_out_is_a_post_with_the_pages_token_and_ends_every_session() {
    let w = World::new().await;
    let (login, dash) = w.signed_in("https://acme.example.org/").await;
    let page = w.get("https://login.example.org/", &[&login]).await;
    assert!(page.body.contains("visitor"), "{}", page.body);
    let token = page
        .body
        .split("name=\"token\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();

    let a = w.get("https://login.example.org/signout", &[&login]).await;
    assert_eq!(a.status, StatusCode::METHOD_NOT_ALLOWED, "never a link");
    let a = w
        .ask(
            Method::POST,
            "https://login.example.org/signout",
            &[&login],
            "token=wrong",
        )
        .await;
    assert_eq!(a.status, StatusCode::FORBIDDEN);
    let a = w
        .ask(
            Method::POST,
            "https://login.example.org/signout",
            &[&login],
            "",
        )
        .await;
    assert_eq!(a.status, StatusCode::FORBIDDEN);
    assert_eq!(
        w.get("https://acme.example.org/", &[&dash]).await.status,
        StatusCode::OK
    );

    let a = w
        .ask(
            Method::POST,
            "https://login.example.org/signout",
            &[&login],
            &format!("token={token}"),
        )
        .await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(
        a.set_cookie("__Host-industry-login").as_deref(),
        Some("__Host-industry-login=")
    );
    let a = w.get("https://acme.example.org/", &[&dash]).await;
    assert_eq!(a.status, StatusCode::SEE_OTHER, "signed out at every name");
    let a = w
        .get(
            "https://login.example.org/start?to=https%3A%2F%2Facme.example.org%2F",
            &[&login],
        )
        .await;
    assert!(
        a.location().starts_with("https://github.com/"),
        "GitHub again"
    );
}

#[tokio::test]
async fn who_cannot_read_the_repository_is_refused_and_so_is_everyone_when_github_is_away() {
    let w = World::new().await;
    *w.github.permission.lock().unwrap() = Ok(Permission::None);
    let (_, dash) = w.signed_in("https://acme.example.org/").await;
    let a = w.get("https://acme.example.org/", &[&dash]).await;
    assert_eq!(a.status, StatusCode::FORBIDDEN);
    assert!(a.body.contains("visitor") && a.body.contains("janit/acme"));

    // The refusal is kept ten minutes too; after that GitHub is asked, and
    // cannot be reached.
    *w.github.permission.lock().unwrap() = Err(Unreachable);
    w.clock.fetch_add(600, Ordering::SeqCst);
    let a = w.get("https://acme.example.org/", &[&dash]).await;
    assert_eq!(a.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(!a.body.contains("who"), "nothing of the factory shown");
}

#[tokio::test]
async fn a_public_factory_needs_no_login() {
    let w = World::new().await;
    let a = w
        .get(
            "https://tehas-tehas.example.org/",
            &["app=1; __Host-industry=x"],
        )
        .await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.json()["who"], "dashboard");
    assert_eq!(a.json()["cookie"], serde_json::json!(["app=1"]));
    let a = w.get("https://uat-1.tehas-tehas.example.org/", &[]).await;
    assert_eq!(a.json()["who"], "edge");
    // Its health is the factory's own.
    let a = w.get("https://tehas-tehas.example.org/health", &[]).await;
    assert!(a.body.contains("reasons"));
    // Nothing to sign in to there.
    let a = w
        .get(
            "https://login.example.org/start?to=https%3A%2F%2Ftehas-tehas.example.org%2F",
            &[],
        )
        .await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_private_dashboards_health_is_one_word_without_the_login() {
    let w = World::new().await;
    for path in ["/health", "/healthz"] {
        let a = w.get(&format!("https://acme.example.org{path}"), &[]).await;
        assert_eq!(a.status, StatusCode::OK);
        assert_eq!(a.body, "warn\n", "no reasons");
    }
    // A preview's /health is the preview's, behind the login.
    let a = w.get("https://uat-1.acme.example.org/health", &[]).await;
    assert_eq!(a.status, StatusCode::SEE_OTHER);

    w.incus.up.store(false, Ordering::SeqCst);
    w.clock.fetch_add(60, Ordering::SeqCst);
    let a = w.get("https://acme.example.org/health", &[]).await;
    assert_eq!(
        (a.status, a.body.as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, "down\n")
    );
    let a = w.get("https://login.example.org/health", &[]).await;
    assert_eq!((a.status, a.body.as_str()), (StatusCode::OK, "ok\n"));
}

#[tokio::test]
async fn protolab_files_go_by_a_signed_path_that_needs_no_cookie() {
    let w = World::new().await;
    let (_, lab) = w.signed_in("https://lab-7.acme.example.org/").await;
    let a = w.get("https://lab-7.acme.example.org/", &[&lab]).await;
    assert_eq!(a.status, StatusCode::SEE_OTHER);
    let page = a.location().to_owned();
    assert!(page.starts_with("/t/") && page.ends_with('/'), "{page}");

    // The sandboxed files' requests carry no cookie.
    let file = format!("https://lab-7.acme.example.org{page}files/proto/index.html");
    let a = w.get(&file, &[]).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert_eq!(a.json()["path"], "/files/proto/index.html");
    assert_eq!(a.json()["host"], "lab-7.acme.example.org");

    // Another ticket's name does not take this one's token.
    let other = format!("https://lab-8.acme.example.org{page}files/x");
    assert_eq!(w.get(&other, &[]).await.status, StatusCode::SEE_OTHER);

    // Tampered with: the login, which comes back to the same file.
    let tampered = file.replacen("/t/1", "/t/2", 1);
    let a = w.get(&tampered, &[]).await;
    assert_eq!(a.status, StatusCode::SEE_OTHER);
    assert!(
        a.location().ends_with("%2Ffiles%2Fproto%2Findex.html"),
        "{}",
        a.location()
    );

    // Expired after a few hours.
    w.clock.fetch_add(front::token::LIFE, Ordering::SeqCst);
    let a = w.get(&file, &[]).await;
    assert_eq!(a.status, StatusCode::SEE_OTHER);
    assert!(
        a.location()
            .starts_with("https://login.example.org/start?to=")
    );
}

#[tokio::test]
async fn the_sign_in_service_sends_visitors_only_to_its_own_names() {
    let w = World::new().await;
    for to in [
        "https://evil.example/",
        "https://evil.example.org/",
        "http://acme.example.org/",
        "https://acme.example.org//evil.example/",
        "https://login.example.org/",
        "https://acme.example.org:8443/",
    ] {
        let a = w
            .get(
                &format!(
                    "https://login.example.org/start?to={}",
                    front::util::encode(to)
                ),
                &[],
            )
            .await;
        assert_eq!(a.status, StatusCode::BAD_REQUEST, "{to}");
    }
    let a = w
        .get(
            "https://login.example.org/callback?code=good&state=made-up",
            &[],
        )
        .await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);

    // A sign-in link sends nowhere but its own name.
    let (_, back) = w.github_sign_in("https://acme.example.org/").await;
    let code = back
        .location()
        .split("code=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap();
    let a = w
        .get(
            &format!(
                "https://acme.example.org/_industry/signin?code={code}&to=%2F%2Fevil.example%2F"
            ),
            &[],
        )
        .await;
    assert_eq!(a.location(), "/");
}

#[tokio::test]
async fn unknown_names_and_bad_codes_are_refused() {
    let w = World::new().await;
    assert_eq!(
        w.get("https://nothing.example.org/", &[]).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.get("https://www.acme.example.org/", &[]).await.status,
        StatusCode::NOT_FOUND
    );

    let start = w
        .get(
            "https://login.example.org/start?to=https%3A%2F%2Facme.example.org%2F",
            &[],
        )
        .await;
    let state = start
        .location()
        .split("state=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap();
    let a = w
        .get(
            &format!("https://login.example.org/callback?code=bad&state={state}"),
            &[],
        )
        .await;
    assert_eq!(a.status, StatusCode::BAD_GATEWAY);
    assert_eq!(a.set_cookie("__Host-industry-login"), None);

    // A form sent without a session is not taken to GitHub.
    let a = w
        .ask(Method::POST, "https://acme.example.org/x", &[], "a=1")
        .await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_factory_that_is_not_running_is_a_bad_gateway() {
    let w = World::new().await;
    w.incus.up.store(false, Ordering::SeqCst);
    let a = w.get("https://tehas-tehas.example.org/", &[]).await;
    assert_eq!(a.status, StatusCode::BAD_GATEWAY);
}
