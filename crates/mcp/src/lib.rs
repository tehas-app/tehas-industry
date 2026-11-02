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

/// The bound on one request, whole answer included.
pub const TIMEOUT: Duration = Duration::from_secs(20);
/// The bound on the name lookup and the TCP connect together, apart from
/// `TIMEOUT`. A name that does not answer and a port that answers nothing
/// fail in this time, not at the end of the whole bound (#166).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The revision the handshake asks for. The server also speaks 2026-07-28,
/// which has no `initialize`; this client starts with one.
pub const PROTOCOL: &str = "2025-11-25";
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
        let mut http = HttpConnector::new();
        // A second, inner bound on the TCP connect alone. The connector
        // divides it over the addresses of one host, so a name with four
        // addresses gets 1.25 s apiece where `Bounded` below gives the whole
        // of `CONNECT_TIMEOUT` to the lookup and the connect together. The
        // outer bound is the one that always fires: the connector's own timer
        // does not fire for a peer that takes the connection and answers
        // nothing.
        http.set_connect_timeout(Some(CONNECT_TIMEOUT));
        // The request is small and the answer follows it, so waiting for the
        // answer before the bytes are sent costs a round trip on every call.
        http.set_nodelay(true);
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_or_http()
            .enable_http1()
            .wrap_connector(http);
        Ok(Client {
            http: HttpClient::builder(TokioExecutor::new()).build(Bounded {
                inner: https,
                connect: CONNECT_TIMEOUT,
            }),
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
/// covers both steps together. On nessie an AAAA lookup hung for the whole
/// of `TIMEOUT` and came back as a generic client error (#166); now the
/// error names the host:port and says which step ran out.
#[derive(Clone)]
struct Bounded {
    inner: HttpsConnector<HttpConnector>,
    connect: Duration,
}

impl tower_service::Service<Uri> for Bounded {
    // The error is a box of `ConnectFailed`, whose words name the step and
    // the host:port, because the client's own connect error says only
    // "client error (Connect)".
    type Response = MaybeHttpsStream<TokioIo<TcpStream>>;
    type Error = Box<dyn Error + Send + Sync>;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        let began = Instant::now();
        self.inner
            .poll_ready(cx)
            .map_err(|e| message_boxed(&*e, "", began.elapsed()))
    }

    fn call(&mut self, dst: Uri) -> Self::Future {
        let mut inner = self.inner.clone();
        let connect = self.connect;
        // What the connection is for, as the error names it.
        // As the connector does: the brackets of a literal IPv6 host are part
        // of the URL, not of the name an error gives.
        let host = dst
            .host()
            .unwrap_or("")
            .strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .unwrap_or(dst.host().unwrap_or(""))
            .to_owned();
        let port = dst.port_u16().unwrap_or(match dst.scheme_str() {
            Some("https") => 443,
            _ => 80,
        });
        let host_port = format!("{host}:{port}");
        Box::pin(async move {
            let began = Instant::now();
            // One bound over the connector's whole answer, which is the name
            // lookup and the TCP connect together: `HttpConnector` gives no
            // word between the two, so a step that never answered is told
            // from the time the connector had been at work.
            match tokio::time::timeout(connect, inner.call(dst)).await {
                // The connector answered by itself, so its words say what
                // happened: "Connection refused" for a port that is closed,
                // "dns error" for a name that did not come back.
                Ok(Ok(stream)) => Ok(stream),
                Ok(Err(e)) => Err(message_boxed(&*e, &host_port, began.elapsed())),
                // Past the bound with the connector still at work. It gave no
                // words of its own, so the time alone says which step: a name
                // that has not come back inside half the bound is the lookup,
                // and anything past that is the connect that answered nothing.
                Err(_) => Err(Box::<dyn Error + Send + Sync>::from(ConnectFailed::of(
                    if began.elapsed() < connect / 2 {
                        "the name lookup"
                    } else {
                        "the connect"
                    },
                    &host_port,
                    &format!("no answer in {} seconds", connect.as_secs()),
                ))),
            }
        })
    }
}

/// The connection that was not made, with the step and the host:port it was
/// for. A refused port reads as a refused connect, not as a client that gave
/// up on the whole call. It is the error of `Bounded`, which is not a name
/// the caller of `Client` needs: what reaches them is its words, inside
/// [`McpError::Failed`].
struct ConnectFailed {
    step: &'static str,
    host_port: String,
    why: String,
}

impl ConnectFailed {
    fn of(step: &'static str, host_port: &str, why: &str) -> Self {
        ConnectFailed {
            step,
            host_port: host_port.to_owned(),
            why: why.to_owned(),
        }
    }
}

impl fmt::Display for ConnectFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host_port.is_empty() {
            write!(f, "{} failed: {}", self.step, self.why)
        } else {
            write!(
                f,
                "{} of {} failed: {}",
                self.step, self.host_port, self.why
            )
        }
    }
}

impl fmt::Debug for ConnectFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Error for ConnectFailed {}

/// The furthest cause of an error, which is the one that says what happened:
/// a hyper connect error says "tcp connect error" alone and keeps the
/// refused connection underneath it.
fn message_of(e: &(dyn Error + 'static)) -> String {
    let mut deepest = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        deepest = c.to_string();
        cause = c.source();
    }
    deepest
}

/// Which step of a connection an error of the connector is about.
///
/// The connector of `HttpConnector` names its own step: `"dns error"` is a
/// lookup that did not answer and `"tcp connect error"` is a connect, each
/// keeping the operating system's words as the cause underneath. Neither
/// sentence says "name lookup", so the step is read from the connector's own
/// word first, from the cause's `"lookup address information"` for a
/// connector that gives none, and only then from the time: a lookup that
/// answers at all answers well inside half the bound, so a step still at work
/// past half of it is the connect that answered nothing.
fn step_of(top: &str, why: &str, spent: Duration) -> &'static str {
    if top == "dns error"
        || why.contains("lookup address information")
        || (silent(why) && spent < CONNECT_TIMEOUT / 2)
    {
        "the name lookup"
    } else {
        "the connect"
    }
}

/// The words of a step that gave no answer at all: the operating system's
/// own sentence for a connect whose peer takes the connection and replies to
/// nothing, or a lookup whose server never answers.
fn silent(why: &str) -> bool {
    why.contains("timed out") || why.contains("deadline has elapsed")
}

/// The words of an error from a connector, which may be a box of a box.
fn message_boxed(
    e: &(dyn Error + 'static),
    host_port: &str,
    spent: Duration,
) -> Box<dyn Error + Send + Sync> {
    // The words of the furthest cause, which is what a closed port says
    // plainly: a connector's own sentence names only the step.
    let why = message_of(e);
    let step = step_of(&e.to_string(), &why, spent);
    Box::<dyn Error + Send + Sync>::from(ConnectFailed::of(step, host_port, &why))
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
    // put the step and the host:port into its words.
    match e.source() {
        Some(cause) => message_of(cause),
        None => e.to_string(),
    }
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

/// The text items of a tool result, joined.
fn text_of(result: &Value) -> Option<String> {
    let parts: Vec<&str> = result["content"]
        .as_array()?
        .iter()
        .filter_map(|c| c["text"].as_str())
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}
