//! A framed view's call from the browser to the annex, by the Interface's program,
//! which asks this industry over its socket. Each call goes to an annex that keeps
//! every byte it hears, and the whole answer is held to what it has to be, and what
//! the annex heard.

use std::net::SocketAddr;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::{HeaderMap, Response};
use interface_pages::routes::Site;
use serde_json::json;
use tehas_ports::{Outcome, Passing, Sent};
use testing::TestDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use workshop::Moment;

use crate::doors::send;
use crate::inside_relay::{Annex, Does, PIECE, SOON, typed, until, with_annexes};
use crate::inside_routes::{COPIES, Front, NAMED, SignsIn, Who};
use crate::support::{FACTORY, LANDING, OFF};

const JSON: &str = "application/json";
const EVENTS: &str = "text/event-stream";
const FRAMED: &str = "0123456789abcdef";
struct Joined {
    front: Front,
    memo: Annex,
    dir: TestDir,
    /// The session on the landing site.
    cookie: Option<String>,
}

/// The program in front of a workshop whose repository is private, with the annex
/// `memo` on for [`FACTORY`], a copy of whose view is served as [`FRAMED`]. The
/// program signs `who` in at this workshop, as one that runs.
async fn joined(who: Who) -> Joined {
    let memo = Annex::new().await;
    let dir = TestDir::new("inside-framed-calls");
    let w = with_annexes(&memo, &dir, &[FACTORY]).await;
    let views = dir.join("views");
    std::fs::create_dir_all(&views).unwrap();
    let digest = format!("{FRAMED}{}", "0".repeat(48));
    let set = json!({"annex": "memo", "tag": "v1.0.0",
        "plugins": [{"name": "room", "package_sha256": digest}]});
    std::fs::write(views.join("memo.set.json"), set.to_string()).unwrap();
    w.app.annex_views_in(views);
    let front = Front::by(w, who, COPIES.as_ref(), SignsIn::Industry).await;
    let cookie = front.cookie(Site::Landing).await;
    Joined {
        front,
        memo,
        dir,
        cookie,
    }
}

/// A call as the page around a framed view makes it, for a view that was opened
/// for no factory.
#[derive(Clone)]
struct Call {
    method: &'static str,
    path: String,
    headers: Vec<(&'static str, String)>,
    body: String,
    /// Whether a write names the person its page was drawn for.
    named: bool,
}

fn call(method: &'static str, path: &str) -> Call {
    Call {
        method,
        path: format!("/relay/{path}"),
        headers: [
            ("x-industry-relay", "call"),
            ("sec-fetch-site", "same-origin"),
            ("sec-fetch-mode", "cors"),
            ("accept", JSON),
            // What a browser says beside, which is nobody's but its own.
            ("user-agent", "a browser"),
            ("accept-language", "fi"),
        ]
        .map(|(k, v)| (k, v.to_owned()))
        .into(),
        body: String::new(),
        named: true,
    }
}

fn read(path: &str) -> Call {
    call("GET", path)
}

/// A write of `method`, which the page sends as a POST.
fn write(method: &str, path: &str, body: &str) -> Call {
    let origin = format!("https://{LANDING}");
    let mut call = call("POST", path)
        .and("x-industry-method", method)
        .and("origin", &origin)
        .and("content-type", JSON);
    call.body = body.to_owned();
    call
}

impl Call {
    fn and(mut self, name: &'static str, value: &str) -> Call {
        self.headers.push((name, value.to_owned()));
        self
    }
    fn without(mut self, name: &str) -> Call {
        self.headers.retain(|(k, _)| *k != name);
        self
    }
    fn but(self, name: &'static str, value: &str) -> Call {
        self.without(name).and(name, value)
    }
    fn of(self, f: &str) -> Call {
        self.and("x-industry-factory", f)
    }
    fn unnamed(mut self) -> Call {
        self.named = false;
        self
    }
    fn stream(self) -> Call {
        self.but("accept", EVENTS)
    }

    /// The answer at `addr` as far as its head.
    async fn sent(&self, addr: SocketAddr, cookie: Option<&str>) -> Response<Incoming> {
        let s = TcpStream::connect(addr).await.unwrap();
        let mut with: Vec<_> = self.headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        with.extend(cookie.map(|c| ("cookie", c)));
        let body = Full::new(Bytes::from(self.body.clone()));
        send(s, (self.method, LANDING, &self.path), &with, body).await
    }

    /// The call as bytes, its head whole and `body` for its body.
    fn bytes(&self, cookie: &str, body: &str) -> Vec<u8> {
        let (method, path) = (self.method, &self.path);
        let mut head = format!("{method} {path} HTTP/1.1\r\nhost: {LANDING}\r\ncookie: {cookie}");
        for (name, value) in &self.headers {
            head += &format!("\r\n{name}: {value}");
        }
        format!("{head}\r\n\r\n{body}").into_bytes()
    }
}

/// A whole answer.
#[derive(Clone, Debug, PartialEq)]
struct Answer {
    status: u16,
    /// Every header but the date and how the bytes are framed.
    headers: Vec<(String, String)>,
    body: String,
}

/// The headers of an answer, each as often as it came, but for the date and for
/// how the bytes come and whether the connection stays, which each decides for
/// itself.
fn told(headers: &HeaderMap) -> Vec<(String, String)> {
    let mut all: Vec<_> = headers
        .iter()
        .filter(|(k, _)| {
            !["connection", "date", "content-length", "transfer-encoding"].contains(&k.as_str())
        })
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap().to_owned()))
        .collect();
    all.sort();
    all
}

async fn whole(got: Response<Incoming>) -> Answer {
    let (head, body) = got.into_parts();
    let body = body.collect().await.expect("a whole answer").to_bytes();
    if let Some(length) = head.headers.get("content-length") {
        let length: usize = length.to_str().unwrap().parse().unwrap();
        assert_eq!(length, body.len());
    }
    Answer {
        status: head.status.as_u16(),
        headers: told(&head.headers),
        body: String::from_utf8(body.to_vec()).unwrap(),
    }
}

/// An answer of the relay, with what each of them has and `more`.
fn kept_apart(status: u16, kind: Option<&str>, more: Option<(&str, &str)>, body: &str) -> Answer {
    let always = [
        ("cache-control", "no-store"),
        ("content-security-policy", "default-src 'none'; sandbox"),
        ("x-content-type-options", "nosniff"),
    ];
    let mut headers: Vec<_> = always
        .into_iter()
        .chain(kind.map(|k| ("content-type", k)))
        .chain(more)
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    headers.sort();
    Answer {
        status,
        headers,
        body: body.to_owned(),
    }
}

/// The annex's own answer, as the browser has it.
fn of_annex(status: u16, kind: Option<&str>, body: &str) -> Answer {
    kept_apart(status, kind, None, body)
}

/// The relay's own word, with its sentence.
fn said(word: &str, status: u16, why: &str) -> Answer {
    let kind = match status {
        400 => "bad-request",
        401 => "sign-in",
        403 => "forbidden",
        404 => "not-found",
        409 => "conflict",
        413 => "too-large",
        502 => "bad-gateway",
        503 => "unavailable",
        504 => "internal",
        _ => panic!("{status}"),
    };
    let body =
        format!(r#"{{"type":"urn:tehas:industry:{kind}","title":"{why}","status":{status}}}"#);
    let word = ("x-industry-relay", word);
    kept_apart(status, Some("application/problem+json"), Some(word), &body)
}

fn refused(status: u16, why: &str) -> Answer {
    said("refused", status, why)
}

const NOTHING: &str = "There is nothing here by that name.";

/// A call by a name, the answer it has to have, and how often the annex hears it.
type Case = (String, Call, Answer, usize);

impl Joined {
    /// What the annex heard, with a mark for the session, and the factory that it names.
    /// The session is one of the annex's own: no cookie of the browser's has it, and no
    /// handle is it.
    fn unnamed(&self, heard: &str) -> (String, Option<String>) {
        let mut factory = None;
        let mut out = String::new();
        for line in heard.split_inclusive("\r\n") {
            match line.split_once(": ") {
                Some(("x-industry-session", id)) => {
                    let id = id.trim_end();
                    assert!(id.len() >= 32, "{line}");
                    let its = |c: &String| c.contains(id) || id.contains(c.as_str());
                    assert!(
                        !self.cookie.as_ref().is_some_and(its),
                        "the browser's cookie: {line}"
                    );
                    let people = self.front.r.w.app.people();
                    let whose = people.person(id, Moment::now());
                    assert!(whose.is_none(), "a person's handle: {line}");
                    out += "x-industry-session: <session>\r\n";
                }
                Some(("x-industry-factory", f)) => {
                    assert_eq!(factory, None, "named twice: {heard}");
                    factory = Some(f.trim_end().to_owned());
                }
                _ => out += line,
            }
        }
        (out, factory)
    }

    /// `call` as a page of the person who is signed in sends it: a write names
    /// them, where it names nobody else.
    fn own(&self, call: &Call) -> Call {
        let call = call.clone();
        let names = call.headers.iter().any(|(k, _)| *k == NAMED);
        match &self.front.r.w.person {
            Some(p) if call.method == "POST" && call.named && !names => call.and(NAMED, &p.login),
            _ => call,
        }
    }

    /// The answer to `call`, and what the annex heard.
    async fn ask(&self, call: &Call) -> (Answer, Vec<String>) {
        let call = self.own(call);
        let got = call.sent(self.front.addr(), self.cookie.as_deref()).await;
        let got = whole(got).await;
        (got, self.memo.heard())
    }

    /// Makes `call` and gives what is wrong of it, where it has to be answered `says`
    /// and be heard `n` times.
    async fn wrong(&self, what: &str, call: &Call, says: &Answer, n: usize) -> String {
        let (got, heard) = self.ask(call).await;
        let mut wrong = String::new();
        if got != *says {
            wrong += &format!("{what}: {got:#?}\nnot {says:#?}\n");
        }
        if heard.len() != n {
            wrong += &format!("{what}: the annex heard {heard:#?}\n");
        }
        if let [heard, ..] = &heard[..] {
            let (_, factory) = self.unnamed(heard);
            let mut named = call.headers.iter();
            let named = named.find(|(k, _)| *k == "x-industry-factory");
            if factory.as_ref() != named.map(|(_, f)| f) {
                wrong += &format!("{what}: of the factory it heard {factory:?}\n");
            }
        }
        wrong
    }

    /// The same for each of `cases`. The annex hears nothing of them after that.
    async fn hold(&self, cases: Vec<Case>) {
        let mut wrong = String::new();
        for (what, call, says, n) in &cases {
            wrong += &self.wrong(what, call, says, *n).await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let late = self.memo.heard();
        assert!(late.is_empty(), "sent once more: {late:#?}");
        assert!(wrong.is_empty(), "{wrong}");
    }
}

// --- what goes on, and what comes back -------------------------------------------

/// A read and each write come to the annex once, byte for byte as they are written
/// here, with nothing of the browser's, and the annex's answer comes back.
#[tokio::test]
async fn a_view_s_call_goes_to_its_annex() {
    let j = joined(Who::Reader).await;
    let path = "memo/rooms/a%20b/7?since=3&q=a%2Fb";
    let bare = read(path);
    let framed = bare.clone().and("x-industry-framed", FRAMED);
    let forged = bare
        .clone()
        .and("x-industry-session", "forged")
        .and("x-industry-annex-key", "forged")
        .and("x-industry-person", "forged")
        .and("authorization", "forged")
        .and("x-a", "b");
    // Each with the method and the body that the annex hears.
    let mut calls = vec![(bare, "GET"), (framed, "GET"), (forged, "GET")];
    for method in ["POST", "PUT", "PATCH", "DELETE"] {
        for body in [
            r#"{ "text": "p\u00e4iv\u00e4", "n": 1.0,  "a": [ 1 ] }"#,
            "[1]",
            "",
        ] {
            calls.push((write(method, path, body), method));
        }
    }
    for (call, method) in calls.clone() {
        calls.push((call.of(FACTORY), method));
    }
    let answer = r#"{"n": 1, "of": "memo"}"#;
    j.memo.does(Does::Say(typed(201, JSON, answer)));
    for (call, method) in &calls {
        let what = format!("{method} {:?} {}", call.headers, call.body);
        let has = |name: &str| call.headers.iter().any(|(k, _)| *k == name);
        let (got, heard) = j.ask(call).await;
        assert_eq!(got, of_annex(201, Some(JSON), answer), "{what}");
        assert_eq!(heard.len(), 1, "{what}: {heard:#?}");
        let (heard, factory) = j.unnamed(&heard[0]);
        let named = has("x-industry-factory").then_some(FACTORY);
        assert_eq!(factory.as_deref(), named, "{what}");
        let (head, came) = heard.split_once("\r\n\r\n").unwrap();
        assert_eq!(came, call.body, "{what}");
        let mut lines = head.lines();
        let first = format!("{method} /api/rooms/a%20b/7?since=3&q=a%2Fb HTTP/1.1");
        assert_eq!(lines.next(), Some(first.as_str()), "{what}");
        let mut names: Vec<_> = lines.map(|l| l.to_ascii_lowercase()).collect();
        names.sort();
        let mut known = vec![
            "accept: application/json".to_owned(),
            "host: memo.tehas".to_owned(),
            "x-industry-annex-key: memo-key-made-up".to_owned(),
            "x-industry-session: <session>".to_owned(),
        ];
        if has("x-industry-framed") {
            known.push("x-industry-framed: v1.0.0".to_owned());
        }
        if !call.body.is_empty() {
            known.push(format!("content-length: {}", call.body.len()));
            known.push("content-type: application/json".to_owned());
        }
        known.sort();
        assert_eq!(names, known, "{what}");
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let late = j.memo.heard();
    assert!(late.is_empty(), "sent once more: {late:#?}");
    j.front.program.stop().await;
}

/// Whatever an annex answers comes to the page, its status, its type and its body, and
/// none of its other headers. What does not come back is told by one word.
#[tokio::test]
async fn an_annex_s_answer_comes_back_or_is_one_word() {
    let j = joined(Who::Reader).await;
    let problem = "application/problem+json";
    let plain = "text/plain; charset=utf-8";
    let refusal = r#"{"type":"urn:tehas:industry:signed-out","title":"x","status":401}"#;
    let mut wrong = String::new();
    let calls = [
        ("a read", read("memo/a")),
        ("a write", write("POST", "memo/a", "{}")),
    ];
    let nasty = |answer: String| {
        let more = "connection: close\r\nset-cookie: a=b\r\nlocation: /x\r\ncache-control: public\
                    \r\naccess-control-allow-origin: *\r\nx-industry-annex-status: 500\r\n\
                    x-industry-relay: refused\r\nx-industry-login: person-2\r\n\
                    content-security-policy: default-src *";
        answer.replace("connection: close", more)
    };
    for (status, kind, body, goes) in [
        (200, JSON, "{}", JSON),
        (201, "Application/JSON; charset=utf-8", "\"\u{e4}\"", JSON),
        (302, "text/plain", "x", plain),
        (401, problem, refusal, problem),
        (403, JSON, "{}", JSON),
        (404, problem, "{}", problem),
        (409, JSON, "{}", JSON),
        (500, "text/plain; charset=utf-16", "x", plain),
        (599, "text/plain", "x", plain),
    ] {
        j.memo.does(Does::Say(nasty(typed(status, kind, body))));
        for (what, call) in &calls {
            let what = format!("{status} {kind}, {what}");
            let says = of_annex(status, Some(goes), body);
            wrong += &j.wrong(&what, call, &says, 1).await;
        }
    }
    let bare = "HTTP/1.1 204 No\r\nconnection: close\r\n\r\n";
    j.memo.does(Does::Say(bare.into()));
    for (what, call) in &calls {
        let says = of_annex(204, None, "");
        wrong += &j.wrong(&format!("204, {what}"), call, &says, 1).await;
    }

    let long = "a".repeat((1 << 20) + 1);
    let cut = typed(200, JSON, "{\"n\": 1}").replace("length: 8", "length: 20");
    let reload = "HTTP/1.1 409 X\r\nx-industry-relay: reload\r\nconnection: close\r\n\r\n";
    let not_reached = "the annex cannot be reached";
    let none = "the annex's answer is none the relay passes on";
    let unread =
        "The annex's answer cannot be passed on, so it is not known whether this was done.";
    let unsure = "No answer came from the annex, so it is not known whether this was done.";
    for (name, does, word) in [
        ("a page", Does::Say(typed(200, "text/html", "x")), "failed"),
        (
            "a stream nobody asked for",
            Does::Say(typed(200, EVENTS, PIECE)),
            "failed",
        ),
        (
            "too large",
            Does::Say(typed(200, "text/plain", &long)),
            "failed",
        ),
        ("a cut answer", Does::Say(cut), "down"),
        ("no answer", Does::Cut, "down"),
    ] {
        j.memo.does(does);
        for (what, call) in &calls {
            // Of a write it is said what is known of it.
            let why = match (word, call.method == "POST") {
                ("failed", true) => unread,
                ("failed", false) => none,
                (_, true) => unsure,
                (_, false) => not_reached,
            };
            let what = format!("{name}, {what}");
            wrong += &j.wrong(&what, call, &said(word, 502, why), 1).await;
        }
    }
    j.memo.does(Does::Say(reload.into()));
    for (what, call) in &calls {
        let says = said("reload", 409, "the annex does not serve this version");
        wrong += &j.wrong(&format!("reload, {what}"), call, &says, 1).await;
    }
    j.memo.serves.abort();
    until("the annex to be gone", || j.memo.serves.is_finished()).await;
    for (what, call) in &calls {
        // One that never went out is told apart from one that did.
        let says = said("down", 503, "the annex cannot be asked now");
        wrong += &j.wrong(&format!("gone, {what}"), call, &says, 0).await;
    }
    assert!(wrong.is_empty(), "{wrong}");
    j.front.program.stop().await;
}

/// An annex that does not answer has thirty seconds, and the call goes out once, a
/// write among them.
#[tokio::test]
async fn an_annex_that_is_too_late_is_told_so() {
    let j = joined(Who::Reader).await;
    j.memo.does(Does::Wait);
    let began = std::time::Instant::now();
    let late = "the annex did not answer in time";
    let unsure = "The annex did not answer in time, so it is not known whether this was done.";
    let one = async |call: Call, why: &str| {
        let got = j.own(&call).sent(j.front.addr(), j.cookie.as_deref()).await;
        assert_eq!(whole(got).await, said("down", 504, why));
        let took = began.elapsed().as_secs();
        assert!((29..40).contains(&took), "{took}");
    };
    tokio::join!(
        one(read("memo/a"), late),
        one(write("POST", "memo/a", "{}"), unsure)
    );
    assert_eq!(j.memo.heard().len(), 2);
    j.front.program.stop().await;
}

// --- who is not let through -------------------------------------------------------

/// A call that is not the page's own, one that names no annex there is, or is
/// none the relay sends, is refused, and the annex hears nothing. So is that of a
/// person who is not signed in, or who names somebody else.
#[tokio::test]
async fn what_is_refused_reaches_no_annex() {
    let j = joined(Who::Reader).await;
    let mut cases = Vec::new();
    let strangers = [
        ("x-industry-relay", None),
        ("x-industry-relay", Some("refused")),
        ("sec-fetch-site", Some("same-site")),
        ("sec-fetch-site", Some("cross-site")),
        ("sec-fetch-site", Some("none")),
        ("sec-fetch-mode", Some("navigate")),
        ("origin", Some("https://memo-view.example.org")),
        ("origin", Some("https://chat.example.org")),
        ("origin", Some("null")),
    ];
    let every = |path: &str| {
        [
            ("a read", read(path)),
            ("a stream", read(path).stream()),
            ("a write", write("POST", path, "{}")),
        ]
    };
    for (name, value) in strangers {
        for (kind, call) in every("memo/a") {
            let call = match value {
                Some(value) => call.but(name, value),
                None => call.without(name),
            };
            let says = refused(403, "call from the site itself");
            cases.push((format!("{name} {value:?}, {kind}"), call, says, 0));
        }
    }
    let rows = [
        ("another annex", "no-such/a", 404, NOTHING),
        ("an annex in capitals", "MEMO/a", 404, NOTHING),
        ("an annex with no release", "third/a", 404, NOTHING),
        ("an annex whose door is shut", "plans/a", 404, NOTHING),
        (
            "a path out of it",
            "memo/..;x/a",
            400,
            "not a path the relay sends",
        ),
        (
            "a path in it twice",
            "memo/a%2541",
            400,
            "the path is not a plain one",
        ),
        ("no path", "memo/", 400, "not a path the relay sends"),
        ("dots", "memo/%2e%2e/a", 400, "the path is not a plain one"),
        (
            "a bad query",
            "memo/a?q=%0A",
            400,
            "not a path the relay sends",
        ),
    ];
    for (what, path, status, why) in rows {
        for (kind, call) in every(path) {
            let says = refused(status, why);
            cases.push((format!("{what}, {kind}"), call, says, 0));
        }
    }
    let twice = "a relay header named twice";
    let version = "not a version the relay sends";
    let method = "not a method the relay sends";
    let not_json = "the call's body is not JSON";
    let framed = |v: &str| read("memo/a").and("x-industry-framed", v);
    let named = read("memo/a").and("x-industry-relay", "call");
    for (what, call, status, why) in [
        ("two words", named, 400, twice),
        (
            "two versions",
            framed(FRAMED).and("x-industry-framed", FRAMED),
            400,
            twice,
        ),
        ("no version", framed("../1"), 400, version),
        (
            "a method of a read",
            write("GET", "memo/a", "{}"),
            400,
            method,
        ),
        (
            "a method in small",
            write("post", "memo/a", "{}"),
            400,
            method,
        ),
        (
            "no method",
            write("POST", "memo/a", "{}").without("x-industry-method"),
            400,
            method,
        ),
        ("no JSON", write("POST", "memo/a", "{"), 400, not_json),
        (
            "two of them",
            write("POST", "memo/a", "{} {}"),
            400,
            not_json,
        ),
    ] {
        cases.push((what.to_owned(), call, refused(status, why), 0));
    }
    let old = said("reload", 409, "the annex does not serve this version");
    cases.push(("an old version".to_owned(), framed("1"), old, 0));
    let nobodys = "This press does not say whose page it is from, so nothing was posted. \
                   Load the page again.";
    let unnamed = write("POST", "memo/a", "{}").unnamed();
    let says = refused(400, nobodys);
    cases.push(("a write that names nobody".to_owned(), unnamed, says, 0));
    let login = &j.front.r.w.person.as_ref().unwrap().login;
    for (kind, call) in every("memo/a") {
        let what = match call.method {
            "POST" => "now, so nothing was posted. Load",
            _ => "now, and this page was drawn for somebody else. Load",
        };
        let why =
            format!("You are signed in as {login} {what} the page again to go on as {login}.");
        let mut says = refused(409, &why);
        let other = ("x-industry-other-person", "true");
        says.headers.push((other.0.to_owned(), other.1.to_owned()));
        says.headers.sort();
        let call = call.and(NAMED, "person-9");
        cases.push((format!("a page of another, {kind}"), call, says, 0));
    }
    j.hold(cases).await;
    j.front.program.stop().await;

    let j = joined(Who::Nobody).await;
    let calls = every("memo/a").into_iter().chain(every("no-such/a"));
    let cases = calls.map(|(kind, call)| {
        let says = refused(401, "sign in first");
        (format!("nobody, {kind}"), call, says, 0)
    });
    j.hold(cases.collect()).await;
    j.front.program.stop().await;
}

/// The program lets a call through for the factory that its view was opened for
/// and refuses the rest, whoever asks. One of no factory goes on without one, which
/// tells the annex that nothing was checked.
#[tokio::test]
async fn a_factory_is_checked_before_an_annex_hears_of_it() {
    let every = || {
        [
            ("a read", read("memo/a")),
            ("a write", write("POST", "memo/a", "{}")),
        ]
    };
    let through = || of_annex(200, Some(JSON), "{}");
    for who in [Who::Reader, Who::Stranger] {
        let j = joined(who).await;
        let mut cases = Vec::new();
        let names: &[&str] = match who {
            Who::Stranger => &[FACTORY, OFF, "no-such"],
            _ => &[OFF, "no-such", "ACME-WEB", ""],
        };
        for f in names {
            for (kind, call) in every() {
                let what = format!("{who:?} {f:?}, {kind}");
                cases.push((what, call.of(f), refused(404, NOTHING), 0));
            }
        }
        for (kind, call) in every() {
            let what = format!("{who:?} of no factory, {kind}");
            cases.push((what, call.clone(), through(), 1));
            if who == Who::Reader {
                let what = format!("{who:?} of their factory, {kind}");
                cases.push((what, call.of(FACTORY), through(), 1));
            }
        }
        j.hold(cases).await;
        j.front.program.stop().await;
    }
}

/// While the code host cannot say who reads the factory, the program's call for
/// it is down and not refused, and nothing goes to the annex. A call that names
/// none is no question of it.
#[tokio::test]
async fn a_doubt_is_no_refusal() {
    let away = Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::Maybe,
    };
    // Whom the code host itself refuses hears of no such factory from the program,
    // whose view's own page opens as little for them.
    for (o, theirs) in [
        (away, said("down", 503, "industry is not answering")),
        (Outcome::Forbidden, refused(404, NOTHING)),
    ] {
        let j = joined(Who::Reader).await;
        // The page that the sign-in drew asks for the right too, and waits for no answer:
        // one that comes after the right has run out gives it again. A call waits for it.
        let (got, _) = j.ask(&read("memo/a").of(FACTORY)).await;
        assert_eq!(got.status, 200, "{got:#?}");
        j.front.r.persons.facts_fail(Some(o.clone()));
        j.front.r.w.app.rights_run_out();
        let through = || of_annex(200, Some(JSON), "{}");
        let mut cases = Vec::new();
        for (kind, call) in [
            ("a read", read("memo/a")),
            ("a write", write("POST", "memo/a", "{}")),
        ] {
            let of_it = call.clone().of(FACTORY);
            cases.push((format!("{o:?}, {kind}"), of_it, theirs.clone(), 0));
            cases.push((format!("{o:?} of none, {kind}"), call, through(), 1));
        }
        j.hold(cases).await;
        j.front.program.stop().await;
    }
}

// --- a body too large, and one that does not come -----------------------------------

/// What `addr` answers to `sent`, to the end of the connection. The answer has to
/// name its length.
async fn raw(addr: SocketAddr, sent: Vec<u8>) -> Answer {
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(&sent).await.unwrap();
    let mut got = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(60), s.read_to_end(&mut got));
    // What was not read of the call may break the connection after the answer.
    let _ = read.await.expect("the connection stays");
    let got = String::from_utf8(got).unwrap();
    let (head, body) = got.split_once("\r\n\r\n").expect("an answer");
    let mut lines = head.lines();
    let status = lines.next().unwrap().split(' ').nth(1).unwrap();
    let mut headers: Vec<_> = lines
        .map(|l| l.split_once(": ").unwrap())
        .map(|(k, v)| (k.to_ascii_lowercase(), v.to_owned()))
        .collect();
    headers.sort();
    let length = headers.iter().find(|(k, _)| k == "content-length").unwrap();
    assert_eq!(length.1, body.len().to_string());
    headers.retain(|(k, _)| k != "date" && k != "content-length");
    Answer {
        status: status.parse().unwrap(),
        headers,
        body: body.to_owned(),
    }
}

/// A body of sixteen mebibytes goes on whole, and one byte more is refused before it
/// comes.
#[tokio::test]
async fn a_body_has_sixteen_mebibytes() {
    let j = joined(Who::Reader).await;
    let most = 16 << 20;
    let long = format!("\"{}\"", "a".repeat(most - 2));
    let (got, heard) = j.ask(&write("PUT", "memo/a", &long)).await;
    assert_eq!(got, of_annex(200, Some(JSON), "{}"));
    assert_eq!(heard.len(), 1);
    assert!(heard[0].ends_with(&long));
    let over = write("PUT", "memo/a", "").and("content-length", &(most + 1).to_string());
    let over = over.and("connection", "close");
    let sent = j.own(&over).bytes(j.cookie.as_deref().unwrap(), "");
    let mut got = raw(j.front.addr(), sent).await;
    got.headers.retain(|(k, _)| k != "connection");
    assert_eq!(got, refused(413, "the call is too big"));
    assert!(j.memo.heard().is_empty());
    j.front.program.stop().await;
}

/// A body that stops coming ends the call after thirty seconds, and the connection
/// with it. The annex hears nothing.
#[tokio::test]
async fn a_body_that_does_not_come_is_refused() {
    let j = joined(Who::Reader).await;
    let late = write("PUT", "memo/a", "").and("content-length", "9");
    let began = std::time::Instant::now();
    let sent = j.own(&late).bytes(j.cookie.as_deref().unwrap(), "{\"n\"");
    let got = raw(j.front.addr(), sent).await;
    let took = began.elapsed().as_secs();
    assert!((29..45).contains(&took), "{took}");
    // The sentence is one the page shows to who pressed.
    let why = "The call did not arrive in time. Nothing was done.";
    let mut wants = refused(400, why);
    let closes = ("connection".to_owned(), "close".to_owned());
    wants.headers.push(closes);
    wants.headers.sort();
    assert_eq!(got, wants);
    assert!(j.memo.heard().is_empty());
    j.front.program.stop().await;
}

// --- streams ------------------------------------------------------------------------

/// A stream as a browser holds it.
struct Open {
    what: String,
    body: Incoming,
}

impl Open {
    /// The next `n` bytes.
    async fn next(&mut self, n: usize) -> String {
        let mut all = Vec::new();
        let reads = async {
            while all.len() < n {
                let piece = self.body.frame().await.expect("the stream is open");
                all.extend(piece.unwrap().into_data().unwrap());
            }
        };
        let came = tokio::time::timeout(SOON, reads).await;
        came.unwrap_or_else(|_| panic!("{}: {n} bytes did not come: {all:?}", self.what));
        String::from_utf8(all).unwrap()
    }

    /// Whether it ends within `time`, and well, though its annex goes on sending.
    /// Nothing says how much still comes until then.
    async fn ends(&mut self, time: Duration, memo: &Annex) -> bool {
        let reads = async {
            loop {
                match self.body.frame().await {
                    None => return,
                    Some(piece) => drop(piece.expect("it breaks off")),
                }
            }
        };
        let sends = async {
            loop {
                let _ = memo.pieces.send(PIECE.into());
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        };
        tokio::select! {
            () = reads => true,
            () = tokio::time::sleep(time) => false,
            () = sends => unreachable!(),
        }
    }
}

impl Joined {
    /// The stream of a view opened for `factory`, its head held to what it is.
    async fn open(&self, factory: Option<&str>) -> Open {
        let call = read("memo/live?from=1").stream();
        let call = match factory {
            Some(f) => call.of(f),
            None => call,
        };
        let got = call.sent(self.front.addr(), self.cookie.as_deref()).await;
        let what = format!("{factory:?}");
        assert_eq!(got.status(), 200, "{what}");
        let wants = of_annex(200, Some(EVENTS), "");
        let headers = told(got.headers());
        assert_eq!(headers, wants.headers, "{what}");
        self.memo.has_heard().await;
        let heard = self.memo.heard();
        assert_eq!(heard.len(), 1, "{what}: {heard:#?}");
        let heard = self.unnamed(&heard[0]);
        assert!(heard.0.starts_with("GET /api/live?from=1 HTTP/1.1\r\n"));
        assert!(heard.0.contains("\r\naccept: text/event-stream\r\n"));
        assert_eq!(heard.1.as_deref(), factory, "{what}");
        let body = got.into_body();
        Open { what, body }
    }

    /// A stream for no factory and one for [`FACTORY`].
    async fn two(&self) -> [Open; 2] {
        self.memo.does(Does::Stream);
        [self.open(None).await, self.open(Some(FACTORY)).await]
    }

    /// Signs the person out as their browser does.
    async fn signs_out(&self, cookie: &Option<String>) {
        let out = ("POST", LANDING.to_owned(), "/auth/signout");
        let got = self.front.ask_one(out, cookie, "").await;
        assert_eq!(got.status, 303, "{got:?}");
    }
}

/// Each piece comes as the annex sends it, before the next is sent, and byte for
/// byte. The annex's end is the stream's, a good one.
#[tokio::test]
async fn a_stream_comes_as_it_is_sent() {
    let j = joined(Who::Reader).await;
    let mut two = j.two().await;
    for n in 0..3 {
        // A piece is no whole event, and an event may come in two.
        for piece in [format!("id: {n}\ndata: \u{e4}"), " two\n\n: x\n\n".into()] {
            j.memo.pieces.send(piece.clone()).unwrap();
            for open in &mut two {
                assert_eq!(open.next(piece.len()).await, piece, "{}", open.what);
            }
        }
    }
    j.memo.pieces.send("end".into()).unwrap();
    for open in &mut two {
        let end = tokio::time::timeout(SOON, open.body.frame()).await;
        assert!(end.unwrap().is_none(), "{}", open.what);
    }
    j.front.program.stop().await;
}

/// A sign-out ends the streams of that sign-in within a few seconds, though the annex
/// goes on sending, and the annex sees each connection close. Another sign-in of the
/// same person is another, and its streams go on.
#[tokio::test]
async fn a_sign_out_ends_a_view_s_streams() {
    let mut j = joined(Who::Reader).await;
    let mut gone = j.two().await;
    let out = j.cookie.replace(j.front.program.sign_in().await);
    let mut stay = j.two().await;
    j.signs_out(&out).await;
    for open in &mut gone {
        let ends = open.ends(Duration::from_secs(5), &j.memo).await;
        assert!(ends, "{} goes on after the sign-out", open.what);
    }
    j.memo.has_closed(2).await;
    for open in &mut stay {
        let on = !open.ends(Duration::from_secs(3), &j.memo).await;
        assert!(on, "{} ended with another sign-in", open.what);
    }
    // Nor does a new one open, or any other call go on.
    for call in [read("memo/a"), read("memo/a").stream()] {
        let got = call.sent(j.front.addr(), out.as_deref()).await;
        assert_eq!(whole(got).await, refused(401, "sign in first"));
    }
    assert!(j.memo.heard().is_empty());
    j.front.program.stop().await;
}

/// How long the program and industry may take until each has looked again.
const LOOKED: Duration = Duration::from_secs(25);

/// Which of `two` end while each looks again.
async fn ended(j: &Joined, two: &mut [Open; 2]) -> [bool; 2] {
    let [a, b] = two;
    tokio::join!(a.ends(LOOKED, &j.memo), b.ends(LOOKED, &j.memo)).into()
}

/// A stream for a factory ends with the right to read it, and one for none does not:
/// no factory was checked for it.
#[tokio::test]
async fn a_stream_for_a_factory_ends_with_the_right_to_it() {
    let j = joined(Who::Reader).await;
    let mut two = j.two().await;
    j.front.r.persons.hide(true);
    j.front.r.w.app.rights_run_out();
    assert_eq!(ended(&j, &mut two).await, [false, true]);
    j.memo.has_closed(1).await;
    j.front.program.stop().await;
}

/// When the annex has no release any more, its streams end, and a new call is refused.
#[tokio::test]
async fn a_stream_ends_with_the_annex() {
    let j = joined(Who::Reader).await;
    let mut two = j.two().await;
    let file = j.dir.join("repo/industry.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    let (before, _) = text.split_once("\n[annex.memo.release]").unwrap();
    std::fs::write(&file, before).unwrap();
    assert_eq!(ended(&j, &mut two).await, [true, true]);
    j.memo.has_closed(2).await;
    let calls = [read("memo/a"), write("POST", "memo/a", "{}")];
    let cases = calls.map(|c| (c.method.to_owned(), c, refused(404, NOTHING), 0));
    j.hold(cases.into()).await;
    j.front.program.stop().await;
}

/// A browser that leaves ends its stream at the annex, and no other.
#[tokio::test]
async fn a_browser_that_leaves_ends_its_stream_at_the_annex() {
    let j = joined(Who::Reader).await;
    let [gone, mut stays] = j.two().await;
    drop(gone);
    // The annex says nothing meanwhile.
    j.memo.has_closed(1).await;
    j.memo.pieces.send(PIECE.into()).unwrap();
    assert_eq!(stays.next(PIECE.len()).await, PIECE, "{}", stays.what);
    j.front.program.stop().await;
}
