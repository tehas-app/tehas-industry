//! The gateway between a caller and a fake model server, one test for each
//! row of `docs/gateway-check/README.md` that LiteLLM failed, and the rest
//! of what the spec asks of it.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use gateway::config::Config;
use gateway::live::{InFlight, Row};
use gateway::proxy::{BODY_MAX, Gateway, USAGE_READ_MAX};
use gateway::records::{Record, Tokens, Unread};
use gateway::usage::{EVENT_READ_MAX, Usage};
use http_body::{Body, Frame};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::HeaderMap;
use hyper::{Request, Response};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, mpsc};
use tokio::time::{Instant, timeout};

const KEY: &str = "factory-a-key-0123456789abcdef0123";
const OTHER_POOL_KEY: &str = "factory-b-key-0123456789abcdef0123";
/// A person's key, whose calls count toward factory-a.
const PERSON_KEY: &str = "person-key-0123456789abcdef0123456";
const TOKEN: &str = "the-pool-token";

/// The bound on a wait for the writer or for a record. Each such wait
/// returns the moment its event comes, so this only fails a test whose
/// event never comes. It is wide on purpose: a busy host can delay the
/// tasks that serve the writer and the records far past five seconds,
/// and that is no fault of the code under test.
const WAIT_BOUND: Duration = Duration::from_secs(60);

// --- A fake model server ------------------------------------------------------

#[derive(Clone, Debug)]
struct Seen {
    method: String,
    path: String,
    headers: HeaderMap,
    body: Bytes,
}

#[derive(Clone)]
struct Upstream {
    addr: SocketAddr,
    seen: Arc<Mutex<Vec<Seen>>>,
    /// The `slow` stream waits on this between its first and second chunk,
    /// and `stall` before its headers.
    gate: Arc<Notify>,
    /// A front proxy whose model server is down: 502 to everything.
    down: Arc<std::sync::atomic::AtomicBool>,
}

impl Upstream {
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

/// A body fed from a channel, chunk by chunk.
struct Chan(mpsc::Receiver<Bytes>);

impl Body for Chan {
    type Data = Bytes;
    type Error = Infallible;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0.poll_recv(cx).map(|o| o.map(|b| Ok(Frame::data(b))))
    }
}

const BUSY_429: &str =
    r#"{"error":{"message":"no free slot for \"m\" within 20s","type":"rate_limit"}}"#;
const BUSY_503: &str = r#"{"error":{"message":"server overloaded","type":"server_busy"}}"#;
const ANSWER: &str = r#"{"id":"c1","object":"chat.completion","created":1,"model":"chat","choices":[{"index":0,"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}],"usage":{"prompt_tokens":11,"completion_tokens":3,"total_tokens":14,"prompt_tokens_details":{"cached_tokens":5}}}"#;
const ANSWER_NO_USAGE: &str = r#"{"id":"c1","object":"chat.completion","created":1,"model":"chat","choices":[{"index":0,"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}]}"#;
const CLUSTER: &str = r#"{"members":[]}"#;
/// What every fake server lists at `GET /v1/models`.
const MODELS: &str = r#"{"object":"list","data":[{"id":"chat","object":"model"},{"id":"coder","object":"model"},{"id":"vision","object":"model"}]}"#;

/// `ANSWER` with its content padded one byte past what the gateway reads for
/// usage, the usage still in it.
fn big_answer() -> String {
    let pad = "x".repeat(USAGE_READ_MAX + 1);
    ANSWER.replace(r#""content":"ok""#, &format!(r#""content":"{pad}""#))
}

/// The events of a streamed answer, as the server sends them.
fn events(with_usage: bool) -> Vec<String> {
    let mut out: Vec<String> = ["one ", "two ", "three"]
        .iter()
        .map(|w| {
            format!(
                "data: {{\"id\":\"c1\",\"created\":1,\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"{w}\"}},\"finish_reason\":null}}]}}\n\n"
            )
        })
        .collect();
    out.push("data: {\"id\":\"c1\",\"created\":1,\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n".into());
    if with_usage {
        out.push("data: {\"id\":\"c1\",\"created\":1,\"choices\":[],\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":3,\"total_tokens\":14,\"prompt_tokens_details\":{\"cached_tokens\":5}}}\n\n".into());
    }
    out.push("data: [DONE]\n\n".into());
    out
}

/// One server-sent event past `EVENT_READ_MAX`, unfinished: no blank line.
fn huge_event() -> String {
    let mut s = String::from("data: ");
    s.push_str(&"x".repeat(EVENT_READ_MAX + 1024));
    s
}

/// The unfinished event, sent in three chunks.
fn huge_chunks() -> Vec<String> {
    let h = huge_event();
    let third = h.len() / 3;
    vec![
        h[..third].to_string(),
        h[third..2 * third].to_string(),
        h[2 * third..].to_string(),
    ]
}

async fn answer(
    up: Upstream,
    req: Request<Incoming>,
) -> Result<Response<BoxBody<Bytes, Infallible>>, Infallible> {
    let (parts, body) = req.into_parts();
    let body = body.collect().await.unwrap().to_bytes();
    up.seen.lock().unwrap().push(Seen {
        method: parts.method.to_string(),
        path: parts.uri.to_string(),
        headers: parts.headers.clone(),
        body: body.clone(),
    });
    let full = |status: u16, text: &str, extra: &[(&str, &str)]| {
        let mut b = Response::builder()
            .status(status)
            .header("content-type", "application/json");
        for (k, v) in extra {
            b = b.header(*k, *v);
        }
        Ok(b.body(Full::new(Bytes::from(text.to_owned())).boxed())
            .unwrap())
    };
    if up.down.load(std::sync::atomic::Ordering::SeqCst) {
        return full(502, "Bad Gateway", &[]);
    }
    if parts.uri.path().ends_with("/models") {
        return full(200, MODELS, &[]);
    }
    if parts.uri.path().ends_with("/cluster") {
        return full(200, CLUSTER, &[]);
    }
    let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let model = req["model"].as_str().unwrap_or_default().to_owned();
    match model.as_str() {
        "busy429" => {
            return full(
                429,
                BUSY_429,
                &[("retry-after", "7"), ("x-upstream", "mesh")],
            );
        }
        "busy503" => return full(503, BUSY_503, &[("retry-after", "3")]),
        "stall" => up.gate.notified().await,
        _ => {}
    }
    if req["stream"] != Value::Bool(true) {
        return match model.as_str() {
            "nousage" => full(200, ANSWER_NO_USAGE, &[]),
            "big" => full(200, &big_answer(), &[]),
            _ => full(200, ANSWER, &[]),
        };
    }
    let asked = req["stream_options"]["include_usage"] == Value::Bool(true);
    let evs = if model == "huge" {
        // One unfinished event past the read bound, sent in three chunks,
        // then the ordinary answer.
        let mut v = huge_chunks();
        v.extend(events(asked));
        v
    } else if model == "huge_last" {
        // The event that crosses the bound is the last data: the body ends
        // inside it, with no ordinary answer after it.
        huge_chunks()
    } else if model == "usage_then_huge" {
        // The usage chunk first, then the unfinished event past the bound:
        // a usage read before the crossing must not survive it.
        let usage = events(true)
            .into_iter()
            .find(|e| e.contains("\"usage\""))
            .expect("the usage chunk of the streamed answer");
        let mut v = vec![usage];
        v.extend(huge_chunks());
        v
    } else {
        events(asked && model != "nousage")
    };
    let (tx, rx) = mpsc::channel(16);
    let gate = up.gate.clone();
    tokio::spawn(async move {
        for (i, e) in evs.into_iter().enumerate() {
            if model == "slow" && i == 1 {
                gate.notified().await;
            }
            if model == "cut" && i == 2 {
                // The server goes away mid-answer.
                return;
            }
            if tx.send(Bytes::from(e)).await.is_err() {
                return;
            }
        }
    });
    Ok(Response::builder()
        .status(200)
        .header("content-type", "text/event-stream")
        .body(Chan(rx).boxed())
        .unwrap())
}

async fn upstream() -> Upstream {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up = Upstream {
        addr: listener.local_addr().unwrap(),
        seen: Arc::default(),
        gate: Arc::new(Notify::new()),
        down: Arc::default(),
    };
    let u = up.clone();
    tokio::spawn(async move {
        loop {
            let (s, _) = listener.accept().await.unwrap();
            let u = u.clone();
            tokio::spawn(async move {
                let svc = hyper::service::service_fn(move |r| answer(u.clone(), r));
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(s), svc)
                    .await;
            });
        }
    });
    up
}

/// An address that takes the SYN and never completes the handshake: a
/// documentation address with nothing behind it, so the connect waits for the
/// bound rather than being refused at once, which is what `closed` does.
fn blackhole() -> SocketAddr {
    "192.0.2.1:9".parse().unwrap()
}

/// An address nothing listens on.
pub async fn closed() -> SocketAddr {
    // Bound but never listening, so a connect is refused. The socket is kept
    // open for the rest of the test run: a port let go of could be taken by a
    // test running beside this one, and then it answers.
    let s = tokio::net::TcpSocket::new_v4().unwrap();
    s.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = s.local_addr().unwrap();
    std::mem::forget(s);
    addr
}

/// A server that takes a request, says `reply` and closes the connection.
///
/// It keeps listening and answers each connection on its own. Another test
/// process that lost its own port in a race can connect here first, and
/// then sends nothing or not this request. Serving only the first
/// connection would drop the listener with the gateway's connection still
/// waiting in its queue, which resets it: a 502 the test did not ask for.
async fn goes_away(reply: &'static str) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                // All of it, or closing would reset the connection and lose
                // `reply`.
                let mut seen = Vec::new();
                let mut buf = [0; 4096];
                while !seen.ends_with(b"}") {
                    match s.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => seen.extend_from_slice(&buf[..n]),
                    }
                }
                s.write_all(reply.as_bytes()).await.unwrap();
            });
        }
    });
    addr
}

// --- The gateway --------------------------------------------------------------

struct Gw {
    addr: SocketAddr,
    records: mpsc::UnboundedReceiver<Record>,
    live: InFlight,
}

impl Gw {
    async fn record(&mut self) -> Record {
        timeout(WAIT_BOUND, self.records.recv())
            .await
            .expect("a record in time")
            .unwrap()
    }

    async fn no_record(&mut self) {
        assert!(
            timeout(Duration::from_millis(300), self.records.recv())
                .await
                .is_err(),
            "no record"
        );
    }

    /// Wait for what is in flight to be `rows`: the count may end just after
    /// the answer does.
    async fn in_flight(&self, rows: Vec<Row>) {
        let settled = timeout(WAIT_BOUND, async {
            while self.live.rows() != rows {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        assert!(
            settled.await.is_ok(),
            "in flight {:?}, wanted {rows:?}",
            self.live.rows()
        );
    }

    /// A caller's bare connection, having sent `sent` of a `length` byte body.
    async fn socket(&self, length: usize, sent: &str) -> TcpStream {
        let mut s = TcpStream::connect(self.addr).await.unwrap();
        let head = format!(
            "POST /main/v1/chat/completions HTTP/1.1\r\nhost: gw\r\n\
             authorization: Bearer {KEY}\r\ncontent-length: {length}\r\n\r\n{sent}"
        );
        s.write_all(head.as_bytes()).await.unwrap();
        s
    }
}

/// A gateway with pool `main` on `servers` (the first with a token) and
/// pool `other` on a server nothing listens on.
async fn gateway(servers: &[SocketAddr]) -> Gw {
    let urls: Vec<String> = servers.iter().map(|a| format!("http://{a}/v1")).collect();
    gateway_at(&urls).await
}

/// [`gateway`] with each server's URL as given, scheme and all.
async fn gateway_at(urls: &[String]) -> Gw {
    let list: Vec<String> = urls
        .iter()
        .enumerate()
        .map(|(i, u)| {
            let token = if i == 0 {
                ", token_env = \"TOKEN\""
            } else {
                ""
            };
            format!("{{ url = \"{u}\"{token} }}")
        })
        .collect();
    gateway_of(list).await
}

/// A gateway with pool `main` on each server and the models it names,
/// `None` for every model.
async fn gateway_models(servers: &[(SocketAddr, Option<&[&str]>)]) -> Gw {
    let list = servers
        .iter()
        .map(|(a, models)| match models {
            Some(m) => format!("{{ url = \"http://{a}/v1\", models = {m:?} }}"),
            None => format!("{{ url = \"http://{a}/v1\" }}"),
        })
        .collect();
    gateway_of(list).await
}

/// [`gateway`] with pool `main`'s servers as written in the file.
async fn gateway_of(list: Vec<String>) -> Gw {
    gateway_edited(list, |_| {}).await
}

/// [`gateway_of`] with the parsed settings changed by `edit` before the
/// gateway starts: what a file cannot say, as a token the file would refuse.
async fn gateway_edited(list: Vec<String>, edit: impl FnOnce(&mut Config)) -> Gw {
    let text = format!(
        r#"
listen = "127.0.0.1:0"
records = "/dev/null"
[[pool]]
name = "main"
servers = [{}]
[[pool]]
name = "other"
servers = [{{ url = "http://{}/v1" }}]
[[caller]]
name = "factory-a"
pool = "main"
key_env = "KEY"
[[caller]]
name = "factory-b"
pool = "other"
key_env = "OTHER"
[[caller]]
name = "alice"
project = "factory-a"
pool = "main"
key_env = "PERSON"
"#,
        list.join(", "),
        closed().await
    );
    let config = Config::parse(&text, |v| match v {
        "KEY" => Some(KEY.into()),
        "OTHER" => Some(OTHER_POOL_KEY.into()),
        "PERSON" => Some(PERSON_KEY.into()),
        "TOKEN" => Some(TOKEN.into()),
        _ => None,
    })
    .unwrap();
    let mut config = config;
    edit(&mut config);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = mpsc::unbounded_channel();
    let live = InFlight::default();
    tokio::spawn(Gateway::new(config, tx, live.clone()).serve(listener));
    Gw {
        addr,
        records: rx,
        live,
    }
}

async fn send(
    gw: &Gw,
    method: &str,
    path: &str,
    key: Option<&str>,
    body: &str,
) -> Response<Incoming> {
    send_with(gw.addr, method, path, key, &[], body).await
}

/// [`send`] to the gateway at `addr`, with extra request headers.
pub async fn send_with(
    addr: SocketAddr,
    method: &str,
    path: &str,
    key: Option<&str>,
    headers: &[(&str, &str)],
    body: &str,
) -> Response<Incoming> {
    let client: Client<HttpConnector, Full<Bytes>> =
        Client::builder(TokioExecutor::new()).build_http();
    let mut req = Request::builder()
        .method(method)
        .uri(format!("http://{addr}{path}"))
        .header("content-type", "application/json")
        .header("accept-encoding", "gzip");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    if let Some(k) = key {
        req = req.header("authorization", format!("Bearer {k}"));
    }
    client
        .request(req.body(Full::new(Bytes::from(body.to_owned()))).unwrap())
        .await
        .unwrap()
}

/// A chat request with `X-Tehas-Issue: <issue>` on the caller's key.
async fn chat_with_issue(gw: &Gw, key: &str, issue: &str) -> Response<Incoming> {
    send_with(
        gw.addr,
        "POST",
        "/main/v1/chat/completions",
        Some(key),
        &[("x-tehas-issue", issue)],
        r#"{"model":"chat","messages":[]}"#,
    )
    .await
}

async fn chat(gw: &Gw, body: &str) -> Response<Incoming> {
    send(gw, "POST", "/main/v1/chat/completions", Some(KEY), body).await
}

async fn text(resp: Response<Incoming>) -> String {
    String::from_utf8(
        resp.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap()
}

fn counted() -> Tokens {
    Tokens::Counted(Usage {
        input: 11,
        output: 3,
        cached: Some(5),
    })
}

// --- Busy answers -------------------------------------------------------------

#[tokio::test]
async fn busy_answers_pass_through_unchanged_and_once() {
    for (model, status, body, after) in [
        ("busy429", 429, BUSY_429, "7"),
        ("busy503", 503, BUSY_503, "3"),
    ] {
        let up = upstream().await;
        let mut gw = gateway(&[up.addr]).await;
        let resp = chat(&gw, &format!(r#"{{"model":"{model}","messages":[]}}"#)).await;
        assert_eq!(resp.status(), status);
        assert_eq!(resp.headers()["retry-after"], after);
        assert_eq!(text(resp).await, body, "the body byte for byte");
        assert_eq!(up.seen().len(), 1, "{model}: no retry");
        let r = gw.record().await;
        assert_eq!((r.status, r.tokens), (status, Tokens::None));
    }
}

#[tokio::test]
async fn a_persons_call_is_recorded_toward_their_project() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let body = r#"{"model":"m","messages":[]}"#;
    let resp = send(
        &gw,
        "POST",
        "/main/v1/chat/completions",
        Some(PERSON_KEY),
        body,
    )
    .await;
    assert_eq!(resp.status(), 200);
    let r = gw.record().await;
    assert_eq!(
        (r.caller.as_str(), r.project.as_deref()),
        ("alice", Some("factory-a"))
    );
    let resp = chat(&gw, body).await;
    assert_eq!(resp.status(), 200);
    let r = gw.record().await;
    assert_eq!((r.caller.as_str(), r.project), ("factory-a", None));
    assert!(
        up.seen()
            .iter()
            .all(|s| !format!("{s:?}").contains(PERSON_KEY)),
        "a person's key never reaches a server"
    );
}

// --- The issue a request is for ------------------------------------------------

#[tokio::test]
async fn a_factorys_issue_header_is_recorded() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat_with_issue(&gw, KEY, "378").await;
    assert_eq!(resp.status(), 200);
    text(resp).await;
    assert_eq!(gw.record().await.issue, Some(378));
}

#[tokio::test]
async fn a_persons_issue_header_records_nothing() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat_with_issue(&gw, PERSON_KEY, "378").await;
    assert_eq!(resp.status(), 200);
    text(resp).await;
    let r = gw.record().await;
    assert_eq!(
        (r.caller.as_str(), r.project.as_deref(), r.issue),
        ("alice", Some("factory-a"), None)
    );
}

/// The first request sent to a gateway whose body the caller never finishes,
/// so it is never answered and never recorded: a value continued on a second
/// line is read by hyper as one value whose body then runs on past the
/// `content-length`.
const NO_END: &str = "{\"model\":\"stall\"";

/// A chat request whose `X-Tehas-Issue` is written on the wire by hand, so a
/// value hyper would not take as a header reaches the gateway all the same.
/// The answer is read so the request finishes; the record is what the caller
/// of this asks about. `issue` continues with what the caller meant to send
/// after it, `body` is the request's body.
async fn chat_with_issue_raw(gw: &Gw, key: &str, issue: &str, body: &str) {
    let mut s = TcpStream::connect(gw.addr).await.unwrap();
    let head = format!(
        "POST /main/v1/chat/completions HTTP/1.1\r\nhost: gw\r\n\
         authorization: Bearer {key}\r\nx-tehas-issue: {issue}\r\n\
         content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    s.write_all(head.as_bytes()).await.unwrap();
    s.flush().await.unwrap();
    let mut got = [0u8; 256];
    // A request the caller left unfinished is not answered at all, so only
    // one that was answered as a whole is waited for.
    let _ = timeout(Duration::from_secs(2), s.read(&mut got)).await;
}

#[tokio::test]
async fn an_issue_header_that_is_not_a_number_records_nothing() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    // A number too long for a `u64` is not one either: 1 followed by 20 zeros
    // is 21 digits. A digit that is not ASCII, a sign, a point and a leading
    // zero are all shapes tehas does not send, and are refused rather than
    // guessed at.
    for issue in [
        "abc",
        "",
        "+378",
        "-1",
        "0x10",
        "007",
        "1.0",
        "١٢",
        "18446744073709551616",
    ] {
        let resp = chat_with_issue(&gw, KEY, issue).await;
        assert_eq!(resp.status(), 200, "{issue:?}");
        text(resp).await;
        assert_eq!(gw.record().await.issue, None, "{issue:?}");
    }
}

/// How the gateway may answer a request whose `x-tehas-issue` was written on
/// the wire: this number kept, or no record at all because the request was
/// never answered, which names no ticket either.
#[derive(Debug)]
enum Kept {
    Some(u64),
    Nothing,
}

/// A header whose value is written across two lines, which hyper would not
/// build from a `str`. A lone `\n` ends the request's headers, so the second
/// line is read as a header of its own and only the number before the break
/// reaches the gateway. A `\r\n` followed by a space is read as one value that
/// is not a number, and the gateway keeps nothing from it.
#[tokio::test]
async fn an_issue_header_written_across_two_lines_keeps_nothing_it_was_not_sent() {
    // (value on the wire, what the gateway may make of it)
    for (issue, kept) in [
        ("378\nx-tehas-issue: 999", Kept::Some(378)),
        ("378\r\nx-tehas-issue: 999", Kept::Some(378)),
        ("378\r\n 999", Kept::Nothing),
    ] {
        let mut gw = gateway(&[upstream().await.addr]).await;
        let body = if matches!(kept, Kept::Nothing) {
            NO_END
        } else {
            r#"{"model":"chat","messages":[]}"#
        };
        chat_with_issue_raw(&gw, KEY, issue, body).await;
        // A kept header is waited for as its own event, under the wide
        // bound. The unkept case must wait its window out to show that
        // nothing arrives, so it keeps its shorter bound.
        let bound = if matches!(kept, Kept::Some(_)) {
            WAIT_BOUND
        } else {
            Duration::from_secs(5)
        };
        let r = timeout(bound, gw.records.recv()).await;
        match (kept, r) {
            (Kept::Some(n), Ok(Some(r))) => assert_eq!(r.issue, Some(n), "{issue:?}"),
            (Kept::Nothing, Err(_)) => {}
            (kept, got) => panic!("{issue:?}: wanted {kept:?}, got a record {got:?}"),
        }
    }
}

#[tokio::test]
async fn zero_is_an_issue_number() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    text(chat_with_issue(&gw, KEY, "0").await).await;
    assert_eq!(gw.record().await.issue, Some(0));
}

#[tokio::test]
async fn a_request_with_no_issue_header_records_nothing_and_the_line_has_no_issue() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    text(chat(&gw, r#"{"model":"chat"}"#).await).await;
    let r = gw.record().await;
    assert_eq!(r.issue, None);
    assert_eq!(serde_json::to_value(&r).unwrap().get("issue"), None);
}

#[tokio::test]
async fn the_issue_header_does_not_reach_the_model_server() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    text(chat_with_issue(&gw, KEY, "378").await).await;
    let seen = &up.seen()[0];
    assert!(
        seen.headers.get("x-tehas-issue").is_none(),
        "{:?}",
        seen.headers
    );
    assert!(
        !format!("{seen:?}").to_lowercase().contains("x-tehas-issue"),
        "{:?}",
        seen.headers
    );
    // What is forwarded besides that is untouched.
    assert_eq!(seen.headers["authorization"], format!("Bearer {TOKEN}"));
}

#[tokio::test]
async fn a_busy_answer_and_a_failure_still_record_the_issue() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    for (model, status) in [("busy429", 429), ("busy503", 503)] {
        let resp = send_with(
            gw.addr,
            "POST",
            "/main/v1/chat/completions",
            Some(KEY),
            &[("x-tehas-issue", "378")],
            &format!(r#"{{"model":"{model}"}}"#),
        )
        .await;
        assert_eq!(resp.status(), status);
        text(resp).await;
        let r = gw.record().await;
        assert_eq!((r.status, r.issue), (status, Some(378)));
    }
    // A server nothing listens on: the gateway's own 502.
    let mut gw = gateway(&[closed().await]).await;
    let resp = send_with(
        gw.addr,
        "POST",
        "/main/v1/chat/completions",
        Some(KEY),
        &[("x-tehas-issue", "7")],
        r#"{"model":"chat"}"#,
    )
    .await;
    assert_eq!(resp.status(), 502);
    text(resp).await;
    let r = gw.record().await;
    assert_eq!((r.status, r.issue), (502, Some(7)));
}

#[tokio::test]
async fn a_stream_the_caller_hangs_up_records_the_issue_too() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = send_with(
        gw.addr,
        "POST",
        "/main/v1/chat/completions",
        Some(KEY),
        &[("x-tehas-issue", "378")],
        r#"{"model":"slow","stream":true}"#,
    )
    .await;
    let mut body = resp.into_body();
    body.frame().await.unwrap().unwrap();
    drop(body);
    up.gate.notify_one();
    let r = gw.record().await;
    // The headers had already come, so this is the answer that broke off, not
    // the caller leaving before them: 200 with usage it never gave.
    assert_eq!(
        (r.status, r.tokens, r.issue),
        (200, Tokens::unknown(Unread::Gone), Some(378))
    );
}

#[tokio::test]
async fn a_caller_that_leaves_before_the_headers_records_the_issue_too() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let body = r#"{"model":"stall"}"#;
    let mut socket = TcpStream::connect(gw.addr).await.unwrap();
    let head = format!(
        "POST /main/v1/chat/completions HTTP/1.1\r\nhost: gw\r\n\
         authorization: Bearer {KEY}\r\nx-tehas-issue: 378\r\n\
         content-length: {}\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(head.as_bytes()).await.unwrap();
    gw.in_flight(open("stall", 1)).await;
    drop(socket);
    let r = gw.record().await;
    assert_eq!(
        (r.status, r.tokens, r.issue),
        (499, Tokens::unknown(Unread::Gone), Some(378))
    );
    gw.no_record().await;
}

#[tokio::test]
async fn a_busy_answer_does_not_move_to_the_next_server() {
    let first = upstream().await;
    let second = upstream().await;
    let gw = gateway(&[first.addr, second.addr]).await;
    let resp = chat(&gw, r#"{"model":"busy503"}"#).await;
    assert_eq!(resp.status(), 503);
    assert!(second.seen().is_empty());
}

#[tokio::test]
async fn a_server_whose_proxy_answers_502_is_passed_over() {
    let first = upstream().await;
    first.down.store(true, std::sync::atomic::Ordering::SeqCst);
    let second = upstream().await;
    let mut gw = gateway(&[first.addr, second.addr]).await;
    let resp = chat(&gw, r#"{"model":"m","messages":[]}"#).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(text(resp).await, ANSWER);
    assert_eq!((first.seen().len(), second.seen().len()), (1, 1));
    assert_eq!(gw.record().await.status, 200);
}

#[tokio::test]
async fn a_502_from_the_last_server_passes_through() {
    let only = upstream().await;
    only.down.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut gw = gateway(&[only.addr]).await;
    let resp = chat(&gw, r#"{"model":"m","messages":[]}"#).await;
    assert_eq!(resp.status(), 502);
    assert_eq!(gw.record().await.status, 502);
}

#[tokio::test]
async fn other_headers_of_the_answer_pass_too() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"busy429"}"#).await;
    assert_eq!(resp.headers()["x-upstream"], "mesh");
    assert_eq!(resp.headers()["content-type"], "application/json");
}

// --- Answers and counting -----------------------------------------------------

#[tokio::test]
async fn a_json_answer_passes_unchanged_and_is_counted() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let body = r#"{"model":"chat","messages":[{"role":"user","content":"a private prompt"}]}"#;
    let resp = chat(&gw, body).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(text(resp).await, ANSWER);
    assert_eq!(
        up.seen()[0].body,
        body.as_bytes(),
        "the request byte for byte"
    );
    let r = gw.record().await;
    assert_eq!(r.caller, "factory-a");
    assert_eq!(r.pool, "main");
    assert_eq!(r.model.as_deref(), Some("chat"));
    assert!(!r.stream);
    assert_eq!(r.tokens, counted());
    let line = serde_json::to_string(&r).unwrap();
    assert!(
        !line.contains("private prompt") && !line.contains("ok"),
        "{line}"
    );
}

/// A message with an image in it goes on to the model server byte for byte,
/// and the answer comes back: what a caller sends a model that reads images
/// is between the two. The image is in no record.
#[tokio::test]
async fn a_message_with_an_image_goes_on_unchanged() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let image = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJ";
    let body = format!(
        r#"{{"model":"chat","messages":[{{"role":"user","content":[{{"type":"text","text":"What is in it?"}},{{"type":"image_url","image_url":{{"url":"{image}"}}}}]}}]}}"#
    );
    let resp = chat(&gw, &body).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(text(resp).await, ANSWER);
    let seen = up.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].path, "/v1/chat/completions");
    assert_eq!(seen[0].body, body.as_bytes(), "the request byte for byte");
    let line = serde_json::to_string(&gw.record().await).unwrap();
    assert!(
        !line.contains("image") && !line.contains("base64"),
        "{line}"
    );
}

/// Every token in the last seconds, a moment after now so the second the
/// answer ended in is whole.
fn spent(gw: &Gw) -> u64 {
    let later = chrono::Utc::now() + chrono::TimeDelta::seconds(2);
    gw.live
        .seconds(later)
        .rows
        .iter()
        .flat_map(|r| r.tokens.iter())
        .sum()
}

#[tokio::test]
async fn a_counted_answer_goes_into_the_last_seconds() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"chat"}"#).await;
    text(resp).await;
    // The record is sent after the seconds are given their tokens.
    gw.record().await;
    assert_eq!(spent(&gw), 3, "output only");
}

#[tokio::test]
async fn an_answer_with_unknown_usage_adds_nothing_to_the_last_seconds() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"nousage","stream":true}"#).await;
    text(resp).await;
    assert_eq!(gw.record().await.tokens, Tokens::unknown(Unread::NoUsage));
    assert_eq!(spent(&gw), 0);
}

#[tokio::test]
async fn a_stream_that_asked_for_usage_passes_byte_for_byte() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let body = r#"{"model":"chat","stream":true,"stream_options":{"include_usage":true}}"#;
    let resp = chat(&gw, body).await;
    assert_eq!(resp.headers()["content-type"], "text/event-stream");
    assert_eq!(text(resp).await, events(true).concat());
    assert_eq!(up.seen()[0].body, body.as_bytes());
    let r = gw.record().await;
    assert!(r.stream);
    assert_eq!(r.tokens, counted());
}

#[tokio::test]
async fn a_stream_that_did_not_ask_is_counted_and_does_not_see_the_usage_chunk() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"chat","stream":true,"messages":[]}"#).await;
    assert_eq!(text(resp).await, events(false).concat());
    assert_eq!(
        String::from_utf8(up.seen()[0].body.to_vec()).unwrap(),
        r#"{"model":"chat","stream":true,"messages":[],"stream_options":{"include_usage":true}}"#
    );
    assert_eq!(gw.record().await.tokens, counted());
}

#[tokio::test]
async fn usage_that_never_comes_is_unknown_not_zero() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"nousage","stream":true}"#).await;
    assert_eq!(text(resp).await, events(false).concat());
    assert_eq!(gw.record().await.tokens, Tokens::unknown(Unread::NoUsage));
}

#[tokio::test]
async fn a_json_answer_with_no_usage_says_so() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"nousage"}"#).await;
    assert_eq!(text(resp).await, ANSWER_NO_USAGE);
    assert_eq!(gw.record().await.tokens, Tokens::unknown(Unread::NoUsage));
}

#[tokio::test]
async fn a_json_answer_past_the_read_bound_passes_whole_and_is_unknown_too_big() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"big"}"#).await;
    assert_eq!(resp.status(), 200);
    let got = text(resp).await;
    assert!(
        got == big_answer(),
        "the bytes unchanged, {} long",
        got.len()
    );
    // The usage is in the answer, but the gateway read only part of it.
    assert_eq!(gw.record().await.tokens, Tokens::unknown(Unread::TooBig));
}

#[tokio::test]
async fn a_stream_past_the_event_bound_passes_whole_and_is_unknown_too_big() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"huge","stream":true}"#).await;
    assert_eq!(resp.status(), 200);
    let got = text(resp).await;
    // Every byte as it came, the usage chunk the gateway asked for included:
    // past the bound the metering is done and touches nothing.
    assert_eq!(got, huge_event() + &events(true).concat());
    let r = gw.record().await;
    assert!(r.stream);
    assert_eq!(r.tokens, Tokens::unknown(Unread::TooBig));
}

#[tokio::test]
async fn a_stream_that_ends_inside_the_huge_event_is_unknown_too_big() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"huge_last","stream":true}"#).await;
    assert_eq!(resp.status(), 200);
    // The frame that crosses the bound is the last data frame: every byte
    // as it came, and the body then ends.
    assert_eq!(text(resp).await, huge_event());
    let r = gw.record().await;
    assert!(r.stream);
    // The call that crossed the bound must say so itself: a stream that
    // ends there leaves no later call to set it.
    assert_eq!(r.tokens, Tokens::unknown(Unread::TooBig));
}

#[tokio::test]
async fn a_usage_read_before_the_bound_is_not_trusted_after_it() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"usage_then_huge","stream":true}"#).await;
    assert_eq!(resp.status(), 200);
    // The usage chunk the gateway asked for is stripped before the bound;
    // past it the bytes pass untouched.
    assert_eq!(text(resp).await, huge_event());
    let r = gw.record().await;
    assert!(r.stream);
    // Past the bound the answer was not all read: the usage read before
    // the crossing is a part of it, so the record is unknown, never a
    // partial count.
    assert_eq!(r.tokens, Tokens::unknown(Unread::TooBig));
}

#[tokio::test]
async fn a_body_past_the_bound_is_refused_with_413() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let pad = "x".repeat(BODY_MAX);
    let resp = chat(&gw, &format!(r#"{{"model":"chat","pad":"{pad}"}}"#)).await;
    assert_eq!(resp.status(), 413);
    text(resp).await;
    assert!(up.seen().is_empty());
    gw.no_record().await;
}

#[tokio::test]
async fn a_stream_the_server_cuts_off_is_unknown() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"cut","stream":true}"#).await;
    let got = text(resp).await;
    assert_eq!(got, events(false)[..2].concat());
    // The server ended its body cleanly, so to the gateway this is a whole
    // answer without usage. One that ends with an error is `Broken`.
    assert_eq!(gw.record().await.tokens, Tokens::unknown(Unread::NoUsage));
}

#[tokio::test]
async fn a_caller_that_hangs_up_mid_stream_is_unknown() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"slow","stream":true}"#).await;
    let mut body = resp.into_body();
    body.frame().await.unwrap().unwrap();
    drop(body);
    up.gate.notify_one();
    assert_eq!(gw.record().await.tokens, Tokens::unknown(Unread::Gone));
}

#[tokio::test]
async fn a_record_says_when_a_long_answer_ended() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"slow","stream":true}"#).await;
    let mut body = resp.into_body();
    body.frame().await.unwrap().unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    up.gate.notify_one();
    while body.frame().await.is_some() {}
    drop(body);
    let r = gw.record().await;
    let ended = r.ended.expect("an answer that ended says when");
    assert!(
        ended - r.time >= chrono::TimeDelta::milliseconds(20),
        "time is when the headers came, ended when the answer did: {r:?}"
    );
}

#[tokio::test]
async fn a_record_says_when_an_answer_broke_off() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"slow","stream":true}"#).await;
    let mut body = resp.into_body();
    body.frame().await.unwrap().unwrap();
    drop(body);
    up.gate.notify_one();
    assert!(gw.record().await.ended.is_some());
}

#[tokio::test]
async fn a_stream_is_not_buffered() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"slow","stream":true}"#).await;
    let mut body = resp.into_body();
    // The server holds its second chunk until the first has arrived here.
    let first = timeout(Duration::from_secs(5), body.frame())
        .await
        .expect("the first chunk before the rest is sent")
        .unwrap()
        .unwrap()
        .into_data()
        .unwrap();
    assert_eq!(first, events(false)[0]);
    up.gate.notify_one();
    let mut rest = Vec::new();
    while let Some(f) = body.frame().await {
        rest.extend_from_slice(&f.unwrap().into_data().unwrap());
    }
    assert_eq!(
        String::from_utf8(rest).unwrap(),
        events(false)[1..].concat()
    );
}

// --- Keys -----------------------------------------------------------------------

#[tokio::test]
async fn the_callers_key_is_swapped_for_the_servers_token() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    chat(&gw, r#"{"model":"chat"}"#).await;
    let seen = &up.seen()[0];
    assert_eq!(seen.headers["authorization"], format!("Bearer {TOKEN}"));
    for (_, v) in &seen.headers {
        assert!(
            !v.to_str().unwrap_or("").contains(KEY),
            "the caller's key went on"
        );
    }
    assert!(seen.headers.get("accept-encoding").is_none());
    assert_eq!(seen.path, "/v1/chat/completions");
}

#[tokio::test]
async fn a_server_without_a_token_gets_no_authorization() {
    let first = closed().await;
    let up = upstream().await;
    let gw = gateway(&[first, up.addr]).await;
    chat(&gw, r#"{"model":"chat"}"#).await;
    assert!(up.seen()[0].headers.get("authorization").is_none());
}

/// A server token that cannot be a header value. The settings refuse one,
/// so the gateway is given it here past them.
const NOT_A_HEADER: &str = "the-pool-token\nx-injected: 1";

fn bad_token(config: &mut Config) {
    let main = config.pools.get_mut("main").unwrap();
    main.servers[0].token = Some(gateway::config::Secret::new(NOT_A_HEADER));
}

/// A token that cannot go in the header stops the call: it is not sent on
/// without its `Authorization`, to that server or the next (IND-G10 A9).
#[tokio::test]
async fn a_token_that_cannot_be_a_header_stops_the_call() {
    let (up, next) = (upstream().await, upstream().await);
    let urls = [up.addr, next.addr].map(|a| format!("{{ url = \"http://{a}/v1\" }}"));
    let gw = gateway_edited(urls.to_vec(), bad_token).await;
    let resp = chat(&gw, r#"{"model":"chat","messages":[]}"#).await;
    assert_eq!(resp.status(), 502);
    let said = text(resp).await;
    assert!(said.contains("token"), "{said}");
    assert!(!said.contains(NOT_A_HEADER), "{said}");
    assert!(up.seen().is_empty(), "nothing went to the server");
    assert!(next.seen().is_empty(), "nor to the next one");
}

/// The same for the models list: the server is not asked, and the others
/// still answer.
#[tokio::test]
async fn models_does_not_ask_a_server_whose_token_cannot_be_a_header() {
    let (a, b) = (upstream().await, upstream().await);
    let list = vec![
        format!("{{ url = \"http://{}/v1\", models = [\"coder\"] }}", a.addr),
        format!("{{ url = \"http://{}/v1\", models = [\"chat\"] }}", b.addr),
    ];
    let gw = gateway_edited(list, bad_token).await;
    let resp = send(&gw, "GET", "/main/v1/models", Some(KEY), "").await;
    assert_eq!(resp.status(), 200);
    let list: Value = serde_json::from_str(&text(resp).await).unwrap();
    let ids: Vec<&str> = list["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["chat"]);
    assert_eq!((a.seen().len(), b.seen().len()), (0, 1));
}

#[tokio::test]
async fn no_key_a_wrong_key_or_another_pools_key_is_refused() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    for key in [None, Some("wrong"), Some(OTHER_POOL_KEY), Some("")] {
        let resp = send(&gw, "POST", "/main/v1/chat/completions", key, "{}").await;
        assert_eq!(resp.status(), 401, "{key:?}");
        let v: Value = serde_json::from_str(&text(resp).await).unwrap();
        assert_eq!(v["error"]["type"], "gateway");
    }
    assert!(up.seen().is_empty());
    gw.no_record().await;
}

#[tokio::test]
async fn paths_that_are_not_a_pools() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    for path in [
        "/nowhere/v1/chat/completions",
        "/main/v2/x",
        "/main/v1/",
        "/main",
        "/",
    ] {
        let resp = send(&gw, "POST", path, Some(KEY), "{}").await;
        assert_eq!(resp.status(), 404, "{path}");
    }
    assert!(up.seen().is_empty());
}

// --- Failover -------------------------------------------------------------------

/// How long after its bound a wait may be seen to end. It is read off the
/// wall clock, and a machine with more work than cores wakes a test late: a
/// 250 ms allowance was missed by up to half a second under such load
/// (#1657). So this is no measure of the bound, only a check that the wait
/// ended near it and not at the next bound up. What shows that the bound
/// fired is asserted beside its use, in a way load cannot change.
const LATE: Duration = Duration::from_secs(10);

#[tokio::test]
async fn a_server_that_cannot_be_reached_moves_to_the_next() {
    let up = upstream().await;
    let mut gw = gateway(&[closed().await, up.addr]).await;
    let resp = chat(&gw, r#"{"model":"chat"}"#).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(text(resp).await, ANSWER);
    assert_eq!(gw.record().await.tokens, counted());
}

/// Waits until `up` was asked, and then lets the clock run to `until` at once.
async fn once_asked(up: &Upstream, until: Instant) {
    let asked = timeout(WAIT_BOUND, async {
        while up.seen().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    asked.await.expect("the server was asked");
    tokio::time::pause();
    tokio::time::sleep_until(until).await;
    tokio::time::resume();
}

/// A call of `body` to the servers `before`, which cannot be reached, and then
/// to one that takes it and never answers ends at `bound` from its start, as one
/// 502 and one record, and the server after that is not asked.
async fn ends_at(bound: Duration, before: &[SocketAddr], body: &str) {
    let (up, second) = (upstream().await, upstream().await);
    let mut gw = gateway(&[before, &[up.addr, second.addr]].concat()).await;
    let began = Instant::now();
    let call = async {
        let resp = timeout(bound + LATE, chat(&gw, body)).await;
        (began.elapsed(), resp)
    };
    // The last second is a real one, so the answer has the clock it is timed by.
    let last = Duration::from_secs(1);
    let ((waited, resp), ()) = tokio::join!(call, once_asked(&up, began + bound - last));
    assert!(
        waited >= bound && waited < bound + gateway::proxy::CONNECT,
        "the call ended after {waited:?}, not at {bound:?}"
    );
    let resp = resp.expect("an answer in the time checked above");
    assert_eq!(resp.status(), 502);
    assert_eq!(resp.headers()["x-should-retry"], "false");
    assert_eq!(
        text(resp).await,
        r#"{"error":{"message":"the model server did not answer in time","type":"gateway"}}"#
    );
    let r = gw.record().await;
    assert_eq!(
        (r.status, r.tokens),
        (502, Tokens::Unknown { reason: None }),
        "the model may have run"
    );
    let line = serde_json::to_value(&r).unwrap();
    assert_eq!(line["usage"], "unknown", "{line}");
    assert!(line.get("reason").is_none(), "{line}");
    gw.no_record().await;
    gw.in_flight(NOTHING).await;
    assert_eq!((up.seen().len(), second.seen().len()), (1, 0));
}

#[tokio::test]
async fn a_server_that_never_answers_is_a_502_within_the_head_bound() {
    ends_at(Duration::from_secs(29 * 60), &[], r#"{"model":"stall"}"#).await;
}

#[tokio::test]
async fn a_stream_that_does_not_begin_is_a_502_after_110_seconds() {
    ends_at(BEGUN, &[], STALLED_STREAM).await;
}

/// The time spent on a server that cannot be reached is part of the call's.
#[tokio::test]
async fn a_server_that_hangs_after_an_unreachable_one_gets_what_is_left_of_the_time() {
    ends_at(BEGUN, &[blackhole()], STALLED_STREAM).await;
}

/// How long a stream has to begin.
const BEGUN: Duration = Duration::from_secs(110);
const STALLED_STREAM: &str = r#"{"model":"stall","stream":true}"#;

/// Only the time to begin has an end: a stream with pauses and a long answer in
/// one piece come whole, each long after its bound.
#[tokio::test]
async fn an_answer_that_has_begun_comes_whole_however_long_it_takes() {
    let one: Vec<String> = ANSWER
        .as_bytes()
        .chunks(ANSWER.len() / 5)
        .map(|c| String::from_utf8(c.to_vec()).unwrap())
        .collect();
    let cases = [
        (true, "text/event-stream", events(true), events(false)),
        (false, "application/json", one.clone(), one),
    ];
    for (stream, kind, sent, wanted) in cases {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut gw = gateway(&[listener.local_addr().unwrap()]).await;
        let body = format!(r#"{{"model":"chat","stream":{stream}}}"#);
        let begun = async {
            let (mut server, _) = listener.accept().await.unwrap();
            asked(&mut server).await;
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ntransfer-encoding: chunked\r\n\r\n"
            );
            server.write_all(head.as_bytes()).await.unwrap();
            server
        };
        let (resp, mut server) = tokio::join!(chat(&gw, &body), begun);
        assert_eq!(resp.status(), 200);
        let began = Instant::now();
        tokio::time::pause();
        let rest = async {
            for part in &sent {
                tokio::time::sleep(Duration::from_secs(400)).await;
                // An answer that was ended is what the caller's side shows.
                let part = format!("{:x}\r\n{part}\r\n", part.len());
                let _ = server.write_all(part.as_bytes()).await;
            }
            let _ = server.write_all(b"0\r\n\r\n").await;
        };
        let (got, ()) = tokio::join!(resp.into_body().collect(), rest);
        assert!(began.elapsed() > Duration::from_secs(29 * 60));
        tokio::time::resume();
        let got = got.map(|b| b.to_bytes());
        let got = got.as_deref().map(String::from_utf8_lossy);
        assert!(
            got.as_ref().is_ok_and(|g| *g == wanted.concat()),
            "{kind}: the answer was ended on its way: {got:?}"
        );
        let r = gw.record().await;
        assert_eq!((r.status, r.tokens), (200, counted()), "{kind}");
    }
}

/// Reads a call from `server` to the end of its JSON body.
async fn asked(server: &mut TcpStream) {
    let mut asked = Vec::new();
    while !asked.ends_with(b"}") {
        assert!(server.read_buf(&mut asked).await.unwrap() > 0);
    }
}

/// `x-should-retry` is on the 502 of the gateway's own bound alone.
#[tokio::test]
async fn no_other_answer_says_not_to_try_again() {
    let up = upstream().await;
    let down = upstream().await;
    down.down.store(true, std::sync::atomic::Ordering::SeqCst);
    let cases = [
        ("not reached", closed().await, "chat", 502),
        ("broke off", goes_away("").await, "chat", 502),
        ("a server's own 502", down.addr, "chat", 502),
        ("a server's own 503", up.addr, "busy503", 503),
        ("a server's own 429", up.addr, "busy429", 429),
        ("an answer", up.addr, "chat", 200),
    ];
    for (what, server, model, status) in cases {
        let gw = gateway(&[server]).await;
        let resp = chat(&gw, &format!(r#"{{"model":"{model}"}}"#)).await;
        assert_eq!(resp.status(), status, "{what}");
        let said = resp.headers().get("x-should-retry");
        assert_eq!(said, None, "{what}");
    }
}

/// A server that hangs before its list of models or inside it holds up the
/// lists of the others for 30 seconds.
#[tokio::test]
async fn a_server_that_hangs_has_30_seconds_for_its_list_of_models() {
    const PART: &str = "HTTP/1.1 200 OK\r\ncontent-length: 99\r\n\r\n{";
    for sent in ["", PART] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hangs = listener.local_addr().unwrap();
        let up = upstream().await;
        let gw = gateway_models(&[(hangs, Some(&["chat"])), (up.addr, Some(&["coder"]))]).await;
        let began = Instant::now();
        let bound = Duration::from_secs(30);
        let call = async {
            let asked = send(&gw, "GET", "/main/v1/models", Some(KEY), "");
            let resp = timeout(bound + LATE, asked).await;
            (began.elapsed(), resp)
        };
        let hang = async {
            let (mut server, _) = listener.accept().await.unwrap();
            assert!(server.read(&mut [0; 4096]).await.unwrap() > 0);
            server.write_all(sent.as_bytes()).await.unwrap();
            // The part sent is at the gateway before the clock runs.
            tokio::time::sleep(Duration::from_millis(200)).await;
            tokio::time::pause();
            tokio::time::sleep_until(began + bound - Duration::from_secs(1)).await;
            tokio::time::resume();
            server
        };
        let ((waited, resp), _server) = tokio::join!(call, hang);
        assert!(
            waited >= bound && waited < bound + gateway::proxy::CONNECT,
            "the list came after {waited:?}, not at {bound:?}"
        );
        let resp = resp.expect("an answer in the time checked above");
        let list: Value = serde_json::from_str(&text(resp).await).unwrap();
        assert_eq!(list["data"].as_array().unwrap().len(), 1, "{list}");
        assert_eq!(list["data"][0]["id"], "coder", "{list}");
    }
}

#[tokio::test]
async fn an_answer_without_a_stream_may_begin_after_150_seconds() {
    for servers in [1, 2] {
        let (up, second) = (upstream().await, upstream().await);
        let mut gw = gateway(&[up.addr, second.addr][..servers]).await;
        let (resp, ()) = tokio::join!(chat(&gw, r#"{"model":"stall"}"#), async {
            once_asked(&up, Instant::now() + Duration::from_secs(150)).await;
            up.gate.notify_one();
        });
        let status = resp.status();
        assert_eq!((status.as_u16(), text(resp).await), (200, ANSWER.into()));
        let r = gw.record().await;
        assert_eq!((r.status, r.tokens), (200, counted()));
        gw.no_record().await;
        assert_eq!((up.seen().len(), second.seen().len()), (1, 0));
    }
}

/// The wait for an answer without a stream is as long as its caller's: the
/// connection to the model server closes when the caller's does.
#[tokio::test]
async fn a_caller_that_leaves_after_150_seconds_ends_the_call_to_the_server() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut gw = gateway(&[listener.local_addr().unwrap()]).await;
    let body = r#"{"model":"chat"}"#;
    let caller = gw.socket(body.len(), body).await;
    let (mut server, _) = listener.accept().await.unwrap();
    asked(&mut server).await;
    tokio::time::pause();
    tokio::time::sleep(Duration::from_secs(150)).await;
    tokio::time::resume();
    gw.in_flight(open("chat", 1)).await;
    drop(caller);
    let end = timeout(LATE, server.read(&mut [0; 1])).await;
    assert!(
        matches!(end, Ok(Ok(0))),
        "the call to the model server goes on without its caller: {end:?}"
    );
    let r = gw.record().await;
    assert_eq!((r.status, r.tokens), (499, Tokens::unknown(Unread::Gone)));
    gw.no_record().await;
    gw.in_flight(NOTHING).await;
}

#[tokio::test]
async fn a_server_that_will_not_connect_is_passed_over_within_the_connect_bound() {
    let connect = gateway::proxy::CONNECT;
    let head = gateway::proxy::HEAD;
    let up = upstream().await;
    let mut gw = gateway(&[blackhole(), up.addr]).await;
    // From before the request is sent, so the whole connect wait is in the
    // figure.
    let began = std::time::Instant::now();
    let resp = chat(&gw, r#"{"model":"chat"}"#).await;
    let waited = began.elapsed();
    // The clock aside, this answer is the connect bound's doing. The only
    // other bound on the wait is the head one, and it answers 502 and asks
    // no next server, as the test above shows. So a connect that was not
    // given up cannot end in the second server's answer.
    assert_eq!(resp.status(), 200, "the second server serves it");
    assert_eq!(text(resp).await, ANSWER);
    assert_eq!(up.seen().len(), 1);
    // And it was the bound that gave it up, not a refusal: a timer never
    // fires early, however busy the machine, so the wait is never under the
    // bound, and a connect that failed at once would be.
    assert!(
        waited >= connect,
        "the pool moved on before the connect bound, so the bound was not what \
         ended the wait: {waited:?}"
    );
    assert!(
        waited < connect + LATE,
        "the connect bound of {connect:?} did not fire: {waited:?}"
    );
    // Were the two as far apart as the head bound, the check above could
    // pass on a wait the head bound ended.
    assert!(
        connect + LATE < head,
        "the late allowance reaches the head bound"
    );
    assert_eq!(gw.record().await.tokens, counted());
}

/// The model servers are https. A connector built by hand refuses any
/// scheme but http unless told otherwise, and every request then failed at
/// once as unreachable, from 0.7.7 on.
#[tokio::test]
async fn an_https_server_is_dialled() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let gw = gateway_at(&[format!("https://{addr}/v1")]).await;
    let dialled = tokio::spawn(async move { listener.accept().await.is_ok() });
    // The handshake fails, as nothing here speaks TLS: only the dial counts.
    let _ = chat(&gw, r#"{"model":"chat"}"#).await;
    let dialled = tokio::time::timeout(Duration::from_secs(5), dialled).await;
    assert!(
        matches!(dialled, Ok(Ok(true))),
        "the gateway never connected to an https server"
    );
}

#[tokio::test]
async fn no_server_reached_is_the_gateways_502() {
    let mut gw = gateway(&[closed().await, closed().await]).await;
    let resp = chat(&gw, r#"{"model":"chat"}"#).await;
    assert_eq!(resp.status(), 502);
    let v: Value = serde_json::from_str(&text(resp).await).unwrap();
    assert_eq!(v["error"]["type"], "gateway");
    let r = gw.record().await;
    assert_eq!((r.status, r.tokens), (502, Tokens::None));
}

#[tokio::test]
async fn a_pool_with_no_server_is_the_gateways_503() {
    let mut gw = gateway(&[]).await;
    let resp = chat(&gw, r#"{"model":"chat"}"#).await;
    assert_eq!(resp.status(), 503);
    let v: Value = serde_json::from_str(&text(resp).await).unwrap();
    assert_eq!(v["error"]["type"], "gateway");
    assert_eq!(
        v["error"]["message"],
        "the pool has no model server configured"
    );
    let r = gw.record().await;
    assert_eq!((r.status, r.tokens), (503, Tokens::None));
    assert_eq!(r.model.as_deref(), Some("chat"));
}

#[tokio::test]
async fn a_pool_with_no_server_still_wants_a_key() {
    let gw = gateway(&[]).await;
    let resp = send(&gw, "POST", "/main/v1/chat/completions", None, "{}").await;
    assert_eq!(resp.status(), 401);
}

// --- The retired cluster route ---------------------------------------------------

/// `/v1/cluster` was passed through read-only and not counted, for tehas's
/// energy view. Energy use left tehas core in 2.0 and the route was retired:
/// it is now a request like any other, forwarded and recorded.
#[tokio::test]
async fn cluster_is_a_request_like_any_other() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = send_with(
        gw.addr,
        "POST",
        "/main/v1/cluster",
        Some(KEY),
        &[("x-tehas-issue", "378")],
        "{}",
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert_eq!(text(resp).await, CLUSTER);
    assert_eq!(up.seen()[0].method, "POST");
    let r = gw.record().await;
    assert_eq!((r.status, r.issue), (200, Some(378)));
    gw.no_record().await;
}

#[tokio::test]
async fn the_query_string_goes_on() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    send(&gw, "GET", "/main/v1/models?limit=2", Some(KEY), "").await;
    assert_eq!(up.seen()[0].path, "/v1/models?limit=2");
}

/// A model server that writes down each request's first line as it stood
/// on the wire, read by nothing that could tidy it.
async fn writes_down() -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    keeps(|head| head.lines().next().unwrap_or_default().to_owned()).await
}

/// [`writes_down`] with the whole head of each request.
async fn writes_heads() -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    keeps(str::to_owned).await
}

/// A model server that keeps `part` of each request's head.
async fn keeps(part: fn(&str) -> String) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let kept = lines.clone();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            let kept = kept.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0; 4096];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                // What came along of the body is no part of the head.
                let end = head.find("\r\n\r\n").map_or(head.len(), |at| at + 4);
                let head = &head[..end];
                kept.lock().unwrap().push(part(head));
                let _ = s
                    .write_all(
                        b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\
                          content-length: 2\r\nconnection: close\r\n\r\n{}",
                    )
                    .await;
            });
        }
    });
    (addr, lines)
}

/// What stands after `/v1/` is a plain path, read raw, decoded once or
/// decoded twice. The refusal names the double slash, which a person's own
/// tool sends when its base address ends in a slash.
#[tokio::test]
async fn a_path_that_is_not_plain_is_refused_and_no_server_is_asked() {
    let (server, lines) = writes_down().await;
    let mut gw = gateway(&[server]).await;
    let mut sent_on = Vec::new();
    let mut answers = Vec::new();
    for rest in [
        // A dot part, first, in the middle and last.
        "../other",
        "models/../../other",
        "models/..",
        "./models",
        "models/.",
        // The same with the dots, the slash or both escaped.
        "%2e%2e/other",
        "%2E%2e/other",
        ".%2e/other",
        "..%2fother",
        "..%2Fother",
        "models%2f..%2f..%2fother",
        "%2e%2e%2fother",
        "%2e/models",
        // Escaped twice.
        "%252e%252e/other",
        "..%252fother",
        "models/a%252fb",
        "models/50%25-pruned",
        "%25%32%65%25%32%65/other",
        // A percent sign that begins no escape.
        "%2%65%2%65/other",
        "models/a%zz",
        "models/a%",
        "%u002e%u002e/other",
        "%+e%+e/other",
        // A backslash.
        "..\\other",
        "models\\..\\..\\other",
        "..%5cother",
        "..%5Cother",
        // An empty part.
        "/other",
        "models//x",
        "models%2f%2fx",
        "models/%2fx",
        "models/%2Fdata%2Fllama",
        "/chat/completions",
        "models//",
        "/",
        "models%2f",
        "models%2F",
        "models/%2f",
        "models%2f/",
        "../",
        "models/../",
        // A part that is empty or dots up to a `;`, a `?` or a `#`, or but
        // for the spaces around it.
        "..;/other",
        "..%20",
        "%20..%20%20/other",
        ".%2e%c2%a0/other",
        "models/%20",
        "models/;x",
        ";x/models",
        "models/%3fx",
        "%23x/models",
        "..;a=b/other",
        "..%3b/other",
        "..%3fx/other",
        "..%23x/other",
        // A control character, and bytes that are not UTF-8.
        "..%00/other",
        "..%7f/other",
        "..%c2%85/other",
        "models/a%c2%80b",
        ".%09./other",
        "models/a%0d%0ab",
        "%c0%ae%c0%ae/other",
        "models/a%ff",
        "models/a%FFb",
    ] {
        let asked_before = lines.lock().unwrap().len();
        let path = format!("/main/v1/{rest}");
        let resp = send(&gw, "GET", &path, Some(KEY), "").await;
        let status = resp.status().as_u16();
        let said = text(resp).await;
        if let Some(line) = lines.lock().unwrap().get(asked_before) {
            sent_on.push(line.clone());
        } else if status != 400 || said != PATH_REFUSAL {
            answers.push(format!("{rest}: {status} {said}"));
        }
    }
    assert_eq!(sent_on, Vec::<String>::new(), "the server got these");
    assert_eq!(answers, Vec::<String>::new(), "refused in other words");
    gw.no_record().await;
}

const PATH_REFUSAL: &str = r#"{"error":{"message":"the path after /v1/ is read with its escapes decoded and may hold no double slash, no empty, . or .. part, no backslash, no percent sign, no control character and nothing but UTF-8; for a double slash, take the last slash off the base URL","type":"gateway"}}"#;

/// A call that works goes on as it was written, one escaped slash in the
/// name of a model too: the gateway judges the path and never rewrites it.
#[tokio::test]
async fn a_path_under_v1_goes_on_byte_for_byte() {
    let (server, lines) = writes_down().await;
    let gw = gateway(&[server]).await;
    for rest in [
        "models",
        "chat/completions",
        "models/org%2Fname",
        "models/org%2fname",
        "models/org/name",
        "models/org%2Fname%2Fpart",
        "models/name:tag",
        "models/name%3Atag",
        "models/v1.5..final",
        "models/...",
        "models/.hidden",
        "models/a;b",
        "models/a%20b",
        "models/caf%C3%A9",
        "models/@org",
        // One plain slash at the end.
        "models/",
    ] {
        lines.lock().unwrap().clear();
        let path = format!("/main/v1/{rest}");
        let resp = send(&gw, "GET", &path, Some(KEY), "").await;
        assert_eq!(resp.status(), 200, "{rest}");
        assert_eq!(
            *lines.lock().unwrap(),
            [format!("GET /v1/{rest} HTTP/1.1")],
            "{rest}"
        );
    }
}

/// A query stays a query: dots and slashes in it name no place, so it goes
/// on as it was written.
#[tokio::test]
async fn a_query_with_dots_and_slashes_stays_the_query() {
    let (server, lines) = writes_down().await;
    let gw = gateway(&[server]).await;
    let query = "after=/../../other&x=%2e%2e%2f&y=a?b\\c&z=%252e";
    let path = format!("/main/v1/models?{query}");
    let resp = send(&gw, "GET", &path, Some(KEY), "").await;
    assert_eq!(resp.status(), 200);
    assert_eq!(
        *lines.lock().unwrap(),
        [format!("GET /v1/models?{query} HTTP/1.1")]
    );
}

/// The same rule for every method, for a pool whose servers name their
/// models, and before a byte of the body is read. A caller with no key
/// gets the 401 it always got.
#[tokio::test]
async fn the_path_is_judged_for_every_route_of_a_pool() {
    let (server, lines) = writes_down().await;
    let gw = gateway_models(&[(server, Some(&["chat"]))]).await;
    let body = r#"{"model":"chat"}"#;
    let mut wrong = Vec::new();
    for method in [
        "GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "TRACE",
    ] {
        let resp = send(&gw, method, "/main/v1/../other", Some(KEY), body).await;
        let status = resp.status().as_u16();
        let said = text(resp).await;
        // The answer to a HEAD has no body.
        let right = if method == "HEAD" { "" } else { PATH_REFUSAL };
        if status != 400 || said != right {
            wrong.push(format!("{method}: {status} {said}"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
    // A body that never comes: the answer does not wait for it.
    let mut s = TcpStream::connect(gw.addr).await.unwrap();
    let head = format!(
        "POST /main/v1/../other HTTP/1.1\r\nhost: gw\r\n\
         authorization: Bearer {KEY}\r\ncontent-length: 10\r\n\r\n"
    );
    s.write_all(head.as_bytes()).await.unwrap();
    let mut first = [0; 12];
    timeout(WAIT_BOUND, s.read_exact(&mut first))
        .await
        .expect("an answer before the body")
        .unwrap();
    assert_eq!(&first, b"HTTP/1.1 400");
    let resp = send(&gw, "GET", "/main/v1/../other", None, "").await;
    assert_eq!(resp.status(), 401);
    assert_eq!(*lines.lock().unwrap(), Vec::<String>::new());
}

/// `head` sent as it stands, and all that came back.
async fn raw(gw: &Gw, head: &str) -> String {
    let mut s = TcpStream::connect(gw.addr).await.unwrap();
    s.write_all(head.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    timeout(WAIT_BOUND, s.read_to_end(&mut got))
        .await
        .expect("the answer ends")
        .unwrap();
    String::from_utf8_lossy(&got).into_owned()
}

/// Neither is a call to a model. The key is asked for first, as for every
/// method.
#[tokio::test]
async fn trace_and_connect_are_refused_and_no_server_is_asked() {
    let (server, heads) = writes_heads().await;
    let gw = gateway(&[server]).await;
    let mut wrong = Vec::new();
    for method in ["TRACE", "CONNECT"] {
        for (key, status) in [(KEY, "400"), ("no-key-of-ours", "401")] {
            let got = raw(
                &gw,
                &format!(
                    "{method} /main/v1/models HTTP/1.1\r\nhost: gw\r\n\
                     authorization: Bearer {key}\r\nconnection: close\r\n\r\n"
                ),
            )
            .await;
            if !got.starts_with(&format!("HTTP/1.1 {status} ")) {
                wrong.push(format!("{method} was answered {got:?}, not {status}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(*heads.lock().unwrap(), Vec::<String>::new());
}

/// The names of the headers in a request's `head`.
fn names(head: &str) -> Vec<&str> {
    let lines = head.lines().skip(1);
    lines.filter_map(|l| Some(l.split_once(':')?.0)).collect()
}

/// A header that names another path, host or method, or the way the request
/// came, stays with the gateway, spelled with `-` or with `_`. So do a
/// cookie and what the caller's own `Connection` names. The caller's other
/// headers go on. The list of models is asked for in the same way.
#[tokio::test]
async fn headers_that_speak_of_the_way_do_not_go_on() {
    let kept_back = [
        "x-original-url",
        "x-original-uri",
        "x-original-host",
        "x-original-method",
        "X_Original_URL",
        "x-rewrite-url",
        "x-override-url",
        "x-http-method-override",
        "x-http-method",
        "x-method-override",
        "x-http-host-override",
        "x-host",
        "x-envoy-original-dst-host",
        "x-envoy-original-path",
        "forwarded",
        "x-forwarded",
        "x-forwarded-for",
        "x-forwarded-host",
        "x-forwarded-path",
        "x-forwarded-port",
        "x-forwarded-prefix",
        "x-forwarded-proto",
        "x-forwarded-server",
        "x-forwarded-uri",
        "X_Forwarded_Host",
        "x-real-ip",
        "SCRIPT_NAME",
        "path-info",
        "via",
        "cookie",
        "max-forwards",
        "x-named-one",
        "x-named-two",
        "x-named-three",
    ];
    let goes_on = ["x-session-affinity", "traceparent", "x-trace", "user-agent"];
    let mut head =
        format!("GET /main/v1/models HTTP/1.1\r\nhost: gw\r\nauthorization: Bearer {KEY}\r\n");
    for name in kept_back.iter().chain(&goes_on) {
        head.push_str(&format!("{name}: 1\r\n"));
    }
    head.push_str(
        "connection: close, X-Named-One\r\nconnection: x-named-two\r\n\
         connection: \u{e9}, x-named-three\r\n\r\n",
    );
    for models in [None, Some(&["chat"][..])] {
        let (server, heads) = writes_heads().await;
        let gw = gateway_models(&[(server, models)]).await;
        raw(&gw, &head).await;
        let heads = heads.lock().unwrap();
        assert_eq!(heads.len(), 1, "the server is asked once");
        let got = names(&heads[0]);
        let went: Vec<_> = kept_back
            .iter()
            .filter(|n| got.contains(&n.to_lowercase().as_str()))
            .collect();
        assert_eq!(went, Vec::<&&str>::new(), "the server got these");
        let lost: Vec<_> = goes_on.iter().filter(|n| !got.contains(n)).collect();
        assert_eq!(lost, Vec::<&&str>::new(), "the server did not get these");
    }
}

/// An API key header whose value is the key the call came with, bare or as a
/// bearer, stays with the gateway. Any other value of these headers goes on
/// as it came.
#[tokio::test]
async fn an_api_key_header_with_the_callers_key_stays_here() {
    let (server, heads) = writes_heads().await;
    let gw = gateway(&[server]).await;
    let ask = async |lines: &str| {
        let head = format!(
            "GET /main/v1/models HTTP/1.1\r\nhost: gw\r\nauthorization: Bearer {KEY}\r\n\
             {lines}connection: close\r\n\r\n"
        );
        raw(&gw, &head).await;
        let head = heads.lock().unwrap().pop().expect("the server is asked");
        let mut got: Vec<String> = head
            .lines()
            .skip(1)
            .filter(|l| {
                !l.is_empty() && !l.starts_with("host:") && !l.starts_with("authorization:")
            })
            .map(str::to_owned)
            .collect();
        got.sort_unstable();
        got
    };
    for name in ["x-api-key", "api-key", "X_Api_Key", "API_KEY"] {
        for value in [
            KEY.to_owned(),
            format!("Bearer {KEY}"),
            format!("Bearer  {KEY} "),
        ] {
            let got = ask(&format!("{name}: {value}\r\n")).await;
            assert_eq!(got, Vec::<String>::new(), "{name}: {value}");
        }
        let low = name.to_lowercase();
        for value in [
            "a-key-of-their-own".to_owned(),
            "Bearer a-key-of-their-own".to_owned(),
            format!("{KEY}x"),
            format!("x{KEY}"),
            KEY[1..].to_owned(),
            KEY.to_uppercase(),
            "\u{e9}".to_owned(),
            String::new(),
        ] {
            let got = ask(&format!("{name}: {value}\r\n")).await;
            assert_eq!(got, [format!("{low}: {value}")]);
        }
        let got = ask(&format!("{name}: one\r\n{name}: {KEY}\r\n{name}: two\r\n")).await;
        assert_eq!(got, [format!("{low}: one"), format!("{low}: two")]);
        let got = ask(&format!("{name}: one\r\nconnection: {name}\r\n")).await;
        assert_eq!(got, Vec::<String>::new(), "{name}, named by Connection");
    }
}

/// The usage is read from the answer, so no spelling of the header that
/// asks for a packed one goes on.
#[tokio::test]
async fn no_spelling_of_accept_encoding_goes_on() {
    let (server, heads) = writes_heads().await;
    let gw = gateway(&[server]).await;
    for name in ["accept-encoding", "Accept_Encoding"] {
        let head = format!(
            "GET /main/v1/models HTTP/1.1\r\nhost: gw\r\nauthorization: Bearer {KEY}\r\n\
             {name}: gzip\r\nconnection: close\r\n\r\n"
        );
        raw(&gw, &head).await;
        let head = heads.lock().unwrap().pop().expect("the server is asked");
        assert!(!head.contains("gzip"), "{head}");
    }
}

/// What the caller's `Connection` names takes away the caller's own headers
/// alone. What the gateway sets itself, the server's token before all, goes
/// on whatever is named.
#[tokio::test]
async fn connection_takes_nothing_of_the_gateways_own() {
    let (server, heads) = writes_heads().await;
    let gw = gateway(&[server]).await;
    let body = r#"{"model":"chat"}"#;
    let head = format!(
        "POST /main/v1/chat/completions HTTP/1.1\r\nhost: gw\r\n\
         authorization: Bearer {KEY}\r\ncontent-length: {}\r\n\
         connection: Authorization, host,content-length\r\n\
         connection: close, transfer-encoding, , no good\r\n\r\n{body}",
        body.len()
    );
    let got = raw(&gw, &head).await;
    assert!(got.starts_with("HTTP/1.1 200 "), "{got}");
    let heads = heads.lock().unwrap();
    let mut lines: Vec<&str> = heads[0].lines().skip(1).filter(|l| !l.is_empty()).collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            format!("authorization: Bearer {TOKEN}"),
            format!("content-length: {}", body.len()),
            format!("host: {server}"),
        ]
    );
}

// --- What is in flight ----------------------------------------------------------

fn open(model: &str, requests: u64) -> Vec<Row> {
    vec![Row {
        caller: "factory-a".into(),
        project: None,
        pool: "main".into(),
        model: model.into(),
        requests,
    }]
}

const NOTHING: Vec<Row> = Vec::new();

#[tokio::test]
async fn a_request_counts_while_the_server_has_not_answered() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    let (resp, ()) = tokio::join!(chat(&gw, r#"{"model":"stall"}"#), async {
        gw.in_flight(open("stall", 1)).await;
        up.gate.notify_one();
    });
    assert_eq!(text(resp).await, ANSWER);
    gw.in_flight(NOTHING).await;
}

#[tokio::test]
async fn a_finished_stream_counts_until_it_ends() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"slow","stream":true}"#).await;
    let mut body = resp.into_body();
    body.frame().await.unwrap().unwrap();
    assert_eq!(gw.live.rows(), open("slow", 1));
    up.gate.notify_one();
    while let Some(f) = body.frame().await {
        f.unwrap();
    }
    gw.record().await;
    gw.in_flight(NOTHING).await;
}

#[tokio::test]
async fn requests_at_once_are_added_up() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    let body = r#"{"model":"slow","stream":true}"#;
    let (a, b) = tokio::join!(chat(&gw, body), chat(&gw, body));
    gw.in_flight(open("slow", 2)).await;
    drop((a, b));
    gw.in_flight(NOTHING).await;
}

#[tokio::test]
async fn a_finished_answer_or_a_busy_one_ends_the_count() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    for model in ["chat", "busy429", "busy503"] {
        let resp = chat(&gw, &format!(r#"{{"model":"{model}"}}"#)).await;
        text(resp).await;
        gw.in_flight(NOTHING).await;
    }
}

#[tokio::test]
async fn an_answer_nobody_reads_still_ends_the_count_when_it_is_let_go() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    drop(chat(&gw, r#"{"model":"chat"}"#).await);
    gw.in_flight(NOTHING).await;
}

#[tokio::test]
async fn a_stream_the_server_ends_early_ends_the_count() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    text(chat(&gw, r#"{"model":"cut","stream":true}"#).await).await;
    gw.in_flight(NOTHING).await;
}

#[tokio::test]
async fn a_caller_that_hangs_up_mid_stream_ends_the_count() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    let resp = chat(&gw, r#"{"model":"slow","stream":true}"#).await;
    let mut body = resp.into_body();
    body.frame().await.unwrap().unwrap();
    gw.in_flight(open("slow", 1)).await;
    drop(body);
    gw.in_flight(NOTHING).await;
}

#[tokio::test]
async fn a_caller_that_hangs_up_before_the_headers_ends_the_count() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    let body = r#"{"model":"stall"}"#;
    let socket = gw.socket(body.len(), body).await;
    gw.in_flight(open("stall", 1)).await;
    drop(socket);
    gw.in_flight(NOTHING).await;
}

#[tokio::test]
async fn a_caller_that_hangs_up_before_the_headers_is_unknown() {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let body = r#"{"model":"stall"}"#;
    let socket = gw.socket(body.len(), body).await;
    gw.in_flight(open("stall", 1)).await;
    drop(socket);
    let r = gw.record().await;
    assert_eq!(r.tokens, Tokens::unknown(Unread::Gone));
    assert_eq!(r.status, 499);
    assert_eq!(r.model.as_deref(), Some("stall"));
    gw.no_record().await;
}

#[tokio::test]
async fn a_request_whose_body_never_arrives_is_not_counted() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    let socket = gw.socket(100, r#"{"model":"m""#).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(gw.live.rows(), NOTHING);
    drop(socket);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(gw.live.rows(), NOTHING);
    assert!(up.seen().is_empty());
}

#[tokio::test]
async fn no_server_reached_ends_the_count() {
    let mut gw = gateway(&[closed().await, closed().await]).await;
    let resp = chat(&gw, r#"{"model":"chat"}"#).await;
    assert_eq!(resp.status(), 502);
    gw.record().await;
    gw.in_flight(NOTHING).await;
}

#[tokio::test]
async fn a_server_that_goes_away_before_answering_ends_the_count() {
    let server = goes_away("").await;
    let mut gw = gateway(&[server]).await;
    let resp = chat(&gw, r#"{"model":"chat"}"#).await;
    assert_eq!(resp.status(), 502);
    let v: Value = serde_json::from_str(&text(resp).await).unwrap();
    assert_eq!(v["error"]["message"], "the model server's answer broke off");
    assert_eq!(gw.record().await.status, 502);
    gw.in_flight(NOTHING).await;
}

#[tokio::test]
async fn a_server_that_breaks_off_mid_answer_ends_the_count() {
    let server = goes_away(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
         transfer-encoding: chunked\r\n\r\n5\r\ndata:\r\n",
    )
    .await;
    let mut gw = gateway(&[server]).await;
    let resp = chat(&gw, r#"{"model":"chat","stream":true}"#).await;
    assert_eq!(resp.status(), 200);
    assert!(resp.into_body().collect().await.is_err());
    assert_eq!(gw.record().await.tokens, Tokens::unknown(Unread::Broken));
    gw.in_flight(NOTHING).await;
}

#[tokio::test]
async fn refused_requests_are_not_counted() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    for (method, path, key, status) in [
        ("POST", "/main/v1/chat/completions", None, 401),
        ("POST", "/nowhere/v1/chat/completions", Some(KEY), 404),
    ] {
        let resp = send(&gw, method, path, key, "{}").await;
        assert_eq!(resp.status(), status);
        assert_eq!(gw.live.rows(), NOTHING);
    }
}

/// Run a gateway's traffic beside a writer of `live.json` at `path`, and check
/// each answer and request byte for byte. Answers the writer, still running.
async fn forward_beside_the_writer(path: std::path::PathBuf) -> tokio::task::JoinHandle<()> {
    let up = upstream().await;
    let mut gw = gateway(&[up.addr]).await;
    let writer = tokio::spawn(gateway::live::write(
        path,
        gw.live.clone(),
        Duration::from_millis(1),
    ));

    let body = r#"{"model":"chat","messages":[{"role":"user","content":"hello"}]}"#;
    let resp = chat(&gw, body).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(text(resp).await, ANSWER);
    assert_eq!(up.seen()[0].body, body.as_bytes());
    assert_eq!(gw.record().await.tokens, counted());

    let body = r#"{"model":"chat","stream":true,"stream_options":{"include_usage":true}}"#;
    assert_eq!(text(chat(&gw, body).await).await, events(true).concat());
    assert_eq!(up.seen()[1].body, body.as_bytes());
    assert_eq!(gw.record().await.tokens, counted());

    let resp = chat(&gw, r#"{"model":"chat","stream":true}"#).await;
    assert_eq!(text(resp).await, events(false).concat());
    assert_eq!(gw.record().await.tokens, counted());

    let resp = chat(&gw, r#"{"model":"busy429"}"#).await;
    assert_eq!(resp.status(), 429);
    assert_eq!(resp.headers()["retry-after"], "7");
    assert_eq!(text(resp).await, BUSY_429);

    assert!(!writer.is_finished());
    writer
}

#[tokio::test]
async fn forwarding_is_unchanged_beside_the_writer() {
    // A writer may still put a file back after its abort; the directory's
    // removal ignores that.
    let dir = testing::TestDir::new("gateway-beside");
    let path = dir.join("live.json");
    let writer = forward_beside_the_writer(path.clone()).await;
    // The traffic can finish before the writer's first rename.
    let written = timeout(WAIT_BOUND, async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    });
    assert!(written.await.is_ok(), "{} never written", path.display());
    writer.abort();
}

#[tokio::test]
async fn a_live_file_that_cannot_be_written_does_not_touch_a_request() {
    let dir = testing::TestDir::new("gateway-no-such");
    let path = dir.join("missing").join("live.json");
    let writer = forward_beside_the_writer(path.clone()).await;
    writer.abort();
    assert!(!path.exists());
}

#[tokio::test]
async fn records_are_written_as_lines() {
    let dir = testing::TestDir::new("gateway-records");
    let path = dir.join("records.jsonl");
    let (tx, rx) = mpsc::unbounded_channel();
    let writer = tokio::spawn({
        let path = path.clone();
        async move {
            gateway::records::write(
                &path,
                gateway::records::ROTATE_BYTES,
                rx,
                Default::default(),
                chrono::Utc::now,
                |p: &std::path::Path| p.exists(),
            )
            .await
        }
    });
    let r = Record {
        time: chrono::Utc::now(),
        caller: "a".into(),
        project: None,
        issue: None,
        pool: "main".into(),
        model: None,
        status: 200,
        stream: false,
        tokens: Tokens::unknown(Unread::TooBig),
        ended: None,
    };
    tx.send(r.clone()).unwrap();
    tx.send(r.clone()).unwrap();
    drop(tx);
    writer.await.unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<Record> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines, vec![r.clone(), r]);
}

fn a_record() -> Record {
    Record {
        // A fixed moment, so every record is byte-identical: the measured
        // line and the lines sent have the same length. The wall clock
        // serialises with 0, 3, 6 or 9 fraction digits, and a short sample
        // undercounts every line by up to six bytes.
        time: chrono::DateTime::parse_from_rfc3339("2026-11-03T12:00:00.123456789Z")
            .unwrap()
            .with_timezone(&chrono::Utc),
        caller: "a".into(),
        project: None,
        issue: None,
        pool: "main".into(),
        model: None,
        status: 200,
        stream: false,
        tokens: Tokens::unknown(Unread::TooBig),
        ended: None,
    }
}

/// A directory of its own for one test, empty.
fn records_dir(name: &str) -> testing::TestDir {
    testing::TestDir::new(&format!("gateway-{name}"))
}

#[tokio::test]
async fn a_full_records_file_is_rotated_and_no_line_is_split() {
    let dir = records_dir("rotate");
    let path = dir.join("records.jsonl");
    let line = serde_json::to_vec(&a_record()).unwrap().len() as u64 + 1;
    // Room for two lines a file, and five lines written.
    let (tx, rx) = mpsc::unbounded_channel();
    let writer = tokio::spawn({
        let path = path.clone();
        async move {
            gateway::records::write(
                &path,
                2 * line,
                rx,
                Default::default(),
                stepping_clock(),
                |p: &std::path::Path| p.exists(),
            )
            .await
        }
    });
    for _ in 0..5 {
        tx.send(a_record()).unwrap();
    }
    drop(tx);
    writer.await.unwrap();

    // The gaps file and its lock lie beside the records files.
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("records"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 3, "{files:?}");
    assert_eq!(files.last().unwrap(), "records.jsonl", "{files:?}");
    let mut total = 0;
    for name in &files {
        let text = std::fs::read_to_string(dir.join(name)).unwrap();
        for l in text.lines() {
            serde_json::from_str::<Record>(l).unwrap();
            total += 1;
        }
        assert!(text.len() as u64 <= 2 * line, "{name}: {text}");
    }
    assert_eq!(total, 5);
    // Rotated files are named by when, so they sort by age.
    assert!(files[0].starts_with("records-") && files[0].ends_with(".jsonl"));
    assert!(files[1].starts_with("records-") && files[1] > files[0]);
}

#[test]
fn a_rotated_name_that_is_taken_moves_on_and_still_sorts_by_age() {
    let dir = records_dir("rotated-name");
    let path = dir.join("records.jsonl");
    let at = chrono::DateTime::parse_from_rfc3339("2026-11-03T12:00:07Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let first = gateway::records::rotated_name(&path, at, &|p: &std::path::Path| p.exists());
    assert_eq!(first, dir.join("records-20261103T120007.000Z.jsonl"));
    std::fs::write(&first, "").unwrap();
    let second = gateway::records::rotated_name(&path, at, &|p: &std::path::Path| p.exists());
    assert_eq!(second, dir.join("records-20261103T120007.001Z.jsonl"));
    assert!(second > first);
}

/// The name is decided on the given probe alone: here it disagrees with what
/// is on disk, both ways.
#[test]
fn a_rotated_name_goes_by_the_given_probe_not_the_disk() {
    let dir = records_dir("rotated-probe");
    let path = dir.join("records.jsonl");
    let at = chrono::DateTime::parse_from_rfc3339("2026-11-03T12:00:07Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let first = dir.join("records-20261103T120007.000Z.jsonl");
    let second = dir.join("records-20261103T120007.001Z.jsonl");
    std::fs::write(&first, "").unwrap();
    assert_eq!(gateway::records::rotated_name(&path, at, &|_| false), first);
    std::fs::remove_file(&first).unwrap();
    assert_eq!(
        gateway::records::rotated_name(&path, at, &|p| p == first),
        second
    );
}

/// A clock that starts at 12:00:00 on 3 November 2026 and is one second on
/// at each read, so a moment read anywhere else shows in what comes after.
fn stepping_clock() -> impl Fn() -> chrono::DateTime<chrono::Utc> + Send + Sync + 'static {
    let start = chrono::DateTime::parse_from_rfc3339("2026-11-03T12:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let reads = std::sync::atomic::AtomicI64::new(0);
    move || {
        let n = reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        start + chrono::TimeDelta::seconds(n)
    }
}

/// Here the writer reads the clock when it starts, after each of its two
/// writes and at its one rotation, and asks the probe for each name of that
/// rotation. It takes all of them from its caller.
#[tokio::test]
async fn the_writer_takes_its_clock_and_its_probe_from_the_caller() {
    let dir = records_dir("injected");
    let path = dir.join("records.jsonl");
    let line = serde_json::to_vec(&a_record()).unwrap().len() as u64 + 1;
    let watch = gateway::records::Watch::default();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(a_record()).unwrap();
    tx.send(a_record()).unwrap();
    drop(tx);
    let exists = {
        let asked = asked.clone();
        // The first name is taken as far as the probe says. It is not on disk.
        move |p: &std::path::Path| {
            let mut asked = asked.lock().unwrap();
            asked.push(p.to_owned());
            asked.len() == 1
        }
    };
    // Room for one line a file, so the second record rotates the first out.
    gateway::records::write(&path, line, rx, watch.clone(), stepping_clock(), exists).await;

    // Reads: the start is :00, the first write :01, the rotation :02 and the
    // second write :03.
    let taken = dir.join("records-20261103T120002.000Z.jsonl");
    let rotated = dir.join("records-20261103T120002.001Z.jsonl");
    assert_eq!(*asked.lock().unwrap(), [taken.clone(), rotated.clone()]);
    assert!(rotated.exists() && !taken.exists());
    assert_eq!(watch.get().written.as_deref(), Some("2026-11-03T12:00:03Z"));
}

/// A failure begins at the moment its caller's clock gives.
#[tokio::test]
async fn the_writer_takes_the_start_of_a_failure_from_the_caller() {
    let dir = records_dir("injected-failure");
    // A directory where the file should be: every open fails.
    let path = dir.join("records.jsonl");
    std::fs::create_dir(&path).unwrap();
    let watch = gateway::records::Watch::default();
    let (tx, rx) = mpsc::unbounded_channel::<Record>();
    drop(tx);
    gateway::records::write(
        &path,
        gateway::records::ROTATE_BYTES,
        rx,
        watch.clone(),
        stepping_clock(),
        |_: &std::path::Path| false,
    )
    .await;
    // Reads: the start is :00 and the failure to open :01.
    assert_eq!(watch.get().since.as_deref(), Some("2026-11-03T12:00:01Z"));
}

/// A records writer at `path` with room for `max` bytes a file, saying what
/// it says into the list it answers, and each record handled on the
/// receiver. A failure that lasts is said again each `again`, and what it
/// holds is tried again each `retry` with no new record.
#[allow(clippy::type_complexity)]
fn a_watched_writer(
    path: &std::path::Path,
    max: u64,
    again: Duration,
    retry: Duration,
) -> (
    mpsc::UnboundedSender<Record>,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    mpsc::UnboundedReceiver<()>,
    gateway::records::Watch,
    tokio::task::JoinHandle<()>,
) {
    let (tx, rx) = mpsc::unbounded_channel();
    let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let (handled, caught_up) = mpsc::unbounded_channel();
    let watch = gateway::records::Watch::default();
    let writer = tokio::spawn({
        let path = path.to_owned();
        let said = said.clone();
        let watch = watch.clone();
        async move {
            gateway::records::write_saying(
                &path,
                max,
                rx,
                gateway::records::Saying {
                    watch,
                    again,
                    retry,
                },
                |w| said.lock().unwrap().push(w.to_owned()),
                move || {
                    let _ = handled.send(());
                },
                stepping_clock(),
                |p: &std::path::Path| p.exists(),
            )
            .await
        }
    });
    (tx, said, caught_up, watch, writer)
}

async fn caught_up_with(caught_up: &mut mpsc::UnboundedReceiver<()>, n: usize) {
    for _ in 0..n {
        timeout(WAIT_BOUND, caught_up.recv())
            .await
            .expect("the writer handles each record")
            .expect("the writer is still running");
    }
}

#[tokio::test]
async fn a_records_file_that_cannot_be_written_is_said_once_and_kept_trying() {
    let dir = records_dir("unwritable");
    // A directory where the file should be: every open fails.
    let path = dir.join("records.jsonl");
    std::fs::create_dir(&path).unwrap();
    let (tx, said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    );
    tx.send(a_record()).unwrap();
    tx.send(a_record()).unwrap();
    // Both failed records handled, so the way is cleared only after them.
    caught_up_with(&mut caught_up, 2).await;
    let health = watch.get();
    assert_eq!((health.held, health.lost), (2, 0), "{health:?}");
    assert!(
        health
            .failing
            .as_deref()
            .is_some_and(|f| f.starts_with("cannot")),
        "{health:?}"
    );
    assert!(
        health.since.is_some() && health.written.is_none(),
        "{health:?}"
    );
    // The way is clear again: the next record is written, after the two
    // held ones.
    std::fs::remove_dir(&path).unwrap();
    tx.send(a_record()).unwrap();
    drop(tx);
    writer.await.unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.lines().count(), 3, "{text}");
    let said = said.lock().unwrap();
    assert_eq!(said.len(), 2, "one failure and one recovery: {said:?}");
    assert!(said[0].starts_with("cannot open"), "{said:?}");
    assert!(said[1].starts_with("writing"), "{said:?}");
    assert!(said[1].contains("0 records lost since"), "{said:?}");
    let health = watch.get();
    assert!(
        health.failing.is_none() && health.held == 0 && health.lost == 0,
        "{health:?}"
    );
    assert!(health.written.is_some(), "{health:?}");
    assert!(health.gaps.is_empty(), "nothing was lost: {health:?}");
}

/// A failure that never clears, as a full disk, is said again while it lasts,
/// with what it has lost, and never said to be over (#1257).
#[tokio::test]
async fn a_failure_that_lasts_is_said_again_with_what_it_lost() {
    let dir = records_dir("lasting");
    let path = dir.join("records.jsonl");
    std::fs::create_dir(&path).unwrap();
    // Said again at once, so the test waits on no clock.
    let (tx, said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::ZERO,
        Duration::from_secs(3600),
    );
    for _ in 0..3 {
        tx.send(a_record()).unwrap();
    }
    caught_up_with(&mut caught_up, 3).await;
    drop(tx);
    writer.await.unwrap();
    let said = said.lock().unwrap();
    assert!(said.len() > 2, "said more than once: {said:?}");
    assert!(said.iter().all(|w| w.starts_with("cannot")), "{said:?}");
    assert!(
        said.last()
            .unwrap()
            .contains("3 records held and 0 records lost since"),
        "{said:?}"
    );
    assert_eq!(watch.get().held, 3);
}

/// A failure that clears while no request comes still clears: the held
/// record is tried again on its own, so the budgets the loop holds for it
/// are not held for good (#1257).
#[tokio::test]
async fn a_failure_that_clears_with_no_new_request_writes_what_it_held() {
    let dir = records_dir("clears-quietly");
    let path = dir.join("records.jsonl");
    std::fs::create_dir(&path).unwrap();
    let (tx, said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_millis(10),
    );
    tx.send(a_record()).unwrap();
    caught_up_with(&mut caught_up, 1).await;
    assert!(watch.get().failing.is_some(), "{:?}", watch.get());
    std::fs::remove_dir(&path).unwrap();
    // No new record: each try again is handled, and one of them writes.
    for _ in 0..500 {
        caught_up_with(&mut caught_up, 1).await;
        if watch.get().failing.is_none() {
            break;
        }
    }
    let health = watch.get();
    assert!(
        health.failing.is_none() && health.held == 0 && health.written.is_some(),
        "{health:?}"
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        text.lines().count(),
        1,
        "the held record is written: {text}"
    );
    assert!(
        said.lock()
            .unwrap()
            .iter()
            .any(|w| w.starts_with("writing")),
        "{:?}",
        said.lock().unwrap()
    );
    drop(tx);
    writer.await.unwrap();
}

/// Past what a failure holds, the oldest record is lost and counted.
#[tokio::test]
async fn a_failure_holds_so_many_records_and_counts_the_rest_lost() {
    let dir = records_dir("held-bound");
    let path = dir.join("records.jsonl");
    std::fs::create_dir(&path).unwrap();
    let (tx, _said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    );
    let n = gateway::records::HELD + 3;
    for _ in 0..n {
        tx.send(a_record()).unwrap();
    }
    caught_up_with(&mut caught_up, n).await;
    let health = watch.get();
    assert_eq!(
        (health.held, health.lost),
        (gateway::records::HELD as u64, 3),
        "{health:?}"
    );
    drop(tx);
    writer.await.unwrap();
}

/// The events of `gaps.jsonl` beside `path`, by name.
fn gap_events(path: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(path.with_file_name("gaps.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["event"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

/// Records lost while the file cannot be written leave a gap: opened with
/// the first one lost, closed when writing works again, kept in
/// `gaps.jsonl` and in the health until a person reconciles it. A new
/// writer reads it back (#2170).
#[tokio::test]
async fn records_lost_leave_a_gap_kept_until_it_is_reconciled() {
    let dir = records_dir("gap");
    let path = dir.join("records.jsonl");
    std::fs::create_dir(&path).unwrap();
    let (tx, _said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    );
    let n = gateway::records::HELD + 2;
    for _ in 0..n {
        tx.send(a_record()).unwrap();
    }
    caught_up_with(&mut caught_up, n).await;
    let health = watch.get();
    let since = health.since.clone().expect("a failure has a start");
    assert_eq!(
        health.gaps,
        [gateway::records::Gap {
            from: since.clone(),
            to: None,
            lost: 2,
            stopped: false,
        }],
        "{health:?}"
    );
    assert_eq!(gap_events(&path), ["opened"]);

    std::fs::remove_dir(&path).unwrap();
    tx.send(a_record()).unwrap();
    drop(tx);
    writer.await.unwrap();
    let health = watch.get();
    assert!(
        health.failing.is_none() && health.held == 0 && health.lost == 0,
        "failing, held and lost clear as before: {health:?}"
    );
    let [gap] = &health.gaps[..] else {
        panic!("one gap: {health:?}")
    };
    // The record that cleared the way came while all were held: one more lost.
    assert_eq!((gap.from.as_str(), gap.lost), (since.as_str(), 3));
    assert!(
        gap.to.as_deref().is_some_and(|to| to > since.as_str()),
        "{gap:?}"
    );
    assert_eq!(gap_events(&path), ["opened", "closed"]);

    // A new writer on the same file keeps the gap.
    let (tx, _said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_millis(10),
    );
    tx.send(a_record()).unwrap();
    caught_up_with(&mut caught_up, 1).await;
    assert_eq!(
        watch.get().gaps,
        std::slice::from_ref(gap),
        "{:?}",
        watch.get()
    );

    // Reconciled, it is let go.
    let from = chrono::DateTime::parse_from_rfc3339(&since)
        .unwrap()
        .with_timezone(&chrono::Utc);
    let at = chrono::DateTime::parse_from_rfc3339("2026-11-04T09:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let done = gateway::records::reconcile(&path, from, 5_000, "ann", at, &[], None).unwrap();
    assert_eq!(done, gap.clone());
    for _ in 0..500 {
        caught_up_with(&mut caught_up, 1).await;
        if watch.get().gaps.is_empty() {
            break;
        }
    }
    assert!(watch.get().gaps.is_empty(), "{:?}", watch.get());
    assert_eq!(gap_events(&path), ["opened", "closed", "reconciled"]);
    assert_eq!(
        gateway::records::read_gaps(&path).unwrap(),
        Some(vec![(gap.clone(), Some(5_000))])
    );
    drop(tx);
    writer.await.unwrap();
}

fn utc(s: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(s)
        .unwrap()
        .with_timezone(&chrono::Utc)
}

/// A writer on `path` that tries again each `retry`, given `n` records, and
/// stopped once it has handled them, as a gateway that is stopped.
async fn stopped_with(path: &std::path::Path, n: usize) -> gateway::records::Health {
    let (tx, _said, mut caught_up, watch, writer) = a_watched_writer(
        path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    );
    for _ in 0..n {
        tx.send(a_record()).unwrap();
    }
    caught_up_with(&mut caught_up, n).await;
    drop(tx);
    writer.await.unwrap();
    watch.get()
}

/// A gateway started on `path`, which can be written, once it has written
/// one record: the gaps it publishes.
async fn restarted(path: &std::path::Path) -> Vec<gateway::records::Gap> {
    let (tx, _said, mut caught_up, watch, writer) = a_watched_writer(
        path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    );
    tx.send(a_record()).unwrap();
    caught_up_with(&mut caught_up, 1).await;
    drop(tx);
    writer.await.unwrap();
    watch.get().gaps
}

/// A gateway stopped with records still held leaves an open gap, written
/// when the first record was held, not when the first was lost: the held
/// records were answered and are counted nowhere. The restart closes it and
/// it holds until a person reconciles it (#2170).
#[tokio::test]
async fn a_stop_with_records_held_leaves_a_gap_to_reconcile() {
    for n in [1, gateway::records::HELD - 1] {
        let dir = records_dir(&format!("stop-held-{n}"));
        let path = dir.join("records.jsonl");
        std::fs::create_dir(&path).unwrap();
        let health = stopped_with(&path, n).await;
        assert_eq!((health.held, health.lost), (n as u64, 0), "{health:?}");
        assert_eq!(gap_events(&path), ["opened"], "{n} held");
        let [gap] = &health.gaps[..] else {
            panic!("{n} held: one open gap: {health:?}")
        };
        assert_eq!(gap.to, None, "{gap:?}");

        std::fs::remove_dir(&path).unwrap();
        let gaps = restarted(&path).await;
        let [after] = &gaps[..] else {
            panic!("{n} held: the restart keeps the gap: {gaps:?}")
        };
        assert_eq!(after.from, gap.from);
        assert!(after.to.is_some(), "the restart closes it: {after:?}");
        assert_eq!(gap_events(&path), ["opened", "closed"], "{n} held");
        let done = gateway::records::reconcile(
            &path,
            utc(&gap.from),
            10,
            "ann",
            utc("2026-11-04T09:00:00Z"),
            &[],
            None,
        );
        assert!(done.is_ok(), "{n} held: {done:?}");
    }
}

/// A gateway killed with records held, as by SIGKILL or the OOM killer,
/// writes nothing more: the gap was already written when the first record
/// was held, and the restart keeps it (#2170).
#[tokio::test]
async fn a_crash_with_records_held_leaves_a_gap_after_the_restart() {
    let dir = records_dir("crash-held");
    let path = dir.join("records.jsonl");
    std::fs::create_dir(&path).unwrap();
    let (tx, _said, mut caught_up, _watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    );
    for _ in 0..3 {
        tx.send(a_record()).unwrap();
    }
    caught_up_with(&mut caught_up, 3).await;
    // Killed: the task ends where it is, and the held records are never
    // written.
    writer.abort();
    let _ = writer.await;
    drop(tx);

    std::fs::remove_dir(&path).unwrap();
    let gaps = restarted(&path).await;
    let [gap] = &gaps[..] else {
        panic!("the restart keeps the gap: {gaps:?}")
    };
    assert!(gap.to.is_some(), "{gap:?}");
}

/// Held records all written again, none lost, close the gap with nothing
/// lost: it holds nothing, now or after a restart, and is no gap to
/// reconcile (#2170).
#[tokio::test]
async fn held_records_written_in_full_leave_nothing_that_holds() {
    let dir = records_dir("held-written");
    let path = dir.join("records.jsonl");
    std::fs::create_dir(&path).unwrap();
    let (tx, _said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    );
    for _ in 0..3 {
        tx.send(a_record()).unwrap();
    }
    caught_up_with(&mut caught_up, 3).await;
    let since = watch.get().since.expect("a failure has a start");
    std::fs::remove_dir(&path).unwrap();
    tx.send(a_record()).unwrap();
    caught_up_with(&mut caught_up, 1).await;
    drop(tx);
    writer.await.unwrap();
    let health = watch.get();
    assert!(health.failing.is_none() && health.held == 0, "{health:?}");
    assert!(health.gaps.is_empty(), "nothing lost: {health:?}");
    assert_eq!(gap_events(&path), ["opened", "closed"]);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap().lines().count(),
        4,
        "every record written"
    );
    assert!(restarted(&path).await.is_empty());
    let again = gateway::records::reconcile(
        &path,
        utc(&since),
        10,
        "ann",
        utc("2026-11-04T09:00:00Z"),
        &[],
        None,
    );
    assert!(
        matches!(again, Err(gateway::records::Refusal::NoGap(_))),
        "{again:?}"
    );
}

/// Under steady traffic, records faster than the writer tries again, a gap
/// a person reconciles leaves the health within one try: the loop reads the
/// health for its hold, and would hold for good otherwise.
#[tokio::test]
async fn a_reconciled_gap_leaves_the_health_under_steady_traffic() {
    let dir = records_dir("gap-traffic");
    let path = dir.join("records.jsonl");
    let from = "2026-11-03T10:00:00Z";
    std::fs::write(
        path.with_file_name("gaps.jsonl"),
        format!(
            "{{\"event\":\"opened\",\"from\":\"{from}\",\"lost\":1}}\n\
             {{\"event\":\"closed\",\"from\":\"{from}\",\"to\":\"2026-11-03T10:20:00Z\",\"lost\":4}}\n"
        ),
    )
    .unwrap();
    let retry = Duration::from_millis(100);
    let (tx, _said, _caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        retry,
    );
    let steady = |for_: Duration| {
        let tx = tx.clone();
        async move {
            let end = tokio::time::Instant::now() + for_;
            while tokio::time::Instant::now() < end {
                tx.send(a_record()).unwrap();
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    };
    steady(retry).await;
    assert_eq!(watch.get().gaps.len(), 1, "{:?}", watch.get());
    gateway::records::reconcile(
        &path,
        utc(from),
        10,
        "ann",
        utc("2026-11-04T09:00:00Z"),
        &[],
        None,
    )
    .unwrap();
    steady(retry * 4).await;
    assert!(watch.get().gaps.is_empty(), "{:?}", watch.get());
    drop(tx);
    writer.await.unwrap();
}

/// A gaps file that does not read when the gateway starts is read again
/// until it does, and the gaps in it are published then: the gateway does
/// not run on as if there were none (#2170).
#[tokio::test]
async fn a_gaps_file_that_does_not_read_at_the_start_is_read_again() {
    let dir = records_dir("gaps-unread");
    let path = dir.join("records.jsonl");
    let gaps = path.with_file_name("gaps.jsonl");
    std::fs::write(&gaps, "not a line of gaps\n").unwrap();
    let (tx, said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_millis(10),
    );
    tx.send(a_record()).unwrap();
    caught_up_with(&mut caught_up, 1).await;
    assert!(
        said.lock().unwrap().iter().any(|w| w.contains("gaps")),
        "{:?}",
        said.lock().unwrap()
    );
    let from = "2026-11-03T10:00:00Z";
    std::fs::write(
        &gaps,
        format!("{{\"event\":\"opened\",\"from\":\"{from}\",\"lost\":1}}\n"),
    )
    .unwrap();
    for _ in 0..500 {
        if !watch.get().gaps.is_empty() {
            break;
        }
        let _ = timeout(Duration::from_millis(100), caught_up.recv()).await;
    }
    let health = watch.get();
    let [gap] = &health.gaps[..] else {
        panic!("the gap is read once the file reads: {health:?}")
    };
    assert_eq!(gap.from, from);
    assert!(
        gap.to.is_some(),
        "left open by a gateway that stopped: {gap:?}"
    );
    drop(tx);
    writer.await.unwrap();
}

/// A torn last line of the gaps file, an append cut off, does not read:
/// what it said is not known, so it is a doubt, not nothing (#2170).
#[test]
fn a_torn_last_line_of_the_gaps_file_does_not_read() {
    let dir = records_dir("gaps-torn");
    let path = dir.join("records.jsonl");
    std::fs::write(
        path.with_file_name("gaps.jsonl"),
        "{\"event\":\"opened\",\"from\":\"2026-11-03T10:00:00Z\",\"lost\":1}\n\
         {\"event\":\"closed\",\"from\":\"2026-11-03T10:00:00Z\",\"to\":\"2026-11-03T10:20:00Z\",\"lost\":4}\n\
         {\"event\":\"opened\",\"from\":\"2026-11-03T11:",
    )
    .unwrap();
    let read = gateway::records::read_gaps(&path);
    assert!(
        read.as_ref().is_err_and(|e| e.contains("gaps.jsonl")),
        "{read:?}"
    );
    let done = gateway::records::reconcile(
        &path,
        utc("2026-11-03T10:00:00Z"),
        10,
        "ann",
        utc("2026-11-04T09:00:00Z"),
        &[],
        None,
    );
    assert!(
        matches!(done, Err(gateway::records::Refusal::Failed(_))),
        "{done:?}"
    );
}

/// The gateway's next line after a torn one starts a line of its own, so
/// its own line reads and the torn one is left for a person (#2170).
#[tokio::test]
async fn a_gap_written_after_a_torn_line_starts_a_line_of_its_own() {
    let dir = records_dir("gaps-torn-append");
    let path = dir.join("records.jsonl");
    std::fs::create_dir(&path).unwrap();
    let gaps = path.with_file_name("gaps.jsonl");
    let (tx, said, mut caught_up, _watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    );
    // The writer has read the gaps file once it says its records file does
    // not open.
    until(|| !said.lock().unwrap().is_empty()).await;
    // A line cut off after the gateway read the file at its start.
    std::fs::write(&gaps, "{\"event\":\"clo").unwrap();
    let n = gateway::records::HELD + 1;
    for _ in 0..n {
        tx.send(a_record()).unwrap();
    }
    caught_up_with(&mut caught_up, n).await;
    drop(tx);
    writer.await.unwrap();
    let text = std::fs::read_to_string(&gaps).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.first(), Some(&"{\"event\":\"clo"), "{text}");
    let last: Value = serde_json::from_str(lines.last().unwrap()).unwrap();
    assert_eq!(last["event"], "opened", "{text}");
    assert!(text.ends_with('\n'), "{text}");
}

/// A gap opened in the same second as one already reconciled is a gap of
/// its own: dropped, its lost records would be counted nowhere.
/// `reconcile --from` names the one not yet reconciled (#2170).
#[test]
fn a_gap_from_the_same_second_as_one_reconciled_is_kept() {
    let dir = records_dir("gaps-same-second");
    let path = dir.join("records.jsonl");
    let from = "2026-11-03T10:00:00Z";
    std::fs::write(
        path.with_file_name("gaps.jsonl"),
        format!(
            "{{\"event\":\"opened\",\"from\":\"{from}\",\"lost\":1}}\n\
             {{\"event\":\"closed\",\"from\":\"{from}\",\"to\":\"2026-11-03T10:00:30Z\",\"lost\":2}}\n\
             {{\"event\":\"reconciled\",\"from\":\"{from}\",\"tokens\":100,\"by\":\"ann\",\"at\":\"2026-11-03T10:05:00Z\"}}\n\
             {{\"event\":\"opened\",\"from\":\"{from}\",\"lost\":0}}\n\
             {{\"event\":\"closed\",\"from\":\"{from}\",\"to\":\"2026-11-03T10:40:00Z\",\"lost\":3}}\n"
        ),
    )
    .unwrap();
    // The lock file, as the gateway makes it when it starts.
    gateway::records::prepare_gaps(&path).unwrap();
    let gap = gateway::records::reconcile(
        &path,
        utc(from),
        200,
        "bob",
        utc("2026-11-04T09:00:00Z"),
        &[],
        None,
    )
    .expect("the second gap waits");
    assert_eq!(
        (gap.lost, gap.to.as_deref()),
        (3, Some("2026-11-03T10:40:00Z"))
    );
    let done: Vec<u64> = gateway::records::read_gaps(&path)
        .unwrap()
        .unwrap_or_default()
        .into_iter()
        .map(|(g, tokens)| g.lost * 1000 + tokens.expect("both reconciled"))
        .collect();
    assert_eq!(done, [2100, 3200]);
}

/// The lock of the gaps file, held by another process as a reconcile would
/// hold it, for as long as the result lives.
fn hold_gaps_lock(records: &std::path::Path) -> std::fs::File {
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(records.with_file_name("gaps.jsonl.lock"))
        .unwrap();
    lock.lock().unwrap();
    lock
}

/// A gaps lock held past the bound does not stop the writer: the records
/// are handled within the bound, the gap opens in the health, and its line
/// waits to be written. Nothing waits without end (#2170).
#[tokio::test(flavor = "multi_thread")]
async fn a_held_gaps_lock_opens_the_gap_within_the_bound() {
    let dir = records_dir("gaps-lock-writer");
    let path = dir.join("records.jsonl");
    std::fs::create_dir(&path).unwrap();
    let _held = hold_gaps_lock(&path);
    let (tx, _said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    );
    for _ in 0..3 {
        tx.send(a_record()).unwrap();
    }
    caught_up_with(&mut caught_up, 3).await;
    let health = watch.get();
    let [gap] = &health.gaps[..] else {
        panic!("one open gap: {health:?}")
    };
    assert_eq!(gap.to, None, "{gap:?}");
    assert!(gap_events(&path).is_empty(), "written past the lock");
    drop(tx);
    writer.await.unwrap();
}

/// Wait, within a bound, until `done` holds. The loop returns the moment
/// it does; the wide bound only lets a stalled writer reach the assertion
/// that follows instead of failing a busy host.
async fn until(done: impl Fn() -> bool) {
    let _ = timeout(WAIT_BOUND, async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

/// A gap line not written because the gaps lock was held waits in memory,
/// and a later try writes it once the lock is let go (#2211).
#[tokio::test(flavor = "multi_thread")]
async fn a_gap_line_that_missed_the_lock_is_written_at_the_next_tend() {
    let dir = records_dir("gaps-lock-append");
    let path = dir.join("records.jsonl");
    std::fs::create_dir(&path).unwrap();
    let (tx, _said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_millis(50),
    );
    // The records cannot open, so the writer tries again each 50 ms: once
    // it has, its start has read the gaps file.
    caught_up_with(&mut caught_up, 1).await;
    let held = hold_gaps_lock(&path);
    tx.send(a_record()).unwrap();
    until(|| !watch.get().gaps.is_empty()).await;
    assert_eq!(watch.get().gaps.len(), 1, "{:?}", watch.get());
    assert!(gap_events(&path).is_empty(), "written past the lock");

    drop(held);
    std::fs::remove_dir(&path).unwrap();
    until(|| gap_events(&path).len() == 2).await;
    assert_eq!(gap_events(&path), ["opened", "closed"]);
    drop(tx);
    writer.await.unwrap();
}

/// The health names when the writer started and how many lines of
/// `gaps.jsonl` it has noted and not yet written, so the loop can tell a
/// gateway that wrote every gap line from one that started since (#2211).
#[tokio::test(flavor = "multi_thread")]
async fn the_health_names_the_start_and_the_gap_lines_not_yet_written() {
    let dir = records_dir("health-start-unsaved");
    let path = dir.join("records.jsonl");
    std::fs::create_dir(&path).unwrap();
    let (tx, _said, _caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_millis(50),
    );
    let shown = || serde_json::to_value(watch.get()).unwrap();
    // The writer tends the gaps file between records too, with no word to
    // wait on: the health is watched instead, within a bound.
    let caught_up_until = async |done: &dyn Fn(&Value) -> bool| {
        let _ = timeout(WAIT_BOUND, async {
            while !done(&shown()) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
    };

    tx.send(a_record()).unwrap();
    caught_up_until(&|h| h["gaps"].as_array().is_some_and(|g| !g.is_empty())).await;
    let first = shown();
    let started = first["started"].as_str().map(str::to_owned);
    assert!(started.is_some(), "the start is named: {first}");
    assert_eq!(gap_events(&path), ["opened"]);
    assert_eq!(first.get("unsaved"), None, "every line written: {first}");

    // The records write again while the gaps lock is held: the closing line
    // waits.
    let held = hold_gaps_lock(&path);
    std::fs::remove_dir(&path).unwrap();
    tx.send(a_record()).unwrap();
    caught_up_until(&|h| h["unsaved"] == 1).await;
    let waiting = shown();
    assert_eq!(waiting["unsaved"], 1, "{waiting}");
    assert_eq!(waiting["started"].as_str(), started.as_deref(), "{waiting}");

    drop(held);
    caught_up_until(&|h| h.get("unsaved").is_none()).await;
    let last = shown();
    assert_eq!(last.get("unsaved"), None, "{last}");
    assert_eq!(last["started"].as_str(), started.as_deref(), "{last}");
    assert_eq!(gap_events(&path), ["opened", "closed"]);
    drop(tx);
    writer.await.unwrap();
}

/// The writer runs on the gateway's async runtime: a held gaps lock never
/// makes it wait. A gap line that misses the lock waits for the next try,
/// and the records go on being handled at once (#2211).
#[tokio::test(flavor = "multi_thread")]
async fn a_held_gaps_lock_does_not_slow_the_writer() {
    let dir = records_dir("gaps-lock-no-wait");
    let path = dir.join("records.jsonl");
    std::fs::create_dir(&path).unwrap();
    let (tx, _said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_millis(50),
    );
    caught_up_with(&mut caught_up, 1).await;
    let _held = hold_gaps_lock(&path);
    let start = std::time::Instant::now();
    for _ in 0..3 {
        tx.send(a_record()).unwrap();
    }
    until(|| watch.get().held == 3).await;
    let took = start.elapsed();
    assert_eq!(watch.get().held, 3, "{:?}", watch.get());
    assert!(
        took < Duration::from_millis(1000),
        "the writer waited on the lock: {took:?}"
    );
    drop(tx);
    writer.await.unwrap();
}

/// Only the gateway makes the gaps lock file, when it starts. A reader or a
/// reconcile, as root perhaps, never does: a lock file it made could be
/// one the gateway cannot open. With none, both go on: the first gap
/// reconciles, the second keeps waiting, and the reconcile is written with
/// no lock file made (#2211).
#[test]
fn a_read_or_a_reconcile_of_the_gaps_makes_no_lock_file() {
    let dir = records_dir("gaps-no-lock-made");
    let path = dir.join("records.jsonl");
    let gaps = path.with_file_name("gaps.jsonl");
    let lock = path.with_file_name("gaps.jsonl.lock");
    let from = "2026-11-03T10:00:00Z";
    let lines = format!(
        "{{\"event\":\"opened\",\"from\":\"{from}\",\"lost\":1}}\n\
         {{\"event\":\"closed\",\"from\":\"{from}\",\"to\":\"2026-11-03T10:20:00Z\",\"lost\":4}}\n\
         {{\"event\":\"opened\",\"from\":\"{from}\",\"lost\":2}}\n\
         {{\"event\":\"closed\",\"from\":\"{from}\",\"to\":\"2026-11-03T10:40:00Z\",\"lost\":3}}\n"
    );
    std::fs::write(&gaps, &lines).unwrap();

    let read = gateway::records::read_gaps(&path);
    assert!(!lock.exists(), "a read made the lock file: {read:?}");
    let done = gateway::records::reconcile(
        &path,
        utc(from),
        10,
        "ann",
        utc("2026-11-04T09:00:00Z"),
        &[],
        None,
    );
    assert!(!lock.exists(), "a reconcile made the lock file: {done:?}");
    let first = gateway::records::Gap {
        from: from.to_owned(),
        to: Some("2026-11-03T10:20:00Z".to_owned()),
        lost: 4,
        stopped: false,
    };
    let second = gateway::records::Gap {
        from: from.to_owned(),
        to: Some("2026-11-03T10:40:00Z".to_owned()),
        lost: 3,
        stopped: false,
    };
    assert_eq!(
        done,
        Ok(first.clone()),
        "an absent lock file stops no reconcile"
    );
    assert_eq!(
        gateway::records::read_gaps(&path)
            .unwrap()
            .unwrap_or_default(),
        vec![(first, Some(10)), (second, None)],
        "the first gap is reconciled and the second keeps waiting"
    );
    assert_eq!(
        std::fs::read_to_string(&gaps).unwrap(),
        format!(
            "{lines}{{\"event\":\"reconciled\",\"from\":\"{from}\",\"tokens\":10,\
             \"by\":\"ann\",\"at\":\"2026-11-04T09:00:00Z\"}}\n"
        ),
        "both gaps' lines and the one reconcile, written whole"
    );
    assert!(!lock.exists(), "the absent lock file was never made");

    // With the lock file the gateway made, both work.
    gateway::records::prepare_gaps(&path).unwrap();
    assert_eq!(
        gateway::records::read_gaps(&path)
            .unwrap()
            .unwrap_or_default()
            .len(),
        2
    );
    gateway::records::reconcile(
        &path,
        utc(from),
        10,
        "ann",
        utc("2026-11-04T09:00:00Z"),
        &[],
        None,
    )
    .unwrap();
}

/// A gap a person writes into `gaps.jsonl` open while the gateway runs, as
/// in a mend, is not the writer's: it is closed as stopped, as a start
/// closes one, and waits to be reconciled. The writer's next record written
/// does not close it with nothing lost (#2211).
#[tokio::test(flavor = "multi_thread")]
async fn a_gap_opened_in_the_file_while_the_gateway_runs_is_closed_as_stopped() {
    use std::io::Write as _;
    let dir = records_dir("gaps-mended-open");
    let path = dir.join("records.jsonl");
    let gaps = path.with_file_name("gaps.jsonl");
    let (waiting, mended) = ("2026-11-03T09:00:00Z", "2026-11-03T10:00:00Z");
    // A gap waiting keeps the writer reading the file each try.
    std::fs::write(
        &gaps,
        format!(
            "{{\"event\":\"opened\",\"from\":\"{waiting}\",\"lost\":1}}\n\
             {{\"event\":\"closed\",\"from\":\"{waiting}\",\"to\":\"2026-11-03T09:20:00Z\",\"lost\":4}}\n"
        ),
    )
    .unwrap();
    gateway::records::prepare_gaps(&path).unwrap();
    let (tx, _said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_millis(50),
    );
    tx.send(a_record()).unwrap();
    caught_up_with(&mut caught_up, 1).await;

    std::fs::OpenOptions::new()
        .append(true)
        .open(&gaps)
        .unwrap()
        .write_all(
            format!("{{\"event\":\"opened\",\"from\":\"{mended}\",\"lost\":0}}\n").as_bytes(),
        )
        .unwrap();
    until(|| watch.get().gaps.iter().any(|g| g.from == mended)).await;
    tx.send(a_record()).unwrap();
    until(|| {
        watch
            .get()
            .gaps
            .iter()
            .any(|g| g.from == mended && g.to.is_some())
    })
    .await;
    let health = watch.get();
    let gap = health.gaps.iter().find(|g| g.from == mended);
    assert!(
        gap.is_some_and(|g| g.to.is_some() && g.stopped),
        "closed as stopped, still waiting: {health:?}"
    );
    drop(tx);
    writer.await.unwrap();
}

/// A gap the loop holds that `gaps.jsonl` lacks is written with its
/// reconcile: the loop's open latch closed and stopped at the reconcile, a
/// closed gap the file lost as it was. A time neither holds is no gap
/// (#2211).
#[test]
fn a_reconcile_of_a_gap_the_file_lacks_writes_it_with_its_reconcile() {
    use gateway::records::{Gap, Refusal, read_gaps, reconcile};
    let dir = records_dir("reconcile-loop-held");
    let path = dir.join("records.jsonl");
    gateway::records::prepare_gaps(&path).unwrap();
    let (latched, lost) = ("2026-11-03T10:00:00Z", "2026-11-02T08:00:00Z");
    let held = [
        Gap {
            from: latched.to_owned(),
            to: None,
            lost: 0,
            stopped: false,
        },
        Gap {
            from: lost.to_owned(),
            to: Some("2026-11-02T08:30:00Z".to_owned()),
            lost: 4,
            stopped: false,
        },
    ];
    let at = utc("2026-11-04T09:00:00Z");

    // Not while the records are not trusted: the gateway may write it yet.
    let early = reconcile(&path, utc(latched), 300, "ann", at, &held, Some("failing"));
    assert!(
        matches!(&early, Err(Refusal::Open(why)) if why.starts_with("failing")),
        "{early:?}"
    );
    assert!(gap_events(&path).is_empty());

    let gap = reconcile(&path, utc(latched), 300, "ann", at, &held, None).unwrap();
    let written = Gap {
        from: latched.to_owned(),
        to: Some("2026-11-04T09:00:00Z".to_owned()),
        lost: 0,
        stopped: true,
    };
    assert_eq!(gap, written);
    assert_eq!(gap_events(&path), ["closed", "reconciled"]);
    let gap = reconcile(&path, utc(lost), 40, "ann", at, &held, None).unwrap();
    assert_eq!(gap, held[1]);
    assert_eq!(
        read_gaps(&path).unwrap(),
        Some(vec![(written, Some(300)), (held[1].clone(), Some(40))])
    );

    let again = reconcile(&path, utc(latched), 300, "ann", at, &held, None);
    assert!(matches!(again, Err(Refusal::NoGap(_))), "{again:?}");
    let neither = reconcile(
        &path,
        utc("2026-11-05T00:00:00Z"),
        1,
        "ann",
        at,
        &held,
        None,
    );
    assert!(matches!(neither, Err(Refusal::NoGap(_))), "{neither:?}");
    assert_eq!(gap_events(&path).len(), 4);
}

/// A reconcile that cannot take the gaps lock within the bound fails; it
/// does not wait without end (#2170).
#[test]
fn a_reconcile_that_cannot_take_the_gaps_lock_fails() {
    let dir = records_dir("gaps-lock-reconcile");
    let path = dir.join("records.jsonl");
    let from = "2026-11-03T10:00:00Z";
    std::fs::write(
        path.with_file_name("gaps.jsonl"),
        format!(
            "{{\"event\":\"opened\",\"from\":\"{from}\",\"lost\":1}}\n\
             {{\"event\":\"closed\",\"from\":\"{from}\",\"to\":\"2026-11-03T10:20:00Z\",\"lost\":4}}\n"
        ),
    )
    .unwrap();
    let _held = hold_gaps_lock(&path);
    let start = std::time::Instant::now();
    let done = gateway::records::reconcile(
        &path,
        utc(from),
        10,
        "ann",
        utc("2026-11-04T09:00:00Z"),
        &[],
        None,
    );
    assert!(
        matches!(&done, Err(gateway::records::Refusal::Failed(e)) if e.contains("lock")),
        "{done:?}"
    );
    assert!(start.elapsed() < Duration::from_secs(10));
}

/// A gaps file that stops reading while the gateway runs is said, once
/// while the failure stays the same, as a records failure is (#2170).
#[tokio::test]
async fn a_gaps_file_that_stops_reading_is_said() {
    let dir = records_dir("gaps-unread-later");
    let path = dir.join("records.jsonl");
    let gaps = path.with_file_name("gaps.jsonl");
    let from = "2026-11-03T10:00:00Z";
    std::fs::write(
        &gaps,
        format!(
            "{{\"event\":\"opened\",\"from\":\"{from}\",\"lost\":1}}\n\
             {{\"event\":\"closed\",\"from\":\"{from}\",\"to\":\"2026-11-03T10:20:00Z\",\"lost\":4}}\n"
        ),
    )
    .unwrap();
    let (tx, said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        gateway::records::ROTATE_BYTES,
        Duration::from_secs(3600),
        Duration::from_millis(10),
    );
    tx.send(a_record()).unwrap();
    caught_up_with(&mut caught_up, 1).await;
    assert_eq!(watch.get().gaps.len(), 1, "{:?}", watch.get());
    std::fs::write(&gaps, "not a line of gaps\n").unwrap();
    // Many tries again, each reading the file.
    caught_up_with(&mut caught_up, 20).await;
    let told: Vec<String> = said
        .lock()
        .unwrap()
        .iter()
        .filter(|w| w.contains("cannot read the gaps"))
        .cloned()
        .collect();
    assert_eq!(told.len(), 1, "{:?}", said.lock().unwrap());
    assert_eq!(
        watch.get().gaps.len(),
        1,
        "the gap is kept: {:?}",
        watch.get()
    );
    drop(tx);
    writer.await.unwrap();
}

/// A file that cannot be rotated takes records up to twice its size, then
/// loses them, counted, rather than fill the disk.
#[tokio::test]
async fn a_file_that_cannot_be_rotated_stops_at_twice_its_size() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = records_dir("unrotatable");
    let path = dir.join("records.jsonl");
    let line = serde_json::to_vec(&a_record()).unwrap().len() as u64 + 1;
    std::fs::write(&path, "").unwrap();
    // A directory that takes no new name: the file is written, never renamed.
    std::fs::set_permissions(&*dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    // A user who can write anyway (root) cannot see this fail.
    let probe = std::fs::write(dir.join("probe"), "");
    let (tx, said, mut caught_up, watch, writer) = a_watched_writer(
        &path,
        2 * line,
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    );
    for _ in 0..6 {
        tx.send(a_record()).unwrap();
    }
    caught_up_with(&mut caught_up, 6).await;
    drop(tx);
    writer.await.unwrap();
    std::fs::set_permissions(&*dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    if probe.is_ok() {
        return;
    }
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        text.lines().count(),
        4,
        "twice the size, then no more: {text}"
    );
    assert_eq!(watch.get().held, 2);
    let said = said.lock().unwrap();
    let rotations = said
        .iter()
        .filter(|w| w.starts_with("cannot rotate"))
        .count();
    assert_eq!(
        rotations, 1,
        "a failed rotation is said once an interval: {said:?}"
    );
    assert!(
        said.iter()
            .any(|w| w.contains("past twice its rotation size")),
        "{said:?}"
    );
}

// --- Servers that name their models ------------------------------------------

#[tokio::test]
async fn a_call_goes_only_to_a_server_that_takes_its_model() {
    let (a, b) = (upstream().await, upstream().await);
    let gw = gateway_models(&[(a.addr, Some(&["coder"])), (b.addr, None)]).await;
    let resp = chat(&gw, r#"{"model":"chat","messages":[]}"#).await;
    assert_eq!(resp.status(), 200);
    text(resp).await;
    assert!(a.seen().is_empty(), "the coder server took a chat call");
    assert_eq!(b.seen().len(), 1);

    let resp = chat(&gw, r#"{"model":"coder","messages":[]}"#).await;
    assert_eq!(resp.status(), 200);
    text(resp).await;
    assert_eq!(
        a.seen().len(),
        1,
        "the first server that takes coder answers"
    );
    assert_eq!(b.seen().len(), 1);
}

#[tokio::test]
async fn a_model_no_server_takes_is_404_and_recorded() {
    let a = upstream().await;
    let mut gw = gateway_models(&[(a.addr, Some(&["coder"]))]).await;
    let resp = chat(&gw, r#"{"model":"chat","messages":[]}"#).await;
    assert_eq!(resp.status(), 404);
    assert!(text(resp).await.contains("takes this model"));
    assert!(a.seen().is_empty());
    let r = timeout(WAIT_BOUND, gw.records.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!((r.status, r.model.as_deref()), (404, Some("chat")));
}

#[tokio::test]
async fn models_lists_each_servers_own_models_once() {
    let (a, b) = (upstream().await, upstream().await);
    let gw = gateway_models(&[
        (a.addr, Some(&["coder"])),
        (b.addr, Some(&["chat", "coder"])),
    ])
    .await;
    let resp = send(&gw, "GET", "/main/v1/models", Some(KEY), "").await;
    assert_eq!(resp.status(), 200);
    let list: Value = serde_json::from_str(&text(resp).await).unwrap();
    let ids: Vec<&str> = list["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["coder", "chat"]);
    assert_eq!(
        (a.seen().len(), b.seen().len()),
        (1, 1),
        "both servers are asked"
    );
}

#[tokio::test]
async fn models_skips_a_server_that_does_not_answer() {
    let a = upstream().await;
    let gw = gateway_models(&[(closed().await, Some(&["coder"])), (a.addr, None)]).await;
    let resp = send(&gw, "GET", "/main/v1/models", Some(KEY), "").await;
    assert_eq!(resp.status(), 200);
    let list: Value = serde_json::from_str(&text(resp).await).unwrap();
    assert_eq!(list["data"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn models_with_no_server_answering_is_502() {
    let gw = gateway_models(&[(closed().await, Some(&["coder"]))]).await;
    let resp = send(&gw, "GET", "/main/v1/models", Some(KEY), "").await;
    assert_eq!(resp.status(), 502);
}

#[tokio::test]
async fn without_model_lists_models_is_the_first_servers_answer() {
    let (a, b) = (upstream().await, upstream().await);
    let gw = gateway_models(&[(a.addr, None), (b.addr, None)]).await;
    let resp = send(&gw, "GET", "/main/v1/models", Some(KEY), "").await;
    assert_eq!(resp.status(), 200);
    assert_eq!(text(resp).await, MODELS);
    assert!(
        b.seen().is_empty(),
        "passed through to the first server alone"
    );
}

/// A server with no token is sent no key, so the gateway takes it over plain
/// http to any host, as its pool file does (#1179). `0.0.0.0` is not a local
/// address to `net::safe_hosts`, and Linux connects it to this machine,
/// so it stands in for a host off the network here.
#[tokio::test]
async fn a_server_with_no_token_is_dialled_in_plain_http_off_the_network() {
    let up = upstream().await;
    let off = format!("http://0.0.0.0:{}/v1", up.addr.port());
    let mut gw = gateway_of(vec![format!("{{ url = \"{off}\" }}")]).await;
    let resp = chat(&gw, r#"{"model":"chat","messages":[]}"#).await;
    assert_eq!(resp.status(), 200, "{}", text(resp).await);
    let seen = up.seen();
    assert_eq!(seen.len(), 1);
    assert!(
        !seen[0].headers.contains_key("authorization"),
        "no key goes to a server without a token"
    );
    gw.record().await;
}

// --- The upgrade ask no arm answers (#2182) ---------------------------------

/// One hand-written request, answered whole: `connection: close` lets the
/// gateway end it, so the read runs to the end. The status line, the head
/// lines lowercased, and the body are what the test compares.
async fn raw_closed(gw: &Gw, request: &str) -> (String, Vec<String>, String) {
    let mut s = TcpStream::connect(gw.addr).await.unwrap();
    s.write_all(request.as_bytes()).await.unwrap();
    s.flush().await.unwrap();
    let mut got = Vec::new();
    timeout(Duration::from_secs(5), s.read_to_end(&mut got))
        .await
        .expect("the gateway answers the request")
        .unwrap();
    let got = String::from_utf8(got).expect("the answer is text");
    let (head, body) = got.split_once("\r\n\r\n").expect("a head and a body");
    let mut lines = head.lines();
    let status = lines.next().unwrap().to_owned();
    // hyper stamps the answer with its own clock, so the date is not part
    // of what the gateway answers: two answers taken a second apart would
    // differ on it alone.
    let headers = lines
        .filter(|l| !l.starts_with("date:") && !l.starts_with("Date:"))
        .map(str::to_ascii_lowercase)
        .collect();
    (status, headers, body.to_owned())
}

/// The same request written by hand, once plain and once with an upgrade
/// ask on the wire. Written by hand because hyper's own client reshapes
/// `connection` as it sees fit. The body is the two bytes `{}`.
fn ask_pair(path: &str) -> (String, String) {
    let plain = format!(
        "POST {path} HTTP/1.1\r\nhost: gw\r\ncontent-type: application/json\r\n\
         content-length: 2\r\nconnection: close\r\n\r\n{{}}",
    );
    let upgrade = format!(
        "POST {path} HTTP/1.1\r\nhost: gw\r\ncontent-type: application/json\r\n\
         content-length: 2\r\nconnection: close, upgrade\r\nupgrade: websocket\r\n\r\n{{}}",
    );
    (plain, upgrade)
}

/// The serving hands no connection to an upgrade and no arm answers an ask
/// for one: it gets the very same answer the same request gets without it,
/// refusal for refusal (#2182).
#[tokio::test]
async fn an_upgrade_ask_answers_as_the_same_request_without_it() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    for path in ["/main/v1/chat/completions", "/not-a-pool/v1/anything"] {
        let (plain, upgrade) = ask_pair(path);
        let a = raw_closed(&gw, &plain).await;
        let b = raw_closed(&gw, &upgrade).await;
        assert_eq!(a.0, b.0, "the status line of {path}");
        assert_eq!(a.1, b.1, "the head lines of {path}");
        assert_eq!(a.2, b.2, "the body of {path}");
    }
    assert!(
        up.seen().is_empty(),
        "the refusals answered before the model server was asked"
    );
}

/// A refused upgrade ask treats its connection as any other answer does:
/// the refusal comes, the connection stays open, and the next request on
/// it is answered. hyper closes on `connection: close` or its own reason,
/// not on a refused ask: the ask is just a request no arm upgrades (#2182).
#[tokio::test]
async fn a_refused_upgrade_ask_leaves_the_connection_open() {
    let up = upstream().await;
    let gw = gateway(&[up.addr]).await;
    let mut s = TcpStream::connect(gw.addr).await.unwrap();
    let ask = "POST /main/v1/chat/completions HTTP/1.1\r\nhost: gw\r\n\
               content-type: application/json\r\ncontent-length: 2\r\n\
               connection: keep-alive, upgrade\r\nupgrade: websocket\r\n\r\n{}";
    s.write_all(ask.as_bytes()).await.unwrap();
    s.flush().await.unwrap();
    let first = read_one(&mut s).await;
    assert!(
        first.starts_with("HTTP/1.1 401"),
        "the ask is refused: {first:?}"
    );
    let plain = "GET /nope/v1/x HTTP/1.1\r\nhost: gw\r\nconnection: keep-alive\r\n\r\n";
    s.write_all(plain.as_bytes()).await.unwrap();
    s.flush().await.unwrap();
    let second = read_one(&mut s).await;
    assert!(
        second.starts_with("HTTP/1.1 404"),
        "the connection stayed open for the next request: {second:?}"
    );
}

/// Read one whole HTTP answer on a live connection: the head to the empty
/// line, then the body to its `content-length`. `<closed>` when the
/// gateway closed the connection instead.
async fn read_one(s: &mut TcpStream) -> String {
    let mut got: Vec<u8> = Vec::new();
    let mut byte = [0u8; 1];
    while !got.ends_with(b"\r\n\r\n") {
        let n = timeout(Duration::from_secs(5), s.read(&mut byte))
            .await
            .expect("no answer in time")
            .unwrap();
        if n == 0 {
            return format!(
                "<closed at {} bytes: {:?}>",
                got.len(),
                String::from_utf8_lossy(&got)
            );
        }
        got.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&got).to_lowercase();
    let len: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length: "))
        .unwrap_or("0")
        .trim()
        .parse()
        .unwrap();
    let mut body = vec![0u8; len];
    timeout(Duration::from_secs(5), s.read_exact(&mut body))
        .await
        .expect("no body in time")
        .unwrap();
    let mut all = String::from_utf8_lossy(&got).into_owned();
    all.push_str(&String::from_utf8_lossy(&body));
    all
}

/// Two callers of one key get the answer of an unknown key, byte for byte,
/// at both pools, and a third is served (#3363).
#[tokio::test]
async fn callers_of_one_key_are_answered_as_an_unknown_key_is() {
    const TWICE: &str = "two-callers-hold-this-0123456789abcdef";
    const NOBODYS: &str = "no-caller-holds-this-0123456789abcdef0";
    let server = closed().await;
    let pool = |n: &str| {
        format!("[[pool]]\nname = {n:?}\nservers = [{{ url = \"http://{server}/v1\" }}]\n")
    };
    let caller = |n: &str, pool: &str, key: &str| {
        format!("[[caller]]\nname = {n:?}\npool = {pool:?}\nkey_env = {key:?}\n")
    };
    let text = [
        "listen = \"127.0.0.1:0\"\nrecords = \"/dev/null\"\n".to_owned(),
        pool("main"),
        pool("other"),
        caller("factory-a", "main", "KEY"),
        caller("factory-b", "main", "TWICE"),
        caller("factory-c", "other", "ALSO"),
    ]
    .concat();
    let config = Config::parse(&text, |v| match v {
        "KEY" => Some(KEY.into()),
        "TWICE" | "ALSO" => Some(TWICE.into()),
        _ => None,
    })
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, records) = mpsc::unbounded_channel();
    let live = InFlight::default();
    tokio::spawn(Gateway::new(config, tx, live.clone()).serve(listener));
    let gw = Gw {
        addr,
        records,
        live,
    };
    for pool in ["main", "other"] {
        let path = format!("/{pool}/v1/chat/completions");
        let mut answers = Vec::new();
        for key in [TWICE, NOBODYS] {
            let answer = send(&gw, "POST", &path, Some(key), "{}").await;
            let mut head = answer.headers().clone();
            head.remove("date");
            let status = answer.status().as_u16();
            let body = answer.into_body().collect().await.unwrap().to_bytes();
            answers.push((status, head, body));
        }
        assert_eq!(answers[0].0, 401);
        assert_eq!(answers[0], answers[1], "{pool}");
    }
    let path = "/main/v1/chat/completions";
    let served = send(&gw, "POST", path, Some(KEY), "{}").await;
    assert_eq!(served.status().as_u16(), 502, "past the key");
}

/// A caller with no usable key gets in by no road (#3318): with no key, an
/// empty one, the bad one it holds or another pool's caller's, from the same
/// address as the caller that is served.
#[tokio::test]
async fn a_caller_left_out_is_refused_and_the_other_is_served() {
    const SHORT: &str = "short-key";
    let text = format!(
        r#"
listen = "127.0.0.1:0"
records = "/dev/null"
[[pool]]
name = "main"
servers = [{{ url = "http://{0}/v1" }}]
[[pool]]
name = "other"
servers = [{{ url = "http://{0}/v1" }}]
[[caller]]
name = "factory-a"
pool = "main"
key_env = "KEY"
[[caller]]
name = "factory-b"
pool = "other"
key_env = "SHORT"
[[caller]]
name = "factory-c"
pool = "other"
key_env = "EMPTY"
[[caller]]
name = "factory-d"
pool = "other"
key_env = "NONE"
"#,
        closed().await
    );
    let config = Config::parse(&text, |v| match v {
        "KEY" => Some(KEY.into()),
        "SHORT" => Some(SHORT.into()),
        "EMPTY" => Some(String::new()),
        _ => None,
    })
    .unwrap();
    assert_eq!(config.left_out.len(), 3, "{:?}", config.left_out);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, records) = mpsc::unbounded_channel();
    let live = InFlight::default();
    tokio::spawn(Gateway::new(config, tx, live.clone()).serve(listener));
    let gw = Gw {
        addr,
        records,
        live,
    };
    let status = async |pool: &str, key: Option<&str>| {
        let path = format!("/{pool}/v1/chat/completions");
        send(&gw, "POST", &path, key, "{}").await.status().as_u16()
    };
    // The one served: its model server is closed, so past the key is a 502.
    assert_eq!(status("main", Some(KEY)).await, 502);
    for key in [None, Some(""), Some(SHORT), Some(KEY)] {
        assert_eq!(status("other", key).await, 401, "{key:?}");
    }
    for key in [None, Some(""), Some(SHORT)] {
        assert_eq!(status("main", key).await, 401, "{key:?}");
    }
}
