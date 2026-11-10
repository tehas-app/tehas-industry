//! The wizard's file, withdraw and change routes (spec
//! `2026-11-06-ticket-wizard.md`), against a fake GitHub that records every
//! call with the token it came with.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use queue::ticket::Ticket;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::auth::{Auth, Oauth, Person, WizardAccess, challenge};
use workshop::pacer::Input;
use workshop::pages::Known;
use workshop::store::Store;
use workshop::web::{App, Sink};
use workshop::wizard_api::{SHAPED, may_close, reason_of, walk_back};

const FACTORY: &str = "acme-web";
const REPO: &str = "acme/acme-web";
const LANDING: &str = "industry.example.org";
const KEY: &str = "wizard-key-not-real";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const PERSON_TOKEN: &str = "gho_secret";
/// The App's key, for the JWT the token route mints with.
const APP_KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
const SCOPED: &str = "ghs_scoped_read_only";
const SCOPED_EXPIRES: &str = "2099-01-01T00:00:00Z";
/// A factory the workshop knows, whose dashboard does not show the wizard.
const OFF: &str = "acme-api";

// --- the fake GitHub ----------------------------------------------------------

/// (method, path, authorization, body)
type Call = (String, String, String, Value);
type Calls = Arc<Mutex<Vec<Call>>>;

struct Gh {
    repo_status: u16,
    repo: Value,
    issue: Value,
    timeline: Vec<Value>,
    next: u64,
    /// Issues the fake made, newest first.
    created: Vec<Value>,
    /// Hang up on the next POST of an issue instead of answering.
    drop_post: bool,
    /// ... after making the issue (GitHub made it, the client never heard).
    create_on_drop: bool,
    /// Make the issue, then answer 502.
    fail_after_create: bool,
}

fn public_repo(triage: bool) -> Value {
    json!({"private": false, "has_issues": true, "archived": false,
           "permissions": {"pull": true, "triage": triage, "push": triage}})
}

fn issue(author: &str, labels: &[&str]) -> Value {
    json!({"number": 7, "state": "open", "title": "Old title",
           "body": format!("{SHAPED}\n\nOld text"),
           "user": {"login": author},
           "labels": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>()})
}

fn labeled(name: &str) -> Value {
    json!({"event": "labeled", "label": {"name": name}})
}

struct Fake {
    url: String,
    state: Arc<Mutex<Gh>>,
    /// (method, path, authorization, body)
    calls: Calls,
}

impl Fake {
    fn set(&self, f: impl FnOnce(&mut Gh)) {
        f(&mut self.state.lock().unwrap());
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    /// The calls that write.
    fn writes(&self) -> Vec<Call> {
        self.calls()
            .into_iter()
            .filter(|(m, ..)| m != "GET")
            .collect()
    }
}

fn reply(status: u16, v: Value) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .body(Full::new(Bytes::from(v.to_string())))
        .unwrap()
}

fn fake() -> Fake {
    let state = Arc::new(Mutex::new(Gh {
        repo_status: 200,
        repo: public_repo(false),
        issue: issue("janit", &[]),
        timeline: Vec::new(),
        next: 41,
        created: Vec::new(),
        drop_post: false,
        create_on_drop: false,
        fail_after_create: false,
    }));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (st, ca) = (Arc::clone(&state), Arc::clone(&calls));
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let (st, ca) = (Arc::clone(&st), Arc::clone(&ca));
                tokio::spawn(async move {
                    let service = service_fn(move |req: Request<Incoming>| {
                        let (st, ca) = (Arc::clone(&st), Arc::clone(&ca));
                        async move { github(&st, &ca, req).await }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
    });
    Fake { url, state, calls }
}

async fn github(
    st: &Mutex<Gh>,
    calls: &Mutex<Vec<Call>>,
    req: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, std::io::Error> {
    answer(st, calls, req)
        .await
        .ok_or_else(|| std::io::Error::other("the fake hung up"))
}

/// None hangs up on the client.
async fn answer(
    st: &Mutex<Gh>,
    calls: &Mutex<Vec<Call>>,
    req: Request<Incoming>,
) -> Option<Response<Full<Bytes>>> {
    let method = req.method().to_string();
    let path = req.uri().path_and_query().unwrap().as_str().to_owned();
    let auth = req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let bytes = req.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    calls
        .lock()
        .unwrap()
        .push((method.clone(), path.clone(), auth.clone(), body));
    // The App's own call, with its JWT: an installation token.
    if method == "POST" && path == "/app/installations/2/access_tokens" {
        if !auth.starts_with("Bearer ey") {
            return Some(reply(401, json!({"message": "Bad credentials"})));
        }
        return Some(reply(
            201,
            json!({"token": SCOPED, "expires_at": SCOPED_EXPIRES}),
        ));
    }
    if auth != format!("Bearer {PERSON_TOKEN}") {
        return Some(reply(401, json!({"message": "Bad credentials"})));
    }
    let mut g = st.lock().unwrap();
    let base = format!("/repos/{REPO}");
    let Some(rest) = path.strip_prefix(&base) else {
        return Some(reply(404, json!({})));
    };
    let r = match (method.as_str(), rest) {
        ("GET", "") => reply(g.repo_status, g.repo.clone()),
        ("GET", "/issues/7") => reply(200, g.issue.clone()),
        ("GET", r) if r.starts_with("/issues/7/timeline") => {
            let items = if r.ends_with("page=1") {
                g.timeline.clone()
            } else {
                Vec::new()
            };
            reply(200, Value::Array(items))
        }
        ("GET", r) if r.starts_with("/issues?") => reply(200, Value::Array(g.created.clone())),
        ("POST", "/issues") => {
            if g.fail_after_create {
                g.next += 1;
                let n = g.next;
                let sent = calls.lock().unwrap().last().unwrap().3.clone();
                g.created.insert(
                    0,
                    json!({"number": n, "html_url": format!("https://github.example/{REPO}/issues/{n}"),
                           "title": sent["title"], "body": sent["body"],
                           "created_at": stamp()}),
                );
                g.fail_after_create = false;
                return Some(reply(502, json!({"message": "Bad Gateway"})));
            }
            if g.drop_post && !g.create_on_drop {
                g.drop_post = false;
                return None;
            }
            g.next += 1;
            let n = g.next;
            let url = format!("https://github.example/{REPO}/issues/{n}");
            let sent = calls.lock().unwrap().last().unwrap().3.clone();
            g.created.insert(
                0,
                json!({"number": n, "html_url": url, "title": sent["title"],
                       "body": sent["body"], "user": {"login": "janit"},
                       "created_at": stamp()}),
            );
            if g.drop_post {
                g.drop_post = false;
                return None;
            }
            reply(201, json!({"number": n, "html_url": url}))
        }
        ("POST", "/issues/7/comments") => reply(201, json!({"id": 1})),
        ("PATCH", "/issues/7") => reply(200, json!({"number": 7})),
        _ => reply(404, json!({})),
    };
    Some(r)
}

// --- the workshop under test -----------------------------------------------------

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Quiet;

impl Sink for Quiet {
    fn input(&self, _: Input) {}
}

struct Rig {
    _dir: Dir,
    addr: SocketAddr,
    gh: Fake,
    session: String,
    store: Arc<Store>,
    auth: Arc<Auth>,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

async fn rig() -> Rig {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "wizard-api-{}-{}",
        process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let dir = Dir(d.clone());
    let gh = fake();
    let store = Arc::new(Store::open(&d.join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(8);
    let sink: Arc<dyn Sink> = Arc::new(Quiet);
    let app = App::new(
        Arc::clone(&store),
        notify,
        vec![(FACTORY.to_string(), sink)],
    );
    let ghc = Arc::new(workshop::github::Gh::new(1, 2, APP_KEY.to_owned()).with_api(&gh.url));
    let auth = Arc::new(Auth::new(
        Oauth {
            client_id: "Iv1.abc".into(),
            client_secret: "never-shown".into(),
            web: "https://github.com".into(),
            origin: format!("http://{LANDING}"),
        },
        ghc,
    ));
    app.sign_in_with(Arc::clone(&auth));
    app.wizard_with(
        WizardAccess::new("http://wizard.tehas".into(), KEY.into())
            .with_factories([FACTORY.to_string()]),
    );
    app.set_known(Known {
        factories: [FACTORY.to_string()].into(),
        repos: BTreeMap::from([
            (FACTORY.to_string(), REPO.to_string()),
            (OFF.to_string(), "acme/acme-api".to_string()),
        ]),
        endpoints: Vec::new(),
    });
    let code = auth
        .frame_code(
            &Person::new("janit".into(), PERSON_TOKEN.into()),
            &challenge(VERIFIER),
            now(),
        )
        .unwrap();
    let session = auth.frame_take(&code, VERIFIER, now()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(app.serve(listener));
    Rig {
        _dir: dir,
        addr,
        gh,
        session,
        store,
        auth,
    }
}

impl Rig {
    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        self.call_with(&self.session, method, path, body).await
    }

    /// A frame session for another person, who signs in with the same fake token.
    async fn session_for(&self, login: &str) -> String {
        let code = self
            .auth
            .frame_code(
                &Person::new(login.into(), PERSON_TOKEN.into()),
                &challenge(VERIFIER),
                now(),
            )
            .unwrap();
        self.auth.frame_take(&code, VERIFIER, now()).unwrap()
    }

    async fn call_as(&self, session: &str, method: &str, path: &str, body: Value) -> (u16, Value) {
        self.call_with(session, method, path, Some(body)).await
    }

    async fn call_with(
        &self,
        session: &str,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (u16, Value) {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", LANDING)
            .header("x-industry-wizard", KEY)
            .header("x-industry-session", session)
            .body(Full::new(Bytes::from(
                body.map(|b| b.to_string()).unwrap_or_default(),
            )))
            .unwrap();
        let resp = tx.send_request(req).await.unwrap();
        let status = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn file(&self, draft: &str) -> (u16, Value) {
        self.call(
            "POST",
            "/wizard/file",
            Some(json!({"factory": FACTORY, "draft": draft,
                        "title": "Show tokens per panel", "body": "The panel should say."})),
        )
        .await
    }

    async fn withdraw(&self) -> (u16, Value) {
        self.call(
            "POST",
            "/wizard/withdraw",
            Some(json!({"factory": FACTORY, "number": 7, "reason": "filed twice"})),
        )
        .await
    }

    async fn change(&self) -> (u16, Value) {
        self.call(
            "POST",
            "/wizard/change",
            Some(json!({"factory": FACTORY, "number": 7,
                        "title": "New title", "body": "New text"})),
        )
        .await
    }

    async fn who(&self, extra: &str) -> Value {
        let (status, v) = self
            .call(
                "GET",
                &format!("/wizard/who?factory={FACTORY}{extra}"),
                None,
            )
            .await;
        assert_eq!(status, 200, "{v}");
        v
    }
}

// --- the wizard's read token ---------------------------------------------------------

impl Rig {
    /// `POST /wizard/token`, with the wizard's key when `key` and no session.
    async fn token(&self, key: Option<&str>, body: Value) -> (u16, Value) {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method("POST")
            .uri("/wizard/token")
            .header("host", LANDING);
        if let Some(k) = key {
            req = req.header("x-industry-wizard", k);
        }
        let req = req.body(Full::new(Bytes::from(body.to_string()))).unwrap();
        let resp = tx.send_request(req).await.unwrap();
        let status = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    fn token_calls(&self) -> Vec<Call> {
        self.gh
            .calls()
            .into_iter()
            .filter(|(_, p, ..)| p.ends_with("/access_tokens"))
            .collect()
    }
}

#[tokio::test]
async fn the_token_route_needs_the_wizard_s_key() {
    let r = rig().await;
    for key in [None, Some("not-the-key")] {
        let (status, v) = r.token(key, json!({"factory": FACTORY})).await;
        assert_eq!(status, 401, "{v}");
        assert!(v.get("token").is_none());
    }
    assert!(
        r.gh.calls().is_empty(),
        "GitHub was asked: {:?}",
        r.gh.calls()
    );
}

#[tokio::test]
async fn the_token_route_refuses_another_factory_or_one_the_wizard_is_off_for() {
    let r = rig().await;
    for body in [
        json!({"factory": "nobody-knows"}),
        json!({"factory": OFF}),
        json!({"factory": FACTORY, "repo": "acme/other"}),
        json!({}),
        json!({"factory": 7}),
    ] {
        let (status, v) = r.token(Some(KEY), body.clone()).await;
        if body.get("repo").is_some() {
            // A repository in the body is not read: the token is still for
            // the factory's own.
            assert_eq!(status, 200, "{v}");
            continue;
        }
        assert!(matches!(status, 400 | 404), "{body}: {status} {v}");
        assert!(v.get("token").is_none(), "{body}: {v}");
    }
    let calls = r.token_calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].3["repositories"], json!(["acme-web"]));
}

#[tokio::test]
async fn the_token_is_asked_read_only_for_the_one_repository() {
    let r = rig().await;
    // No session: the token is the service's, not a person's.
    let (status, v) = r.token(Some(KEY), json!({"factory": FACTORY})).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["token"], SCOPED);
    assert_eq!(v["expires_at"], SCOPED_EXPIRES);
    assert_eq!(v["expires"], 4_070_908_800_u64);
    let calls = r.token_calls();
    assert_eq!(calls.len(), 1);
    let (method, path, auth, body) = &calls[0];
    assert_eq!(method, "POST");
    assert_eq!(path, "/app/installations/2/access_tokens");
    assert!(auth.starts_with("Bearer ey"), "the App's JWT: {auth}");
    assert_eq!(
        body,
        &json!({
            "repositories": ["acme-web"],
            "permissions": {"contents": "read", "issues": "read", "metadata": "read"},
        })
    );
    // Nothing else was asked of GitHub.
    assert_eq!(r.gh.calls().len(), 1);
}

// --- filing -----------------------------------------------------------------------

#[tokio::test]
async fn filing_twice_makes_one_issue() {
    let r = rig().await;
    let (s1, first) = r.file("draft-1").await;
    let (s2, second) = r.file("draft-1").await;
    assert_eq!((s1, s2), (200, 200), "{first} {second}");
    assert_eq!(first, second);
    assert_eq!(first["number"], 42);
    assert_eq!(
        first["url"],
        "https://github.example/acme/acme-web/issues/42"
    );
    let posts =
        r.gh.writes()
            .into_iter()
            .filter(|(_, p, ..)| p.ends_with("/issues"))
            .count();
    assert_eq!(posts, 1);
    // Another draft is another issue.
    let (_, other) = r.file("draft-2").await;
    assert_eq!(other["number"], 43);
}

#[tokio::test]
async fn filing_writes_as_the_person() {
    let r = rig().await;
    r.file("d").await;
    let w = r.gh.writes();
    assert_eq!(w.len(), 1);
    let (method, path, auth, body) = &w[0];
    assert_eq!(
        (method.as_str(), path.as_str()),
        ("POST", "/repos/acme/acme-web/issues")
    );
    assert_eq!(auth, &format!("Bearer {PERSON_TOKEN}"));
    assert!(
        body["body"]
            .as_str()
            .unwrap()
            .starts_with("Shaped with the ticket wizard.\n\nThe panel")
    );
    assert_eq!(body["title"], "Show tokens per panel");
    // Every call, reads included, was the person's.
    for (_, _, auth, _) in r.gh.calls() {
        assert_eq!(auth, format!("Bearer {PERSON_TOKEN}"));
    }
}

#[tokio::test]
async fn filing_applies_no_label() {
    let r = rig().await;
    r.file("d").await;
    let w = r.gh.writes();
    assert_eq!(w.len(), 1, "{w:?}");
    let mut keys: Vec<&String> = w[0].3.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["body", "title"]);
    assert!(r.gh.calls().iter().all(|(_, p, ..)| !p.contains("label")));
}

#[tokio::test]
async fn a_bad_draft_or_title_files_nothing() {
    let r = rig().await;
    let (s, _) = r.file("../x").await;
    assert_eq!(s, 400);
    let (s, _) = r
        .call(
            "POST",
            "/wizard/file",
            Some(json!({"factory": FACTORY, "draft": "d", "title": "  ", "body": "b"})),
        )
        .await;
    assert_eq!(s, 400);
    let (s, _) = r
        .call(
            "POST",
            "/wizard/file",
            Some(json!({"factory": "other", "draft": "d", "title": "t", "body": "b"})),
        )
        .await;
    assert_eq!(s, 404);
    assert!(r.gh.writes().is_empty());
}

// --- who ----------------------------------------------------------------------------

#[tokio::test]
async fn who_says_what_the_person_may_do_and_keeps_it_five_minutes() {
    let r = rig().await;
    let v = r.who("").await;
    assert_eq!(
        v,
        json!({"login": "janit", "can_read": true, "can_file": true, "visibility": "public"})
    );
    r.who("").await;
    let repo_reads =
        r.gh.calls()
            .iter()
            .filter(|(_, p, ..)| p == "/repos/acme/acme-web")
            .count();
    assert_eq!(repo_reads, 1);
}

#[tokio::test]
async fn who_on_a_private_repo_the_person_cannot_read_says_so() {
    let r = rig().await;
    r.gh.set(|g| g.repo_status = 404);
    let v = r.who("").await;
    assert_eq!(
        v,
        json!({"login": "janit", "can_read": false, "can_file": false, "visibility": "private"})
    );
    let (s, _) = r.file("d").await;
    assert_eq!(s, 403);
    assert!(r.gh.writes().is_empty());
}

#[tokio::test]
async fn who_names_a_private_repo_and_what_may_be_done_to_a_number() {
    let r = rig().await;
    r.gh.set(|g| {
        g.repo = json!({"private": true, "has_issues": true, "permissions": {"pull": true}});
        g.issue = issue("janit", &["tehas:ready"]);
    });
    let v = r.who("&number=7").await;
    assert_eq!(v["visibility"], "private");
    assert_eq!(v["number"], 7);
    assert_eq!(
        (v["may_withdraw"].clone(), v["may_change"].clone()),
        (json!(true), json!(true))
    );
    r.gh.set(|g| g.issue = issue("janit", &["tehas:running"]));
    let v = r.who("&number=7").await;
    assert_eq!(
        (v["may_withdraw"].clone(), v["may_change"].clone()),
        (json!(false), json!(false))
    );
}

// --- withdraw -----------------------------------------------------------------------

#[tokio::test]
async fn withdraw_while_planning_runs_is_409() {
    let r = rig().await;
    r.gh.set(|g| g.issue = issue("janit", &["tehas:planning"]));
    let (s, _) = r.withdraw().await;
    assert_eq!(s, 409);
    assert!(r.gh.writes().is_empty());
}

#[tokio::test]
async fn withdraw_between_planning_turns_is_allowed() {
    let r = rig().await;
    r.gh.set(|g| {
        g.issue = issue("janit", &["tehas:question"]);
        // Planning ran, and stopped on a question.
        g.timeline = vec![labeled("tehas:planning")];
    });
    let (s, v) = r.withdraw().await;
    assert_eq!(s, 200, "{v}");
}

#[tokio::test]
async fn a_held_ticket_may_be_withdrawn() {
    let r = rig().await;
    r.gh.set(|g| {
        g.timeline = vec![json!({"event": "commented", "user": {"login": "janit"},
            "body": queue::ticket::hold_comment("janit", "later", &[])})];
    });
    let (s, _) = r.withdraw().await;
    assert_eq!(s, 200);
}

#[tokio::test]
async fn withdraw_after_a_cycle_started_is_409() {
    let r = rig().await;
    // The cycle ran and the label is gone.
    r.gh.set(|g| g.timeline = vec![labeled("tehas:running")]);
    assert_eq!(r.withdraw().await.0, 409);
    // A pull request links the issue.
    r.gh.set(|g| {
        g.timeline = vec![json!({"event": "cross-referenced",
            "source": {"issue": {"number": 9, "pull_request": {"url": "x"}}}})];
    });
    assert_eq!(r.withdraw().await.0, 409);
    // A mention by an issue is not a pull request.
    r.gh.set(|g| {
        g.timeline = vec![json!({"event": "cross-referenced",
            "source": {"issue": {"number": 9}}})];
    });
    assert_eq!(r.withdraw().await.0, 200);
}

#[tokio::test]
async fn withdraw_comments_then_closes_not_planned() {
    let r = rig().await;
    let (s, v) = r.withdraw().await;
    assert_eq!(s, 200, "{v}");
    let w = r.gh.writes();
    assert_eq!(w.len(), 2, "{w:?}");
    assert_eq!(
        (w[0].0.as_str(), w[0].1.as_str()),
        ("POST", "/repos/acme/acme-web/issues/7/comments")
    );
    assert_eq!(w[0].3, json!({"body": "Withdrawn by janit: filed twice"}));
    assert_eq!(
        (w[1].0.as_str(), w[1].1.as_str()),
        ("PATCH", "/repos/acme/acme-web/issues/7")
    );
    assert_eq!(
        w[1].3,
        json!({"state": "closed", "state_reason": "not_planned"})
    );
    for (_, _, auth, _) in &w {
        assert_eq!(auth, &format!("Bearer {PERSON_TOKEN}"));
    }
}

#[tokio::test]
async fn a_stranger_may_not_withdraw() {
    let r = rig().await;
    r.gh.set(|g| g.issue = issue("someone-else", &[]));
    assert_eq!(r.withdraw().await.0, 403);
    assert_eq!(r.change().await.0, 403);
    let v = r.who("&number=7").await;
    assert_eq!(
        (v["may_withdraw"].clone(), v["may_change"].clone()),
        (json!(false), json!(false))
    );
    assert!(r.gh.writes().is_empty());
}

#[tokio::test]
async fn someone_github_lets_triage_may_withdraw_another_persons_ticket() {
    let r = rig().await;
    r.gh.set(|g| {
        g.issue = issue("someone-else", &[]);
        g.repo = public_repo(true);
    });
    assert_eq!(r.withdraw().await.0, 200);
}

#[tokio::test]
async fn a_closed_issue_is_409() {
    let r = rig().await;
    r.gh.set(|g| g.issue["state"] = json!("closed"));
    assert_eq!(r.withdraw().await.0, 409);
    assert_eq!(r.change().await.0, 409);
}

// --- change -------------------------------------------------------------------------

#[tokio::test]
async fn change_while_a_cycle_runs_is_409() {
    let r = rig().await;
    for label in ["tehas:running", "tehas:planning", "tehas:refreshing"] {
        r.gh.set(|g| g.issue = issue("janit", &[label]));
        assert_eq!(r.change().await.0, 409, "{label}");
    }
    assert!(r.gh.writes().is_empty());
}

#[tokio::test]
async fn change_edits_as_the_person_and_posts_no_comment() {
    let r = rig().await;
    let (s, v) = r.change().await;
    assert_eq!(s, 200, "{v}");
    let w = r.gh.writes();
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!(w[0].0, "PATCH");
    assert_eq!(w[0].3["title"], "New title");
    // The wizard's line stays on a body it shaped.
    assert_eq!(w[0].3["body"], format!("{SHAPED}\n\nNew text"));
    let noted = r.store.changes(FACTORY, 7).unwrap();
    assert_eq!(noted.len(), 1);
    assert_eq!(noted[0]["login"], "janit");
    assert!(noted[0]["at"].as_i64().unwrap() > 0);
    for (_, _, auth, _) in &w {
        assert_eq!(auth, &format!("Bearer {PERSON_TOKEN}"));
    }
}

// --- the pure parts -------------------------------------------------------------------

#[test]
fn the_author_or_triage_may_close() {
    assert!(may_close(true, false));
    assert!(may_close(false, true));
    assert!(!may_close(false, false));
}

/// An open issue as the App's GraphQL read gives it, filed by janit.
fn read_issue(labels: &[&str]) -> Value {
    json!({
        "state": "OPEN",
        "author": {"login": "janit"},
        "labels": {"nodes": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>()},
        "timelineItems": {"nodes": []},
        "closedByPullRequestsReferences": {"nodes": []},
        "refs": {"nodes": []},
    })
}

#[test]
fn the_page_decides_withdraw_and_change_from_the_issue_it_read() {
    let fresh = read_issue(&[]);
    assert_eq!(
        walk_back(&fresh, &Ticket::NotReady, "Janit", false),
        (true, true)
    );
    // Not theirs and no triage: neither. Triage: both.
    assert_eq!(
        walk_back(&fresh, &Ticket::NotReady, "teammate", false),
        (false, false)
    );
    assert_eq!(
        walk_back(&fresh, &Ticket::NotReady, "teammate", true),
        (true, true)
    );
    // A closed issue: neither.
    let mut closed = fresh.clone();
    closed["state"] = json!("CLOSED");
    assert_eq!(
        walk_back(&closed, &Ticket::Done, "janit", true),
        (false, false)
    );
    // A turn that runs: neither.
    assert_eq!(
        walk_back(&fresh, &Ticket::Planning, "janit", false),
        (false, false)
    );
    // An issue no read could be made of offers nothing.
    assert_eq!(
        walk_back(&json!({}), &Ticket::NotReady, "janit", false),
        (false, false)
    );
}

#[test]
fn a_pull_request_or_a_past_cycle_stops_withdraw_but_not_change() {
    let mut linked = read_issue(&[]);
    linked["closedByPullRequestsReferences"]["nodes"] = json!([{"number": 9}]);
    let mut named = read_issue(&[]);
    named["refs"]["nodes"] = json!([{"__typename": "CrossReferencedEvent",
                                     "source": {"__typename": "PullRequest"}}]);
    let mut connected = read_issue(&[]);
    connected["refs"]["nodes"] = json!([{"__typename": "ConnectedEvent"}]);
    let mut ran = read_issue(&[]);
    ran["timelineItems"]["nodes"] = json!([{"__typename": "LabeledEvent",
        "createdAt": "2026-11-04T08:40:00Z", "actor": {"login": "tehas"},
        "label": {"name": "tehas:running"}}]);
    for issue in [linked, named, connected, ran] {
        assert_eq!(
            walk_back(&issue, &Ticket::Queued, "janit", false),
            (false, true),
            "{issue}"
        );
    }
    // Another issue that names it is no pull request.
    let mut mentioned = read_issue(&[]);
    mentioned["refs"]["nodes"] = json!([{"__typename": "CrossReferencedEvent",
                                         "source": {"__typename": "Issue"}}]);
    assert_eq!(
        walk_back(&mentioned, &Ticket::Queued, "janit", false),
        (true, true)
    );
}

#[test]
fn a_reason_is_one_short_line() {
    assert_eq!(reason_of("  two\nlines\t here ").unwrap(), "two lines here");
    assert_eq!(reason_of("").unwrap(), "no reason given");
    assert!(reason_of(&"x".repeat(301)).is_err());
}

#[tokio::test]
async fn changing_to_the_same_text_writes_nothing() {
    let r = rig().await;
    let (s, v) = r
        .call(
            "POST",
            "/wizard/change",
            Some(json!({"factory": FACTORY, "number": 7,
                        "title": "Old title", "body": "Old text"})),
        )
        .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["changed"], false);
    assert!(r.gh.writes().is_empty());
    assert!(r.store.changes(FACTORY, 7).unwrap().is_empty());
}

#[tokio::test]
async fn a_press_whose_answer_was_lost_finds_its_issue_on_retry() {
    let r = rig().await;
    r.gh.set(|g| {
        g.drop_post = true;
        g.create_on_drop = true;
    });
    let (s, _) = r.file("d").await;
    assert_eq!(s, 502);
    let (s, v) = r.file("d").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["number"], 42);
    // Once recorded, a third press is answered without asking GitHub again.
    let (_, again) = r.file("d").await;
    assert_eq!(again, v);
    let posts =
        r.gh.writes()
            .iter()
            .filter(|(m, p, ..)| m == "POST" && p.ends_with("/issues"))
            .count();
    assert_eq!(posts, 1);
}

fn posts(r: &Rig) -> usize {
    r.gh.writes()
        .iter()
        .filter(|(m, p, ..)| m == "POST" && p.ends_with("/issues"))
        .count()
}

#[tokio::test]
async fn a_young_lost_press_with_no_issue_found_is_409_and_files_nothing_more() {
    let r = rig().await;
    r.gh.set(|g| g.drop_post = true);
    assert_eq!(r.file("d").await.0, 502);
    let (s, v) = r.file("d").await;
    assert_eq!(s, 409, "{v}");
    assert_eq!(v["error"], "Wait a few minutes, then press File again.");
    assert_eq!(posts(&r), 1);
}

#[tokio::test]
async fn an_old_lost_press_with_no_issue_files_again() {
    let r = rig().await;
    r.store
        .set_filed(
            FACTORY,
            "janit",
            "d",
            &json!({"pending": true, "at": now() - 301}),
        )
        .unwrap();
    let (s, v) = r.file("d").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["number"], 42);
    assert_eq!(posts(&r), 1);
    // Recorded: a second press asks GitHub for nothing more.
    assert_eq!(r.file("d").await.1, v);
    assert_eq!(posts(&r), 1);
}

#[tokio::test]
async fn a_lost_press_with_no_time_counts_as_old() {
    let r = rig().await;
    r.store
        .set_filed(FACTORY, "janit", "d", &json!({"pending": true}))
        .unwrap();
    let (s, v) = r.file("d").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(posts(&r), 1);
}

#[tokio::test]
async fn a_title_with_a_control_character_files_nothing() {
    let r = rig().await;
    for title in ["one\rtwo", "tab\there", "bell\u{7}"] {
        let (s, _) = r
            .call(
                "POST",
                "/wizard/file",
                Some(json!({"factory": FACTORY, "draft": "d", "title": title, "body": "b"})),
            )
            .await;
        assert_eq!(s, 400, "{title:?}");
        let (s, _) = r
            .call(
                "POST",
                "/wizard/change",
                Some(json!({"factory": FACTORY, "number": 7, "title": title, "body": "b"})),
            )
            .await;
        assert_eq!(s, 400, "{title:?}");
    }
    assert!(r.gh.writes().is_empty());
}

#[tokio::test]
async fn a_withdraw_retried_after_its_close_failed_comments_once() {
    let r = rig().await;
    // The first try commented; its close did not reach GitHub.
    r.gh.set(|g| {
        g.timeline = vec![json!({"event": "commented", "user": {"login": "janit"},
            "body": "Withdrawn by janit: filed twice"})];
    });
    let (s, v) = r.withdraw().await;
    assert_eq!(s, 200, "{v}");
    let w = r.gh.writes();
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!(w[0].0, "PATCH");
    // Someone else's withdrawal comment does not count as this person's.
    let r = rig().await;
    r.gh.set(|g| {
        g.timeline = vec![
            json!({"event": "commented", "user": {"login": "someone-else"},
            "body": "Withdrawn by janit: forged"}),
        ];
    });
    assert_eq!(r.withdraw().await.0, 200);
    assert_eq!(r.gh.writes().len(), 2);
}

#[tokio::test]
async fn a_401_from_github_ends_the_persons_sessions() {
    let r = rig().await;
    // A person whose token GitHub no longer takes.
    let stale = Person::new("stale".into(), "gho_expired".into());
    let code = r
        .auth
        .frame_code(&stale, &challenge(VERIFIER), now())
        .unwrap();
    let frame = r.auth.frame_take(&code, VERIFIER, now()).unwrap();
    let landing = r.auth.session_for(stale, now()).unwrap();
    let cookie = format!("{}={landing}", workshop::auth::COOKIE);
    assert!(r.auth.person(Some(&cookie), now()).is_some());
    let body = json!({"factory": FACTORY, "draft": "d", "title": "t", "body": "b"});
    let (s, v) = r
        .call_as(&frame, "POST", "/wizard/file", body.clone())
        .await;
    assert_eq!(s, 401, "{v}");
    assert_eq!(
        v["error"],
        "GitHub does not accept your sign-in. Sign in again."
    );
    // The frame session is gone, so the next call is refused before GitHub.
    let before = r.gh.calls().len();
    let (s, v) = r.call_as(&frame, "POST", "/wizard/file", body).await;
    assert_eq!(s, 401, "{v}");
    assert_eq!(v["error"], "sign in first");
    assert_eq!(r.gh.calls().len(), before);
    assert!(r.auth.person(Some(&cookie), now()).is_none());
    // Another person's session lives on.
    assert_eq!(r.file("d").await.0, 200);
}

#[tokio::test]
async fn the_same_draft_id_from_another_person_gets_their_own_issue() {
    let r = rig().await;
    let (_, first) = r.file("d").await;
    // A second person, with a frame session of their own.
    let other = r.session_for("someone-else").await;
    let (s, second) = r.call_as(&other, "POST", "/wizard/file",
        json!({"factory": FACTORY, "draft": "d", "title": "Show tokens per panel", "body": "x"})).await;
    assert_eq!(s, 200, "{second}");
    assert_ne!(first["number"], second["number"]);
}

#[tokio::test]
async fn a_502_after_the_issue_was_made_keeps_the_press_pending() {
    let r = rig().await;
    r.gh.set(|g| g.fail_after_create = true);
    assert_eq!(r.file("d").await.0, 502);
    let (s, v) = r.file("d").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["number"], 42);
    let posts =
        r.gh.writes()
            .iter()
            .filter(|(m, p, ..)| m == "POST" && p.ends_with("/issues"))
            .count();
    assert_eq!(posts, 1);
}

#[tokio::test]
async fn an_older_issue_with_the_same_title_is_not_the_lost_press() {
    let r = rig().await;
    r.gh.set(|g| {
        g.created = vec![
            json!({"number": 5, "html_url": "https://github.example/old",
            "title": "Show tokens per panel",
            "body": format!("{SHAPED}\n\nThe panel should say."),
            "created_at": "2020-01-01T00:00:00Z"}),
        ];
        g.drop_post = true;
    });
    assert_eq!(r.file("d").await.0, 502);
    let (s, v) = r.file("d").await;
    assert_eq!(s, 409, "{v}");
}

/// Now, as GitHub writes a time.
fn stamp() -> String {
    chrono::DateTime::from_timestamp(now(), 0)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
