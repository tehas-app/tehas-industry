//! A fake tehas MCP server on 127.0.0.1: the handshake, `tools/list` and
//! `tools/call`, answering what the test gives it. It runs on a thread of
//! its own, so a test of the command can use it as well as an async test.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode, header};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};

pub const KEY: &str = "k";

/// One made-up log, masked, and what two real servers, a tehas 2.2.1 and a
/// 2.3.0-alpha.2, answered to reads of it with `factory_log`: `{log, reads:
/// [{factory, args, answer or refused}]}`.
pub const RECORDED_LOG: &str = include_str!("../fixtures/factory-log.json");

/// What the fake answers.
#[derive(Clone, Default)]
pub struct Script {
    /// Tool name to its structured content.
    pub tools: HashMap<String, Value>,
    /// A tool's answer for one value of its `before` argument, as a factory
    /// that pages answers: the tool's name and the cursor, `None` for a call
    /// without one. A call with no page of its own gets the tool's answer in
    /// `tools`.
    pub pages: HashMap<(String, Option<String>), Value>,
    /// The text of the tool error for a call that has an argument: the tool's
    /// name and the argument's.
    pub refuses: HashMap<(String, String), String>,
    /// The code and the message of the JSON-RPC error for a call of a tool.
    pub errors: HashMap<String, (i64, String)>,
    /// Tools `tools/list` names but `tools/call` does not know.
    pub listed_only: Vec<String>,
    /// Answer every request with this status and an empty body.
    pub status: Option<u16>,
    /// The session id the handshake gives.
    pub session: Option<String>,
    /// Answer as an event stream instead of JSON.
    pub sse: bool,
    /// Say that `tools/list` has another page.
    pub next_cursor: Option<String>,
    /// Wait this long before answering, as a factory under load does. A
    /// request the fake has taken but not answered yet is visible in
    /// `seen`, which is how a test tells a slow answer from a connection
    /// that was never made.
    pub delay: Option<Duration>,
    /// What `GET /health` answers, with no key asked: the HTTP status and
    /// the page. None answers 404, as a host without the docs server.
    pub health: Option<(u16, Value)>,
}

impl Script {
    pub fn tool(mut self, name: &str, content: Value) -> Script {
        self.tools.insert(name.to_owned(), content);
        self
    }

    /// What `name` answers a call whose `before` is `before`.
    pub fn page(mut self, name: &str, before: Option<&str>, content: Value) -> Script {
        self.pages
            .insert((name.to_owned(), before.map(str::to_owned)), content);
        self
    }
}

/// One request the fake saw.
#[derive(Clone, Debug)]
pub struct Seen {
    pub headers: HashMap<String, String>,
    pub body: Value,
}

pub struct Fake {
    pub url: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
    script: Arc<Mutex<Script>>,
    /// Dropped with the fake, which ends its thread and closes its sockets.
    _stop: tokio::sync::oneshot::Sender<()>,
}

impl Fake {
    /// Answer from now on with `script`, as a factory does after an upgrade
    /// or a restart.
    pub fn set(&self, script: Script) {
        *self.script.lock().unwrap() = script;
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    pub fn methods(&self) -> Vec<String> {
        self.seen()
            .iter()
            .map(|s| s.body["method"].as_str().unwrap_or("").to_owned())
            .collect()
    }
}

pub fn start(script: Script) -> Fake {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    let script = Arc::new(Mutex::new(script));
    let shared = script.clone();
    let (stop, mut stopped) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            loop {
                let stream = tokio::select! {
                    got = listener.accept() => got.unwrap().0,
                    _ = &mut stopped => return,
                };
                let script = shared.clone();
                let record = record.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |req: Request<Incoming>| {
                        let script = script.lock().unwrap().clone();
                        let record = record.clone();
                        async move { Ok::<_, Infallible>(answer(&script, &record, req).await) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
    });
    Fake {
        url: format!("http://127.0.0.1:{port}/mcp"),
        seen,
        script,
        _stop: stop,
    }
}

async fn answer(
    script: &Script,
    record: &Mutex<Vec<Seen>>,
    req: Request<Incoming>,
) -> Response<Full<Bytes>> {
    let headers = req
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_owned(), v.to_str().unwrap_or("").to_owned()))
        .collect::<HashMap<_, _>>();
    // The request is taken whole before it is answered: the client may be
    // waiting for its bytes to be read, so a delay before the body is read
    // would hold up the request itself rather than the answer.
    let get = req.method() == hyper::Method::GET;
    let path = req.uri().path().to_owned();
    let bytes = req.into_body().collect().await.unwrap().to_bytes();
    if get && path == "/health" {
        record.lock().unwrap().push(Seen {
            headers,
            body: json!({"get": path}),
        });
        return match &script.health {
            Some((status, page)) => json_reply(*status, page.clone()),
            None => empty(404),
        };
    }
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    record.lock().unwrap().push(Seen {
        headers: headers.clone(),
        body: body.clone(),
    });
    if let Some(how_long) = script.delay {
        // The thread that serves the fake has a tokio runtime, so the sleep
        // gives the executor the time it needs.
        tokio::time::sleep(how_long).await;
    }
    if let Some(status) = script.status {
        return empty(status);
    }
    if headers.get("authorization").map(String::as_str) != Some(&format!("Bearer {KEY}")) {
        return empty(401);
    }
    if headers.contains_key("origin") {
        return empty(403);
    }
    let id = body["id"].clone();
    let method = body["method"].as_str().unwrap_or("");
    // As tehas does: after initialize, a request without the version header
    // is 2025-03-26 by the transport's rule, and tehas does not speak it.
    let version = headers.get("mcp-protocol-version").map(String::as_str);
    if method != "initialize" && version != Some("2025-11-25") {
        let requested = version.unwrap_or("2025-03-26");
        return json_reply(
            400,
            json!({"jsonrpc": "2.0", "id": id, "error": {
                "code": -32022, "message": "Unsupported protocol version",
                "data": {"supported": ["2025-11-25"], "requested": requested},
            }}),
        );
    }
    let message = match method {
        "initialize" => json!({"jsonrpc": "2.0", "id": id, "result": {
            "protocolVersion": "2025-11-25",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "tehas-mcp", "version": "1"},
        }}),
        "notifications/initialized" => return empty(202),
        "tools/list" => {
            let mut names: Vec<&String> = script
                .tools
                .keys()
                .chain(script.pages.keys().map(|(name, _)| name))
                .chain(script.listed_only.iter())
                .collect();
            names.sort();
            names.dedup();
            let tools: Vec<Value> = names
                .iter()
                .map(|n| json!({"name": n, "inputSchema": {"type": "object"}}))
                .collect();
            let mut result = json!({"tools": tools});
            if let Some(cursor) = &script.next_cursor {
                result["nextCursor"] = json!(cursor);
            }
            json!({"jsonrpc": "2.0", "id": id, "result": result})
        }
        "tools/call" => {
            let name = body["params"]["name"].as_str().unwrap_or("");
            let before = body["params"]["arguments"]["before"]
                .as_str()
                .map(str::to_owned);
            let paged = script.pages.get(&(name.to_owned(), before));
            let given =
                |of: &str, arg: &str| of == name && !body["params"]["arguments"][arg].is_null();
            let refused = script.refuses.iter().find(|((of, arg), _)| given(of, arg));
            if let Some((_, why)) = refused {
                let result = json!({"content": [{"type": "text", "text": why}], "isError": true});
                return json_reply(200, json!({"jsonrpc": "2.0", "id": id, "result": result}));
            }
            if let Some((code, message)) = script.errors.get(name) {
                let error = json!({"code": code, "message": message});
                return json_reply(200, json!({"jsonrpc": "2.0", "id": id, "error": error}));
            }
            match paged.or_else(|| script.tools.get(name)) {
                Some(content) => json!({"jsonrpc": "2.0", "id": id, "result": {
                    "content": [{"type": "text", "text": content.to_string()}],
                    "structuredContent": content,
                }}),
                None => json!({"jsonrpc": "2.0", "id": id, "error": {
                    "code": -32602, "message": format!("Unknown tool: {name}"),
                }}),
            }
        }
        _ => json!({"jsonrpc": "2.0", "id": id, "error": {
            "code": -32601, "message": "Method not found",
        }}),
    };
    let mut res = Response::builder().status(200);
    if method == "initialize"
        && let Some(s) = &script.session
    {
        res = res.header("mcp-session-id", s);
    }
    if script.sse {
        res.header(header::CONTENT_TYPE, "text/event-stream")
            .body(Full::new(Bytes::from(format!(
                "event: message\ndata: {message}\n\n"
            ))))
            .unwrap()
    } else {
        res.header(header::CONTENT_TYPE, "application/json")
            .body(Full::new(Bytes::from(message.to_string())))
            .unwrap()
    }
}

fn json_reply(status: u16, message: Value) -> Response<Full<Bytes>> {
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap())
        .header(header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(message.to_string())))
        .unwrap()
}

fn empty(status: u16) -> Response<Full<Bytes>> {
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap())
        .body(Full::new(Bytes::new()))
        .unwrap()
}
