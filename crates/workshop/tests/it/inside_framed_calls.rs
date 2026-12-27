//! A framed view's call from the browser to the annex, by both addresses that
//! take it: the workshop's own and the Interface's program, which asks this
//! industry over its socket. Each call is made at both, of one annex that keeps
//! every byte it hears, and both whole answers are held together, and what the
//! annex heard by the one and by the other. Where they differ on purpose the
//! case says both answers and why.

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

use crate::inside_public::send;
use crate::inside_relay::{Annex, Does, PIECE, SOON, typed, until, with_annexes};
use crate::inside_routes::{Both, NAMED, SignsIn, Who};
use crate::support::{FACTORY, LANDING, OFF};

const JSON: &str = "application/json";
const EVENTS: &str = "text/event-stream";
const FRAMED: &str = "0123456789abcdef";
const SIDES: [&str; 2] = ["workshop", "program"];

// --- why the two may differ -----------------------------------------------------

/// Of the page's own call only the program reads the factory (docs/contract.md,
/// "What an annex gets with a framed view's call").
const FACTORY_IS_THE_PROGRAMS: &str = "only a call by the program names a factory";
/// The program tells a person what became of their press, by a sentence.
const OF_A_WRITE: &str = "the program says of a write what is known of it";
/// The workshop's own address has one word for an annex that cannot be asked and
/// one that gave no answer. On the socket they are two, so that a call that was
/// never sent is told as one.
const NOT_SENT: &str = "the program tells a call that was not sent from one that was";
/// Each says in its own sentence what the relay does not pass on.
const ITS_SENTENCE: &str = "the program has its own sentence for industry's word";

// --- the two ---------------------------------------------------------------------

struct Joined {
    both: Both,
    memo: Annex,
    dir: TestDir,
    /// The session on the landing site of the one and the other.
    cookies: [Option<String>; 2],
}

/// Both in front of a workshop whose repository is private, with the annex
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
    w.0.app.annex_views_in(views);
    let copies = std::path::Path::new(interface_program::views::COPIES_FOLDER);
    let both = Both::by(w, who, copies, SignsIn::Industry).await;
    let cookies = both.cookies(Site::Landing).await;
    Joined {
        both,
        memo,
        dir,
        cookies,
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

/// What a call has to come to.
struct Wants {
    /// The answer of the workshop and of the program, and why they differ.
    says: [Answer; 2],
    why: Option<&'static str>,
    /// How often the annex hears the call by each.
    heard: [usize; 2],
}

/// The same answer by both, and the annex hears the call `n` times by each.
fn same(says: Answer, n: usize) -> Wants {
    Wants {
        says: [says.clone(), says],
        why: None,
        heard: [n; 2],
    }
}

/// The two answers `says`, which differ because of `why`.
fn differ(says: [Answer; 2], heard: [usize; 2], why: &'static str) -> Wants {
    assert_ne!(says[0], says[1], "no difference: {why}");
    Wants {
        says,
        why: Some(why),
        heard,
    }
}

impl Joined {
    /// What the annex heard, with a mark for the session and without the factory,
    /// which only a call by the program names. The session is one of the annex's
    /// own: no cookie of the browser's has it, and no handle is it.
    fn unnamed(&self, heard: &str) -> (String, Option<String>) {
        let mut factory = None;
        let mut out = String::new();
        for line in heard.split_inclusive("\r\n") {
            match line.split_once(": ") {
                Some(("x-industry-session", id)) => {
                    let id = id.trim_end();
                    assert!(id.len() >= 32, "{line}");
                    let mut cookies = self.cookies.iter().flatten();
                    let its = |c: &String| c.contains(id) || id.contains(c.as_str());
                    assert!(!cookies.any(its), "the browser's cookie: {line}");
                    let people = self.both.r.w.app.people();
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
        match &self.both.r.w.person {
            Some(p) if call.method == "POST" && call.named && !names => call.and(NAMED, &p.login),
            _ => call,
        }
    }

    /// The answers to `call` of the one and the other, and what the annex heard
    /// by each.
    async fn ask(&self, call: &Call) -> [(Answer, Vec<String>); 2] {
        let call = self.own(call);
        let mut two = Vec::new();
        for (addr, cookie) in self.both.addrs().into_iter().zip(&self.cookies) {
            let got = whole(call.sent(addr, cookie.as_deref()).await).await;
            two.push((got, self.memo.heard()));
        }
        two.try_into().unwrap()
    }

    /// Makes `call` at both and holds what comes of it to `wants`. Gives what is
    /// wrong of it.
    async fn wrong(&self, what: &str, call: &Call, wants: &Wants) -> String {
        let two = self.ask(call).await;
        let mut wrong = String::new();
        for (n, side) in SIDES.into_iter().enumerate() {
            let (got, heard) = &two[n];
            if *got != wants.says[n] {
                wrong += &format!("{what}, {side}: {got:#?}\nnot {:#?}\n", wants.says[n]);
            }
            if heard.len() != wants.heard[n] {
                wrong += &format!("{what}, {side}: the annex heard {heard:#?}\n");
            }
        }
        if wants.why.is_none() && two[0].0 != two[1].0 {
            wrong += &format!("{what}: the two differ\n");
        }
        if let ([ours, ..], [theirs, ..]) = (&two[0].1[..], &two[1].1[..]) {
            let (ours, none) = self.unnamed(ours);
            let (theirs, factory) = self.unnamed(theirs);
            if ours != theirs {
                wrong += &format!("{what}: the annex heard {ours}\nand by the program {theirs}\n");
            }
            let named = call
                .headers
                .iter()
                .find(|(k, _)| *k == "x-industry-factory");
            if none.is_some() || factory.as_ref() != named.map(|(_, f)| f) {
                wrong += &format!("{what}: of the factory it heard {none:?} and {factory:?}\n");
            }
        }
        wrong
    }

    /// The same for each of `cases`. The annex hears nothing of them after that.
    async fn hold(&self, cases: Vec<(String, Call, Wants)>) {
        let mut wrong = String::new();
        for (what, call, wants) in &cases {
            wrong += &self.wrong(what, call, wants).await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let late = self.memo.heard();
        assert!(late.is_empty(), "sent once more: {late:#?}");
        assert!(wrong.is_empty(), "{wrong}");
    }
}

// --- what goes on, and what comes back -------------------------------------------

/// A read and each write come to the annex byte for byte the same, once, with
/// nothing of the browser's, and the annex's answer comes back the same.
#[tokio::test]
async fn a_view_s_call_goes_to_its_annex_the_same_by_both() {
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
    let mut calls = vec![
        ("a read".to_owned(), bare),
        ("a framed read".to_owned(), framed),
        ("a read with more of the page's".to_owned(), forged),
    ];
    for method in ["POST", "PUT", "PATCH", "DELETE"] {
        for body in [r#"{ "text": "p\u00e4iv\u00e4", "n": 1.0 }"#, ""] {
            calls.push((format!("{method} {body}"), write(method, path, body)));
        }
    }
    for (what, call) in calls.clone() {
        calls.push((format!("{what}, for a factory"), call.of(FACTORY)));
    }
    let answer = r#"{"n": 1, "of": "memo"}"#;
    j.memo.does(Does::Say(typed(201, JSON, answer)));
    let wants = || same(of_annex(201, Some(JSON), answer), 1);
    let cases = calls.iter().map(|(w, c)| (w.clone(), c.clone(), wants()));
    j.hold(cases.collect()).await;

    // What it heard of a read and of these three writes, whole. A fault in what
    // both share is seen here too, and of no other call.
    let text = r#"{ "n": 1.0,  "a": [ 1 ] }"#;
    for (method, version, body) in [
        ("GET", true, ""),
        ("PATCH", false, "[1]"),
        ("PUT", false, text),
        ("DELETE", false, text),
    ] {
        let call = match method {
            "GET" => read(path).and("x-industry-framed", FRAMED),
            _ => write(method, path, body),
        };
        for (_, heard) in j.ask(&call.of(FACTORY)).await {
            let (heard, _) = j.unnamed(&heard.concat());
            let (head, came) = heard.split_once("\r\n\r\n").unwrap();
            assert_eq!(came, body);
            let mut lines = head.lines();
            let first = format!("{method} /api/rooms/a%20b/7?since=3&q=a%2Fb HTTP/1.1");
            assert_eq!(lines.next(), Some(first.as_str()));
            let mut names: Vec<_> = lines.map(|l| l.to_ascii_lowercase()).collect();
            names.sort();
            let mut known = vec![
                "accept: application/json".to_owned(),
                "host: memo.tehas".to_owned(),
                "x-industry-annex-key: memo-key-made-up".to_owned(),
                "x-industry-session: <session>".to_owned(),
            ];
            if version {
                known.push("x-industry-framed: v1.0.0".to_owned());
            }
            if !body.is_empty() {
                known.push(format!("content-length: {}", body.len()));
                known.push("content-type: application/json".to_owned());
            }
            known.sort();
            assert_eq!(names, known);
        }
    }
    j.both.program.stop().await;
}

/// Whatever an annex answers is the same to the page by both, its status, its
/// type and its body, and none of its other headers. What does not come back is
/// told by one word at both.
#[tokio::test]
async fn an_annex_s_answer_is_the_same_by_both() {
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
            let wants = same(of_annex(status, Some(goes), body), 1);
            wrong += &j.wrong(&what, call, &wants).await;
        }
    }
    let bare = "HTTP/1.1 204 No\r\nconnection: close\r\n\r\n";
    j.memo.does(Does::Say(bare.into()));
    for (what, call) in &calls {
        let wants = same(of_annex(204, None, ""), 1);
        wrong += &j.wrong(&format!("204, {what}"), call, &wants).await;
    }

    let long = "a".repeat((1 << 20) + 1);
    let cut = typed(200, JSON, "{\"n\": 1}").replace("length: 8", "length: 20");
    let reload = "HTTP/1.1 409 X\r\nx-industry-relay: reload\r\nconnection: close\r\n\r\n";
    let kind = "the annex answered a type the relay does not pass on";
    let large = "the annex's answer is too large";
    let not_reached = "the annex cannot be reached";
    let none = "the annex's answer is none the relay passes on";
    let unread =
        "The annex's answer cannot be passed on, so it is not known whether this was done.";
    let unsure = "No answer came from the annex, so it is not known whether this was done.";
    for (name, does, word, ours) in [
        (
            "a page",
            Does::Say(typed(200, "text/html", "x")),
            "failed",
            kind,
        ),
        (
            "a stream nobody asked for",
            Does::Say(typed(200, EVENTS, PIECE)),
            "failed",
            kind,
        ),
        (
            "too large",
            Does::Say(typed(200, "text/plain", &long)),
            "failed",
            large,
        ),
        ("a cut answer", Does::Say(cut), "down", not_reached),
        ("no answer", Does::Cut, "down", not_reached),
    ] {
        j.memo.does(does);
        for (what, call) in &calls {
            let writes = call.method == "POST";
            let theirs = match (word, writes) {
                ("failed", true) => unread,
                ("failed", false) => none,
                (_, true) => unsure,
                (_, false) => not_reached,
            };
            let says = [ours, theirs].map(|why| said(word, 502, why));
            let wants = match says[0] == says[1] {
                true => same(says[0].clone(), 1),
                false => {
                    let why = if writes { OF_A_WRITE } else { ITS_SENTENCE };
                    differ(says, [1; 2], why)
                }
            };
            let what = format!("{name}, {what}");
            wrong += &j.wrong(&what, call, &wants).await;
        }
    }
    j.memo.does(Does::Say(reload.into()));
    for (what, call) in &calls {
        let wants = same(
            said("reload", 409, "the annex does not serve this version"),
            1,
        );
        wrong += &j.wrong(&format!("reload, {what}"), call, &wants).await;
    }
    j.memo.serves.abort();
    until("the annex to be gone", || j.memo.serves.is_finished()).await;
    for (what, call) in &calls {
        let says = [
            said("down", 502, not_reached),
            said("down", 503, "the annex cannot be asked now"),
        ];
        assert_ne!(says[0], says[1], "no difference: {NOT_SENT}");
        // Nobody listens there, so nothing here tells whether a call went out.
        for (n, (got, _)) in j.ask(call).await.into_iter().enumerate() {
            if got != says[n] {
                wrong += &format!("gone, {what}, {}: {got:#?}\n", SIDES[n]);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
    j.both.program.stop().await;
}

/// An annex that does not answer has thirty seconds by both, and the call goes
/// out once, a write among them.
#[tokio::test]
async fn an_annex_that_is_too_late_is_the_same_by_both() {
    let j = joined(Who::Reader).await;
    j.memo.does(Does::Wait);
    let calls = [read("memo/a"), write("POST", "memo/a", "{}")];
    let began = std::time::Instant::now();
    let mut asked = tokio::task::JoinSet::new();
    for (n, call) in calls.into_iter().enumerate() {
        for (side, addr) in j.both.addrs().into_iter().enumerate() {
            let (call, cookie) = (j.own(&call), j.cookies[side].clone());
            asked.spawn(async move {
                let got = whole(call.sent(addr, cookie.as_deref()).await).await;
                (n, side, got, began.elapsed().as_secs())
            });
        }
    }
    let late = "the annex did not answer in time";
    let unsure = "The annex did not answer in time, so it is not known whether this was done.";
    for (n, side, got, took) in asked.join_all().await {
        // Of a write the program says what is known, as OF_A_WRITE has it.
        let why = if (n, side) == (1, 1) { unsure } else { late };
        assert_eq!(got, said("down", 504, why), "{n} {}", SIDES[side]);
        assert!((29..40).contains(&took), "{took}");
    }
    assert_eq!(j.memo.heard().len(), 4);
    j.both.program.stop().await;
}

// --- who is not let through -------------------------------------------------------

/// A call that is not the page's own, one that names no annex there is, or is
/// none the relay sends, is refused by both in the same answer, and the annex
/// hears nothing. A person who is not signed in, or names somebody else, too.
#[tokio::test]
async fn what_is_refused_is_refused_the_same_by_both() {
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
            cases.push((format!("{name} {value:?}, {kind}"), call, same(says, 0)));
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
            cases.push((format!("{what}, {kind}"), call, same(says, 0)));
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
        cases.push((what.to_owned(), call, same(refused(status, why), 0)));
    }
    let old = said("reload", 409, "the annex does not serve this version");
    cases.push(("an old version".to_owned(), framed("1"), same(old, 0)));
    let nobodys = "This press does not say whose page it is from, so nothing was posted. \
                   Load the page again.";
    let wants = differ(
        [of_annex(200, Some(JSON), "{}"), refused(400, nobodys)],
        [1, 0],
        "each page of the program's names its person, and industry's contract takes a press that names nobody",
    );
    let unnamed = write("POST", "memo/a", "{}").unnamed();
    cases.push(("a write that names nobody".to_owned(), unnamed, wants));
    let login = &j.both.r.w.person.as_ref().unwrap().login;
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
        cases.push((format!("a page of another, {kind}"), call, same(says, 0)));
    }
    j.hold(cases).await;
    j.both.program.stop().await;

    let j = joined(Who::Nobody).await;
    let calls = every("memo/a").into_iter().chain(every("no-such/a"));
    let cases = calls.map(|(kind, call)| {
        let wants = same(refused(401, "sign in first"), 0);
        (format!("nobody, {kind}"), call, wants)
    });
    j.hold(cases.collect()).await;
    j.both.program.stop().await;
}

/// The program lets a call through for the factory that its view was opened for
/// and refuses the rest, whoever asks. The workshop's own address reads no
/// factory: it lets the call through without one, which tells the annex that
/// nothing was checked.
#[tokio::test]
async fn a_factory_is_checked_by_the_program_and_told_by_nobody_else() {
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
                let says = [through(), refused(404, NOTHING)];
                let wants = differ(says, [1, 0], FACTORY_IS_THE_PROGRAMS);
                // The workshop's own tells no annex of it.
                cases.push((format!("{who:?} {f:?}, {kind}"), call.of(f), wants));
            }
        }
        for (kind, call) in every() {
            let wants = same(through(), 1);
            cases.push((format!("{who:?} of no factory, {kind}"), call, wants));
        }
        j.hold(cases).await;
        if who == Who::Reader {
            let read = j.ask(&read("memo/a").of(OFF)).await;
            let heard = j.unnamed(&read[0].1.concat());
            assert_eq!(heard.1, None, "the workshop's own names a factory");
        }
        j.both.program.stop().await;
    }
}

/// While the code host cannot say who reads the factory, the program's call for
/// it is down and not refused, and nothing goes to the annex. A call that names
/// none is no question of it.
#[tokio::test]
async fn a_doubt_is_no_refusal_by_the_program_either() {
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
        j.both.r.persons.facts_fail(Some(o.clone()));
        j.both.r.w.app.rights_run_out();
        let through = || of_annex(200, Some(JSON), "{}");
        let mut cases = Vec::new();
        for (kind, call) in [
            ("a read", read("memo/a")),
            ("a write", write("POST", "memo/a", "{}")),
        ] {
            let says = [through(), theirs.clone()];
            let wants = differ(says, [1, 0], FACTORY_IS_THE_PROGRAMS);
            cases.push((format!("{o:?}, {kind}"), call.clone().of(FACTORY), wants));
            cases.push((format!("{o:?} of none, {kind}"), call, same(through(), 1)));
        }
        j.hold(cases).await;
        j.both.program.stop().await;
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

/// A body of sixteen mebibytes goes on whole by both, and one byte more is
/// refused before it comes.
#[tokio::test]
async fn a_body_is_as_long_by_both() {
    let j = joined(Who::Reader).await;
    let most = 16 << 20;
    let long = format!("\"{}\"", "a".repeat(most - 2));
    let wants = same(of_annex(200, Some(JSON), "{}"), 1);
    let call = write("PUT", "memo/a", &long);
    let two = j.ask(&call).await;
    for (n, (got, heard)) in two.iter().enumerate() {
        assert_eq!(*got, wants.says[n], "{}", SIDES[n]);
        assert_eq!(heard.len(), 1, "{}", SIDES[n]);
        assert!(heard[0].ends_with(&long), "{}", SIDES[n]);
    }
    let over = write("PUT", "memo/a", "").and("content-length", &(most + 1).to_string());
    let over = over.and("connection", "close");
    for (n, addr) in j.both.addrs().into_iter().enumerate() {
        let sent = j.own(&over).bytes(j.cookies[n].as_deref().unwrap(), "");
        let mut got = raw(addr, sent).await;
        got.headers.retain(|(k, _)| k != "connection");
        assert_eq!(got, refused(413, "the call is too big"), "{}", SIDES[n]);
    }
    assert!(j.memo.heard().is_empty());
    j.both.program.stop().await;
}

/// A body that stops coming ends the call after thirty seconds by both, and the
/// connection with it. The annex hears nothing.
#[tokio::test]
async fn a_body_that_does_not_come_is_refused_by_both() {
    let j = joined(Who::Reader).await;
    let late = write("PUT", "memo/a", "").and("content-length", "9");
    let began = std::time::Instant::now();
    let [ours, theirs] = [0, 1].map(|n| {
        let sent = j
            .own(&late)
            .bytes(j.cookies[n].as_deref().unwrap(), "{\"n\"");
        raw(j.both.addrs()[n], sent)
    });
    let two = tokio::join!(ours, theirs);
    let took = began.elapsed().as_secs();
    assert!((29..45).contains(&took), "{took}");
    for (got, why) in [
        (two.0, "the call did not read"),
        // The sentence is one the page shows to who pressed: OF_A_WRITE.
        (two.1, "The call did not arrive in time. Nothing was done."),
    ] {
        let mut wants = refused(400, why);
        let closes = ("connection".to_owned(), "close".to_owned());
        wants.headers.push(closes);
        wants.headers.sort();
        assert_eq!(got, wants);
    }
    assert!(j.memo.heard().is_empty());
    j.both.program.stop().await;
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
    /// The stream of a view at the side `n`, opened for `factory`, its head held to
    /// what it is by both.
    async fn open(&self, n: usize, factory: Option<&str>) -> Open {
        let call = read("memo/live?from=1").stream();
        let call = match factory {
            Some(f) => call.of(f),
            None => call,
        };
        let got = call.sent(self.both.addrs()[n], self.cookies[n].as_deref());
        let got = got.await;
        let what = format!("{} {factory:?}", SIDES[n]);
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
        assert_eq!(heard.1.as_deref(), factory.filter(|_| n == 1), "{what}");
        let body = got.into_body();
        Open { what, body }
    }

    /// A stream at each side, for no factory and for [`FACTORY`].
    async fn four(&self) -> [Open; 4] {
        self.memo.does(Does::Stream);
        [
            self.open(0, None).await,
            self.open(0, Some(FACTORY)).await,
            self.open(1, None).await,
            self.open(1, Some(FACTORY)).await,
        ]
    }

    /// Sends one piece, which has to come on each of `open`.
    async fn goes_on(&self, open: &mut [&mut Open]) {
        self.memo.pieces.send(PIECE.into()).unwrap();
        for open in open {
            // Others may still wait on it from before.
            assert_eq!(open.next(PIECE.len()).await, PIECE, "{}", open.what);
        }
    }

    /// Signs the person of the side `n` out as their browser does.
    async fn signs_out(&self, n: usize) {
        let out = Call {
            method: "POST",
            path: "/auth/signout".to_owned(),
            headers: vec![("origin", format!("https://{LANDING}"))],
            body: String::new(),
            named: true,
        };
        let got = out.sent(self.both.addrs()[n], self.cookies[n].as_deref());
        let status = got.await.status().as_u16();
        assert!([200, 204, 303].contains(&status), "{status}");
    }
}

/// Each piece comes as the annex sends it, before the next is sent, and byte for
/// byte. The annex's end is the stream's, a good one.
#[tokio::test]
async fn a_stream_comes_as_it_is_sent_by_both() {
    let j = joined(Who::Reader).await;
    let mut four = j.four().await;
    for n in 0..3 {
        // A piece is no whole event, and an event may come in two.
        for piece in [format!("id: {n}\ndata: \u{e4}"), " two\n\n: x\n\n".into()] {
            j.memo.pieces.send(piece.clone()).unwrap();
            for open in &mut four {
                assert_eq!(open.next(piece.len()).await, piece, "{}", open.what);
            }
        }
    }
    j.memo.pieces.send("end".into()).unwrap();
    for open in &mut four {
        let end = tokio::time::timeout(SOON, open.body.frame()).await;
        assert!(end.unwrap().is_none(), "{}", open.what);
    }
    j.both.program.stop().await;
}

/// A sign-out at either address ends the streams of that sign-in within a few
/// seconds, though the annex goes on sending, and the annex sees each connection
/// close. The other sign-in is another, and its streams go on.
#[tokio::test]
async fn a_sign_out_ends_a_view_s_streams_by_both() {
    for out in [0, 1] {
        let j = joined(Who::Reader).await;
        let [a, b, c, d] = j.four().await;
        let (mut gone, mut stay) = match out {
            0 => ([a, b], [c, d]),
            _ => ([c, d], [a, b]),
        };
        j.signs_out(out).await;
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
            let addr = j.both.addrs()[out];
            let got = whole(call.sent(addr, j.cookies[out].as_deref()).await).await;
            assert_eq!(got, refused(401, "sign in first"), "{}", SIDES[out]);
        }
        assert!(j.memo.heard().is_empty());
        j.both.program.stop().await;
    }
}

/// How long the program and industry may take until each has looked again.
const LOOKED: Duration = Duration::from_secs(25);

/// Which of `four` end while each looks again.
async fn ended(j: &Joined, four: &mut [Open; 4]) -> [bool; 4] {
    let [a, b, c, d] = four;
    let memo = &j.memo;
    let all = tokio::join!(
        a.ends(LOOKED, memo),
        b.ends(LOOKED, memo),
        c.ends(LOOKED, memo),
        d.ends(LOOKED, memo),
    );
    [all.0, all.1, all.2, all.3]
}

/// The program's stream for a factory ends with the right to read it, and with no
/// other: at the workshop's own address no factory was checked, nor for a view of
/// none ([`FACTORY_IS_THE_PROGRAMS`]).
#[tokio::test]
async fn a_stream_for_a_factory_ends_with_the_right_to_it() {
    let j = joined(Who::Reader).await;
    let mut four = j.four().await;
    j.both.r.persons.hide(true);
    j.both.r.w.app.rights_run_out();
    assert_eq!(ended(&j, &mut four).await, [false, false, false, true]);
    j.memo.has_closed(1).await;
    j.both.program.stop().await;
}

/// When the annex has no release any more, the program's streams end, and a new
/// call is refused by both. The workshop's own streams stay open, as the contract
/// says of a call that does not come by the program.
#[tokio::test]
async fn a_stream_by_the_program_ends_with_the_annex() {
    let j = joined(Who::Reader).await;
    let mut four = j.four().await;
    let file = j.dir.join("repo/industry.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    let (before, _) = text.split_once("\n[annex.memo.release]").unwrap();
    std::fs::write(&file, before).unwrap();
    assert_eq!(ended(&j, &mut four).await, [false, false, true, true]);
    j.memo.has_closed(2).await;
    let calls = [read("memo/a"), write("POST", "memo/a", "{}")];
    let cases = calls.map(|c| (c.method.to_owned(), c, same(refused(404, NOTHING), 0)));
    j.hold(cases.into()).await;
    j.both.program.stop().await;
}

/// A browser that leaves ends its stream at the annex, by either address, and no
/// other.
#[tokio::test]
async fn a_browser_that_leaves_ends_its_stream_at_the_annex() {
    let j = joined(Who::Reader).await;
    let [a, mut b, c, mut d] = j.four().await;
    for (n, open) in [a, c].into_iter().enumerate() {
        drop(open);
        // The annex says nothing meanwhile.
        j.memo.has_closed(n + 1).await;
        j.goes_on(&mut [&mut b, &mut d]).await;
    }
    j.both.program.stop().await;
}
