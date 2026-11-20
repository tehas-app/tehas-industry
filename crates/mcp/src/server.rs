//! The industry MCP server: one read-only endpoint that answers for several
//! factories at once (docs/mcp.md).
//!
//! A caller presents one bearer key of its own. Its own key never goes on to a
//! factory: for a factory the caller may read, the request carries that
//! factory's key from industry's secrets, the way the gateway swaps a caller's
//! key for a model server's token. `industry_status`, `industry_schedule` and
//! `industry_spend` are industry's own answers and ask no factory.
//!
//! Transport follows what tehas's own server enforces and what the client of
//! this crate already sends: POST only, a bearer required, no `Origin` (tehas
//! answers one with 403), and `mcp-protocol-version` on every request after
//! `initialize`.
//!
//! The tool list is the server's own, in [`Tool`] below. Nothing in the
//! workspace is consulted for tool names.
//!
//! Neither key is ever printed, logged or put on a command line (AGENTS.md
//! rule 5), and no problem names a value. That policy is stated once, here;
//! the comments on [`Secret`], [`Factory::url`] and [`Config`]'s `Debug` each
//! say which half of it the code there enforces.
//!
//! The accept loop here is the fourth copy of it in the workspace, after
//! `gateway::proxy`, `workshop::relay` and `workshop::web`. It is
//! named so on purpose: the place a bearer is checked is the place a
//! reviewer should not have to read four times, and lifting it is a step for
//! whoever touches two of them together.

use std::convert::Infallible;
use std::net::SocketAddr;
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
use std::sync::OnceLock;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

use crate::{Client, PROTOCOL};

/// The tools this server answers, and all it answers. A call naming anything
/// else is refused, and `tools/list` names no more than these. Each name is
/// written once, as a row of [`Tool`], and derived here so the two cannot
/// drift.
pub const TOOLS: [&str; 5] = [
    Tool::FactoryStatus.name(),
    Tool::FactorySessions.name(),
    Tool::IndustryStatus.name(),
    Tool::IndustrySchedule.name(),
    Tool::IndustrySpend.name(),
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
/// it forwards. These requests are small JSON-RPC messages; the bound is
/// industry's, not a size this traffic needs.
pub const BODY_MAX: usize = 64 << 20;
/// The connections served at once. Each may hold one request's body, so the
/// bound is what keeps `BODY_MAX` from being multiplied by however many
/// sockets one caller opens; there is no other rate limit until the Caddy
/// route of issue #112 "Later parts" exists.
const CONNECTIONS_MAX: usize = 64;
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
/// The message of the JSON-RPC error for a method this server does not know,
/// and [`METHOD_NOT_FOUND`] its code. The two are one pair, used at the one
/// place that answers such a request.
const NO_METHOD: &str = "Method not found";
/// A body that is not JSON-RPC at all.
const NOT_JSONRPC: &str = "the request is not JSON-RPC";
/// A factory whose own key is missing or malformed in industry's secrets. The
/// caller is told the factory was not read, never which variable was wanted.
const NO_KEY: &str = "the factory could not be read";
/// A record of industry's own that did not read for a factory the caller may
/// read. The reason goes to the operator's log, since it names paths on the
/// host; the caller is told only that there is no answer, never a total of
/// zero in its place.
const NO_RECORDS: &str = "industry's records for the factory could not be read";
/// A JSON-RPC error whose meaning is "method not found".
const METHOD_NOT_FOUND: i64 = -32601;

/// A value that never prints, as the module doc's rule requires. `Config`
/// holds a caller's key only as its digest, so the value that survives in a
/// `Config` is a factory's, in [`Factory::key`].
///
/// `expose` is `pub(crate)` so the value leaves only through
/// [`Factory::client`], and the type is the only thing standing between a key
/// and an `eprintln!`: a struct that holds one and forgets its own `Debug`
/// prints `Secret(..)` rather than the key.
pub struct Secret(String);

impl Secret {
    /// The value itself, for the one place that puts it in a header.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// A factory the caller may read: its name, the URL of its MCP server,
/// industry's key for it, and the one client it is read with.
pub struct Factory {
    pub name: String,
    url: String,
    key: Secret,
    /// One client per factory, held across calls the way `concierge::reach`
    /// holds one `Site` per factory: `Client` keeps its handshake and its
    /// tool list, so a warm call is one round trip and not a fresh TLS
    /// handshake plus four requests. Built at the first call and kept after.
    client: OnceLock<Result<Arc<Client>, String>>,
}

impl Factory {
    pub fn new(name: &str, url: &str, key: String) -> Result<Factory, String> {
        if !settings::is_name(name) {
            return Err(format!("factory {name:?}: not a name"));
        }
        if let Some(p) = settings::safe_hosts::problem(url, settings::safe_hosts::Names::AtConnect)
        {
            return Err(format!("factory {name}: {p}"));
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
            client: OnceLock::new(),
        })
    }

    /// The URL of the factory's own MCP server. Not printed by `Debug`, per
    /// the module's rule: an operator's log line names factories, and a host
    /// that only answers on the management network is not for it.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The client of this factory, made once and kept. A URL or a key that
    /// cannot build one is remembered as the words it failed with, so every
    /// call says the same thing rather than trying the same thing again.
    fn client(&self) -> Result<Arc<Client>, String> {
        self.client
            .get_or_init(|| {
                Client::new(&self.url, self.key.expose().to_owned())
                    .map(Arc::new)
                    .map_err(|e| format!("{}: {e}", settings::mcp_key_env(&self.name)))
            })
            .clone()
    }
}

/// What the secrets reader gives for one factory: the URL of its MCP server
/// and the key industry holds for it. Named fields, because the two are
/// strings and a reader that answered with one where the other belongs must
/// not compile. The key is a [`Secret`], so it has no `Debug` to reach: a
/// `FactorySecrets` cannot print what it carries.
pub struct FactorySecrets {
    pub url: String,
    key: Secret,
}

impl FactorySecrets {
    pub fn new(url: String, key: String) -> FactorySecrets {
        FactorySecrets {
            url,
            key: Secret(key),
        }
    }

    /// The key itself, for the one place that puts it in a header:
    /// [`Factory::client`].
    pub(crate) fn key(&self) -> &str {
        self.key.expose()
    }
}

impl std::fmt::Debug for FactorySecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FactorySecrets")
            .field("url", &self.url)
            .field("key", &self.key)
            .finish()
    }
}

/// How a tool of industry's own reads one factory's records: the answer, or
/// why it could not, which [`Server`] logs and does not hand on. A reader holds
/// its own clock and paths, so the server has neither.
pub type Reader = Arc<dyn Fn(&str) -> Result<Value, String> + Send + Sync>;

/// The readers of industry's own records, one per tool that answers from
/// them. `industry::mcp` holds the two the server is meant to be given: the
/// scheduler's snapshot and the gateway's totals.
pub struct Records {
    /// What `industry_schedule` answers: `industry::mcp::schedule`.
    pub schedule: Reader,
    /// What `industry_spend` answers: `industry::mcp::spend`.
    pub spend: Reader,
}

/// The server's settings: the one caller key that gets in, the factories that
/// key may read, what `industry_status` answers with, and the readers of
/// industry's own records.
///
/// The caller's key is held as its SHA-256 digest, the way
/// `gateway::config::Config::caller` looks a key up: the cost of a wrong key
/// does not depend on which part of it matched. One key is all this server
/// takes, which is why `[mcp]` holds one `key_env` and not a list of callers.
pub struct Config {
    listen: SocketAddr,
    caller: KeyDigest,
    factories: Vec<Factory>,
    industry: Value,
    records: Records,
}

impl std::fmt::Debug for Config {
    /// Names only, per the module's rule: a log line of a server's settings
    /// is not where a secret belongs.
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
/// cost of a wrong key does not depend on which part of it matched. Its field
/// is private and [`KeyDigest::of`] is the only way to make one, so what a
/// `Config` compares a bearer against can only ever be a digest of a key.
#[derive(PartialEq, Eq)]
struct KeyDigest([u8; 32]);

impl KeyDigest {
    fn of(key: &str) -> KeyDigest {
        KeyDigest(Sha256::digest(key.as_bytes()).into())
    }
}

/// The bound on the caller's key, which is a secret of industry's own: at
/// least `settings::MCP_KEY_MIN` characters of `A-Za-z0-9_-`, which is what
/// tehas takes in `TEHAS_MCP_KEYS`. `at` names whose key it is in the problem,
/// and the value is never in it (rule 5).
///
/// Only a caller's key is held to it. A factory's key is read from industry's
/// secrets and given to the client as it is, because tehas, not industry,
/// decides what its server takes: a bound here could shut a factory out of
/// its own server over a key industry did not choose.
fn key_of(key: &str, at: &str) -> Result<String, String> {
    if !settings::is_mcp_key(key) {
        return Err(format!(
            "{at}: a key is at least {} characters of A-Za-z0-9_-",
            settings::MCP_KEY_MIN
        ));
    }
    Ok(key.to_owned())
}

impl Config {
    /// The server's settings, from the `[mcp]` section and the secrets it
    /// names: `key` gives the value of the section's `key_env` and
    /// `factory_secrets` each factory's MCP URL and the value of
    /// `settings::mcp_key_env(name)`; `industry` is what `industry_status`
    /// answers with, and `records` what the scheduler and gateway tools
    /// read.
    ///
    /// Every key is checked here, so a server that starts can answer: a
    /// factory whose key is missing or malformed is refused before the
    /// listen, and its variable is named without its value (rule 5).
    pub fn from_options(
        options: &settings::McpOptions,
        key: impl Fn(&str) -> Option<String>,
        factory_secrets: impl Fn(&str) -> Option<FactorySecrets>,
        industry: Value,
        records: Records,
    ) -> Result<Config, String> {
        let value = key(&options.key_env)
            .ok_or_else(|| format!("mcp key_env: {} is not set", options.key_env))?;
        // Only the digest is kept, so a `Config` cannot print or hand on the
        // key it was given.
        let caller = KeyDigest::of(&key_of(
            &value,
            &format!("mcp key_env {}", options.key_env),
        )?);
        let mut out = Vec::new();
        for name in &options.factories {
            let secrets = factory_secrets(name).ok_or_else(|| {
                format!("factory {name}: {} is not set", settings::mcp_key_env(name))
            })?;
            out.push(Factory::new(name, &secrets.url, secrets.key().to_owned())?);
        }
        // `settings::mcp` refuses an empty list before an `McpOptions` is
        // built, so this is the guard for a caller that assembles the options
        // itself: a server that reads nothing is a mistake, not a server with
        // no factories.
        if out.is_empty() {
            return Err("mcp factories names no factory".to_owned());
        }
        Ok(Config {
            listen: options.listen,
            caller,
            factories: out,
            industry,
            records,
        })
    }

    /// The address and port to bind, as `[mcp] listen` gives it. A server of
    /// the family binds the loopback: the workshop runs its address through
    /// `workshop::config::loopback` at the bind, and whoever wires this one to a
    /// `TcpListener` does the same, or the section refuses what is not
    /// loopback.
    pub fn listen(&self) -> SocketAddr {
        self.listen
    }

    /// The factories the caller key may read.
    pub fn factories(&self) -> &[Factory] {
        &self.factories
    }

    /// Whether `key` is the caller's: the digests are compared, never the key.
    /// The digest is of a key [`key_of`] took, and `handle` holds a bearer to
    /// the same rule before it asks.
    fn is_caller(&self, key: &str) -> bool {
        self.caller == KeyDigest::of(key)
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

    /// Answers connections on `listener` for ever. At most
    /// [`CONNECTIONS_MAX`] are served at once, because each may hold one
    /// request's body and one call to a factory: with no bound here, one
    /// caller decides how many TLS handshakes industry opens to each factory.
    pub async fn serve(self: Arc<Self>, listener: TcpListener) {
        let room = Arc::new(Semaphore::new(CONNECTIONS_MAX));
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let server = Arc::clone(&self);
                    let room = Arc::clone(&room);
                    let listen = self.config.listen();
                    // Waiting for a permit happens on this task, so a caller
                    // that opens more sockets is queued rather than served.
                    tokio::spawn(async move {
                        let Ok(_permit) = room.acquire_owned().await else {
                            return; // the semaphore is never closed
                        };
                        let service = hyper::service::service_fn(move |req| {
                            let server = Arc::clone(&server);
                            async move { Ok::<_, Infallible>(server.handle(req).await) }
                        });
                        let io = hyper::server::conn::http1::Builder::new()
                            .serve_connection(TokioIo::new(stream), service);
                        // A caller that hangs up cleanly is not the server's
                        // error; anything else the transport went wrong on is
                        // worth one line, since this server keeps no usage
                        // record to read instead.
                        if let Err(e) = io.await {
                            eprintln!("industry-mcp: {listen}: connection: {e}");
                        }
                    });
                }
                Err(e) => eprintln!("industry-mcp: {}: accept: {e}", self.config.listen()),
            }
        }
    }

    async fn handle(self: Arc<Self>, req: Request<Incoming>) -> Response<Body> {
        if req.method() != Method::POST {
            return empty(StatusCode::METHOD_NOT_ALLOWED);
        }
        let Some(key) = web_kit::bearer(req.headers()) else {
            return empty(StatusCode::UNAUTHORIZED);
        };
        // The strength rule holds where a key is admitted, not only where
        // the caller's copy is read: a bearer short of it is refused with the
        // answer a wrong key gets, so the refusal tells nothing apart.
        if !settings::is_mcp_key(key) || !self.config.is_caller(key) {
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
            eprintln!("industry-mcp: the request is not JSON-RPC: {NOT_JSONRPC}");
            return rpc_error(Value::Null, PARSE_ERROR, NOT_JSONRPC);
        };
        let id = message["id"].clone();
        let method = message["method"].as_str().unwrap_or("").to_owned();
        match method.as_str() {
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
            _ => {
                // The caller is told the answer, and so is the host: a 200 in
                // the transport log alone says nothing about who asked what.
                // The body is never in the line, only the method it named.
                eprintln!("industry-mcp: {method}: {NO_METHOD}");
                rpc_error(id, METHOD_NOT_FOUND, NO_METHOD)
            }
        }
    }

    /// One `tools/call`. Everything that is refused is refused here, before a
    /// request leaves.
    async fn call(self: &Arc<Self>, message: &Value, id: &Value) -> Response<Body> {
        let asked = message["params"]["name"].as_str().unwrap_or("");
        let Some(tool) = Tool::of(asked) else {
            return tool_error(id, NO_TOOL);
        };
        let args = message["params"]["arguments"].clone();
        // `industry_status` is industry's own answer, so it asks no factory
        // and its `factory` is the one word the server fills in.
        if tool == Tool::IndustryStatus {
            return answered(id, industry_status(&self.config.industry));
        }
        // The one argument the caller may give is read as a string, so
        // `{"factory": 12}` is refused as the name that is not a name rather
        // than forwarded. Only a name is read from the caller, and only to
        // check it: the factory and its key come from the settings whatever it
        // says.
        let wanted = args.get(FACTORY).and_then(Value::as_str);
        match wanted.filter(|w| settings::is_name(w)) {
            Some(wanted) => match self.config.factory(wanted) {
                Some(f) => match tool.reader(&self.config.records) {
                    Some(read) => records(f, tool, read, id).await,
                    None => self.forward(f, tool, &args, id).await,
                },
                None => tool_error(id, NO_FACTORY),
            },
            None => tool_error(id, NO_FACTORY),
        }
    }

    /// A read-only tool of one factory. The whole contract of a forwarded
    /// call, in one place:
    ///
    /// - the `factory` that goes on is the one that was looked up in the
    ///   settings, never the string the caller sent: [`Config::factory`] has
    ///   already matched it, and [`declared`] drops the caller's value;
    /// - only the keys of the tool's own row in [`Tool::keys`] travel, so a
    ///   value the caller put anywhere else in its `arguments` is never
    ///   written into a third party's request body (rule 5);
    /// - the factory's answer goes on whole, with `factory` added, and a
    ///   factory's `isError` comes back through [`Client::call`] as an error
    ///   and reaches the caller as a tool error, with the factory named
    ///   because the caller is authorized for it.
    async fn forward(
        &self,
        factory: &Factory,
        tool: Tool,
        args: &Value,
        id: &Value,
    ) -> Response<Body> {
        let client = match factory.client() {
            Ok(c) => c,
            // The factory is named in the settings and its URL or key cannot
            // make a client: industry's fault, told to the caller as one
            // factory that was not read, and to the operator with the reason,
            // which names the settings' own name and URL and never a key.
            Err(why) => {
                eprintln!("industry-mcp: {}: {NO_KEY}: {why}", factory.name);
                return tool_error(id, NO_KEY);
            }
        };
        // The caller's own `factory` is gone; the settings' name for the
        // factory that was matched is the one that goes on.
        let mut arguments = declared(tool, args);
        arguments[FACTORY] = json!(factory.name);
        match client.call(tool.name(), arguments).await {
            Ok(content) => {
                let mut answer = json!({});
                match content {
                    Value::Object(map) => answer = Value::Object(map),
                    other => answer[VALUE] = other,
                }
                answer[FACTORY] = json!(factory.name);
                answered(id, answer)
            }
            // A factory's own words go only to a caller that may read it, so
            // the factory is named: three of them answering the same words
            // would tell the caller nothing about which one was asked.
            Err(e) => tool_error(id, &format!("{}: {e}", factory.name)),
        }
    }
}

/// A tool of industry's own for one factory the caller may read. The reader
/// is handed the settings' name of the factory, never the caller's string, and
/// runs off the server's threads because it reads files. Its answer goes back
/// whole with `factory` set to that name; its failure is logged with its
/// reason and reaches the caller as [`NO_RECORDS`].
async fn records(factory: &Factory, tool: Tool, read: Reader, id: &Value) -> Response<Body> {
    let name = factory.name.clone();
    let answer = tokio::task::spawn_blocking(move || read(&name))
        .await
        .unwrap_or_else(|e| Err(format!("the reader stopped: {e}")));
    match answer {
        Ok(content) => {
            let mut answer = match content {
                Value::Object(map) => Value::Object(map),
                other => json!({ VALUE: other }),
            };
            answer[API] = json!(OWN_API);
            answer[FACTORY] = json!(factory.name);
            answered(id, answer)
        }
        Err(why) => {
            eprintln!(
                "industry-mcp: {}: {}: {NO_RECORDS}: {why}",
                factory.name,
                tool.name()
            );
            tool_error(id, NO_RECORDS)
        }
    }
}

/// The `arguments` a factory is given: the declared keys of `tool`, and only
/// those, from what the caller sent. Anything the caller added is left behind
/// (rule 5). `factory` is the one key that is declared but not taken from the
/// caller: it is dropped here and [`Server::forward`] writes the settings' own
/// name, which is the one [`Config::factory`] matched.
fn declared(tool: Tool, args: &Value) -> Value {
    let keys = tool.keys();
    Value::Object(
        args.as_object()
            .into_iter()
            .flatten()
            .filter(|(key, _)| *key != FACTORY && keys.iter().any(|k| *k == **key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    )
}

/// The header the revision comes in.
const VERSION_NAME: header::HeaderName = header::HeaderName::from_static("mcp-protocol-version");
/// The JSON-RPC error for a body that is not a message at all.
const PARSE_ERROR: i64 = -32700;
/// The JSON-RPC error tehas answers a request of another revision with.
const VERSION_MISSING: i64 = -32022;
/// The key of the version of an answer. A forwarded answer keeps the one its
/// factory gave, which is tehas's; the three tools of industry's own write
/// [`OWN_API`] there.
const API: &str = "api";
/// The version of the answers of industry's own tools, the `"api": 1` their
/// schemas in `api/mcp/` hold. Within it a field is only added.
pub const OWN_API: u64 = 1;
/// The key an answer that is not an object is put under, so a factory that
/// answers with a list or a word still reaches the caller whole.
const VALUE: &str = "value";

fn header_value(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// The five tools, in the shape the client of this crate reads.
///
/// One tool answers for industry and takes no `factory`; two reach a
/// factory; two answer one factory from industry's own records and reach
/// none. Every name, argument and description of a tool is one row of
/// [`Tool`], so `tools/list` and what [`declared`] forwards come from the same
/// list and a sixth tool that is not described is a compile error here
/// rather than a tool that silently takes only `factory`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    FactoryStatus,
    FactorySessions,
    IndustryStatus,
    IndustrySchedule,
    IndustrySpend,
}

impl Tool {
    /// The five, in the order `tools/list` gives them.
    pub const ALL: [Tool; 5] = [
        Tool::FactoryStatus,
        Tool::FactorySessions,
        Tool::IndustryStatus,
        Tool::IndustrySchedule,
        Tool::IndustrySpend,
    ];

    /// The name the caller and `tools/list` give this tool. `const`, so
    /// [`TOOLS`] is the same list as this one and not a second copy of the
    /// strings.
    pub const fn name(&self) -> &'static str {
        match self {
            Tool::FactoryStatus => "factory_status",
            Tool::FactorySessions => "factory_sessions",
            Tool::IndustryStatus => INDUSTRY_STATUS,
            Tool::IndustrySchedule => "industry_schedule",
            Tool::IndustrySpend => "industry_spend",
        }
    }

    /// The tool named `name`, or nothing for a name this server does not have.
    pub fn of(name: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.name() == name)
    }

    /// The keys of `arguments` this tool declares, and the only ones
    /// [`declared`] lets through. `factory_sessions` takes the filters and
    /// the page of the factory's own tool (tehas `console/mcp/src/sessions.rs`:
    /// `issue`, `kind`, `limit` and `before`) and the `cursor` it took
    /// before them; `industry_status` reaches nothing.
    pub fn keys(&self) -> &'static [&'static str] {
        match self {
            Tool::FactoryStatus | Tool::IndustrySchedule | Tool::IndustrySpend => &[FACTORY],
            Tool::FactorySessions => &[FACTORY, "issue", "kind", "limit", "before", "cursor"],
            Tool::IndustryStatus => &[],
        }
    }

    /// Whether the tool names the factory it reads, which is the one argument
    /// it cannot do without.
    fn takes_factory(&self) -> bool {
        *self != Tool::IndustryStatus
    }

    /// Whether a call of this tool goes on to the factory it names. The two
    /// that answer from industry's records name a factory and reach none.
    pub fn reaches_factory(&self) -> bool {
        matches!(self, Tool::FactoryStatus | Tool::FactorySessions)
    }

    /// The reader of industry's records this tool answers from, if it is one
    /// of the two that do.
    fn reader(&self, records: &Records) -> Option<Reader> {
        match self {
            Tool::IndustrySchedule => Some(Arc::clone(&records.schedule)),
            Tool::IndustrySpend => Some(Arc::clone(&records.spend)),
            _ => None,
        }
    }

    /// What `tools/list` says the tool is.
    fn description(&self) -> &'static str {
        match self {
            Tool::FactoryStatus | Tool::FactorySessions => "one factory's read-only state",
            Tool::IndustryStatus => "industry's own state",
            Tool::IndustrySchedule => {
                "one factory's place in industry's schedule: priority, waiting, held, ceiling, limit and the last decision with its reason"
            }
            Tool::IndustrySpend => {
                "one factory's gateway token totals per pool and model, by hour and by day; unknown usage is counted, not zero"
            }
        }
    }
}

impl Tool {
    /// The tool's `outputSchema`, the file `api/mcp/<name>.schema.json`:
    /// `tools/list` gives that file as it is, so the published contract and
    /// what a caller is told are one text. Each is read once.
    pub fn output_schema(&self) -> &'static Value {
        static SCHEMAS: OnceLock<Vec<Value>> = OnceLock::new();
        let all = SCHEMAS.get_or_init(|| {
            Tool::ALL
                .iter()
                .map(|tool| {
                    // The files are part of the build, and a test reads each
                    // one, so one that does not parse never reaches a server.
                    serde_json::from_str(tool.schema_text())
                        .unwrap_or_else(|e| panic!("api/mcp/{}.schema.json: {e}", tool.name()))
                })
                .collect()
        });
        let at = Tool::ALL
            .iter()
            .position(|t| t == self)
            .expect("a tool of ALL");
        &all[at]
    }

    fn schema_text(&self) -> &'static str {
        match self {
            Tool::FactoryStatus => include_str!("../../../api/mcp/factory_status.schema.json"),
            Tool::FactorySessions => include_str!("../../../api/mcp/factory_sessions.schema.json"),
            Tool::IndustryStatus => include_str!("../../../api/mcp/industry_status.schema.json"),
            Tool::IndustrySchedule => {
                include_str!("../../../api/mcp/industry_schedule.schema.json")
            }
            Tool::IndustrySpend => include_str!("../../../api/mcp/industry_spend.schema.json"),
        }
    }
}

/// The name `industry_status` answers for, and the string `Tool` gives it.
pub const INDUSTRY_STATUS: &str = "industry_status";

/// The description of one key of a tool's schema.
fn property(name: &str) -> Value {
    match name {
        FACTORY => json!({"type": "string", "description": "the factory to read"}),
        "cursor" => json!({"type": "string", "description": "the next page"}),
        "issue" => {
            json!({"type": "integer", "minimum": 1, "description": "only the runs of this issue"})
        }
        "kind" => {
            json!({"type": "string", "description": "only the runs of this kind: work, plan or another the factory names"})
        }
        "limit" => {
            json!({"type": "integer", "minimum": 1, "maximum": 200, "description": "the most runs on one page"})
        }
        "before" => {
            json!({"type": "string", "description": "the runs older than this cursor, the `next` of the page before"})
        }
        other => json!({"type": "string", "description": other}),
    }
}

fn tools() -> Vec<Value> {
    Tool::ALL
        .iter()
        .map(|tool| {
            let properties = Value::Object(
                tool.keys()
                    .iter()
                    .map(|key| ((*key).to_owned(), property(key)))
                    .collect(),
            );
            let required: &[&str] = if tool.takes_factory() {
                &[FACTORY]
            } else {
                &[]
            };
            json!({
                "name": tool.name(),
                "description": tool.description(),
                "inputSchema": {
                    "type": "object",
                    "properties": properties,
                    "required": required,
                },
                "outputSchema": tool.output_schema(),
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

/// A tool's answer: `answer` as its `structuredContent`, which its
/// `outputSchema` describes, and the same JSON as one text block, which MCP
/// 2025-06-18 asks of a tool that returns structured content so a client that
/// reads only `content` still gets it. tehas answers the same way.
fn answered(id: &Value, answer: Value) -> Response<Body> {
    rpc_result(
        id.clone(),
        json!({
            "content": [{"type": "text", "text": answer.to_string()}],
            "structuredContent": answer,
        }),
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
/// `factory` set to `industry`. The fan-out across factories is a later part,
/// and it is that part which will want this name from outside the crate; it
/// is the only reason it is `pub`.
pub fn industry_status(settings: &Value) -> Value {
    let mut answer = match settings.clone() {
        Value::Object(map) => Value::Object(map),
        other => json!({ VALUE: other }),
    };
    answer[API] = json!(OWN_API);
    answer[FACTORY] = json!(INDUSTRY);
    answer
}
