//! The recorded answers (tehas-industry#2089): what the workshop answers a
//! program at its doors, kept so that no change moves one in silence. One
//! case for each public route of the port for the annexes and the senders and
//! of `/v1/public`, one for each press on the program's socket and for what a
//! page asks beside it, and one for each odd spelling that has an answer of its
//! own. Every read of the socket is recorded by `inside_calls.rs`. A case pins
//! the status, every header but the time and the lengths, and the body. It is
//! sent as the route wants it, with the key, the session or the handle, so it
//! pins what stands behind the gate. The gate has cases too.
//!
//! What is not pinned here: a stream, past its first frame. The pages, the
//! files and the sign-in are the Interface's, which holds them against its own
//! recordings. A few cases still ask the old web server ([`what_no_test_of_the_interface_holds_is_asked_of_the_old_address`]).
//!
//! The relay's pass-through cases are inline asserts below, through the Relay
//! server the workshop's relay command runs; what it refuses is asserted beside
//! its code, in workshop-sessions, as `tests/fixtures/README.md` says.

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
use redact::Secret;
use serde_json::{Value, json};
use testing::TestDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::web::{App, Sender};
use workshop_auth::{Auth, Person, Sites, challenge};
use workshop_sessions::{Relay, Sink};
use workshop_sync::Known;
use workshop_sync::Store;
use workshop_sync::obeya::ObeyaAccess;

use crate::doors::{Doors, send};
use crate::inside_public::KEPT;
use crate::support::{FACTORY, LANDING, OBEYA, OBEYA_KEY, Quiet, REPO};

const CHAT: &str = "chat.example.org";
const INDUSTRY: &str = LANDING;
const FACTORY_SITE: &str = "acme-web.example.org";
/// A person of the test, nobody's real account.
const PERSON: &str = "snap-person";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const KEY: &str = "key-of-work-session";
/// What a page or a link says that is none.
const NONE: &str = "Not found.\n";
/// The session and nonce cookie names over http, where the `__Host-`
/// prefix would be refused.
const SESSION: &str = "industry_session";
const NONCE: &str = "industry_signin";

use crate::web::view;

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
        allowed: Default::default(),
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
    app: Arc<App>,
    auth: Arc<Auth>,
    person: Person,
    doors: Doors,
    /// The handle of the person's sign-in.
    handle: String,
    /// Two sessions of a frame of Obeya's. The case of the sign-out ends the
    /// second.
    obeya: String,
    obeya2: String,
    /// A frame's code, kept until its case trades it.
    code: String,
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
            key: Secret::new(KEY),
            factories: BTreeSet::from([FACTORY.to_owned()]),
        }]);
        let sites = Sites {
            origin: format!("http://{INDUSTRY}"),
        };
        let auth = Auth::new(sites)
            .with_factories([FACTORY.to_owned()])
            .with_host_sites(true);
        let auth = Arc::new(auth);
        app.sign_in_with(Arc::clone(&auth));
        app.obeya_with(
            ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into()).with_factories([FACTORY.to_owned()]),
        );
        app.annex_keys_with(crate::support::obeya_keys());
        app.set_known(Known {
            factories: [FACTORY, "acme-api", "acme-docs"].map(str::to_owned).into(),
            repos: BTreeMap::from([
                (FACTORY.to_owned(), REPO.to_owned()),
                ("acme-api".to_owned(), "acme/acme-api".to_owned()),
                ("acme-docs".to_owned(), "acme/acme-docs".to_owned()),
            ]),
            endpoints: Vec::new(),
        });
        app.keep_milestones(vec![managed()], Default::default());
        app.milestones_read(FACTORY, Ok(milestone_view()));
        let person = Person::new(PERSON.into(), "gho_secret".into());
        let world = tehas_ports::fake::World::new()
            .private()
            .person(person.key(), PERSON);
        world.clone().ticket(1, |t| t.title("Add the snapshot"));
        let site =
            || -> Arc<dyn tehas_ports::Site> { Arc::new(tehas_ports::fake::FakeSite::new(&world)) };
        app.keep_tickets(
            vec![workshop_sync::ticket_chat::Setup {
                factory: FACTORY.into(),
                repo: REPO.into(),
                tickets: settings::Tickets::Labels,
                markers: Default::default(),
                machine: Default::default(),
            }],
            [FACTORY, "acme-api", "acme-docs"]
                .map(|f| (f.to_owned(), site()))
                .into(),
        );
        let doors = Doors::of(&app, dir.path());
        let handle = doors.handle(person.clone());
        let code = async || doors.frame(&handle, OBEYA, &challenge(VERIFIER)).await;
        let session = async || {
            let traded = json!({"code": code().await, "verifier": VERIFIER}).to_string();
            let take = ("POST", INDUSTRY, "/annex/obeya/take");
            let got = doors.at_the_port(take, OB, &traded).await;
            assert_eq!(got.status, 200, "{got:?}");
            got.json()["session"].as_str().unwrap().to_owned()
        };
        let (obeya, obeya2, code) = (session().await, session().await, code().await);
        Rig {
            _dir: dir,
            app,
            auth,
            person,
            doors,
            handle,
            obeya,
            obeya2,
            code,
        }
    }

    /// The answer to a case, as far as its head. `%PERSON` stands for the
    /// person's handle, `%OBEYA` and `%OBEYA2` for the sessions of a frame,
    /// and `%CODE` in a body for a frame's code.
    async fn send(&self, c: &Case) -> Response<Incoming> {
        let with: Vec<(&str, &str)> = c
            .with
            .iter()
            .map(|&(name, value)| match value {
                "%PERSON" => (name, self.handle.as_str()),
                "%OBEYA" => (name, self.obeya.as_str()),
                "%OBEYA2" => (name, self.obeya2.as_str()),
                value => (name, value),
            })
            .chain(c.body.iter().map(|_| ("content-type", "application/json")))
            .collect();
        let body = c.body.as_ref().map(Value::to_string).unwrap_or_default();
        let body = Full::new(Bytes::from(body.replace("%CODE", &self.code)));
        let ask = (c.method, c.host, c.path.as_str());
        if c.host != FACTORY_SITE {
            return self.doors.open(ask, None, &with, body).await;
        }
        // Whatever its path, the program passes it on.
        let path = format!("/v1/public{}", c.path);
        send(
            self.doors.socket_line().await,
            (c.method, c.host, &path),
            &with,
            body,
        )
        .await
    }
}

/// One hand-off: the asking site (`site_host`, the chat's or a host site's)
/// is asked cold and answers with the landing site's `/auth/pass` and its
/// nonce cookie; the landing site, signed in with `cookie`, passes and
/// gives back the one-use code. Returns the asking site's nonce cookie and
/// the code, for [`take_hand_off`] or a case to trade.
pub(crate) async fn hand_off(
    addr: SocketAddr,
    cookie: &str,
    site_host: &str,
    path: &str,
) -> (String, String) {
    let (status, headers, _) = raw(addr, "GET", site_host, path, &[], None).await;
    assert_eq!(status, 303, "the asking site hands off");
    let nonce = set_cookie_value(&headers, NONCE);
    let location = headers
        .get("location")
        .and_then(|v| v.to_str().ok())
        .expect("the hand-off names the landing site");
    let at = location
        .find("/auth/pass")
        .expect("the hand-off asks the landing site");
    let (status, headers, _) = raw(
        addr,
        "GET",
        INDUSTRY,
        &location[at..],
        &[("cookie", cookie)],
        None,
    )
    .await;
    assert_eq!(status, 303, "the landing site passes");
    let location = headers
        .get("location")
        .and_then(|v| v.to_str().ok())
        .expect("the pass names the code");
    let code = location
        .split("code=")
        .nth(1)
        .expect("a code in the take link")
        .to_owned();
    (format!("{NONCE}={nonce}"), code)
}

/// The asking site takes a hand-off the way its own arm does: with its
/// nonce cookie. Returns the session cookie it is given.
pub(crate) async fn take_hand_off(
    addr: SocketAddr,
    site_host: &str,
    nonce: &str,
    code: &str,
) -> String {
    let (status, headers, _) = raw(
        addr,
        "GET",
        site_host,
        &format!("/auth/take?code={code}"),
        &[("cookie", nonce)],
        None,
    )
    .await;
    assert_eq!(status, 303, "the take lands");
    format!("{SESSION}={}", set_cookie_value(&headers, SESSION))
}

/// The value of the cookie `name` among a reply's `Set-Cookie` headers.
fn set_cookie_value(headers: &HeaderMap, name: &str) -> String {
    for c in headers.get_all("set-cookie") {
        let c = c.to_str().expect("a visible cookie");
        if let Some(rest) = c.strip_prefix(&format!("{name}=")) {
            return rest.split(';').next().unwrap_or("").to_owned();
        }
    }
    panic!("no {name} cookie set");
}

/// One request apart from the table: the status, the headers and the body.
pub(crate) async fn raw(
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

/// The answer as the snapshot keeps it: the status, the headers and the body.
/// For JSON the value with the clock keys replaced, for a stream its first
/// frame, for anything else the text as it is.
#[derive(Debug, PartialEq)]
struct Got {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

/// A header's value as the snapshot keeps it. The versions that the door serves
/// are held in `obeya_routes.rs`, and the mark of a reading of the rights is of
/// the moment.
fn kept(name: &str, value: &str) -> String {
    let word = match name {
        "x-industry-apis" => "",
        "x-industry-seen" => value.split_once(' ').expect("a word and a mark").0,
        _ => return value.to_owned(),
    };
    format!("{word} <value>").trim_start().to_owned()
}

async fn read_answer(mut resp: Response<Incoming>) -> Got {
    let status = resp.status().as_u16();
    // `date` and the two lengths are of the moment and of the connection.
    let of_the_wire = ["date", "content-length", "transfer-encoding"];
    let mut headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .filter(|(name, _)| !of_the_wire.contains(&name.as_str()))
        .map(|(name, value)| {
            (
                name.to_string(),
                kept(name.as_str(), value.to_str().unwrap()),
            )
        })
        .collect();
    headers.sort();
    let kind = headers.iter().find(|(name, _)| name == "content-type");
    let kind = kind.map(|(_, value)| value.clone()).unwrap_or_default();
    if kind == "text/event-stream" {
        let frame = tokio::time::timeout(Duration::from_secs(10), resp.frame()).await;
        let frame = frame.expect("a first event").expect("not its end").unwrap();
        let data = String::from_utf8(frame.into_data().unwrap().to_vec()).unwrap();
        // An event may hold JSON with a clock key in it, so its data goes
        // through the same redaction as a body.
        let (head, rest) = data.split_once("data: ").expect("an event with data");
        let mut v: Value = serde_json::from_str(rest.trim_end()).expect("JSON");
        redact(&mut v);
        return Got {
            status,
            headers,
            body: format!("<stream {:?}>", format!("{head}data: {v}\n\n")),
        };
    }
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let mut body = String::from_utf8(bytes.to_vec()).unwrap();
    if ["application/json", "application/problem+json"].contains(&kind.as_str()) {
        let mut v: Value = serde_json::from_str(&body).expect("JSON");
        redact(&mut v);
        body = v.to_string();
    }
    Got {
        status,
        headers,
        body,
    }
}

/// Keys whose value is the clock or a fresh id, kept out of the snapshot.
fn redact(v: &mut Value) {
    const KEYS: &[(&str, &str)] = &[
        ("at", "<time>"),
        ("live_at", "<time>"),
        ("age_seconds", "<time>"),
        ("waiting", "<time>"),
        ("pressed_at", "<time>"),
        ("read_at", "<time>"),
        ("ts", "<time>"),
        ("since", "<time>"),
        ("generatedAt", "<time>"),
        ("age", "<time>"),
        ("time", "<time>"),
        ("session", "<id>"),
    ];
    match v {
        Value::Object(m) => {
            for (k, mark) in KEYS {
                if m.contains_key(*k) {
                    m.insert((*k).to_owned(), Value::String((*mark).into()));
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
    let answer = async { read_answer(r.send(c).await).await };
    let answer = tokio::time::timeout(Duration::from_secs(20), answer).await;
    answer.unwrap_or_else(|_| panic!("the case {}: no answer", c.name))
}

/// One recorded case: the request it covers, by name, and its answer.
#[derive(serde::Deserialize, Debug)]
struct Record {
    name: String,
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

/// The recorded answers, as the dump printed them.
fn recorded() -> Vec<Record> {
    serde_json::from_value(fixture("route-snapshots.json")).expect("the route snapshot fixture")
}

/// Every case answers as it is recorded, and nothing is recorded that is no
/// case. An answer that changes its status, a header or its body fails here.
/// Write the fixture again with the dump below after a deliberate change.
#[tokio::test]
async fn every_route_answers_as_recorded() {
    let records = recorded();
    let (r, cases) = (Rig::build().await, cases());
    let names = |all: Vec<&String>| all.into_iter().cloned().collect::<Vec<_>>();
    assert_eq!(
        names(cases.iter().map(|c| &c.name).collect()),
        names(records.iter().map(|r| &r.name).collect()),
        "the cases, then the recorded ones"
    );
    for (c, want) in cases.iter().zip(records) {
        let want = Got {
            status: want.status,
            headers: want.headers,
            body: want.body,
        };
        assert_eq!(answer(&r, c).await, want, "the case {}", c.name);
    }
}

/// Whether `path` is one of the public route `shape`, where `<n>` stands for a
/// number and any other such word for a name. A second slash after `/host` is
/// passed over there.
fn is_of(shape: &str, path: &str) -> bool {
    let path = path.split('?').next().unwrap().replace("/host//", "/host/");
    let (shape, path) = (shape.split('/'), path.split('/'));
    let same = |(s, p): (&str, &str)| match s {
        "<n>" => p.parse::<u64>().is_ok(),
        s => s == p || (s.starts_with('<') && !p.is_empty()),
    };
    shape.clone().count() == path.clone().count() && shape.zip(path).all(same)
}

/// Whether an answer says that nothing is there, and not that a route has no
/// such ticket, entry or factory.
fn is_nothing(rec: &Record) -> bool {
    let said: Value = serde_json::from_str(&rec.body).unwrap_or_default();
    let title = said["title"].as_str().unwrap_or(&rec.body);
    let nothing = [
        NONE,
        "There is no such call.",
        "There is nothing here by that name.",
    ];
    rec.status == 404 && nothing.contains(&title)
}

/// Each public route of the port and of `/v1/public`, as the public list reads
/// them from the code, has a case that it answers, and no other address there
/// has anything: a route that comes or goes is told here.
#[test]
fn every_public_route_of_the_two_doors_has_a_case() {
    let list = xtask::surface::generate(&xtask::root()).expect("the surface reads");
    let routes = list.names.iter().filter_map(|l| l.strip_prefix("route "));
    let routes: BTreeSet<&str> = routes
        .filter(|line| !KEPT.iter().any(|(kept, _)| kept == line))
        .collect();
    let mut left = routes.clone();
    let records = recorded();
    // A person's calls are no public route; `inside_calls.rs` holds their list.
    for c in cases().iter().filter(|c| !c.with.contains(&PERSONS[0])) {
        let rec = records.iter().find(|r| r.name == c.name).expect(&c.name);
        let of = routes.iter().find(|line| {
            let (method, shape) = line.split_once(' ').unwrap();
            method == c.method && is_of(shape, &c.path)
        });
        assert_eq!(
            of.is_none(),
            is_nothing(rec),
            "the case {}: {rec:?}",
            c.name
        );
        of.map(|line| left.remove(line));
    }
    assert!(left.is_empty(), "no case: {left:?}");
}

/// The one error shape (#2093): every refusal a program reads is
/// `application/problem+json`, its title the sentence the route said
/// before, its status the answer's, its type a named kind. The sentence
/// is said once, with no `error` beside it (#2187). A factory's own site, whose
/// links a person follows, says a plain "Not found." for a path that is none.
#[test]
fn every_refusal_a_program_reads_is_a_problem() {
    let (mut problems, mut plain) = (0, 0);
    let cases = cases();
    for rec in recorded() {
        if rec.status < 400 {
            continue;
        }
        let kind = rec.headers.iter().find(|(k, _)| k == "content-type");
        let kind = kind.map(|(_, v)| v.as_str()).unwrap_or_default();
        let case = cases.iter().find(|c| c.name == rec.name).expect(&rec.name);
        if case.host == FACTORY_SITE && rec.body == NONE {
            assert_eq!(kind, "text/plain; charset=utf-8", "the case {}", rec.name);
            plain += 1;
            continue;
        }
        assert_eq!(kind, "application/problem+json", "the case {}", rec.name);
        let body: Value = serde_json::from_str(&rec.body)
            .unwrap_or_else(|e| panic!("the case {}: {e}", rec.name));
        assert_eq!(body["status"], rec.status, "the case {}", rec.name);
        let title = body["title"].as_str().unwrap_or_default();
        assert!(!title.is_empty(), "the case {} has no title", rec.name);
        assert_eq!(body.get("error"), None, "the case {}", rec.name);
        let named = body["type"].as_str().unwrap_or_default();
        let word = named
            .strip_prefix("urn:tehas:industry:")
            .unwrap_or_default();
        assert!(
            !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
            "the case {}: {named}",
            rec.name
        );
        problems += 1;
    }
    assert_eq!((problems, plain), (35, 5), "problems, and plain answers");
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

/// The handle of a person who is signed in, and the window of a press.
const PERSONS: &[(&str, &str)] = &[("x-industry-person", "%PERSON"), ("x-viewer", "w1")];
/// Obeya's name and key, and the same with the session of a frame.
const OB: &[(&str, &str)] = &[
    ("x-industry-annex", "obeya"),
    ("x-industry-annex-key", OBEYA_KEY),
];
const OBS: &[(&str, &str)] = &[OB[0], OB[1], ("x-industry-session", "%OBEYA")];
const OBS2: &[(&str, &str)] = &[OB[0], OB[1], ("x-industry-session", "%OBEYA2")];
/// A sender's key.
const SENDS: &[(&str, &str)] = &[("authorization", "Bearer key-of-work-session")];

/// One case for each public route of the two doors, for each call of a person's
/// data and each press, and for the odd spellings. An address is the people's
/// own; [`Doors::open`] asks it where a program does.
fn cases() -> Vec<Case> {
    let press = || Some(json!({}));
    let hello = || Some(json!({"text": "hello"}));
    let mut v = Vec::new();
    // What a person reads, and their presses.
    let ticket = "/api/acme-web/ticket/1";
    let milestones = "/factory/acme-web/milestones";
    for (name, method, host, path, body) in [
        ("chat api factories", "GET", CHAT, "/api/factories", None),
        ("chat api ticket", "GET", CHAT, ticket, None),
        (
            "chat api ticket events",
            "GET",
            CHAT,
            "/api/acme-web/ticket/1/events",
            None,
        ),
        (
            "chat ticket act",
            "POST",
            CHAT,
            "/api/acme-web/ticket/1/act",
            press(),
        ),
        (
            "factory milestones.json",
            "GET",
            INDUSTRY,
            "/factory/acme-web/milestones.json",
            None,
        ),
        (
            "factory releases.json",
            "GET",
            INDUSTRY,
            "/factory/acme-web/releases.json",
            None,
        ),
        (
            "press milestone",
            "POST",
            INDUSTRY,
            milestones,
            Some(json!({"kind": "patch"})),
        ),
    ] {
        v.push(case(name, method, host, path, PERSONS, body));
    }
    // A sender's messages. The first is a line of the chat below.
    let messages = "/api/acme-web/messages";
    let first = Some(json!({"text": "hello from the snapshot"}));
    let long = Some(json!({"text": "x".repeat(9000)}));
    let others = "/api/acme-api/messages";
    for (name, method, path, with, body) in [
        ("chat post messages", "POST", messages, SENDS, first),
        ("chat post messages no key", "POST", messages, &[], hello()),
        (
            "chat post messages other factory",
            "POST",
            others,
            SENDS,
            hello(),
        ),
        ("chat post messages too big", "POST", messages, SENDS, long),
        (
            "chat message answer no key",
            "GET",
            "/api/acme-web/messages/gone",
            &[],
            None,
        ),
        (
            "chat message answer keyed",
            "GET",
            "/api/acme-web/messages/1",
            SENDS,
            None,
        ),
        ("chat api messages get", "GET", messages, SENDS, None),
    ] {
        v.push(case(name, method, CHAT, path, with, body));
    }
    for (name, method, path) in [
        ("chat lines", "GET", "lines"),
        // It names no window, as the last header of the others does.
        ("chat events", "GET", "events"),
        ("chat queue", "GET", "queue"),
        ("chat waits", "GET", "waits"),
        ("chat say", "POST", "say"),
        ("chat press waits", "POST", "waits"),
        ("chat move queue", "POST", "queue"),
        ("chat control", "POST", "control"),
    ] {
        let with = if path == "events" {
            &PERSONS[..1]
        } else {
            PERSONS
        };
        let body = if method == "POST" { press() } else { None };
        let path = format!("/api/acme-web/{path}");
        v.push(case(name, method, CHAT, &path, with, body));
    }
    // Obeya's door: the key first, then the session.
    let traded = |code: &str| Some(json!({"code": code, "verifier": VERIFIER}));
    for (name, method, path, with, body) in [
        ("obeya no key", "GET", "serves", &[][..], None),
        ("obeya serves", "GET", "serves", OB, None),
        ("obeya take bad body", "POST", "take", OB, traded("short")),
        ("obeya take", "POST", "take", OB, traded("%CODE")),
        ("obeya who", "GET", "who?factory=acme-web", OBS, None),
        ("obeya no session", "GET", "who", OB, None),
    ] {
        let path = format!("/annex/obeya/{path}");
        v.push(case(name, method, INDUSTRY, &path, with, body));
    }
    for (method, rest) in [
        ("GET", "tickets"),
        ("GET", "queue"),
        ("POST", "queue"),
        ("GET", "releases"),
        ("GET", "skills"),
        ("POST", "releases/prepare"),
        ("POST", "releases/release"),
        ("POST", "releases/plan"),
        ("POST", "releases/apply"),
        ("POST", "releases/move"),
        ("GET", "ticket/1"),
        ("GET", "ticket/1/entry/e1"),
        ("GET", "ticket/1/debug"),
        ("GET", "report"),
        ("POST", "report"),
        ("GET", "ticket/1/session"),
        ("POST", "ticket/1/act"),
        ("POST", "ticket/1/comment"),
        ("POST", "ticket/1/withdraw"),
        ("POST", "ticket/1/change"),
        ("POST", "ticket/1/text"),
        ("GET", "activity"),
        ("POST", "file"),
        ("GET", "events"),
    ] {
        // The plan is pressed with no body.
        let empty = method == "GET" || rest == "releases/plan";
        let name = format!("obeya f {method} {rest}");
        let path = format!("/annex/obeya/f/{FACTORY}/{rest}");
        let body = if empty { None } else { press() };
        v.push(case(name, method, INDUSTRY, &path, OBS, body));
    }
    for (name, method, path, with) in [
        ("obeya f unknown", "GET", "f/acme-web/nonsense", OBS),
        ("obeya f not served", "GET", "f/acme-api/tickets", OBS),
        // Ends the second session, not the one the cases above read with.
        ("obeya signout", "POST", "signout", OBS2),
    ] {
        let path = format!("/annex/obeya/{path}");
        v.push(case(name, method, INDUSTRY, &path, with, None));
    }
    // A factory's own site: only /host/ is the workshop's, for everybody.
    for (name, path) in [
        ("factory site bridge.json", "/host/bridge.json"),
        ("factory site obeya ticket", "/host/obeya/ticket/42"),
        ("factory site ticket", "/host/ticket/42"),
        ("factory site root", "/"),
        ("factory site other", "/host/other"),
        ("factory site ticket letters", "/host/ticket/abc"),
        ("factory site ticket percent digits", "/host/ticket/%34%32"),
        (
            "factory site obeya ticket percent digits",
            "/host/obeya/ticket/%34%32",
        ),
        ("factory site ticket bad percent", "/host/ticket/%ff"),
        ("factory site ticket double slash", "/host//ticket/42"),
    ] {
        v.push(case(name, "GET", FACTORY_SITE, path, &[], None));
    }
    v
}

/// What the old web server alone is asked, for no test of the Interface holds
/// it: a name in percent letters, or none, is no factory on the pages of one,
/// the chat has no ticket without its factory, and `/health` is nothing by
/// another method than `GET`. The person is signed in, so each is the route's
/// own no.
#[tokio::test]
async fn what_no_test_of_the_interface_holds_is_asked_of_the_old_address() {
    let r = Rig::build().await;
    let id = r.auth.session_for(r.person.clone(), net::now()).unwrap();
    let cookie = format!("{SESSION}={id}");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(Arc::clone(&r.app).serve(listener));
    let with = [("cookie", cookie.as_str())];
    for (host, path) in [
        (INDUSTRY, "/factory/acme-web"),
        (INDUSTRY, "/factory/acme-web/milestones"),
        (INDUSTRY, "/factory/acme-web/milestones.json"),
        (INDUSTRY, "/factory/acme-web/releases"),
        (CHAT, "/acme-web/ticket/1"),
        (INDUSTRY, "/health"),
    ] {
        let (status, ..) = raw(addr, "GET", host, path, &with, None).await;
        assert_eq!(status, 200, "{host}{path}");
    }
    let plain = "text/plain; charset=utf-8";
    let none = r#"{"type":"urn:tehas:industry:not-found","title":"There is nothing here by that name.","status":404}"#;
    for (method, host, path, kind, says) in [
        ("GET", INDUSTRY, "/factory/acme%2dweb", plain, NONE),
        (
            "GET",
            INDUSTRY,
            "/factory/acme%2dweb/milestones",
            plain,
            NONE,
        ),
        ("GET", INDUSTRY, "/factory//milestones", plain, NONE),
        (
            "GET",
            INDUSTRY,
            "/factory//milestones.json",
            "application/problem+json",
            none,
        ),
        ("GET", INDUSTRY, "/factory//releases", plain, NONE),
        ("GET", CHAT, "/ticket/%34%32", plain, NONE),
        ("GET", CHAT, "/ticket//42", plain, NONE),
        ("HEAD", INDUSTRY, "/health", plain, ""),
        ("PUT", INDUSTRY, "/health", plain, NONE),
    ] {
        let (status, headers, body) = raw(addr, method, host, path, &with, None).await;
        assert_eq!(status, 404, "{method} {host}{path}");
        assert_eq!(body, says, "{method} {host}{path}");
        for (name, value) in [
            ("content-type", kind),
            ("cache-control", "private, no-store"),
            ("x-content-type-options", "nosniff"),
        ] {
            assert_eq!(headers[name], value, "{method} {host}{path}: {name}");
        }
    }
}

/// The workshop binary's second HTTP surface: `industry-workshop relay`,
/// the key-holder in front of the model gateway (main.rs). Its two arms
/// are a pass-through, so the snapshot pins what the gateway is shown and
/// what the caller is given back. What it refuses, its 400s and its 404,
/// has its cases in workshop-sessions' own tests/it/relay.rs, which pins
/// the same server beside the code.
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
    assert_eq!(
        pinned(&got),
        (
            "HTTP/1.1 502 Bad Gateway".to_owned(),
            vec![
                "content-type: text/plain; charset=utf-8".to_owned(),
                "content-length: 32".to_owned(),
            ],
            "the gateway could not be reached".to_owned(),
        ),
        "what the caller got with no gateway"
    );
}
