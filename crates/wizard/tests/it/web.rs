use crate::common;
use factory_api::Shaping;
use testing::fake_http as fake;

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use bytes::Bytes;
use common::{Script, Shared, call, calls, memory_call, propose_call, says};
use http_body_util::{BodyExt, Full};
use hyper::{HeaderMap, Request};
use serde_json::{Value, json};
use settings::WizardLimits;
use wizard::Secret;
use wizard::Workshop;
use wizard::decide::Kind;
use wizard::web::{self, App};

const NOW: i64 = 1_800_000_000;
const DAY: i64 = 86_400;
const SESSION: &str = "frame-session-1";

struct World {
    app: Arc<App<Shared>>,
    model: Arc<Script>,
    workshop: fake::Fake,
    github: fake::Fake,
    clock: Arc<AtomicI64>,
    _dir: testing::TestDir,
}

fn who(login: &str, can_read: bool, can_file: bool, visibility: &str) -> Value {
    json!({"login": login, "can_read": can_read, "can_file": can_file, "visibility": visibility})
}

fn world_with(limits: WizardLimits, answers: Vec<model_client::Answer>) -> World {
    world_gated(limits, answers, None)
}

fn world_gated(
    limits: WizardLimits,
    answers: Vec<model_client::Answer>,
    gate: Option<Arc<tokio::sync::Semaphore>>,
) -> World {
    let dir = testing::TestDir::new("wizard-web");
    let github = fake::start();
    let workshop = fake::start();
    workshop.set("/wizard/who", 200, &who("ann", true, true, "public"));
    let (tools, _) = common::tools(&dir, &github.url);
    let tools = tools.with_limits(limits);
    let model = Arc::new(Script::new(answers));
    let clock = Arc::new(AtomicI64::new(NOW));
    let at = Arc::clone(&clock);
    let f = Workshop::new(
        &workshop.url,
        "http://industry.example.org",
        Secret::new("wizard-key"),
    )
    .unwrap();
    let mut app = App::new(
        Shared(Arc::clone(&model), gate),
        common::store(&dir),
        f,
        limits,
    )
    .with_clock(move || at.load(Ordering::Relaxed));
    app.add("acme", tools, Some("http://acme.example.org".to_owned()));
    World {
        app: Arc::new(app),
        model,
        workshop,
        github,
        clock,
        _dir: dir,
    }
}

fn world(answers: Vec<model_client::Answer>) -> World {
    world_with(WizardLimits::default(), answers)
}

impl World {
    async fn ask_full(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (u16, Value, HeaderMap) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("x-industry-session", SESSION);
        if body.is_some() {
            req = req.header("content-type", "application/json");
        }
        let body = body.map_or_else(Bytes::new, |b| Bytes::from(b.to_string()));
        let res = Arc::clone(&self.app)
            .handle(req.body(Full::new(body)).unwrap())
            .await;
        let status = res.status().as_u16();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, v, headers)
    }

    async fn ask(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let (s, v, _) = self.ask_full(method, path, body).await;
        (s, v)
    }

    /// A new draft of ann's, and its version.
    async fn start(&self, kind: &str) -> (i64, u64) {
        let (s, v) = self
            .ask("POST", "/api/acme/drafts", Some(json!({"kind": kind})))
            .await;
        assert_eq!(s, 201, "{v}");
        (v["id"].as_i64().unwrap(), v["version"].as_u64().unwrap())
    }

    /// Says `text` and waits for the turn. Gives the version the draft is
    /// at after it: a ticket the turn proposed moves it on.
    async fn say(&self, id: i64, version: u64, text: &str) -> u64 {
        let (s, v) = self.say_only(id, version, text).await;
        assert_eq!(s, 202, "{v}");
        self.app.settled().await;
        self.show(id).await.1["draft"]["version"].as_u64().unwrap()
    }

    async fn say_only(&self, id: i64, version: u64, text: &str) -> (u16, Value) {
        self.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/say"),
            Some(json!({"text": text, "version": version})),
        )
        .await
    }

    async fn show(&self, id: i64) -> (u16, Value) {
        self.ask("GET", &format!("/api/acme/drafts/{id}"), None)
            .await
    }

    /// Makes every write of a message or a filing to the use counters fail,
    /// as a full disk or a locked database would, until `count_again`.
    fn counts_fail(&self) {
        self.counters()
            .execute_batch(
                "CREATE TRIGGER uses_fail BEFORE INSERT ON uses
             WHEN NEW.what IN ('message', 'filed')
             BEGIN SELECT RAISE(ABORT, 'disk I/O error'); END;",
            )
            .unwrap();
    }

    fn count_again(&self) {
        self.counters()
            .execute_batch("DROP TRIGGER uses_fail;")
            .unwrap();
    }

    fn counters(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self._dir.join("wizard.db")).unwrap()
    }

    fn github_writes(&self) -> Vec<fake::Seen> {
        self.github
            .seen()
            .into_iter()
            .filter(|s| s.method != "GET")
            .collect()
    }
}

/// A talk that matches, shapes and proposes.
fn talk() -> Vec<model_client::Answer> {
    vec![
        calls(vec![
            memory_call(),
            call("search_issues", json!({"words": "token panel"})),
        ]),
        says("That sounds close to the Token use panel. Is this a change to it?"),
        calls(vec![propose_call()]),
        says("The ticket is on the card."),
    ]
}

#[tokio::test]
async fn a_whole_talk_closed_before_filing_makes_no_github_write() {
    let w = world(talk());
    w.github.set("/search/issues", 200, &json!({"items": []}));
    let (id, v) = w.start("feature").await;
    let v = w.say(id, v, "I want tokens per day").await;
    w.say(id, v, "yes, the token panel").await;
    let (_, shown) = w.show(id).await;
    assert_eq!(
        shown["draft"]["title"],
        "Show tokens per day in the Token use panel"
    );
    // Close, keep it for later.
    let (s, _) = w
        .ask("POST", &format!("/api/acme/drafts/{id}/keep"), None)
        .await;
    assert_eq!(s, 200);
    assert!(w.github.asked("/search/issues") > 0);
    assert!(w.github_writes().is_empty(), "{:?}", w.github_writes());
    assert_eq!(w.workshop.asked("/wizard/file"), 0);
    let (_, list) = w.ask("GET", "/api/acme/drafts", None).await;
    assert_eq!(list["drafts"][0]["id"], id);
    assert_eq!(list["drafts"][0]["kept"], true);
}

async fn filed_world() -> (World, i64, u64) {
    filed_world_with(WizardLimits::default()).await
}

async fn filed_world_with(limits: WizardLimits) -> (World, i64, u64) {
    let w = world_with(limits, talk());
    w.github.set("/search/issues", 200, &json!({"items": []}));
    w.workshop.set(
        "/wizard/file",
        200,
        &json!({"number": 12, "url": "https://github.com/acme/app/issues/12"}),
    );
    let (id, v) = w.start("feature").await;
    let v = w.say(id, v, "I want tokens per day").await;
    let v = w.say(id, v, "yes, the token panel").await;
    (w, id, v)
}

#[tokio::test]
async fn file_twice_files_once() {
    let (w, id, v) = filed_world().await;
    let path = format!("/api/acme/drafts/{id}/file");
    let (s, first) = w.ask("POST", &path, Some(json!({"version": v}))).await;
    assert_eq!(s, 200, "{first}");
    assert_eq!(first["number"], 12);
    // Pressed again, as after a lost answer, with the version it had.
    let (s, second) = w.ask("POST", &path, Some(json!({"version": v}))).await;
    assert_eq!(s, 200, "{second}");
    assert_eq!(second, first);
    assert_eq!(w.workshop.asked("/wizard/file"), 1);
    let sent = w
        .workshop
        .seen()
        .into_iter()
        .find(|s| s.path == "/wizard/file")
        .unwrap();
    assert_eq!(sent.headers["x-industry-wizard"], "wizard-key");
    assert_eq!(sent.headers["x-industry-session"], SESSION);
    assert_eq!(sent.headers["host"], "industry.example.org");
    let body: Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(body["factory"], "acme");
    // The key is the draft's id and its token.
    let key = body["draft"].as_str().unwrap();
    let token = key.strip_prefix(&format!("w{id}-")).unwrap();
    assert_eq!(token.len(), 32, "{key}");
    assert!(token.bytes().all(|b| b.is_ascii_hexdigit()), "{key}");
    assert_eq!(key, w.app.store().filing_key(id).unwrap());
    assert_eq!(body["title"], "Show tokens per day in the Token use panel");
    // A filed draft is not discarded here.
    let (s, _) = w
        .ask("DELETE", &format!("/api/acme/drafts/{id}"), None)
        .await;
    assert_eq!(s, 409);
    // A filed draft leaves the list.
    let (_, list) = w.ask("GET", "/api/acme/drafts", None).await;
    assert_eq!(list["drafts"], json!([]));
    // Opened again, it says where the issue is.
    let (_, snap) = w.show(id).await;
    assert_eq!(
        snap["draft"]["filed_url"],
        "https://github.com/acme/app/issues/12"
    );
    assert!(w.github_writes().is_empty());
}

#[tokio::test]
async fn a_409_from_workshop_passes_through_and_the_draft_stays_unfiled() {
    let (w, id, v) = filed_world().await;
    w.workshop.set(
        "/wizard/file",
        409,
        &json!({"error": "Wait a few minutes, then press File again."}),
    );
    let (s, a) = w
        .ask(
            "POST",
            &format!("/api/acme/drafts/{id}/file"),
            Some(json!({"version": v})),
        )
        .await;
    assert_eq!(s, 409);
    assert_eq!(a["error"], "Wait a few minutes, then press File again.");
    let (_, shown) = w.show(id).await;
    assert_eq!(shown["draft"]["filed_number"], Value::Null);
}

#[tokio::test]
async fn a_stale_version_is_refused() {
    let w = world(vec![says("Tell me more."), says("And then?")]);
    let (id, v) = w.start("bug").await;
    let newer = w.say(id, v, "the panel is empty").await;
    assert!(newer > v);
    // An older tab still holds the first version.
    let (s, a) = w
        .ask(
            "POST",
            &format!("/api/acme/drafts/{id}/say"),
            Some(json!({"text": "from the old tab", "version": v})),
        )
        .await;
    assert_eq!(s, 409);
    assert_eq!(a["error"], web::STALE);
    assert_eq!(
        a["error"],
        "This draft changed in another tab. It has been loaded again."
    );
    let (_, shown) = w.show(id).await;
    let texts: Vec<&str> = shown["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["text"].as_str().unwrap())
        .collect();
    assert!(!texts.contains(&"from the old tab"));
    let (s, _) = w
        .ask(
            "POST",
            &format!("/api/acme/drafts/{id}/change"),
            Some(json!({"step": 1, "version": v})),
        )
        .await;
    assert_eq!(s, 409);
}

#[tokio::test]
async fn discard_all_with_a_wrong_count_is_refused() {
    let w = world(Vec::new());
    w.start("bug").await;
    w.start("feature").await;
    w.start("feature").await;
    let (s, a) = w
        .ask(
            "POST",
            "/api/acme/drafts/discard-all",
            Some(json!({"count": 2})),
        )
        .await;
    assert_eq!(s, 409);
    assert_eq!(a["count"], 3);
    let (s, _) = w
        .ask("POST", "/api/acme/drafts/discard-all", Some(json!({})))
        .await;
    assert_eq!(s, 409);
    let (_, list) = w.ask("GET", "/api/acme/drafts", None).await;
    assert_eq!(list["drafts"].as_array().unwrap().len(), 3);
    let (s, a) = w
        .ask(
            "POST",
            "/api/acme/drafts/discard-all",
            Some(json!({"count": 3})),
        )
        .await;
    assert_eq!((s, a["discarded"].as_u64()), (200, Some(3)));
    let (_, list) = w.ask("GET", "/api/acme/drafts", None).await;
    assert_eq!(list["drafts"], json!([]));
}

#[tokio::test]
async fn a_person_who_cannot_read_gets_no_tool() {
    let w = world(talk());
    let (id, v) = w.start("feature").await;
    w.workshop
        .set("/wizard/who", 200, &who("ann", false, false, "private"));
    for (method, path, body) in [
        ("GET", "/api/acme/drafts".to_owned(), None),
        (
            "POST",
            "/api/acme/drafts".to_owned(),
            Some(json!({"kind": "bug"})),
        ),
        ("GET", format!("/api/acme/drafts/{id}"), None),
        (
            "POST",
            format!("/api/acme/drafts/{id}/say"),
            Some(json!({"text": "hello", "version": v})),
        ),
    ] {
        let (s, a) = w.ask(method, &path, body).await;
        assert_eq!(s, 403, "{method} {path}");
        assert_eq!(a["error"], "You can't see this project on GitHub.");
    }
    w.app.settled().await;
    assert_eq!(w.model.calls(), 0);
    assert!(w.github.seen().is_empty());
}

#[tokio::test]
async fn a_person_who_cannot_file_is_told_before_starting() {
    let w = world(Vec::new());
    w.workshop
        .set("/wizard/who", 200, &who("ann", true, false, "public"));
    let (_, list) = w.ask("GET", "/api/acme/drafts", None).await;
    assert_eq!(list["can_file"], false);
    assert!(
        list["notice"]
            .as_str()
            .unwrap()
            .contains("can't open issues on acme/app")
    );
    let (s, _) = w
        .ask("POST", "/api/acme/drafts", Some(json!({"kind": "bug"})))
        .await;
    assert_eq!(s, 403);
}

#[tokio::test]
async fn a_signed_out_session_keeps_the_draft() {
    let w = world(vec![says("What went wrong?")]);
    let (id, v) = w.start("bug").await;
    w.say(id, v, "the panel is empty").await;
    w.workshop
        .set("/wizard/who", 401, &json!({"error": "sign in first"}));
    let (s, a) = w.ask("GET", "/api/acme/drafts", None).await;
    assert_eq!(s, 401);
    assert_eq!(a["sign_in"], true);
    let (s, _) = w.show(id).await;
    assert_eq!(s, 401);
    // Signed in again, the draft is there as it was.
    w.workshop
        .set("/wizard/who", 200, &who("ann", true, true, "public"));
    let (_, list) = w.ask("GET", "/api/acme/drafts", None).await;
    assert_eq!(list["drafts"][0]["id"], id);
    let (_, shown) = w.show(id).await;
    assert_eq!(shown["lines"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn another_persons_draft_is_404() {
    let w = world(Vec::new());
    let (id, v) = w.start("bug").await;
    w.workshop
        .set("/wizard/who", 200, &who("bob", true, true, "public"));
    let base = format!("/api/acme/drafts/{id}");
    for (method, path, body) in [
        ("GET", base.clone(), None),
        ("DELETE", base.clone(), None),
        (
            "POST",
            format!("{base}/say"),
            Some(json!({"text": "mine now", "version": v})),
        ),
        ("POST", format!("{base}/keep"), None),
        ("POST", format!("{base}/file"), Some(json!({"version": v}))),
        (
            "POST",
            format!("{base}/change"),
            Some(json!({"step": 1, "version": v})),
        ),
    ] {
        let (s, _) = w.ask(method, &path, body).await;
        assert_eq!(s, 404, "{method} {path}");
    }
    let (_, list) = w.ask("GET", "/api/acme/drafts", None).await;
    assert_eq!(list["drafts"], json!([]));
    // Ann's draft is still there for her.
    assert!(w.app.store().owned(id, "acme", "ann").unwrap().is_some());
    assert_eq!(w.workshop.asked("/wizard/file"), 0);
}

/// A call without the frame's session header, as the frame sends it
/// before signing in: the status, the headers and the body bytes as
/// they come back.
async fn ask_nosession(w: &World, method: &str, path: &str) -> (u16, HeaderMap, Bytes) {
    let res = Arc::clone(&w.app)
        .handle(
            Request::builder()
                .method(method)
                .uri(path)
                .body(Full::new(Bytes::new()))
                .unwrap(),
        )
        .await;
    let status = res.status().as_u16();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, headers, bytes)
}

/// A refusal's body read as JSON (#2093): its `type` is checked to name
/// `kind` and taken out, so a pin reads the sentence and the members
/// without the type's namespace.
fn problem_body(b: &[u8], kind: &str) -> Value {
    let mut v: Value = serde_json::from_slice(b).unwrap();
    let t = v.as_object_mut().and_then(|o| o.remove("type"));
    assert_eq!(
        t.as_ref()
            .and_then(Value::as_str)
            .and_then(|t| t.rsplit(':').next()),
        Some(kind),
        "{v}"
    );
    v
}

/// What a call with no session answers, its type aside.
fn signed_out_body() -> Value {
    let why = "Sign in to carry on. Your drafts are kept.";
    json!({"title": why, "status": 401, "error": why, "sign_in": true})
}

/// The fallback carries what the catch-all arm carried, and with it
/// the security line of the move (#2091): an api-shaped call no arm
/// answers still meets the session check before anything else, with
/// the refusal bytes the named arms give, and a path without the api
/// shape is the page's 404 with its bytes. Pinned for GET and HEAD,
/// the two methods the shape question decides the side of. A HEAD the
/// table answers comes back with the body emptied and the content
/// length standing, as hyper sent no HEAD body on the wire either; a
/// page-side HEAD answers so too, the table's route future emptying
/// the body (#2191).
#[tokio::test]
async fn the_fallback_keeps_the_session_check_and_the_page_404() {
    let w = world(Vec::new());
    let (s, gh, b) = ask_nosession(&w, "GET", "/api/acme/such-nothing").await;
    assert_eq!(s, 401);
    assert_eq!(problem_body(&b, "sign-in"), signed_out_body());
    let (hs, hh, hb) = ask_nosession(&w, "HEAD", "/api/acme/such-nothing").await;
    assert_eq!(hs, 401);
    assert!(hb.is_empty());
    assert_eq!(
        hh.get("content-length").unwrap(),
        gh.get("content-length").unwrap()
    );
    assert_eq!(
        hh.get("content-type").unwrap(),
        gh.get("content-type").unwrap()
    );
    let (s, pg, b) = ask_nosession(&w, "GET", "/no/such/page").await;
    assert_eq!(s, 404);
    assert_eq!(
        problem_body(&b, "not-found"),
        json!({"title": "There is no such page.", "status": 404, "error": "There is no such page."})
    );
    let (hs, hp, hb) = ask_nosession(&w, "HEAD", "/no/such/page").await;
    assert_eq!(hs, 404);
    assert!(hb.is_empty());
    assert_eq!(
        hp.get("content-length").unwrap(),
        pg.get("content-length").unwrap()
    );
}

/// The five named per-draft arms keep the session check in front of
/// the row: without a session each answers the refusal bytes and asks
/// nothing of workshop or the model, whatever the method and the body,
/// and whatever the draft id (#2184 L2, #2091).
#[tokio::test]
async fn without_a_session_the_per_draft_arms_refuse_and_ask_nothing() {
    let w = world(Vec::new());
    for (method, path, body) in [
        ("GET", "/api/acme/drafts/1", None),
        ("POST", "/api/acme/drafts/1", Some("{}")),
        ("DELETE", "/api/acme/drafts/1", None),
        ("GET", "/api/acme/drafts/1/say", None),
        ("GET", "/api/acme/drafts/1/change", None),
        ("GET", "/api/acme/drafts/1/keep", None),
        ("POST", "/api/acme/drafts/1/file", Some("{}")),
    ] {
        let builder = Request::builder().method(method).uri(path);
        let req = match body {
            Some(b) => builder
                .header("content-type", "application/json")
                .body(Full::new(Bytes::from(b.to_owned())))
                .unwrap(),
            None => builder.body(Full::new(Bytes::new())).unwrap(),
        };
        let res = Arc::clone(&w.app).handle(req).await;
        assert_eq!(res.status(), 401, "{method} {path}");
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            problem_body(&bytes, "sign-in"),
            signed_out_body(),
            "{method} {path}"
        );
    }
    assert_eq!(w.workshop.asked("/wizard/who"), 0);
    assert!(w.model.asked().is_empty());
}

/// The serve path over a real connection (#2091): the table is the
/// server, so what answers on the wire is what the arms answer. The
/// health call, the page 404 with its bytes, and a HEAD that comes back
/// with the body emptied and the content length standing, as hyper sent
/// no HEAD body on the wire either.
#[tokio::test]
async fn the_served_socket_answers_from_the_table() {
    let w = world(Vec::new());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(Arc::clone(&w.app).serve(listener));
    let client = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
        .build_http();
    let get = |path: String, method: &'static str| {
        let client = client.clone();
        async move {
            let res = client
                .request(
                    Request::builder()
                        .method(method)
                        .uri(format!("http://{addr}{path}"))
                        .body(Full::new(Bytes::new()))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = res.status().as_u16();
            let headers = res.headers().clone();
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            (status, headers, bytes)
        }
    };
    let (s, hd, b) = get("/health".into(), "GET").await;
    assert_eq!(s, 200);
    assert_eq!(b.as_ref(), b"ok");
    for (name, value) in [
        ("cache-control", "no-store"),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        (
            "content-security-policy",
            "default-src 'none'; frame-ancestors 'none'",
        ),
    ] {
        assert_eq!(hd.get(name).unwrap().to_str().unwrap(), value, "{name}");
    }
    let (s, _, b) = get("/api/acme/drafts".into(), "GET").await;
    assert_eq!(s, 401);
    assert_eq!(problem_body(&b, "sign-in"), signed_out_body());
    let (s, gh, b) = get("/no/such/page".into(), "GET").await;
    assert_eq!(s, 404);
    assert_eq!(
        problem_body(&b, "not-found"),
        json!({"title": "There is no such page.", "status": 404, "error": "There is no such page."})
    );
    let (s, hh, hb) = get("/no/such/page".into(), "HEAD").await;
    assert_eq!(s, 404);
    assert!(hb.is_empty());
    assert_eq!(
        hh.get("content-length").unwrap(),
        gh.get("content-length").unwrap()
    );
}

/// The cached route table must not keep the App alive: the table's arms
/// hold the App through their state, so a strong cache is a cycle and an
/// App that never ends. A filled table with no other owner leaves the App
/// droppable (#2144).
#[tokio::test]
async fn an_app_can_end_while_its_table_is_cached() {
    let w = world(Vec::new());
    let app = Arc::clone(&w.app);
    let weak = Arc::downgrade(&app);
    // One call through handle fills the table.
    let res = Arc::clone(&app)
        .handle(
            Request::get("/health")
                .body(Full::new(Bytes::new()))
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), 200);
    drop(res);
    drop(w);
    drop(app);
    assert!(
        weak.upgrade().is_none(),
        "the cached table kept the App alive"
    );
}

/// The call after an ended table answers as well: `handle` takes its
/// service from `table`, and the first call's service ends with the
/// call, so the second call builds a fresh table and answers 200 from
/// it. The App still ends with the world afterwards: the rebuilt table
/// keeps no App of its own (#2144).
#[tokio::test]
async fn a_second_call_answers_after_its_table_ended() {
    let w = world(Vec::new());
    let app = Arc::clone(&w.app);
    let weak = Arc::downgrade(&app);
    for call in 1..=2 {
        let res = Arc::clone(&app)
            .handle(
                Request::get("/health")
                    .body(Full::new(Bytes::new()))
                    .unwrap(),
            )
            .await;
        assert_eq!(res.status(), 200, "call {call}");
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(bytes.as_ref(), b"ok", "call {call}");
    }
    drop(w);
    drop(app);
    assert!(
        weak.upgrade().is_none(),
        "the rebuilt table kept the App alive"
    );
}

/// The per-draft arms take any method and check it themselves, as the
/// draft arm of the api did: the method they have is the draft's or
/// the verb's, and every other method answers "There is no such
/// call." after the preamble and the row, never a 405 (#2091).
#[tokio::test]
async fn a_wrong_method_on_a_per_draft_path_answers_no_such_call() {
    let w = world(Vec::new());
    let (id, _) = w.start("bug").await;
    let base = format!("/api/acme/drafts/{id}");
    for (method, path, body) in [
        ("POST", base.clone(), Some(json!({}))),
        ("GET", format!("{base}/say"), None),
        ("GET", format!("{base}/change"), None),
        ("GET", format!("{base}/keep"), None),
        ("GET", format!("{base}/file"), None),
        ("DELETE", format!("{base}/keep"), None),
    ] {
        let (s, a) = w.ask(method, &path, body).await;
        assert_eq!(s, 404, "{method} {path}");
        assert_eq!(a["error"], "There is no such call.", "{method} {path}");
    }
    // The preamble and the row run before the method: a verb on a
    // draft that is not there is still no draft, and so is a DELETE on
    // the collection's own word, which is not a draft either.
    for path in ["/api/acme/drafts/999/say", "/api/acme/drafts/discard-all"] {
        let (s, a) = w.ask("DELETE", path, None).await;
        assert_eq!(s, 404, "{path}");
        assert_eq!(a["error"], "There is no such draft.", "{path}");
    }
}

#[tokio::test]
async fn change_supersedes_later_lines() {
    let w = world(vec![
        says("Which part?"),
        says("What should change there?"),
        says("Which part, then?"),
    ]);
    let (id, v) = w.start("feature").await;
    let v = w.say(id, v, "a row per day").await;
    let v = w.say(id, v, "the token panel").await;
    let (s, a) = w
        .ask(
            "POST",
            &format!("/api/acme/drafts/{id}/change"),
            Some(json!({"step": 2, "version": v})),
        )
        .await;
    assert_eq!(s, 200, "{a}");
    assert_eq!(a["superseded"], 2);
    let v = a["version"].as_u64().unwrap();
    w.say(id, v, "the activity panel").await;
    let (_, shown) = w.show(id).await;
    let lines = shown["lines"].as_array().unwrap();
    let superseded: Vec<&str> = lines
        .iter()
        .filter(|l| l["superseded"] == true)
        .map(|l| l["text"].as_str().unwrap())
        .collect();
    assert_eq!(superseded, ["the token panel", "What should change there?"]);
    // The model was not given what was changed.
    let asked = w.model.asked();
    let sent = common::all_text(asked.last().unwrap());
    assert!(!sent.contains("the token panel"));
    assert!(sent.contains("the activity panel"));
    assert!(sent.contains("a row per day"));
}

#[tokio::test]
async fn change_before_the_card_leaves_nothing_to_file() {
    let (w, id, v) = filed_world().await;
    let (_, shown) = w.show(id).await;
    assert!(shown["draft"]["title"].is_string());
    // Back to the answer the card followed.
    let (s, a) = w
        .ask(
            "POST",
            &format!("/api/acme/drafts/{id}/change"),
            Some(json!({"step": 2, "version": v})),
        )
        .await;
    assert_eq!(s, 200, "{a}");
    assert_eq!(a["card_cleared"], true);
    let v = a["version"].as_u64().unwrap();
    let (_, shown) = w.show(id).await;
    assert_eq!(shown["draft"]["version"].as_u64(), Some(v));
    assert_eq!(shown["draft"]["title"], Value::Null);
    assert_eq!(shown["draft"]["body"], Value::Null);
    assert_eq!(shown["draft"]["part"], Value::Null);
    let (s, a) = w
        .ask(
            "POST",
            &format!("/api/acme/drafts/{id}/file"),
            Some(json!({"version": v})),
        )
        .await;
    assert_eq!((s, a["error"].as_str()), (409, Some(web::NOTHING_TO_FILE)));
    assert_eq!(w.workshop.asked("/wizard/file"), 0);
}

#[tokio::test]
async fn sweep_deletes_a_31_day_draft_but_not_a_filed_one() {
    let w = world(Vec::new());
    let store = w.app.store();
    let old = store
        .new_draft("acme", "ann", Kind::Bug, NOW - 31 * DAY)
        .unwrap();
    let filed = store
        .new_draft("acme", "ann", Kind::Bug, NOW - 31 * DAY)
        .unwrap();
    store
        .mark_filed(filed, 9, "https://github.com/acme/app/issues/9")
        .unwrap();
    let soon = store
        .new_draft("acme", "ann", Kind::Bug, NOW - 28 * DAY)
        .unwrap();
    assert_eq!(store.sweep(NOW).unwrap(), 1);
    assert!(store.draft(old).unwrap().is_none());
    assert!(store.draft(filed).unwrap().is_some());
    let (_, list) = w.ask("GET", "/api/acme/drafts", None).await;
    assert_eq!(list["drafts"][0]["id"], soon);
    assert_eq!(
        list["drafts"][0]["expiry"],
        json!({"state": "soon", "days_left": 2})
    );
}

#[tokio::test]
async fn a_limit_hit_keeps_the_draft_and_says_which() {
    let limits = WizardLimits {
        messages_per_draft: 1,
        ..WizardLimits::default()
    };
    let w = world_with(limits, vec![says("Tell me more.")]);
    let (id, v) = w.start("bug").await;
    let v = w.say(id, v, "the panel is empty").await;
    let (s, a) = w
        .ask(
            "POST",
            &format!("/api/acme/drafts/{id}/say"),
            Some(json!({"text": "since Monday", "version": v})),
        )
        .await;
    assert_eq!(s, 429);
    let why = a["error"].as_str().unwrap();
    assert!(why.contains("reached its length"), "{why}");
    assert!(why.contains("Your draft is kept"), "{why}");
    w.app.settled().await;
    assert_eq!(w.model.calls(), 1);
    let (s, shown) = w.show(id).await;
    assert_eq!(s, 200);
    let lines = shown["lines"].as_array().unwrap();
    assert_eq!(lines.last().unwrap()["who"], "note");
    assert_eq!(lines.last().unwrap()["text"], why);
    assert_eq!(shown["draft"]["version"], v);
    // The rate per person says its own words.
    let limits = WizardLimits {
        messages_per_10_minutes: 1,
        ..WizardLimits::default()
    };
    let w = world_with(limits, vec![says("Tell me more.")]);
    let (id, v) = w.start("bug").await;
    let v = w.say(id, v, "the panel is empty").await;
    let (s, a) = w
        .ask(
            "POST",
            &format!("/api/acme/drafts/{id}/say"),
            Some(json!({"text": "since Monday", "version": v})),
        )
        .await;
    assert_eq!(s, 429);
    assert!(a["error"].as_str().unwrap().contains("wait a few minutes"));
    // Ten minutes on, it is taken.
    w.clock.fetch_add(601, Ordering::Relaxed);
    w.model.push(vec![says("Since when?")]);
    w.say(id, v, "since Monday").await;
    assert_eq!(w.model.calls(), 2);
}

#[tokio::test]
async fn pages_send_frame_ancestors_of_their_dashboard_only() {
    let dir = testing::TestDir::new("wizard-web-pages");
    let github = fake::start();
    let workshop = fake::start();
    let f = Workshop::new(
        &workshop.url,
        "http://industry.example.org",
        Secret::new("k"),
    )
    .unwrap();
    let mut app = App::new(
        Shared::default(),
        common::store(&dir),
        f,
        WizardLimits::default(),
    );
    let (a, _) = common::tools(&dir.join("a"), &github.url);
    let (b, _) = common::tools(&dir.join("b"), &github.url);
    app.add("acme", a, Some("http://acme.example.org".to_owned()));
    app.add("beta", b, None);
    let app = Arc::new(app);
    let get = |path: &str| {
        let app = Arc::clone(&app);
        let req = Request::get(path).body(Full::new(Bytes::new())).unwrap();
        async move { app.handle(req).await }
    };
    let res = get("/f/acme").await;
    assert_eq!(res.status(), 200);
    let csp = res.headers()["content-security-policy"]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        csp.ends_with("frame-ancestors http://acme.example.org"),
        "{csp}"
    );
    assert_eq!(csp.matches("frame-ancestors").count(), 1);
    assert!(!csp.contains("beta"));
    let res = get("/f/beta").await;
    let csp = res.headers()["content-security-policy"]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(csp.ends_with("frame-ancestors 'none'"), "{csp}");
    assert_eq!(get("/f/other").await.status(), 404);
    // The API's answers may not be framed at all.
    let res = get("/api/acme/drafts").await;
    let csp = res.headers()["content-security-policy"]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
    // Without a session nothing is asked of workshop.
    assert_eq!(res.status(), 401);
    assert!(workshop.seen().is_empty());
}

#[tokio::test]
async fn session_takes_the_code_through_workshop() {
    let w = world(Vec::new());
    w.workshop
        .set("/wizard/take", 200, &json!({"session": "new-session"}));
    let req = Request::post("/api/acme/session")
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(
            json!({"code": "one-use", "verifier": "made-in-frame"}).to_string(),
        )))
        .unwrap();
    let res = Arc::clone(&w.app).handle(req).await;
    assert_eq!(res.status(), 200);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["session"], "new-session");
    let sent = w.workshop.seen();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].path, "/wizard/take");
    assert_eq!(sent[0].headers["x-industry-wizard"], "wizard-key");
    let body: Value = serde_json::from_str(&sent[0].body).unwrap();
    assert_eq!(
        body,
        json!({"code": "one-use", "verifier": "made-in-frame"})
    );
    // No session header is needed, and none was sent on.
    assert!(!sent[0].headers.contains_key("x-industry-session"));
}

#[tokio::test]
async fn the_stream_gives_the_lines_after_the_one_named() {
    let w = world(vec![says("What went wrong?")]);
    let (id, v) = w.start("bug").await;
    w.say(id, v, "the panel is empty").await;
    let req = Request::get(format!("/api/acme/drafts/{id}?after=1"))
        .header("x-industry-session", SESSION)
        .body(Full::new(Bytes::new()))
        .unwrap();
    let res = Arc::clone(&w.app).handle(req).await;
    assert_eq!(res.status(), 200);
    let mut body = res.into_body();
    let frame = body.frame().await.unwrap().unwrap();
    let line: Value = serde_json::from_slice(frame.data_ref().unwrap()).unwrap();
    assert_eq!(line["seq"], 2);
    assert_eq!(line["who"], "wizard");
}

#[tokio::test]
async fn file_while_a_turn_runs_is_busy() {
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let w = world_gated(WizardLimits::default(), talk(), Some(Arc::clone(&gate)));
    w.github.set("/search/issues", 200, &json!({"items": []}));
    w.workshop
        .set("/wizard/file", 200, &json!({"number": 3, "url": "u"}));
    let (id, v) = w.start("feature").await;
    gate.add_permits(2);
    let v = w.say(id, v, "I want tokens per day").await;
    // This turn proposes, and waits at its first call.
    let (s, a) = w.say_only(id, v, "yes, the token panel").await;
    assert_eq!(s, 202, "{a}");
    let now = a["version"].as_u64().unwrap();
    let (s, a) = w
        .ask(
            "POST",
            &format!("/api/acme/drafts/{id}/file"),
            Some(json!({"version": now})),
        )
        .await;
    assert_eq!(s, 409, "{a}");
    assert_eq!(a["error"], web::BUSY_FILE);
    assert_eq!(w.workshop.asked("/wizard/file"), 0);
    gate.add_permits(2);
    w.app.settled().await;
}

#[tokio::test]
async fn a_press_from_before_propose_ticket_is_stale() {
    let w = world(talk());
    w.github.set("/search/issues", 200, &json!({"items": []}));
    w.workshop
        .set("/wizard/file", 200, &json!({"number": 3, "url": "u"}));
    let (id, v) = w.start("feature").await;
    let v = w.say(id, v, "I want tokens per day").await;
    let (s, a) = w.say_only(id, v, "yes, the token panel").await;
    assert_eq!(s, 202);
    let before = a["version"].as_u64().unwrap();
    w.app.settled().await;
    let path = format!("/api/acme/drafts/{id}/file");
    let (s, a) = w.ask("POST", &path, Some(json!({"version": before}))).await;
    assert_eq!(s, 409, "{a}");
    assert_eq!(a["stale"], true);
    assert_eq!(w.workshop.asked("/wizard/file"), 0);
    let now = w.show(id).await.1["draft"]["version"].as_u64().unwrap();
    assert!(now > before);
    let (s, _) = w.ask("POST", &path, Some(json!({"version": now}))).await;
    assert_eq!(s, 200);
}

#[tokio::test]
async fn propose_on_a_filed_draft_leaves_the_title_and_body() {
    let (w, id, v) = filed_world().await;
    let (s, _) = w
        .ask(
            "POST",
            &format!("/api/acme/drafts/{id}/file"),
            Some(json!({"version": v})),
        )
        .await;
    assert_eq!(s, 200);
    let before = w.app.store().draft(id).unwrap().unwrap();
    let mut changed = propose_call();
    changed.args["title"] = json!("Something else entirely");
    let tools = &w.app.sites()["acme"].tools;
    let got =
        wizard::tools::run(tools, w.app.store(), id, &changed, &Shaping::default(), NOW).await;
    assert!(got["error"].as_str().unwrap().contains("filed"), "{got}");
    let after = w.app.store().draft(id).unwrap().unwrap();
    assert_eq!(after.title, before.title);
    assert_eq!(after.body, before.body);
    assert_eq!(after.version, before.version);
}

#[tokio::test]
async fn the_stream_ends_when_the_draft_is_gone() {
    let w = world(Vec::new());
    let (id, _) = w.start("bug").await;
    let req = Request::get(format!("/api/acme/drafts/{id}?after=0"))
        .header("x-industry-session", SESSION)
        .body(Full::new(Bytes::new()))
        .unwrap();
    let res = Arc::clone(&w.app).handle(req).await;
    assert!(
        res.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("frame-ancestors 'none'")
    );
    let mut body = res.into_body();
    let first = body.frame().await.unwrap().unwrap();
    let v: Value = serde_json::from_slice(first.data_ref().unwrap()).unwrap();
    assert_eq!(v["version"], 1);
    w.app.store().discard(id).unwrap();
    let last = body.frame().await.unwrap().unwrap();
    let v: Value = serde_json::from_slice(last.data_ref().unwrap()).unwrap();
    assert_eq!(v["gone"], true);
    assert!(body.frame().await.is_none());
}

/// What a held workshop's filings tell the test: each one says it arrived
/// and then waits for the test to let it go, so a test acts mid-filing by
/// what happened, not by how long it waited.
struct Filings {
    filed: std::sync::atomic::AtomicUsize,
    arrived: tokio::sync::Notify,
    go: tokio::sync::Semaphore,
}

impl Filings {
    /// Waits until a filing reached the workshop.
    async fn arrived(&self) {
        tokio::time::timeout(std::time::Duration::from_secs(30), self.arrived.notified())
            .await
            .expect("no filing reached the workshop");
    }

    /// Lets one filing answer.
    fn go(&self) {
        self.go.add_permits(1);
    }

    fn filed(&self) -> usize {
        self.filed.load(Ordering::Relaxed)
    }
}

/// workshop that holds each filing: `who` answers at once, `file` once the
/// test lets it go.
fn held_workshop(filings: Arc<Filings>) -> String {
    use hyper::service::service_fn;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let filings = Arc::clone(&filings);
            tokio::spawn(async move {
                let service = service_fn(move |req: Request<hyper::body::Incoming>| {
                    let filings = Arc::clone(&filings);
                    async move {
                        let body = if req.uri().path() == "/wizard/file" {
                            filings.arrived.notify_one();
                            filings.go.acquire().await.unwrap().forget();
                            filings.filed.fetch_add(1, Ordering::Relaxed);
                            json!({"number": 21, "url": "https://github.com/acme/app/issues/21"})
                        } else {
                            who("ann", true, true, "public")
                        };
                        Ok::<_, std::convert::Infallible>(hyper::Response::new(Full::new(
                            Bytes::from(body.to_string()),
                        )))
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    url
}

/// A world whose workshop holds each filing until the test lets it go.
fn held_world(name: &str) -> (World, Arc<Filings>) {
    let dir = testing::TestDir::new(&format!("wizard-{name}"));
    let github = fake::start();
    github.set("/search/issues", 200, &json!({"items": []}));
    let filings = Arc::new(Filings {
        filed: std::sync::atomic::AtomicUsize::new(0),
        arrived: tokio::sync::Notify::new(),
        go: tokio::sync::Semaphore::new(0),
    });
    let url = held_workshop(Arc::clone(&filings));
    let (tools, _) = common::tools(&dir, &github.url);
    let model = Arc::new(Script::new(talk()));
    let f = Workshop::new(&url, "http://industry.example.org", Secret::new("k")).unwrap();
    let mut app = App::new(
        Shared(Arc::clone(&model), None),
        common::store(&dir),
        f,
        WizardLimits::default(),
    )
    .with_clock(|| NOW);
    app.add("acme", tools, None);
    let w = World {
        app: Arc::new(app),
        model,
        workshop: fake::start(),
        github,
        clock: Arc::new(AtomicI64::new(NOW)),
        _dir: dir,
    };
    (w, filings)
}

#[tokio::test]
async fn a_press_whose_page_goes_away_still_files_and_frees_the_draft() {
    let (w, filings) = held_world("web-gone");
    let (id, v) = w.start("feature").await;
    let v = w.say(id, v, "I want tokens per day").await;
    let v = w.say(id, v, "yes, the token panel").await;
    let req = Request::post(format!("/api/acme/drafts/{id}/file"))
        .header("x-industry-session", SESSION)
        .body(Full::new(Bytes::from(json!({"version": v}).to_string())))
        .unwrap();
    let press = tokio::spawn(Arc::clone(&w.app).handle(req));
    filings.arrived().await;
    // The page goes away while workshop files.
    press.abort();
    filings.go();
    let mut filed = None;
    for _ in 0..100 {
        filed = w.app.store().draft(id).unwrap().unwrap().filed_number;
        if filed.is_some() && !w.app.filing_kept(id) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(filed, Some(21));
    assert_eq!(filings.filed(), 1);
    assert!(!w.app.filing_kept(id));
    let (_, a) = w.say_only(id, v, "one more thing").await;
    assert_ne!(a["error"], web::BUSY, "{a}");
}

#[tokio::test]
async fn a_draft_being_filed_is_not_discarded() {
    let (w, filings) = held_world("web-held");
    let (id, v) = w.start("feature").await;
    let v = w.say(id, v, "I want tokens per day").await;
    let v = w.say(id, v, "yes, the token panel").await;
    let (other, _) = w.start("bug").await;
    let req = Request::post(format!("/api/acme/drafts/{id}/file"))
        .header("x-industry-session", SESSION)
        .body(Full::new(Bytes::from(json!({"version": v}).to_string())))
        .unwrap();
    let press = tokio::spawn(Arc::clone(&w.app).handle(req));
    filings.arrived().await;
    let (s, a) = w
        .ask("DELETE", &format!("/api/acme/drafts/{id}"), None)
        .await;
    assert_eq!((s, a["error"].as_str()), (409, Some(web::BUSY)));
    // Discard-all leaves the draft being filed and counts only the others.
    let (s, a) = w
        .ask(
            "POST",
            "/api/acme/drafts/discard-all",
            Some(json!({"count": 2})),
        )
        .await;
    assert_eq!(s, 200, "{a}");
    assert_eq!(
        (a["discarded"].as_u64(), a["filing"].as_u64()),
        (Some(1), Some(1))
    );
    assert!(w.app.store().draft(other).unwrap().is_none());
    filings.go();
    let res = press.await.unwrap();
    assert_eq!(res.status().as_u16(), 200);
    assert_eq!(filings.filed(), 1);
    assert_eq!(
        w.app.store().draft(id).unwrap().unwrap().filed_number,
        Some(21)
    );
    assert!(!w.app.filing_kept(id));
}

/// The workshop mints a factory's read token only for a session it takes
/// (#1311), so the session of a call the workshop just took is the one the
/// token is asked with, at once the first time: a private repository's
/// checkout needs it.
#[tokio::test]
async fn a_call_s_session_is_what_the_read_token_is_asked_with() {
    let dir = testing::TestDir::new("wizard-web-token");
    let github = fake::start();
    let workshop = fake::start();
    workshop.set("/wizard/who", 200, &who("ann", true, true, "public"));
    workshop.set(
        "/wizard/token",
        200,
        &json!({"token": "read-token", "expires": 4_070_908_800_u64}),
    );
    let reach = |key: &str| {
        Workshop::new(
            &workshop.url,
            "http://industry.example.org",
            Secret::new(key),
        )
        .unwrap()
    };
    let (mut tools, _) = common::tools(&dir, &github.url);
    // No git: the checkout's refresh fails at once and reaches no network.
    tools.checkout =
        Arc::new(wizard::tools::Checkout::at(&dir.join("checkout"), "acme/app").with_git("false"));
    tools.token = Arc::new(wizard::Token::from_workshop(
        Arc::new(reach("wizard-key")),
        "acme",
    ));
    let mut app = App::new(
        Shared(Arc::new(Script::new(Vec::new())), None),
        common::store(&dir),
        reach("wizard-key"),
        WizardLimits::default(),
    )
    .with_clock(|| NOW);
    app.add("acme", tools, Some("http://acme.example.org".to_owned()));
    let app = Arc::new(app);
    assert_eq!(workshop.asked("/wizard/token"), 0);
    let req = Request::builder()
        .method("GET")
        .uri("/api/acme/drafts")
        .header("x-industry-session", SESSION)
        .body(Full::new(Bytes::new()))
        .unwrap();
    let res = Arc::clone(&app).handle(req).await;
    assert_eq!(res.status().as_u16(), 200);
    for _ in 0..200 {
        if workshop.asked("/wizard/token") > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let seen = workshop.seen();
    let ask = seen
        .iter()
        .find(|s| s.path == "/wizard/token")
        .expect("the token was asked");
    assert_eq!(ask.headers["x-industry-session"], SESSION);
    let held = app.sites()["acme"].tools.token().await.unwrap();
    assert_eq!(held.expose(), "read-token");
    assert_eq!(workshop.asked("/wizard/token"), 1, "held, not asked again");
}

#[tokio::test]
async fn a_turn_runs_when_the_workshop_cannot_read_the_skills() {
    let w = world(vec![says("Tell me more.")]);
    w.workshop.set(
        "/wizard/skills",
        503,
        &json!({"error": "the factory's skills could not be read"}),
    );
    let (id, v) = w.start("feature").await;
    w.say(id, v, "a row per day").await;
    assert_eq!(w.workshop.asked("/wizard/skills"), 1);
    let system = common::system(&w.model.asked()[0][0]).to_owned();
    assert!(!system.contains("## From the plugin"), "{system}");
    let (_, shown) = w.show(id).await;
    assert_eq!(
        shown["lines"].as_array().unwrap().last().unwrap()["text"],
        "Tell me more."
    );
    assert_eq!(shown["draft"]["shaped_with"], json!([]));
}

/// A draft a plugin shaped stays shaped: a ticket proposed in a later turn
/// whose skills could not be read still says "Shaped with" and records what
/// shaped the draft. A draft never shaped says nothing of plugins.
#[tokio::test]
async fn a_ticket_after_a_shaped_turn_keeps_shaped_with() {
    for earlier in [true, false] {
        let w = world(vec![
            calls(vec![memory_call(), propose_call()]),
            says("Look at the card."),
            calls(vec![propose_call()]),
            says("I changed the card."),
        ]);
        if earlier {
            let sample: Value = serde_json::from_str(include_str!(
                "../../../factory-api/tests/fixtures/plugin-skills.json"
            ))
            .unwrap();
            w.workshop.set("/wizard/skills", 200, &sample);
        } else {
            w.workshop.set(
                "/wizard/skills",
                200,
                &json!({"api": 1, "chat": "wizard", "skills": []}),
            );
        }
        let (id, v) = w.start("feature").await;
        let v = w.say(id, v, "a row per day").await;
        w.workshop.set(
            "/wizard/skills",
            503,
            &json!({"error": "the factory's skills could not be read"}),
        );
        w.say(id, v, "one row per factory too").await;
        assert_eq!(w.workshop.asked("/wizard/skills"), 2);
        let system = common::system(&w.model.asked()[2][0]).to_owned();
        assert!(!system.contains("## From the plugin"), "{system}");
        let versions = w.app.store().ticket_versions(id).unwrap();
        assert_eq!(versions.len(), 2, "{versions:?}");
        let (_, shown) = w.show(id).await;
        if earlier {
            assert_eq!(shown["draft"]["shaped_with"], json!(["Spec interview"]));
            assert_eq!(versions[1].shaped_with, versions[0].shaped_with);
            assert_eq!(versions[1].shaped, versions[0].shaped);
            assert!(!versions[1].shaped.is_empty());
        } else {
            assert_eq!(shown["draft"]["shaped_with"], json!([]));
            assert!(versions[1].shaped.is_empty() && versions[1].shaped_with.is_empty());
        }
    }
}

/// A draft stays shaped when its shaped turn proposed no ticket: a ticket of
/// a later turn whose skills could not be read still says "Shaped with".
#[tokio::test]
async fn a_ticket_after_a_shaped_turn_with_no_ticket_keeps_shaped_with() {
    let w = world(vec![
        says("Tell me more."),
        calls(vec![memory_call(), propose_call()]),
        says("Look at the card."),
    ]);
    let sample: Value = serde_json::from_str(include_str!(
        "../../../factory-api/tests/fixtures/plugin-skills.json"
    ))
    .unwrap();
    w.workshop.set("/wizard/skills", 200, &sample);
    let (id, v) = w.start("feature").await;
    let v = w.say(id, v, "a row per day").await;
    assert!(w.app.store().ticket_versions(id).unwrap().is_empty());
    w.workshop.set(
        "/wizard/skills",
        503,
        &json!({"error": "the factory's skills could not be read"}),
    );
    w.say(id, v, "one row per factory too").await;
    let (_, shown) = w.show(id).await;
    assert_eq!(shown["draft"]["shaped_with"], json!(["Spec interview"]));
    let versions = w.app.store().ticket_versions(id).unwrap();
    assert_eq!(versions[0].shaped_with, ["Spec interview"]);
}

#[tokio::test]
async fn the_draft_says_which_plugins_shaped_its_ticket() {
    let w = world(vec![
        calls(vec![memory_call(), propose_call()]),
        says("Look at the card."),
    ]);
    let sample: Value = serde_json::from_str(include_str!(
        "../../../factory-api/tests/fixtures/plugin-skills.json"
    ))
    .unwrap();
    w.workshop.set("/wizard/skills", 200, &sample);
    let (id, v) = w.start("feature").await;
    w.say(id, v, "a row per day").await;
    let asked: Vec<_> = w
        .workshop
        .seen()
        .into_iter()
        .filter(|s| s.path == "/wizard/skills")
        .collect();
    assert_eq!(asked[0].query, "factory=acme&chat=wizard");
    assert_eq!(asked[0].headers["x-industry-wizard"], "wizard-key");
    let (_, shown) = w.show(id).await;
    assert_eq!(shown["draft"]["shaped_with"], json!(["Spec interview"]));
}

// --- the typed answers beside the loose body (IND-G4a, tehas-obeya#329) -----------

use wire::Visibility;
use wizard::{Answer, Filed, ReadToken, Standing};

/// The typed reads answer what the loose reads take, on the bytes the
/// workshop's fakes answer: the standing of the who fake's bytes, the
/// session of the take's, the filing's two fields, and the token as
/// token.rs pins its bytes. The client's own reads above are what these
/// tie to.
#[tokio::test]
async fn the_typed_reads_answer_the_bytes_the_fakes_answer() {
    let fake = fake::start();
    fake.set(
        "/wizard/who",
        200,
        &json!({"login": "ann", "can_read": true, "can_file": false, "visibility": "public"}),
    );
    fake.set("/wizard/take", 200, &json!({"session": "new-session"}));
    fake.set("/wizard/file", 200, &json!({"number": 3, "url": "u"}));
    let w = Workshop::new(
        &fake.url,
        "http://industry.example.org",
        Secret::new("wizard-key"),
    )
    .unwrap();
    let a = w.who(SESSION, "acme").await.unwrap();
    assert_eq!(
        a.standing(),
        Some(Standing {
            login: "ann".into(),
            can_read: true,
            can_file: false,
            visibility: Visibility::Public,
        })
    );
    assert_eq!(a.session(), None, "a standing is no take");
    let a = w.take("one-use", "made-in-frame").await.unwrap();
    assert_eq!(a.session(), Some("new-session"));
    let a = w.file(SESSION, "acme", "d", "t", "b").await.unwrap();
    assert_eq!(
        a.filed(),
        Some(Filed {
            number: 3,
            url: "u".into(),
        })
    );
    // The token's bytes, as token.rs pins them: the secret and its end,
    // `expires_at` passed by with the body and read by no one.
    let a = Answer {
        status: 200,
        body: json!({"token": "read-token", "expires_at": "2027-01-15T08:00:00Z",
                     "expires": 4_070_908_800_u64}),
    };
    assert_eq!(
        a.token(),
        Some(ReadToken {
            token: Secret::new("read-token"),
            expires: 4_070_908_800,
        })
    );
    // A body with an `error` and no title says nothing: the workshop's
    // refusals say their sentence in the title alone (#2187).
    let a = Answer {
        status: 400,
        body: json!({"error": "the body is not a JSON object"}),
    };
    assert_eq!(a.error(), None);
    assert_eq!(a.standing(), None);
    // A problem's sentence is its title (#2093), whatever else it carries.
    let a = Answer {
        status: 409,
        body: json!({"title": "the draft was filed", "status": 409}),
    };
    assert_eq!(a.error(), Some("the draft was filed"));
    let a = Answer {
        status: 409,
        body: json!({"title": "the draft was filed", "error": "older words"}),
    };
    assert_eq!(a.error(), Some("the draft was filed"));
}

/// A body that is no answer is refused typed, and the loose bytes are
/// what they were, so the loose reads answer exactly as before: a `who`
/// answer that never said `can_read` still fails the call closed at 403,
/// and its login still reads.
#[tokio::test]
async fn a_body_that_is_no_answer_is_refused_typed_and_answered_loose_as_before() {
    for bad in [
        json!(null),
        json!("no object"),
        json!([]),
        json!({}),
        json!({"login": "", "can_read": true, "can_file": true, "visibility": "public"}),
        json!({"login": null, "can_read": true, "can_file": true, "visibility": "public"}),
        json!({"login": "ann", "can_read": "true", "can_file": true, "visibility": "public"}),
        json!({"login": "ann", "can_read": true, "can_file": true, "visibility": 42}),
        json!({"login": "ann", "can_read": true, "can_file": true}),
        json!({"token": "", "expires": 1}),
        json!({"token": null, "expires": 1}),
        json!({"token": "t"}),
        json!({"token": "t", "expires": "1"}),
        json!({"session": null}),
        json!({"number": 0, "url": "u"}),
        json!({"number": null, "url": "u"}),
        json!({"number": 3}),
    ] {
        let a = Answer {
            status: 200,
            body: bad.clone(),
        };
        assert_eq!(a.standing(), None, "{bad}");
        assert_eq!(a.token(), None, "{bad}");
        assert_eq!(a.session(), None, "{bad}");
        assert_eq!(a.filed(), None, "{bad}");
        // The loose bytes are untouched: the typed refusal read them, it
        // did not change them.
        assert_eq!(a.body, bad);
    }
    // The loose fail closed is as it was: a standing field the workshop
    // did not answer is not taken as allowed, and the call ends 403.
    let w = world(Vec::new());
    w.workshop.set(
        "/wizard/who",
        200,
        &json!({"login": "ann", "can_file": true, "visibility": "public"}),
    );
    let (s, v) = w.ask("GET", "/api/acme/drafts", None).await;
    assert_eq!(s, 403, "{v}");
    // A `visibility` the route wrote another way reads private loose, as
    // it did, and nothing typed.
    let w = world(Vec::new());
    w.workshop
        .set("/wizard/who", 200, &json!({"visibility": null}));
    let (s, _) = w.ask("GET", "/api/acme/drafts", None).await;
    assert_eq!(
        s, 502,
        "no login to read: the workshop's answer is no person"
    );
}

/// A message whose use cannot be counted is one the limits cannot see, so it
/// is refused before it is kept or answered, and none gets past the limit.
#[tokio::test]
async fn a_message_that_cannot_be_counted_is_refused() {
    let limits = WizardLimits {
        messages_per_10_minutes: 1,
        ..WizardLimits::default()
    };
    let w = world_with(limits, vec![says("Tell me more.")]);
    let (id, v) = w.start("bug").await;
    w.counts_fail();
    let mut v = v;
    for _ in 0..2 {
        let (s, a) = w.say_only(id, v, "the panel is empty").await;
        assert_eq!(s, 503, "{a}");
        assert_eq!(a["error"], web::UNCOUNTED);
        v = a["version"].as_u64().unwrap();
    }
    w.app.settled().await;
    assert_eq!(w.model.calls(), 0);
    let (_, shown) = w.show(id).await;
    assert_eq!(shown["lines"], json!([]), "{shown}");
    assert_eq!(shown["draft"]["version"], v);
    w.count_again();
    let v = w.say(id, v, "the panel is empty").await;
    let (s, a) = w.say_only(id, v, "since Monday").await;
    assert_eq!(s, 429, "{a}");
    assert_eq!(w.model.calls(), 1);
}

/// A filing whose use cannot be counted is not filed, so the filings a day
/// stay within the limit.
#[tokio::test]
async fn a_filing_that_cannot_be_counted_is_refused() {
    let limits = WizardLimits {
        filed_per_person_per_day: 1,
        ..WizardLimits::default()
    };
    let (w, id, v) = filed_world_with(limits).await;
    let path = format!("/api/acme/drafts/{id}/file");
    w.counts_fail();
    let (s, a) = w.ask("POST", &path, Some(json!({"version": v}))).await;
    assert_eq!(s, 503, "{a}");
    assert_eq!(a["error"], web::UNCOUNTED);
    assert_eq!(w.workshop.asked("/wizard/file"), 0);
    let (_, shown) = w.show(id).await;
    assert_eq!(shown["draft"]["filed_number"], Value::Null);
    w.count_again();
    let v = shown["draft"]["version"].as_u64().unwrap();
    let (s, a) = w.ask("POST", &path, Some(json!({"version": v}))).await;
    assert_eq!(s, 200, "{a}");
    // The one filing of the day was counted: the next draft is refused.
    w.model.push(talk());
    let (id, v) = w.start("feature").await;
    let v = w.say(id, v, "I want tokens per day").await;
    let v = w.say(id, v, "yes, the token panel").await;
    let (s, a) = w
        .ask(
            "POST",
            &format!("/api/acme/drafts/{id}/file"),
            Some(json!({"version": v})),
        )
        .await;
    assert_eq!(s, 429, "{a}");
    assert_eq!(w.workshop.asked("/wizard/file"), 1);
}

/// A press the workshop says filed nothing gives its use back, so pressing
/// again is not refused by the limit.
#[tokio::test]
async fn a_filing_the_workshop_refuses_is_not_counted() {
    let limits = WizardLimits {
        filed_per_person_per_day: 1,
        ..WizardLimits::default()
    };
    let (w, id, v) = filed_world_with(limits).await;
    let path = format!("/api/acme/drafts/{id}/file");
    w.workshop.set(
        "/wizard/file",
        401,
        &json!({"error": "GitHub does not accept your sign-in. Sign in again."}),
    );
    let (s, a) = w.ask("POST", &path, Some(json!({"version": v}))).await;
    assert_eq!(s, 401, "{a}");
    w.workshop.set(
        "/wizard/file",
        200,
        &json!({"number": 12, "url": "https://github.com/acme/app/issues/12"}),
    );
    let v = a["version"].as_u64().unwrap();
    let (s, a) = w.ask("POST", &path, Some(json!({"version": v}))).await;
    assert_eq!(s, 200, "{a}");
    assert_eq!(a["number"], 12);
}

/// A press whose issue GitHub may have made stays counted: a 409 while an
/// earlier press is looked for, a 5xx, or a filing with no number to read.
#[tokio::test]
async fn a_filing_that_may_have_been_made_stays_counted() {
    let limits = WizardLimits {
        filed_per_person_per_day: 1,
        ..WizardLimits::default()
    };
    let maybe = [
        (
            409,
            json!({"error": "Wait a few minutes, then press File again."}),
        ),
        (502, json!({"error": "GitHub was asked to open the issue"})),
        (
            500,
            json!({"error": "issue #12 was filed but not recorded"}),
        ),
        (201, json!({"url": "https://github.com/acme/app/issues/12"})),
    ];
    for (status, body) in maybe {
        let (w, id, v) = filed_world_with(limits).await;
        let path = format!("/api/acme/drafts/{id}/file");
        w.workshop.set("/wizard/file", status, &body);
        let (_, a) = w.ask("POST", &path, Some(json!({"version": v}))).await;
        w.workshop.set(
            "/wizard/file",
            200,
            &json!({"number": 12, "url": "https://github.com/acme/app/issues/12"}),
        );
        let v = a["version"].as_u64().unwrap();
        let (s, a) = w.ask("POST", &path, Some(json!({"version": v}))).await;
        assert_eq!(s, 429, "after {status}: {a}");
        assert_eq!(w.workshop.asked("/wizard/file"), 1, "after {status}");
    }
}

// The api shape without a factory is still an api answer, both methods.
// The hand-written handle matched the api shape before its HEAD gate,
// so GET and HEAD "/api/" answered the api's 404, "There is no wizard
// here." The table's catch-all takes no empty rest, so the bare shape
// is registered on the table as well. A HEAD answered by the table
// keeps no body and carries the answer's length in content-length,
// which is what the client sees on the wire either way: hyper never
// writes a HEAD body. The two spellings of the pin are one answer.
#[tokio::test]
async fn an_api_path_without_a_factory_answers_the_no_wizard_404() {
    let w = world(vec![]);
    let (s, want) = w.ask("GET", "/api/", None).await;
    assert_eq!(s, 404, "GET /api/: {want}");
    assert_eq!(
        problem_body(want.to_string().as_bytes(), "not-found"),
        json!({"title": "There is no wizard here.", "status": 404, "error": "There is no wizard here."}),
        "GET /api/"
    );
    let (s, a, h) = w.ask_full("HEAD", "/api/", None).await;
    assert_eq!(s, 404, "HEAD /api/: {a}");
    let cl = h
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let size = want.to_string();
    let size = size.len().to_string();
    assert!(
        a == want || (a == Value::Null && cl == size),
        "HEAD /api/: body {a}, content-length {cl}"
    );
}
