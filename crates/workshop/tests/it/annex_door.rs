//! The door of the annexes the settings register beside Obeya (#3225):
//! `take`, `serves`, `who` and `signout` under `/annex/<name>/`, each annex
//! by its own key, grants and sessions, and which doors the start opens.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::rt::TokioIo;
use net::now;
use serde_json::{Value, json};
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{AccountKind, Site, Standing};
use testing::TestDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::AnnexAccess;
use workshop::web::App;
use workshop_auth::{Auth, Person, Served, Sites, challenge};
use workshop_sessions::Sink;
use workshop_sync::obeya::{Admit, AnnexKeys, Asks, Grant, Grants, ObeyaAccess};
use workshop_sync::{Known, Store};

use crate::samples;
use crate::support::{
    FACTORY, LANDING, OBEYA, OBEYA_KEY, OFF, Quiet, REPO, code_in, frame_path, obeya_keys,
};

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
/// Each annex of the rig: its name, its origin and its key. `memo` is on for
/// `FACTORY`, `plans` for `OFF`; both hold `person`.
const ANNEXES: [(&str, &str, &str); 3] = [
    ("obeya", OBEYA, OBEYA_KEY),
    ("memo", "http://memo.tehas", "memo-key"),
    ("plans", "http://plans.tehas", "plans-key"),
];
const REFUSED: &str = "The annex's key is missing or wrong.";

struct Rig {
    _dir: TestDir,
    addr: SocketAddr,
    app: Arc<App>,
    cookie: String,
}

/// The workshop with the doors of [`ANNEXES`], and of Obeya when `obeya`,
/// with `memo` and `plans` holding `grants`.
async fn rig_with(obeya: bool, grants: &[&str]) -> Rig {
    let dir = TestDir::new("annex-door");
    let store = Arc::new(Store::open(&dir.join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(8);
    let sink: Arc<dyn Sink> = Arc::new(Quiet);
    let app = App::new(store, notify, vec![(FACTORY.to_owned(), sink)]);
    let auth = Arc::new(Auth::new(Sites {
        origin: format!("http://{LANDING}"),
    }));
    app.sign_in_with(Arc::clone(&auth));
    let mut keys = AnnexKeys::new();
    if obeya {
        app.obeya_with(
            ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into()).with_factories([FACTORY.to_owned()]),
        );
        keys = obeya_keys();
    }
    let jules = Person::new("jules".into(), crate::ports_fake::USER_TOKEN.into());
    let mut access = BTreeMap::new();
    for ((name, origin, key), on) in ANNEXES[1..].iter().zip([FACTORY, OFF]) {
        keys = keys
            .with_key((*name).to_owned(), (*key).to_owned())
            .with_grants((*name).to_owned(), Grants::of_words(grants));
        access.insert(
            (*name).to_owned(),
            AnnexAccess::new((*origin).to_owned(), [on.to_owned()]),
        );
    }
    app.annex_keys_with(keys);
    app.annexes_with(access);
    // The code host as the workshop reads it for `FACTORY`; it has none of
    // `OFF`.
    let world = World::new()
        .private()
        .with_account("jules", AccountKind::Person, Standing::Write);
    world
        .clone()
        .person(jules.key(), jules.login.as_str())
        .ticket(7, |t| t.title("Issue 7").author("jules"));
    app.keep_tickets(
        vec![],
        BTreeMap::from([(
            FACTORY.to_owned(),
            Arc::new(FakeSite::new(&world)) as Arc<dyn Site>,
        )]),
    );
    app.set_known(Known {
        factories: [FACTORY.to_owned(), OFF.to_owned()].into(),
        repos: BTreeMap::from([
            (FACTORY.to_owned(), REPO.to_owned()),
            (OFF.to_owned(), "acme/acme-api".to_owned()),
        ]),
        endpoints: Vec::new(),
    });
    let id = auth.session_for(jules, now()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(Arc::clone(&app).serve(listener));
    Rig {
        _dir: dir,
        addr,
        app,
        cookie: format!("industry_session={id}"),
    }
}

async fn rig() -> Rig {
    rig_with(true, &["person"]).await
}

impl Rig {
    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &Value,
    ) -> (u16, String) {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", LANDING);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let req = req.body(Full::new(Bytes::from(body.to_string()))).unwrap();
        let resp = tx.send_request(req).await.unwrap();
        let status = resp.status().as_u16();
        // Every door's answer says the served APIs, and no other page's.
        let apis = resp.headers().get("x-industry-apis");
        assert_eq!(
            apis.is_some_and(|v| v.to_str().unwrap().contains("door=")),
            path.starts_with("/annex/"),
            "{method} {path}"
        );
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    /// `route` at the door of `at`, asked as the annex `name` with `key`.
    async fn ask(
        &self,
        at: &str,
        (name, key): (&str, &str),
        (method, route): (&str, &str),
        session: Option<&str>,
        body: Value,
    ) -> (u16, String) {
        let mut headers = vec![("x-industry-annex", name), ("x-industry-annex-key", key)];
        headers.extend(session.map(|s| ("x-industry-session", s)));
        self.send(method, &format!("/annex/{at}/{route}"), &headers, &body)
            .await
    }

    /// `route` at the door of `name`, asked with its own key.
    async fn own(
        &self,
        name: &str,
        route: (&str, &str),
        session: Option<&str>,
        body: Value,
    ) -> (u16, String) {
        self.ask(name, (name, key_of(name)), route, session, body)
            .await
    }

    /// A code the frame page gives the page at `name`'s origin, as jules.
    async fn code(&self, name: &str) -> String {
        let origin = ANNEXES.iter().find(|a| a.0 == name).unwrap().1;
        let path = frame_path(origin, &challenge(VERIFIER));
        let cookie = [("cookie", self.cookie.as_str())];
        let (status, page) = self.send("GET", &path, &cookie, &Value::Null).await;
        assert_eq!(status, 200, "{page}");
        assert!(page.contains(&format!("}},\"{origin}\")")), "{page}");
        code_in(&page)
    }

    async fn take(&self, name: &str, code: &str) -> (u16, String) {
        let body = json!({"code": code, "verifier": VERIFIER});
        self.own(name, ("POST", "take"), None, body).await
    }

    /// A session of jules's at `name`.
    async fn session(&self, name: &str) -> String {
        let (status, body) = self.take(name, &self.code(name).await).await;
        assert_eq!(status, 200, "{body}");
        let v: Value = serde_json::from_str(&body).unwrap();
        v["session"].as_str().unwrap().to_owned()
    }

    async fn who(&self, name: &str, session: &str) -> (u16, String) {
        self.own(name, ("GET", "who"), Some(session), Value::Null)
            .await
    }
}

/// What `who` answers of the rig's person.
const WHO: &str = r#"{"account":"1","code_host":"github.com","login":"jules"}"#;

fn key_of(name: &str) -> &'static str {
    ANNEXES.iter().find(|a| a.0 == name).unwrap().2
}

#[tokio::test]
async fn each_annex_signs_a_person_in_and_out_at_its_own_door() {
    // With Obeya and without it: no door hangs on another.
    for obeya in [true, false] {
        let r = rig_with(obeya, &["person"]).await;
        for (name, _, _) in &ANNEXES[1..] {
            let session = r.session(name).await;
            let (status, body) = r.who(name, &session).await;
            assert_eq!((status, body.as_str()), (200, WHO));
            let out = r
                .own(name, ("POST", "signout"), Some(&session), Value::Null)
                .await;
            assert_eq!(out, (200, r#"{"signed_out":true}"#.to_owned()));
            assert_eq!(r.who(name, &session).await.0, 401);
        }
    }
}

/// The door asks for the annex's name, its key and its grant before it looks at
/// a code: what it refuses there leaves the code good. A verifier of a wrong
/// shape comes after them and uses it up.
#[tokio::test]
async fn a_code_is_looked_at_after_the_annexs_name_key_and_grant() {
    let moment = || workshop::Moment {
        wall: now(),
        steady: std::time::Instant::now(),
    };
    let code_of = |r: &Rig| {
        let people = r.app.people();
        let person = Person::signed_in("jules".into(), "1".into(), "t".into(), now() + 3600);
        let handle = people.open(person, moment()).unwrap();
        let code = people.frame_code(handle.expose(), "memo", &challenge(VERIFIER), moment());
        code.unwrap().expose().to_owned()
    };
    let route = ("POST", "take");
    let r = rig().await;
    let code = code_of(&r);
    let good = json!({"code": code, "verifier": VERIFIER});
    for (at, named) in [
        ("memo", ("memo", "plans-key")),
        ("memo", ("plans", "plans-key")),
        ("memo", ("memo", "")),
        ("plans", ("memo", "memo-key")),
        // A door of its own, and a code that is another annex's.
        ("plans", ("plans", "plans-key")),
    ] {
        let (status, body) = r.ask(at, named, route, None, good.clone()).await;
        assert_eq!(status, 401, "{at} {named:?}: {body}");
    }
    let no_verifier = json!({"code": code});
    assert_eq!(r.own("memo", route, None, no_verifier).await.0, 400);
    assert_eq!(r.own("memo", route, None, good.clone()).await.0, 200);
    assert_eq!(r.own("memo", route, None, good).await.0, 401);

    let code = code_of(&r);
    for (verifier, want) in [(&VERIFIER[..42], 401), (VERIFIER, 401)] {
        let body = json!({"code": code, "verifier": verifier});
        assert_eq!(r.own("memo", route, None, body).await.0, want);
    }

    let r = rig_with(true, &[]).await;
    let code = code_of(&r);
    let body = json!({"code": code, "verifier": VERIFIER});
    assert_eq!(r.own("memo", route, None, body).await.0, 403);
    let people = r.app.people();
    let took = people.frame_take("memo", &code, VERIFIER, moment());
    assert!(took.is_some(), "the code is still good");
}

#[tokio::test]
async fn an_annexs_key_opens_no_other_door() {
    let r = rig().await;
    let routes = [
        ("POST", "take"),
        ("GET", "serves"),
        ("GET", "who"),
        ("POST", "signout"),
        ("GET", "f/acme-web/tickets"),
        ("GET", "other"),
    ];
    for (at, _, own) in ANNEXES {
        let session = r.session(at).await;
        // What a name nothing registers gets, at a door of its own.
        for route in routes {
            let nobody = r
                .ask("nobody", ("nobody", "x"), route, None, json!({}))
                .await;
            assert_eq!(nobody.0, 401, "{route:?}");
            assert!(nobody.1.contains(REFUSED), "{}", nobody.1);
            for (name, _, key) in ANNEXES.iter().filter(|a| a.0 != at) {
                // As itself, as the door's annex with its own key, and as
                // itself with the door's key.
                for (named, sent) in [(*name, *key), (at, *key), (*name, own)] {
                    let got = r
                        .ask(at, (named, sent), route, Some(&session), json!({}))
                        .await;
                    assert_eq!(got.0, 401, "{at} {named} {route:?}: {}", got.1);
                    if at != "obeya" {
                        assert_eq!(got, nobody, "{at} {named} {route:?}");
                    }
                }
            }
        }
        assert_eq!(
            r.who(at, &session).await.0,
            200,
            "{at}'s session still lives"
        );
    }
}

#[tokio::test]
async fn an_annexs_code_and_session_are_nothing_at_another() {
    let r = rig().await;
    for (from, _, _) in ANNEXES {
        let session = r.session(from).await;
        for (at, _, _) in ANNEXES.iter().filter(|a| a.0 != from) {
            assert_eq!(r.take(at, &r.code(from).await).await.0, 401, "{from} {at}");
            let (status, body) = r.who(at, &session).await;
            assert_eq!(status, 401, "{from} {at}");
            assert!(body.contains("sign in first"), "{body}");
            let out = r
                .own(at, ("POST", "signout"), Some(&session), Value::Null)
                .await;
            assert_eq!(out.0, 401, "{from} {at}");
        }
        assert_eq!(r.who(from, &session).await.0, 200, "{from}");
    }
}

#[tokio::test]
async fn an_annex_with_no_grant_for_a_route_is_refused_it() {
    let r = rig_with(true, &[]).await;
    for (name, _, _) in &ANNEXES[1..] {
        for route in [("POST", "take"), ("GET", "who"), ("POST", "signout")] {
            let (status, body) = r.own(name, route, None, json!({})).await;
            assert_eq!(status, 403, "{name} {route:?}");
            assert!(body.contains("holds no grant for this route"), "{body}");
        }
        // The key's own route asks for none.
        assert_eq!(
            r.own(name, ("GET", "serves"), None, Value::Null).await.0,
            200
        );
    }
    // Obeya's grants are its own.
    let session = r.session("obeya").await;
    assert_eq!(r.who("obeya", &session).await.0, 200);
}

#[tokio::test]
async fn serves_names_the_factories_that_annex_is_on_for() {
    let r = rig().await;
    for (name, on) in [("obeya", FACTORY), ("memo", FACTORY), ("plans", OFF)] {
        let (status, body) = r.own(name, ("GET", "serves"), None, Value::Null).await;
        assert_eq!(status, 200, "{name}");
        assert_eq!(body, json!({ "factories": [on] }).to_string(), "{name}");
    }
    // `who` knows no other factory either.
    let session = r.session("plans").await;
    let who = format!("who?factory={FACTORY}");
    let (status, body) = r
        .own("plans", ("GET", &who), Some(&session), Value::Null)
        .await;
    assert_eq!(status, 404, "{body}");
    assert!(
        body.contains("The annex is not on for that factory."),
        "{body}"
    );
}

/// A person whose account is not known has no `who` at the door of an annex
/// beside Obeya either: with a factory and without, they sign in first.
#[tokio::test]
async fn who_at_an_annex_s_own_door_answers_nobody_without_an_account() {
    let r = rig().await;
    let person = |account: &str| {
        let token = crate::ports_fake::USER_TOKEN.to_owned();
        Person::signed_in("jules".into(), account.into(), token, i64::MAX)
    };
    let (people, asked) = (r.app.people(), challenge(VERIFIER));
    let at = workshop::Moment {
        wall: now(),
        steady: std::time::Instant::now(),
    };
    for (account, want) in [("7", 200), ("", 401), ("0", 401)] {
        let handle = people.open(person(account), at).unwrap();
        let code = people.frame_code(handle.expose(), "memo", &asked, at);
        let (status, taken) = r.take("memo", code.unwrap().expose()).await;
        assert_eq!(status, 200, "{taken}");
        let taken: Value = serde_json::from_str(&taken).unwrap();
        let session = taken["session"].as_str();
        // `memo` is not on for the other factory, which an account hears.
        for route in ["who".to_owned(), format!("who?factory={OFF}")] {
            let want = if want == 200 && route != "who" {
                404
            } else {
                want
            };
            let (status, body) = r.own("memo", ("GET", &route), session, Value::Null).await;
            assert_eq!(status, want, "{account:?} {route}: {body}");
            if want == 401 {
                let body: Value = serde_json::from_str(&body).unwrap();
                assert_eq!(body["title"], "sign in first");
                assert!(
                    body["type"].as_str().unwrap().ends_with(":sign-in"),
                    "{body}"
                );
            }
        }
    }
}

/// `tests/samples/door/` is what an annex beside Obeya is answered, every
/// kind of answer once; the `door` API's record is made from it (`cargo
/// xtask api-versions`). `UPDATE_DOOR_SAMPLES=1` writes the files again.
#[tokio::test]
async fn the_door_samples_are_what_another_annex_is_answered() {
    let r = rig().await;
    let (session, off) = (r.session("memo").await, r.session("plans").await);
    let code = json!({"code": r.code("memo").await, "verifier": VERIFIER});
    let s = Some(session.as_str());
    let get = async |route: &str| r.own("memo", ("GET", route), s, Value::Null).await;
    let take = async |body: &Value| r.own("memo", ("POST", "take"), None, body.clone()).await;
    let who = |f: &str, more: &str| format!("who?factory={f}{more}");
    let at_off = who(OFF, "");
    let none = rig_with(false, &[]).await;
    let got = [
        ("serves", get("serves").await),
        ("take", take(&code).await),
        ("take.refused", take(&code).await),
        ("take.bad", take(&json!({})).await),
        ("who", get("who").await),
        ("who.factory", get(&who(FACTORY, "")).await),
        ("who.ticket", get(&who(FACTORY, "&number=7")).await),
        ("who.bad", get(&who(FACTORY, "&number=x")).await),
        ("who.not-on", get(&at_off).await),
        // `plans` is on for a factory the workshop has no site of.
        (
            "who.no-site",
            r.own("plans", ("GET", &at_off), Some(&off), Value::Null)
                .await,
        ),
        (
            "error.session",
            r.own("memo", ("GET", "who"), None, Value::Null).await,
        ),
        (
            "error.key",
            r.ask("memo", ("memo", "x"), ("GET", "who"), s, Value::Null)
                .await,
        ),
        (
            "error.grant",
            none.own("memo", ("GET", "who"), None, Value::Null).await,
        ),
        (
            "signout",
            r.own("memo", ("POST", "signout"), s, Value::Null).await,
        ),
    ];
    let now: BTreeMap<String, String> = got
        .into_iter()
        .map(|(name, (status, body))| {
            let body: Value = serde_json::from_str(&body).unwrap();
            let sample = samples::steady(json!({"status": status, "body": body}));
            let text = serde_json::to_string_pretty(&sample).unwrap() + "\n";
            (format!("{name}.json"), text)
        })
        .collect();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples/door");
    if std::env::var("UPDATE_DOOR_SAMPLES").is_ok_and(|v| v == "1") {
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in &now {
            std::fs::write(dir.join(name), text).unwrap();
        }
    }
    let kept: BTreeMap<String, String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            let text = std::fs::read_to_string(e.path()).unwrap();
            (e.file_name().into_string().unwrap(), text)
        })
        .collect();
    assert_eq!(kept, now, "run it with UPDATE_DOOR_SAMPLES=1 if meant");
}

/// The factory routes are Obeya's alone until every annex has them: with the
/// grants for them all, another annex finds no route there.
#[tokio::test]
async fn a_factory_route_is_no_route_of_another_annex() {
    let r = rig_with(true, &settings::view::annex::GRANTS).await;
    let session = r.session("memo").await;
    let route = format!("f/{FACTORY}/tickets");
    let as_person = r
        .own("memo", ("GET", &route), Some(&session), Value::Null)
        .await;
    assert_eq!(as_person.0, 404, "{}", as_person.1);
    let as_itself = r.own("memo", ("GET", &route), None, Value::Null).await;
    assert_eq!(as_itself.0, 401, "{}", as_itself.1);
}

/// The settings of the example with Obeya and `annexes` registered, all on
/// for `FACTORY` unless it has a list of its `own`.
pub(crate) fn settings_with(
    d: &TestDir,
    annexes: &[&str],
    own: Option<&[&str]>,
) -> settings::Settings {
    let repo = d.join("repo");
    testing::copy_example(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
        settings::adapter_cert_set,
    );
    let file = repo.join("industry.toml");
    let mut text = std::fs::read_to_string(&file).unwrap().replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    let on = [&["obeya"], annexes].concat();
    text.push_str(&format!(
        "\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"{FACTORY}\"]\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n\
         annexes = {on:?}\n\
         \n[annex.obeya]\nurl = \"{OBEYA}\"\nlisten = \"127.0.0.1:8493\"\n\
         \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n"
    ));
    for &a in annexes {
        let grants = match a {
            "plans" => &["factory.read", "tickets.read"][..],
            _ => &["person"],
        };
        text.push_str(&format!(
            "\n[annex.{a}]\nrepo = \"acme/{a}\"\nurl = \"http://{a}.tehas\"\ngrants = {grants:?}\n"
        ));
    }
    std::fs::write(&file, text).unwrap();
    if let Some(own) = own {
        let file = repo.join(format!("factories/{FACTORY}/factory.toml"));
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, format!("{text}\n[workshop]\nannexes = {own:?}\n")).unwrap();
    }
    std::fs::write(
        repo.join(format!("factories/{FACTORY}/millwright.env")),
        "MW_REPO=acme/acme-web\nMW_ADAPTER=tehas\nMW_MCP_URL=http://127.0.0.1:9/mcp\n",
    )
    .unwrap();
    settings::load(&repo).unwrap_or_else(|p| panic!("{:?}", p.0))
}

/// The doors opened with each of `files` a key's file: its annex, what is in
/// it and its mode.
fn booted(annexes: &[&str], files: &[(&str, &str, u32)]) -> (workshop::AnnexDoors, AnnexKeys) {
    booted_on(annexes, None, files)
}

/// [`booted`], with `FACTORY` on its `own` list of annexes.
fn booted_on(
    annexes: &[&str],
    own: Option<&[&str]>,
    files: &[(&str, &str, u32)],
) -> (workshop::AnnexDoors, AnnexKeys) {
    let d = TestDir::new("annex-doors-boot");
    let s = settings_with(&d, annexes, own);
    let secrets = d.join("secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    for (name, key, mode) in files {
        let at = secrets.join(settings::view::annex::key_env(name));
        std::fs::write(&at, key).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(*mode)).unwrap();
    }
    let mut problems = Vec::new();
    let obeya = workshop::obeya_boot(&s, &secrets, &mut problems);
    assert_eq!(problems, Vec::<String>::new());
    workshop::annex_doors(&s, &secrets, obeya.key.as_deref(), obeya.keys)
}

fn open(doors: &workshop::AnnexDoors) -> Vec<&str> {
    doors.access.keys().map(String::as_str).collect()
}

/// A door opens for the factories whose settings put the annex on, and for
/// no other: a factory's own list comes before industry's.
#[test]
fn a_door_serves_the_factories_the_settings_put_it_on_for() {
    let files = [
        ("obeya", "o-key", 0o600),
        ("memo", "m-key", 0o600),
        ("plans", "p-key", 0o600),
    ];
    for (own, memo, plans) in [
        (None, true, true),
        (Some(&["memo"][..]), true, false),
        (Some(&["obeya", "plans"][..]), false, true),
        (Some(&[][..]), false, false),
    ] {
        let (doors, _) = booted_on(&["memo", "plans"], own, &files);
        assert_eq!(open(&doors), ["memo", "plans"], "{own:?}");
        assert_eq!(doors.access["memo"].serves(FACTORY), memo, "{own:?}");
        assert_eq!(doors.access["plans"].serves(FACTORY), plans, "{own:?}");
        assert!(!doors.access["memo"].serves(OFF), "{own:?}");
    }
}

/// An annex holds the grants its own entry lists and no other: `memo` acts
/// for a person, `plans` reads tickets as itself.
#[test]
fn a_door_opens_with_the_grants_its_entry_lists() {
    let files = [
        ("obeya", "o-key", 0o600),
        ("memo", "m-key", 0o600),
        ("plans", "p-key", 0o600),
    ];
    let (doors, keys) = booted(&["memo", "plans"], &files);
    assert_eq!(open(&doors), ["memo", "plans"]);
    assert_eq!(keys.admit("memo", Asks::Person, true), Admit::AsBefore);
    assert_eq!(keys.admit("plans", Asks::Person, true), Admit::Refused);
    for grant in Grant::ALL {
        if matches!(grant, Grant::Person | Grant::FactoryRead) {
            continue;
        }
        let read = Asks::Factory {
            grant,
            as_itself: true,
        };
        assert_eq!(keys.admit("memo", read, true), Admit::Refused, "{grant:?}");
        let plans = if matches!(grant, Grant::TicketsRead) {
            Admit::AsItself
        } else {
            Admit::Refused
        };
        assert_eq!(keys.admit("plans", read, false), plans, "{grant:?}");
    }
}

/// The boot gives no address to ask an annex at beside Obeya's, so the relay
/// sends it nothing: the host's proxy has no site for one before #3224, and
/// that part changes this test with the address it gives.
#[test]
fn the_boot_gives_a_second_annex_no_address_to_be_asked_at() {
    let files = [("obeya", "o-key", 0o600), ("memo", "m-key", 0o600)];
    let (doors, _) = booted(&["memo"], &files);
    assert_eq!(open(&doors), ["memo"]);
    assert_eq!(doors.access["memo"].door(), None);
}

#[test]
fn a_key_that_does_not_read_shuts_its_own_door_alone() {
    let good = [("obeya", "o-key", 0o600), ("memo", "m-key", 0o600)];
    for (plans, why) in [
        (None, "No such file"),
        (Some(("plans", "", 0o600)), "empty"),
        (Some(("plans", "p-key", 0o644)), "mode 600"),
    ] {
        let files: Vec<_> = good.into_iter().chain(plans).collect();
        let (doors, keys) = booted(&["memo", "plans"], &files);
        assert_eq!(open(&doors), ["memo"], "{why}");
        let shut: Vec<_> = doors.shut.iter().collect();
        let [(name, line)] = shut[..] else {
            panic!("{shut:?}")
        };
        assert_eq!(name, "plans");
        assert!(line.contains(why), "{line}");
        assert!(line.contains("INDUSTRY_ANNEX_PLANS_KEY"), "{line}");
        assert!(!line.contains("p-key"), "{line}");
        assert!(keys.admits(Some("obeya"), Some("o-key")));
        assert!(keys.admits(Some("memo"), Some("m-key")));
        for sent in ["", "p-key", "m-key"] {
            assert!(!keys.admits(Some("plans"), Some(sent)), "{sent:?}");
        }
    }
}

#[test]
fn a_key_two_annexes_share_opens_neither_and_never_shuts_obeyas() {
    let files = [
        ("obeya", "o-key", 0o600),
        ("memo", "twin", 0o600),
        ("plans", "twin", 0o600),
        ("third", "o-key", 0o600),
        ("whole", "w-key", 0o600),
    ];
    let (doors, keys) = booted(&["memo", "plans", "third", "whole"], &files);
    assert_eq!(open(&doors), ["whole"]);
    let same = |env: &str, twin: &str| {
        format!("INDUSTRY_ANNEX_{env}_KEY holds the same key as annex {twin}'s")
    };
    assert_eq!(
        doors.shut,
        [
            ("memo".to_owned(), same("MEMO", "plans")),
            ("plans".to_owned(), same("PLANS", "memo")),
            ("third".to_owned(), same("THIRD", "obeya")),
        ]
        .into()
    );
    assert!(keys.admits(Some("obeya"), Some("o-key")));
    for (name, sent) in [("memo", "twin"), ("plans", "twin"), ("third", "o-key")] {
        assert!(!keys.admits(Some(name), Some(sent)), "{name}");
    }
    // The guard knows the keys of the shut doors too.
    let read: Vec<_> = doors.read.iter().map(redact::Secret::expose).collect();
    assert_eq!(read, ["twin", "twin", "o-key", "w-key"]);
    // No key is in what a debug line would print.
    let shown = format!("{doors:?}");
    for key in ["twin", "o-key", "w-key"] {
        assert!(!shown.contains(key), "{shown}");
    }
}

/// The asking origin is compared whole, as it is written, with each annex's:
/// one that goes on after it, stops short of it, or differs in scheme or case
/// is refused, and no code is posted there.
#[tokio::test]
async fn an_origin_that_begins_as_an_annexes_is_refused() {
    let r = rig().await;
    for (name, origin, _) in ANNEXES {
        for other in [
            format!("{origin}.evil.example"),
            format!("{origin}:8443"),
            format!("{origin}/"),
            format!("{origin}/x"),
            format!("{origin}@evil.example"),
            origin.replacen("http:", "https:", 1),
            origin.to_uppercase(),
            origin[..origin.len() - 1].to_owned(),
        ] {
            let path = frame_path(&other, &challenge(VERIFIER));
            let cookie = [("cookie", r.cookie.as_str())];
            let (status, body) = r.send("GET", &path, &cookie, &Value::Null).await;
            assert_eq!(status, 400, "{name}: {other}: {body}");
        }
    }
}
