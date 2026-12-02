//! Route snapshots of the workshop server (tehas-industry#2089): what every
//! route answers today, kept so the move to another HTTP framework cannot
//! change a route in silence. One case per dispatch arm, plus the shared
//! facets: HEAD, the trailing slash, the other methods, the percent-decoded
//! path and a host that names no site. A case pins the status, the headers
//! that carry meaning, and the body.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::HeaderMap;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use queue::{Epic, Item, State, View};
use serde_json::{Value, json};
use testing::TestDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::web::{App, ConciergeItem, Sender, person_key};
use workshop_auth::{Auth, Person, Sites, WizardAccess, challenge, form};
use workshop_sessions::pacer::Input;
use workshop_sessions::relay::Relay;
use workshop_sessions::session::Sink;
use workshop_sync::board::Known;
use workshop_sync::obeya::ObeyaAccess;
use workshop_sync::store::Store;

const CHAT: &str = "chat.example.org";
const INDUSTRY: &str = "industry.example.org";
const FACTORY: &str = "acme-web";
const FACTORY_SITE: &str = "acme-web.example.org";
const HOST_SITE: &str = "acme-web-host.example.org";
const REPO: &str = "acme/acme-web";
const WIZARD: &str = "http://wizard.tehas";
const WIZARD_KEY: &str = "wizard-key-not-real";
const OBEYA: &str = "http://obeya.tehas";
const OBEYA_KEY: &str = "obeya-key-not-real";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const KEY: &str = "key-of-work-session";

struct Quiet;

impl Sink for Quiet {
    fn input(&self, _i: Input) {}
}

fn item(issue: u64, state: State) -> Item {
    Item {
        issue,
        title: format!("Issue {issue}"),
        state,
    }
}

/// Epic #1 with parts #2 and #3; loose #9 and #10.
fn view() -> View {
    let mut epics = BTreeMap::new();
    epics.insert(
        1,
        Epic {
            epic: 1,
            title: "Maps".into(),
            parts: vec![item(2, State::CanStart), item(3, State::NeedsApproval)],
        },
    );
    let mut loose = BTreeMap::new();
    loose.insert(9, item(9, State::CanStart));
    loose.insert(10, item(10, State::CanStart));
    View {
        epics,
        loose,
        ..View::default()
    }
}

fn fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn managed() -> workshop_sync::milestones::Setup {
    workshop_sync::milestones::Setup {
        factory: FACTORY.to_owned(),
        repo: REPO.to_owned(),
        release: Some(settings::Release {
            files: vec!["Cargo.toml".to_owned()],
            pattern: "version = \"{version}\"".to_owned(),
            roll: settings::Roll::Off,
        }),
        mode: settings::Milestones::Industry,
        control: None,
    }
}

fn milestone_view() -> workshop_sync::milestones::View {
    let m = |number, title: &str| workshop_sync::milestones::Milestone {
        number,
        title: title.to_owned(),
        open: true,
        open_issues: 0,
        closed_issues: 1,
        due: None,
    };
    workshop_sync::milestones::view(
        &managed(),
        &[m(1, "0.9 Ripeä Ilves"), m(2, "0.10 Rohkea Karhu")],
        &["v0.9.1".to_owned()],
        &[],
        Vec::new(),
        None,
    )
}

struct Rig {
    _dir: TestDir,
    addr: SocketAddr,
    #[allow(dead_code)]
    app: Arc<App>,
    /// The landing site's cookie of janit.
    cookie: String,
    wizard_session: String,
    obeya_session: String,
}

impl Rig {
    async fn build() -> Rig {
        let dir = TestDir::new("route-snapshots");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(64);
        let sink: Arc<dyn Sink> = Arc::new(Quiet);
        let app = App::new(store.clone(), notify, vec![(FACTORY.to_owned(), sink)]);
        app.synced(FACTORY, view(), vec![2]).await.unwrap();
        app.senders_with(vec![Sender {
            name: "work-session".into(),
            key: KEY.into(),
            factories: BTreeSet::from([FACTORY.to_owned()]),
        }]);
        let auth = Arc::new(
            Auth::new(Sites {
                origin: format!("http://{INDUSTRY}"),
            })
            .with_factories([FACTORY.to_owned()])
            .with_host_sites(true),
        );
        app.sign_in_with(Arc::clone(&auth));
        app.wizard_with(
            WizardAccess::new(WIZARD.into(), WIZARD_KEY.into())
                .with_factories([FACTORY.to_owned()]),
        );
        app.obeya_with(
            ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into()).with_factories([FACTORY.to_owned()]),
        );
        app.concierge_with(ConciergeItem {
            label: "Concierge".into(),
            url: "http://concierge.tehas".into(),
            factories: BTreeSet::from([FACTORY.to_owned()]),
        });
        app.set_known(Known {
            factories: BTreeSet::from([FACTORY.to_owned(), "acme-api".to_owned()]),
            repos: BTreeMap::from([(FACTORY.to_owned(), REPO.to_owned())]),
            endpoints: Vec::new(),
        });
        app.keep_milestones(vec![managed()], Default::default());
        app.milestones_read(FACTORY, Ok(milestone_view()));
        let status: wire::status::View = serde_json::from_value(fixture("status.json")).unwrap();
        app.set_status(status);
        app.set_usage(
            serde_json::from_value(fixture("usage.json")).unwrap(),
            1_762_000_000,
        )
        .unwrap();
        let world = tehas_ports::fake::World::new()
            .private()
            .person(person_key("janit").as_str(), "janit");
        world.clone().ticket(1, |t| t.title("Add the snapshot"));
        app.keep_tickets(
            vec![workshop_sync::ticket_chat::Setup {
                factory: FACTORY.into(),
                repo: REPO.into(),
                tickets: settings::Tickets::Labels,
                markers: Default::default(),
                machine: Default::default(),
            }],
            BTreeMap::from([(
                FACTORY.to_owned(),
                Arc::new(tehas_ports::fake::FakeSite::new(&world)) as Arc<dyn tehas_ports::Site>,
            )]),
            None,
        );
        let id = auth
            .session_for(Person::new("janit".into(), "gho_secret".into()), net::now())
            .unwrap();
        let cookie = format!("industry_session={id}");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(app.clone().serve(listener));
        let wizard_session = frame_session(
            addr,
            &cookie,
            WIZARD,
            "/wizard/take",
            "x-industry-wizard",
            WIZARD_KEY,
        )
        .await
        .expect("the wizard's frame session");
        let obeya_session = frame_session(
            addr,
            &cookie,
            OBEYA,
            "/obeya/take",
            "x-industry-obeya",
            OBEYA_KEY,
        )
        .await
        .expect("Obeya's frame session");
        Rig {
            _dir: dir,
            addr,
            app,
            cookie,
            wizard_session,
            obeya_session,
        }
    }

    /// One request with the table's headers. `%COOKIE`, `%WIZARD` and
    /// `%OBEYA` stand for the rig's own sign-in and frame sessions.
    async fn send(&self, c: &Case) -> Response<Incoming> {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method(c.method)
            .uri(&c.path)
            .header("host", c.host);
        for (k, v) in c.with {
            let v = match *v {
                "%COOKIE" => self.cookie.clone(),
                "%WIZARD" => self.wizard_session.clone(),
                "%OBEYA" => self.obeya_session.clone(),
                other => other.to_owned(),
            };
            req = req.header(*k, v);
        }
        let body = c.body.clone().map(|b| b.to_string()).unwrap_or_default();
        if !body.is_empty() && !c.with.iter().any(|(k, _)| *k == "content-type") {
            req = req.header("content-type", "application/json");
        }
        tx.send_request(req.body(Full::new(Bytes::from(body))).unwrap())
            .await
            .unwrap()
    }
}

/// `origin`'s frame session: the code from `/auth/frame`, then its take.
/// `header` names the program: `x-industry-wizard` or `x-industry-obeya`.
async fn frame_session(
    addr: SocketAddr,
    cookie: &str,
    origin: &str,
    take: &str,
    header: &str,
    key: &str,
) -> Option<String> {
    let path = format!(
        "/auth/frame?origin={}&challenge={}",
        form(origin),
        challenge(VERIFIER)
    );
    let (status, _, page) = raw(addr, "GET", INDUSTRY, &path, &[("cookie", cookie)], None).await;
    if status != 200 {
        return None;
    }
    let page = String::from_utf8_lossy(&page).into_owned();
    let at = page.find("{code:\"")? + "{code:\"".len();
    let code = page[at..at + 64].to_owned();
    let (status, _, body) = raw(
        addr,
        "POST",
        INDUSTRY,
        take,
        &[(header, key)],
        Some(json!({"code": code, "verifier": VERIFIER})),
    )
    .await;
    if status != 200 {
        return None;
    }
    let v: Value = serde_json::from_slice(&body).ok()?;
    v["session"].as_str().map(str::to_owned)
}

/// One request apart from the table: the status, the headers and the body.
async fn raw(
    addr: SocketAddr,
    method: &str,
    host: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (u16, HeaderMap, Bytes) {
    let stream = TcpStream::connect(addr).await.unwrap();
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
    if !body.is_empty() && !headers.iter().any(|(k, _)| *k == "content-type") {
        req = req.header("content-type", "application/json");
    }
    let resp = tx
        .send_request(req.body(Full::new(Bytes::from(body))).unwrap())
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    (status, headers, body)
}

/// A request as the table writes it.
#[derive(Clone)]
struct Case {
    /// The arm this covers, read with the case.
    name: String,
    method: &'static str,
    host: &'static str,
    path: String,
    with: &'static [(&'static str, &'static str)],
    body: Option<Value>,
}

fn case(
    name: impl Into<String>,
    method: &'static str,
    host: &'static str,
    path: &str,
    with: &'static [(&'static str, &'static str)],
    body: Option<Value>,
) -> Case {
    Case {
        name: name.into(),
        method,
        host,
        path: path.to_owned(),
        with,
        body,
    }
}

/// The answer as the snapshot keeps it: the status, the headers that carry
/// meaning, and the body. For JSON the value with the clock keys replaced;
/// for HTML the title and the length; for a stream the first frame; for
/// anything else the text as it is.
#[derive(Debug, PartialEq)]
struct Got {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

async fn read_answer(mut resp: Response<Incoming>) -> Got {
    let status = resp.status().as_u16();
    let mut headers = Vec::new();
    for name in [
        "content-type",
        "cache-control",
        "location",
        "x-content-type-options",
        "content-security-policy",
        "vary",
        "content-encoding",
    ] {
        if let Some(v) = resp.headers().get(name).and_then(|v| v.to_str().ok()) {
            let v = if name == "location" {
                defuse_state(v)
            } else if name == "content-security-policy" {
                defuse_csp(v)
            } else {
                v.to_owned()
            };
            headers.push((name.to_owned(), v));
        }
    }
    if resp.headers().contains_key("set-cookie") {
        headers.push((
            "set-cookie".to_owned(),
            format!("x{}", resp.headers().get_all("set-cookie").iter().count()),
        ));
    }
    if resp.headers().contains_key("etag") {
        headers.push(("etag".to_owned(), "<set>".to_owned()));
    }
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let body = if ct.starts_with("text/event-stream") {
        match tokio::time::timeout(Duration::from_secs(2), resp.frame()).await {
            Ok(Some(Ok(frame))) => {
                let data = frame
                    .into_data()
                    .map(|d| String::from_utf8_lossy(&d).into_owned())
                    .unwrap_or_default();
                format!("<stream {data:?}>")
            }
            Ok(_) => "<stream end>".to_owned(),
            Err(_) => "<stream none>".to_owned(),
        }
    } else {
        let bytes = tokio::time::timeout(Duration::from_secs(5), resp.into_body().collect())
            .await
            .map(|c| c.unwrap().to_bytes())
            .unwrap_or_else(|_| Bytes::from("<timed out>"));
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if ct.starts_with("application/json") {
            match serde_json::from_str::<Value>(&text) {
                Ok(mut v) => {
                    redact(&mut v);
                    v.to_string()
                }
                Err(_) => format!("<not json: {text}>"),
            }
        } else if ct.starts_with("text/html") {
            let title = text
                .split_once("<title>")
                .and_then(|(_, r)| r.split_once("</title>"))
                .map(|(t, _)| t.to_owned())
                .unwrap_or_else(|| "<no title>".to_owned());
            format!("<html title={title} len={}>", text.len())
        } else {
            text
        }
    };
    Got {
        status,
        headers,
        body,
    }
}

/// Keys whose value is the clock, kept out of the snapshot.
fn redact(v: &mut Value) {
    const KEYS: &[&str] = &[
        "at",
        "live_at",
        "age_seconds",
        "waiting",
        "pressed_at",
        "read_at",
        "ts",
        "since",
        "generatedAt",
        "age",
        "time",
    ];
    match v {
        Value::Object(m) => {
            for k in KEYS {
                if m.contains_key(*k) {
                    m.insert((*k).to_owned(), Value::String("<time>".into()));
                }
            }
            for child in m.values_mut() {
                redact(child);
            }
        }
        Value::Array(a) => {
            for child in a.iter_mut() {
                redact(child);
            }
        }
        Value::String(s) => {
            let defused = defuse_ago(s);
            if defused != *s {
                *s = defused;
            }
        }
        _ => {}
    }
}

/// An inline script's sha256 covers its random code, so it goes to a
/// marker; the rest of the policy is pinned as it is.
fn defuse_csp(v: &str) -> String {
    let mut out = String::new();
    let mut rest = v;
    while let Some(at) = rest.find("'sha256-") {
        out.push_str(&rest[..at]);
        match rest[at + "'sha256-".len()..].find('\'') {
            Some(end) => {
                out.push_str("'sha256-<set>'");
                rest = &rest[at + "'sha256-".len() + end..];
            }
            None => {
                out.push_str(&rest[at..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// A hand-off's state token is random, so the location keeps it as a marker.
fn defuse_state(v: &str) -> String {
    match v.find("state=") {
        Some(at) => {
            let token = &v[at + "state=".len()..];
            if !token.is_empty() && token.bytes().all(|b| b.is_ascii_hexdigit()) {
                format!("{}state=<state>", &v[..at])
            } else {
                v.to_owned()
            }
        }
        None => v.to_owned(),
    }
}

/// `395 days ago` and its kind speak the wall clock: the age goes to a
/// marker, the phrase itself stays.
fn defuse_ago(s: &str) -> String {
    let mut out = s.to_owned();
    for unit in ["days", "min", "h", "s"] {
        let tail = format!(" {unit} ago");
        let mut from = 0;
        while let Some(rel) = out[from..].find(&tail) {
            let at = from + rel;
            let mut start = at;
            while start > 0 && out.as_bytes()[start - 1].is_ascii_digit() {
                start -= 1;
            }
            if start < at && (start == 0 || out.as_bytes()[start - 1] == b' ') {
                out.replace_range(start..at, "<time>");
                from = start + "<time>".len() + tail.len();
            } else {
                from = at + tail.len();
            }
        }
    }
    out
}

async fn answer(r: &Rig, c: &Case) -> Got {
    match tokio::time::timeout(Duration::from_secs(10), r.send(c)).await {
        Ok(resp) => read_answer(resp).await,
        Err(_) => Got {
            status: 0,
            headers: vec![],
            body: "<timed out>".to_owned(),
        },
    }
}

/// One recorded case: the request it covers, by name, and its answer.
#[derive(serde::Deserialize, Debug)]
struct Record {
    name: String,
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

/// The recorded answers, as the dump wrote them.
fn recorded() -> Vec<Record> {
    serde_json::from_value(fixture("route-snapshots.json")).expect("the route snapshot fixture")
}

/// The route table as it answers today, pinned case by case. A route that
/// changes its status, its meaning-carrying headers or its body fails here,
/// so the move to another HTTP framework cannot change one in silence.
/// Regenerate the fixture with the dump below after a deliberate change.
#[tokio::test]
async fn every_route_answers_as_recorded() {
    let records = recorded();
    let r = Rig::build().await;
    let mut names = Vec::new();
    for c in cases() {
        let got = answer(&r, &c).await;
        let rec = records
            .iter()
            .find(|x| x.name == c.name)
            .unwrap_or_else(|| panic!("no recorded answer for the case {}", c.name));
        let want = Got {
            status: rec.status,
            headers: rec.headers.clone(),
            body: rec.body.clone(),
        };
        assert_eq!(got, want, "the case {}", c.name);
        names.push(c.name.to_owned());
    }
    for rec in &records {
        assert!(
            names.contains(&rec.name),
            "the recorded case {} is not in the table",
            rec.name
        );
    }
}

/// Prints one JSON line per case, the shape of the fixture. Run with
/// `SNAP_DUMP=1 cargo test -p workshop route_snapshots -- --ignored --nocapture`
/// and keep the `{`-lines as `tests/fixtures/route-snapshots.json`, a JSON
/// array of them.
#[tokio::test]
#[ignore]
async fn dump_the_route_table() {
    if std::env::var("SNAP_DUMP").is_err() {
        return;
    }
    let r = Rig::build().await;
    for c in cases() {
        let got = answer(&r, &c).await;
        println!(
            "{}",
            json!({
                "name": c.name,
                "status": got.status,
                "headers": got.headers,
                "body": got.body,
            })
        );
    }
}

/// One case per dispatch arm, plus the shared facets.
fn cases() -> Vec<Case> {
    const COOKIE: &[(&str, &str)] = &[("cookie", "%COOKIE")];
    const WZ: &[(&str, &str)] = &[("x-industry-wizard", WIZARD_KEY)];
    const WZS: &[(&str, &str)] = &[
        ("x-industry-wizard", WIZARD_KEY),
        ("x-industry-session", "%WIZARD"),
    ];
    const OB: &[(&str, &str)] = &[("x-industry-obeya", OBEYA_KEY)];
    const OBS: &[(&str, &str)] = &[
        ("x-industry-obeya", OBEYA_KEY),
        ("x-industry-session", "%OBEYA"),
    ];
    let empty = || Some(json!({}));
    let mut v = vec![
        // The chat site.
        case("chat /", "GET", CHAT, "/", COOKIE, None),
        case(
            "chat api factories",
            "GET",
            CHAT,
            "/api/factories",
            COOKIE,
            None,
        ),
        case(
            "chat ticket page",
            "GET",
            CHAT,
            "/acme-web/ticket/1",
            COOKIE,
            None,
        ),
        case(
            "chat ticket page framed",
            "GET",
            CHAT,
            "/acme-web/ticket/1?frame=1",
            COOKIE,
            None,
        ),
        case(
            "chat api ticket",
            "GET",
            CHAT,
            "/api/acme-web/ticket/1",
            COOKIE,
            None,
        ),
        case(
            "chat api ticket events",
            "GET",
            CHAT,
            "/api/acme-web/ticket/1/events",
            COOKIE,
            None,
        ),
        case(
            "chat ticket say",
            "POST",
            CHAT,
            "/api/acme-web/ticket/1/say",
            COOKIE,
            empty(),
        ),
        case(
            "chat ticket act",
            "POST",
            CHAT,
            "/api/acme-web/ticket/1/act",
            COOKIE,
            empty(),
        ),
        case(
            "chat ticket withdraw",
            "POST",
            CHAT,
            "/api/acme-web/ticket/1/withdraw",
            COOKIE,
            empty(),
        ),
        case(
            "chat ticket change",
            "POST",
            CHAT,
            "/api/acme-web/ticket/1/change",
            COOKIE,
            empty(),
        ),
        case(
            "chat post messages",
            "POST",
            CHAT,
            "/api/acme-web/messages",
            &[("authorization", "Bearer key-of-work-session")],
            Some(json!({"text": "hello from the snapshot"})),
        ),
        case(
            "chat post messages no key",
            "POST",
            CHAT,
            "/api/acme-web/messages",
            &[],
            Some(json!({"text": "hello"})),
        ),
        case(
            "chat post messages other factory",
            "POST",
            CHAT,
            "/api/acme-api/messages",
            &[("authorization", "Bearer key-of-work-session")],
            Some(json!({"text": "hello"})),
        ),
        case(
            "chat message answer",
            "GET",
            CHAT,
            "/api/acme-web/messages/gone",
            &[],
            None,
        ),
        case(
            "chat lines",
            "GET",
            CHAT,
            "/api/acme-web/lines",
            COOKIE,
            None,
        ),
        case(
            "chat events",
            "GET",
            CHAT,
            "/api/acme-web/events",
            COOKIE,
            None,
        ),
        case(
            "chat queue",
            "GET",
            CHAT,
            "/api/acme-web/queue",
            COOKIE,
            None,
        ),
        case(
            "chat waits",
            "GET",
            CHAT,
            "/api/acme-web/waits",
            COOKIE,
            None,
        ),
        case(
            "chat say",
            "POST",
            CHAT,
            "/api/acme-web/say",
            COOKIE,
            empty(),
        ),
        case(
            "chat press waits",
            "POST",
            CHAT,
            "/api/acme-web/waits",
            COOKIE,
            empty(),
        ),
        case(
            "chat move queue",
            "POST",
            CHAT,
            "/api/acme-web/queue",
            COOKIE,
            empty(),
        ),
        case(
            "chat control",
            "POST",
            CHAT,
            "/api/acme-web/control",
            COOKIE,
            empty(),
        ),
        case("chat not found", "GET", CHAT, "/nonsense", &[], None),
        // Both sites answer the health check.
        case("health on chat", "GET", CHAT, "/health", &[], None),
        case("health on industry", "GET", INDUSTRY, "/health", &[], None),
        // The landing site.
        case("asset kit.js", "GET", INDUSTRY, "/kit.js", &[], None),
        case("landing", "GET", INDUSTRY, "/", COOKIE, None),
        case("usage.json", "GET", INDUSTRY, "/usage.json", COOKIE, None),
        case("live stream", "GET", INDUSTRY, "/live", COOKIE, None),
        case(
            "factory page",
            "GET",
            INDUSTRY,
            "/factory/acme-web",
            &[],
            None,
        ),
        case(
            "factory milestones page",
            "GET",
            INDUSTRY,
            "/factory/acme-web/milestones",
            &[],
            None,
        ),
        case(
            "factory milestones.json",
            "GET",
            INDUSTRY,
            "/factory/acme-web/milestones.json",
            &[],
            None,
        ),
        case(
            "factory releases page",
            "GET",
            INDUSTRY,
            "/factory/acme-web/releases",
            &[],
            None,
        ),
        case(
            "factory releases.json",
            "GET",
            INDUSTRY,
            "/factory/acme-web/releases.json",
            &[],
            None,
        ),
        case(
            "factory usage.json",
            "GET",
            INDUSTRY,
            "/factory/acme-web/usage.json",
            &[],
            None,
        ),
        case(
            "factory live",
            "GET",
            INDUSTRY,
            "/factory/acme-web/live",
            &[],
            None,
        ),
        case(
            "factory live unknown",
            "GET",
            INDUSTRY,
            "/factory/acme-api/live",
            &[],
            None,
        ),
        case(
            "press milestone",
            "POST",
            INDUSTRY,
            "/factory/acme-web/milestones",
            COOKIE,
            Some(json!({"kind": "patch"})),
        ),
        case(
            "factory unknown",
            "GET",
            INDUSTRY,
            "/factory/other",
            &[],
            None,
        ),
        case("landing not found", "GET", INDUSTRY, "/nonsense", &[], None),
        case(
            "auth frame",
            "GET",
            INDUSTRY,
            &format!(
                "/auth/frame?origin={}&challenge={}",
                form(WIZARD),
                challenge(VERIFIER)
            ),
            COOKIE,
            None,
        ),
        // The wizard's service: the key first, then the session.
        case(
            "wizard no key",
            "GET",
            INDUSTRY,
            "/wizard/serves",
            &[],
            None,
        ),
        case("wizard serves", "GET", INDUSTRY, "/wizard/serves", WZ, None),
        case(
            "wizard skills",
            "GET",
            INDUSTRY,
            "/wizard/skills?factory=acme-web&chat=wizard",
            WZ,
            None,
        ),
        case(
            "wizard skills bad chat",
            "GET",
            INDUSTRY,
            "/wizard/skills?factory=acme-web&chat=nonsense",
            WZ,
            None,
        ),
        case(
            "wizard skills not served",
            "GET",
            INDUSTRY,
            "/wizard/skills?factory=acme-api&chat=wizard",
            WZ,
            None,
        ),
        case(
            "wizard take bad body",
            "POST",
            INDUSTRY,
            "/wizard/take",
            WZ,
            Some(json!({"code": "short", "verifier": VERIFIER})),
        ),
        case(
            "wizard token",
            "POST",
            INDUSTRY,
            "/wizard/token",
            WZS,
            Some(json!({"factory": "acme-web"})),
        ),
        case(
            "wizard who",
            "GET",
            INDUSTRY,
            "/wizard/who?factory=acme-web",
            WZS,
            None,
        ),
        case(
            "wizard no session",
            "GET",
            INDUSTRY,
            "/wizard/who",
            WZ,
            None,
        ),
        case(
            "wizard file",
            "POST",
            INDUSTRY,
            "/wizard/file",
            WZS,
            Some(json!({"factory": "acme-web", "title": "Snap", "text": "A case"})),
        ),
        case(
            "wizard withdraw",
            "POST",
            INDUSTRY,
            "/wizard/withdraw",
            WZS,
            Some(json!({"factory": "acme-web", "issue": 1})),
        ),
        case(
            "wizard change",
            "POST",
            INDUSTRY,
            "/wizard/change",
            WZS,
            Some(json!({"factory": "acme-web", "issue": 1})),
        ),
        case(
            "wizard unknown",
            "GET",
            INDUSTRY,
            "/wizard/nonsense",
            WZS,
            None,
        ),
        // Obeya's service: the key first, then the session.
        case("obeya no key", "GET", INDUSTRY, "/obeya/serves", &[], None),
        case("obeya serves", "GET", INDUSTRY, "/obeya/serves", OB, None),
        case(
            "obeya take bad body",
            "POST",
            INDUSTRY,
            "/obeya/take",
            OB,
            Some(json!({"code": "short", "verifier": VERIFIER})),
        ),
        case(
            "obeya who",
            "GET",
            INDUSTRY,
            "/obeya/who?factory=acme-web",
            OBS,
            None,
        ),
        case("obeya no session", "GET", INDUSTRY, "/obeya/who", OB, None),
        case(
            "obeya signout",
            "POST",
            INDUSTRY,
            "/obeya/signout",
            OBS,
            None,
        ),
    ];
    for (m, rest, body) in [
        ("GET", "tickets", None),
        ("GET", "queue", None),
        ("POST", "queue", Some("{}")),
        ("GET", "releases", None),
        ("GET", "skills", None),
        ("POST", "releases/prepare", Some("{}")),
        ("POST", "releases/release", Some("{}")),
        ("POST", "releases/plan", None),
        ("POST", "releases/apply", Some("{}")),
        ("POST", "releases/move", Some("{}")),
        ("GET", "ticket/1", None),
        ("GET", "ticket/1/entry/e1", None),
        ("GET", "ticket/1/debug", None),
        ("GET", "report", None),
        ("POST", "report", Some("{}")),
        ("GET", "ticket/1/session", None),
        ("POST", "ticket/1/act", Some("{}")),
        ("POST", "ticket/1/comment", Some("{}")),
        ("POST", "ticket/1/withdraw", Some("{}")),
        ("POST", "ticket/1/change", Some("{}")),
        ("POST", "ticket/1/text", Some("{}")),
        ("GET", "activity", None),
        ("POST", "file", Some("{}")),
        ("GET", "events", None),
    ] {
        v.push(case(
            format!("obeya f {m} {rest}"),
            m,
            INDUSTRY,
            &format!("/obeya/f/{FACTORY}/{rest}"),
            OBS,
            body.map(|b| serde_json::from_str(b).unwrap()),
        ));
    }
    v.extend([
        case(
            "obeya f unknown",
            "GET",
            INDUSTRY,
            "/obeya/f/acme-web/nonsense",
            OBS,
            None,
        ),
        case(
            "obeya f not served",
            "GET",
            INDUSTRY,
            "/obeya/f/acme-api/tickets",
            OBS,
            None,
        ),
        // A factory's own site: only /host/ is the workshop's, and none of
        // it reads a session.
        case(
            "factory site bridge.json",
            "GET",
            FACTORY_SITE,
            "/host/bridge.json",
            &[],
            None,
        ),
        case(
            "factory site obeya ticket",
            "GET",
            FACTORY_SITE,
            "/host/obeya/ticket/42",
            &[],
            None,
        ),
        case(
            "factory site ticket",
            "GET",
            FACTORY_SITE,
            "/host/ticket/42",
            &[],
            None,
        ),
        case("factory site root", "GET", FACTORY_SITE, "/", &[], None),
        case(
            "factory site other",
            "GET",
            FACTORY_SITE,
            "/host/other",
            &[],
            None,
        ),
        case(
            "factory site ticket letters",
            "GET",
            FACTORY_SITE,
            "/host/ticket/abc",
            &[],
            None,
        ),
        // A factory's host site.
        case("host ticket", "GET", HOST_SITE, "/ticket/42", &[], None),
        case(
            "host api ticket",
            "GET",
            HOST_SITE,
            "/api/ticket/42",
            &[],
            None,
        ),
        case(
            "host api ticket events",
            "GET",
            HOST_SITE,
            "/api/ticket/42/events",
            &[],
            None,
        ),
        case(
            "host auth take bad",
            "GET",
            HOST_SITE,
            "/auth/take?code=bad",
            &[],
            None,
        ),
        case(
            "host signout foreign origin",
            "POST",
            HOST_SITE,
            "/auth/signout",
            &[("origin", "http://elsewhere.example")],
            None,
        ),
        case("host not found", "GET", HOST_SITE, "/nonsense", &[], None),
        // The shared facets: HEAD falls to no arm, a trailing slash is a
        // route of its own, the percent-decoded path is refused whole, and a
        // host that names no site gets the plain 404.
        case("HEAD on chat", "HEAD", CHAT, "/", &[], None),
        case("HEAD on health", "HEAD", INDUSTRY, "/health", &[], None),
        case("PUT on health", "PUT", INDUSTRY, "/health", &[], None),
        case(
            "usage trailing slash",
            "GET",
            INDUSTRY,
            "/usage.json/",
            &[],
            None,
        ),
        case(
            "trailing slash on api",
            "GET",
            CHAT,
            "/api/factories/",
            COOKIE,
            None,
        ),
        case("dot dot", "GET", INDUSTRY, "/a/../b", &[], None),
        case("dot", "GET", INDUSTRY, "/a/./b", &[], None),
        case("percent slash", "GET", INDUSTRY, "/a%2fb", &[], None),
        case("percent dot", "GET", INDUSTRY, "/a%2eb", &[], None),
        case("percent percent", "GET", INDUSTRY, "/a%25b", &[], None),
        case(
            "unknown host",
            "GET",
            "elsewhere.example.org",
            "/",
            &[],
            None,
        ),
    ]);
    v
}

/// The workshop binary's second HTTP surface: `industry-workshop relay`,
/// the key-holder in front of the model gateway (main.rs). Its two arms
/// are a pass-through, so the snapshot pins what the gateway is shown and
/// what the caller is given back.
const GATEWAY_KEY: &str = "gateway-key-not-real";

async fn relay_in_front_of(gateway: &str) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    tokio::spawn(Relay::new(gateway, GATEWAY_KEY).unwrap().serve(listener));
    at
}

/// Reads one request: its head and a body of `content-length` bytes.
async fn read_one(s: &mut TcpStream) -> String {
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let text = String::from_utf8_lossy(&got).to_string();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let want = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse::<usize>().unwrap())
                })
                .unwrap_or(0);
            if body.len() >= want {
                return text;
            }
        }
        let n = s.read(&mut buf).await.unwrap();
        if n == 0 {
            return text;
        }
        got.extend_from_slice(&buf[..n]);
    }
}

/// One round trip through a relay: `request` from the caller, `answer`
/// from a one-shot gateway. Returns the head lines the gateway saw, the
/// body it saw, and the bytes the caller got back.
async fn relay_roundtrip(request: &str, answer: &str) -> (Vec<String>, String, String) {
    let gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gw_at = gateway.local_addr().unwrap();
    let relay = relay_in_front_of(&format!("http://{gw_at}")).await;
    // The gateway holds its connection open until the caller has read the
    // answer, as a real one would.
    let answer = answer.to_owned();
    let (hold_tx, hold_rx) = tokio::sync::oneshot::channel::<()>();
    let seen = tokio::spawn(async move {
        let (mut s, _) = gateway.accept().await.unwrap();
        let seen = read_one(&mut s).await;
        s.write_all(answer.as_bytes()).await.unwrap();
        let _ = hold_rx.await;
        seen
    });
    let mut caller = TcpStream::connect(relay).await.unwrap();
    caller.write_all(request.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), caller.read_to_end(&mut got))
        .await
        .expect("the relay answers")
        .unwrap();
    let _ = hold_tx.send(());
    let seen = tokio::time::timeout(Duration::from_secs(5), seen)
        .await
        .expect("the gateway sees the request")
        .unwrap();
    let (head, body) = seen.split_once("\r\n\r\n").unwrap_or((seen.as_str(), ""));
    let head = head
        .lines()
        .map(|l| {
            if l.to_ascii_lowercase().starts_with("host:") {
                // The relay sets the gateway's own host; its ephemeral
                // port is not part of the pin.
                "host: 127.0.0.1:<port>".to_owned()
            } else {
                l.to_owned()
            }
        })
        .collect();
    (
        head,
        body.to_owned(),
        String::from_utf8_lossy(&got).into_owned(),
    )
}

/// An answer as the caller keeps it: the status line, the header lines
/// without the framing the relay's own server adds (`date`, `connection`),
/// and the body.
fn pinned(got: &str) -> (String, Vec<String>, String) {
    let (head, body) = got.split_once("\r\n\r\n").expect("a head and a body");
    let mut lines = head.lines();
    let status = lines.next().expect("a status line").to_owned();
    let headers = lines
        .filter(|l| {
            let l = l.to_ascii_lowercase();
            !l.starts_with("date:") && !l.starts_with("connection:")
        })
        .map(str::to_owned)
        .collect();
    (status, headers, body.to_owned())
}

/// GET and POST pass through: the caller's key is replaced by the
/// gateway's, hop headers are taken out on the way in, and the answer
/// comes back as the gateway gave it.
#[tokio::test]
async fn relay_passes_get_and_post_to_the_gateway() {
    let (seen, body, got) = relay_roundtrip(
        "GET /v1/models?q=1 HTTP/1.1\r\nhost: relay\r\nauthorization: Bearer pi-holds-none\r\nconnection: close\r\n\r\n",
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 28\r\n\r\n{\"models\":[\"small\",\"large\"]}",
    )
    .await;
    assert_eq!(
        seen,
        vec![
            "GET /v1/models?q=1 HTTP/1.1".to_owned(),
            "host: 127.0.0.1:<port>".to_owned(),
            format!("authorization: Bearer {GATEWAY_KEY}"),
        ],
        "what the gateway saw of the GET"
    );
    assert_eq!(body, "", "the GET has no body");
    assert_eq!(
        pinned(&got),
        (
            "HTTP/1.1 200 OK".to_owned(),
            vec![
                "content-type: application/json".to_owned(),
                "content-length: 28".to_owned(),
            ],
            "{\"models\":[\"small\",\"large\"]}".to_owned(),
        ),
        "what the caller got of the GET"
    );

    let (seen, body, got) = relay_roundtrip(
        "POST /main/v1/chat/completions HTTP/1.1\r\nhost: relay\r\ncontent-type: application/json\r\ncontent-length: 9\r\nconnection: close\r\n\r\n{\"ask\":1}",
        "HTTP/1.1 201 Created\r\ncontent-type: application/json\r\ncontent-length: 11\r\n\r\n{\"ok\":true}",
    )
    .await;
    assert_eq!(
        seen,
        vec![
            "POST /main/v1/chat/completions HTTP/1.1".to_owned(),
            "host: 127.0.0.1:<port>".to_owned(),
            "content-type: application/json".to_owned(),
            "content-length: 9".to_owned(),
            format!("authorization: Bearer {GATEWAY_KEY}"),
        ],
        "what the gateway saw of the POST"
    );
    assert_eq!(body, "{\"ask\":1}", "the POST body goes through");
    assert_eq!(
        pinned(&got),
        (
            "HTTP/1.1 201 Created".to_owned(),
            vec![
                "content-type: application/json".to_owned(),
                "content-length: 11".to_owned(),
            ],
            "{\"ok\":true}".to_owned(),
        ),
        "what the caller got of the POST"
    );
}

/// A gateway that is not there: the relay says so, in plain.
#[tokio::test]
async fn relay_refuses_when_the_gateway_is_gone() {
    let closed = {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        l.local_addr().unwrap()
    };
    let relay = relay_in_front_of(&format!("http://{closed}")).await;
    let mut caller = TcpStream::connect(relay).await.unwrap();
    caller
        .write_all(b"GET /v1/models HTTP/1.1\r\nhost: relay\r\nconnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut got = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), caller.read_to_end(&mut got))
        .await
        .expect("the relay answers")
        .unwrap();
    let got = String::from_utf8_lossy(&got).into_owned();
    let (head, body) = got.split_once("\r\n\r\n").expect("a head and a body");
    let head: Vec<&str> = head.lines().collect();
    assert_eq!(head[0], "HTTP/1.1 502 Bad Gateway");
    assert!(
        head.iter().skip(1).any(|l| *l == "content-length: 32"),
        "the length of the saying: {head:?}"
    );
    assert_eq!(body, "the gateway could not be reached");
}
