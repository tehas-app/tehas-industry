//! What the gateway answers on its own, and what it sends on, per route
//! arm, kept in `tests/samples-routes/` as `{status, headers, body}`: the
//! status, the headers that carry meaning, and the body as the caller sees
//! it. Part of #2089, the route snapshots before the move to axum.
//!
//! `UPDATE_GATEWAY_ROUTE_SAMPLES=1 cargo test -p gateway --test it --
//! routes::` writes them again; without it a sample that differs fails its
//! test. The shapes a live relay makes while it streams are asserted in
//! `proxy.rs`; here every arm that a request can reach answers once, so a
//! snapshot is one call's shape, not a race. One arm of `handle` has no
//! sample because no setup reaches it: the 502 "the model server's token
//! cannot be sent" needs a token that `config` would accept, while
//! `config` accepts only what a header value can hold. The 400 "cannot
//! forward this request" keeps one, made by setting on a parsed config a
//! URL the parse refuses, and the models call past such a server keeps
//! one too.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use gateway::config::Config;
use gateway::live::InFlight;
use gateway::proxy::{BODY_MAX, Gateway};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::HeaderMap;
use hyper::{Request, Response};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

const KEY: &str = "factory-a-key-0123456789abcdef0123";
const OTHER_POOL_KEY: &str = "factory-b-key-0123456789abcdef0123";
const EMPTY_KEY: &str = "factory-e-key-0123456789abcdef0123";
const TOKEN: &str = "the-pool-token";

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/samples-routes");

/// Every sample. The directory holds these and its README alone.
const ALL: &[&str] = &[
    "gateway.400.cannot-forward.json",
    "gateway.403.relayed.json",
    "gateway.413.json",
    "gateway.429.relayed.json",
    "gateway.502.relayed.json",
    "gateway.all-closed.json",
    "gateway.brokeoff.json",
    "gateway.empty.pool.json",
    "gateway.fallthrough.json",
    "gateway.forwarded.json",
    "gateway.head-timeout.json",
    "gateway.head.models.json",
    "gateway.head.no-key.json",
    "gateway.head.not-v1.json",
    "gateway.head.relayed.json",
    "gateway.limit.empty-pool.json",
    "gateway.limit.models.json",
    "gateway.limit.no-key.json",
    "gateway.limit.no-pool.json",
    "gateway.limit.not-v1.json",
    "gateway.limit.other-key.json",
    "gateway.limit.put.json",
    "gateway.model.not-taken.json",
    "gateway.models.down.json",
    "gateway.models.forwarded.json",
    "gateway.models.fanout.json",
    "gateway.models.passthrough.json",
    "gateway.models.refused-url.json",
    "gateway.refuse.method.json",
    "gateway.refuse.no-key.json",
    "gateway.refuse.no-pool.json",
    "gateway.refuse.not-v1.json",
    "gateway.refuse.other-key.json",
    "gateway.refuse.path.json",
    "gateway.refuse.v1-alone.json",
];

fn check(name: &str, v: &Value) {
    assert!(ALL.contains(&name), "{name}: add it to ALL");
    let mut text = serde_json::to_string_pretty(v).unwrap();
    text.push('\n');
    let p = std::path::PathBuf::from(DIR).join(name);
    if std::env::var("UPDATE_GATEWAY_ROUTE_SAMPLES").is_ok_and(|v| v == "1") {
        std::fs::create_dir_all(DIR).unwrap();
        std::fs::write(&p, text).unwrap();
        return;
    }
    let kept = std::fs::read_to_string(&p).unwrap_or_else(|e| {
        panic!(
            "{}: {e}. Run the test with UPDATE_GATEWAY_ROUTE_SAMPLES=1 to write it.",
            p.display()
        )
    });
    assert!(
        kept == text,
        "{} drifted from what the gateway answers. If the change is meant, run the test \
         with UPDATE_GATEWAY_ROUTE_SAMPLES=1 and read the diff.\n--- kept\n{kept}\n--- now\n{text}",
        p.display()
    );
}

#[test]
fn the_directory_holds_every_sample_and_no_other() {
    let mut there: Vec<String> = std::fs::read_dir(DIR)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n != "README.md")
        .collect();
    there.sort();
    let mut want: Vec<String> = ALL.iter().map(|n| n.to_string()).collect();
    want.sort();
    assert_eq!(
        there, want,
        "write the missing ones with UPDATE_GATEWAY_ROUTE_SAMPLES=1"
    );
}

// --- A fake model server ------------------------------------------------------
//
// The one in `proxy.rs` streams, stalls and pads for the usage reader; here
// every answer is whole, so its own copy is small.

#[derive(Clone, Debug)]
struct Seen {
    method: String,
    path: String,
    headers: HeaderMap,
    body: Bytes,
}

struct Upstream {
    addr: SocketAddr,
    seen: Arc<Mutex<Vec<Seen>>>,
    /// What `GET */models` answers.
    list: String,
    /// True for a server behind a broken front: every call comes back as
    /// that front's 502, whatever the model asked for.
    front_502: bool,
}

impl Upstream {
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

const ANSWER: &str = r#"{"id":"c1","object":"chat.completion","created":1,"model":"chat","choices":[{"index":0,"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}]}"#;
const DENIED: &str = r#"{"error":{"message":"that key may not ask here","type":"insufficient"}}"#;
const MODELS_A: &str = r#"{"object":"list","data":[{"id":"chat","object":"model","owned_by":"a"},{"id":"coder","object":"model","owned_by":"a"},{"id":"vision","object":"model","owned_by":"a"}]}"#;
const MODELS_B: &str = r#"{"object":"list","data":[{"id":"coder","object":"model","owned_by":"b"},{"id":"vision","object":"model","owned_by":"b"},{"id":"only-b","object":"model","owned_by":"b"}]}"#;

async fn answer(
    up: Arc<Upstream>,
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
    let full = |status: u16, ctype: &str, text: &str, extra: &[(&str, &str)]| {
        let mut b = Response::builder()
            .status(status)
            .header("content-type", ctype);
        for (k, v) in extra {
            b = b.header(*k, *v);
        }
        Ok(b.body(Full::new(Bytes::from(text.to_owned())).boxed())
            .unwrap())
    };
    if up.front_502 {
        return full(
            502,
            "text/plain",
            "the proxy in front of the model server fell over",
            &[("x-upstream", "front")],
        );
    }
    if parts.uri.path().ends_with("/models") {
        return full(200, "application/json", &up.list, &[]);
    }
    let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    match req["model"].as_str().unwrap_or_default() {
        "deny" => full(403, "application/json", DENIED, &[("x-upstream", "mesh")]),
        "busy" => full(
            429,
            "application/json",
            r#"{"error":{"message":"the server is busy","type":"busy"}}"#,
            &[("retry-after", "7"), ("x-upstream", "mesh")],
        ),
        "down502" => full(
            502,
            "text/plain",
            "the proxy in front of the model server fell over",
            &[("x-upstream", "front")],
        ),
        _ => full(200, "application/json", ANSWER, &[("x-upstream", "mesh")]),
    }
}

async fn upstream(list: &str) -> Arc<Upstream> {
    upstream_as(list, false).await
}

/// [`upstream`] with every call answered as a broken front's 502.
async fn upstream_502(list: &str) -> Arc<Upstream> {
    upstream_as(list, true).await
}

async fn upstream_as(list: &str, front_502: bool) -> Arc<Upstream> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up = Arc::new(Upstream {
        addr: listener.local_addr().unwrap(),
        seen: Arc::default(),
        list: list.to_owned(),
        front_502,
    });
    let u = Arc::clone(&up);
    tokio::spawn(async move {
        loop {
            let (s, _) = listener.accept().await.unwrap();
            let u = Arc::clone(&u);
            tokio::spawn(async move {
                let svc = hyper::service::service_fn(move |r| answer(Arc::clone(&u), r));
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(s), svc)
                    .await;
            });
        }
    });
    up
}

/// An address nothing listens on. As in `proxy.rs`: the socket is kept, so
/// no test running beside this one can take the port and answer.
async fn closed() -> SocketAddr {
    let s = tokio::net::TcpSocket::new_v4().unwrap();
    s.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = s.local_addr().unwrap();
    std::mem::forget(s);
    addr
}

/// A server that hangs up on each call before any head: the connection
/// was made, so the gateway says the answer broke off.
async fn hangup() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (s, _) = listener.accept().await.unwrap();
            drop(s);
        }
    });
    addr
}

/// A server that accepts each call and never sends a head, so the
/// gateway's head limit is the only clock the test waits on.
async fn stalled() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (s, _) = listener.accept().await.unwrap();
            // Keep the socket open and answer nothing.
            tokio::spawn(async move { std::mem::forget(s) });
        }
    });
    addr
}

// --- The gateway --------------------------------------------------------------

struct Gw {
    addr: SocketAddr,
    /// The gateway's records: held so they have somewhere to go, and read
    /// where a test asks what was recorded.
    records: mpsc::UnboundedReceiver<gateway::records::Record>,
}

/// `main` on `servers` as written (the first with a token), `empty` with no
/// server at all, and `other` on a server nothing listens on.
async fn gateway_of(list: Vec<String>) -> Gw {
    let config = Config::parse(&config_text(list).await, test_env).unwrap();
    gw_start(config).await
}

/// The settings text of [`gateway_of`]: its pools and their callers.
async fn config_text(list: Vec<String>) -> String {
    format!(
        r#"
listen = "127.0.0.1:0"
records = "/dev/null"
[[pool]]
name = "main"
servers = [{}]
[[pool]]
name = "empty"
servers = []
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
name = "factory-e"
pool = "empty"
key_env = "EMPTY"
"#,
        list.join(", "),
        closed().await
    )
}

fn test_env(var: &str) -> Option<String> {
    match var {
        "KEY" => Some(KEY.into()),
        "OTHER" => Some(OTHER_POOL_KEY.into()),
        "EMPTY" => Some(EMPTY_KEY.into()),
        "TOKEN" => Some(TOKEN.into()),
        _ => None,
    }
}

/// The spawn of [`gateway_of`], for a config made another way.
async fn gw_start(config: Config) -> Gw {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(Gateway::new(config, tx, InFlight::default()).serve(listener));
    Gw { addr, records: rx }
}

/// [`gateway_of`] with each server's URL as given and the models it names,
/// `None` for every model.
async fn gateway_at(servers: &[(&str, Option<&[&str]>)]) -> Gw {
    let list = servers
        .iter()
        .enumerate()
        .map(|(i, (u, models))| {
            let token = if i == 0 {
                ", token_env = \"TOKEN\""
            } else {
                ""
            };
            match models {
                Some(m) => format!("{{ url = \"{u}\"{token}, models = {m:?} }}"),
                None => format!("{{ url = \"{u}\"{token} }}"),
            }
        })
        .collect();
    gateway_of(list).await
}

async fn send(
    gw: &Gw,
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
        .uri(format!("http://{}{path}", gw.addr))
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

fn headers_of(h: &HeaderMap) -> Value {
    let get = |k: &str| {
        h.get(k)
            .and_then(|v| v.to_str().ok())
            .map_or(Value::Null, |s| json!(s))
    };
    json!({
        "content-type": get("content-type"),
        "x-upstream": get("x-upstream"),
        "retry-after": get("retry-after"),
    })
}

/// The answer as a snapshot: status, the headers that carry meaning, and
/// the body as JSON where it is JSON, or by its size and start where it is
/// plain text a server sent that way.
async fn snap(res: Response<Incoming>) -> Value {
    let status = res.status().as_u16();
    let headers = headers_of(res.headers());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = match serde_json::from_slice::<Value>(&bytes) {
        Ok(v) => v,
        Err(_) => {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            json!({"chars": text.chars().count(), "starts": text.chars().take(80).collect::<String>()})
        }
    };
    json!({"status": status, "headers": headers, "body": body})
}

const CHAT: &str = r#"{"model":"chat","messages":[]}"#;

/// A call, answered as one snapshot.
async fn ask(
    gw: &Gw,
    method: &str,
    path: &str,
    key: Option<&str>,
    headers: &[(&str, &str)],
    body: &str,
) -> Value {
    snap(send(gw, method, path, key, headers, body).await).await
}

#[tokio::test]
async fn the_refusals_answer_as_they_do() {
    let gw = gateway_of(vec![]).await;
    // A path the gateway itself stops, before any key is read.
    check(
        "gateway.refuse.not-v1.json",
        &ask(&gw, "GET", "/main/chat/completions", None, &[], "").await,
    );
    check(
        "gateway.refuse.v1-alone.json",
        &ask(&gw, "GET", "/main/v1", None, &[], "").await,
    );
    check(
        "gateway.refuse.no-pool.json",
        &ask(&gw, "GET", "/ghost/v1/chat/completions", None, &[], "").await,
    );
    check(
        "gateway.refuse.no-key.json",
        &ask(&gw, "POST", "/main/v1/chat/completions", None, &[], CHAT).await,
    );
    check(
        "gateway.refuse.other-key.json",
        &ask(
            &gw,
            "POST",
            "/main/v1/chat/completions",
            Some(OTHER_POOL_KEY),
            &[],
            CHAT,
        )
        .await,
    );
    check(
        "gateway.refuse.method.json",
        &ask(&gw, "TRACE", "/main/v1/models", Some(KEY), &[], "").await,
    );
    check(
        "gateway.refuse.path.json",
        &ask(&gw, "GET", "/main/v1//models", Some(KEY), &[], "").await,
    );
    // HEAD is refused where it is refused today, before a model server
    // is asked: no arm takes the verb, and the refusals do not look at
    // it. #2091 moves the request path; these are its answers before it
    // moves.
    check(
        "gateway.head.not-v1.json",
        &ask(&gw, "HEAD", "/main/chat/completions", None, &[], "").await,
    );
    check(
        "gateway.head.no-key.json",
        &ask(&gw, "HEAD", "/main/v1/chat/completions", None, &[], "").await,
    );
}

#[tokio::test]
async fn the_head_verb_answers_as_it_does() {
    // HEAD past the refusals today: the relay takes it verbatim and the
    // models fan-out does not. A follow-up of #2091 moves the relay and
    // the serve; these hold what the caller sees now.
    let a = upstream(MODELS_A).await;
    let gw = gateway_at(&[(&format!("http://{}/v1", a.addr), Some(&["chat"][..]))]).await;
    check(
        "gateway.head.relayed.json",
        &ask(
            &gw,
            "HEAD",
            "/main/v1/chat/completions",
            Some(KEY),
            &[],
            CHAT,
        )
        .await,
    );
    let seen = a.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].method, "HEAD", "the relay lost the verb");
    assert_eq!(seen[0].path, "/v1/chat/completions");
    // The models side: the fan-out takes GET alone, so a HEAD reaches
    // the first server of the pool as a relay call, not as the list.
    check(
        "gateway.head.models.json",
        &ask(&gw, "HEAD", "/main/v1/models", Some(KEY), &[], "").await,
    );
    let seen = a.seen();
    assert_eq!(seen.len(), 2, "the fan-out answered a HEAD");
    assert_eq!(seen[1].method, "HEAD");
    assert_eq!(seen[1].path, "/v1/models");
}

#[tokio::test]
async fn a_pool_with_no_server_answers_as_it_does() {
    let gw = gateway_of(vec![]).await;
    check(
        "gateway.empty.pool.json",
        &ask(
            &gw,
            "POST",
            "/empty/v1/chat/completions",
            Some(EMPTY_KEY),
            &[],
            CHAT,
        )
        .await,
    );
}

#[tokio::test]
async fn servers_that_cannot_be_reached_or_answer_brokenly_answer_as_they_do() {
    let all_closed = gateway_at(&[(&format!("http://{}/v1", closed().await), None)]).await;
    check(
        "gateway.all-closed.json",
        &ask(
            &all_closed,
            "POST",
            "/main/v1/chat/completions",
            Some(KEY),
            &[],
            CHAT,
        )
        .await,
    );

    // The last server's 502, 403 and busy 429 are the caller's answer as
    // they came: the gateway reached a model server and got an answer. The
    // 429 is the one sample whose Retry-After is not null.
    let up = upstream("").await;
    let gw = gateway_at(&[(&format!("http://{}/v1", up.addr), None)]).await;
    check(
        "gateway.502.relayed.json",
        &ask(
            &gw,
            "POST",
            "/main/v1/chat/completions",
            Some(KEY),
            &[],
            r#"{"model":"down502","messages":[]}"#,
        )
        .await,
    );
    check(
        "gateway.403.relayed.json",
        &ask(
            &gw,
            "POST",
            "/main/v1/chat/completions",
            Some(KEY),
            &[],
            r#"{"model":"deny","messages":[]}"#,
        )
        .await,
    );
    check(
        "gateway.429.relayed.json",
        &ask(
            &gw,
            "POST",
            "/main/v1/chat/completions",
            Some(KEY),
            &[],
            r#"{"model":"busy","messages":[]}"#,
        )
        .await,
    );
}

#[tokio::test]
async fn a_model_no_server_takes_answers_as_it_does() {
    let up = upstream("").await;
    let gw = gateway_at(&[(&format!("http://{}/v1", up.addr), Some(&["coder"][..]))]).await;
    check(
        "gateway.model.not-taken.json",
        &ask(
            &gw,
            "POST",
            "/main/v1/chat/completions",
            Some(KEY),
            &[],
            CHAT,
        )
        .await,
    );
    assert!(
        up.seen().is_empty(),
        "a call went to a server that does not take the model"
    );
}

#[tokio::test]
async fn the_models_side_answers_as_it_does() {
    // Each server lists three models and takes two: a list the gateway
    // reads off the servers, cut to what they take, the first entry winning
    // for a model two servers list.
    let a = upstream(MODELS_A).await;
    let b = upstream(MODELS_B).await;
    let gw = gateway_at(&[
        (
            &format!("http://{}/v1", a.addr),
            Some(&["chat", "coder"][..]),
        ),
        (
            &format!("http://{}/v1", b.addr),
            Some(&["coder", "vision"][..]),
        ),
    ])
    .await;
    check(
        "gateway.models.fanout.json",
        &ask(&gw, "GET", "/main/v1/models", Some(KEY), &[], "").await,
    );
    assert_eq!(a.seen()[0].path, "/v1/models");
    assert_eq!(
        a.seen()[0].headers["authorization"],
        format!("Bearer {TOKEN}")
    );
    assert!(
        b.seen()[0].headers.get("authorization").is_none(),
        "a server with no token was sent a key"
    );

    // None of the pool's servers answers: the gateway has no list to make.
    let down = gateway_at(&[(
        &format!("http://{}/v1", closed().await),
        Some(&["coder"][..]),
    )])
    .await;
    check(
        "gateway.models.down.json",
        &ask(&down, "GET", "/main/v1/models", Some(KEY), &[], "").await,
    );
}

#[tokio::test]
async fn what_the_forwarder_sends_is_kept_as_a_sample() {
    let up = upstream("").await;
    let gw = gateway_at(&[(&format!("http://{}/v1", up.addr), None)]).await;
    let resp = send(
        &gw,
        "POST",
        "/main/v1/chat/completions?tag=one",
        Some(KEY),
        &[("x-trace", "keep-me"), ("x-tehas-issue", "17")],
        CHAT,
    )
    .await;
    assert_eq!(resp.status(), 200);
    let _ = resp.into_body().collect().await.unwrap();
    let seen = up.seen().into_iter().next().expect("the call arrived");
    let get = |k: &str| {
        seen.headers
            .get(k)
            .and_then(|v| v.to_str().ok())
            .map_or(Value::Null, |s| json!(s))
    };
    // The caller's key became the pool's token, its trace header went on,
    // and the headers the gateway keeps for itself did not: the two `*_dropped`
    // members say so. `host` and `content-length` on the wire are hyper's
    // client's own, not the caller's, so they are not asked of here.
    let body: Value = serde_json::from_slice(&seen.body).expect("the fake got JSON");
    check(
        "gateway.forwarded.json",
        &json!({
            "method": seen.method,
            "path": seen.path,
            "authorization": get("authorization"),
            "content-type": get("content-type"),
            "x-trace": get("x-trace"),
            "accept-encoding-dropped": get("accept-encoding").is_null(),
            "x-tehas-issue-dropped": get("x-tehas-issue").is_null(),
            "body": body,
        }),
    );
}

/// The models road prepares its upstream headers of its own (#2180), so
/// it is pinned the same way: the caller's key became the pool's token,
/// the headers the gateway keeps for itself did not arrive, and the key's
/// own bytes are nowhere the server saw, no header value and no body.
#[tokio::test]
async fn what_the_models_list_sends_upstream_is_kept_as_a_sample() {
    // Two servers: the pool's token server, whose wire is kept as a
    // sample, and a server with no token, which gets no key at all.
    let up = upstream(MODELS_A).await;
    let bare = upstream(MODELS_B).await;
    let gw = gateway_at(&[
        (
            &format!("http://{}/v1", up.addr),
            Some(&["chat", "coder", "vision"][..]),
        ),
        (
            &format!("http://{}/v1", bare.addr),
            Some(&["coder", "vision"][..]),
        ),
    ])
    .await;
    // The caller's key on the wire twice: putting the pool's token in is
    // not enough, the strip must take every copy the caller sent, or a
    // second one goes on with the bearer left to the first.
    let answer = ask(
        &gw,
        "GET",
        "/main/v1/models",
        Some(KEY),
        &[
            ("x-trace", "keep-me"),
            ("x-tehas-issue", "17"),
            ("authorization", &format!("Bearer {KEY}")),
        ],
        "",
    )
    .await;
    assert_eq!(answer["status"], 200, "{answer}");
    let seen = up.seen().into_iter().next().expect("the list call arrived");
    let get = |k: &str| {
        seen.headers
            .get(k)
            .and_then(|v| v.to_str().ok())
            .map_or(Value::Null, |s| json!(s))
    };
    // The key's own bytes, in no value the server saw, body among them:
    // the rule, not only its one header.
    let mut wire: Vec<u8> = seen.body.to_vec();
    for v in seen.headers.values() {
        wire.extend_from_slice(v.as_bytes());
    }
    let key = KEY.as_bytes();
    let key_shown = wire.windows(key.len()).any(|w| w == key);
    assert!(!key_shown, "the caller's key reached the model server");
    assert_eq!(get("authorization"), json!(format!("Bearer {TOKEN}")));
    // The no-token server is where the strip is felt: nothing inserts a
    // bearer there, so an unstripped key of the caller would go on whole.
    let bare_seen = bare
        .seen()
        .into_iter()
        .next()
        .expect("the server with no token was asked too");
    let mut bare_wire: Vec<u8> = bare_seen.body.to_vec();
    for v in bare_seen.headers.values() {
        bare_wire.extend_from_slice(v.as_bytes());
    }
    assert!(
        !bare_wire.windows(key.len()).any(|w| w == key),
        "the caller's key reached the server with no token"
    );
    assert!(
        bare_seen.headers.get("authorization").is_none(),
        "a server with no token was sent a key"
    );
    check(
        "gateway.models.forwarded.json",
        &json!({
            "method": seen.method,
            "path": seen.path,
            "authorization": get("authorization"),
            "x-trace": get("x-trace"),
            "accept-encoding-dropped": get("accept-encoding").is_null(),
            "x-tehas-issue-dropped": get("x-tehas-issue").is_null(),
            "caller-key-dropped": !key_shown,
        }),
    );
}

#[tokio::test]
async fn a_body_past_the_bound_is_refused_as_it_does() {
    let up = upstream("").await;
    let gw = gateway_at(&[(&format!("http://{}/v1", up.addr), None)]).await;
    let pad = "x".repeat(BODY_MAX);
    check(
        "gateway.413.json",
        &ask(
            &gw,
            "POST",
            "/main/v1/chat/completions",
            Some(KEY),
            &[],
            &format!(r#"{{"model":"chat","pad":"{pad}"}}"#),
        )
        .await,
    );
    assert!(
        up.seen().is_empty(),
        "a body the gateway refused reached the model server"
    );
}

/// One body past the bound, shared: every oversized call here sends
/// the same bytes, so the pad is built once.
fn overlarge() -> &'static str {
    static BODY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BODY.get_or_init(|| format!(r#"{{"model":"chat","pad":"{}"}}"#, "x".repeat(BODY_MAX)))
}

#[tokio::test]
async fn an_oversized_body_with_no_key_is_answered_as_it_does() {
    let up = upstream("").await;
    let gw = gateway_at(&[(&format!("http://{}/v1", up.addr), None)]).await;
    check(
        "gateway.limit.no-key.json",
        &ask(
            &gw,
            "POST",
            "/main/v1/chat/completions",
            None,
            &[],
            overlarge(),
        )
        .await,
    );
    assert!(
        up.seen().is_empty(),
        "an oversized call with no key reached the model server"
    );
}

#[tokio::test]
async fn an_oversized_body_of_a_pool_that_is_not_there_is_answered_as_it_does() {
    let up = upstream("").await;
    let gw = gateway_at(&[(&format!("http://{}/v1", up.addr), None)]).await;
    check(
        "gateway.limit.no-pool.json",
        &ask(
            &gw,
            "POST",
            "/ghost/v1/chat/completions",
            Some(KEY),
            &[],
            overlarge(),
        )
        .await,
    );
    assert!(
        up.seen().is_empty(),
        "an oversized call to a pool that is not there reached the model server"
    );
}

#[tokio::test]
async fn an_oversized_body_of_another_pool_is_answered_as_it_does() {
    let up = upstream("").await;
    let gw = gateway_at(&[(&format!("http://{}/v1", up.addr), None)]).await;
    check(
        "gateway.limit.other-key.json",
        &ask(
            &gw,
            "POST",
            "/main/v1/chat/completions",
            Some(OTHER_POOL_KEY),
            &[],
            overlarge(),
        )
        .await,
    );
    assert!(
        up.seen().is_empty(),
        "an oversized call with another pool's key reached the model server"
    );
}

#[tokio::test]
async fn an_oversized_body_off_the_v1_path_is_answered_as_it_does() {
    let up = upstream("").await;
    let gw = gateway_at(&[(&format!("http://{}/v1", up.addr), None)]).await;
    check(
        "gateway.limit.not-v1.json",
        &ask(
            &gw,
            "POST",
            "/main/chat/completions",
            Some(KEY),
            &[],
            overlarge(),
        )
        .await,
    );
    assert!(
        up.seen().is_empty(),
        "an oversized off-path call reached the model server"
    );
}

#[tokio::test]
async fn an_oversized_body_of_another_verb_is_refused_as_it_does() {
    let up = upstream("").await;
    let gw = gateway_at(&[(&format!("http://{}/v1", up.addr), None)]).await;
    check(
        "gateway.limit.put.json",
        &ask(
            &gw,
            "PUT",
            "/main/v1/chat/completions",
            Some(KEY),
            &[],
            overlarge(),
        )
        .await,
    );
    assert!(
        up.seen().is_empty(),
        "a refused body of another verb reached the model server"
    );
}

#[tokio::test]
async fn an_oversized_body_of_a_pool_with_no_server_is_refused_as_it_does() {
    let gw = gateway_of(vec![]).await;
    check(
        "gateway.limit.empty-pool.json",
        &ask(
            &gw,
            "POST",
            "/empty/v1/chat/completions",
            Some(EMPTY_KEY),
            &[],
            overlarge(),
        )
        .await,
    );
}

#[tokio::test]
async fn an_oversized_body_on_the_models_call_is_refused_as_it_does() {
    let up = upstream("").await;
    let gw = gateway_at(&[(&format!("http://{}/v1", up.addr), None)]).await;
    check(
        "gateway.limit.models.json",
        &ask(&gw, "GET", "/main/v1/models", Some(KEY), &[], overlarge()).await,
    );
    assert!(
        up.seen().is_empty(),
        "an oversized models call reached the model server"
    );
}

#[tokio::test]
async fn a_first_server_that_answers_502_hands_the_call_to_the_next() {
    let front = upstream_502("").await;
    let second = upstream("").await;
    let gw = gateway_at(&[
        (&format!("http://{}/v1", front.addr), None),
        (&format!("http://{}/v1", second.addr), None),
    ])
    .await;
    // The sample is the second server's 200: the request never reached a
    // model behind the broken front, so the first server's 502 stayed
    // between the gateway and it.
    check(
        "gateway.fallthrough.json",
        &ask(
            &gw,
            "POST",
            "/main/v1/chat/completions",
            Some(KEY),
            &[],
            CHAT,
        )
        .await,
    );
    assert_eq!(front.seen().len(), 1, "the first server was tried once");
    assert_eq!(second.seen().len(), 1, "the second server served once");
}

#[tokio::test]
async fn a_server_that_hangs_up_before_any_head_answers_as_it_does() {
    let addr = hangup().await;
    let gw = gateway_at(&[(&format!("http://{}/v1", addr), None)]).await;
    check(
        "gateway.brokeoff.json",
        &ask(
            &gw,
            "POST",
            "/main/v1/chat/completions",
            Some(KEY),
            &[],
            CHAT,
        )
        .await,
    );
}

#[tokio::test(start_paused = true)]
async fn a_server_that_never_sends_a_head_answers_as_it_does() {
    // The head limit is 30 seconds of the runtime's clock, which runs
    // fast here: the call, the stalled server and the test are the only
    // work the paused runtime has, so the clock reaches the limit while
    // all three wait. While the connect is still pending the nearest
    // timer is the connector's `CONNECT` of 5 s, not this one: under
    // heavy load the clock could jump to it first, and the test fails
    // loudly then, not wrongly.
    let addr = stalled().await;
    let gw = gateway_at(&[(&format!("http://{}/v1", addr), None)]).await;
    check(
        "gateway.head-timeout.json",
        &ask(
            &gw,
            "POST",
            "/main/v1/chat/completions",
            Some(KEY),
            &[],
            CHAT,
        )
        .await,
    );
}

#[tokio::test]
async fn a_server_url_a_parse_refused_answers_the_400() {
    // `Config::parse` refuses a URL a request cannot be made with
    // (#2119). Set one on a parsed config to reach the backstop arm:
    // the caller gets the 400, it is recorded like the other refusals
    // (#2126), and the connection task stands.
    let mut config = Config::parse(
        &config_text(vec![
            "{ url = \"http://192.0.2.7:8080/v1\", token_env = \"TOKEN\" }".into(),
        ])
        .await,
        test_env,
    )
    .unwrap();
    config.pools.get_mut("main").unwrap().servers[0]
        .url
        .push('<');
    let mut gw = gw_start(config).await;
    check(
        "gateway.400.cannot-forward.json",
        &ask(
            &gw,
            "POST",
            "/main/v1/chat/completions",
            Some(KEY),
            &[],
            CHAT,
        )
        .await,
    );
    let record = gw
        .records
        .try_recv()
        .expect("the 400 is recorded like the other refusals");
    assert_eq!(record.status, 400);
    assert_eq!(record.pool, "main");
    assert_eq!(record.caller, "factory-a");
}

#[tokio::test]
async fn a_models_call_of_a_pool_that_does_not_route_by_model_goes_to_a_server() {
    // The server names no model, so the pool does not route by model and
    // the call is forwarded whole: the caller sees the server's own list,
    // not a list the gateway made.
    let up = upstream(MODELS_A).await;
    let gw = gateway_at(&[(&format!("http://{}/v1", up.addr), None)]).await;
    check(
        "gateway.models.passthrough.json",
        &ask(&gw, "GET", "/main/v1/models", Some(KEY), &[], "").await,
    );
    assert_eq!(up.seen()[0].path, "/v1/models");
}

#[tokio::test]
async fn a_models_call_goes_on_past_a_server_it_cannot_make_a_request_to() {
    // `Config::parse` admits none of these URLs, so set one on a parsed
    // config: that server is not asked, as one that does not answer, and
    // the next server's list is the answer (#2126).
    let up = upstream(MODELS_A).await;
    let mut config = Config::parse(
        &config_text(vec![
            "{ url = \"http://192.0.2.7:8080/v1\", models = [\"chat\"] }".into(),
            format!(
                "{{ url = \"http://{}/v1\", models = [\"chat\", \"coder\", \"vision\"] }}",
                up.addr
            ),
        ])
        .await,
        test_env,
    )
    .unwrap();
    config.pools.get_mut("main").unwrap().servers[0]
        .url
        .push('<');
    let gw = gw_start(config).await;
    check(
        "gateway.models.refused-url.json",
        &ask(&gw, "GET", "/main/v1/models", Some(KEY), &[], "").await,
    );
    assert_eq!(up.seen()[0].path, "/v1/models");
}
