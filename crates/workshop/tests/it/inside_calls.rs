//! The calls of the program's socket, held to the client that asks them:
//! each call the pinned Interface's client can make is answered by the
//! router or stands on [`NOT_SERVED`] with its ticket, never both, and the
//! router has no call that the client does not make, but for those on
//! [`AHEAD`].
//!
//! What the client asks is read off a socket it calls, not off a list, and
//! whether a call is answered is asked of the router itself.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Method;
use interface_inside::{Ask, CALLS, Call, Inside, PersonHandle, PublicRequest, Relay};
use interface_model::people::Secret;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

use crate::doors::send;
use crate::inside::{FACTORY_SITE, PERSON, Workshop};
use crate::inside_reads::{READER, rig_with};
use crate::inside_recorded::{Recorded, as_recorded};
use crate::inside_routes::Got;
use crate::support::FACTORY;

/// The Interface's tag that [`every_call`] was written from. When the pin
/// moves, look which calls its client has gained or lost, and bring
/// `every_call` and [`NOT_SERVED`] up to it with this.
const CLIENT: &str = "v2.4.0-alpha.1";

/// The calls of the client that the router does not answer yet, by the
/// client's name of each, and the ticket each waits for.
const NOT_SERVED: &[(&str, &str)] = &[];

/// The lines of the router that the pinned client does not ask yet, each with
/// the ticket it was made for. The pin that brings the client's functions
/// takes them off, and puts the functions into [`every_call`].
const AHEAD: &[(&str, &str, &str)] = &[
    // No call: it is refused in the form of the relay's.
    ("ANY", "/v1/relay/", "tehas-app/tehas-interface#141"),
];

/// What the router says of a path or a method it does not have.
const NO_CALL: &str = "urn:tehas:industry:no-such-call";

const HANDLE: &str = "handle-made-up";
const WINDOW: &str = "w0123456789abcdef01234567";

/// One call as the client sent it.
#[derive(Clone, Debug)]
struct Asked {
    /// The client's name of it, its number first.
    name: &'static str,
    method: String,
    /// The path, without a query.
    path: String,
    host: String,
}

/// Every function of the client that makes a call, run once.
async fn every_call() -> Vec<Asked> {
    let dir = testing::TestDir::new("calls");
    let (socket, heads) = hearing(dir.path());
    let i = Inside::new(&socket);
    let call = Call::none()
        .person(PersonHandle::new(HANDLE))
        .window(WINDOW);
    let (f, c) = (FACTORY, &call);
    let site = "https://industry.example.org";
    let (word, sum) = (Secret::new("made-up"), Secret::new("s".repeat(43)));
    let json = || Bytes::from_static(b"{}");
    let relayed = Relay {
        annex: "obeya",
        path: "f/notes",
        query: None,
        factory: Some(f),
        framed: None,
        ask: Ask::Read,
    };
    let mut all = Vec::new();
    // The answer is a 404 of nothing and does not matter here.
    macro_rules! asks {
        ($($name:literal => $made:expr;)*) => {$(
            let _ = $made.await;
            all.push(heard($name, &heads));
        )*};
    }
    asks! {
        "1 hello" => i.hello(c);
        "2 status" => i.status(c);
        "3 usage" => i.usage(c);
        "4 live" => i.live(Some(f), None, c);
        "5 known" => i.known(c);
        "6 activity" => i.activity(c);
        "8 line" => i.line(c);
        "9 factories" => i.factories(c);
        "10 milestones" => i.milestones(f, c);
        "11 releases" => i.releases(f, c);
        "12 ticket" => i.ticket(f, 9, c);
        "13 ticket events" => i.ticket_events(f, 9, None, c);
        "14 lines" => i.lines(f, None, c);
        "15 events" => i.events(f, None, None, c);
        "16 queue" => i.queue(f, c);
        "17 waits" => i.waits(f, c);
        "18 milestone press" => i.press_milestone(f, json(), c);
        "20 ticket act" => i.act_on_ticket(f, 9, json(), c);
        "21 say" => i.say(f, json(), c);
        "22 wait press" => i.press_wait(f, json(), c);
        "23 queue move" => i.move_queue(f, json(), c);
        "24 control" => i.take_control(f, c);
        "25 people link" => i.sign_in_link("github.com", site, &word, c);
        "26 people exchange" => i.exchange(site, &word, c);
        "27 people reads" => i.reads(f, c);
        "28 people sign-out" => i.sign_out(c);
        "29 people frame" => i.frame_code(site, &sum, c);
        "30 annexes" => i.annexes(c);
        "32 public" => i.public(PublicRequest::new(Method::GET, FACTORY_SITE, "/host/bridge.json"));
        "33 relay" => i.relay(relayed, c);
        "34 held" => i.held(f, c);
    }
    all
}

/// A socket in `dir` that answers every call with a 404 of nothing, and the
/// heads of the requests it got.
fn hearing(dir: &Path) -> (PathBuf, Arc<Mutex<Vec<String>>>) {
    let at = dir.join("hearing.sock");
    let listener = UnixListener::bind(&at).unwrap();
    let heads: Arc<Mutex<Vec<String>>> = Arc::default();
    let kept = Arc::clone(&heads);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                match stream.read_u8().await {
                    Ok(b) => head.push(b),
                    Err(_) => break,
                }
            }
            kept.lock().unwrap().push(String::from_utf8(head).unwrap());
            let none = b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
            let _ = stream.write_all(none).await;
        }
    });
    (at, heads)
}

/// The one request the call `name` sent.
fn heard(name: &'static str, heads: &Mutex<Vec<String>>) -> Asked {
    let heads = std::mem::take(&mut *heads.lock().unwrap());
    let [head] = heads.as_slice() else {
        panic!("{name}: one request, not {heads:?}");
    };
    let mut lines = head.lines();
    let mut first = lines.next().unwrap().split(' ');
    let method = first.next().unwrap().to_owned();
    let target = first.next().unwrap();
    let host = lines
        .filter_map(|l| l.split_once(": "))
        .find(|(k, _)| k.eq_ignore_ascii_case("host"))
        .map_or("ui.sock", |(_, v)| v);
    Asked {
        name,
        method,
        path: target.split('?').next().unwrap().to_owned(),
        host: host.to_owned(),
    }
}

/// Whether the router has the call: any answer but the two it gives for a
/// call that there is not.
async fn is_answered(socket: &Path, a: &Asked) -> bool {
    let stream = UnixStream::connect(socket).await.unwrap();
    let headers = [("x-industry-person", HANDLE), ("x-industry-viewer", WINDOW)];
    let ask = (a.method.as_str(), a.host.as_str(), a.path.as_str());
    let got = send(stream, ask, &headers, Full::default()).await;
    // A stream has no end to read to.
    if ![404, 405].contains(&got.status().as_u16()) {
        return true;
    }
    let body = got.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    body["type"] != NO_CALL
}

/// How the router begins, and what stands in it beside its calls. Read as it
/// is, so that no router is joined to it where [`routes`] does not look.
const HEAD: &str = "\nfn router(state: Arc<Inside>) -> Router {\n    Router::new()";
const NO_CALLS: [&str; 3] = [
    "fallback(no_such_call)",
    "method_not_allowed_fallback(no_such_method)",
    "with_state(state)",
];

/// The router's own lines, as method and pattern; `ANY` is every method. A
/// call added in another form is one this cannot read, and says so.
pub(crate) fn routes() -> Vec<(String, String)> {
    let source = include_str!("../../src/inside/mod.rs");
    let from = source.find("\nfn router(").expect("the router");
    let router = &source[from..];
    let router = &router[..router.find("\n}").unwrap()];
    let mut all = Vec::new();
    let mut parts = router.split("\n        .");
    assert_eq!(parts.next(), Some(HEAD), "how the router begins");
    for part in parts {
        if NO_CALLS.contains(&part) {
            continue;
        }
        let read = part
            .strip_prefix("route(")
            .and_then(|r| r.trim_start().strip_prefix('"'))
            .and_then(|r| r.split_once('"'));
        let Some((path, answers)) = read else {
            panic!("this test reads no such line of the router: {part}");
        };
        let mut methods = 0;
        for before in answers.split('(').rev().skip(1) {
            let word = before.rsplit([')', '.', ',']).next().unwrap().trim();
            // What makes the handler, and no method.
            if word == "board::of" {
                continue;
            }
            assert!(
                ["get", "post", "put", "patch", "delete", "any"].contains(&word),
                "{path}: this test knows no `{word}`"
            );
            all.push((word.to_uppercase(), path.to_owned()));
            methods += 1;
        }
        assert!(methods > 0, "{path}: a line with no method");
    }
    all
}

/// The socket answers by the one router that [`routes`] reads, and by nothing
/// joined to it: a call added beside it would be held to no law.
#[test]
fn the_socket_has_the_one_router_that_is_read() {
    let source = include_str!("../../src/inside/mod.rs");
    assert_eq!(source.matches("Router::").count(), 1, "one router is made");
    let served = "    axum::serve(listener, router(state)).await\n}\n";
    assert_eq!(source.matches("axum::serve").count(), 1);
    assert!(source.contains(served), "it is served as it is");
}

/// Each `GET` that the router has is answered as it was recorded, whole, to somebody
/// who may read the factory and gives it work, and to nobody: a call that comes is told
/// here until it has a recording. Of a stream that is its first event. `hello` is left
/// out, which says the version of industry and the address of this run (`inside.rs`
/// holds it), and so are the lines for every method, whose public addresses
/// `route_snapshots.rs` records.
#[tokio::test]
async fn every_read_of_the_socket_is_recorded() {
    let gives = [PERSON.to_owned()].into();
    let r = rig_with(Workshop::read().await, false, true, gives).await;
    let mut all = Recorded::default();
    for (method, pattern) in routes() {
        if method != "GET" || pattern == "/v1/hello" {
            continue;
        }
        let path = pattern.replace("{f}", FACTORY).replace("{n}", "9");
        assert!(!path.contains('{'), "this test fills no such path: {path}");
        for who in [READER, "nobody"] {
            let person = ("x-industry-person", READER);
            let with = [("x-industry-viewer", WINDOW), person];
            let with = &with[..if who == READER { 2 } else { 1 }];
            let stream = UnixStream::connect(&r.w.socket).await.unwrap();
            let none = Full::new(Bytes::new());
            let got = send(stream, ("GET", "ui.sock", &path), with, none).await;
            let got = first_of(got).await;
            // A refusal that was recorded would say nothing of the call.
            assert!(who != READER || got.status == 200, "{path}: {got:?}");
            all.keep(format!("{who} GET {path}"), as_recorded(&got));
        }
    }
    all.is("each_read_of_the_socket");
}

/// The answer `got`, of a stream its first event, without what is of the connection
/// alone. The mark of a reading of the rights is made anew at each start.
async fn first_of(got: hyper::Response<hyper::body::Incoming>) -> Got {
    let status = got.status().as_u16();
    let of_the_connection = ["connection", "content-length", "date"];
    let headers = got.headers().iter();
    let headers = headers.filter(|(name, _)| !of_the_connection.contains(&name.as_str()));
    let headers = headers.map(|(name, value)| {
        let value = value.to_str().unwrap();
        let value = match name.as_str() {
            "x-industry-seen" => format!("{} <rights>", value.split_once(' ').unwrap().0),
            _ => value.to_owned(),
        };
        (name.to_string(), value)
    });
    let mut headers: Vec<_> = headers.collect();
    headers.sort();
    let is_stream = headers.iter().any(|(_, v)| v == "text/event-stream");
    let mut body = got.into_body();
    let mut said = Vec::new();
    while let Some(frame) = body.frame().await {
        said.extend(frame.unwrap().into_data().unwrap_or_default());
        if is_stream && said.windows(2).any(|w| w == b"\n\n") {
            break;
        }
    }
    let mut body = String::from_utf8(said).unwrap();
    if is_stream {
        body.truncate(body.find("\n\n").unwrap());
    }
    Got {
        status,
        headers,
        body,
    }
}

/// Whether the line `(method, pattern)` of the router is the one of `a`.
fn is_of((method, pattern): &(String, String), a: &Asked) -> bool {
    let (mut want, mut path) = (pattern.split('/'), a.path.split('/'));
    let same = loop {
        match (want.next(), path.next()) {
            (None, None) => break true,
            (Some(w), Some(_)) if w.starts_with("{*") => break true,
            (Some(w), Some(p)) if w == p || w.starts_with('{') => {}
            _ => break false,
        }
    };
    same && (method == "ANY" || *method == a.method)
}

/// What is wrong between the client's calls, each with whether the router
/// answers it, the router's lines, the calls named as not served and the lines
/// named as ahead of the client.
fn wrong(
    calls: &[(Asked, bool)],
    routes: &[(String, String)],
    not_served: &[(&str, &str)],
    ahead: &[(&str, &str, &str)],
) -> Vec<String> {
    let mut out = Vec::new();
    for (a, answered) in calls {
        let named = not_served.iter().any(|(name, _)| *name == a.name);
        match (answered, named) {
            (true, true) => out.push(format!("{}: answered, and named as not served", a.name)),
            (false, false) => out.push(format!("{}: neither answered nor named", a.name)),
            _ => {}
        }
        if *answered && !routes.iter().any(|r| is_of(r, a)) {
            out.push(format!("{}: answered by no line that was read", a.name));
        }
    }
    for (name, ticket) in not_served {
        if !calls.iter().any(|(a, _)| a.name == *name) {
            out.push(format!("{name}: named, and no call of the client"));
        }
        if !is_ticket(ticket) {
            out.push(format!("{name}: named without its ticket"));
        }
    }
    for r in routes {
        let asked = calls.iter().any(|(a, _)| is_of(r, a));
        let named = ahead.iter().any(|(m, p, _)| (*m, *p) == (&r.0, &r.1));
        match (asked, named) {
            (false, false) => out.push(format!("{} {}: the client never asks it", r.0, r.1)),
            (true, true) => out.push(format!("{} {}: asked, and named as ahead", r.0, r.1)),
            _ => {}
        }
    }
    for (method, path, ticket) in ahead {
        if !routes.iter().any(|r| (&*r.0, &*r.1) == (*method, *path)) {
            out.push(format!("{method} {path}: named as ahead, and no line"));
        }
        if !is_ticket(ticket) {
            out.push(format!("{method} {path}: named without its ticket"));
        }
    }
    out
}

fn is_ticket(name: &str) -> bool {
    let number = name
        .strip_prefix("tehas-app/")
        .and_then(|t| t.split_once('#'))
        .map(|(_, n)| n);
    number.is_some_and(|n| n.parse::<u64>().is_ok())
}

#[tokio::test]
async fn every_call_of_the_client_is_answered_or_named() {
    let (w, _) = Workshop::read().await;
    let person = w.person.clone().unwrap();
    w.people.lock().unwrap().insert(HANDLE.to_owned(), person);
    let mut calls = Vec::new();
    for a in every_call().await {
        let answered = is_answered(&w.socket, &a).await;
        calls.push((a, answered));
    }
    let number = |name: &str| name.split(' ').next().unwrap().parse::<u8>().unwrap();
    let asked: Vec<_> = calls.iter().map(|(a, _)| number(a.name)).collect();
    let mut all: Vec<_> = CALLS.iter().map(|call| call.number).collect();
    all.dedup();
    assert_eq!(asked, all, "the numbers of the client's own list");
    let wrong = wrong(&calls, &routes(), NOT_SERVED, AHEAD);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A path of the router asked with a method it has not is told which it has,
/// and a path that is none is told so. Neither reads as a thing that is not
/// there.
#[tokio::test]
async fn a_call_that_is_not_there_says_so() {
    let (w, _) = Workshop::read().await;
    let ask = async |method: &str, path: &str| {
        let (status, headers, body) = w.call_with_headers(method, path).await;
        let allow = headers.get("allow").map(|v| v.to_str().unwrap());
        let mut allow: Vec<_> = allow.into_iter().flat_map(|a| a.split(',')).collect();
        allow.sort_unstable();
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        (status, allow.join(" "), body)
    };
    let said =
        |status: u16, title: &str| json!({"type": NO_CALL, "title": title, "status": status});
    let mut paths: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (method, path) in routes() {
        let has = paths.entry(path).or_default();
        // Who may ask with GET may ask for the head alone.
        has.extend((method == "GET").then(|| "HEAD".to_owned()));
        has.push(method);
    }
    let mut asked = 0;
    for (pattern, mut has) in paths {
        // The public addresses take their methods themselves.
        if has == ["ANY"] {
            continue;
        }
        has.sort_unstable();
        let path = pattern.replace("{f}", FACTORY).replace("{n}", "9");
        for method in ["DELETE", "GET", "OPTIONS", "PATCH", "POST", "PUT"] {
            if has.iter().any(|m| m == method) {
                continue;
            }
            let want = said(405, "This call has no such method.");
            assert_eq!(
                ask(method, &path).await,
                (405, has.join(" "), want),
                "{method} {path}"
            );
            asked += 1;
        }
    }
    assert!(asked > 0, "no path was asked");
    for path in ["/", "/v1", "/v1/no-such", "/v1/f/acme-web", "/v1/status/"] {
        for method in ["GET", "POST"] {
            let want = (404, String::new(), said(404, "There is no such call."));
            assert_eq!(ask(method, path).await, want, "{method} {path}");
        }
    }
}

/// The pin and [`every_call`] move together.
#[test]
fn the_calls_are_those_of_the_pinned_client() {
    let manifest = std::fs::read_to_string(xtask::root().join("Cargo.toml")).unwrap();
    let pin = manifest
        .lines()
        .find(|l| l.starts_with("interface-inside "))
        .expect("the client's line");
    let tag = format!("tag = \"{CLIENT}\"");
    assert!(pin.contains(&tag), "every_call is of {CLIENT}: {pin}");
}

/// Each way in which the lists can part is told, by the call's name.
#[test]
fn a_call_on_neither_list_or_on_both_is_told() {
    let call = |name, method: &str, path: &str| Asked {
        name,
        method: method.to_owned(),
        path: path.to_owned(),
        host: "ui.sock".to_owned(),
    };
    let line = |method: &str, path: &str| (method.to_owned(), path.to_owned());
    let read = call("16 queue", "GET", "/v1/f/acme-web/queue");
    let press = call("23 move", "POST", "/v1/f/acme-web/queue");
    let ticket = "tehas-app/tehas-interface#115";
    let calls = [(read.clone(), true), (press.clone(), false)];
    let get = [line("GET", "/v1/f/{f}/queue")];
    let named = [("23 move", ticket)];
    let none: [&str; 0] = [];
    assert_eq!(wrong(&calls, &get, &named, &[]), none);

    assert_eq!(
        wrong(&calls, &get, &[], &[]),
        ["23 move: neither answered nor named"]
    );
    assert_eq!(
        wrong(&calls, &get, &[("23 move", "later")], &[]),
        ["23 move: named without its ticket"]
    );
    let gone = [("23 move", ticket), ("99 gone", ticket)];
    assert_eq!(
        wrong(&calls, &get, &gone, &[]),
        ["99 gone: named, and no call of the client"]
    );
    let both = [
        line("GET", "/v1/f/{f}/queue"),
        line("POST", "/v1/f/{f}/queue"),
    ];
    assert_eq!(
        wrong(&calls, &both, &named, &[]),
        Vec::<String>::new(),
        "a line is held to the client; whether it answers, the router says"
    );
    let served = [(read.clone(), true), (press, true)];
    assert_eq!(
        wrong(&served, &both, &named, &[]),
        ["23 move: answered, and named as not served"]
    );
    assert_eq!(
        wrong(&[(read.clone(), true)], &both, &[], &[]),
        ["POST /v1/f/{f}/queue: the client never asks it"]
    );
    let both_ahead = [("POST", "/v1/f/{f}/queue", ticket)];
    assert_eq!(
        wrong(&[(read.clone(), true)], &both, &[], &both_ahead),
        none
    );
    assert_eq!(
        wrong(&served, &both, &[], &both_ahead),
        ["POST /v1/f/{f}/queue: asked, and named as ahead"]
    );
    assert_eq!(
        wrong(
            &[(read, true)],
            &get,
            &[],
            &[("POST", "/v1/f/{f}/queue", "later")]
        ),
        [
            "POST /v1/f/{f}/queue: named as ahead, and no line",
            "POST /v1/f/{f}/queue: named without its ticket"
        ]
    );
}
