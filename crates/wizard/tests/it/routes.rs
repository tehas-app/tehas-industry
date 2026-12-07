//! What the wizard's HTTP side answers for every route arm, kept in
//! `tests/samples/` as `{status, headers, body}`: the status, the headers
//! that carry meaning, and the body as the page sees it. Part of #2089,
//! the route snapshots before the move to axum.
//!
//! `UPDATE_WIZARD_SAMPLES=1 cargo test -p wizard --test it -- routes::`
//! writes them again; without it a sample that differs fails its test.
//! The busy shapes of a running turn and a filing press are asserted in
//! `web.rs`; here every arm answers once, so a snapshot is one call's
//! shape, not a race.

use crate::common;
use testing::fake_http as fake;

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use bytes::Bytes;
use common::{Script, Shared, call, calls, memory_call, propose_call, says};
use http_body_util::{BodyExt, Full};
use hyper::header::HeaderMap;
use hyper::{Method, Request, Response};
use serde_json::{Value, json};
use settings::WizardLimits;
use wizard::Secret;
use wizard::Workshop;
use wizard::web::{self, App, THEME_BEESKNEES26_CSS, WIZARD_CSS};

const NOW: i64 = 1_800_000_000;
const SESSION: &str = "snapshot-session-1";
const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/samples");

/// Every sample. The directory holds these and its README alone.
const ALL: &[&str] = &[
    "wizard.asset.css.json",
    "wizard.asset.font.json",
    "wizard.asset.licence.json",
    "wizard.asset.theme.json",
    "wizard.asset.unknown.json",
    "wizard.body.bad.json",
    "wizard.body.big.json",
    "wizard.body.notobject.json",
    "wizard.call.unknown.json",
    "wizard.change.bad.json",
    "wizard.change.ok.json",
    "wizard.delete.filed.json",
    "wizard.delete.ok.json",
    "wizard.discard.count.json",
    "wizard.discard.ok.json",
    "wizard.draft.badkind.json",
    "wizard.draft.call.unknown.json",
    "wizard.draft.cannotfile.json",
    "wizard.draft.new.json",
    "wizard.draft.show.badid.json",
    "wizard.draft.show.json",
    "wizard.draft.show.nonowner.json",
    "wizard.draft.show.unknown.json",
    "wizard.factory.unknown.json",
    "wizard.file.denied.json",
    "wizard.file.nothing.json",
    "wizard.file.ok.json",
    "wizard.file.pass409.json",
    "wizard.file.workshop500.json",
    "wizard.health.json",
    "wizard.head.health.json",
    "wizard.head.notfound.json",
    "wizard.keep.json",
    "wizard.list.cannotfile.json",
    "wizard.list.empty.json",
    "wizard.list.one.json",
    "wizard.notfound.json",
    "wizard.nosession.drafts.json",
    "wizard.page.json",
    "wizard.page.unknown.json",
    "wizard.percent.factory.json",
    "wizard.plain.js.json",
    "wizard.plain.unknown.json",
    "wizard.say.notext.json",
    "wizard.say.noversion.json",
    "wizard.say.ok.json",
    "wizard.say.stale.json",
    "wizard.session.bad.json",
    "wizard.session.denied.json",
    "wizard.session.down.json",
    "wizard.session.ok.json",
    "wizard.stream.badafter.json",
    "wizard.stream.first.json",
    "wizard.trailing.slash.json",
    "wizard.who.denied.json",
    "wizard.who.down.json",
    "wizard.who.noread.json",
];

fn check(name: &str, v: &Value) {
    assert!(ALL.contains(&name), "{name}: add it to ALL");
    let mut text = serde_json::to_string_pretty(v).unwrap();
    text.push('\n');
    let p = std::path::PathBuf::from(DIR).join(name);
    if std::env::var("UPDATE_WIZARD_SAMPLES").is_ok_and(|v| v == "1") {
        std::fs::create_dir_all(DIR).unwrap();
        std::fs::write(&p, text).unwrap();
        return;
    }
    let kept = std::fs::read_to_string(&p).unwrap_or_else(|e| {
        panic!(
            "{}: {e}. Run the test with UPDATE_WIZARD_SAMPLES=1 to write it.",
            p.display()
        )
    });
    assert!(
        kept == text,
        "{} drifted from what the wizard answers. If the change is meant, run the test \
         with UPDATE_WIZARD_SAMPLES=1 and read the diff.\n--- kept\n{kept}\n--- now\n{text}",
        p.display()
    );
}

#[test]
fn the_directory_holds_every_sample_and_no_other() {
    let mut there: Vec<String> = std::fs::read_dir(DIR)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n != "README.md")
        .collect();
    there.sort();
    let mut want: Vec<String> = ALL.iter().map(|n| n.to_string()).collect();
    want.sort();
    assert_eq!(
        there, want,
        "write the missing ones with UPDATE_WIZARD_SAMPLES=1"
    );
}

fn who(login: &str, can_read: bool, can_file: bool, visibility: &str) -> Value {
    json!({"login": login, "can_read": can_read, "can_file": can_file, "visibility": visibility})
}

struct World {
    app: Arc<App<Shared>>,
    workshop: fake::Fake,
    github: fake::Fake,
    _dir: testing::TestDir,
}

fn world_as(person: Value, answers: Vec<model_client::Answer>) -> World {
    let dir = testing::TestDir::new("wizard-routes");
    let github = fake::start();
    let workshop = fake::start();
    workshop.set("/wizard/who", 200, &person);
    let (tools, _) = common::tools(&dir, &github.url);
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
        Shared(Arc::clone(&model), None),
        common::store(&dir),
        f,
        WizardLimits::default(),
    )
    .with_clock(move || at.load(Ordering::Relaxed));
    app.add("acme", tools, Some("http://acme.example.org".to_owned()));
    World {
        app: Arc::new(app),
        workshop,
        github,
        _dir: dir,
    }
}

fn world(answers: Vec<model_client::Answer>) -> World {
    world_as(who("ann", true, true, "public"), answers)
}

fn no_file_world() -> World {
    world_as(who("ann", true, false, "public"), Vec::new())
}

/// A talk that matches, shapes and proposes, as `web.rs` runs one.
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

fn headers_of(h: &HeaderMap) -> Value {
    let get = |k: &str| {
        h.get(k)
            .and_then(|v| v.to_str().ok())
            .map_or(Value::Null, |s| json!(s))
    };
    json!({
        "content-type": get("content-type"),
        "cache-control": get("cache-control"),
        "content-security-policy": get("content-security-policy"),
        "x-content-type-options": get("x-content-type-options"),
    })
}

/// The answer as a snapshot: status, the headers that carry meaning, and
/// the body as JSON where it is JSON, or by its size and start where it is
/// text a browser takes.
async fn snap(res: Response<web::Out>) -> Value {
    let status = res.status().as_u16();
    let headers = headers_of(res.headers());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = match serde_json::from_slice::<Value>(&bytes) {
        Ok(v) => v,
        Err(_) => {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            json!({"chars": text.chars().count(), "starts": text.chars().take(80).collect::<String>()})
        }
    };
    json!({"status": status, "headers": headers, "body": body})
}

impl World {
    async fn send(
        &self,
        method: Method,
        path: &str,
        session: Option<&str>,
        body: Option<Bytes>,
    ) -> Value {
        let mut req = Request::builder().method(method).uri(path);
        if let Some(s) = session {
            req = req.header("x-industry-session", s);
        }
        if body.is_some() {
            req = req.header("content-type", "application/json");
        }
        let res = Arc::clone(&self.app)
            .handle(req.body(Full::new(body.unwrap_or_default())).unwrap())
            .await;
        snap(res).await
    }

    /// A call with the frame's session, as the page's `fetch` makes it.
    async fn ask(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        self.send(
            Method::from_bytes(method.as_bytes()).unwrap(),
            path,
            Some(SESSION),
            body.map(|b| Bytes::from(b.to_string())),
        )
        .await
    }

    async fn ask_sessionless(&self, method: &str, path: &str) -> Value {
        self.send(
            Method::from_bytes(method.as_bytes()).unwrap(),
            path,
            None,
            None,
        )
        .await
    }

    /// A call whose body is given bytes: what the parser says to a body
    /// that is not JSON.
    async fn ask_raw(&self, method: &str, path: &str, body: &str) -> Value {
        self.send(
            Method::from_bytes(method.as_bytes()).unwrap(),
            path,
            Some(SESSION),
            Some(Bytes::from(body.to_owned())),
        )
        .await
    }

    async fn ask_status(&self, method: &str, path: &str, body: Option<Value>) -> u16 {
        self.ask(method, path, body).await["status"]
            .as_u64()
            .unwrap() as u16
    }

    /// A new draft of ann's.
    async fn start(&self) -> (i64, u64) {
        let v = self
            .ask("POST", "/api/acme/drafts", Some(json!({"kind": "feature"})))
            .await;
        assert_eq!(v["status"], 201, "{v}");
        (
            v["body"]["id"].as_i64().unwrap(),
            v["body"]["version"].as_u64().unwrap(),
        )
    }

    async fn version(&self, id: i64) -> u64 {
        let v = self
            .ask("GET", &format!("/api/acme/drafts/{id}"), None)
            .await;
        v["body"]["draft"]["version"].as_u64().unwrap()
    }

    /// Says `text` and waits for the turn to end.
    async fn say(&self, id: i64, version: u64, text: &str) {
        assert_eq!(
            self.ask_status(
                "POST",
                &format!("/api/acme/drafts/{id}/say"),
                Some(json!({"text": text, "version": version}))
            )
            .await,
            202
        );
        self.app.settled().await;
    }

    /// The draft, said twice by ann, whose ticket the turn proposed: the
    /// shape a File press meets.
    async fn said_twice(&self, id: i64) -> u64 {
        let v = self.version(id).await;
        self.say(id, v, "I want tokens per day").await;
        let v = self.version(id).await;
        self.say(id, v, "yes, the token panel").await;
        self.version(id).await
    }

    /// The first line of a stream of the draft's lines after `after`.
    async fn stream_first(&self, path: &str) -> Value {
        let req = Request::get(path)
            .header("x-industry-session", SESSION)
            .body(Full::new(Bytes::new()))
            .unwrap();
        let res = Arc::clone(&self.app).handle(req).await;
        let status = res.status().as_u16();
        let headers = headers_of(res.headers());
        let mut body = res.into_body();
        let frame = body.frame().await.unwrap().unwrap();
        let first: Value = serde_json::from_slice(frame.data_ref().unwrap()).unwrap();
        json!({"status": status, "headers": headers, "first": first})
    }
}

#[tokio::test]
async fn the_page_side_answers_as_it_does() {
    let w = world(Vec::new());
    check(
        "wizard.health.json",
        &w.ask_sessionless("GET", "/health").await,
    );
    check(
        "wizard.plain.js.json",
        &w.ask_sessionless("GET", "/assets/industry-wizard.js").await,
    );
    check(
        "wizard.plain.unknown.json",
        &w.ask_sessionless("GET", "/assets/nothing-here.js").await,
    );
    check(
        "wizard.page.json",
        &w.ask_sessionless("GET", "/f/acme").await,
    );
    check(
        "wizard.page.unknown.json",
        &w.ask_sessionless("GET", "/f/nobody").await,
    );
    check(
        "wizard.asset.css.json",
        &w.ask_sessionless("GET", WIZARD_CSS).await,
    );
    check(
        "wizard.asset.unknown.json",
        &w.ask_sessionless("GET", "/assets/zzz.00000000.css").await,
    );
    // The two arms `asset` keeps outside its file list: the theme, whose
    // bytes the binary rewrites, and the fonts and their licence, which
    // carry the shorter cache header of their own.
    check(
        "wizard.asset.theme.json",
        &w.ask_sessionless("GET", THEME_BEESKNEES26_CSS).await,
    );
    check(
        "wizard.asset.font.json",
        &w.ask_sessionless("GET", "/assets/IBMPlexSans-400.woff2")
            .await,
    );
    check(
        "wizard.asset.licence.json",
        &w.ask_sessionless("GET", "/assets/IBMPlex-OFL.txt").await,
    );
    check(
        "wizard.notfound.json",
        &w.ask_sessionless("GET", "/nowhere").await,
    );
    check(
        "wizard.trailing.slash.json",
        &w.ask_sessionless("GET", "/f/acme/").await,
    );
    check(
        "wizard.percent.factory.json",
        &w.ask_sessionless("GET", "/f/%61cme").await,
    );
    check(
        "wizard.head.notfound.json",
        &w.ask("HEAD", "/f/acme", None).await,
    );
    // The health line answers GET with 200 and HEAD with the same 404
    // every other method gets it: no arm takes HEAD, and the table's
    // route future empties the HEAD body (#2191).
    check(
        "wizard.head.health.json",
        &w.ask_sessionless("HEAD", "/health").await,
    );
}

#[tokio::test]
async fn the_sign_in_side_answers_as_it_does() {
    let w = world(Vec::new());
    w.workshop
        .set("/wizard/take", 200, &json!({"session": "new-session"}));
    check(
        "wizard.session.ok.json",
        &w.ask(
            "POST",
            "/api/acme/session",
            Some(json!({"code": "one-use", "verifier": "made-in-frame"})),
        )
        .await,
    );
    check(
        "wizard.session.bad.json",
        &w.ask("POST", "/api/acme/session", Some(json!({}))).await,
    );
    w.workshop.set("/wizard/take", 401, &json!({}));
    check(
        "wizard.session.denied.json",
        &w.ask(
            "POST",
            "/api/acme/session",
            Some(json!({"code": "gone", "verifier": "made-in-frame"})),
        )
        .await,
    );
    w.workshop.set("/wizard/take", 500, &json!({}));
    check(
        "wizard.session.down.json",
        &w.ask(
            "POST",
            "/api/acme/session",
            Some(json!({"code": "x", "verifier": "y"})),
        )
        .await,
    );
    check(
        "wizard.nosession.drafts.json",
        &w.ask_sessionless("GET", "/api/acme/drafts").await,
    );

    let w = world(Vec::new());
    w.workshop.set("/wizard/who", 401, &json!({}));
    check(
        "wizard.who.denied.json",
        &w.ask("GET", "/api/acme/drafts", None).await,
    );
    let w = world(Vec::new());
    w.workshop
        .set("/wizard/who", 200, &who("ann", false, true, "public"));
    check(
        "wizard.who.noread.json",
        &w.ask("GET", "/api/acme/drafts", None).await,
    );
    let w = world(Vec::new());
    w.workshop.set("/wizard/who", 500, &json!({}));
    check(
        "wizard.who.down.json",
        &w.ask("GET", "/api/acme/drafts", None).await,
    );
    let w = world(Vec::new());
    check(
        "wizard.factory.unknown.json",
        &w.ask("GET", "/api/nobody/drafts", None).await,
    );
}

#[tokio::test]
async fn the_draft_side_answers_as_it_does() {
    let w = world(Vec::new());
    check(
        "wizard.list.empty.json",
        &w.ask("GET", "/api/acme/drafts", None).await,
    );
    let (id, _) = w.start().await;
    check(
        "wizard.list.one.json",
        &w.ask("GET", "/api/acme/drafts", None).await,
    );
    check(
        "wizard.draft.show.json",
        &w.ask("GET", &format!("/api/acme/drafts/{id}"), None).await,
    );
    check(
        "wizard.draft.show.unknown.json",
        &w.ask("GET", "/api/acme/drafts/999", None).await,
    );
    w.workshop
        .set("/wizard/who", 200, &who("bob", true, true, "public"));
    check(
        "wizard.draft.show.nonowner.json",
        &w.ask("GET", &format!("/api/acme/drafts/{id}"), None).await,
    );
    w.workshop
        .set("/wizard/who", 200, &who("ann", true, true, "public"));
    check(
        "wizard.draft.show.badid.json",
        &w.ask("GET", "/api/acme/drafts/abc", None).await,
    );
    check(
        "wizard.stream.first.json",
        &w.stream_first(&format!("/api/acme/drafts/{id}?after=0"))
            .await,
    );
    check(
        "wizard.stream.badafter.json",
        &w.ask("GET", &format!("/api/acme/drafts/{id}?after=abc"), None)
            .await,
    );
    check(
        "wizard.keep.json",
        &w.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/keep"),
            Some(json!({})),
        )
        .await,
    );
    check(
        "wizard.discard.ok.json",
        &w.ask(
            "POST",
            "/api/acme/drafts/discard-all",
            Some(json!({"count": 1})),
        )
        .await,
    );
    let (id, _) = w.start().await;
    check(
        "wizard.discard.count.json",
        &w.ask(
            "POST",
            "/api/acme/drafts/discard-all",
            Some(json!({"count": 5})),
        )
        .await,
    );
    check(
        "wizard.delete.ok.json",
        &w.ask("DELETE", &format!("/api/acme/drafts/{id}"), None)
            .await,
    );

    let w = world(Vec::new());
    check(
        "wizard.draft.new.json",
        &w.ask("POST", "/api/acme/drafts", Some(json!({"kind": "bug"})))
            .await,
    );
    check(
        "wizard.draft.badkind.json",
        &w.ask("POST", "/api/acme/drafts", Some(json!({"kind": "idea"})))
            .await,
    );
    let w = no_file_world();
    check(
        "wizard.list.cannotfile.json",
        &w.ask("GET", "/api/acme/drafts", None).await,
    );
    check(
        "wizard.draft.cannotfile.json",
        &w.ask("POST", "/api/acme/drafts", Some(json!({"kind": "feature"})))
            .await,
    );
}

#[tokio::test]
async fn the_talk_side_answers_as_it_does() {
    let w = world(talk());
    w.github.set("/search/issues", 200, &json!({"items": []}));
    let (id, v) = w.start().await;
    check(
        "wizard.say.ok.json",
        &w.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/say"),
            Some(json!({"text": "I want tokens per day", "version": v})),
        )
        .await,
    );
    w.app.settled().await;
    check(
        "wizard.say.notext.json",
        &w.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/say"),
            Some(json!({"version": 9})),
        )
        .await,
    );
    check(
        "wizard.say.noversion.json",
        &w.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/say"),
            Some(json!({"text": "x"})),
        )
        .await,
    );
    check(
        "wizard.say.stale.json",
        &w.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/say"),
            Some(json!({"text": "again", "version": 1})),
        )
        .await,
    );
    let v = w.version(id).await;
    check(
        "wizard.change.ok.json",
        &w.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/change"),
            Some(json!({"step": 1, "version": v})),
        )
        .await,
    );
    check(
        "wizard.change.bad.json",
        &w.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/change"),
            Some(json!({})),
        )
        .await,
    );
    check(
        "wizard.call.unknown.json",
        &w.ask("GET", "/api/acme/nope", None).await,
    );
    check(
        "wizard.draft.call.unknown.json",
        &w.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/nope"),
            Some(json!({})),
        )
        .await,
    );
    w.app.settled().await;
}

#[tokio::test]
async fn the_file_side_answers_as_it_does() {
    let w = world(talk());
    w.github.set("/search/issues", 200, &json!({"items": []}));
    w.workshop.set(
        "/wizard/file",
        200,
        &json!({"number": 12, "url": "https://github.com/acme/app/issues/12"}),
    );
    let (id, _) = w.start().await;
    check(
        "wizard.file.nothing.json",
        &w.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/file"),
            Some(json!({"version": 1})),
        )
        .await,
    );
    let v = w.said_twice(id).await;
    check(
        "wizard.file.ok.json",
        &w.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/file"),
            Some(json!({"version": v})),
        )
        .await,
    );
    check(
        "wizard.delete.filed.json",
        &w.ask("DELETE", &format!("/api/acme/drafts/{id}"), None)
            .await,
    );

    let w = world(talk());
    w.github.set("/search/issues", 200, &json!({"items": []}));
    w.workshop.set(
        "/wizard/file",
        409,
        &json!({"error": "Wait a few minutes, then press File again."}),
    );
    let (id, _) = w.start().await;
    let v = w.said_twice(id).await;
    check(
        "wizard.file.pass409.json",
        &w.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/file"),
            Some(json!({"version": v})),
        )
        .await,
    );

    let w = world(talk());
    w.github.set("/search/issues", 200, &json!({"items": []}));
    w.workshop.set("/wizard/file", 500, &json!({}));
    let (id, _) = w.start().await;
    let v = w.said_twice(id).await;
    check(
        "wizard.file.workshop500.json",
        &w.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/file"),
            Some(json!({"version": v})),
        )
        .await,
    );

    let w = world(talk());
    w.github.set("/search/issues", 200, &json!({"items": []}));
    w.workshop.set("/wizard/file", 401, &json!({}));
    let (id, _) = w.start().await;
    let v = w.said_twice(id).await;
    check(
        "wizard.file.denied.json",
        &w.ask(
            "POST",
            &format!("/api/acme/drafts/{id}/file"),
            Some(json!({"version": v})),
        )
        .await,
    );
}

#[tokio::test]
async fn a_body_the_parser_stops_answers_as_it_does() {
    let w = world(Vec::new());
    check(
        "wizard.body.notobject.json",
        &w.ask_raw("POST", "/api/acme/drafts", "[]").await,
    );
    check(
        "wizard.body.bad.json",
        &w.ask_raw("POST", "/api/acme/drafts", "not json at all")
            .await,
    );
    let big = json!({"kind": "bug", "pad": "x".repeat(70_000)});
    check(
        "wizard.body.big.json",
        &w.ask("POST", "/api/acme/drafts", Some(big)).await,
    );
}

/// The kind each status's refusals are named by, where no named kind
/// tells it apart (#2093): the class, as the workshop's refusals have it.
fn class_of(status: u64) -> &'static str {
    match status {
        400 => "bad-request",
        401 => "sign-in",
        403 => "forbidden",
        404 => "not-found",
        409 => "conflict",
        413 => "too-large",
        429 => "too-many",
        502 => "bad-gateway",
        503 => "unavailable",
        other => panic!("{other}: no kind for this status yet"),
    }
}

/// Every refusal the wizard answers is the one error shape (#2093), RFC
/// 9457's `application/problem+json`: the sentence is its `title`, its
/// `status` the answer's, its `type` names a kind (the stale draft's own,
/// else the status's class); the sentence stays under `error` while the
/// readers move, and the wizard's own members (`sign_in`, `version`,
/// `stale`, `count`) stay beside them. A `HEAD` carries no body, only
/// the type of the one a `GET` gets.
#[test]
fn every_refusal_is_the_one_error_shape() {
    let mut refusals = 0;
    for name in ALL {
        let p = std::path::PathBuf::from(DIR).join(name);
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let status = v["status"].as_u64().unwrap();
        if status < 400 {
            continue;
        }
        refusals += 1;
        assert_eq!(
            v["headers"]["content-type"], "application/problem+json",
            "{name}"
        );
        let b = &v["body"];
        if name.starts_with("wizard.head.") {
            continue;
        }
        assert_eq!(b["status"], status, "{name}");
        let title = b["title"].as_str().unwrap_or_default();
        assert!(!title.is_empty(), "{name}: no title");
        assert_eq!(b["error"], title, "{name}: the sentence under error");
        let kind = b["type"].as_str().and_then(|t| t.rsplit(':').next());
        let want = if *name == "wizard.say.stale.json" {
            "stale"
        } else {
            class_of(status)
        };
        assert_eq!(kind, Some(want), "{name}");
    }
    assert_eq!(refusals, 37, "the wizard's refusal samples");
    let kept = |name: &str| -> Value {
        let p = std::path::PathBuf::from(DIR).join(name);
        serde_json::from_str::<Value>(&std::fs::read_to_string(p).unwrap()).unwrap()["body"].clone()
    };
    assert_eq!(kept("wizard.file.denied.json")["sign_in"], true);
    assert!(kept("wizard.file.denied.json")["version"].is_u64());
    assert_eq!(kept("wizard.say.stale.json")["stale"], true);
    assert!(kept("wizard.discard.count.json")["count"].is_u64());
}
