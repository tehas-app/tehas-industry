//! The proxy: `/<pool>/v1/<path>` to the pool's model servers, with the
//! caller's key swapped for the server's token. What a server answers, busy
//! answers included, goes back as it came: status, headers and body. The
//! gateway never retries, queues or reorders; it tries the next server only
//! when one cannot be reached at all. A pool with no servers answers 503.
//!
//! A server may name the models it takes. A call for a model goes only to
//! the servers that take it, in their order, and a model no server takes
//! answers 404. In such a pool `GET models` is answered by the gateway: the
//! list of each server that answers, cut to the models it takes, so a
//! factory that checks its models are offered sees every one of them.
//!
//! The path goes on as the caller wrote it. One that is no plain path under
//! the pool's `/v1` is refused with 400, as a TRACE and a CONNECT are, and
//! no server is asked.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Extension, Request as AxumRequest, State};
use axum::middleware::{self, Next};
use axum::routing::any;
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use hyper_util::service::TowerToHyperService;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

use crate::config::{Caller, Config, Pool, Server};
use crate::limit;
use crate::live::InFlight;
use crate::records::{Record, Tokens};
use crate::usage;

mod path;
mod relay;

/// The largest request body forwarded.
pub const BODY_MAX: usize = 64 << 20;
/// The most of a JSON answer kept on the side to read its usage. A longer
/// answer still goes to the caller whole; its usage is recorded as unknown.
pub const USAGE_READ_MAX: usize = 8 << 20;
/// The status of a record whose caller hung up before any server answered,
/// the number nginx uses for it. It goes in the record only.
const CALLER_GONE: u16 = 499;
/// The request header naming the issue a factory's cycle or planning turn
/// works on. Read for the record, never forwarded to a model server.
const ISSUE_HEADER: &str = "x-tehas-issue";
/// The longest an issue number in that header may be. A `u64` is at most 20
/// digits, so anything longer is not a number tehas sent.
const ISSUE_DIGITS_MAX: usize = 20;

/// How long to wait for the TCP connection to a model server. Past it the server counts as
/// unreachable, so the pool loop moves on instead of waiting for the OS's own
/// TCP timeout, which is minutes.
pub const CONNECT: Duration = Duration::from_secs(5);
/// How long a call may wait for its answer's headers, however many servers are
/// asked. The body, once it has begun, is not bounded: a long stream is not the
/// gateway's problem. The gateway ends a call before its caller does, so the
/// caller reads why: a factory's client and the workshop's relay leave at 120 s.
pub const HEAD: Duration = Duration::from_secs(110);
/// The same for a model's turn asked for without a stream: a model server
/// sends its headers when the whole answer is ready. Millwright leaves at 30
/// minutes.
const WHOLE: Duration = Duration::from_secs(29 * 60);
/// How long one server of a pool has for the head of its list of models, and
/// again for the list: each is asked in turn, and one that hangs holds up the
/// others' lists.
const LIST: Duration = Duration::from_secs(30);

/// The connections to one model server that are kept idle for the next call.
/// One in use is never closed for it: a connection past this many idle is
/// closed when its call ends.
const IDLE_MAX: usize = 32;
/// The most connections at the adapter listener's door, which the process
/// serves beside the pools.
pub const ADAPTER_DOOR: usize = 112;
/// The descriptors the adapter listener needs: its door's connections, the
/// one to a supplier that each may have, and as many that stand idle.
const ADAPTER_DESCRIPTORS: usize = 3 * ADAPTER_DOOR;
/// The descriptors of the rest: the records, the gaps and the live file,
/// the rows and the settings when they are read again, the names asked of
/// the resolver, the two listeners and the runtime's own.
const FILE_DESCRIPTORS: usize = 48;

/// The answer's body. axum's own: the route table below answers with
/// it, and what the gateway wraps for the caller passes through it
/// unchanged.
type Out = axum::body::Body;

pub struct Gateway {
    config: Config,
    /// For a server with a token: plain http only to a local address.
    client: Client<net::Https, Full<Bytes>>,
    /// For a server with no token, which is sent no key: plain http to any
    /// host, as the pool file allows.
    keyless: Client<net::Https, Full<Bytes>>,
    records: mpsc::UnboundedSender<Record>,
    live: InFlight,
}

impl Gateway {
    pub fn new(
        config: Config,
        records: mpsc::UnboundedSender<Record>,
        live: InFlight,
    ) -> Arc<Self> {
        Gateway::with_resolver(config, records, live, &net::Resolver::system())
    }

    /// The same, with the model servers' names found by `resolver`.
    pub fn with_resolver(
        config: Config,
        records: mpsc::UnboundedSender<Record>,
        live: InFlight,
        resolver: &net::Resolver,
    ) -> Arc<Self> {
        let tuning = net::Tuning {
            connect_timeout: Some(CONNECT),
            ..net::Tuning::default()
        };
        // A server's token goes over plain http only to a local address:
        // the connector holds that rule, whatever the pool file says.
        let client = Client::builder(TokioExecutor::new())
            .pool_max_idle_per_host(IDLE_MAX)
            .build(net::Https::new(resolver.clone(), &tuning));
        let keyless = Client::builder(TokioExecutor::new())
            .pool_max_idle_per_host(IDLE_MAX)
            .build(net::Https::keyless(resolver.clone(), &tuning));
        Arc::new(Gateway {
            config,
            client,
            keyless,
            records,
            live,
        })
    }

    /// The client for `server`: the one that holds plain http to a local
    /// address when the server is sent a token.
    fn client_of(&self, server: &crate::config::Server) -> &Client<net::Https, Full<Bytes>> {
        if server.token.is_some() {
            &self.client
        } else {
            &self.keyless
        }
    }

    /// Answer connections on `listener` for ever, within the limits of
    /// [`net::serve`]. The route table is the server (#2091): the arms'
    /// answers are the whole replies. A connection the caller dropped is not
    /// the gateway's error, and an accept error is not its death. The
    /// command keeps a return as a guard: a serving that ever does return is
    /// said like a stopped one and exits failed (#2182, #2191).
    pub async fn serve(self: Arc<Self>, listener: TcpListener) -> Result<(), String> {
        let limits = net::Limits::of(
            "gateway",
            net::MODEL_MOST,
            net::MODEL_EACH,
            kept(self.model_servers()),
            past_a_limit(),
        );
        let table = static_router(self);
        net::serve(listener, limits, |_| {
            TowerToHyperService::new(table.clone())
        })
        .await;
        Ok(())
    }

    /// The model servers the pools name, each counted once for each client
    /// that keeps idle connections to it.
    fn model_servers(&self) -> usize {
        let servers: BTreeSet<(&str, bool)> = self
            .config
            .pools
            .values()
            .flat_map(|p| &p.servers)
            .map(|s| (s.url.as_str(), s.token.is_some()))
            .collect();
        servers.len()
    }
}

/// What a caller past the listener's limits reads, the one error shape: no
/// route has read its request yet.
fn past_a_limit() -> Arc<str> {
    let said = site::problem_text(StatusCode::SERVICE_UNAVAILABLE, net::TOO_MANY);
    net::refusal(site::PROBLEM_JSON, &said)
}

/// The descriptors the process needs beside the model listener's
/// connections and those to a model server that each of them may have:
/// the adapter listener's, the files', and the connections to `servers`
/// model servers that stand idle.
fn kept(servers: usize) -> usize {
    ADAPTER_DESCRIPTORS + FILE_DESCRIPTORS + net::REFUSALS_MOST + IDLE_MAX * servers
}

/// The route table (#2091). A shape, not a parse: the handler keeps
/// [`split`] as the one owner of what a pool path is and of the refusal
/// words. A method no arm has answers the same refusal, never a 405:
/// the arms take any method, as `handle` always did. The serving hands no
/// connection to an upgrade and no arm answers an ask for one: it gets the
/// answer its request gets anyway (#2182, pinned in `tests/it/proxy.rs`).
fn static_router(gw: Arc<Gateway>) -> Router {
    Router::new()
        .route("/{pool}/v1/{*rest}", any(h_forward))
        // The gate is added last, so it reads the request first: shape,
        // pool, key and path are refused before the bound reads a body
        // (#2091).
        .route_layer(middleware::from_fn(limit::layer))
        .route_layer(middleware::from_fn_with_state(Arc::clone(&gw), h_gate))
        .fallback(|| async {
            refuse_problem(
                StatusCode::NOT_FOUND,
                "not-a-pool-path",
                "not a pool's /v1 path",
            )
        })
        .with_state(gw)
}

/// The gate's layer on the route (#2091): a call is refused for its shape,
/// its pool, its key or its path before the body limit reads a byte, so an
/// oversized call gets the refusal its request gets anyway. The handler
/// reads the same facts through the same [`Gateway::route_of`]: a read of
/// the request, not a state the layer holds.
async fn h_gate(State(gw): State<Arc<Gateway>>, req: AxumRequest, next: Next) -> Response<Out> {
    let path = req.uri().path().to_owned();
    if let Err(rsp) = gw.route_of(req.method(), &path, req.headers()) {
        return *rsp;
    }
    next.run(req).await
}

/// The request read against the pools, as [`Gateway::route_of`] makes it:
/// the pool, the caller that may use it, the rest of the pool path and
/// the issue of a factory's call.
struct Routed<'a> {
    pool: &'a Pool,
    caller: &'a Caller,
    rest: &'a str,
    issue: Option<u64>,
}

/// One request on a pool's `/v1` path: the body has been read by the
/// `limit` layer, the gate has refused what it refuses, and the handler
/// reads both for its own use, asks the model servers through the
/// `relay` module's own call shape, and answers (#2091).
async fn h_forward(
    State(gw): State<Arc<Gateway>>,
    Extension(limit::Bounded(body)): Extension<limit::Bounded>,
    req: AxumRequest,
) -> Response<Out> {
    // The table admits the shape; `split` says whether it is one, so the
    // one case the matcher lets through that `split` does not, an empty
    // rest, answers the same refusal it always did. The gate has run its
    // own reading of these facts past the bound already: the answer of
    // this one only answers what the gate did not.
    let path = req.uri().path().to_owned();
    let routed = match gw.route_of(req.method(), &path, req.headers()) {
        Ok(r) => r,
        Err(rsp) => return *rsp,
    };
    let rest = routed.rest;
    let (parts, _) = req.into_parts();

    let prepared = usage::prepare(&body);
    if routed.pool.servers.is_empty() {
        gw.record(routed.caller, &prepared, routed.issue, 503, Tokens::None);
        return refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "the pool has no model server configured",
        );
    }
    let servers: Vec<&crate::config::Server> = routed
        .pool
        .servers
        .iter()
        .filter(|s| s.serves(prepared.model.as_deref()))
        .collect();
    if servers.is_empty() {
        gw.record(routed.caller, &prepared, routed.issue, 404, Tokens::None);
        return refuse(
            StatusCode::NOT_FOUND,
            "no model server of the pool takes this model",
        );
    }
    if rest == "models" && parts.method == Method::GET && routed.pool.routes_by_model() {
        let resp = gw
            .models_of(&routed.caller.pool, &servers, &parts.headers)
            .await;
        gw.record(
            routed.caller,
            &prepared,
            routed.issue,
            resp.status().as_u16(),
            Tokens::None,
        );
        return resp;
    }
    let body = prepared.body.clone().map(Bytes::from).unwrap_or(body);
    let query = parts
        .uri
        .query()
        .map(|q| format!("?{q}"))
        .unwrap_or_default();
    // The one place that reads a request into the call shape the relay
    // runs on: the table's own call shape (#2091).
    let call = relay::Call {
        servers: &servers,
        caller: routed.caller,
        prepared: &prepared,
        issue: routed.issue,
        method: parts.method,
        rest,
        query,
        headers: parts.headers,
        body,
    };
    relay::run(&gw, &call).await
}

impl Gateway {
    /// What a request says about itself, or the refusal it gets before a
    /// body is read: the shape of a pool path, the pool it names, a caller
    /// of that pool, a plain path after `/v1/` and no TRACE or CONNECT, with
    /// the issue of a factory's call. The one owner of these checks: the
    /// gate's layer asks it to refuse, the handler asks it again for the
    /// values, so the two readings cannot disagree (#2091).
    fn route_of<'a>(
        &'a self,
        method: &Method,
        path: &'a str,
        headers: &HeaderMap,
    ) -> Result<Routed<'a>, Box<Response<Out>>> {
        // The pool path is `split`'s alone: an empty rest, the one shape
        // the matcher lets through, answers as it always did.
        let Some((pool_name, rest)) = split(path) else {
            return Err(Box::new(refuse(
                StatusCode::NOT_FOUND,
                "not a pool's /v1 path",
            )));
        };
        let Some(pool) = self.config.pools.get(pool_name) else {
            return Err(Box::new(refuse(StatusCode::NOT_FOUND, "no such pool")));
        };
        let caller = match site::bearer(headers).and_then(|k| self.config.caller(k)) {
            Some(c) if c.pool == pool.name => c,
            _ => {
                return Err(Box::new(refuse(
                    StatusCode::UNAUTHORIZED,
                    "no valid key for this pool",
                )));
            }
        };
        // A key is for a pool's `/v1`, so the path is held to it.
        if !path::is_plain(rest) {
            return Err(Box::new(refuse(
                StatusCode::BAD_REQUEST,
                "the path after /v1/ is read with its escapes decoded and may hold no double slash, no empty, . or .. part, no backslash, no percent sign, no control character and nothing but UTF-8; for a double slash, take the last slash off the base URL",
            )));
        }
        // Neither is a call to a model: one asks for the request back, the
        // other for a tunnel, which leaves the path out.
        if matches!(*method, Method::TRACE | Method::CONNECT) {
            return Err(Box::new(refuse(
                StatusCode::BAD_REQUEST,
                "the gateway takes no TRACE and no CONNECT",
            )));
        }
        // The issue of a factory's request, never of a person's: their
        // tokens are counted toward their project, so a header on their
        // key names no ticket of theirs.
        let issue = caller
            .project
            .is_none()
            .then(|| issue_of(headers))
            .flatten();
        Ok(Routed {
            pool,
            caller,
            rest,
            issue,
        })
    }

    /// `GET models` of a pool whose servers name their models: each
    /// server's list, cut to the models it takes, the first server's entry
    /// for a model offered twice. A server that does not answer, or answers
    /// with no list, adds nothing; with none answering, 502.
    async fn models_of(
        &self,
        pool: &str,
        servers: &[&crate::config::Server],
        headers: &HeaderMap,
    ) -> Response<Out> {
        let mut data: Vec<serde_json::Value> = Vec::new();
        let mut answered = false;
        for server in servers {
            // A server whose key cannot be sent is not asked, as one that
            // does not answer.
            let Ok(bearer) = bearer(server) else {
                unsendable(pool, server);
                continue;
            };
            let mut out = Request::builder()
                .method(Method::GET)
                .uri(format!("{}/models", server.url));
            // A URL the builder refuses asks nothing, as a server that
            // does not answer: the next server's list is the answer.
            let Some(h) = out.headers_mut() else {
                continue;
            };
            upstream_headers(headers, h, bearer);
            let Ok(out) = out.body(Full::new(Bytes::new())) else {
                continue;
            };
            let Ok(Ok(resp)) =
                tokio::time::timeout(LIST, self.client_of(server).request(out)).await
            else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let body = match tokio::time::timeout(
                LIST,
                Limited::new(resp.into_body(), USAGE_READ_MAX).collect(),
            )
            .await
            {
                Ok(Ok(b)) => b.to_bytes(),
                _ => continue,
            };
            let Ok(list) = serde_json::from_slice::<serde_json::Value>(&body) else {
                continue;
            };
            let Some(entries) = list.get("data").and_then(|d| d.as_array()) else {
                continue;
            };
            answered = true;
            for e in entries {
                let Some(id) = e.get("id").and_then(|i| i.as_str()) else {
                    continue;
                };
                let seen = data
                    .iter()
                    .any(|d| d.get("id").and_then(|i| i.as_str()) == Some(id));
                if server.serves(Some(id)) && !seen {
                    data.push(e.clone());
                }
            }
        }
        if !answered {
            return refuse(
                StatusCode::BAD_GATEWAY,
                "no model server of the pool could be reached",
            );
        }
        let body = serde_json::json!({"object": "list", "data": data}).to_string();
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::new(Full::new(Bytes::from(body))))
            .expect("a valid response")
    }

    fn record(
        &self,
        caller: &Caller,
        p: &usage::Prepared,
        issue: Option<u64>,
        status: u16,
        tokens: Tokens,
    ) {
        let _ = self.records.send(Record {
            time: chrono::Utc::now(),
            caller: caller.name.clone(),
            project: caller.project.clone(),
            issue,
            pool: caller.pool.clone(),
            model: p.model.clone(),
            status,
            stream: p.stream,
            tokens,
            ended: None,
        });
    }
}

/// `/<pool>/v1/<rest>` into the pool and the rest.
fn split(path: &str) -> Option<(&str, &str)> {
    let path = path.strip_prefix('/')?;
    let (pool, rest) = path.split_once('/')?;
    let rest = rest.strip_prefix("v1/")?;
    (!pool.is_empty() && !rest.is_empty()).then_some((pool, rest))
}

/// The issue number in `x-tehas-issue`, when it is one: 1 to 20 ASCII digits,
/// with a leading zero only for `0` itself, which is what `u64` prints. tehas
/// prints a number, so anything else records nothing and a stray header
/// cannot become a row for a ticket that is not one.
///
/// The bytes are checked rather than the text alone: hyper lets a folded
/// header through, so the value can hold a line break and a space, which a
/// number never does. The check is made on the bytes and not on the text,
/// since a value that is not UTF-8 would not read as a number anyway.
fn issue_of(headers: &HeaderMap) -> Option<u64> {
    let bytes = headers.get(ISSUE_HEADER)?.as_bytes();
    if bytes.is_empty()
        || bytes.len() > ISSUE_DIGITS_MAX
        || (bytes.len() > 1 && bytes[0] == b'0')
        || !bytes.iter().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    // Whole digits, so it reads as a number.
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

fn copy_headers(from: &HeaderMap, to: &mut HeaderMap) {
    for (name, value) in from {
        if name == header::HOST || settings::HOP.contains(&name.as_str()) {
            continue;
        }
        to.append(name.clone(), value.clone());
    }
}

/// Whether a request header is one of those listed here, which name another
/// path, host or method than the request line, or the way the request came.
/// `name` has `-` for each `_`. A cookie is no part of a model's API.
fn speaks_of_the_way(name: &str) -> bool {
    ["x-forwarded-", "x-original-", "x-envoy-original-"]
        .iter()
        .any(|p| name.starts_with(p))
        || matches!(
            name,
            "x-forwarded"
                | "x-rewrite-url"
                | "x-override-url"
                | "x-http-method-override"
                | "x-http-method"
                | "x-method-override"
                | "x-http-host-override"
                | "x-host"
                | "x-real-ip"
                // What a server behind another may take its path from.
                | "script-name"
                | "path-info"
                | "forwarded"
                | "via"
                | "max-forwards"
                | "cookie"
        )
}

/// Whether `value` is `key`, bare or as a bearer.
fn is_key(value: &HeaderValue, key: Option<&str>) -> bool {
    let held = site::bearer_value(value).map_or(value.as_bytes(), str::as_bytes);
    key.is_some_and(|key| settings::secrets::same(held, key.as_bytes()))
}

/// The headers a model server is sent: the caller's copy, minus what the
/// gateway answers for itself, what the caller's `Connection` names and
/// what [`speaks_of_the_way`], and an API key header that holds the call's
/// own key, plus the server's own bearer when it has
/// one. Every call to a model server goes through here.
pub(crate) fn upstream_headers(from: &HeaderMap, to: &mut HeaderMap, bearer: Option<HeaderValue>) {
    copy_headers(from, to);
    // What the caller's `Connection` names is for this hop alone. It is
    // taken out of the caller's copy, before the gateway's own are set.
    for name in from.get_all(header::CONNECTION) {
        for name in name.as_bytes().split(|b| *b == b',') {
            if let Ok(name) = HeaderName::from_bytes(name.trim_ascii()) {
                to.remove(name);
            }
        }
    }
    // The key is for the gateway, not for a model server.
    let key = site::bearer(from);
    to.remove(header::AUTHORIZATION);
    for name in from.keys() {
        // `_` counts as `-` here.
        match name.as_str().replace('_', "-").as_str() {
            // A value that is the call's own key stays here, any other goes on.
            "x-api-key" | "api-key" => {
                let held = to.get_all(name).iter();
                let others: Vec<_> = held.filter(|v| !is_key(v, key)).cloned().collect();
                to.remove(name);
                for v in others {
                    to.append(name.clone(), v);
                }
            }
            // The usage is read from the answer, so it must not be packed.
            "accept-encoding" => {
                to.remove(name);
            }
            n if speaks_of_the_way(n) => {
                to.remove(name);
            }
            _ => {}
        }
    }
    // The record's, not the model's.
    to.remove(ISSUE_HEADER);
    // The body may have been rewritten; hyper sets the length.
    to.remove(header::CONTENT_LENGTH);
    if let Some(v) = bearer {
        to.insert(header::AUTHORIZATION, v);
    }
}

/// The `Authorization` that carries `server`'s token, marked sensitive so a
/// printed request or header map does not show it and HTTP/2 does not
/// index it. `Err` when the token cannot be a header value: the call is
/// then not sent, never sent without the key. The settings refuse such a
/// token, so this is the second line.
fn bearer(server: &Server) -> Result<Option<HeaderValue>, ()> {
    let Some(token) = &server.token else {
        return Ok(None);
    };
    let mut v = HeaderValue::from_str(&format!("Bearer {}", token.expose())).map_err(|_| ())?;
    v.set_sensitive(true);
    Ok(Some(v))
}

/// Says that `server`'s token cannot be sent, by its URL alone.
fn unsendable(pool: &str, server: &Server) {
    eprintln!(
        "pool {pool}: server {}: its token cannot be a header value, so it is sent nothing",
        server.url
    );
}

/// The gateway's own answers under a pool's `/v1` path, in the shape
/// model servers use: model clients and SDKs read it (#2093). The
/// `limit` layer says the 413 through it, as every refusal here does.
pub(crate) fn refuse(status: StatusCode, message: &str) -> Response<Out> {
    let body = serde_json::json!({"error": {"message": message, "type": "gateway"}}).to_string();
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::new(Full::new(Bytes::from(body))))
        .expect("a valid response")
}

/// The one answer that is not part of a pool's model API: the path no
/// route takes is a call to a program, so it answers the one error
/// shape (#2093).
fn refuse_problem(status: StatusCode, kind: &str, title: &str) -> Response<Out> {
    site::problem(status, kind, title).map(axum::body::Body::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The unit's descriptors hold the model listener's most beside what is
    /// kept, with up to 99 model servers. With more of them the connections
    /// are fewer and what is kept is not.
    #[test]
    fn the_units_descriptors_hold_every_connection_and_what_is_kept() {
        let unit = include_str!("../../../deploy/system/industry-gateway.service");
        let has: usize = unit
            .lines()
            .find_map(|l| l.strip_prefix("LimitNOFILE="))
            .and_then(|n| n.parse().ok())
            .expect("the unit names its descriptors");
        let most = |has: usize, servers| (has - kept(servers)) / 3;
        assert!(most(has, 99) >= net::MODEL_MOST, "{}", most(has, 99));
        assert!(most(has, 100) < net::MODEL_MOST, "{}", most(has, 100));
        assert_eq!(most(DEFAULT, 2), 189, "a host with an older unit");
    }
    /// What systemd gives a unit that names no number.
    const DEFAULT: usize = 1024;

    fn server(token: Option<&str>) -> Server {
        Server {
            url: "https://llm.example/v1".into(),
            token: token.map(crate::config::Secret::new),
            models: None,
        }
    }

    /// The key never prints, and a token that cannot be a header is an
    /// error, not a call with no key (IND-G10 A9). Sensitivity is not on
    /// the wire over HTTP/1, so it is asked here.
    #[test]
    fn the_servers_key_is_sensitive_and_a_bad_one_is_an_error() {
        let v = bearer(&server(Some("the-pool-token"))).unwrap().unwrap();
        assert!(v.is_sensitive());
        assert_eq!(v, "Bearer the-pool-token");
        assert!(!format!("{v:?}").contains("the-pool-token"));
        assert_eq!(bearer(&server(None)), Ok(None));
        assert!(bearer(&server(Some("a\nb"))).is_err());
        assert!(bearer(&server(Some("a\u{7f}b"))).is_err());
    }
}
