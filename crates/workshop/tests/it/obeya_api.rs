//! Obeya's sign-in and its first routes on the landing site (tehas-obeya's
//! spec `2026-11-18-obeya.md`, "Sign-in" and "What Obeya asks industry"):
//! `/auth/frame` for Obeya's origin, and `/annex/obeya/take`, `/annex/obeya/serves`,
//! `/annex/obeya/who` and `/annex/obeya/signout`, gated like the wizard's routes.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;

use bytes::Bytes;
use github_client::fake;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::rt::TokioIo;
use net::now;
use serde_json::{Value, json};
use testing::TestDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::web::App;
use workshop_auth::{Auth, Person, Seat, Sites, WizardAccess, challenge};
use workshop_sessions::Sink;
use workshop_sync::Known;
use workshop_sync::Store;
use workshop_sync::obeya::{AnnexKeys, ObeyaAccess};

use crate::support::{
    FACTORY, LANDING, OBEYA, OBEYA_KEY, OFF, Quiet, REPO, WIZARD, WIZARD_KEY, code_in, frame_path,
};

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const PERSON_TOKEN: &str = fake::USER_TOKEN;

struct Rig {
    _dir: TestDir,
    addr: SocketAddr,
    auth: Arc<Auth>,
    cookie: String,
}

/// The workshop with the sign-in, the wizard's access and Obeya's as asked, on
/// for `FACTORY` alone, `markers` the accounts tehas takes work from there,
/// and jules's landing cookie.
async fn rig_with(wizard: bool, obeya: bool, markers: &[&str]) -> Rig {
    let dir = TestDir::new("obeya-api");
    let store = Arc::new(Store::open(&dir.to_path_buf().join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(8);
    let sink: Arc<dyn Sink> = Arc::new(Quiet);
    let app = App::new(store, notify, vec![(FACTORY.to_string(), sink)]);
    let auth = Arc::new(Auth::new(Sites {
        origin: format!("http://{LANDING}"),
    }));
    app.sign_in_with(Arc::clone(&auth));
    if wizard {
        app.wizard_with(
            WizardAccess::new(WIZARD.into(), WIZARD_KEY.into())
                .with_factories([FACTORY.to_string()]),
        );
    }
    if obeya {
        app.obeya_with(
            ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into()).with_factories([FACTORY.to_string()]),
        );
        // The door's table, as the boot reads it (#2261): the one annex
        // the rig serves, with the key it sends.
        app.annex_keys_with(AnnexKeys::new().with_key("obeya".into(), OBEYA_KEY.into()));
    }
    app.set_known(Known {
        factories: [FACTORY.to_string(), OFF.to_string()].into(),
        repos: BTreeMap::from([
            (FACTORY.to_string(), REPO.to_string()),
            (OFF.to_string(), "acme/acme-api".to_string()),
        ]),
        endpoints: Vec::new(),
    });
    app.keep_tickets(
        vec![workshop_sync::ticket_chat::Setup {
            factory: FACTORY.into(),
            repo: REPO.into(),
            tickets: settings::Tickets::Labels,
            markers: markers.iter().map(|m| (*m).to_owned()).collect(),
            machine: Default::default(),
        }],
        // A private repository with no tickets, jules signed in to it and
        // able to read it.
        BTreeMap::from([(
            FACTORY.to_owned(),
            Arc::new(tehas_ports::fake::FakeSite::new(
                &tehas_ports::fake::World::new()
                    .private()
                    .person(workshop::web::person_key("jules").as_str(), "jules"),
            )) as Arc<dyn tehas_ports::Site>,
        )]),
        None,
    );
    let id = auth
        .session_for(Person::new("jules".into(), PERSON_TOKEN.into()), now())
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(app.serve(listener));
    Rig {
        _dir: dir,
        addr,
        auth,
        cookie: format!("industry_session={id}"),
    }
}

async fn rig() -> Rig {
    rig_with(true, true, &["jules"]).await
}

impl Rig {
    /// A request to `host` with `headers`: the status and the body.
    async fn send_to(
        &self,
        host: &str,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (u16, String) {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", host);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let resp = tx
            .send_request(req.body(Full::new(Bytes::from(body))).unwrap())
            .await
            .unwrap();
        let status = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (u16, String) {
        self.send_to(LANDING, method, path, headers, body).await
    }

    /// `path` on the Obeya routes with its key and `session`, as JSON.
    async fn obeya(&self, method: &str, path: &str, session: &str) -> (u16, Value) {
        let (status, body) = self
            .send(
                method,
                path,
                &[
                    ("x-industry-annex", "obeya"),
                    ("x-industry-annex-key", OBEYA_KEY),
                    ("x-industry-session", session),
                ],
                (method == "POST").then(|| json!({})),
            )
            .await;
        (status, serde_json::from_str(&body).unwrap_or(Value::Null))
    }

    /// The code the frame page for `origin` posts, as jules.
    async fn code_for(&self, origin: &str) -> String {
        let (status, page) = self
            .send(
                "GET",
                &frame_path(origin, &challenge(VERIFIER)),
                &[("cookie", &self.cookie)],
                None,
            )
            .await;
        assert_eq!(status, 200, "{page}");
        code_in(&page)
    }

    /// A frame session for jules, the way Obeya gets one.
    async fn session(&self) -> String {
        let code = self.code_for(OBEYA).await;
        let (status, body) = self
            .send(
                "POST",
                "/annex/obeya/take",
                &[
                    ("x-industry-annex", "obeya"),
                    ("x-industry-annex-key", OBEYA_KEY),
                ],
                Some(json!({"code": code, "verifier": VERIFIER})),
            )
            .await;
        assert_eq!(status, 200, "{body}");
        let v: Value = serde_json::from_str(&body).unwrap();
        v["session"].as_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn the_frame_page_posts_to_obeyas_origin_too() {
    let r = rig().await;
    let (status, page) = r
        .send(
            "GET",
            &frame_path(OBEYA, &challenge(VERIFIER)),
            &[("cookie", &r.cookie)],
            None,
        )
        .await;
    assert_eq!(status, 200, "{page}");
    let code = code_in(&page);
    assert!(
        page.contains(&format!(
            "window.opener.postMessage({{code:\"{code}\"}},\"{OBEYA}\")"
        )),
        "{page}"
    );
    assert!(!page.contains(WIZARD), "{page}");
    // The wizard's origin still gets its own.
    let (status, page) = r
        .send(
            "GET",
            &frame_path(WIZARD, &challenge(VERIFIER)),
            &[("cookie", &r.cookie)],
            None,
        )
        .await;
    assert_eq!(status, 200, "{page}");
    assert!(page.contains(&format!("}},\"{WIZARD}\")")), "{page}");
    for other in [
        "http://obeya.tehas/",
        "http://obeya.tehas:8080",
        "https://obeya.tehas",
        "http://evil.example",
    ] {
        let (status, body) = r
            .send(
                "GET",
                &frame_path(other, &challenge(VERIFIER)),
                &[("cookie", &r.cookie)],
                None,
            )
            .await;
        assert_eq!(status, 400, "{other}: {body}");
        assert!(!body.contains("postMessage"));
    }
}

#[tokio::test]
async fn a_code_is_taken_only_by_the_program_it_was_made_for() {
    let r = rig().await;
    // A code posted to Obeya's origin is no code to the wizard, and is spent.
    let code = r.code_for(OBEYA).await;
    let (status, _) = r
        .send(
            "POST",
            "/wizard/take",
            &[("x-industry-wizard", WIZARD_KEY)],
            Some(json!({"code": code, "verifier": VERIFIER})),
        )
        .await;
    assert_eq!(status, 401);
    let (status, _) = r
        .send(
            "POST",
            "/annex/obeya/take",
            &[("x-industry-annex-key", OBEYA_KEY)],
            Some(json!({"code": code, "verifier": VERIFIER})),
        )
        .await;
    assert_eq!(status, 401, "a code is used once, right or wrong");
    // And the other way round.
    let code = r.code_for(WIZARD).await;
    let (status, _) = r
        .send(
            "POST",
            "/annex/obeya/take",
            &[("x-industry-annex-key", OBEYA_KEY)],
            Some(json!({"code": code, "verifier": VERIFIER})),
        )
        .await;
    assert_eq!(status, 401);
    // A wrong verifier is refused.
    let code = r.code_for(OBEYA).await;
    let (status, _) = r
        .send(
            "POST",
            "/annex/obeya/take",
            &[("x-industry-annex-key", OBEYA_KEY)],
            Some(json!({"code": code, "verifier": "A".repeat(43)})),
        )
        .await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn a_wizard_session_is_no_obeya_session() {
    let r = rig().await;
    let code = r
        .auth
        .frame_code(
            Seat::Wizard,
            &Person::new("jules".into(), PERSON_TOKEN.into()),
            &challenge(VERIFIER),
            now(),
        )
        .unwrap();
    let wizard = r
        .auth
        .frame_take(Seat::Wizard, &code, VERIFIER, now())
        .unwrap();
    let (status, _) = r.obeya("GET", "/annex/obeya/who", &wizard).await;
    assert_eq!(status, 401);
    let obeya = r.session().await;
    let (status, body) = r
        .send(
            "GET",
            "/wizard/who",
            &[
                ("x-industry-wizard", WIZARD_KEY),
                ("x-industry-session", &obeya),
            ],
            None,
        )
        .await;
    assert_eq!(status, 401, "{body}");
}

#[tokio::test]
async fn obeya_routes_without_its_key_are_401() {
    let r = rig().await;
    let session = r.session().await;
    let (status, v) = r.obeya("GET", "/annex/obeya/who", &session).await;
    assert_eq!((status, v), (200, json!({"login": "jules"})));
    let wrong = [
        vec![("x-industry-session", session.as_str())],
        vec![
            ("x-industry-annex-key", "nope"),
            ("x-industry-session", session.as_str()),
        ],
        vec![
            ("x-industry-annex-key", ""),
            ("x-industry-session", session.as_str()),
        ],
        // The wizard's key opens only the wizard's routes.
        vec![
            ("x-industry-annex-key", WIZARD_KEY),
            ("x-industry-session", session.as_str()),
        ],
        vec![
            ("x-industry-wizard", WIZARD_KEY),
            ("x-industry-session", session.as_str()),
        ],
        vec![
            ("x-industry-annex-key", "nope"),
            ("x-industry-session", session.as_str()),
            ("cookie", r.cookie.as_str()),
        ],
    ];
    for headers in &wrong {
        for (method, path) in [
            ("GET", "/annex/obeya/who"),
            ("POST", "/annex/obeya/take"),
            ("GET", "/annex/obeya/serves"),
            ("POST", "/annex/obeya/signout"),
            ("GET", "/annex/obeya/other"),
        ] {
            let (status, body) = r.send(method, path, headers, Some(json!({}))).await;
            assert_eq!(status, 401, "{method} {path} {headers:?}: {body}");
            assert!(body.contains("Obeya's key is missing or wrong"), "{body}");
            assert!(!body.contains("jules"));
        }
    }
    // The key without a live session is 401 too, and a cookie is no session.
    for headers in [
        vec![
            ("x-industry-annex", "obeya"),
            ("x-industry-annex-key", OBEYA_KEY),
        ],
        vec![
            ("x-industry-annex", "obeya"),
            ("x-industry-annex-key", OBEYA_KEY),
            ("x-industry-session", "nope"),
        ],
        vec![
            ("x-industry-annex", "obeya"),
            ("x-industry-annex-key", OBEYA_KEY),
            ("cookie", r.cookie.as_str()),
        ],
    ] {
        for (method, path) in [
            ("GET", "/annex/obeya/who"),
            ("POST", "/annex/obeya/signout"),
        ] {
            let (status, body) = r.send(method, path, &headers, None).await;
            assert_eq!(status, 401, "{method} {path} {headers:?}");
            assert!(body.contains("sign in first"), "{body}");
        }
    }
    // An unknown route past the key and the session is not found.
    let (status, _) = r.obeya("GET", "/annex/obeya/other", &session).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn obeya_serves_the_factories_it_is_on_for() {
    let r = rig().await;
    let (status, body) = r
        .send(
            "GET",
            "/annex/obeya/serves",
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
            ],
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v, json!({"factories": [FACTORY]}));
}

#[tokio::test]
async fn who_says_what_the_person_may_do_on_a_factory() {
    let r = rig().await;
    let session = r.session().await;
    let (status, v) = r
        .obeya(
            "GET",
            &format!("/annex/obeya/who?factory={FACTORY}"),
            &session,
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["login"], "jules");
    assert_eq!(v["can_read"], true);
    assert_eq!(v["visibility"], "private");
    assert_eq!(v["allowed"], true);
    assert!(v.get("can_file").is_some(), "{v}");

    let (status, v) = r
        .obeya("GET", &format!("/annex/obeya/who?factory={OFF}"), &session)
        .await;
    assert_eq!(status, 404, "{v}");
    assert_eq!(v["error"], "Obeya is not on for that factory");
}

#[tokio::test]
async fn who_says_when_tehas_takes_no_work_from_the_person() {
    let r = rig_with(true, true, &["teammate"]).await;
    let session = r.session().await;
    let (status, v) = r
        .obeya(
            "GET",
            &format!("/annex/obeya/who?factory={FACTORY}"),
            &session,
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["allowed"], false);
}

#[tokio::test]
async fn signout_ends_that_session_alone() {
    let r = rig().await;
    let one = r.session().await;
    let two = r.session().await;
    let (status, v) = r.obeya("POST", "/annex/obeya/signout", &one).await;
    assert_eq!((status, v), (200, json!({"signed_out": true})));
    let (status, _) = r.obeya("GET", "/annex/obeya/who", &one).await;
    assert_eq!(status, 401);
    let (status, _) = r.obeya("POST", "/annex/obeya/signout", &one).await;
    assert_eq!(status, 401);
    let (status, _) = r.obeya("GET", "/annex/obeya/who", &two).await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn a_landing_sign_out_ends_obeyas_sessions() {
    let r = rig().await;
    let session = r.session().await;
    let (status, _) = r
        .send(
            "POST",
            "/auth/signout",
            &[
                ("cookie", &r.cookie),
                ("origin", &format!("http://{LANDING}")),
            ],
            None,
        )
        .await;
    assert_eq!(status, 303);
    let (status, _) = r.obeya("GET", "/annex/obeya/who", &session).await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn obeyas_routes_are_only_on_the_landing_site() {
    let r = rig().await;
    let session = r.session().await;
    let (status, body) = r
        .send_to(
            "chat.example.org",
            "GET",
            "/annex/obeya/who",
            &[
                ("x-industry-annex-key", OBEYA_KEY),
                ("x-industry-session", &session),
            ],
            None,
        )
        .await;
    assert_ne!(status, 200, "{body}");
    assert!(!body.contains("jules"), "{body}");
}

#[tokio::test]
async fn without_obeya_there_is_no_obeya_sign_in_and_no_obeya_route() {
    let r = rig_with(true, false, &["jules"]).await;
    let (status, body) = r
        .send(
            "GET",
            &frame_path(OBEYA, &challenge(VERIFIER)),
            &[("cookie", &r.cookie)],
            None,
        )
        .await;
    assert_eq!(status, 400, "{body}");
    assert!(!body.contains("postMessage"));
    for (method, path) in [
        ("POST", "/annex/obeya/take"),
        ("GET", "/annex/obeya/serves"),
        ("GET", "/annex/obeya/who"),
        ("POST", "/annex/obeya/signout"),
    ] {
        let (status, _) = r
            .send(method, path, &[("x-industry-annex-key", OBEYA_KEY)], None)
            .await;
        assert_eq!(status, 401, "{method} {path}");
    }
}

#[tokio::test]
async fn obeya_signs_in_without_the_wizard() {
    let r = rig_with(false, true, &["jules"]).await;
    let (status, body) = r
        .send(
            "GET",
            &frame_path(WIZARD, &challenge(VERIFIER)),
            &[("cookie", &r.cookie)],
            None,
        )
        .await;
    assert_eq!(status, 400, "{body}");
    assert!(!body.contains("postMessage"));
    let session = r.session().await;
    let (status, v) = r.obeya("GET", "/annex/obeya/who", &session).await;
    assert_eq!((status, v), (200, json!({"login": "jules"})));
    // The wizard's routes stay shut, to Obeya's key and session too.
    let (status, _) = r
        .send(
            "GET",
            "/wizard/who",
            &[
                ("x-industry-wizard", OBEYA_KEY),
                ("x-industry-session", &session),
            ],
            None,
        )
        .await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn the_door_answers_one_refusal_to_all_four_causes() {
    // #2261, epic #2155 item 4: the annex header names the annex and the
    // key opens only its own routes. A name missing, a name that is not
    // this annex's, a key missing and a key wrong all answer 401 and the
    // one sentence, byte-identical: the door says nothing of what it
    // holds. The right pair answers 200, so the refusals refuse for the
    // door and not for the rig.
    let r = rig().await;
    let (status, _) = r
        .send(
            "GET",
            "/annex/obeya/serves",
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
            ],
            None,
        )
        .await;
    assert_eq!(status, 200, "the annex names itself and carries its key");
    let mut bodies = Vec::new();
    for headers in [
        vec![("x-industry-annex-key", OBEYA_KEY)],
        vec![("x-industry-annex", "obeya")],
        vec![
            ("x-industry-annex", "yokoten"),
            ("x-industry-annex-key", OBEYA_KEY),
        ],
        vec![
            ("x-industry-annex", "obeya"),
            ("x-industry-annex-key", "wrong"),
        ],
    ] {
        let (status, body) = r.send("GET", "/annex/obeya/serves", &headers, None).await;
        assert_eq!(status, 401, "{headers:?}: {body}");
        assert!(
            body.contains("Obeya's key is missing or wrong"),
            "{headers:?}: {body}"
        );
        bodies.push(body);
    }
    assert!(
        bodies.windows(2).all(|w| w[0] == w[1]),
        "the four answers differ: {bodies:?}"
    );
}

/// The 28 routes industry 2.0 served Obeya at, each with a path that
/// fills its placeholders: `<factory>` is the factory Obeya is on for.
const ROUTES_OF_2_0: [(&str, &str); 28] = [
    ("GET", "/obeya/f/acme-web/activity"),
    ("GET", "/obeya/f/acme-web/events"),
    ("GET", "/obeya/f/acme-web/queue"),
    ("GET", "/obeya/f/acme-web/releases"),
    ("GET", "/obeya/f/acme-web/report"),
    ("GET", "/obeya/f/acme-web/skills"),
    ("GET", "/obeya/f/acme-web/ticket/1"),
    ("GET", "/obeya/f/acme-web/ticket/1/debug"),
    ("GET", "/obeya/f/acme-web/ticket/1/entry/1"),
    ("GET", "/obeya/f/acme-web/ticket/1/session"),
    ("GET", "/obeya/f/acme-web/tickets"),
    ("GET", "/obeya/serves"),
    ("GET", "/obeya/who"),
    ("POST", "/obeya/f/acme-web/file"),
    ("POST", "/obeya/f/acme-web/queue"),
    ("POST", "/obeya/f/acme-web/releases/apply"),
    ("POST", "/obeya/f/acme-web/releases/move"),
    ("POST", "/obeya/f/acme-web/releases/plan"),
    ("POST", "/obeya/f/acme-web/releases/prepare"),
    ("POST", "/obeya/f/acme-web/releases/release"),
    ("POST", "/obeya/f/acme-web/report"),
    ("POST", "/obeya/f/acme-web/ticket/1/act"),
    ("POST", "/obeya/f/acme-web/ticket/1/change"),
    ("POST", "/obeya/f/acme-web/ticket/1/comment"),
    ("POST", "/obeya/f/acme-web/ticket/1/text"),
    ("POST", "/obeya/f/acme-web/ticket/1/withdraw"),
    ("POST", "/obeya/signout"),
    ("POST", "/obeya/take"),
];

#[tokio::test]
async fn the_2_0_routes_are_not_found_with_the_right_name_and_key() {
    // #2263 part 2: Obeya's routes are served under /annex/obeya/ and
    // nowhere else, with no alias period. Each of 2.0's 28 paths, asked
    // as Obeya asked it with everything right (its name, its key in both
    // the 2.0 header and the annex key header, a live frame session) and
    // a landing session on top, is a path the workshop does not serve.
    let r = rig().await;
    let session = r.session().await;
    let right = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
        ("x-industry-obeya", OBEYA_KEY),
        ("x-industry-session", session.as_str()),
    ];
    for (method, path) in ROUTES_OF_2_0 {
        let mut headers = right.to_vec();
        headers.push(("cookie", r.cookie.as_str()));
        let (status, body) = r.send(method, path, &headers, Some(json!({}))).await;
        assert_eq!(status, 404, "{method} {path}: {body}");
        // Without the landing session it is the sign-in, as for any path
        // the workshop does not serve: never an answer of Obeya's.
        let (status, body) = r.send(method, path, &right, Some(json!({}))).await;
        assert!(
            serde_json::from_str::<Value>(&body).is_err() || status == 404,
            "{method} {path}: {status} {body}"
        );
    }
    // The same routes answer under the annex's prefix: the right pair
    // passes the door there.
    let (status, body) = r.send("GET", "/annex/obeya/serves", &right, None).await;
    assert_eq!(status, 200, "{body}");
    let (status, v) = r.obeya("GET", "/annex/obeya/who", &session).await;
    assert_eq!((status, v), (200, json!({"login": "jules"})));
}

#[tokio::test]
async fn the_2_0_key_header_with_the_right_key_is_refused() {
    // #2263 part 2: the key rides in x-industry-annex-key alone. The
    // right key in 2.0's x-industry-obeya, with the right name, is the
    // door's one refusal, as a missing key is.
    let r = rig().await;
    let (status, body) = r
        .send(
            "GET",
            "/annex/obeya/serves",
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-obeya", OBEYA_KEY),
            ],
            None,
        )
        .await;
    assert_eq!(status, 401, "{body}");
    assert!(body.contains("Obeya's key is missing or wrong"), "{body}");
    assert!(!body.contains("acme-web"), "{body}");
}

#[test]
fn a_key_opens_only_the_annex_it_was_read_for() {
    // The door's table (unit): a name with no entry, an empty key and a
    // header for no name all answer false alike.
    let keys = AnnexKeys::new()
        .with_key("obeya".into(), OBEYA_KEY.into())
        .with_key("empty".into(), String::new());
    assert!(keys.admits(Some("obeya"), Some(OBEYA_KEY)));
    assert!(!keys.admits(Some("obeya"), Some("wrong")));
    assert!(!keys.admits(Some("obeya"), None));
    assert!(!keys.admits(None, Some(OBEYA_KEY)));
    assert!(!keys.admits(Some("yokoten"), Some(OBEYA_KEY)));
    assert!(!keys.admits(Some("empty"), Some("")));
    assert!(!keys.admits(Some("empty"), None));
}
