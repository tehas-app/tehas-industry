//! The industry MCP server: one read-only endpoint that answers for several
//! factories at once (docs/mcp.md).
//!
//! A caller presents one bearer key of its own. Its own key never goes on to a
//! factory: for a factory the caller may read, the request carries that
//! factory's key from industry's secrets, the way the gateway swaps a caller's
//! key for a model server's token. `industry_status` is industry's own answer
//! and asks no factory.
//!
//! Transport follows what tehas's own server enforces and what the client of
//! this crate already sends: POST only, a bearer required, no `Origin` (tehas
//! answers one with 403), and `mcp-protocol-version` on every request after
//! `initialize`.
//!
//! The tool list is the server's own, in [`TOOLS`] below. Nothing in the
//! workspace is consulted for tool names.

use std::convert::Infallible;
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::header::{self, HeaderMap};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;

use crate::{Client, PROTOCOL};

/// The tools this server answers, and all it answers. A call naming anything
/// else is refused, and `tools/list` names no more than these.
pub const TOOLS: [&str; 4] = [
    "factory_status",
    "factory_issues",
    "factory_sessions",
    "industry_status",
];
/// The largest answer the server reads from a factory, copied from the client
/// of this crate. The bound that does the work is `ANSWER_MAX` in `lib.rs`,
/// inside `Client` — the request goes through it, and the `const` assert below
/// binds this name to that value so the two cannot drift. A server that
/// answers wide is refused at the same size at both ends.
pub const ANSWER_MAX: usize = 32 << 20;
/// A compile-time link to the bound that does the work: the client's own. If
/// the two ever differ, this fails to build rather than leaving `ANSWER_MAX`
/// naming a size nothing enforces.
const _: () = assert!(ANSWER_MAX == crate::ANSWER_MAX);
/// The largest request body the server takes, the gateway's bound on a body
/// it forwards.
pub const BODY_MAX: usize = 64 << 20;
/// A caller's key is at least this long, so it cannot be guessed.
pub const KEY_MIN: usize = settings::MCP_KEY_MIN;
/// The same for the bound on the caller's key: it is `settings`' bound on what
/// tehas takes in `TEHAS_MCP_KEYS`, not a number of this file's own.
const _: () = assert!(KEY_MIN == settings::MCP_KEY_MIN);
/// What the factory's answer belongs to, added to every forwarded answer.
const FACTORY: &str = "factory";
/// What `industry_status` says its answer belongs to.
const INDUSTRY: &str = "industry";
/// The answer's `serverInfo.name`.
const NAME: &str = "industry-mcp";
/// The version of this server as the handshake names it.
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Every refusal of a factory says this, and nothing else, so an answer that
/// differs is evidence of a factory that exists (spec AC2).
const NO_FACTORY: &str = "no such factory for this key";
/// A tool outside [`TOOLS`], said the same way whatever was asked for.
const NO_TOOL: &str = "there is no such tool";
/// The request is well formed JSON-RPC but not a method this server knows.
const NO_METHOD: &str = "Method not found";
/// A body that is not JSON-RPC at all.
const NOT_JSONRPC: &str = "the request is not JSON-RPC";
/// A factory whose own key is missing or malformed in industry's secrets. The
/// caller is told the factory was not read, never which variable was wanted.
const NO_KEY: &str = "the factory could not be read";
/// A JSON-RPC error whose meaning is "method not found".
const METHOD_NOT_FOUND: i64 = -32601;

/// A value that never prints. A key of industry's or a caller's is never
/// shown, logged or put on a command line (AGENTS.md rule 5).
pub struct Secret(String);

impl Secret {
    /// The value itself, for the one place that puts it in a header.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// A factory the caller may read: its name, the URL of its MCP server, and
/// industry's key for it.
pub struct Factory {
    pub name: String,
    url: String,
    key: Secret,
}

impl Factory {
    pub fn new(name: &str, url: &str, key: String) -> Result<Factory, String> {
        if !settings::is_name(name) {
            return Err(format!("factory {name:?}: not a name"));
        }
        if !settings::is_server_url(url) {
            return Err(format!("factory {name}: {url:?} is not an http(s) URL"));
        }
        if key.is_empty() {
            return Err(format!(
                "factory {name}: {} is empty",
                settings::mcp_key_env(name)
            ));
        }
        Ok(Factory {
            name: name.to_owned(),
            url: url.to_owned(),
            key: Secret(key),
        })
    }

    /// The URL of the factory's own MCP server. It is not printed by
    /// `Debug`: an operator's log line names factories, and a host that only
    /// answers on the management network is not for it.
    pub fn url(&self) -> &str {
        &self.url
    }

    fn client(&self) -> Result<Client, String> {
        Client::new(self.url(), self.key.expose().to_owned())
    }
}

/// The server's settings: the one caller key that gets in, the factories that
/// key may read, and what `industry_status` answers with.
///
/// The caller's key is held as its SHA-256 digest, the way
/// `gateway::config::Config::caller` looks a key up: the cost of a wrong key
/// does not depend on which part of it matched. One key is all this server
/// takes, which is why `[mcp]` holds one `key_env` and not a list of callers.
pub struct Config {
    listen: String,
    caller: [u8; 32],
    factories: Vec<Factory>,
    industry: Value,
}

impl std::fmt::Debug for Config {
    /// Neither key shows: a log line of a server's settings is not where a
    /// secret belongs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("listen", &self.listen)
            .field(
                "factories",
                &self.factories.iter().map(|x| &x.name).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

/// The SHA-256 of a key, which is how a presented bearer is looked up: the
/// cost of a wrong key does not depend on which part of it matched.
fn digest(key: &str) -> [u8; 32] {
    Sha256::digest(key.as_bytes()).into()
}

/// The bound on the caller's key, which is a secret of industry's own: at
/// least [`KEY_MIN`] characters of `A-Za-z0-9_-`, which is what tehas takes in
/// `TEHAS_MCP_KEYS`. `at` names whose key it is in the problem, and the value
/// is never in it (rule 5).
///
/// Only a caller's key is held to it. A factory's key is read from industry's
/// secrets and given to the client as it is, because tehas, not industry,
/// decides what its server takes: a bound here could shut a factory out of
/// its own server over a key industry did not choose.
fn key_of(key: &str, at: &str) -> Result<String, String> {
    if !settings::is_mcp_key(key) {
        return Err(format!(
            "{at}: a key is at least {KEY_MIN} characters of A-Za-z0-9_-"
        ));
    }
    Ok(key.to_owned())
}

impl Config {
    /// The server's settings, from the `[mcp]` section and the secrets it
    /// names: `key` gives the value of the section's `key_env` and
    /// `factory_keys` each factory's MCP URL and the value of
    /// `settings::mcp_key_env(name)`; `industry` is what `industry_status`
    /// answers with.
    ///
    /// Every key is checked here, so a server that starts can answer: a
    /// factory whose key is missing or malformed is refused before the
    /// listen, and its variable is named without its value (rule 5).
    pub fn from_options(
        options: &settings::McpOptions,
        key: impl Fn(&str) -> Option<String>,
        factory_keys: impl Fn(&str) -> Option<(String, String)>,
        industry: Value,
    ) -> Result<Config, String> {
        let listen = options.listen.to_string();
        let value = key(&options.key_env)
            .ok_or_else(|| format!("mcp key_env: {} is not set", options.key_env))?;
        let caller = Secret(key_of(&value, &format!("mcp key_env {}", options.key_env))?);
        // Only the digest is kept, so a `Config` cannot print or hand on the
        // key it was given.
        let caller = digest(caller.expose());
        let mut out = Vec::new();
        for name in &options.factories {
            let (url, factory_key) = factory_keys(name).ok_or_else(|| {
                format!("factory {name}: {} is not set", settings::mcp_key_env(name))
            })?;
            out.push(Factory::new(name, &url, factory_key)?);
        }
        if out.is_empty() {
            return Err("mcp factories names no factory".to_owned());
        }
        Ok(Config {
            listen,
            caller,
            factories: out,
            industry,
        })
    }

    /// The address and port to bind, as `[mcp] listen` gives it.
    pub fn listen(&self) -> &str {
        &self.listen
    }

    /// The factories the caller key may read.
    pub fn factories(&self) -> &[Factory] {
        &self.factories
    }

    /// Whether `key` is the caller's: the digests are compared, never the key.
    fn is_caller(&self, key: &str) -> bool {
        self.caller == digest(key)
    }

    fn factory(&self, name: &str) -> Option<&Factory> {
        self.factories.iter().find(|f| f.name == name)
    }
}

/// The server. One [`Config`] may serve many connections.
pub struct Server {
    config: Config,
}

impl Server {
    pub fn new(config: Config) -> Server {
        Server { config }
    }

    /// Answers connections on `listener` for ever.
    pub async fn serve(self: Arc<Self>, listener: TcpListener) {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let server = Arc::clone(&self);
                    tokio::spawn(async move {
                        let service = hyper::service::service_fn(move |req| {
                            let server = Arc::clone(&server);
                            async move { Ok::<_, Infallible>(server.handle(req).await) }
                        });
                        // A caller that hangs up is not the server's error.
                        let _ = hyper::server::conn::http1::Builder::new()
                            .serve_connection(TokioIo::new(stream), service)
                            .await;
                    });
                }
                Err(e) => eprintln!("industry-mcp: accept: {e}"),
            }
        }
    }

    async fn handle(self: Arc<Self>, req: Request<Incoming>) -> Response<Body> {
        if req.method() != Method::POST {
            return empty(StatusCode::METHOD_NOT_ALLOWED);
        }
        let Some(key) = bearer(req.headers()) else {
            return empty(StatusCode::UNAUTHORIZED);
        };
        if !self.config.is_caller(key) {
            return empty(StatusCode::UNAUTHORIZED);
        }
        if req.headers().contains_key(header::ORIGIN) {
            return empty(StatusCode::FORBIDDEN);
        }
        // Read before the body is taken: the version header says whether the
        // request may be answered at all, and reading the body moves the
        // request itself.
        let version = header_value(req.headers(), VERSION_NAME).map(str::to_owned);
        let body = req.into_body();
        let bytes = match Limited::new(body, BODY_MAX).collect().await {
            Ok(b) => b.to_bytes(),
            Err(_) => return text(StatusCode::PAYLOAD_TOO_LARGE, "request too large"),
        };
        let Ok(message) = serde_json::from_slice::<Value>(&bytes) else {
            return rpc_error(Value::Null, PARSE_ERROR, NOT_JSONRPC);
        };
        let id = message["id"].clone();
        match message["method"].as_str().unwrap_or("") {
            // The handshake is what says the caller speaks this revision, so
            // it is the one request that may come without the version header.
            "initialize" => rpc_result(
                id,
                json!({
                    "protocolVersion": PROTOCOL,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": NAME, "version": VERSION},
                }),
            ),
            "notifications/initialized" => empty(StatusCode::ACCEPTED),
            _ if version.as_deref() != Some(PROTOCOL) => {
                rpc_error(id, VERSION_MISSING, "Unsupported protocol version")
            }
            "tools/list" => rpc_result(id, json!({"tools": tools()})),
            "tools/call" => self.call(&message, &id).await,
            _ => rpc_error(id, METHOD_NOT_FOUND, NO_METHOD),
        }
    }

    /// One `tools/call`. Everything that is refused is refused here, before a
    /// request leaves.
    async fn call(self: &Arc<Self>, message: &Value, id: &Value) -> Response<Body> {
        let name = message["params"]["name"].as_str().unwrap_or("");
        if !TOOLS.contains(&name) {
            return tool_error(id, NO_TOOL);
        }
        let args = message["params"]["arguments"].clone();
        // `industry_status` is industry's own answer, so it asks no factory
        // and its `factory` is the one word the server fills in.
        if name == INDUSTRY_STATUS {
            return rpc_result(
                id.clone(),
                json!({"structuredContent": industry_status(&self.config.industry)}),
            );
        }
        // The one argument the caller may give is read as a string, so
        // `{"factory": 12}` is refused as the name that is not a name rather
        // than forwarded. Only a name is read from the caller, and only to
        // check it: the factory and its key come from the settings whatever it
        // says.
        let wanted = args.get(FACTORY).and_then(Value::as_str);
        match wanted.filter(|w| settings::is_name(w)) {
            Some(wanted) => match self.config.factory(wanted) {
                Some(f) => self.forward(f, name, &args, id).await,
                None => tool_error(id, NO_FACTORY),
            },
            None => tool_error(id, NO_FACTORY),
        }
    }

    /// A read-only tool of one factory, forwarded as it came, with
    /// `factory` added.
    async fn forward(
        &self,
        factory: &Factory,
        tool: &str,
        args: &Value,
        id: &Value,
    ) -> Response<Body> {
        let client = match factory.client() {
            Ok(c) => c,
            // The factory is named in the settings and has no usable key:
            // industry's fault, told as one factory that was not read.
            Err(_) => return tool_error(id, NO_KEY),
        };
        // Only the arguments the tool declares go on, not the object the
        // caller sent. A value the caller puts anywhere else in its own
        // `arguments` would otherwise be written into a third party's request
        // body, and stay in its access log: what the caller holds on to is
        // never industry's to forward (rule 5). The declared names are exactly
        // those of `tools()`; `factory` itself is dropped here and the
        // settings' own name is the one that was looked up.
        match client.call(tool, declared(tool, args)).await {
            Ok(content) => {
                let mut answer = json!({});
                match content {
                    Value::Object(map) => answer = Value::Object(map),
                    other => answer[VALUE] = other,
                }
                answer[FACTORY] = json!(factory.name);
                rpc_result(id.clone(), json!({"structuredContent": answer}))
            }
            // A factory's own words go only to a caller that may read it.
            Err(e) => tool_error(id, &e.to_string()),
        }
    }
}

/// The `arguments` a factory is given: the declared keys of `tool`, and only
/// those, from what the caller sent. Anything the caller added is left behind
/// (rule 5), and so is `factory`, which the settings answer rather than the
/// caller.
fn declared(tool: &str, args: &Value) -> Value {
    Value::Object(
        args.as_object()
            .into_iter()
            .flatten()
            .filter(|(key, _)| tool_keys(tool).iter().any(|k| k == *key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    )
}

/// The keys of `arguments` [`declared`] lets through for `tool`: exactly the
/// keys of its schema. The three that reach a factory each take a cursor or a
/// stage besides the factory's name; `industry_status` reaches nothing.
fn tool_keys(tool: &str) -> Vec<String> {
    properties(tool)
        .as_object()
        .expect("a map")
        .keys()
        .cloned()
        .collect()
}

/// The header the revision comes in.
const VERSION_NAME: header::HeaderName = header::HeaderName::from_static("mcp-protocol-version");
/// The JSON-RPC error for a body that is not a message at all.
const PARSE_ERROR: i64 = -32700;
/// The JSON-RPC error tehas answers a request of another revision with.
const VERSION_MISSING: i64 = -32022;
/// The key an answer that is not an object is put under, so a factory that
/// answers with a list or a word still reaches the caller whole.
const VALUE: &str = "value";

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

fn header_value(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// The four tools, in the shape the client of this crate reads.
///
/// The one tool that answers for industry and takes no `factory` is named by
/// [`INDUSTRY_STATUS`]; the other three reach a factory, and the arguments they
/// take are what [`properties`] says of them.
const INDUSTRY_STATUS: &str = "industry_status";

/// The arguments a tool takes, as one map shared by what `tools/list` shows
/// and what [`declared`] forwards. One list for both, so a schema that grows
/// a key cannot let a value through that it never declared.
fn properties(tool: &str) -> Value {
    let mut map = serde_json::Map::new();
    if tool != INDUSTRY_STATUS {
        map.insert(
            FACTORY.to_owned(),
            json!({"type": "string", "description": "the factory to read"}),
        );
    }
    if tool == "factory_issues" {
        map.insert(
            "stage".to_owned(),
            json!({"type": "string", "description": "the stage to list"}),
        );
    }
    if tool == "factory_sessions" {
        map.insert(
            "cursor".to_owned(),
            json!({"type": "string", "description": "the next page"}),
        );
    }
    Value::Object(map)
}

fn tools() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|name| {
            let properties = properties(name);
            let needed = *name != INDUSTRY_STATUS;
            let required: &[&str] = if needed { &[FACTORY] } else { &[] };
            json!({
                "name": name,
                "description": if *name == INDUSTRY_STATUS {
                    "industry's own state"
                } else {
                    "one factory's read-only state"
                },
                "inputSchema": {
                    "type": "object",
                    "properties": properties,
                    "required": required,
                },
            })
        })
        .collect()
}

type Body = BoxBody<Bytes, hyper::Error>;

fn json_body(value: Value) -> Body {
    Full::new(Bytes::from(value.to_string()))
        .map_err(|never| match never {})
        .boxed()
}

fn response(status: StatusCode, value: Value) -> Response<Body> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(json_body(value))
        .expect("a valid response")
}

fn rpc_result(id: Value, result: Value) -> Response<Body> {
    response(
        StatusCode::OK,
        json!({"jsonrpc": "2.0", "id": id, "result": result}),
    )
}

fn rpc_error(id: Value, code: i64, message: &str) -> Response<Body> {
    response(
        StatusCode::OK,
        json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
    )
}

/// A tool's own failure: a JSON-RPC result that says it is one.
fn tool_error(id: &Value, message: &str) -> Response<Body> {
    rpc_result(
        id.clone(),
        json!({"isError": true, "content": [{"type": "text", "text": message}]}),
    )
}

fn empty(status: StatusCode) -> Response<Body> {
    Response::builder()
        .status(status)
        .body(
            Full::new(Bytes::new())
                .map_err(|never| match never {})
                .boxed(),
        )
        .expect("a valid response")
}

fn text(status: StatusCode, message: &str) -> Response<Body> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain")
        .body(
            Full::new(Bytes::from(message.to_owned()))
                .map_err(|never| match never {})
                .boxed(),
        )
        .expect("a valid response")
}

/// A caller's answer for `industry_status`: what industry itself says, with
/// `factory` set to `industry`. The fan-out across factories is a later part.
pub fn industry_status(settings: &Value) -> Value {
    let mut answer = match settings.clone() {
        Value::Object(map) => Value::Object(map),
        other => json!({ VALUE: other }),
    };
    answer[FACTORY] = json!(INDUSTRY);
    answer
}
