//! `ANY /v1/public/...` on the program's socket (`src/inside/public.rs`), and
//! the port for the annexes and the senders (`src/inside/door.rs`): the
//! public addresses each has are answered as at the people's address, by the
//! same checks, and nothing else is reached that way. The real program stands
//! in front of the socket where the test is of both.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::{Frame, Incoming};
use hyper::client::conn::http1::SendRequest;
use hyper::header::HeaderMap;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{AccountKind, Site, Standing};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UnixListener, UnixStream};
use workshop::web::{BODY_MAX, Sender};
use workshop::{AnnexAccess, AnnexSocket, serve_annexes};
use workshop_auth::challenge;

use crate::inside::{FACTORY_SITE, PERSON, Program, Workshop};
use crate::route_snapshots::raw;
use crate::support::{
    FACTORY, LANDING, OBEYA, OBEYA_KEY, REPO, code_in, frame_path, obeya_keys, person_grants,
    seconds_now,
};

const CHAT: &str = "chat.example.org";
const HOST_SITE: &str = "acme-web-host.example.org";
const VIEW_SITE: &str = "obeya-view.example.org";
const SENDER_KEY: &str = "sender-key-made-up";
/// The key of a second sender.
const OTHERS_KEY: &str = "others-key-made-up";
pub(crate) const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
pub(crate) const KEY: [(&str, &str); 2] = [
    ("x-industry-annex", "obeya"),
    ("x-industry-annex-key", OBEYA_KEY),
];
/// The same of a second annex.
pub(crate) const MEMO_KEY: [(&str, &str); 2] = [
    ("x-industry-annex", "memo"),
    ("x-industry-annex-key", "memo-key-made-up"),
];
/// What the socket says of a public address it does not pass on.
const NO_CALL: &str = "There is no such call.";

/// The public routes that are not passed on, by the public list's line, and
/// why. A new public route is on neither list: it fails
/// [`every_public_route_is_passed_on_or_says_why_not`] until it is either
/// opened to the socket or named here.
const KEPT: [(&str, &str); 5] = [
    (
        "GET /auth/frame",
        "a person's page, which the program draws",
    ),
    ("GET /health", "the program answers for itself"),
    ("GET /relay/<annex>/<path>", "a person's session"),
    ("GET /v/<part>/<view>", "a person's page"),
    ("POST /relay/<annex>/<path>", "a person's session"),
];

/// What the program says of a call that a program makes with a key: its address
/// is for people alone.
const NOT_FOR_PROGRAMS: &str = "interface.tehas/problems/not-for-programs";

/// The header each answer of the port has, and the people's address has under
/// Obeya's door.
const APIS: &str = "x-industry-apis";

/// Whether the route of `path` is one of the annexes' and the senders' port,
/// and not of the program's socket.
fn on_the_port(path: &str) -> bool {
    path.starts_with("/annex/") || path.starts_with("/api/")
}

/// A workshop whose public routes all have what they ask for, and the
/// session cookie of [`PERSON`].
pub(crate) async fn workshop() -> (Workshop, String) {
    let (w, cookie) = Workshop::read().await;
    let memo = MEMO_KEY[1].1.to_owned();
    let keys = obeya_keys().with_key("memo".to_owned(), memo);
    w.app
        .annex_keys_with(keys.with_grants("memo".to_owned(), person_grants()));
    let access = AnnexAccess::new("http://memo.tehas".to_owned(), [FACTORY.to_owned()]);
    w.app
        .annexes_with(BTreeMap::from([("memo".to_owned(), access)]));
    let sender = |name: &str, key| Sender {
        name: name.into(),
        key: redact::Secret::new(key),
        factories: BTreeSet::from([FACTORY.to_owned()]),
    };
    w.app.senders_with(vec![
        sender("work-session", SENDER_KEY),
        sender("night-session", OTHERS_KEY),
    ]);
    let person = w.person.clone().unwrap();
    let world = World::new()
        .private()
        .with_account(PERSON, AccountKind::Person, Standing::Write);
    world
        .clone()
        .person(person.key(), PERSON)
        .ticket(9, |t| t.title("Issue 9").author(PERSON));
    let site = Arc::new(FakeSite::new(&world)) as Arc<dyn Site>;
    w.app.keep_tickets(
        vec![workshop_sync::ticket_chat::Setup {
            factory: FACTORY.to_owned(),
            repo: REPO.to_owned(),
            tickets: settings::Tickets::Managed,
            markers: BTreeSet::from([PERSON.to_owned()]),
            machine: Default::default(),
        }],
        BTreeMap::from([(FACTORY.to_owned(), site)]),
    );
    (w, cookie)
}

/// One request on `stream`, answered as far as its head.
pub(crate) async fn send<S, B>(
    stream: S,
    ask: Ask<'_>,
    headers: &[(&str, &str)],
    body: B,
) -> Response<Incoming>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    B: hyper::body::Body<Data = Bytes> + Send + Unpin + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    send_on(line_on(stream).await, ask, headers, body).await
}

/// `stream` as a line that requests with a body `B` go over.
pub(crate) async fn line_on<S, B>(stream: S) -> SendRequest<B>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    B: hyper::body::Body<Data = Bytes> + Send + Unpin + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let shaken = hyper::client::conn::http1::handshake(TokioIo::new(stream));
    let (line, conn) = shaken.await.unwrap();
    tokio::spawn(conn);
    line
}

/// One request on `line`, answered as far as its head.
pub(crate) async fn send_on<B>(
    mut line: SendRequest<B>,
    (method, host, path): Ask<'_>,
    headers: &[(&str, &str)],
    body: B,
) -> Response<Incoming>
where
    B: hyper::body::Body<Data = Bytes> + Send + 'static,
{
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", host);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let answer = line.send_request(req.body(body).unwrap());
    // Longer than any press may take, for a test that moves the clock.
    let answer = tokio::time::timeout(Duration::from_secs(150), answer).await;
    answer.expect("no answer").unwrap()
}

/// The host bridge's answer says in its `time` when it was made, to the second,
/// so two of them may differ by the clock alone. The time is read here and must
/// be now's; a mark takes its place, and every other byte stays as it came.
fn without_its_moment(body: Bytes) -> Bytes {
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    if v["bridge"].is_null() {
        return body;
    }
    let time = v["time"].as_str().expect("the bridge's time");
    let made = chrono::DateTime::parse_from_rfc3339(time).expect("a moment");
    let off = seconds_now() - made.timestamp();
    assert!((-1..=60).contains(&off), "{time} is {off} seconds off");
    let text = std::str::from_utf8(&body).unwrap();
    let member = format!(r#""time":"{time}""#);
    assert_eq!(text.matches(&member).count(), 1, "{text}");
    text.replace(&member, r#""time":"<now>""#).into()
}

/// An answer without the headers that tell the time or frame the bytes.
#[derive(Debug, PartialEq)]
pub(crate) struct Said {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, Vec<u8>)>,
    pub(crate) body: Bytes,
}

impl Said {
    pub(crate) fn of((status, headers, body): (u16, HeaderMap, Bytes)) -> Said {
        let mut headers: Vec<_> = headers
            .iter()
            // `connection` is of the one connection, not of the answer.
            .filter(|(k, _)| !["date", "content-length", "connection"].contains(&k.as_str()))
            .map(|(k, v)| (k.to_string(), v.as_bytes().to_vec()))
            .collect();
        headers.sort();
        let body = without_its_moment(body);
        Said {
            status,
            headers,
            body,
        }
    }

    /// The answer without [`APIS`], which the port says of every call.
    fn less_apis(mut self) -> Said {
        self.headers.retain(|(name, _)| name != APIS);
        self
    }

    fn is_no_call(&self) -> bool {
        let v: Value = serde_json::from_slice(&self.body).unwrap_or_default();
        let said = (&v["type"], &v["title"]);
        self.status == 404
            && said == (&json!("urn:tehas:industry:not-found"), &json!(NO_CALL))
            && self.headers.len() == 1
    }
}

pub(crate) type Ask<'a> = (&'a str, &'a str, &'a str);

/// `ask` as the program passes it on, on the socket.
pub(crate) async fn passed(
    w: &Workshop,
    ask: Ask<'_>,
    headers: &[(&str, &str)],
    body: &str,
) -> Said {
    let (method, host, path) = ask;
    let stream = UnixStream::connect(&w.socket).await.unwrap();
    let path = format!("/v1/public{path}");
    let body = Full::new(Bytes::from(body.to_owned()));
    let got = send(stream, (method, host, &path), headers, body).await;
    let (status, headers) = (got.status().as_u16(), got.headers().clone());
    Said::of((
        status,
        headers,
        got.into_body().collect().await.unwrap().to_bytes(),
    ))
}

/// `ask` on the port for the annexes and the senders. Each answer there names
/// the versions the door serves, whatever it is: looked at here, and left out.
pub(crate) async fn keyed(
    w: &Workshop,
    ask: Ask<'_>,
    headers: &[(&str, &str)],
    body: &str,
) -> Said {
    let got = at(w.annexes, ask, headers, body).await;
    let apis: Vec<_> = got.headers.iter().filter(|(k, _)| k == APIS).collect();
    assert_eq!(apis.len(), 1, "{ask:?}: {got:?}");
    let said = String::from_utf8_lossy(&apis[0].1).into_owned();
    assert!(said.starts_with("obeya="), "{ask:?}: {said}");
    got.less_apis()
}

/// `ask` at the people's address, to compare with [`keyed`].
async fn direct(w: &Workshop, ask: Ask<'_>, headers: &[(&str, &str)], body: &str) -> Said {
    at(w.addr, ask, headers, body).await.less_apis()
}

/// `ask` at the people's address, the workshop's or the program's.
async fn at(
    addr: std::net::SocketAddr,
    (method, host, path): Ask<'_>,
    headers: &[(&str, &str)],
    body: &str,
) -> Said {
    let stream = TcpStream::connect(addr).await.unwrap();
    let body = Full::new(Bytes::from(body.to_owned()));
    let got = send(stream, (method, host, path), headers, body).await;
    let (status, headers) = (got.status().as_u16(), got.headers().clone());
    Said::of((
        status,
        headers,
        got.into_body().collect().await.unwrap().to_bytes(),
    ))
}

/// Every public route of the workshop, as the public list's own generator
/// reads them from the web server's code: the line, and a call of it on the
/// site that has it.
fn public_routes() -> Vec<(String, String, &'static str, String)> {
    let list = xtask::surface::generate(&xtask::root()).expect("the surface reads");
    let routes = list.names.iter().filter_map(|l| l.strip_prefix("route "));
    let filled = |path: &str| {
        path.replace("<factory>", FACTORY)
            .replace("<n>", "9")
            .replace("<id>", "1")
            .replace("<annex>", "obeya")
            .replace("<part>", "obeya")
            .replace("<view>", "room")
            .replace("<path>", "f/notes")
    };
    routes
        .map(|line| {
            let (method, path) = line.split_once(' ').unwrap();
            let host = match path.split('/').nth(1).unwrap() {
                "host" => FACTORY_SITE,
                "api" => CHAT,
                _ => LANDING,
            };
            let path = filled(path);
            assert!(!path.contains('<'), "{line}: a placeholder this test fills");
            (line.to_owned(), method.to_owned(), host, path)
        })
        .collect()
}

/// Stands between the program and the socket and keeps what the program
/// sends.
fn tapped(to: &Path) -> (PathBuf, Arc<Mutex<Vec<u8>>>) {
    let at = to.with_file_name("tap.sock");
    let listener = UnixListener::bind(&at).unwrap();
    let kept = Arc::new(Mutex::new(Vec::new()));
    let (keeps, to) = (Arc::clone(&kept), to.to_owned());
    tokio::spawn(async move {
        while let Ok((ours, _)) = listener.accept().await {
            let theirs = UnixStream::connect(&to).await.unwrap();
            let (mut asks, mut hears) = ours.into_split();
            let (mut says, mut takes) = theirs.into_split();
            tokio::spawn(async move { tokio::io::copy(&mut says, &mut hears).await });
            let keeps = Arc::clone(&keeps);
            tokio::spawn(async move {
                let mut piece = [0; 4096];
                while let Ok(n @ 1..) = asks.read(&mut piece).await {
                    keeps.lock().unwrap().extend_from_slice(&piece[..n]);
                    if takes.write_all(&piece[..n]).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    (at, kept)
}

/// The lists are one: the public routes of the web server's table, and the
/// ones open on the socket and on the port, of which none is open on both. A
/// route is answered there to the byte as at the people's address, asked with
/// nothing, so each one's own check is met, and with Obeya's key, which takes
/// its routes past that check; one that is not there is no call. The program
/// passes on what the socket has.
#[tokio::test]
async fn every_public_route_is_passed_on_or_says_why_not() {
    let (mut w, _) = workshop().await;
    let (tap, sent) = tapped(&w.socket);
    let socket = std::mem::replace(&mut w.socket, tap);
    let program = Program::start(&w).await;
    w.socket = socket;
    let routes = public_routes();
    for (line, why) in KEPT {
        assert!(routes.iter().any(|r| r.0 == line), "{line} ({why}) is gone");
    }
    assert_eq!(routes.len(), 38, "a public route came or went");
    for (line, method, host, path) in &routes {
        let ask = (method.as_str(), *host, path.as_str());
        let kept = KEPT.iter().any(|(l, _)| l == line);
        let got = passed(&w, ask, &[], "").await;
        let door = on_the_port(path);
        assert_eq!(got.is_no_call(), kept || door, "{line}: {got:?}");
        let own = keyed(&w, ask, &[], "").await;
        assert_eq!(own.is_no_call(), !door, "{line}: on the port: {own:?}");
        if door {
            assert_eq!(own, direct(&w, ask, &[], "").await, "{line}");
            let known = direct(&w, ask, &KEY, "").await;
            assert_eq!(keyed(&w, ask, &KEY, "").await, known, "{line}: a key");
            for key in [&[][..], &KEY] {
                sent.lock().unwrap().clear();
                let through = at(program.addr, ask, key, "").await;
                assert_eq!(through.status, 404, "{line}: {through:?}");
                let said = String::from_utf8_lossy(&through.body);
                assert!(said.contains(NOT_FOR_PROGRAMS), "{line}: {said}");
                assert!(sent.lock().unwrap().is_empty(), "{line}: it went on");
            }
            continue;
        }
        sent.lock().unwrap().clear();
        let through = at(program.addr, ask, &[], "").await;
        let head = format!("{method} /v1/public{path} HTTP/1.1\r\n");
        let bytes = sent.lock().unwrap().clone();
        let went = String::from_utf8_lossy(&bytes).contains(&head);
        assert_eq!(went, !kept, "{line}: what the program sends");
        if !kept {
            let own = at(w.addr, ask, &[], "").await;
            assert_eq!(got, own, "{line}");
            assert_eq!(through, own, "{line}: through the program");
            let own = at(w.addr, ask, &KEY, "").await;
            assert_eq!(passed(&w, ask, &KEY, "").await, own, "{line}: a key");
        }
    }
    program.stop().await;
}

/// Pages, presses, the sign-in, streams, files, the relay and the socket's
/// own calls: none is reached, on any site, with a person's good session, a
/// handle of the program's, or a word that the caller is somebody. The
/// queue is among them, which millwright alone moves with no session.
#[tokio::test]
async fn nothing_that_wants_a_person_is_reached() {
    let (w, cookie) = workshop().await;
    let who = [
        ("cookie", cookie.as_str()),
        ("x-industry-person", PERSON),
        ("x-viewer", "millwright"),
        ("x-forwarded-for", "127.0.0.1"),
        ("x-industry-relay", "call"),
        ("x-industry-login", PERSON),
        ("x-forwarded-host", LANDING),
        ("x-forwarded-proto", "https"),
        ("origin", "https://industry.example.org"),
    ];
    let signed_in = at(w.addr, ("GET", LANDING, "/usage.json"), &who[..1], "").await;
    assert_eq!(signed_in.status, 200, "the session is a good one");
    let paths = [
        "/",
        "/usage.json",
        "/live",
        "/room",
        "/signin",
        "/health",
        "/factory/acme-web",
        "/factory/acme-web/milestones",
        "/factory/acme-web/releases.json",
        "/factory/acme-web/usage.json",
        "/factory/acme-web/live",
        "/f/acme-web/t/9",
        "/v/obeya/room",
        "/relay/obeya/f/notes",
        "/auth/signin",
        "/auth/signout",
        "/auth/take",
        "/auth/frame",
        "/chat/acme-web",
        "/ticket/9",
        "/acme-web/ticket/9",
        "/api/factories",
        "/api/ticket/9",
        "/api/ticket/9/act",
        "/api/acme-web/ticket/9",
        "/api/acme-web/ticket/9/act",
        "/api/acme-web/lines",
        "/api/acme-web/events",
        "/api/acme-web/queue",
        "/api/acme-web/waits",
        "/api/acme-web/say",
        "/api/acme-web/control",
        "/api//messages",
        "/api/acme-web/messages/",
        "/annex",
        "/annex/obeya",
        "//annex/obeya/serves",
        "/v1/hello",
        "/v1/public/annex/obeya/serves",
        "/plugin/room/dist/view/index.html",
    ];
    for host in [
        LANDING,
        CHAT,
        HOST_SITE,
        FACTORY_SITE,
        VIEW_SITE,
        "",
        "elsewhere.example",
    ] {
        for method in ["GET", "HEAD", "POST", "PUT", "DELETE", "OPTIONS"] {
            for path in paths {
                let got = passed(&w, (method, host, path), &who, "").await;
                assert_eq!(got.status, 404, "{method} {host}{path}: {got:?}");
                let no_call = got.is_no_call() || method == "HEAD";
                assert!(no_call, "{method} {host}{path}: {got:?}");
                let own = keyed(&w, (method, host, path), &who, "").await;
                assert_eq!(own, got, "{method} {host}{path}: on the port");
            }
        }
    }
}

/// Every road of the web sign-in, as the web server's own table has them.
fn sign_in_roads() -> Vec<String> {
    let at = xtask::root().join("crates/workshop/src/web.rs");
    let web = std::fs::read_to_string(at).unwrap();
    let (_, table) = web.split_once("fn auth_router()").expect("the table");
    let (table, _) = table.split_once("\n}").expect("its end");
    let named = table.split('"').filter(|w| w.starts_with("/auth"));
    named.map(|w| w.replace("{*rest}", "more")).collect()
}

/// A workshop with its three sockets is asked at them alone, and by none of
/// them does anybody come to the web sign-in: neither at the port, nor at the
/// program's socket, as a call of its own or as one passed on.
#[tokio::test]
async fn no_socket_has_a_road_to_the_web_sign_in() {
    let (w, _) = workshop().await;
    let roads = sign_in_roads();
    assert_eq!(roads.len(), 8, "a road came or went: {roads:?}");
    let nonce = [("cookie", "industry_nonce=made-up")];
    let sites = [LANDING, CHAT, HOST_SITE, FACTORY_SITE, VIEW_SITE, ""];
    for road in &roads {
        for method in ["GET", "HEAD", "POST", "PUT", "DELETE", "OPTIONS"] {
            for host in sites {
                let path = format!("{road}?code=good&state=made-up");
                let ask = (method, host, path.as_str());
                let mut got = vec![
                    ("the port", keyed(&w, ask, &nonce, "").await),
                    ("passed on", passed(&w, ask, &nonce, "").await),
                ];
                for own in [path.clone(), format!("/v1{path}")] {
                    let stream = UnixStream::connect(&w.socket).await.unwrap();
                    let body = Full::new(Bytes::new());
                    let said = send(stream, (method, host, &own), &nonce, body).await;
                    let (status, headers) = (said.status().as_u16(), said.headers().clone());
                    let body = said.into_body().collect().await.unwrap().to_bytes();
                    got.push(("the socket", Said::of((status, headers, body))));
                }
                for (by, said) in got {
                    // A path that is none of the socket's own calls has a kind of its own.
                    let v: Value = serde_json::from_slice(&said.body).unwrap_or_default();
                    let own = by == "the socket" && v["type"] == "urn:tehas:industry:no-such-call";
                    let none = said.is_no_call() || own || method == "HEAD";
                    assert!(
                        none && said.status == 404,
                        "{by}: {method} {host}{road}: {said:?}"
                    );
                }
            }
        }
    }
}

/// `ask` where its path is answered: on the port or on the socket.
async fn open_at(w: &Workshop, ask: Ask<'_>, headers: &[(&str, &str)], body: &str) -> Said {
    if on_the_port(ask.2) {
        keyed(w, ask, headers, body).await
    } else {
        passed(w, ask, headers, body).await
    }
}

/// Each public route is open on its own site alone and by its own method.
#[tokio::test]
async fn a_public_route_is_open_on_its_own_site_alone() {
    let (w, _) = workshop().await;
    let bearer = format!("Bearer {SENDER_KEY}");
    let with = [KEY[0], KEY[1], ("authorization", bearer.as_str())];
    let hosts = [
        LANDING,
        CHAT,
        HOST_SITE,
        FACTORY_SITE,
        VIEW_SITE,
        "",
        "elsewhere.example",
    ];
    for (method, own, path) in [
        ("GET", LANDING, "/annex/obeya/serves"),
        ("GET", FACTORY_SITE, "/host/bridge.json"),
        ("GET", FACTORY_SITE, "/host/obeya/ticket/9"),
        ("GET", CHAT, "/api/acme-web/messages/1"),
        ("POST", CHAT, "/api/acme-web/messages"),
    ] {
        for host in hosts {
            let got = open_at(&w, (method, host, path), &with, "{}").await;
            assert_eq!(
                got.is_no_call(),
                host != own,
                "{method} {host}{path}: {got:?}"
            );
        }
    }
    // A site is its whole name, in any case and at any port.
    for (own, path) in [
        (LANDING, "/annex/obeya/serves"),
        (FACTORY_SITE, "/host/bridge.json"),
        (CHAT, "/api/acme-web/messages/1"),
    ] {
        let (first, _) = own.split_once('.').unwrap();
        for (host, is_it) in [
            (own.to_uppercase(), true),
            (format!("{own}:8443"), true),
            (first.to_owned(), false),
            (format!("{first}.elsewhere.example"), false),
            (format!("{own}.elsewhere.example"), false),
            (format!("{first}.{own}"), false),
            (format!("{own}."), false),
            (format!("{own}:x"), false),
            (format!("person-1@{own}"), false),
        ] {
            let got = open_at(&w, ("GET", &host, path), &with, "").await;
            assert_eq!(!got.is_no_call(), is_it, "{host}{path}: {got:?}");
        }
    }
    for (method, host, path) in [
        ("POST", FACTORY_SITE, "/host/bridge.json"),
        ("DELETE", CHAT, "/api/acme-web/messages/1"),
        ("PUT", CHAT, "/api/acme-web/messages"),
    ] {
        let got = open_at(&w, (method, host, path), &with, "{}").await;
        assert!(got.is_no_call(), "{method} {path}: {got:?}");
    }
}

/// Every annex's door is on the port, not the first one's alone, and each
/// opens to its own key: another's, and a name with no door, are refused
/// alike.
#[tokio::test]
async fn every_annex_s_door_is_on_the_port() {
    let (w, _) = workshop().await;
    let served = json!({"factories": [FACTORY]}).to_string();
    for (name, key, want) in [
        ("obeya", KEY, 200),
        ("memo", MEMO_KEY, 200),
        ("memo", KEY, 401),
        ("obeya", MEMO_KEY, 401),
        ("nobody", MEMO_KEY, 401),
    ] {
        let path = format!("/annex/{name}/serves");
        let ask = ("GET", LANDING, path.as_str());
        let got = keyed(&w, ask, &key, "").await;
        assert_eq!(got.status, want, "{path}: {got:?}");
        assert_eq!(got.body == served, want == 200, "{path}: {got:?}");
        assert_eq!(got, direct(&w, ask, &key, "").await, "{path}");
    }
}

/// A path that climbs or hides a part is refused as at the people's address,
/// and reaches no other route.
#[tokio::test]
async fn a_path_that_is_not_plain_is_refused() {
    let (w, cookie) = workshop().await;
    let with = [KEY[0], KEY[1], ("cookie", cookie.as_str())];
    for (host, path) in [
        (LANDING, "/annex/obeya/../../usage.json"),
        (LANDING, "/annex/obeya/%2e%2e/serves"),
        (LANDING, "/annex/obeya/f%2Facme-web%2Fqueue"),
        (FACTORY_SITE, "/host/../usage.json"),
        (CHAT, "/api/../messages/1"),
        (CHAT, "/api/acme-web/messages/%2e%2e"),
    ] {
        let ask = ("GET", host, path);
        let got = open_at(&w, ask, &with, "").await;
        assert_eq!(got.status, 400, "{path}: {got:?}");
        // At the people's address the cookie would sign somebody in, whose
        // answers are marked as theirs.
        assert_eq!(got, direct(&w, ask, &KEY, "").await, "{path}");
    }
}

/// Nothing is decoded twice, and a backslash and a `;` are letters of a name:
/// none of these is a way to a route that is there.
#[tokio::test]
async fn an_odd_path_reaches_no_route() {
    let (w, _) = workshop().await;
    for rest in [
        "%252e%252e/obeya/serves",
        "..%5cobeya%5cserves",
        "..\\obeya\\serves",
        "..;/obeya/serves",
        ".%2e/obeya/serves",
        "serves%2f",
        "serves;",
        "%73erves",
    ] {
        let path = format!("/annex/obeya/{rest}");
        let ask = ("GET", LANDING, path.as_str());
        let got = keyed(&w, ask, &KEY, "").await;
        assert!(matches!(got.status, 400 | 401 | 404), "{path}: {got:?}");
        assert_eq!(got, direct(&w, ask, &KEY, "").await, "{path}");
    }
}

/// No answer of an annex's door is a page, sets a cookie or sends anybody to
/// another place, and each says that its type stands: asked with nothing, with
/// the key, and with a session.
#[tokio::test]
async fn an_annex_s_door_answers_with_data_alone() {
    let (w, cookie) = workshop().await;
    let session = frame_session(&w, &cookie, w.addr).await;
    let with = [KEY[0], KEY[1], ("x-industry-session", session.as_str())];
    let (mut good, mut streams) = (0, 0);
    for (line, method, host, path) in public_routes() {
        // A sign-out would end the session that the rest is asked with.
        if !path.starts_with("/annex/") || path.ends_with("/signout") {
            continue;
        }
        for with in [&[][..], &KEY, &with] {
            let stream = TcpStream::connect(w.annexes).await.unwrap();
            let nothing = Full::new(Bytes::new());
            let got = send(stream, (&method, host, &path), with, nothing).await;
            let h = got.headers();
            let kind = h["content-type"].to_str().unwrap();
            let kinds = ["application/json", "application/problem+json"];
            let stream = kind == "text/event-stream";
            let plain = got.status() == 404 && kind.starts_with("text/plain");
            assert!(kinds.contains(&kind) || stream || plain, "{line}: {kind}");
            let sure = h.get("x-content-type-options");
            assert_eq!(sure.unwrap(), "nosniff", "{line}: {got:?}");
            assert!(!h.contains_key("set-cookie") && !h.contains_key("location"));
            good += usize::from(got.status() == 200);
            streams += usize::from(stream);
        }
    }
    assert!(good > 3 && streams == 1, "{good} good, {streams} streams");
}

/// The senders' key, the factory it is for and the size of a body are held
/// as at the people's address, and a message that passes is kept once.
#[tokio::test]
async fn a_senders_message_meets_every_check() {
    let (w, cookie) = workshop().await;
    let bearer = format!("Bearer {SENDER_KEY}");
    let good = ("authorization", bearer.as_str());
    let post = ("POST", CHAT, "/api/acme-web/messages");
    let text = r#"{"text":"hold #9"}"#;
    let large = json!({"text": "x".repeat(BODY_MAX)}).to_string();
    for (ask, key, body, want) in [
        (post, None, text, 401),
        (post, Some(("authorization", "Bearer other")), text, 401),
        (
            ("POST", CHAT, "/api/acme-api/messages"),
            Some(good),
            text,
            403,
        ),
        (post, Some(good), "{}", 400),
        (post, Some(good), &large, 413),
    ] {
        let with: Vec<_> = key.into_iter().collect();
        let got = keyed(&w, ask, &with, body).await;
        assert_eq!(got.status, want, "{got:?}");
        assert_eq!(got, direct(&w, ask, &with, body).await, "{want}");
    }
    // A session is no sender's key.
    let person = [("cookie", cookie.as_str()), ("x-industry-person", PERSON)];
    assert_eq!(keyed(&w, post, &person, text).await.status, 401);
    let got = keyed(&w, post, &[good], text).await;
    assert_eq!(got.status, 202, "{got:?}");
    let v: Value = serde_json::from_slice(&got.body).unwrap();
    let answer = format!("/api/acme-web/messages/{}", v["id"]);
    let got = keyed(&w, ("GET", CHAT, &answer), &[good], "").await;
    assert_eq!(&got.body[..], br#"{"state":"waiting"}"#);
}

/// A cookie that comes on the port signs nobody in, also where the
/// people's address looks at who is signed in: a press made as somebody else
/// is refused there, and here there is nobody to be another than.
#[tokio::test]
async fn a_cookie_signs_nobody_in() {
    let (w, cookie) = workshop().await;
    let bearer = format!("Bearer {SENDER_KEY}");
    let with = [
        ("authorization", bearer.as_str()),
        ("cookie", cookie.as_str()),
        ("x-industry-login", "person-2"),
    ];
    let post = ("POST", CHAT, "/api/acme-web/messages");
    let text = r#"{"text":"hold #9"}"#;
    assert_eq!(at(w.addr, post, &with, text).await.status, 409);
    assert_eq!(keyed(&w, post, &with, text).await.status, 202);
}

/// The program names the person of its own calls with a handle. On a call it
/// passes on, a good one names nobody: each answer is the one without it, and
/// what wants a person stays out of reach. Two of them, and two windows, are
/// as little read, and the call for the annexes, which is for no person,
/// reads none either.
#[tokio::test]
async fn a_good_handle_names_nobody_on_a_call_that_is_passed_on() {
    const HANDLE: &str = "handle-of-person-1";
    let (w, _) = workshop().await;
    let person = w.person.clone().unwrap();
    w.people.lock().unwrap().insert(HANDLE.to_owned(), person);
    let handle = [
        ("x-industry-person", HANDLE),
        ("x-industry-viewer", "w0123456789abcdef01234567"),
    ];
    let two = [
        handle[0],
        handle[1],
        ("x-industry-person", "another"),
        ("x-industry-viewer", "w-another"),
    ];
    let own = async |path: &str, with: &[(&str, &str)]| {
        let stream = UnixStream::connect(&w.socket).await.unwrap();
        let nothing = Full::new(Bytes::new());
        let got = send(stream, ("GET", LANDING, path), with, nothing).await;
        let status = got.status().as_u16();
        (status, got.into_body().collect().await.unwrap().to_bytes())
    };
    let factories = own("/v1/factories", &handle).await;
    assert_eq!(factories.0, 200, "the handle is a good one");
    assert_eq!(own("/v1/factories", &two).await.0, 401);
    let annexes = own("/v1/annexes", &[]).await;
    assert_eq!(annexes.0, 200);
    // A call of the program's own names the person, and tells them the factory
    // they may read.
    let theirs = own("/v1/annexes", &handle).await;
    assert_eq!(theirs.0, 200);
    let told = |got: &Bytes| String::from_utf8_lossy(got).contains(FACTORY);
    assert_eq!([told(&annexes.1), told(&theirs.1)], [false, true]);
    assert_eq!(own("/v1/annexes", &two).await.0, 401);

    let bearer = format!("Bearer {SENDER_KEY}");
    let sender = ("authorization", bearer.as_str());
    for (ask, with, want) in [
        (("GET", LANDING, "/annex/obeya/who"), &KEY[..], 401),
        (
            ("GET", LANDING, "/annex/obeya/f/acme-web/tickets"),
            &KEY,
            401,
        ),
        (("GET", LANDING, "/annex/obeya/serves"), &KEY, 200),
        (("GET", LANDING, "/annex/obeya/serves"), &[], 401),
        (("GET", FACTORY_SITE, "/host/bridge.json"), &[], 200),
        (("GET", CHAT, "/api/acme-web/messages/1"), &[], 401),
        (("GET", CHAT, "/api/acme-web/queue"), &[], 404),
        (("GET", CHAT, "/api/factories"), &[], 404),
        (("GET", LANDING, "/usage.json"), &[], 404),
    ] {
        let without = open_at(&w, ask, with, "").await;
        assert_eq!(without.status, want, "{ask:?}: {without:?}");
        for named in [&handle[..], &two] {
            let with = [with, named].concat();
            assert_eq!(open_at(&w, ask, &with, "").await, without, "{ask:?}");
        }
    }
    // Said to be another's press, which is refused of somebody signed in.
    let with = [
        sender,
        handle[0],
        handle[1],
        ("x-industry-login", "person-2"),
    ];
    let post = ("POST", CHAT, "/api/acme-web/messages");
    let got = keyed(&w, post, &with, r#"{"text":"hold #9"}"#).await;
    assert_eq!(got.status, 202, "{got:?}");
}

/// The id by which the program knows a press again is its own: a call that it
/// passes on goes without it, and one that comes with it all the same is
/// answered as without.
#[tokio::test]
async fn the_id_of_a_press_does_not_go_with_a_call_that_is_passed_on() {
    let (mut w, _) = workshop().await;
    let (tap, sent) = tapped(&w.socket);
    let socket = std::mem::replace(&mut w.socket, tap);
    let program = Program::start(&w).await;
    w.socket = socket;
    let bearer = format!("Bearer {SENDER_KEY}");
    let with = [
        ("x-industry-press", "made-up-id"),
        ("x-of-the-call", "stays"),
        ("authorization", bearer.as_str()),
    ];
    let ask = ("GET", FACTORY_SITE, "/host/bridge.json");
    sent.lock().unwrap().clear();
    let got = at(program.addr, ask, &with, "").await;
    assert_eq!(got.status, 200, "{got:?}");
    let bytes = sent.lock().unwrap().clone();
    let went = String::from_utf8_lossy(&bytes).to_lowercase();
    assert!(went.contains("get /v1/public/host/bridge.json "), "{went}");
    assert!(went.contains("x-of-the-call: "), "{went}");
    assert!(went.contains("authorization: "), "{went}");
    assert!(!went.contains("x-industry-press"), "{went}");
    assert!(!went.contains("made-up-id"), "{went}");
    program.stop().await;
    let named = passed(&w, ask, &with[..1], "").await;
    assert_eq!(named, passed(&w, ask, &[], "").await);
}

/// A body that is as long as somebody holds its other end.
pub(crate) struct Pieces(pub(crate) tokio::sync::mpsc::UnboundedReceiver<Bytes>);

impl hyper::body::Body for Pieces {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        self.0.poll_recv(cx).map(|b| b.map(|b| Ok(Frame::data(b))))
    }
}

/// A body with no length is read piece by piece, and refused at the limit
/// while the rest of it was never sent.
#[tokio::test]
async fn a_body_over_the_limit_is_refused_before_its_end() {
    let (w, _) = workshop().await;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Bytes>();
    tx.send(Bytes::from(vec![b' '; BODY_MAX + 1])).unwrap();
    let body = Pieces(rx);
    let bearer = format!("Bearer {SENDER_KEY}");
    let with = [("authorization", bearer.as_str())];
    let stream = TcpStream::connect(w.annexes).await.unwrap();
    let ask = ("POST", CHAT, "/api/acme-web/messages");
    let got = tokio::time::timeout(Duration::from_secs(20), send(stream, ask, &with, body)).await;
    let got = got.expect("an answer with the body still open");
    assert_eq!(got.status(), 413);
    drop(tx);
}

/// The session of a frame of Obeya's, as its plant gets one: the page's code
/// traded at `addr` with its key.
async fn frame_session(w: &Workshop, cookie: &str, addr: std::net::SocketAddr) -> String {
    let page = frame_path(OBEYA, &challenge(VERIFIER));
    let signed = [("cookie", cookie)];
    let (status, _, page) = raw(w.addr, "GET", LANDING, &page, &signed, None).await;
    assert_eq!(status, 200);
    let code = code_in(&String::from_utf8_lossy(&page));
    let traded = json!({"code": code, "verifier": VERIFIER}).to_string();
    let take = ("POST", LANDING, "/annex/obeya/take");
    let got = at(addr, take, &KEY, &traded).await;
    assert_eq!(got.status, 200, "{got:?}");
    let v: Value = serde_json::from_slice(&got.body).unwrap();
    v["session"].as_str().unwrap().to_owned()
}

/// What a call asks after its path, its method and what the workshop could
/// not read go over whole: each answer is the people's address's own, and
/// not one that any call would get.
#[tokio::test]
async fn a_query_a_method_and_a_failure_go_over_as_they_are() {
    let (w, cookie) = workshop().await;
    let session = frame_session(&w, &cookie, w.addr).await;
    let with = [KEY[0], KEY[1], ("x-industry-session", session.as_str())];
    for (method, path, want, says) in [
        ("GET", "who?factory=acme-web", 200, "\"allowed\":true"),
        (
            "GET",
            "who?factory=acme-api",
            404,
            "not on for that factory",
        ),
        ("GET", "f/acme-web/activity?issue=9", 200, "It was next."),
        ("GET", "f/acme-web/activity?issue=8", 200, "[]"),
        ("GET", "f/acme-web/activity", 400, "not a number"),
        ("PUT", "who", 404, "Not found."),
        ("DELETE", "serves", 404, "Not found."),
        ("OPTIONS", "serves", 404, "Not found."),
        ("HEAD", "who", 404, ""),
        (
            "GET",
            "f/acme-web/activity?issue=9",
            503,
            "have not been read yet",
        ),
    ] {
        if want == 503 {
            *w.app.board().activity.lock().unwrap() = Default::default();
        }
        let path = format!("/annex/obeya/{path}");
        let ask = (method, LANDING, path.as_str());
        let got = keyed(&w, ask, &with, "").await;
        let body = String::from_utf8_lossy(&got.body);
        assert_eq!(got.status, want, "{method} {path}: {body}");
        assert!(body.contains(says), "{method} {path}: {body}");
        assert_eq!(got, direct(&w, ask, &with, "").await, "{method} {path}");
    }
}

/// A whole visit of an annex on its port: the code of its frame is
/// traded by its key, its calls carry its session, and its stream comes
/// event by event while it stays open.
#[tokio::test]
async fn an_annex_s_stream_comes_event_by_event() {
    let (w, cookie) = workshop().await;
    let session = frame_session(&w, &cookie, w.annexes).await;
    let with = [KEY[0], KEY[1], ("x-industry-session", session.as_str())];
    let who = at(w.annexes, ("GET", LANDING, "/annex/obeya/who"), &with, "").await;
    let whose = br#"{"account":"7","code_host":"github.com","login":"person-1"}"#;
    assert_eq!(&who.body[..], whose);

    let events = format!("/annex/obeya/f/{FACTORY}/events");
    let stream = TcpStream::connect(w.annexes).await.unwrap();
    let nothing = Full::new(Bytes::new());
    let got = send(stream, ("GET", LANDING, &events), &with, nothing);
    let got = tokio::time::timeout(Duration::from_secs(20), got).await;
    let got = got.expect("the head while the stream is open");
    assert_eq!(got.status(), 200);
    assert_eq!(got.headers()["content-type"], "text/event-stream");
    let mut body = got.into_body();
    assert!(piece(&mut body).await.starts_with("event: queue\n"));
    w.app.refilled(
        FACTORY,
        workshop_sync::milestones::Refilled {
            release: "0.11 Kirkas Kettu".into(),
            tickets: vec![9],
        },
    );
    // Hints of what else changed come on the same stream.
    while !piece(&mut body).await.starts_with("event: refill\n") {}
}

/// How many connections the port keeps for those with no good key yet, one
/// annex, its event streams, all the annexes, and how many calls one sender and
/// all of them may have open, in a process of 1024 descriptors as a test is.
const NEW: usize = 32;
const ONE_ANNEX: usize = 128;
const STREAMS: usize = 96;
const ANNEXES: usize = 256;
const ONE_SENDER: usize = 8;
const SENDERS: usize = 16;

/// The head of a call on the port, which a body of nine bytes follows when it
/// is a POST.
fn head((method, host, path): (&str, &str, &str), headers: &[(&str, &str)]) -> String {
    let mut head = format!("{method} {path} HTTP/1.1\r\nhost: {host}\r\n");
    for (name, value) in headers {
        head += &format!("{name}: {value}\r\n");
    }
    if method == "POST" {
        head += "content-type: application/json\r\ncontent-length: 9\r\n";
    }
    head + "\r\n"
}

/// What an annex, or a sender, asks that is answered with a good key alone.
fn serves(key: &[(&str, &str); 2]) -> String {
    head(
        ("GET", LANDING, &format!("/annex/{}/serves", key[0].1)),
        key,
    )
}

fn message() -> String {
    message_by(SENDER_KEY)
}

/// [`message`] with the key of another sender, say.
fn message_by(key: &str) -> String {
    let path = format!("/api/{FACTORY}/messages/nobody-sent-it");
    let bearer = format!("Bearer {key}");
    head(("GET", CHAT, &path), &[("authorization", &bearer)])
}

/// A message of the sender with `key` whose body does not come to its end.
async fn open_message(w: &Workshop, key: &str) -> TcpStream {
    let path = format!("/api/{FACTORY}/messages");
    let bearer = format!("Bearer {key}");
    let call = head(("POST", CHAT, &path), &[("authorization", &bearer)]) + "{";
    let mut stream = TcpStream::connect(w.annexes).await.unwrap();
    stream.write_all(call.as_bytes()).await.unwrap();
    stream
}

/// Asks `call` until it is answered with `status`.
async fn until_answered(w: &Workshop, call: &str, status: u16) {
    let answered = async {
        while called(w, call).await.0 != Some(status) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let answered = tokio::time::timeout(Duration::from_secs(20), answered).await;
    answered.unwrap_or_else(|_| panic!("never answered {status}: {call}"));
}

/// The status of the next answer on `stream`, whose body comes with it, or
/// None when it is closed. Each names the versions the door serves.
async fn status(stream: &mut TcpStream) -> Option<u16> {
    let mut said = vec![0; 8192];
    let some = tokio::time::timeout(Duration::from_secs(20), stream.read(&mut said)).await;
    let some = some.expect("no answer").unwrap_or(0);
    let said = String::from_utf8_lossy(&said[..some]).into_owned();
    let status = said.strip_prefix("HTTP/1.1 ")?.get(..3)?.parse().ok();
    assert!(said.contains(&format!("\r\n{APIS}: ")), "{said}");
    status
}

/// The status of `call`, asked on a connection of its own, and that.
async fn called(w: &Workshop, call: &str) -> (Option<u16>, TcpStream) {
    let mut stream = TcpStream::connect(w.annexes).await.unwrap();
    // One that is closed again hears nothing.
    let _ = stream.write_all(call.as_bytes()).await;
    (status(&mut stream).await, stream)
}

/// A call of the annex with `key` whose body does not come to its end, on a
/// connection that has its place.
async fn unfinished(w: &Workshop, key: &[(&str, &str); 2]) -> TcpStream {
    let mut stream = TcpStream::connect(w.annexes).await.unwrap();
    stream.write_all(serves(key).as_bytes()).await.unwrap();
    assert_eq!(status(&mut stream).await, Some(200));
    let path = format!("/annex/{}/take", key[0].1);
    let call = head(("POST", LANDING, &path), key) + "{";
    stream.write_all(call.as_bytes()).await.unwrap();
    stream
}

/// An annex has its places and all of them theirs, whatever they send, and the
/// senders have their own, of which one sender leaves some for the next. Of an
/// annex's, its event streams leave some for its other calls. An annex's place
/// is free once its call and its connection end.
#[tokio::test]
async fn no_annex_takes_the_places_of_others() {
    let (w, cookie) = workshop().await;
    let mut memo = Vec::new();
    for _ in 0..ONE_ANNEX {
        memo.push(unfinished(&w, &MEMO_KEY).await);
    }
    assert_eq!(called(&w, &serves(&MEMO_KEY)).await.0, Some(503));
    assert_eq!(called(&w, &serves(&KEY)).await.0, Some(200));
    assert_eq!(called(&w, &message()).await.0, Some(404));

    let session = frame_session(&w, &cookie, w.addr).await;
    let with = [KEY[0], KEY[1], ("x-industry-session", session.as_str())];
    let events = format!("/annex/obeya/f/{FACTORY}/events");
    let mut obeya = Vec::new();
    let events = head(("GET", LANDING, &events), &with);
    for _ in 0..STREAMS {
        let (said, stream) = called(&w, &events).await;
        assert_eq!(said, Some(200), "{}", obeya.len());
        obeya.push(stream);
    }
    let stream = TcpStream::connect(w.annexes).await.unwrap();
    let nothing = Full::new(Bytes::new());
    let path = format!("/annex/obeya/f/{FACTORY}/events");
    let got = send(stream, ("GET", LANDING, &path), &with, nothing).await;
    assert_eq!(got.status(), 503);
    let said = got.into_body().collect().await.unwrap().to_bytes();
    let said = String::from_utf8(said.to_vec()).unwrap();
    assert!(said.contains("Too many of your event streams"), "{said}");
    for _ in ONE_ANNEX + STREAMS..ANNEXES {
        let (said, stream) = called(&w, &serves(&KEY)).await;
        assert_eq!(said, Some(200), "{}", obeya.len());
        obeya.push(stream);
    }
    assert_eq!(called(&w, &serves(&KEY)).await.0, Some(503));
    let mut senders = Vec::new();
    for key in [SENDER_KEY, OTHERS_KEY] {
        assert_eq!(called(&w, &message_by(key)).await.0, Some(404), "{key}");
        for _ in 0..ONE_SENDER {
            senders.push(open_message(&w, key).await);
        }
        until_answered(&w, &message_by(key), 503).await;
    }
    assert_eq!(senders.len(), SENDERS);
    drop(senders);
    drop(obeya.pop());
    until_answered(&w, &message(), 404).await;
    until_answered(&w, &serves(&KEY), 200).await;
    assert_eq!(memo.len(), ONE_ANNEX);
}

/// A sender with no call open is answered, whoever used the connection before
/// and however many calls the senders had: each closes after its answer and
/// holds no place from then on.
#[tokio::test]
async fn a_sender_with_no_call_open_is_answered() {
    let (w, _) = workshop().await;
    // The connections of an annex that rest, as Caddy keeps them.
    let mut rest = Vec::new();
    for n in 0..SENDERS * 2 {
        let (said, stream) = called(&w, &serves(&KEY)).await;
        assert_eq!(said, Some(200), "{n}");
        rest.push(stream);
    }
    for (n, stream) in rest.iter_mut().enumerate() {
        let key = [SENDER_KEY, OTHERS_KEY][n % 2];
        stream.write_all(message_by(key).as_bytes()).await.unwrap();
        let mut said = String::new();
        let all = stream.read_to_string(&mut said);
        let all = tokio::time::timeout(Duration::from_secs(20), all).await;
        all.expect("it stays open").unwrap();
        assert!(said.starts_with("HTTP/1.1 404 "), "{n}: {said}");
        assert!(said.contains("\r\nconnection: close\r\n"), "{n}: {said}");
    }
    // The first call of one is as good as the last.
    for n in 0..SENDERS * 2 {
        assert_eq!(called(&w, &message()).await.0, Some(404), "{n}");
    }
}

/// A body of which nothing comes for half a minute is one that cannot be read,
/// and its call ends.
#[tokio::test]
async fn a_body_that_stops_coming_ends_the_call() {
    let (w, _) = workshop().await;
    let from = std::time::Instant::now();
    let mut stream = unfinished(&w, &MEMO_KEY).await;
    let mut said = [0; 12];
    let limit = Duration::from_secs(60);
    let first = tokio::time::timeout(limit, stream.read_exact(&mut said)).await;
    first.expect("it is waited for").unwrap();
    assert_eq!(&said, b"HTTP/1.1 400");
    assert!(from.elapsed().as_secs() >= 30, "{:?}", from.elapsed());
}

/// Connections that say nothing, and those whose head never ends, make no room
/// scarce for a call with a good key; nor is one that had an annex's call
/// closed for them while it rests.
#[tokio::test]
async fn those_with_no_key_shut_nobody_out() {
    let (w, _) = workshop().await;
    let mut rests = Vec::new();
    for call in [serves(&KEY), serves(&MEMO_KEY)] {
        let (said, stream) = called(&w, &call).await;
        assert_eq!(said, Some(200));
        rests.push((call, said, stream));
    }
    let mut others = Vec::new();
    for n in 0..NEW * 6 {
        let mut other = TcpStream::connect(w.annexes).await.unwrap();
        if n % 2 == 0 {
            let some = b"GET / HTTP/1.1\r\nhost: x\r\nx-long: ";
            other.write_all(some).await.unwrap();
        }
        // Those that are open still go on.
        for other in others.iter_mut().rev().step_by(2) {
            let _ = TcpStream::try_write(other, b"a");
        }
        others.push(other);
        if n % 8 == 0 {
            assert_eq!(called(&w, &serves(&KEY)).await.0, Some(200), "{n}");
            assert_eq!(called(&w, &message()).await.0, Some(404), "{n}");
        }
    }
    for (call, was, mut stream) in rests {
        stream.write_all(call.as_bytes()).await.unwrap();
        assert_eq!(status(&mut stream).await, was);
    }
}

/// A call with a wrong key, or for what the port has not, takes no place of
/// the annexes or the senders, however many there are.
#[tokio::test]
async fn a_wrong_key_takes_no_place() {
    let (w, _) = workshop().await;
    let wrong = [KEY[0], ("x-industry-annex-key", "wrong")];
    let of_another = [MEMO_KEY[0], KEY[1]];
    let (first, _) = LANDING.split_once('.').unwrap();
    let elsewhere = format!("{first}.example.net");
    let mut kept = Vec::new();
    for n in 0..ANNEXES + SENDERS + NEW {
        let call = match n % 5 {
            0 => serves(&wrong),
            1 => serves(&of_another),
            2 => message().replace("Bearer sender", "Bearer no-sender"),
            3 => head(("GET", LANDING, "/annex/nobody/serves"), &KEY),
            // A good key, at a site the workshop has not.
            _ => serves(&KEY).replace(LANDING, &elsewhere),
        };
        let (said, stream) = called(&w, &call).await;
        assert_eq!(said, Some(if n % 5 == 4 { 404 } else { 401 }), "{n}");
        kept.push(stream);
    }
    let mut obeya = Vec::new();
    for n in 0..ONE_ANNEX {
        let (said, stream) = called(&w, &serves(&KEY)).await;
        assert_eq!(said, Some(200), "{n}");
        obeya.push(stream);
    }
}

/// Many calls at once, each on a connection of its own as Caddy opens them,
/// are all answered.
#[tokio::test]
async fn many_calls_at_once_are_all_answered() {
    let (w, _) = workshop().await;
    let mut calls = tokio::task::JoinSet::new();
    for n in 0..200 {
        let (at, call) = (w.annexes, serves(if n % 2 == 0 { &KEY } else { &MEMO_KEY }));
        calls.spawn(async move {
            let mut stream = TcpStream::connect(at).await.unwrap();
            let _ = stream.write_all(call.as_bytes()).await;
            (status(&mut stream).await, stream)
        });
    }
    let said = calls.join_all().await;
    let good = said.iter().filter(|(said, _)| *said == Some(200)).count();
    assert_eq!(good, 200);
}

/// The port as the workshop serves it takes nobody from here, who is on
/// loopback and no root, not with a good key, and not where the bridge is
/// said to be there.
#[tokio::test]
async fn a_good_key_does_not_let_a_stranger_in() {
    let (w, _) = workshop().await;
    for bridge in [
        None,
        Some([192, 0, 2, 1].into()),
        Some([127, 0, 0, 1].into()),
    ] {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let app = Arc::clone(&w.app);
        tokio::spawn(serve_annexes(app, AnnexSocket { listener }, bridge));
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let mut said = [0; 12];
        let limit = Duration::from_secs(20);
        let first = tokio::time::timeout(limit, stream.read_exact(&mut said)).await;
        first.expect("it waits for a call").unwrap();
        assert_eq!(&said, b"HTTP/1.1 403", "{bridge:?}");
        let [(annex, name), (header, key)] = KEY;
        let ask = format!(
            "GET /annex/obeya/serves HTTP/1.1\r\nhost: {LANDING}\r\n{annex}: {name}\r\n{header}: {key}\r\n\r\n"
        );
        let mut stream = TcpStream::connect(addr).await.unwrap();
        // It may be closed already.
        let _ = stream.write_all(ask.as_bytes()).await;
        let mut said = Vec::new();
        let _ = tokio::time::timeout(limit, stream.read_to_end(&mut said)).await;
        let said = String::from_utf8_lossy(&said).into_owned();
        assert!(!said.contains(" 200 ") && !said.contains(FACTORY), "{said}");
    }
}

/// The next piece of an open answer.
async fn piece(body: &mut Incoming) -> String {
    let next = tokio::time::timeout(Duration::from_secs(20), body.frame()).await;
    let next = next.expect("a piece while the answer is open");
    let data = next
        .expect("the answer ended")
        .unwrap()
        .into_data()
        .unwrap();
    String::from_utf8(data.to_vec()).unwrap()
}
