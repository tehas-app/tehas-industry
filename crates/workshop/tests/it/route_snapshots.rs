//! Route snapshots of the workshop server (tehas-industry#2089): what every
//! route answers today, kept so the move to another HTTP framework cannot
//! change a route in silence. One case per dispatch arm a rig can reach,
//! plus the shared facets: HEAD, the trailing slash, the other methods, the
//! percent-decoded path and a host that names no site. A case pins the
//! status, the headers that carry meaning, and the body. A case is sent as
//! the route under test wants it: a gated route signed in, so the case
//! pins the arm and not the gate. The gate itself has cases of its own.
//!
//! What is not pinned here: a stream, past its first frame; HTML, past
//! its title and length; the sign-in that GitHub accepts, which needs
//! GitHub, so `/auth/callback` is pinned refusing a bad code and not
//! taking a good one; and the relay's 502s of a gateway that "did not
//! answer in time" or has "no host". The sign-in, pass and hand-off arms
//! answer against a made-up GitHub app, as web.rs does, and the 303s they
//! give are pinned. The relay's pass-through cases are inline asserts
//! below, through the Relay server the workshop's relay command runs;
//! its 400 has no case because none can reach it through hyper, and
//! `tests/fixtures/README.md` names it, as #2116 does for the gateway's
//! forwarder.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::HeaderMap;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use queue::{Epic, State, View};
use redact::Secret;
use serde_json::{Value, json};
use testing::TestDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use workshop::web::{App, Sender, person_key};
use workshop_auth::{Auth, Person, Sites, WizardAccess, challenge, form};
use workshop_sessions::{Relay, Sink};
use workshop_sync::Known;
use workshop_sync::Store;
use workshop_sync::obeya::ObeyaAccess;

use crate::support::{
    FACTORY, LANDING, OBEYA, OBEYA_KEY, Quiet, REPO, WIZARD, WIZARD_KEY, code_in, frame_path, item,
    made_up_sign_ins,
};

const CHAT: &str = "chat.example.org";
const INDUSTRY: &str = LANDING;
const FACTORY_SITE: &str = "acme-web.example.org";
const HOST_SITE: &str = "acme-web-host.example.org";
const HOST_ORIGIN: &str = "http://acme-web-host.example.org";
const CHAT_ORIGIN: &str = "http://chat.example.org";
const LANDING_ORIGIN: &str = "http://industry.example.org";
/// A person of the test, nobody's real account.
const PERSON: &str = "snap-person";
/// A second person for the sign-out cases alone: signing out ends every
/// session of the family and every frame of the login, so it must not be
/// the person the other cases read with.
const PERSON_OUT: &str = "snap-person-gone";
/// One person per sign-out case: a sign-out ends the whole family and
/// every frame session of the login, so no case may sign out a session
/// an earlier case has ended.
const PERSON_OUT2: &str = "snap-person-gone-2";
const PERSON_OUT3: &str = "snap-person-gone-3";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const KEY: &str = "key-of-work-session";
/// The session and nonce cookie names over http, where the `__Host-`
/// prefix would be refused.
const SESSION: &str = "industry_session";
const NONCE: &str = "industry_signin";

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
    /// The made-up GitHub app sites, kept while the sign-in arms answer.
    _sign_dirs: Vec<TestDir>,
    addr: SocketAddr,
    /// The landing site's cookie of the test person.
    cookie: String,
    /// The sign-out persons' landing sessions, one per sign-out case.
    out_cookie: String,
    out2_cookie: String,
    /// The host site session for the sign-out case, handed off from the
    /// third person alone.
    host_cookie3: String,
    /// Two host-site hand-off states kept for the pass cases: the one the
    /// signed-in person trades and the one asked with no session.
    pass_state: String,
    pass_state_out: String,
    wizard_session: String,
    obeya_session: String,
    /// A second Obeya frame session, ended by the sign-out case.
    obeya_session2: String,
    /// The host site's own sessions, taken through the hand-off.
    host_cookie: String,
    /// A hand-off kept until its case takes it: the nonce cookie of the
    /// asking site and the one-use code from the landing site.
    host_nonce: String,
    host_code: String,
    chat_nonce: String,
    chat_code: String,
    /// Frame codes kept until a take case trades one.
    wiz_code: String,
    obeya_code: String,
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
        app.annex_keys_with(crate::support::obeya_keys());
        app.set_known(Known {
            factories: BTreeSet::from([FACTORY.to_owned(), "acme-api".to_owned()]),
            repos: BTreeMap::from([(FACTORY.to_owned(), REPO.to_owned())]),
            endpoints: Vec::new(),
        });
        app.keep_milestones(vec![managed()], Default::default());
        app.milestones_read(FACTORY, Ok(milestone_view()));
        let status: wire::View = serde_json::from_value(fixture("status.json")).unwrap();
        app.set_status(status);
        app.set_usage(
            serde_json::from_value(fixture("usage.json")).unwrap(),
            1_762_000_000,
        )
        .unwrap();
        let world = tehas_ports::fake::World::new()
            .private()
            .person(person_key(PERSON).as_str(), PERSON);
        world.clone().ticket(1, |t| t.title("Add the snapshot"));
        world.clone().ticket(42, |t| t.title("The host's ticket"));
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
        // The sign-in arms answer against a made-up GitHub app, as web.rs
        // does: the token exchange points at a closed port, so GitHub is
        // never reached and a callback cannot finish here.
        let (sign_sites, people, sign_dirs) = made_up_sign_ins(&[LANDING_ORIGIN, CHAT_ORIGIN]);
        app.sign_in_sites(sign_sites, people);
        let id = auth
            .session_for(Person::new(PERSON.into(), "gho_secret".into()), net::now())
            .unwrap();
        let cookie = format!("{SESSION}={id}");
        let out_cookie = format!(
            "{SESSION}={}",
            auth.session_for(Person::new(PERSON_OUT.into(), "gho".into()), net::now())
                .unwrap()
        );
        let out2_cookie = format!(
            "{SESSION}={}",
            auth.session_for(Person::new(PERSON_OUT2.into(), "gho".into()), net::now())
                .unwrap()
        );
        let out3_cookie = format!(
            "{SESSION}={}",
            auth.session_for(Person::new(PERSON_OUT3.into(), "gho".into()), net::now())
                .unwrap()
        );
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
            "/annex/obeya/take",
            "x-industry-annex-key",
            OBEYA_KEY,
        )
        .await
        .expect("Obeya's frame session");
        let obeya_session2 = frame_session(
            addr,
            &cookie,
            OBEYA,
            "/annex/obeya/take",
            "x-industry-annex-key",
            OBEYA_KEY,
        )
        .await
        .expect("Obeya's second frame session");
        // The host site signs in by the hand-off alone; two sessions go
        // through it for the cases, one from the third sign-out person
        // for its sign-out case, and a further hand-off is kept for the
        // take case.
        let (nonce, code) = hand_off(addr, &cookie, HOST_SITE, "/ticket/42").await;
        let host_cookie = take_hand_off(addr, HOST_SITE, &nonce, &code).await;
        let (nonce, code) = hand_off(addr, &out3_cookie, HOST_SITE, "/ticket/42").await;
        let host_cookie3 = take_hand_off(addr, HOST_SITE, &nonce, &code).await;
        let (host_nonce, host_code) = hand_off(addr, &cookie, HOST_SITE, "/ticket/42").await;
        let (chat_nonce, chat_code) = hand_off(addr, &cookie, CHAT, "/nonsense").await;
        let wiz_code = fresh_code(addr, &cookie, WIZARD).await;
        let obeya_code = fresh_code(addr, &cookie, OBEYA).await;
        // Two host-site hand-off states kept for the pass cases: the one
        // the signed-in person trades for the take link, and the one asked
        // with no session. A landing sign-in's own state would not do: it
        // names the landing site, which takes no hand-off, and the pass
        // arm refuses it.
        let pass_state = hand_off_state(addr, HOST_SITE, "/ticket/42").await;
        let pass_state_out = hand_off_state(addr, HOST_SITE, "/ticket/42").await;
        Rig {
            _dir: dir,
            _sign_dirs: sign_dirs,
            addr,
            cookie,
            out_cookie,
            out2_cookie,
            host_cookie3,
            pass_state,
            pass_state_out,
            wizard_session,
            obeya_session,
            obeya_session2,
            host_cookie,
            host_nonce,
            host_code,
            chat_nonce,
            chat_code,
            wiz_code,
            obeya_code,
        }
    }

    /// One request with the table's headers. `%COOKIE`, `%WIZARD`,
    /// `%OBEYA` and `%OBEYA2` stand for the rig's own sign-in and frame
    /// sessions, `%OUT` and `%OUT2` for the sign-out persons' landing
    /// sessions, `%HOST` and `%HOST3` for its host site's sessions,
    /// `%HOSTNONCE` and `%CHATNONCE` for a hand-off's nonce cookie.
    /// `%ETAG:<path>` stands for the entity tag that asset answers with.
    /// A path or body naming `%HOSTCODE`, `%CHATCODE`, `%WIZCODE`,
    /// `%OBEYACODE`, `%STATE` or `%STATE2` carries a one-use value kept
    /// for its case alone.
    async fn send(&self, c: &Case) -> Response<Incoming> {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method(c.method)
            .uri(self.expand(&c.path))
            .header("host", c.host);
        for (k, v) in c.with {
            let v = match *v {
                "%COOKIE" => self.cookie.clone(),
                "%OUT" => self.out_cookie.clone(),
                "%OUT2" => self.out2_cookie.clone(),
                "%WIZARD" => self.wizard_session.clone(),
                "%OBEYA" => self.obeya_session.clone(),
                "%OBEYA2" => self.obeya_session2.clone(),
                "%HOST" => self.host_cookie.clone(),
                "%HOST3" => self.host_cookie3.clone(),
                "%HOSTNONCE" => self.host_nonce.clone(),
                "%CHATNONCE" => self.chat_nonce.clone(),
                other => other.to_owned(),
            };
            let v = match v.strip_prefix("%ETAG:") {
                Some(p) => {
                    let (_, headers, _) = raw(self.addr, "GET", c.host, p, &[], None).await;
                    headers
                        .get("etag")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_owned()
                }
                None => self.expand(&v),
            };
            req = req.header(*k, v);
        }
        let body = c
            .body
            .clone()
            .map(|b| self.expand(&b.to_string()))
            .unwrap_or_default();
        if !body.is_empty() && !c.with.iter().any(|(k, _)| *k == "content-type") {
            req = req.header("content-type", "application/json");
        }
        tx.send_request(req.body(Full::new(Bytes::from(body))).unwrap())
            .await
            .unwrap()
    }

    fn expand(&self, s: &str) -> String {
        s.replace("%HOSTCODE", &self.host_code)
            .replace("%CHATCODE", &self.chat_code)
            .replace("%WIZCODE", &self.wiz_code)
            .replace("%OBEYACODE", &self.obeya_code)
            // `%STATE2` first: `%STATE` is its prefix, and the shorter
            // name must not eat the longer one's marker.
            .replace("%STATE2", &self.pass_state_out)
            .replace("%STATE", &self.pass_state)
    }
}

/// One hand-off: the asking site (`site_host`, the chat's or a host site's)
/// is asked cold and answers with the landing site's `/auth/pass` and its
/// nonce cookie; the landing site, signed in with `cookie`, passes and
/// gives back the one-use code. Returns the asking site's nonce cookie and
/// the code, for [`take_hand_off`] or a case to trade.
async fn hand_off(addr: SocketAddr, cookie: &str, site_host: &str, path: &str) -> (String, String) {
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

/// One hand-off asked and not traded: the asking site (`site_host`) is
/// asked cold and its pass link's state is kept for a case to trade. It
/// stays pending until then, so the pass arm answers for real.
async fn hand_off_state(addr: SocketAddr, site_host: &str, path: &str) -> String {
    let (status, headers, _) = raw(addr, "GET", site_host, path, &[], None).await;
    assert_eq!(status, 303, "the asking site hands off");
    let location = headers
        .get("location")
        .and_then(|v| v.to_str().ok())
        .expect("the hand-off names the landing site");
    location
        .rsplit_once("state=")
        .expect("a state in the pass link")
        .1
        .to_owned()
}

/// The asking site takes a hand-off the way its own arm does: with its
/// nonce cookie. Returns the session cookie it is given.
async fn take_hand_off(addr: SocketAddr, site_host: &str, nonce: &str, code: &str) -> String {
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

/// The code on `origin`'s frame login page, when the page is there.
async fn frame_page_code(addr: SocketAddr, cookie: &str, origin: &str) -> Option<String> {
    let path = frame_path(origin, &challenge(VERIFIER));
    let (status, _, page) = raw(addr, "GET", INDUSTRY, &path, &[("cookie", cookie)], None).await;
    if status != 200 {
        return None;
    }
    let page = String::from_utf8_lossy(&page).into_owned();
    page.contains("{code:\"").then(|| code_in(&page))
}

/// A frame code for `origin`, fresh for one take.
async fn fresh_code(addr: SocketAddr, cookie: &str, origin: &str) -> String {
    frame_page_code(addr, cookie, origin)
        .await
        .expect("the frame page answers")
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

/// `origin`'s frame session: the code from `/auth/frame`, then its take.
/// `header` names the program: `x-industry-wizard` or `x-industry-annex-key`.
async fn frame_session(
    addr: SocketAddr,
    cookie: &str,
    origin: &str,
    take: &str,
    header: &str,
    key: &str,
) -> Option<String> {
    let code = frame_page_code(addr, cookie, origin).await?;
    // An annex names itself at the door beside its key (#2261).
    let mut hs = vec![(header, key)];
    if header == "x-industry-annex-key" {
        hs.push(("x-industry-annex", "obeya"));
    }
    let (status, _, body) = raw(
        addr,
        "POST",
        INDUSTRY,
        take,
        &hs,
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
                defuse_state(&defuse_code(v))
            } else if name == "content-security-policy" {
                defuse_csp(v)
            } else {
                v.to_owned()
            };
            headers.push((name.to_owned(), v));
        }
    }
    for cookie in resp.headers().get_all("set-cookie") {
        if let Ok(c) = cookie.to_str() {
            headers.push(("set-cookie".to_owned(), mask_cookie(c)));
        }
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
    // Compressed bytes depend on the compressor build, so a gzip answer
    // is decoded and kept as the plain text it serves, beside its
    // content-encoding header: the same bytes the plain case pins.
    let gzipped = resp
        .headers()
        .get("content-encoding")
        .and_then(|v| v.to_str().ok())
        == Some("gzip");
    let body = if ct.starts_with("text/event-stream") {
        match tokio::time::timeout(Duration::from_secs(2), resp.frame()).await {
            Ok(Some(Ok(frame))) => {
                let data = frame
                    .into_data()
                    .map(|d| String::from_utf8_lossy(&d).into_owned())
                    .unwrap_or_default();
                // A frame may hold JSON with a clock key in it, so the
                // data part goes through the same redaction as a body.
                let data = match data.split_once("data: ") {
                    Some((head, rest)) => {
                        let rest = rest.trim_end_matches("\n\n");
                        match serde_json::from_str::<Value>(rest) {
                            Ok(mut v) => {
                                redact(&mut v);
                                format!("{head}data: {v}\n\n")
                            }
                            Err(_) => data,
                        }
                    }
                    None => match serde_json::from_str::<Value>(&data) {
                        Ok(mut v) => {
                            redact(&mut v);
                            v.to_string()
                        }
                        Err(_) => data,
                    },
                };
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
        let bytes = if gzipped {
            let mut plain = Vec::new();
            match flate2::read::GzDecoder::new(&bytes[..]).read_to_end(&mut plain) {
                Ok(_) => Bytes::from(plain),
                Err(_) => Bytes::from("<not gzip>"),
            }
        } else {
            bytes
        };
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

/// A `Set-Cookie` as the snapshot keeps it: the name and the attributes as
/// they are, the value masked. The value is a fresh id and nothing else.
fn mask_cookie(c: &str) -> String {
    let at = c.find('=').map(|i| i + 1).unwrap_or(c.len());
    let end = c[at..].find(';').map(|i| at + i).unwrap_or(c.len());
    format!("{}<value>{}", &c[..at], &c[end..])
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
                rest = &rest[at + "'sha256-".len() + end + 1..];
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
            // The token ends at the next parameter, as in the authorize
            // link's `state=<hex>&allow_signup=false`.
            let token = v[at + "state=".len()..].split('&').next().unwrap_or("");
            if !token.is_empty() && token.bytes().all(|b| b.is_ascii_hexdigit()) {
                format!(
                    "{}state=<state>{}",
                    &v[..at],
                    &v[at + "state=".len() + token.len()..]
                )
            } else {
                v.to_owned()
            }
        }
        None => v.to_owned(),
    }
}

/// A hand-off's one-use code is a fresh 64-character lowercase hex id, as
/// the auth rules make it, so a pass's location keeps it as a marker. The
/// marker is that named parameter's one-use shape only: stable hex, an
/// asset hash in a path or a short or mixed-case code, stays recorded in
/// full.
fn defuse_code(v: &str) -> String {
    // The parameter by name: `?code=` or `&code=`, never letters that
    // merely carry those bytes inside another name.
    let at = match (v.find("?code="), v.find("&code=")) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    match at {
        Some(at) => {
            let start = at + "?code=".len();
            let token = v[start..].split('&').next().unwrap_or("");
            if token.len() == 64
                && token
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                format!("{}code=<id>{}", &v[..at + 1], &v[start + token.len()..])
            } else {
                v.to_owned()
            }
        }
        None => v.to_owned(),
    }
}

#[test]
fn a_location_masks_only_the_one_use_hand_off_code() {
    let code = "e4d4".repeat(16);
    assert_eq!(
        defuse_code(&format!("{HOST_ORIGIN}/auth/take?code={code}&next=/x")),
        format!("{HOST_ORIGIN}/auth/take?code=<id>&next=/x")
    );
    // The parameter by name, and the one-use shape only: stable hex in a
    // path, the same shape inside another parameter's name, and a short
    // or mixed-case code=, all stay recorded in full.
    assert_eq!(
        defuse_code(&format!("{HOST_ORIGIN}/assets/chat-{code}.css")),
        format!("{HOST_ORIGIN}/assets/chat-{code}.css")
    );
    assert_eq!(
        defuse_code(&format!("{HOST_ORIGIN}/p?xcode={code}")),
        format!("{HOST_ORIGIN}/p?xcode={code}")
    );
    assert_eq!(
        defuse_code(&format!("{HOST_ORIGIN}/auth/take?next=/x&code={code}")),
        format!("{HOST_ORIGIN}/auth/take?next=/x&code=<id>")
    );
    assert_eq!(defuse_code("/auth/take?code=bad"), "/auth/take?code=bad");
    assert_eq!(
        defuse_code(&format!("/auth/take?code={}", code.to_uppercase())),
        format!("/auth/take?code={}", code.to_uppercase())
    );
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

/// The recorded answers, as the dump printed them.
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

/// The one error shape (#2093): every refusal a program reads is
/// `application/problem+json`, its title the sentence the route said
/// before, its status the answer's, its type a named kind. The sentence
/// stays under `error` while the readers move. A page, a host that names
/// no site and a HEAD keep their plain "Not found."; a call path's 404 is
/// a problem too.
#[test]
fn every_refusal_a_program_reads_is_a_problem() {
    let mut problems = 0;
    for rec in recorded() {
        if rec.status < 400 {
            continue;
        }
        let kind = rec
            .headers
            .iter()
            .find(|(k, _)| k == "content-type")
            .map(|(_, v)| v.as_str())
            .unwrap_or_default();
        let path = cases()
            .into_iter()
            .find(|c| c.name == rec.name)
            .map(|c| c.path.to_owned())
            .unwrap_or_default();
        let call = path.starts_with("/api/")
            || path.split('/').any(|s| s.ends_with(".json"));
        if kind.starts_with("text/plain") && !call {
            continue;
        }
        assert_eq!(kind, "application/problem+json", "the case {}", rec.name);
        let body: Value = serde_json::from_str(&rec.body)
            .unwrap_or_else(|e| panic!("the case {}: {e}", rec.name));
        assert_eq!(body["status"], rec.status, "the case {}", rec.name);
        let title = body["title"].as_str().unwrap_or_default();
        assert!(!title.is_empty(), "the case {} has no title", rec.name);
        assert_eq!(body["error"], title, "the case {}", rec.name);
        let named = body["type"].as_str().unwrap_or_default();
        let word = named.rsplit(':').next().unwrap_or_default();
        assert!(
            !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
            "the case {}: {named}",
            rec.name
        );
        problems += 1;
    }
    // 69 JSON refusals and 8 call paths' 404s when this was written.
    assert!(problems >= 77, "{problems} problems");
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

/// One case per dispatch arm a rig can reach, plus the gate, the hand-off
/// and the shared facets.
fn cases() -> Vec<Case> {
    const COOKIE: &[(&str, &str)] = &[("cookie", "%COOKIE")];
    const WZ: &[(&str, &str)] = &[("x-industry-wizard", WIZARD_KEY)];
    const WZS: &[(&str, &str)] = &[
        ("x-industry-wizard", WIZARD_KEY),
        ("x-industry-session", "%WIZARD"),
    ];
    const OB: &[(&str, &str)] = &[
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
    ];
    const OBS: &[(&str, &str)] = &[
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
        ("x-industry-session", "%OBEYA"),
    ];
    const HOSTC: &[(&str, &str)] = &[("cookie", "%HOST")];
    const HOSTW: &[(&str, &str)] = &[("cookie", "%HOST"), ("origin", HOST_ORIGIN)];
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
            "chat message answer no key",
            "GET",
            CHAT,
            "/api/acme-web/messages/gone",
            &[],
            None,
        ),
        case(
            "chat message answer keyed",
            "GET",
            CHAT,
            "/api/acme-web/messages/1",
            &[("authorization", "Bearer key-of-work-session")],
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
        case("chat not found", "GET", CHAT, "/nonsense", COOKIE, None),
        // The millwright's path: with no viewer header, and only from this
        // machine, the queue moves without a session. And the framed page
        // with no session, which the frame exemption leaves to the gate.
        case(
            "chat queue millwright",
            "POST",
            CHAT,
            "/api/acme-web/queue",
            &[],
            empty(),
        ),
        case(
            "chat ticket page framed no cookie",
            "GET",
            CHAT,
            "/acme-web/ticket/1?frame=1",
            &[],
            None,
        ),
        case(
            "chat post messages too big",
            "POST",
            CHAT,
            "/api/acme-web/messages",
            &[("authorization", "Bearer key-of-work-session")],
            Some(json!({"text": "x".repeat(9000)})),
        ),
        // Both sites answer the health check.
        case("health on chat", "GET", CHAT, "/health", &[], None),
        case("health on industry", "GET", INDUSTRY, "/health", &[], None),
        // The landing site.
        case("asset kit.js", "GET", INDUSTRY, "/kit.js", &[], None),
        // A hashed file goes out gzip to a browser that takes that, and a
        // plain-named script reads the same costs a 304.
        case(
            "asset css",
            "GET",
            INDUSTRY,
            "/chat.c4943ef1.css",
            &[],
            None,
        ),
        case(
            "asset css gzip",
            "GET",
            INDUSTRY,
            "/chat.c4943ef1.css",
            &[("accept-encoding", "gzip")],
            None,
        ),
        case(
            "asset not modified",
            "GET",
            INDUSTRY,
            "/industry-chat-bar.js",
            &[("if-none-match", "%ETAG:/industry-chat-bar.js")],
            None,
        ),
        case("landing", "GET", INDUSTRY, "/", COOKIE, None),
        case("usage.json", "GET", INDUSTRY, "/usage.json", COOKIE, None),
        case("live stream", "GET", INDUSTRY, "/live", COOKIE, None),
        // The gated pages of the landing site, asked signed in so the case
        // pins the arm; the two gate cases pin the gate itself.
        case(
            "factory page",
            "GET",
            INDUSTRY,
            "/factory/acme-web",
            COOKIE,
            None,
        ),
        case(
            "factory page gate",
            "GET",
            INDUSTRY,
            "/factory/acme-web",
            &[],
            None,
        ),
        // The shell's ticket page and its API on the landing site (#2098).
        case(
            "shell ticket page",
            "GET",
            INDUSTRY,
            "/f/acme-web/t/1",
            COOKIE,
            None,
        ),
        case(
            "shell ticket page gate",
            "GET",
            INDUSTRY,
            "/f/acme-web/t/1",
            &[],
            None,
        ),
        case(
            "shell ticket page letters",
            "GET",
            INDUSTRY,
            "/f/acme-web/t/abc",
            COOKIE,
            None,
        ),
        case(
            "shell ticket page unknown factory",
            "GET",
            INDUSTRY,
            "/f/acme-other/t/1",
            COOKIE,
            None,
        ),
        case(
            "shell ticket page framed",
            "GET",
            INDUSTRY,
            "/f/acme-web/t/1?frame=1",
            COOKIE,
            None,
        ),
        case(
            "shell ticket api gate",
            "GET",
            INDUSTRY,
            "/api/acme-web/ticket/1",
            &[],
            None,
        ),
        case(
            "shell ticket press from another site",
            "POST",
            INDUSTRY,
            "/api/acme-web/ticket/1/say",
            &[("cookie", "%COOKIE"), ("origin", CHAT_ORIGIN)],
            Some(json!({"text": "x"})),
        ),
        case(
            "factory usage.json gate",
            "GET",
            INDUSTRY,
            "/factory/acme-web/usage.json",
            &[],
            None,
        ),
        // The gate's own answers for the landing routes, signed out
        // (#2090, the middleware step): what the gate returns before the
        // arm, and the releases routes it exempts.
        case("landing page gate", "GET", INDUSTRY, "/", &[], None),
        case(
            "landing usage.json gate",
            "GET",
            INDUSTRY,
            "/usage.json",
            &[],
            None,
        ),
        case("landing live gate", "GET", INDUSTRY, "/live", &[], None),
        case(
            "factory milestones gate",
            "GET",
            INDUSTRY,
            "/factory/acme-web/milestones",
            &[],
            None,
        ),
        case(
            "factory milestones.json gate",
            "GET",
            INDUSTRY,
            "/factory/acme-web/milestones.json",
            &[],
            None,
        ),
        case(
            "factory releases gate",
            "GET",
            INDUSTRY,
            "/factory/acme-web/releases.json",
            &[],
            None,
        ),
        case(
            "factory releases empty name gate",
            "GET",
            INDUSTRY,
            "/factory//releases.json",
            &[],
            None,
        ),
        case(
            "factory page empty name gate",
            "GET",
            INDUSTRY,
            "/factory/",
            &[],
            None,
        ),
        case(
            "factory milestones page",
            "GET",
            INDUSTRY,
            "/factory/acme-web/milestones",
            COOKIE,
            None,
        ),
        case(
            "factory milestones.json",
            "GET",
            INDUSTRY,
            "/factory/acme-web/milestones.json",
            COOKIE,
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
            COOKIE,
            None,
        ),
        case(
            "factory live",
            "GET",
            INDUSTRY,
            "/factory/acme-web/live",
            COOKIE,
            None,
        ),
        case(
            "factory live unknown",
            "GET",
            INDUSTRY,
            "/factory/acme-none/live",
            COOKIE,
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
            COOKIE,
            None,
        ),
        case(
            "landing not found",
            "GET",
            INDUSTRY,
            "/nonsense",
            COOKIE,
            None,
        ),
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
        // The sign-in arms and the hand-off, on both sites that hold a
        // session, against a made-up GitHub app: the sign-ins go to the
        // pass, the pass goes on to GitHub's made-up web, and only the
        // exchange with GitHub itself is out of reach, so the callback is
        // pinned refusing, not accepting. A sign-out ends its whole
        // family, so each has a session of its own, ended by no earlier
        // case.
        case("chat signin", "GET", CHAT, "/auth/signin", &[], None),
        case("landing signin", "GET", INDUSTRY, "/auth/signin", &[], None),
        case(
            "chat signout",
            "POST",
            CHAT,
            "/auth/signout",
            &[("cookie", "%OUT"), ("origin", CHAT_ORIGIN)],
            None,
        ),
        case(
            "landing signout",
            "POST",
            INDUSTRY,
            "/auth/signout",
            &[("cookie", "%OUT2"), ("origin", LANDING_ORIGIN)],
            None,
        ),
        case(
            "chat take bad code",
            "GET",
            CHAT,
            "/auth/take?code=bad",
            &[],
            None,
        ),
        case(
            "chat take",
            "GET",
            CHAT,
            "/auth/take?code=%CHATCODE",
            &[("cookie", "%CHATNONCE")],
            None,
        ),
        case(
            "landing pass",
            "GET",
            INDUSTRY,
            "/auth/pass?state=%STATE",
            COOKIE,
            None,
        ),
        case(
            "landing pass signed out",
            "GET",
            INDUSTRY,
            "/auth/pass?state=%STATE2",
            &[],
            None,
        ),
        case(
            "landing pass bad state",
            "GET",
            INDUSTRY,
            "/auth/pass?state=zz",
            COOKIE,
            None,
        ),
        case(
            "landing callback bad",
            "GET",
            INDUSTRY,
            "/auth/callback?code=bad&state=bad",
            &[],
            None,
        ),
        case(
            "auth frame bad origin",
            "GET",
            INDUSTRY,
            &format!(
                "/auth/frame?origin={}&challenge={}",
                form("http://elsewhere.example"),
                challenge(VERIFIER)
            ),
            COOKIE,
            None,
        ),
        case(
            "auth frame bad challenge",
            "GET",
            INDUSTRY,
            &format!("/auth/frame?origin={}&challenge=zz", form(WIZARD)),
            COOKIE,
            None,
        ),
        case(
            "auth frame no session",
            "GET",
            INDUSTRY,
            &format!(
                "/auth/frame?origin={}&challenge={}",
                form(WIZARD),
                challenge(VERIFIER)
            ),
            &[],
            None,
        ),
        // An `/auth` path that is not an arm for its site, and an arm
        // asked with the wrong method, fall through the arms to the
        // gate's tail: the 401, the hand-off, the sign-in page or the
        // plain 404 the old match gave (#2090, step 4 pins taken before
        // the move).
        case(
            "landing take",
            "GET",
            INDUSTRY,
            "/auth/take?code=bad",
            &[],
            None,
        ),
        case(
            "landing take signed in",
            "GET",
            INDUSTRY,
            "/auth/take?code=bad",
            COOKIE,
            None,
        ),
        case(
            "chat frame",
            "GET",
            CHAT,
            &format!(
                "/auth/frame?origin={}&challenge={}",
                form(WIZARD),
                challenge(VERIFIER)
            ),
            COOKIE,
            None,
        ),
        case("chat pass", "GET", CHAT, "/auth/pass?state=zz", &[], None),
        case("chat take post", "POST", CHAT, "/auth/take", &[], None),
        case(
            "landing signin post",
            "POST",
            INDUSTRY,
            "/auth/signin",
            &[],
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
            "wizard take",
            "POST",
            INDUSTRY,
            "/wizard/take",
            WZ,
            Some(json!({"code": "%WIZCODE", "verifier": VERIFIER})),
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
        case(
            "obeya no key",
            "GET",
            INDUSTRY,
            "/annex/obeya/serves",
            &[],
            None,
        ),
        case(
            "obeya serves",
            "GET",
            INDUSTRY,
            "/annex/obeya/serves",
            OB,
            None,
        ),
        case(
            "obeya take bad body",
            "POST",
            INDUSTRY,
            "/annex/obeya/take",
            OB,
            Some(json!({"code": "short", "verifier": VERIFIER})),
        ),
        case(
            "obeya take",
            "POST",
            INDUSTRY,
            "/annex/obeya/take",
            OB,
            Some(json!({"code": "%OBEYACODE", "verifier": VERIFIER})),
        ),
        case(
            "obeya who",
            "GET",
            INDUSTRY,
            "/annex/obeya/who?factory=acme-web",
            OBS,
            None,
        ),
        case(
            "obeya no session",
            "GET",
            INDUSTRY,
            "/annex/obeya/who",
            OB,
            None,
        ),
        // The sign-in arms with HEAD, the bare `/auth/` and the sign-in
        // page signed out: what the old gate's fall-through answered
        // (read 2 of #2179).
        case(
            "landing take head",
            "HEAD",
            INDUSTRY,
            "/auth/take",
            &[],
            None,
        ),
        case("chat take head", "HEAD", CHAT, "/auth/take", &[], None),
        case("host take head", "HEAD", HOST_SITE, "/auth/take", &[], None),
        case(
            "landing frame head",
            "HEAD",
            INDUSTRY,
            "/auth/frame",
            &[],
            None,
        ),
        case("chat pass head", "HEAD", CHAT, "/auth/pass", &[], None),
        case(
            "landing signin head",
            "HEAD",
            INDUSTRY,
            "/auth/signin",
            &[],
            None,
        ),
        case(
            "landing callback head",
            "HEAD",
            INDUSTRY,
            "/auth/callback",
            &[],
            None,
        ),
        case("landing auth slash", "GET", INDUSTRY, "/auth/", &[], None),
        case("chat auth slash", "GET", CHAT, "/auth/", &[], None),
        case("host auth slash", "GET", HOST_SITE, "/auth/", &[], None),
        case("landing auth root", "GET", INDUSTRY, "/auth", &[], None),
        case(
            "landing signin get",
            "GET",
            INDUSTRY,
            "/auth/signin",
            &[],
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
            &format!("/annex/obeya/f/{FACTORY}/{rest}"),
            OBS,
            body.map(|b| serde_json::from_str(b).unwrap()),
        ));
    }
    v.extend([
        case(
            "obeya f unknown",
            "GET",
            INDUSTRY,
            "/annex/obeya/f/acme-web/nonsense",
            OBS,
            None,
        ),
        case(
            "obeya f not served",
            "GET",
            INDUSTRY,
            "/annex/obeya/f/acme-api/tickets",
            OBS,
            None,
        ),
        // Ends the second frame session, not the one the cases above read.
        case(
            "obeya signout",
            "POST",
            INDUSTRY,
            "/annex/obeya/signout",
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
                ("x-industry-session", "%OBEYA2"),
            ],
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
        // The percent and double-slash spellings the axum move must keep
        // answering as the dispatcher does (#2090, read 1 of #2146).
        case(
            "factory site ticket percent digits",
            "GET",
            FACTORY_SITE,
            "/host/ticket/%34%32",
            &[],
            None,
        ),
        case(
            "factory site obeya ticket percent digits",
            "GET",
            FACTORY_SITE,
            "/host/obeya/ticket/%34%32",
            &[],
            None,
        ),
        case(
            "factory site ticket bad percent",
            "GET",
            FACTORY_SITE,
            "/host/ticket/%ff",
            &[],
            None,
        ),
        case(
            "factory site ticket double slash",
            "GET",
            FACTORY_SITE,
            "/host//ticket/42",
            &[],
            None,
        ),
        // The spellings the contraction of the old arms (#2090, #2163)
        // depends on: the consult refuses these and the old path answers,
        // the arms that stay live answer, and the factory named api
        // resolves in the old first-match order. Captured at the head
        // before any arm moved, so the deletion keeps each answer.
        case(
            "factory page percent",
            "GET",
            INDUSTRY,
            "/factory/acme%2dweb",
            COOKIE,
            None,
        ),
        case(
            "factory page double slash",
            "GET",
            INDUSTRY,
            "/factory//acme-web",
            COOKIE,
            None,
        ),
        case(
            "factory page trailing slash",
            "GET",
            INDUSTRY,
            "/factory/acme-web/",
            COOKIE,
            None,
        ),
        case(
            "factory page empty name",
            "GET",
            INDUSTRY,
            "/factory/",
            COOKIE,
            None,
        ),
        case(
            "factory milestones percent",
            "GET",
            INDUSTRY,
            "/factory/acme%2dweb/milestones",
            COOKIE,
            None,
        ),
        // The empty-name tails the last arm answers, asked signed in so
        // the case pins the arm and not the gate (#2168).
        case(
            "factory milestones empty name",
            "GET",
            INDUSTRY,
            "/factory//milestones",
            COOKIE,
            None,
        ),
        case(
            "factory milestones.json empty name",
            "GET",
            INDUSTRY,
            "/factory//milestones.json",
            COOKIE,
            None,
        ),
        case(
            "factory releases empty name",
            "GET",
            INDUSTRY,
            "/factory//releases",
            COOKIE,
            None,
        ),
        case(
            "factory usage trailing slash",
            "GET",
            INDUSTRY,
            "/factory/acme-web/usage.json/",
            COOKIE,
            None,
        ),
        case(
            "chat ticket percent digits",
            "GET",
            CHAT,
            "/ticket/%34%32",
            COOKIE,
            None,
        ),
        case(
            "chat ticket double slash",
            "GET",
            CHAT,
            "/ticket//42",
            COOKIE,
            None,
        ),
        case(
            "chat api name ticket",
            "GET",
            CHAT,
            "/api/ticket/5",
            COOKIE,
            None,
        ),
        case(
            "chat api api ticket",
            "GET",
            CHAT,
            "/api/api/ticket/5",
            COOKIE,
            None,
        ),
        case(
            "chat api messages get",
            "GET",
            CHAT,
            "/api/acme-web/messages",
            COOKIE,
            None,
        ),
        // A factory's host site: its page files before the gate, the rest
        // signed in through the hand-off, and the hand-off's own arms.
        case("host gate ask", "GET", HOST_SITE, "/ticket/42", &[], None),
        case("host ticket", "GET", HOST_SITE, "/ticket/42", HOSTC, None),
        case(
            "host ticket css",
            "GET",
            HOST_SITE,
            "/ticket.5ee00acc.css",
            &[],
            None,
        ),
        case(
            "host api ticket",
            "GET",
            HOST_SITE,
            "/api/ticket/42",
            HOSTC,
            None,
        ),
        case(
            "host api ticket events",
            "GET",
            HOST_SITE,
            "/api/ticket/42/events",
            HOSTC,
            None,
        ),
        case(
            "host ticket say",
            "POST",
            HOST_SITE,
            "/api/ticket/42/say",
            HOSTW,
            empty(),
        ),
        case(
            "host ticket act",
            "POST",
            HOST_SITE,
            "/api/ticket/42/act",
            HOSTW,
            empty(),
        ),
        case(
            "host ticket withdraw",
            "POST",
            HOST_SITE,
            "/api/ticket/42/withdraw",
            HOSTW,
            empty(),
        ),
        case(
            "host ticket change",
            "POST",
            HOST_SITE,
            "/api/ticket/42/change",
            HOSTW,
            empty(),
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
            "host take",
            "GET",
            HOST_SITE,
            "/auth/take?code=%HOSTCODE",
            &[("cookie", "%HOSTNONCE")],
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
        case(
            "host signout",
            "POST",
            HOST_SITE,
            "/auth/signout",
            &[("cookie", "%HOST3"), ("origin", HOST_ORIGIN)],
            None,
        ),
        case(
            "host pass",
            "GET",
            HOST_SITE,
            "/auth/pass?state=zz",
            HOSTC,
            None,
        ),
        case("host not found", "GET", HOST_SITE, "/nonsense", HOSTC, None),
        // The shared facets, asked as their route wants it: HEAD falls to
        // no arm, a trailing slash is a route of its own, the
        // percent-decoded path is refused whole, and a host that names no
        // site gets the plain 404.
        case("HEAD on chat", "HEAD", CHAT, "/", COOKIE, None),
        case("HEAD on health", "HEAD", INDUSTRY, "/health", COOKIE, None),
        case("PUT on health", "PUT", INDUSTRY, "/health", COOKIE, None),
        case(
            "usage trailing slash",
            "GET",
            INDUSTRY,
            "/usage.json/",
            COOKIE,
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
/// what the caller is given back. Its 400, "not a path the gateway can
/// take", has no case because no request reaches it: hyper's own parser
/// takes the request apart before the relay sees it, and nothing hyper
/// admits as a request leaves a target the URI builder cannot make, the
/// same narrowing as the gateway's forwarder in #2116. workshop-sessions'
/// own tests/it/relay.rs pins the same server beside the code and stays
/// as it is.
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
