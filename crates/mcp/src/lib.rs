//! A client of a tehas factory's read-only MCP server (tehas
//! `host/docs/mcp-server.md`, "How an agent connects"): Streamable HTTP, POST
//! only, a bearer key and no `Origin` header. It shakes hands with
//! `initialize` of revision 2025-11-25, lists the tools, and then calls them.
//! The handshake and the list are kept, but a factory can be upgraded or
//! restarted under a long-lived client, so they are made again when a tool is
//! not on the list or a call fails.

pub mod records;
pub mod verbs;

use std::error::Error;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request, Uri};
use hyper_rustls::{HttpsConnector, MaybeHttpsStream};
use hyper_util::client::legacy::Client as HttpClient;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::{Value, json};
use tokio::net::TcpStream;

/// The revision the handshake asks for. The server also speaks 2026-07-28,
/// which has no `initialize`; this client starts with one.
pub const PROTOCOL: &str = "2025-11-25";
/// The bound on one request, whole answer included. Read by the tests of
/// this crate and by the wording of a call that ran out; a caller of `Client`
/// does not set it.
const TIMEOUT: Duration = Duration::from_secs(20);
/// The bound on the name lookup and the TCP connect together, apart from
/// `TIMEOUT`. A name that does not answer and a port that answers nothing
/// fail in this time, not at the end of the whole bound (#166).
///
/// Read by the tests of this crate. `Client::new` fixes it, so a caller cannot
/// set it, and it stays out of the crate's API beside that. It must stay well
/// under `TIMEOUT`: `timed_out` reads half of it as the lookup's allowance, and
/// the whole call would stop bounding anything the moment the two met.
/// `Client::new` asserts they stay apart, and the tests assert the margin.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The word hyper-util's `ConnectError` writes for a lookup that did not
/// answer (`connect/http.rs`, `ConnectError::dns`, at 0.1.21). The crate keeps
/// the struct sealed, so this is the word the connector's error is known by.
const DNS_ERROR: &str = "dns error";
/// How much of the error text may carry. The deepest cause is the operating
/// system's sentence about a host the settings picked, so it is trimmed
/// rather than echoed whole: the words of the peer are not ours to print.
const WHY_MAX: usize = 200;
// A gzipped log is up to 16 MiB, and base64 makes it a third larger.
const ANSWER_MAX: usize = 32 << 20;
const SESSION_HEADER: &str = "mcp-session-id";
const VERSION_HEADER: &str = "mcp-protocol-version";
const INVALID_PARAMS: i64 = -32602;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpError {
    /// The factory's server does not have this tool (yet).
    Unavailable(String),
    /// The server turned the request away: 401, 403 or 405.
    Refused(u16),
    Failed(String),
}

impl fmt::Display for McpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            McpError::Unavailable(tool) => write!(f, "the factory has no MCP tool {tool}"),
            McpError::Refused(status) => {
                write!(f, "the MCP server refused the request: {status}")
            }
            McpError::Failed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for McpError {}

/// What the handshake gave, sent with every later request.
#[derive(Clone)]
struct Conn {
    session: Option<String>,
    version: String,
}

pub struct Client {
    http: HttpClient<Bounded, Full<Bytes>>,
    url: Uri,
    auth: HeaderValue,
    next_id: AtomicU64,
    /// The handshake and the tools it listed, once made.
    ready: Mutex<Option<(Conn, Vec<String>)>>,
}

// The key is left out, so a log line of a client never holds it (rule 5).
impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("url", &self.url.to_string())
            .finish_non_exhaustive()
    }
}

impl Client {
    /// A client of the server at `url` (http or https) with the key `key`.
    pub fn new(url: &str, key: String) -> Result<Client, String> {
        let uri: Uri = url
            .parse()
            .map_err(|_| format!("the MCP URL is not a URL: {url}"))?;
        match uri.scheme_str() {
            Some("http" | "https") => {}
            _ => return Err(format!("the MCP URL is not http or https: {url}")),
        }
        if uri.host().is_none_or(str::is_empty) {
            return Err(format!("the MCP URL has no host: {url}"));
        }
        if key.is_empty() {
            return Err("the MCP key is empty".into());
        }
        let mut auth = HeaderValue::from_str(&format!("Bearer {key}"))
            .map_err(|_| "the MCP key is not a header value".to_owned())?;
        auth.set_sensitive(true);
        // The two bounds are separate for a reason: the connect bound is what
        // fails a name that never answers, and the whole bound is what a slow
        // factory is allowed to take. The one must stay under the other.
        debug_assert!(CONNECT_TIMEOUT * 2 < TIMEOUT);
        let mut http = HttpConnector::new();
        // The outer bound is the one that fires. hyper-util divides a connect
        // timeout over the addresses of one host and starts the second address
        // family only after its own happy-eyeballs wait, so the inner bound is
        // a backstop kept short on purpose: given the whole of
        // `CONNECT_TIMEOUT` it ends the wait itself, at the preferred family,
        // and never lets a working address of the other family be tried.
        http.set_connect_timeout(Some(CONNECT_TIMEOUT / 4));
        http.set_happy_eyeballs_timeout(Some(Duration::from_millis(200)));
        // The request is small and the answer follows it, so waiting for the
        // answer before the bytes are sent costs a round trip on every call.
        http.set_nodelay(true);
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_or_http()
            .enable_http1()
            .wrap_connector(http);
        Ok(Client {
            http: HttpClient::builder(TokioExecutor::new()).build(Bounded::new(https)),
            url: uri,
            auth,
            next_id: AtomicU64::new(1),
            ready: Mutex::new(None),
        })
    }

    /// The `structuredContent` of the tool `tool` called with `args`.
    pub async fn call(&self, tool: &str, args: Value) -> Result<Value, McpError> {
        let (mut conn, mut tools, fresh) = self.ready().await?;
        // A list kept from earlier may predate an upgrade that added the
        // tool, so it is asked for once more before the tool is called
        // missing.
        if !fresh && !tools.iter().any(|t| t == tool) {
            self.forget();
            (conn, tools, _) = self.ready().await?;
        }
        if !tools.iter().any(|t| t == tool) {
            return Err(McpError::Unavailable(tool.to_owned()));
        }
        let (result, _) = self
            .send(
                "tools/call",
                Some(json!({"name": tool, "arguments": args})),
                Some(&conn),
            )
            .await
            .map_err(|e| match e {
                // A server that listed the tool may still not know it.
                Rpc::Error(code, message) if code == INVALID_PARAMS && message.contains(tool) => {
                    self.forget();
                    McpError::Unavailable(tool.to_owned())
                }
                // The factory may be down or restarted, its session gone:
                // the next call shakes hands again. A refusal is about the
                // key, which a new handshake does not change.
                Rpc::Failed(why) => {
                    self.forget();
                    McpError::Failed(why)
                }
                e => e.into(),
            })?;
        if result["isError"].as_bool() == Some(true) {
            return Err(McpError::Failed(format!(
                "{tool}: {}",
                text_of(&result).unwrap_or_else(|| "a tool error".into())
            )));
        }
        result
            .get("structuredContent")
            .cloned()
            .ok_or_else(|| McpError::Failed(format!("{tool}: the answer has no structuredContent")))
    }

    /// The tools the server lists for this key now, not the list kept from
    /// earlier: a key's scope can change under a long-lived client.
    pub async fn tools(&self) -> Result<Vec<String>, McpError> {
        self.forget();
        let (_, tools, _) = self.ready().await?;
        Ok(tools)
    }

    /// Drops the kept handshake and list, so the next call makes them again.
    fn forget(&self) {
        *self.ready.lock().expect("ready lock") = None;
    }

    /// The handshake and the tools, kept or made now. The flag says they
    /// were made now.
    async fn ready(&self) -> Result<(Conn, Vec<String>, bool), McpError> {
        if let Some((conn, tools)) = self.ready.lock().expect("ready lock").as_ref() {
            return Ok((conn.clone(), tools.clone(), false));
        }
        let (result, session) = self
            .send(
                "initialize",
                Some(json!({
                    "protocolVersion": PROTOCOL,
                    "capabilities": {},
                    "clientInfo": {"name": "industry-mcp", "version": env!("CARGO_PKG_VERSION")},
                })),
                None,
            )
            .await?;
        let conn = Conn {
            session,
            version: result["protocolVersion"]
                .as_str()
                .unwrap_or(PROTOCOL)
                .to_owned(),
        };
        self.send("notifications/initialized", None, Some(&conn))
            .await?;
        let (list, _) = self
            .send("tools/list", Some(json!({})), Some(&conn))
            .await?;
        // A list read in part reads as a narrower key than it is.
        if !list["nextCursor"].is_null() {
            return Err(McpError::Failed(
                "tools/list: the list has more pages".into(),
            ));
        }
        let tools: Vec<String> = list["tools"]
            .as_array()
            .ok_or_else(|| McpError::Failed("tools/list: the answer has no tools".into()))?
            .iter()
            .map(|t| t["name"].as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(|| McpError::Failed("tools/list: a tool has no name".into()))?;
        *self.ready.lock().expect("ready lock") = Some((conn.clone(), tools.clone()));
        Ok((conn, tools, true))
    }

    /// One JSON-RPC message. Without `params` it is a notification, and the
    /// answer is not read. Gives the result and the session id the server
    /// gave, if any.
    async fn send(
        &self,
        method: &str,
        params: Option<Value>,
        conn: Option<&Conn>,
    ) -> Result<(Value, Option<String>), Rpc> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let message = match &params {
            Some(p) => json!({"jsonrpc": "2.0", "id": id, "method": method, "params": p}),
            None => json!({"jsonrpc": "2.0", "method": method}),
        };
        // No Origin header: the server answers one with 403.
        let mut req = Request::builder()
            .method(Method::POST)
            .uri(self.url.clone())
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header(header::AUTHORIZATION, self.auth.clone());
        if let Some(c) = conn {
            req = req.header(VERSION_HEADER, &c.version);
            if let Some(s) = &c.session {
                req = req.header(SESSION_HEADER, s);
            }
        }
        let req = req
            .body(Full::new(Bytes::from(message.to_string())))
            .map_err(|e| Rpc::Failed(format!("{method}: {e}")))?;
        let (status, session, sse, bytes) = tokio::time::timeout(TIMEOUT, async {
            let res = self
                .http
                .request(req)
                .await
                .map_err(|e| Rpc::Failed(format!("{method}: {}", connect_of(&e))))?;
            let status = res.status().as_u16();
            let get = |name| {
                res.headers()
                    .get(name)
                    .and_then(|v: &HeaderValue| v.to_str().ok())
                    .map(str::to_owned)
            };
            let session = get(SESSION_HEADER);
            let sse = get(header::CONTENT_TYPE.as_str())
                .is_some_and(|v| v.starts_with("text/event-stream"));
            let bytes = Limited::new(res.into_body(), ANSWER_MAX)
                .collect()
                .await
                .map_err(|_| Rpc::Failed(format!("{method}: the answer is too long or broke off")))?
                .to_bytes();
            Ok::<_, Rpc>((status, session, sse, bytes))
        })
        .await
        .map_err(|_| {
            Rpc::Failed(format!(
                "{method}: no answer in {} seconds",
                TIMEOUT.as_secs()
            ))
        })??;
        if matches!(status, 401 | 403 | 405) {
            return Err(Rpc::Refused(status));
        }
        if !(200..300).contains(&status) {
            return Err(Rpc::Failed(format!(
                "{method}: the MCP server answered {status}"
            )));
        }
        if params.is_none() {
            return Ok((Value::Null, session));
        }
        let answer = if sse {
            from_stream(&bytes, id)
        } else {
            serde_json::from_slice(&bytes).ok()
        }
        .ok_or_else(|| Rpc::Failed(format!("{method}: the answer is not JSON-RPC")))?;
        if let Some(err) = answer.get("error") {
            return Err(Rpc::Error(
                err["code"].as_i64().unwrap_or(0),
                err["message"].as_str().unwrap_or("").to_owned(),
            ));
        }
        match answer.get("result") {
            Some(r) => Ok((r.clone(), session)),
            None => Err(Rpc::Failed(format!("{method}: the answer has no result"))),
        }
    }
}

/// The name lookup and the TCP connect, under `CONNECT_TIMEOUT` together.
///
/// `HttpConnector::set_connect_timeout` bounds only the TCP connect, and it
/// shares that time out over the addresses of one host, so neither step on
/// its own is the bound the issue asks for. The connector's whole answer is
/// bounded here instead: the lookup is part of that answer, so one bound
/// covers both steps together. On one installation an AAAA lookup hung for
/// the whole of `TIMEOUT` and came back as a generic client error (#166);
/// now the error names the host:port and says which step ran out.
///
/// `Response` is written out rather than inferred, and must stay the answer
/// of the stack in `Client::new`: `HttpsConnector::<HttpConnector>::call`
/// gives a `MaybeHttpsStream` of the `TokioIo<TcpStream>` that
/// `HttpConnector::call_async` returns. `Bounded::new` is the only place the
/// pair is put together, so the two cannot drift apart.
#[derive(Clone)]
struct Bounded {
    inner: HttpsConnector<HttpConnector>,
    /// How long `call` waits for one answer. There is one value for every
    /// client today, `CONNECT_TIMEOUT`, and `new` is the only place it is put
    /// here; the field is where a per-client bound would go, so that the half
    /// the step is read from and the bound that fires stay one number.
    connect: Duration,
}

impl Bounded {
    /// The connector over `inner`, bounded by `CONNECT_TIMEOUT`. The one
    /// place the inner stack and `Response` above are put together.
    fn new(inner: HttpsConnector<HttpConnector>) -> Bounded {
        Bounded {
            inner,
            connect: CONNECT_TIMEOUT,
        }
    }
}

impl fmt::Debug for Bounded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Bounded")
            .field("connect", &self.connect)
            .finish_non_exhaustive()
    }
}

impl tower_service::Service<Uri> for Bounded {
    // The error is a box of `ConnectFailed`, whose words name the step and
    // the host:port, because the client's own connect error says only
    // "client error (Connect)".
    //
    // The three types are written out because hyper-util's blanket `Connect`
    // impl reads them, not this impl: `Response` must be `Read + Write +
    // Connection + Unpin + Send + 'static`, `Error` must be
    // `Into<Box<dyn Error + Send + Sync>>`, `Future` must be `Unpin + Send`,
    // and `Self` must be `Send + 'static` (`client/legacy/connect/mod.rs`,
    // `ConnectSvc`, at 0.1.21). `the_connector_is_a_connector` is what holds
    // the crate to them.
    type Response = MaybeHttpsStream<TokioIo<TcpStream>>;
    type Error = Box<dyn Error + Send + Sync>;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    // Readiness is not a timed step: the resolver of the pinned hyper-util
    // answers `poll_ready` at once (`connect/dns.rs`, `GaiResolver`, 0.1.21),
    // so an error here is the connector's own words and no step is claimed.
    // A future resolver that blocks in `poll_ready` would block the caller
    // past both bounds, since the client bounds the request and not the
    // connector's readiness; re-check this on a connector bump.
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner
            .poll_ready(cx)
            .map_err(|e| message_boxed(&*e, None))
    }

    fn call(&mut self, dst: Uri) -> Self::Future {
        let mut inner = self.inner.clone();
        let connect = self.connect;
        // What the connection is for, as the error names it. The brackets of
        // a literal IPv6 host are part of the URL, not of the name an error
        // gives, as `HttpConnector` itself reads it.
        let host = host_of(&dst);
        let host_port = format!("{host}:{}", port_of(&dst));
        Box::pin(async move {
            let began = Instant::now();
            // One bound over the connector's whole answer, which is the name
            // lookup and the TCP connect together.
            match tokio::time::timeout(connect, inner.call(dst)).await {
                // The connector answered by itself, so its words say what
                // happened: "Connection refused" for a port that is closed,
                // "dns error" for a name that did not come back.
                Ok(Ok(stream)) => Ok(stream),
                Ok(Err(e)) => Err(message_boxed(&*e, Some(&host_port))),
                // Past the bound with the connector still at work and no
                // words of its own.
                Err(_) => Err(Box::<dyn Error + Send + Sync>::from(timed_out(
                    &host_port,
                    began.elapsed(),
                    connect,
                ))),
            }
        })
    }
}

/// The host of `dst` as an error names it: the brackets of a literal IPv6
/// host are part of the URL, not of the name. As hyper-util's own
/// `strip_ipv6_brackets` does it, on one read: a host with only one bracket
/// keeps it.
fn host_of(dst: &Uri) -> &str {
    let raw = dst.host().unwrap_or("");
    raw.strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(raw)
}

/// The port of `dst`, defaulting by scheme as `HttpConnector`'s own
/// `get_host_port` does (443 for https, 80 otherwise).
fn port_of(dst: &Uri) -> u16 {
    dst.port_u16().unwrap_or(match dst.scheme_str() {
        Some("https") => 443,
        _ => 80,
    })
}

/// The words of a connect that was still at work when its bound ran out.
///
/// The connector gave nothing, so the time alone says which step: a lookup
/// that answers at all answers well inside half the bound, so a step still
/// going at half of it has been connecting to what the lookup returned.
fn timed_out(host_port: &str, spent: Duration, connect: Duration) -> ConnectFailed {
    let step = if spent < connect / 2 {
        "the name lookup"
    } else {
        "the connect"
    };
    ConnectFailed::new(
        step,
        Some(host_port),
        format!("no answer in {} seconds", connect.as_secs()),
    )
}

/// The connection that was not made, with the step and the host:port it was
/// for. A refused port reads as a refused connect, not as a client that gave
/// up on the whole call. It is the error of `Bounded`, which is not a name
/// the caller of `Client` needs: what reaches them is its words, inside
/// [`McpError::Failed`].
///
/// It carries no cause: the words are the point of it, and the caller of
/// `Client` is shown `McpError::Failed`, not this error's chain. What the
/// operating system said is in `why`, trimmed to one line.
struct ConnectFailed {
    step: &'static str,
    host_port: Option<String>,
    why: String,
}

impl ConnectFailed {
    fn new(step: &'static str, host_port: Option<&str>, why: String) -> ConnectFailed {
        ConnectFailed {
            step,
            host_port: host_port.map(str::to_owned),
            why,
        }
    }
}

impl fmt::Display for ConnectFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A readiness failure has no host to name: the connector is not yet
        // asked for one. `poll_ready` is the only caller that gives none.
        match &self.host_port {
            Some(host_port) => write!(f, "{} of {} failed: {}", self.step, host_port, self.why),
            None => write!(f, "{} failed: {}", self.step, self.why),
        }
    }
}

// The client wraps the connector's error in its own box and hands it out as
// a `source()`, so a caller who prints it prints these words, not a dump of
// the struct.
impl fmt::Debug for ConnectFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Error for ConnectFailed {}

/// The words of an error, in one walk of its causes: the words the connector
/// itself said, the deepest cause's, and whether the connector said anything
/// of its own.
///
/// The furthest cause is the one that says what happened — a hyper connect
/// error says "tcp connect error" alone and keeps the refused connection
/// underneath it — and it is the words the caller is given. The connector's
/// own sentence names the step, so it is read from the top of the chain only:
/// a cause that happens to carry the same words is not the connector speaking.
/// `said_something` is false for a step of `Bounded` that ran out, which brings
/// no sentence at all.
fn words_of(e: &(dyn Error + 'static)) -> (String, String, bool) {
    let top = first_line(e);
    let mut deepest = top.clone();
    let mut cause = e.source();
    while let Some(c) = cause {
        deepest = first_line(c);
        cause = c.source();
    }
    (top, deepest, e.source().is_some())
}

/// The first line of an error, kept to [`WHY_MAX`] bytes. A peer's sentence
/// reaches here through the cause chain, so it is neither printed in full nor
/// printed across lines.
fn first_line(e: &(dyn Error + 'static)) -> String {
    let text = e.to_string();
    let cut = match text.find(['\n', '\r']) {
        Some(i) => &text[..i],
        None => text.as_str(),
    };
    match cut.char_indices().nth(WHY_MAX) {
        Some((i, _)) => format!("{}\u{2026}", &cut[..i]),
        None => cut.to_owned(),
    }
}

/// Which step of a connection an error of the connector is about.
///
/// The connector names its own step, and only its own word is read: the word
/// in [`DNS_ERROR`] is a lookup that did not answer, "tcp connect error" is a
/// connect, each keeping the operating system's words as the cause underneath
/// (`connect/http.rs`, `ConnectError`, hyper-util 0.1.21). `said_something`
/// carries that distinction: a cause which happens to print one of those words
/// is not the connector speaking, and nothing else in the chain may claim a
/// step. Everything else is the connect — a lookup has an answer of its own to
/// give, and the step that says nothing is the connect.
///
/// The cause's words are deliberately not read for the step. The pinned
/// hyper-util renders its own per-address timeout as "tcp connect error" over
/// tokio's "deadline has elapsed" (http.rs, 0.1.21), so a probe of the cause
/// would blame a black-holed connect on the lookup, which is the mistake #166
/// is about. A step that gave no words at all is told by the time it had, in
/// [`timed_out`].
fn step_of(top: &str, said_something: bool) -> &'static str {
    if said_something && top == DNS_ERROR {
        "the name lookup"
    } else {
        "the connect"
    }
}

/// The error of a connector failure, in the words of the connector and the
/// step it was at. `host_port` is what the connection was for; `None` for a
/// failure before a host was asked for, which only `poll_ready` sees.
fn message_boxed(
    e: &(dyn Error + 'static),
    host_port: Option<&str>,
) -> Box<dyn Error + Send + Sync> {
    // The words of the furthest cause, which is what a closed port says
    // plainly: a connector's own sentence names only the step. No time is
    // read here: the connector answered, so it said what it was at, and the
    // half-bound reading belongs to `timed_out`, where nothing answered.
    let (top, why, said_something) = words_of(e);
    let step = step_of(&top, said_something);
    Box::<dyn Error + Send + Sync>::from(ConnectFailed::new(step, host_port, why))
}

/// What a request failed on. The host and port are already in the words of
/// `ConnectFailed`, which `Bounded` put there for the host it was called for.
///
/// A connection that was not made reaches the caller as one word from the
/// HTTP client, so the step and the host come from what the connector said
/// (#166). Anything else is the answer of a server, which is told as it came.
fn connect_of(e: &hyper_util::client::legacy::Error) -> String {
    if !e.is_connect() {
        return format!("the MCP server: {e}");
    }
    // The client's own sentence is a bare "client error (Connect)"; the
    // connector's answer is the source under it, and `Bounded` has already
    // put the step and the host:port into its words. A connect error always
    // carries the connector's error as its source, so the fallthrough is for
    // a hyper that stops doing so.
    e.source()
        .map(|cause| words_of(cause).1)
        .unwrap_or_else(|| e.to_string())
}

/// A failed request, before it is known which tool it was for.
enum Rpc {
    Refused(u16),
    Error(i64, String),
    Failed(String),
}

impl From<Rpc> for McpError {
    fn from(e: Rpc) -> McpError {
        match e {
            Rpc::Refused(s) => McpError::Refused(s),
            Rpc::Error(code, message) => McpError::Failed(format!("JSON-RPC {code}: {message}")),
            Rpc::Failed(why) => McpError::Failed(why),
        }
    }
}

/// The message of id `id` in an event stream answer.
fn from_stream(bytes: &[u8], id: u64) -> Option<Value> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mine = |data: &str| {
        serde_json::from_str::<Value>(data)
            .ok()
            .filter(|v| v["id"].as_u64() == Some(id))
    };
    let mut data = String::new();
    for line in text.lines().chain([""]) {
        if line.is_empty() {
            if let Some(v) = mine(&data) {
                return Some(v);
            }
            data.clear();
        } else if let Some(rest) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
        }
    }
    None
}

#[cfg(test)]
mod connect_tests {
    use super::*;

    /// The four bounds hyper-util's blanket `Connect` impl asks of a
    /// `Service<Uri>` (`client/legacy/connect/mod.rs`, `ConnectSvc`, at
    /// 0.1.21), named so that a break points here rather than at a trait this
    /// crate never mentions: `Response: Read + Write + Connection + Unpin +
    /// Send + 'static`, `Error: Into<Box<dyn Error + Send + Sync>>`,
    /// `Future: Unpin + Send`, and `Self: Send + 'static`.
    fn assert_connect<S: hyper_util::client::legacy::connect::Connect>() {}

    #[test]
    fn the_connector_is_a_connector() {
        assert_connect::<Bounded>();
        // `Bounded::new` is the only place `inner` and `Response` are put
        // together, so the field and its response type cannot drift apart.
        assert_eq!(Bounded::new(https_connector()).connect, CONNECT_TIMEOUT);
    }

    fn https_connector() -> HttpsConnector<HttpConnector> {
        hyper_rustls::HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_or_http()
            .enable_http1()
            .wrap_connector(HttpConnector::new())
    }
}

/// The text items of a tool result, joined.
fn text_of(result: &Value) -> Option<String> {
    let parts: Vec<&str> = result["content"]
        .as_array()?
        .iter()
        .filter_map(|c| c["text"].as_str())
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lookup_s_word_names_the_lookup() {
        // The words the pinned hyper-util writes: `ConnectError`'s `Display`
        // is its `&'static str` alone, so this is the exact pair the classifier
        // sees (`connect/http.rs`, `ConnectError::dns`, 0.1.21).
        assert_eq!(step_of(DNS_ERROR, true), "the name lookup");
        // A word the connector did not say is not its word: only the top of
        // the chain is read as one.
        assert_eq!(step_of(DNS_ERROR, false), "the connect");
    }

    #[test]
    fn a_connect_s_word_names_the_connect() {
        assert_eq!(step_of("tcp connect error", true), "the connect");
        // A step that gave no word of its own is not read from the chain: the
        // time decides that one, in `timed_out`.
        assert_eq!(step_of("", false), "the connect");
    }

    #[test]
    fn the_words_of_a_cause_never_claim_a_step() {
        // The shape hyper-util gives a connect its own per-address bound ran
        // out on: "tcp connect error" over tokio's "deadline has elapsed"
        // (http.rs, 0.1.21). The cause's words must not be read as a step, or a
        // black-holed connect is blamed on the lookup — #166's mistake, in the
        // other direction.
        let (top, why, said_something) = words_of(&ConnectWord {
            msg: "tcp connect error",
            cause: Some(Box::new(std::io::Error::other("deadline has elapsed"))),
        });
        assert_eq!(why, "deadline has elapsed");
        assert_eq!(step_of(&top, said_something), "the connect");
    }

    #[test]
    fn a_connect_that_ran_out_is_blamed_by_the_time_it_had() {
        let half = CONNECT_TIMEOUT / 2;
        let early = timed_out("factory.example:443", Duration::ZERO, CONNECT_TIMEOUT);
        assert!(
            early
                .to_string()
                .starts_with("the name lookup of factory.example:443 failed"),
            "{early}"
        );
        let late = timed_out("factory.example:443", half, CONNECT_TIMEOUT);
        assert!(
            late.to_string()
                .starts_with("the connect of factory.example:443 failed"),
            "{late}"
        );
        assert!(
            late.to_string().contains("no answer in 5 seconds"),
            "{late}"
        );
    }

    #[test]
    fn a_failure_with_no_host_names_no_host() {
        // `poll_ready` is the only caller that has no host to give, and the
        // sentence says so rather than printing a bare colon.
        let e = ConnectFailed::new("the connect", None, "the connector's words".into());
        assert_eq!(e.to_string(), "the connect failed: the connector's words");
        let e = ConnectFailed::new("the connect", Some("h:1"), "words".into());
        assert_eq!(e.to_string(), "the connect of h:1 failed: words");
        // Debug mirrors Display, because the client hands this out as a
        // `source()` and a caller that prints it prints these words.
        assert_eq!(format!("{e:?}"), "the connect of h:1 failed: words");
    }

    #[test]
    fn the_words_of_an_error_are_its_deepest_cause_once() {
        // The shape hyper's connect error has: a bare word over the operating
        // system's sentence. The deepest cause is the one that says what
        // happened, and it is the one the caller is given.
        let os = std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "Connection refused");
        let top = ConnectWord {
            msg: "tcp connect error",
            cause: Some(Box::new(os)),
        };
        let (top_word, why, said_something) = words_of(&top);
        assert_eq!(top_word, "tcp connect error");
        assert_eq!(why, "Connection refused");
        assert!(said_something);
        assert_eq!(step_of(&top_word, said_something), "the connect");
        // The lookup's word, which is the one the whole of #166 turns on.
        let dns = ConnectWord {
            msg: DNS_ERROR,
            cause: Some(Box::new(std::io::Error::other(
                "failed to lookup address information: Name or service not known",
            ))),
        };
        let (top_word, _why, said_something) = words_of(&dns);
        assert_eq!(step_of(&top_word, said_something), "the name lookup");
        // With no cause, the error's own words are both halves, and it is
        // still the connector talking: the words of `Bounded`'s own timeout
        // come from `timed_out`, never through here.
        let only = ConnectWord {
            msg: "client error (Connect)",
            cause: None,
        };
        let (top_word, why, said_something) = words_of(&only);
        assert_eq!(top_word, "client error (Connect)");
        assert_eq!(why, "client error (Connect)");
        assert!(!said_something);
    }

    /// The shape of hyper-util's `ConnectError`: a word of its own, with the
    /// operating system's sentence as its cause. That struct is sealed, so the
    /// classifier is tested against a stand-in that behaves the same.
    #[derive(Debug)]
    struct ConnectWord {
        msg: &'static str,
        cause: Option<Box<dyn Error + Send + Sync>>,
    }

    impl fmt::Display for ConnectWord {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.msg)
        }
    }

    impl Error for ConnectWord {
        fn source(&self) -> Option<&(dyn Error + 'static)> {
            self.cause.as_ref().map(|e| &**e as &dyn Error)
        }
    }

    #[test]
    fn a_cause_s_sentence_is_cut_to_one_line() {
        // The deepest cause is the peer's own text, about a host the settings
        // picked: it is neither printed whole nor printed across lines.
        let long = "y".repeat(400);
        let e = ConnectWord {
            msg: "tcp connect error",
            cause: Some(Box::new(std::io::Error::other(format!(
                "{long}\nsecond line"
            )))),
        };
        let (_, why, _) = words_of(&e);
        assert!(why.ends_with('\u{2026}'), "{why}");
        assert!(
            why.chars().count() <= WHY_MAX + 1,
            "{} chars",
            why.chars().count()
        );
        assert!(!why.contains('\n'), "{why}");
        assert!(!why.contains("second line"), "{why}");
        // The cap is on the sentence the operator is given, not only on the
        // words taken from the chain: what `McpError::Failed` carries is this
        // Display. A long cause arrives trimmed, the line stays one line, and
        // a cause that carries its own sentence of the step does not speak for
        // the connector.
        let words = message_boxed(&e, Some("factory.example:443")).to_string();
        // The same trim in the sentence the operator is given: a run of the
        // cause's own characters survives only as far as the cap lets it.
        assert!(
            !words.contains(&"y".repeat(WHY_MAX + 2)),
            "{} bytes",
            words.len()
        );
        assert!(
            words.contains("the connect of factory.example:443 failed"),
            "{words}"
        );
        assert!(!words.contains('\n'), "{words}");
        let mimic = ConnectWord {
            msg: "",
            cause: Some(Box::new(std::io::Error::other(
                format!("{DNS_ERROR}: no answer").repeat(6),
            ))),
        };
        let words = message_boxed(&mimic, Some("factory.example:443")).to_string();
        assert!(words.starts_with("the connect of "), "{words}");
    }

    #[test]
    fn the_host_and_port_are_named_as_the_connector_names_them() {
        let u: Uri = "https://factory.example/mcp".parse().unwrap();
        assert_eq!(host_of(&u), "factory.example");
        assert_eq!(port_of(&u), 443);
        let u: Uri = "http://192.0.2.7/mcp".parse().unwrap();
        assert_eq!(host_of(&u), "192.0.2.7");
        assert_eq!(port_of(&u), 80);
        // A literal IPv6 host keeps no brackets, as hyper-util's
        // `strip_ipv6_brackets` leaves them, and a port is the one it was given.
        let u: Uri = "https://[::1]:8443/mcp".parse().unwrap();
        assert_eq!(host_of(&u), "::1");
        assert_eq!(port_of(&u), 8443);
        let u: Uri = "https://[::1]/mcp".parse().unwrap();
        assert_eq!(host_of(&u), "::1");
        assert_eq!(port_of(&u), 443);
    }

    #[test]
    fn the_two_bounds_stay_apart() {
        // `timed_out` reads half the connect bound as the lookup's allowance,
        // and a whole call that ran out must read as something else entirely.
        assert!(CONNECT_TIMEOUT * 2 < TIMEOUT);
        assert!(CONNECT_TIMEOUT < TIMEOUT / 2);
    }
}
