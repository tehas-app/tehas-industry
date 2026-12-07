//! The wizard's file, withdraw and change routes (spec
//! `2026-11-06-ticket-wizard.md`), through tehas's ports on a fake World
//! (I4 slice 20b): every call is the person's, as the World records who
//! wrote. The read token's route mints through the real adapter against a
//! fake GitHub, which records every mint.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;

use bytes::Bytes;
use github_client::fake::{self, Call, Fake};
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::rt::TokioIo;
use net::now;
use queue::ticket::Ticket;
use serde_json::{Value, json};
use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, TicketSpec, TicketsOp, World, Wrote};
use tehas_ports::{AccountKind, At, CloseReason, Site, Standing, Write};
use testing::TestDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::web::{App, BODY_MAX};
use workshop::{MINTS_PER_HOUR, SHAPED, may_close, reason_of, walk_back};
use workshop_auth::{Auth, Person, Seat, Sites, WizardAccess, challenge};
use workshop_sessions::Sink;
use workshop_sync::Known;
use workshop_sync::{Filed, Store};

use crate::ports_fake::PersonSite;
use crate::support::{FACTORY, LANDING, OFF, Quiet, REPO, padded};

const KEY: &str = "wizard-key-not-real";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const PERSON_TOKEN: &str = fake::USER_TOKEN;
/// The App's key, for the JWT the token route mints with.
const APP_KEY: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");
const SCOPED: &str = fake::TOKEN;
const SCOPED_EXPIRES: &str = "2099-01-01T00:00:00Z";
/// The people the tests sign in.
const PEOPLE: [&str; 3] = ["jules", "someone-else", "teammate"];

// --- the World ----------------------------------------------------------------

/// The key the workshop holds a person's token under.
fn key(login: &str) -> String {
    workshop::web::person_key(login).as_str().to_owned()
}

fn mark(label: &str) -> tehas_ports::Mark {
    github_client::ports::mark_of(label)
}

/// Issue #7 as `ticket` makes it from one filed by `author`, its title
/// "Old title" and its text the wizard's.
fn issue(
    author: &str,
    ticket: impl FnOnce(TicketSpec) -> TicketSpec,
) -> impl FnOnce(TicketSpec) -> TicketSpec {
    let author = author.to_owned();
    move |t| {
        ticket(
            t.title("Old title")
                .text(&format!("{SHAPED}\n\nOld text"))
                .author(&author),
        )
    }
}

/// A public repository, each person signed in with `Write` standing (the
/// World lets no account below it close or mark), and issue #7 as `ticket`
/// makes it. Its clock is now, so a press's time and the World's agree.
fn world_with(author: &str, ticket: impl FnOnce(TicketSpec) -> TicketSpec) -> World {
    let mut w = World::new();
    for p in PEOPLE {
        w = w
            .with_account(p, AccountKind::Person, Standing::Write)
            .person(&key(p), p);
    }
    let w = w.ticket(7, issue(author, ticket));
    w.set_now(At::new(now()));
    w
}

/// Issue #7 of jules's, with nothing on it.
fn world() -> World {
    world_with("jules", |t| t)
}

/// What the World wrote.
fn writes(w: &World) -> Vec<Wrote> {
    w.wrote()
}

/// The tickets the World filed.
fn filed(w: &World) -> usize {
    writes(w)
        .iter()
        .filter(|w| matches!(w.what, Write::FileTicket(_)))
        .count()
}

// --- the workshop under test -----------------------------------------------------

struct Rig {
    _dir: TestDir,
    addr: SocketAddr,
    /// The fake GitHub the factory's read tokens are minted on.
    gh: Fake,
    world: World,
    /// The factory's site, as GitHub says a person's standing.
    site: PersonSite,
    session: String,
    store: Arc<Store>,
    auth: Arc<Auth>,
}

async fn rig() -> Rig {
    rig_on(world()).await
}

async fn rig_on(world: World) -> Rig {
    rig_faulty(world, |f| f).await
}

/// The rig over `world`, its calls failing as `faults` says.
async fn rig_faulty(
    world: World,
    faults: impl FnOnce(Faulty<FakeSite>) -> Faulty<FakeSite>,
) -> Rig {
    rig_minting(world, faults, fake::Script::default()).await
}

/// The rig with GitHub's mints as `script` answers them.
async fn rig_minting(
    world: World,
    faults: impl FnOnce(Faulty<FakeSite>) -> Faulty<FakeSite>,
    script: fake::Script,
) -> Rig {
    let gh = fake::start(script);
    let dir = TestDir::new("wizard-api");
    let d = dir.to_path_buf();
    let store = Arc::new(Store::open(&d.join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(8);
    let sink: Arc<dyn Sink> = Arc::new(Quiet);
    let app = App::new(
        Arc::clone(&store),
        notify,
        vec![(FACTORY.to_string(), sink)],
    );
    let auth = Arc::new(Auth::new(Sites {
        origin: format!("http://{LANDING}"),
    }));
    app.sign_in_with(Arc::clone(&auth));
    // The wizard's read token is minted through the factory's site on
    // tehas's ports (I4 slice 20a), here the adapter's against the fake.
    let tokens = github_client::ports::app_site(
        "industry-test",
        REPO,
        github_client::app::App {
            id: 1,
            pem: APP_KEY.to_owned(),
        },
        Some(&gh.url),
        None,
    )
    .unwrap();
    let faulty: Arc<dyn Site> = Arc::new(faults(Faulty::new(FakeSite::new(&world))));
    let site = PersonSite::new(faulty).with_tokens(tokens);
    app.keep_tickets(
        Vec::new(),
        BTreeMap::from([(FACTORY.to_string(), site.site())]),
        None,
    );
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
            Seat::Wizard,
            &Person::new("jules".into(), PERSON_TOKEN.into()),
            &challenge(VERIFIER),
            now(),
        )
        .unwrap();
    let session = auth
        .frame_take(Seat::Wizard, &code, VERIFIER, now())
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(app.serve(listener));
    Rig {
        _dir: dir,
        addr,
        gh,
        world,
        site,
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
                Seat::Wizard,
                &Person::new(login.into(), PERSON_TOKEN.into()),
                &challenge(VERIFIER),
                now(),
            )
            .unwrap();
        self.auth
            .frame_take(Seat::Wizard, &code, VERIFIER, now())
            .unwrap()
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

    /// Every write was the person's own.
    fn all_by(&self, login: &str) {
        for w in writes(&self.world) {
            assert_eq!(w.by.login.as_str(), login, "{w:?}");
        }
    }
}

// --- the wizard's read token ---------------------------------------------------------

impl Rig {
    /// `POST /wizard/token` with the rig's session, and the wizard's key
    /// when `key`.
    async fn token(&self, key: Option<&str>, body: Value) -> (u16, Value) {
        self.token_as(key, Some(&self.session), body).await
    }

    /// `POST /wizard/token`, with the wizard's key when `key` and the frame
    /// session when `session`.
    async fn token_as(
        &self,
        key: Option<&str>,
        session: Option<&str>,
        body: Value,
    ) -> (u16, Value) {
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
        if let Some(s) = session {
            req = req.header("x-industry-session", s);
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

/// The key alone mints nothing (#1311): a token is minted only for a
/// session the workshop gave, of a person who may read the repository.
#[tokio::test]
async fn the_token_route_needs_a_person_s_session() {
    let r = rig().await;
    for session in [None, Some("not-a-session")] {
        let (status, v) = r
            .token_as(Some(KEY), session, json!({"factory": FACTORY}))
            .await;
        assert_eq!(status, 401, "{v}");
        assert!(v.get("token").is_none());
    }
    assert!(r.gh.calls().is_empty(), "{:?}", r.gh.calls());
}

/// The size gate of web.rs stands before all three POST doors: a body
/// past the cap answers 413 before it is parsed, and the cap itself
/// passes. The cap is read from its owner, `BODY_MAX`, not copied, and
/// each body is padded to exactly its byte count, so the pair pins the
/// boundary rather than a body comfortably past it. The document's 413
/// for these doors answers here, in the running App, where the route
/// reader cannot follow the hop (#2197).
#[tokio::test]
async fn the_wizard_post_doors_answer_413_over_the_body_cap() {
    let r = rig().await;
    let doors = [
        (
            "/wizard/change",
            json!({"factory": FACTORY, "number": 7, "title": "t"}),
        ),
        (
            "/wizard/file",
            json!({"factory": FACTORY, "draft": "d", "title": "t"}),
        ),
        ("/wizard/withdraw", json!({"factory": FACTORY, "number": 7})),
    ];
    for (path, base) in doors {
        let (status, v) = r
            .call("POST", path, Some(padded(base.clone(), BODY_MAX + 1)))
            .await;
        assert_eq!(status, 413, "{path}: {v}");
        assert_eq!(v["error"], "the request is too big", "{path}");
        let (status, v) = r.call("POST", path, Some(padded(base, BODY_MAX))).await;
        assert_ne!(status, 413, "{path}: the cap itself passes: {v}");
    }
}

#[tokio::test]
async fn the_token_route_refuses_a_person_who_cannot_read_the_repository() {
    let r = rig().await;
    r.site.hide(true);
    let (status, v) = r.token(Some(KEY), json!({"factory": FACTORY})).await;
    assert_eq!(status, 403, "{v}");
    assert!(v.get("token").is_none());
    assert!(r.token_calls().is_empty(), "{:?}", r.token_calls());
}

/// One token is held per factory and served again: however often the
/// route is asked, GitHub mints once while the token lasts.
#[tokio::test]
async fn the_token_is_minted_once_and_served_again() {
    let r = rig().await;
    let other = r.session_for("teammate").await;
    let mut got = Vec::new();
    for s in [r.session.as_str(), &other, &r.session] {
        let (status, v) = r
            .token_as(Some(KEY), Some(s), json!({"factory": FACTORY}))
            .await;
        assert_eq!(status, 200, "{v}");
        got.push(v["token"].clone());
    }
    assert!(got.iter().all(|t| *t == json!(SCOPED)), "{got:?}");
    assert_eq!(r.token_calls().len(), 1, "{:?}", r.token_calls());
}

/// A token near its end is minted again, but no more than
/// `MINTS_PER_HOUR` an hour for a factory: past that the route refuses,
/// naming the factory, and GitHub is not asked.
#[tokio::test]
async fn the_mint_has_a_ceiling_an_hour() {
    let r = rig_minting(
        world(),
        |f| f,
        fake::Script {
            expires_at: "2020-01-01T00:00:00Z".to_owned(),
            ..fake::Script::default()
        },
    )
    .await;
    for _ in 0..MINTS_PER_HOUR {
        let (status, v) = r.token(Some(KEY), json!({"factory": FACTORY})).await;
        assert_eq!(status, 200, "{v}");
    }
    let (status, v) = r.token(Some(KEY), json!({"factory": FACTORY})).await;
    assert_eq!(status, 429, "{v}");
    assert!(v.get("token").is_none());
    assert!(v["error"].as_str().unwrap().contains(FACTORY), "{v}");
    assert_eq!(r.token_calls().len(), MINTS_PER_HOUR);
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
    let (status, v) = r.token(Some(KEY), json!({"factory": FACTORY})).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["token"], SCOPED);
    assert_eq!(v["expires_at"], SCOPED_EXPIRES);
    assert_eq!(v["expires"], 4_070_908_800_u64);
    let calls = r.token_calls();
    assert_eq!(calls.len(), 1);
    let (method, path, auth, body) = &calls[0];
    assert_eq!(method, "POST");
    assert_eq!(path, "/app/installations/77/access_tokens");
    assert!(auth.starts_with("Bearer ey"), "the App's JWT: {auth}");
    assert_eq!(
        body,
        &json!({
            "repositories": ["acme-web"],
            "permissions": {
                "contents": "read", "issues": "read", "pull_requests": "read", "metadata": "read",
            },
        })
    );
    // Nothing else was asked of the App's GitHub but the installation on
    // the owner: whether the person may read the repository went through
    // the factory's site as them.
    let calls = r.gh.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(calls[0].1, "/repos/acme/acme-web/installation");
    let me = tehas_ports::Actor::Person(workshop::web::person_key("jules"));
    assert!(r.world.sent_by(&me) > 0);
}

// --- filing -----------------------------------------------------------------------

#[tokio::test]
async fn filing_twice_makes_one_issue() {
    let r = rig().await;
    let (s1, first) = r.file("draft-1").await;
    let (s2, second) = r.file("draft-1").await;
    assert_eq!((s1, s2), (200, 200), "{first} {second}");
    assert_eq!(first, second);
    assert_eq!(first["number"], 8);
    assert!(first["url"].as_str().unwrap().ends_with("/8"), "{first}");
    assert_eq!(filed(&r.world), 1);
    // Another draft is another issue.
    let (_, other) = r.file("draft-2").await;
    assert_eq!(other["number"], 9);
}

#[tokio::test]
async fn filing_writes_as_the_person_with_no_mark() {
    let r = rig().await;
    r.file("d").await;
    let w = writes(&r.world);
    assert_eq!(w.len(), 1, "{w:?}");
    let Write::FileTicket(new) = &w[0].what else {
        panic!("{w:?}");
    };
    assert_eq!(new.title, "Show tokens per panel");
    let tehas_ports::Body::Text(text) = &new.text else {
        panic!("{new:?}");
    };
    assert!(text.starts_with("Shaped with the ticket wizard.\n\nThe panel"));
    // No label: how a ticket gets one is the ticket page's business.
    assert!(new.marks.is_empty() && new.markers.is_empty(), "{new:?}");
    r.all_by("jules");
    // Every call, reads included, was the person's but their standing,
    // which GitHub tells the App.
    let me = tehas_ports::Actor::Person(workshop::web::person_key("jules"));
    let app = tehas_ports::Actor::Ours(tehas_ports::Scope::Read);
    assert_eq!(
        r.world.sent(),
        r.world.sent_by(&me) + r.world.sent_by(&app),
        "no other account was asked"
    );
    assert_eq!(r.world.sent_by(&app), 1, "the standing alone, as the App");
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
    assert!(writes(&r.world).is_empty());
}

/// A stranger's and a model's draft, bound for an issue that may be public:
/// a title or body that holds any shape of secret is a 422 that names the
/// shape and not the value, and nothing is asked or filed (IND-G10 N7.2
/// X11).
#[tokio::test]
async fn a_draft_that_holds_a_secret_files_nothing() {
    let r = rig().await;
    for (i, s) in redact::secret_samples().into_iter().enumerate() {
        let mut bodies = vec![json!({"factory": FACTORY, "draft": format!("b{i}"),
                                     "title": "Show tokens", "body": s.text})];
        // A title is one line: a sample of several is a 400 before this.
        if !s.text.trim_end().contains('\n') {
            bodies.push(json!({"factory": FACTORY, "draft": format!("t{i}"),
                               "title": s.text, "body": "b"}));
        }
        for body in bodies {
            let (status, v) = r.call("POST", "/wizard/file", Some(body)).await;
            assert_eq!(status, 422, "{:?}: {v}", s.shape);
            let why = v["error"].as_str().unwrap();
            assert!(why.contains(&format!("{:?}", s.shape)), "{why}");
            assert!(!why.contains(&s.value), "{why}");
        }
    }
    assert_eq!(r.world.sent(), 0, "nothing asked");
    assert!(writes(&r.world).is_empty());
}

#[tokio::test]
async fn a_draft_of_plain_lines_is_filed_as_it_was() {
    let r = rig().await;
    let plain = redact::plain_lines().join("\n");
    let (status, v) = r
        .call(
            "POST",
            "/wizard/file",
            Some(json!({"factory": FACTORY, "draft": "plain", "title": "Plain", "body": plain})),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    let w = writes(&r.world);
    let Write::FileTicket(new) = &w[0].what else {
        panic!("{w:?}");
    };
    let tehas_ports::Body::Text(text) = &new.text else {
        panic!("{new:?}");
    };
    assert!(text.ends_with(&plain), "{text}");
    for (i, line) in redact::plain_lines().into_iter().enumerate() {
        let (status, v) = r
            .call(
                "POST",
                "/wizard/file",
                Some(json!({"factory": FACTORY, "draft": format!("p{i}"),
                            "title": line, "body": "b"})),
            )
            .await;
        assert_eq!(status, 200, "{line}: {v}");
    }
}

// --- who ----------------------------------------------------------------------------

#[tokio::test]
async fn who_says_what_the_person_may_do_and_keeps_it_five_minutes() {
    let r = rig().await;
    let v = r.who("").await;
    assert_eq!(
        v,
        json!({"login": "jules", "can_read": true, "can_file": true, "visibility": "public"})
    );
    let asked = r.world.sent();
    r.who("").await;
    assert_eq!(r.world.sent(), asked, "kept: nothing asked again");
}

#[tokio::test]
async fn who_on_a_private_repo_the_person_cannot_read_says_so() {
    let r = rig().await;
    r.site.hide(true);
    let v = r.who("").await;
    assert_eq!(
        v,
        json!({"login": "jules", "can_read": false, "can_file": false, "visibility": "private"})
    );
    let (s, _) = r.file("d").await;
    assert_eq!(s, 403);
    assert!(writes(&r.world).is_empty());
}

#[tokio::test]
async fn who_on_a_repository_with_issues_off_or_archived_may_not_file() {
    for w in [world().tracker_off(), world().archived()] {
        let r = rig_on(w).await;
        let v = r.who("").await;
        assert_eq!(v["can_file"], false, "{v}");
        let (s, _) = r.file("d").await;
        assert_eq!(s, 403);
        assert!(writes(&r.world).is_empty());
    }
}

#[tokio::test]
async fn who_names_a_private_repo_and_what_may_be_done_to_a_number() {
    let r = rig_on(world_with("jules", |t| t.mark(mark("tehas:ready"))).private()).await;
    let v = r.who("&number=7").await;
    assert_eq!(v["visibility"], "private");
    assert_eq!(v["number"], 7);
    assert_eq!(
        (v["may_withdraw"].clone(), v["may_change"].clone()),
        (json!(true), json!(true))
    );
    let r = rig_on(world_with("jules", |t| t.mark(mark("tehas:running")))).await;
    let v = r.who("&number=7").await;
    assert_eq!(
        (v["may_withdraw"].clone(), v["may_change"].clone()),
        (json!(false), json!(false))
    );
}

// --- withdraw -----------------------------------------------------------------------

#[tokio::test]
async fn withdraw_while_planning_runs_is_409() {
    let r = rig_on(world_with("jules", |t| t.mark(mark("tehas:planning")))).await;
    let (s, _) = r.withdraw().await;
    assert_eq!(s, 409);
    assert!(writes(&r.world).is_empty());
}

#[tokio::test]
async fn withdraw_between_planning_turns_is_allowed() {
    // Planning ran, and stopped on a question.
    let r = rig_on(world_with("jules", |t| {
        t.mark(mark("tehas:question")).event(
            tehas_ports::Happened::Marked(mark("tehas:planning")),
            Some("tehas"),
            Some(At::new(now() - 60)),
        )
    }))
    .await;
    let (s, v) = r.withdraw().await;
    assert_eq!(s, 200, "{v}");
}

#[tokio::test]
async fn a_held_ticket_may_be_withdrawn() {
    let (text, marker) = queue::ticket::hold("jules", "later", &[]);
    let r = rig_on(world_with("jules", |t| {
        t.comment_marked("jules", &text, vec![marker])
    }))
    .await;
    let (s, v) = r.withdraw().await;
    assert_eq!(s, 200, "{v}");
}

#[tokio::test]
async fn withdraw_after_a_cycle_started_is_409() {
    // The cycle ran and the label is gone.
    let r = rig_on(world_with("jules", |t| {
        t.event(
            tehas_ports::Happened::Marked(mark("tehas:running")),
            Some("tehas"),
            Some(At::new(now() - 60)),
        )
    }))
    .await;
    assert_eq!(r.withdraw().await.0, 409);
    // A pull request closes the issue.
    let r = rig_on(world().change(9, "work", |c| c.closes(7))).await;
    assert_eq!(r.withdraw().await.0, 409);
    assert!(writes(&r.world).is_empty());
}

#[tokio::test]
async fn withdraw_comments_then_closes_not_planned() {
    let r = rig().await;
    let (s, v) = r.withdraw().await;
    assert_eq!(s, 200, "{v}");
    let w = writes(&r.world);
    assert_eq!(w.len(), 2, "{w:?}");
    match (&w[0].what, &w[1].what) {
        (
            Write::TicketNote {
                body: tehas_ports::Body::Text(text),
                ..
            },
            Write::Close { reason, .. },
        ) => {
            assert_eq!(text, "Withdrawn by jules: filed twice");
            assert_eq!(*reason, CloseReason::NotPlanned);
        }
        _ => panic!("{w:?}"),
    }
    r.all_by("jules");
}

#[tokio::test]
async fn a_stranger_may_not_withdraw() {
    let r = rig_on(world_with("someone-else", |t| t)).await;
    r.site.set_standing(Some(Standing::Read));
    assert_eq!(r.withdraw().await.0, 403);
    assert_eq!(r.change().await.0, 403);
    let v = r.who("&number=7").await;
    assert_eq!(
        (v["may_withdraw"].clone(), v["may_change"].clone()),
        (json!(false), json!(false))
    );
    assert!(writes(&r.world).is_empty());
}

/// GitHub's triage standing may close what it did not file, as 1.x's
/// `permissions.triage` did; below it, read alone, may not.
#[tokio::test]
async fn someone_github_lets_triage_may_withdraw_another_persons_ticket() {
    let r = rig_on(world_with("someone-else", |t| t)).await;
    r.site.set_standing(Some(Standing::Triage));
    assert_eq!(r.withdraw().await.0, 200);
    let r = rig_on(world_with("someone-else", |t| t)).await;
    r.site.set_standing(Some(Standing::Read));
    assert_eq!(r.withdraw().await.0, 403);
}

#[tokio::test]
async fn a_closed_issue_is_409() {
    let r = rig_on(world_with("jules", |t| t.closed(CloseReason::Done))).await;
    assert_eq!(r.withdraw().await.0, 409);
    assert_eq!(r.change().await.0, 409);
}

// --- change -------------------------------------------------------------------------

#[tokio::test]
async fn change_while_a_cycle_runs_is_409() {
    for label in ["tehas:running", "tehas:planning", "tehas:refreshing"] {
        let r = rig_on(world_with("jules", |t| t.mark(mark(label)))).await;
        assert_eq!(r.change().await.0, 409, "{label}");
        assert!(writes(&r.world).is_empty());
    }
}

#[tokio::test]
async fn change_edits_as_the_person_and_posts_no_comment() {
    let r = rig().await;
    let (s, v) = r.change().await;
    assert_eq!(s, 200, "{v}");
    let w = writes(&r.world);
    assert_eq!(w.len(), 1, "{w:?}");
    let Write::EditTicket { title, text, .. } = &w[0].what else {
        panic!("{w:?}");
    };
    assert_eq!(title.as_deref(), Some("New title"));
    // The wizard's line stays on a body it shaped.
    assert_eq!(
        text.as_ref(),
        Some(&tehas_ports::Body::Text(format!("{SHAPED}\n\nNew text")))
    );
    let noted = r.store.changes(FACTORY, 7).unwrap();
    assert_eq!(noted.len(), 1);
    assert_eq!(noted[0].login, "jules");
    assert!(noted[0].at > 0);
    r.all_by("jules");
}

/// A change writes only if the issue is still as it was read: one edited on
/// the tracker between the read and the write is refused, never lost
/// (`edit` since the revision read, `Conflict(Changed)`).
#[tokio::test]
async fn an_edit_made_since_the_read_refuses_the_change_and_is_kept() {
    let r = rig().await;
    let world = r.world.clone();
    r.site.after_read(move || {
        world
            .clone()
            .ticket(7, |t| t.text("Edited on GitHub meanwhile"));
    });
    let (s, v) = r.change().await;
    assert_eq!(s, 409, "{v}");
    assert!(
        v["error"].as_str().unwrap().contains("changed meanwhile"),
        "{v}"
    );
    assert!(
        !writes(&r.world)
            .iter()
            .any(|w| matches!(w.what, Write::EditTicket { .. })),
        "nothing written over the edit"
    );
    assert!(r.store.changes(FACTORY, 7).unwrap().is_empty());
}

// --- the pure parts -------------------------------------------------------------------

#[test]
fn the_author_or_triage_may_close() {
    assert!(may_close(true, false));
    assert!(may_close(false, true));
    assert!(!may_close(false, false));
}

/// Ticket 1 as the board reads it for its page: open, filed by jules,
/// with `marks` and the history `events`.
fn read_issue(
    marks: &[tehas_ports::Mark],
    events: &[tehas_ports::Happened],
) -> tehas_ports::WorkItem {
    use tehas_ports::{Actor, Caller, Scope, Site};
    let world = tehas_ports::fake::World::new().ticket(1, |mut t| {
        t = t.author("jules");
        for m in marks {
            t = t.mark(m.clone());
        }
        for e in events {
            t = t.event(e.clone(), Some("tehas"), Some(tehas_ports::At::new(1)));
        }
        t
    });
    tehas_ports::fake::FakeSite::new(&world)
        .board(&Actor::Ours(Scope::Read), Caller::new("workshop.test"))
        .unwrap()
        .work_item(&world.key(1), &workshop::web::page_ask())
        .unwrap()
}

#[test]
fn the_page_decides_withdraw_and_change_from_the_issue_it_read() {
    let fresh = read_issue(&[], &[]);
    assert_eq!(
        walk_back(&fresh, &Ticket::NotReady, "Jules", false),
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
    closed.ticket.digest.state = tehas_ports::TicketState::Closed(tehas_ports::CloseReason::Done);
    assert_eq!(
        walk_back(&closed, &Ticket::Done, "jules", true),
        (false, false)
    );
    // A turn that runs: neither.
    assert_eq!(
        walk_back(&fresh, &Ticket::Planning, "jules", false),
        (false, false)
    );
    // A ticket whose author the site does not name is no one's.
    let mut nobody = fresh.clone();
    nobody.ticket.digest.author = None;
    assert_eq!(
        walk_back(&nobody, &Ticket::NotReady, "jules", false),
        (false, false)
    );
}

#[test]
fn a_pull_request_or_a_past_cycle_stops_withdraw_but_not_change() {
    use tehas_ports::{ChangeNo, Happened, Ref};
    let change = |no: u64| ChangeNo::new(no).unwrap();
    // A change that closes it, in any state.
    let world = tehas_ports::fake::World::new()
        .change(9, "work", |c| c.closes(1))
        .ticket(1, |t| t.author("jules"));
    let linked = {
        use tehas_ports::{Actor, Caller, Scope, Site};
        tehas_ports::fake::FakeSite::new(&world)
            .board(&Actor::Ours(Scope::Read), Caller::new("workshop.test"))
            .unwrap()
            .work_item(&world.key(1), &workshop::web::page_ask())
            .unwrap()
    };
    assert!(!linked.changes.items.is_empty(), "{linked:?}");
    // A pull request that names it, or is connected to it.
    let mut named = read_issue(&[], &[]);
    named.ticket.mentioned_by.push(Ref::Here(change(9)));
    let running = github_client::ports::mark_of("tehas:running");
    let ran = read_issue(&[], &[Happened::Marked(running)]);
    for issue in [linked, named, ran] {
        assert_eq!(
            walk_back(&issue, &Ticket::Queued, "jules", false),
            (false, true),
            "{issue:?}"
        );
    }
    // Nothing names it: both.
    assert_eq!(
        walk_back(&read_issue(&[], &[]), &Ticket::Queued, "jules", false),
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
    assert!(writes(&r.world).is_empty());
    assert!(r.store.changes(FACTORY, 7).unwrap().is_empty());
}

/// The file's write timed out after GitHub made the issue: the press stays
/// pending, and the next finds that issue among the person's.
#[tokio::test]
async fn a_press_whose_answer_was_lost_finds_its_issue_on_retry() {
    let r = rig_faulty(world(), |f| {
        f.on(
            Op::Tickets(TicketsOp::File),
            Fault::TimeoutMaybe { applied: true },
        )
        .times(1)
    })
    .await;
    let (s, _) = r.file("d").await;
    assert_eq!(s, 502);
    let (s, v) = r.file("d").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["number"], 8);
    // Once recorded, a third press is answered without asking GitHub again.
    let asked = r.world.sent();
    let (_, again) = r.file("d").await;
    assert_eq!(again, v);
    assert_eq!(filed(&r.world), 1);
    assert_eq!(r.world.sent(), asked);
}

#[tokio::test]
async fn a_young_lost_press_with_no_issue_found_is_409_and_files_nothing_more() {
    let r = rig_faulty(world(), |f| {
        f.on(
            Op::Tickets(TicketsOp::File),
            Fault::TimeoutMaybe { applied: false },
        )
        .times(1)
    })
    .await;
    assert_eq!(r.file("d").await.0, 502);
    let (s, v) = r.file("d").await;
    assert_eq!(s, 409, "{v}");
    assert_eq!(v["error"], "Wait a few minutes, then press File again.");
    assert_eq!(filed(&r.world), 0);
}

/// A server's 5xx after the request went out may follow the issue's
/// creation: the press stays pending and a retry looks first.
#[tokio::test]
async fn a_5xx_after_the_issue_was_made_keeps_the_press_pending() {
    let r = rig_faulty(world(), |f| {
        f.on(
            Op::Tickets(TicketsOp::File),
            Fault::Server { applied: true },
        )
        .times(1)
    })
    .await;
    assert_eq!(r.file("d").await.0, 502);
    assert!(matches!(
        r.store.filed(FACTORY, "jules", "d").unwrap(),
        Some(Filed::Pending { .. })
    ));
    let (s, v) = r.file("d").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["number"], 8);
    assert_eq!(filed(&r.world), 1);
}

/// A refusal made nothing: the press is forgotten, and the next files anew.
#[tokio::test]
async fn a_file_github_refused_is_forgotten() {
    let r = rig_faulty(world(), |f| {
        f.on(Op::Tickets(TicketsOp::File), Fault::Forbidden)
            .times(1)
    })
    .await;
    assert_eq!(r.file("d").await.0, 403);
    assert_eq!(r.store.filed(FACTORY, "jules", "d").unwrap(), None);
    assert_eq!(r.file("d").await.0, 200);
    assert_eq!(filed(&r.world), 1);
}

#[tokio::test]
async fn an_old_lost_press_with_no_issue_files_again() {
    let r = rig().await;
    r.store
        .set_filed(
            FACTORY,
            "jules",
            "d",
            &Filed::Pending {
                at: Some(now() - 301),
            },
        )
        .unwrap();
    let (s, v) = r.file("d").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["number"], 8);
    assert_eq!(filed(&r.world), 1);
    // Recorded: a second press asks GitHub for nothing more.
    assert_eq!(r.file("d").await.1, v);
    assert_eq!(filed(&r.world), 1);
}

#[tokio::test]
async fn a_lost_press_with_no_time_counts_as_old() {
    let r = rig().await;
    r.store
        .set_filed(FACTORY, "jules", "d", &Filed::Pending { at: None })
        .unwrap();
    let (s, v) = r.file("d").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(filed(&r.world), 1);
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
    assert!(writes(&r.world).is_empty());
}

#[tokio::test]
async fn a_withdraw_retried_after_its_close_failed_comments_once() {
    // The first try commented; its close did not reach GitHub.
    let r = rig_on(world_with("jules", |t| {
        t.comment("jules", "Withdrawn by jules: filed twice")
    }))
    .await;
    let (s, v) = r.withdraw().await;
    assert_eq!(s, 200, "{v}");
    let w = writes(&r.world);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(matches!(w[0].what, Write::Close { .. }), "{w:?}");
    // Someone else's withdrawal comment does not count as this person's.
    let r = rig_on(world_with("jules", |t| {
        t.comment("someone-else", "Withdrawn by jules: forged")
    }))
    .await;
    assert_eq!(r.withdraw().await.0, 200);
    assert_eq!(writes(&r.world).len(), 2);
}

/// A withdrawal GitHub could not be reached for is said in our words, and
/// the next press makes it whole: one note, one close.
#[tokio::test]
async fn a_withdraw_github_could_not_be_reached_for_is_said_and_made_on_the_next_press() {
    let r = rig_faulty(world(), |f| {
        f.on(Op::Tickets(TicketsOp::Apply), Fault::Unreachable)
            .times(1)
    })
    .await;
    let (s, v) = r.withdraw().await;
    assert_eq!(s, 502, "{v}");
    assert_eq!(
        v["error"],
        "GitHub was asked to withdraw the issue: GitHub could not be reached"
    );
    assert!(writes(&r.world).is_empty());
    assert_eq!(r.withdraw().await.0, 200);
    let notes = writes(&r.world)
        .iter()
        .filter(|w| matches!(w.what, Write::TicketNote { .. }))
        .count();
    assert_eq!(notes, 1);
}

#[tokio::test]
async fn a_sign_in_github_no_longer_takes_ends_the_persons_sessions() {
    let r = rig().await;
    // A person whose token GitHub no longer takes: the World holds none of
    // theirs.
    let stale = Person::new("stale".into(), "gho_expired".into());
    let code = r
        .auth
        .frame_code(Seat::Wizard, &stale, &challenge(VERIFIER), now())
        .unwrap();
    let frame = r
        .auth
        .frame_take(Seat::Wizard, &code, VERIFIER, now())
        .unwrap();
    let landing = r.auth.session_for(stale, now()).unwrap();
    let cookie = format!("{}={landing}", workshop_auth::COOKIE);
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
    let before = r.world.sent();
    let (s, v) = r.call_as(&frame, "POST", "/wizard/file", body).await;
    assert_eq!(s, 401, "{v}");
    assert_eq!(v["error"], "sign in first");
    assert_eq!(r.world.sent(), before);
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

/// The person's issues filed before the press, less a minute, are not it.
#[tokio::test]
async fn an_older_issue_with_the_same_title_is_not_the_lost_press() {
    let w = world();
    w.set_now(At::new(now() - 3600));
    let w = w.ticket(5, |t| {
        t.title("Show tokens per panel")
            .text(&format!("{SHAPED}\n\nThe panel should say."))
            .author("jules")
    });
    w.set_now(At::new(now()));
    let r = rig_faulty(w, |f| {
        f.on(
            Op::Tickets(TicketsOp::File),
            Fault::TimeoutMaybe { applied: false },
        )
        .times(1)
    })
    .await;
    assert_eq!(r.file("d").await.0, 502);
    let (s, v) = r.file("d").await;
    assert_eq!(s, 409, "{v}");
}

/// Two of the person's issues alike, filed in one second: the lost press is
/// the newest by number, as GitHub's newest-first list gave it in 1.x. No
/// two filed in one second share a number, where they may share a time.
#[tokio::test]
async fn of_two_alike_in_one_second_the_lost_press_is_the_newest_by_number() {
    let alike = |t: TicketSpec| {
        t.title("Show tokens per panel")
            .text(&format!("{SHAPED}\n\nThe panel should say."))
            .author("jules")
    };
    let w = world().ticket(11, alike).ticket(10, alike);
    let r = rig_on(w).await;
    r.store
        .set_filed(FACTORY, "jules", "d", &Filed::Pending { at: Some(now()) })
        .unwrap();
    let (s, v) = r.file("d").await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["number"], 11);
    assert_eq!(filed(&r.world), 0);
}

// --- the typed forms beside the loose body (IND-G4a, tehas-obeya#329) -------------

use wire::Visibility;

/// The reply of an answer as the routes write it: a status and a body.
fn answered(status: u16, body: Value) -> workshop::Reply {
    workshop::Reply {
        status,
        body,
        signed_out: false,
    }
}

/// A sample's body, as its test wrote it.
fn sample_body(name: &str) -> Value {
    let path = std::path::Path::new(crate::samples::DIR).join(name);
    let raw = std::fs::read(path).unwrap();
    serde_json::from_slice::<Value>(&raw).unwrap()["body"].clone()
}

/// The typed standing answers what the loose reads take off the who
/// route's bytes, on the samples tehas-obeya pins: the sign-in answer
/// carries the login alone, so it has no standing, and the standing
/// answer carries its four fields. The Obeya route's `allowed` sits
/// beside them: a reader that does not know a field ignores it, and so
/// does the typed form.
#[test]
fn the_typed_standing_answers_the_who_samples_as_the_loose_reads_do() {
    let signed = answered(200, sample_body("who.json"));
    assert_eq!(signed.login().as_deref(), Some("jules"));
    assert_eq!(signed.who(), None, "a login alone is no standing");
    assert_eq!(signed.error(), None);

    let reply = answered(200, sample_body("who.factory.json"));
    assert_eq!(reply.login().as_deref(), Some("jules"));
    assert_eq!(
        reply.who(),
        Some(workshop::Who {
            login: "jules".into(),
            can_read: true,
            can_file: true,
            visibility: Visibility::Private,
            number: None,
            may_withdraw: None,
            may_change: None,
        })
    );
    // The same bytes, read loose the way the wizard reads them.
    let b = &reply.body;
    assert_eq!(b["login"].as_str(), Some("jules"));
    assert_eq!(b["can_read"].as_bool(), Some(true));
    assert_eq!(b["can_file"].as_bool(), Some(true));
    assert_eq!(b["visibility"].as_str(), Some("private"));
}

/// The typed forms answer the bytes the routes answer, per shape: the
/// who route's number trio together, the token as the fake minted it, the
/// filing's two fields and nothing else, the withdraw's and the change's
/// echoes, and the append's `ok` with the issue's address.
#[tokio::test]
async fn the_typed_forms_answer_the_bytes_the_routes_answer() {
    let r = rig().await;

    let v = r.who("&number=7").await;
    let reply = answered(200, v.clone());
    let st = reply.who().expect("a standing answer");
    assert_eq!(st.login, "jules");
    assert_eq!(st.visibility, Visibility::Public);
    assert_eq!(st.number, Some(7));
    assert_eq!(st.may_withdraw, v["may_withdraw"].as_bool());
    assert_eq!(st.may_change, v["may_change"].as_bool());
    assert!(st.may_withdraw.is_some() && st.may_change.is_some());
    assert_eq!(reply.filed(), None, "a standing is no filing");

    let (status, v) = r.token(Some(KEY), json!({"factory": FACTORY})).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(
        answered(status, v).token(),
        Some(workshop::Token {
            token: redact::Secret::new(SCOPED),
            expires_at: SCOPED_EXPIRES.into(),
            expires: 4_070_908_800,
        })
    );

    let (status, v) = r.file("d").await;
    assert_eq!(status, 200, "{v}");
    let reply = answered(status, v);
    let filed = reply.filed().expect("a filing answer");
    assert_eq!(filed.number, 8);
    assert!(filed.url.ends_with("/8"), "{}", filed.url);
    // The answer is exactly the two fields the typed form reads.
    assert_eq!(reply.body, json!({"number": 8, "url": filed.url}));

    // A change first, while the issue is open; a withdraw closes it after.
    let (status, v) = r.change().await;
    assert_eq!(status, 200, "{v}");
    let reply = answered(status, v);
    assert_eq!(
        reply.changed(),
        Some(workshop::Changed {
            number: 7,
            changed: true,
        })
    );
    assert_eq!(reply.withdrawn(), None, "an edit says nothing of a close");

    let (status, v) = r.withdraw().await;
    assert_eq!(status, 200, "{v}");
    let reply = answered(status, v);
    assert_eq!(
        reply.withdrawn(),
        Some(workshop::Withdrawn {
            number: 7,
            closed: true,
        })
    );

    // The append's bytes are pinned by Obeya's `text.json` sample.
    let reply = answered(200, sample_body("text.json"));
    assert_eq!(
        reply.appended(),
        Some(workshop::Appended {
            ok: true,
            url: "https://github.example/acme/acme-web/issues/432".into(),
        })
    );
}

/// A body that is not an answer is refused typed, and the loose bytes are
/// what they were, so the loose reads take from them what they always
/// took: `null`, a wrong type and a field left out answer nothing on both
/// sides. The refusal's sentence stays for the loose reader.
#[test]
fn a_body_that_is_no_answer_is_refused_typed_and_answered_loose_as_before() {
    for bad in [
        json!(null),
        json!("no object"),
        json!([]),
        json!({}),
        json!({"error": 7}),
        json!({"error": null}),
        // A standing with a field missing, empty or of another type.
        json!({"login": "", "can_read": true, "can_file": true, "visibility": "public"}),
        json!({"login": null, "can_read": true, "can_file": true, "visibility": "public"}),
        json!({"login": "jules", "can_read": "true", "can_file": true, "visibility": "public"}),
        json!({"login": "jules", "can_read": true, "can_file": true, "visibility": 42}),
        json!({"login": "jules", "can_read": true, "can_file": true}),
        // The three of a number come together, or none.
        json!({"login": "jules", "can_read": true, "can_file": true,
               "visibility": "public", "number": 7}),
        json!({"login": "jules", "can_read": true, "can_file": true,
               "visibility": "public", "number": "7", "may_withdraw": true, "may_change": false}),
        // A token missing, empty, or with another shape of an end.
        json!({"token": "", "expires_at": "x", "expires": 1}),
        json!({"token": null, "expires_at": "x", "expires": 1}),
        json!({"token": "t", "expires_at": "x"}),
        json!({"token": "t", "expires_at": "x", "expires": "1"}),
        // A filing, a close and an edit with a field of another shape.
        json!({"number": 0, "url": "u"}),
        json!({"number": null, "url": "u"}),
        json!({"number": 7}),
        json!({"number": 7, "closed": "yes"}),
        json!({"number": 7, "changed": 1}),
        // An append that does not say it added, or leaves the address out.
        json!({"ok": false, "url": "u"}),
        json!({"url": "u"}),
    ] {
        let reply = answered(200, bad.clone());
        assert_eq!(reply.who(), None, "{bad}");
        assert_eq!(reply.token(), None, "{bad}");
        assert_eq!(reply.filed(), None, "{bad}");
        assert_eq!(reply.withdrawn(), None, "{bad}");
        assert_eq!(reply.changed(), None, "{bad}");
        assert_eq!(reply.appended(), None, "{bad}");
        // The loose bytes are untouched: the typed refusal read them, it
        // did not change them.
        assert_eq!(reply.body, bad);
    }
    // The sentence of a refusal, its problem's title (#2093), typed like
    // the wizard reads it; the old member alone is not read.
    let why = "the body is not a JSON object";
    let reply = answered(400, json!({"title": why, "status": 400}));
    assert_eq!(reply.error(), Some(why));
    assert_eq!(reply.login(), None);
    assert_eq!(answered(400, json!({"error": why})).error(), None);
}
