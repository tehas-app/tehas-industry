//! Obeya's sign-in and its first routes on the landing site (tehas-obeya's
//! spec `2026-11-18-obeya.md`, "Sign-in" and "What Obeya asks industry"):
//! the code for a page at Obeya's origin, and `/annex/obeya/take`, `/annex/obeya/serves`,
//! `/annex/obeya/who` and `/annex/obeya/signout`, gated by Obeya's key.

use std::collections::BTreeMap;
use std::sync::Arc;

use net::now;
use serde_json::{Value, json};
use testing::TestDir;
use tokio::sync::broadcast;
use workshop::web::App;
use workshop_auth::{Auth, Person, Sites, challenge};
use workshop_sessions::Sink;
use workshop_sync::Known;
use workshop_sync::Store;
use workshop_sync::obeya::{AnnexKeys, ObeyaAccess};

use crate::doors::{Answer, Doors};
use crate::support::{FACTORY, LANDING, OBEYA, OBEYA_KEY, OFF, Quiet, REPO};

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const PERSON_TOKEN: &str = crate::ports_fake::USER_TOKEN;

struct Rig {
    _dir: TestDir,
    doors: Doors,
    /// The handle of jules's sign-in by the program.
    handle: String,
    /// The cookie of a session of jules's on the landing site, which no door
    /// here takes.
    cookie: String,
}

/// The workshop with the sign-in and Obeya's access as asked, on for
/// `FACTORY` alone, `markers` the accounts tehas takes work from there,
/// and jules signed in.
async fn rig_with(obeya: bool, markers: &[&str]) -> Rig {
    rig_over(obeya, markers, crate::ports_forward::Hooks::default()).await
}

/// The same, its site with `hooks`.
async fn rig_over(obeya: bool, markers: &[&str], hooks: crate::ports_forward::Hooks) -> Rig {
    let dir = TestDir::new("obeya-api");
    let store = Arc::new(Store::open(&dir.to_path_buf().join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(8);
    let sink: Arc<dyn Sink> = Arc::new(Quiet);
    let app = App::new(store, notify, vec![(FACTORY.to_string(), sink)]);
    let auth = Arc::new(Auth::new(Sites {
        origin: format!("http://{LANDING}"),
    }));
    app.sign_in_with(Arc::clone(&auth));
    if obeya {
        app.obeya_with(
            ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into()).with_factories([FACTORY.to_string()]),
        );
        // The door's table, as the boot reads it (#2261): the one annex
        // the rig serves, with the key it sends.
        app.annex_keys_with(crate::support::obeya_keys());
    }
    app.set_known(Known {
        factories: [FACTORY.to_string(), OFF.to_string()].into(),
        repos: BTreeMap::from([
            (FACTORY.to_string(), REPO.to_string()),
            (OFF.to_string(), "acme/acme-api".to_string()),
        ]),
        endpoints: Vec::new(),
    });
    let jules = Person::new("jules".into(), PERSON_TOKEN.into());
    app.keep_tickets(
        vec![workshop_sync::ticket_chat::Setup {
            factory: FACTORY.into(),
            repo: REPO.into(),
            tickets: settings::Tickets::Labels,
            markers: markers.iter().map(|m| (*m).to_owned()).collect(),
            machine: Default::default(),
        }],
        // A private repository with no tickets, jules signed in to it and
        // able to read it, known to it by the key of their own session.
        BTreeMap::from([(
            FACTORY.to_owned(),
            Arc::new(crate::ports_forward::PassSite::with(
                Arc::new(tehas_ports::fake::FakeSite::new(
                    &tehas_ports::fake::World::new()
                        .private()
                        .person(jules.key(), "jules"),
                )),
                hooks,
            )) as Arc<dyn tehas_ports::Site>,
        )]),
    );
    let id = auth.session_for(jules.clone(), now()).unwrap();
    let doors = Doors::of(&app, dir.path());
    let handle = doors.handle(jules);
    Rig {
        _dir: dir,
        doors,
        handle,
        cookie: format!("industry_session={id}"),
    }
}

async fn rig() -> Rig {
    rig_with(true, &["jules"]).await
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
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let ask = (method, host, path);
        let got = self.doors.ask(ask, None, headers, &body).await;
        (got.status, String::from_utf8_lossy(&got.body).into_owned())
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

    /// What the program is answered for the page at `origin`, as jules.
    async fn frame(&self, origin: &str) -> Answer {
        let asked = challenge(VERIFIER);
        self.doors.frame_asked(&self.handle, origin, &asked).await
    }

    /// The code for the page at Obeya's origin, as jules.
    async fn code(&self) -> String {
        let asked = challenge(VERIFIER);
        self.doors.frame(&self.handle, OBEYA, &asked).await
    }

    /// A frame session for jules, the way Obeya gets one.
    async fn session(&self) -> String {
        let code = self.code().await;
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

/// The page that posts the code to the origin it was asked for is the
/// Interface's; which origin has a code is said here.
#[tokio::test]
async fn a_code_is_for_a_page_at_obeyas_origin_alone() {
    let r = rig().await;
    let got = r.frame(OBEYA).await;
    assert_eq!(got.status, 200, "{got:?}");
    assert_eq!(got.json()["code"].as_str().map(str::len), Some(64));
    for other in [
        "http://obeya.tehas/",
        "http://obeya.tehas:8080",
        "https://obeya.tehas",
        "http://evil.example",
    ] {
        let got = r.frame(other).await;
        assert_eq!(got.status, 400, "{other}: {got:?}");
        assert!(got.json().get("code").is_none(), "{other}: {got:?}");
    }
}

#[tokio::test]
async fn a_code_is_taken_once_and_with_its_verifier() {
    let r = rig().await;
    // A code is used once.
    let code = r.code().await;
    for want in [200, 401] {
        let (status, _) = r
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
        assert_eq!(status, want, "a code is used once");
    }
    // A wrong verifier is refused.
    let code = r.code().await;
    let (status, _) = r
        .send(
            "POST",
            "/annex/obeya/take",
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
            ],
            Some(json!({"code": code, "verifier": "A".repeat(43)})),
        )
        .await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn obeya_routes_without_its_key_are_401() {
    let r = rig().await;
    let session = r.session().await;
    let (status, v) = r.obeya("GET", "/annex/obeya/who", &session).await;
    assert_eq!(
        (status, v),
        (
            200,
            json!({"account": "1", "code_host": "github.com", "login": "jules"})
        )
    );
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
    assert_eq!(v["title"], "Obeya is not on for that factory");
}

/// The ticket is read with the App's own credential. One the site refuses
/// signs nobody out.
#[tokio::test]
async fn who_keeps_the_sign_in_when_the_app_cannot_read_the_ticket() {
    let none = crate::ports_forward::Hooks::default;
    let board = crate::ports_forward::Hooks {
        board: Some(Arc::new(|_, _, _| Err(tehas_ports::Outcome::SignedOut))),
        ..none()
    };
    // No ticket has the number, so what it is, is asked too.
    let tickets = crate::ports_forward::Hooks {
        tickets: Some(Arc::new(|_, _, _| Err(tehas_ports::Outcome::SignedOut))),
        ..none()
    };
    for hooks in [board, tickets] {
        let r = rig_over(true, &["jules"], hooks).await;
        let session = r.session().await;
        let who = format!("/annex/obeya/who?factory={FACTORY}");
        let (status, v) = r.obeya("GET", &format!("{who}&number=1"), &session).await;
        assert_eq!(status, 502, "{v}");
        let (status, v) = r.obeya("GET", &who, &session).await;
        assert_eq!(status, 200, "{v}");
    }
}

#[tokio::test]
async fn who_says_when_tehas_takes_no_work_from_the_person() {
    let r = rig_with(true, &["teammate"]).await;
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
    assert_eq!(r.obeya("GET", "/annex/obeya/who", &session).await.0, 200);
    assert_eq!(r.doors.sign_out(&r.handle).await.status, 204);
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
                ("x-industry-annex", "obeya"),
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
    let r = rig_with(false, &["jules"]).await;
    // With no annex to sign in to, there is no code at all.
    let got = r.frame(OBEYA).await;
    assert_eq!(got.status, 404, "{got:?}");
    assert!(got.json().get("code").is_none(), "{got:?}");
    let right = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
    ];
    for (method, path) in [
        ("POST", "/annex/obeya/take"),
        ("GET", "/annex/obeya/serves"),
        ("GET", "/annex/obeya/who"),
        ("POST", "/annex/obeya/signout"),
    ] {
        let (status, _) = r.send(method, path, &right, None).await;
        assert_eq!(status, 401, "{method} {path}");
    }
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
    // the 2.0 header and the annex key header, a live frame session), with
    // a landing session on top and without, is a path that neither the
    // port nor the program's socket serves.
    let r = rig().await;
    let session = r.session().await;
    let right = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
        ("x-industry-obeya", OBEYA_KEY),
        ("x-industry-session", session.as_str()),
    ];
    for (method, path) in ROUTES_OF_2_0 {
        let ask = (method, LANDING, path);
        let mut signed = right.to_vec();
        signed.push(("cookie", r.cookie.as_str()));
        for headers in [&signed[..], &right] {
            let got = r.doors.at_the_port(ask, headers, "{}").await;
            assert_eq!(got.status, 404, "{method} {path}: {got:?}");
        }
        let got = r.doors.passed_on(ask, &right).await;
        assert_eq!(got.status, 404, "{method} {path}: {got:?}");
    }
    // The same routes answer under the annex's prefix: the right pair
    // passes the door there.
    let (status, body) = r.send("GET", "/annex/obeya/serves", &right, None).await;
    assert_eq!(status, 200, "{body}");
    let (status, v) = r.obeya("GET", "/annex/obeya/who", &session).await;
    assert_eq!(
        (status, v),
        (
            200,
            json!({"account": "1", "code_host": "github.com", "login": "jules"})
        )
    );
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
