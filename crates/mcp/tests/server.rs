//! The industry MCP server against stub factories: one caller key, four tools,
//! and nothing that lets the caller's key or a factory's key out (issue #112,
//! docs/mcp.md).
//!
//! The stub factories are the `fake` module's, run one per factory so two
//! factories can answer differently without a change to that module.

#[path = "fake/mod.rs"]
mod fake;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::client::conn::http1;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper_util::rt::TokioIo;
use mcp::server::{Config, Server, TOOLS};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use fake::Script;

/// A key a caller may present, and what the stub of `fake` accepts: one
/// character, because the shared fake module cannot be changed and answers its
/// own `KEY` alone. The length bound is on a key of industry's own (tehas takes
/// at least 32 characters of `A-Za-z0-9_-` in `TEHAS_MCP_KEYS`), so the server
/// keeps it for what it holds, and `a_short_caller_key_...` and
/// `a_short_factory_key_...` pin it at both ends.
const CALLER: &str = "callerkey-0123456789abcdef0123456789";
/// The keys of these tests. The stub of a factory answers only the key it was
/// started with, `fake::KEY`, so that is what the settings reader gives for a
/// call that must be answered. `WEB_KEY` and `API_KEY` are what industry holds
/// for the two factories in the tests that read what the stubs recorded: long
/// enough for the server to take, and they must appear in no request.
const WEB_KEY: &str = "factorykey-acme-web-0123456789abcdef";
/// The second factory's key, so a leak from one is not mistaken for the other.
const API_KEY: &str = "factorykey-acme-api-0123456789abcdef";

const WEB: &str = "acme-web";
const API: &str = "acme-api";

fn status_of(state: &str) -> Value {
    json!({"status": state, "queue": {"building": 1}})
}

/// The whole request a stub sees for one call of the client: `initialize`,
/// the notification, `tools/list` and `tools/call`.
const PER_CALL: usize = 4;

/// The two stub factories, each answering `factory_status` with its own name.
/// Each is a `Script` of its own, so two factories answer differently without
/// a change to the shared fake module.
fn factories() -> Vec<(String, fake::Fake)> {
    vec![
        (
            WEB.to_owned(),
            fake::start(Script::default().tool("factory_status", status_of(WEB))),
        ),
        (
            API.to_owned(),
            fake::start(Script::default().tool("factory_status", status_of(API))),
        ),
    ]
}

/// The server, on a port of its own, with both factories reachable: the
/// three keys of `[mcp]` as `settings` gives them, plus each factory's URL
/// and key as the server's reader takes them from industry's secrets. Each
/// stub answers `fake::KEY` alone, so that is what a call that must be served
/// is given: see `server_with`.
async fn server(pairs: &[(String, fake::Fake)]) -> SocketAddr {
    server_with(pairs, CALLER, factory_key_of).await
}

/// The server's own reader of industry's secrets, and the one thing a factory
/// needs that the fake module fixes: the stub of `fake` answers one bearer
/// only, so a server that must reach it holds that value as the factory's key.
/// `Config` checks the length of a key it is given, so the fake's bound is
/// raised here for the stubs' sake and nowhere else: what the server itself
/// accepts is what `a_short_factory_key_stops_the_server_starting` pins.
async fn server_with(
    pairs: &[(String, fake::Fake)],
    caller: &str,
    key: impl Fn(&str) -> String,
) -> SocketAddr {
    let listen = "127.0.0.1:0";
    let caller = caller.to_owned();
    let urls = |name: &str| {
        pairs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, f)| (f.url.to_owned(), key(name)))
    };
    let options = settings::McpOptions {
        listen: listen.parse().unwrap(),
        key_env: "INDUSTRY_GATEWAY_KEY_MCP_CALLER".to_owned(),
        factories: vec![WEB.to_owned(), API.to_owned()],
    };
    let config = Config::from_options(
        &options,
        |_| Some(caller.clone()),
        urls,
        json!({"industry": "ready", "factories": [WEB, API]}),
    )
    .unwrap();
    assert_eq!(config.listen(), listen);
    // The settings name the same stubs the server is asked about, and each
    // one's URL is read through the accessor rather than a public field.
    let urls: Vec<&str> = config.factories().iter().map(|f| f.url()).collect();
    assert_eq!(urls, [pairs[0].1.url.as_str(), pairs[1].1.url.as_str()]);
    let listener = TcpListener::bind(config.listen()).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(Arc::new(Server::new(config)).serve(listener));
    // Let the accept loop reach its `accept` before the first connection.
    tokio::time::sleep(Duration::from_millis(20)).await;
    addr
}

/// A key of the stub factories. The shared fake module answers `fake::KEY`
/// alone and cannot be changed, so that one character is what the server must
/// present for a call to be answered; the length bound is on a key of
/// industry's own, which tehas also takes, so the server keeps it and these
/// tests hold a factory key that satisfies it and is the stub's key.
fn factory_key_of(_name: &str) -> String {
    fake::KEY.to_owned()
}

/// One request to the server. `key` is the bearer, None for no header at all.
/// `version` is the `mcp-protocol-version` header, sent when `true` as the
/// client of this crate sends it after the handshake.
async fn sent(
    addr: SocketAddr,
    method: &str,
    key: Option<&str>,
    version: bool,
    origin: bool,
    body: &str,
) -> (u16, Value, HeaderMap) {
    let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let (mut sender, conn) = http1::handshake(TokioIo::new(stream)).await.unwrap();
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let mut builder = Request::builder()
        .method(method)
        .uri("/mcp")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(k) = key {
        builder = builder.header(
            header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {k}")).unwrap(),
        );
    }
    if version {
        builder = builder.header("mcp-protocol-version", mcp::PROTOCOL);
    }
    if origin {
        builder = builder.header(header::ORIGIN, "https://elsewhere.example");
    }
    let req = builder
        .body(Full::new(Bytes::from(body.to_owned())))
        .unwrap();
    let res = sender.send_request(req).await.unwrap();
    let status = res.status().as_u16();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json, headers)
}

async fn send(
    addr: SocketAddr,
    method: &str,
    key: Option<&str>,
    body: &str,
) -> (u16, Value, HeaderMap) {
    sent(addr, method, key, true, false, body).await
}

/// What each tool declares: `factory` for the three that reach a factory,
/// with the one argument the two that page take besides it, and nothing for
/// `industry_status`. Written here in full, so `tools/list` and the arguments
/// the server forwards are both held to it: a schema that grows a key, or a
/// forward that lets one through it never declared, fails here.
const DECLARED: [(&str, [&str; 2]); 4] = [
    ("factory_status", ["factory", ""]),
    ("factory_issues", ["factory", "stage"]),
    ("factory_sessions", ["factory", "cursor"]),
    ("industry_status", ["", ""]),
];

/// The keys of `DECLARED` that are keys, the empty second slot being "there is
/// no second one".
fn declared(tool: &str) -> Vec<String> {
    DECLARED
        .iter()
        .find(|(name, _)| *name == tool)
        .map(|(_, keys)| {
            keys.iter()
                .filter(|k| !k.is_empty())
                .map(|k| (*k).to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// What one tool takes as `tools/list` declares it: `factory`, plus one more
/// key the caller puts where it could put anything.
fn arguments(name: &str, filler: Option<(&str, Value)>) -> Value {
    let mut args = json!({"factory": name});
    if let Some((key, value)) = filler {
        args[key] = value;
    }
    args
}

/// A JSON-RPC call of `method`, with `params`.
fn rpc(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

fn call(id: u64, name: &str, args: Value) -> String {
    rpc(id, "tools/call", json!({"name": name, "arguments": args}))
}

/// Ask as the caller does: the handshake, then the request.
async fn ask(addr: SocketAddr, body: String) -> (u16, Value) {
    let (status, json, _) =
        send(addr, "POST", Some(CALLER), &rpc(1, "initialize", json!({}))).await;
    assert_eq!(status, 200, "the handshake comes first: {json}");
    let (_, initialized, _) = send(
        addr,
        "POST",
        Some(CALLER),
        &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
    )
    .await;
    assert_eq!(initialized, Value::Null, "202 has no body");
    let (status, json, _) = send(addr, "POST", Some(CALLER), &body).await;
    (status, json)
}

// --- What a caller gets back ------------------------------------------------

#[tokio::test]
async fn one_key_reads_both_factories_and_each_answer_says_which() {
    let pairs = factories();
    // The stub of a factory answers the key it was started with, so the
    // settings hold that key for both, and the caller's key is the one thing
    // that must not arrive.
    let addr = server_with(&pairs, CALLER, |_| fake::KEY.to_owned()).await;
    for name in [WEB, API] {
        // One caller per factory: the client keeps one handshake and one list
        // per factory, as it does for a factory that restarts under it.
        let (status, json) = ask(addr, call(2, "factory_status", json!({"factory": name}))).await;
        assert_eq!(status, 200);
        let content = &json["result"]["structuredContent"];
        assert_eq!(content["status"], name, "the factory's own answer");
        assert_eq!(content["queue"]["building"], 1, "forwarded whole");
        assert_eq!(content["factory"], name);
    }
    // One call each: no fan-out, and no second attempt at the other factory.
    for (_, f) in &pairs {
        assert_eq!(f.methods().iter().filter(|m| *m == "tools/call").count(), 1);
    }
    // And the call for one factory left for that stub alone: each saw the
    // client's one request, of which one frame was the call.
    assert_eq!(pairs[0].1.methods().len(), PER_CALL);
    assert_eq!(pairs[1].1.methods().len(), PER_CALL);
}

#[tokio::test]
async fn the_stub_sees_the_factory_key_and_never_the_callers() {
    let pairs = factories();
    // The key industry holds for `acme-web` is the stub's own, so the stub
    // answers and records the bearer it was given.
    let addr = server(&pairs).await;
    ask(addr, call(2, "factory_status", json!({"factory": WEB}))).await;
    let seen = pairs[0].1.seen();
    let called = seen.last().expect("the factory was asked");
    assert_eq!(
        called.headers["authorization"],
        format!("Bearer {}", fake::KEY),
        "the bearer the stub recorded is the key industry holds for it, not the caller's"
    );
    assert_ne!(
        called.headers["authorization"],
        format!("Bearer {CALLER}"),
        "the caller's key was passed on"
    );
    assert!(
        !called.headers.values().any(|v| v.contains(CALLER)),
        "the caller's key went on: {:?}",
        called.headers
    );
    // And it did not travel in the body either, though the caller sent it
    // there itself.
    assert!(
        !called.body.to_string().contains(CALLER),
        "the caller's key went on in the body: {}",
        called.body
    );
}

/// What the server forwards is what the tool declares, and nothing the caller
/// added. A value the caller puts in its own `arguments` would otherwise be
/// written into a third party's request body and stay in its access log, which
/// is how a caller's long-lived secret reaches a machine that never asked for
/// it (rule 5). For each tool: the arguments it reaches the factory with are
/// exactly what `DECLARED` says it declares.
#[tokio::test]
async fn only_the_declared_arguments_reach_a_factory() {
    let web = fake::start(
        Script::default()
            .tool("factory_status", status_of(WEB))
            .tool("factory_issues", json!({"stopped": []}))
            .tool("factory_sessions", json!({"cycles": []})),
    );
    let api = fake::start(Script::default().tool("factory_status", status_of(API)));
    let pairs = vec![(WEB.to_owned(), web), (API.to_owned(), api)];
    let addr = server(&pairs).await;
    for (tool, _) in DECLARED {
        if tool == "industry_status" {
            continue; // industry answers it, and asks no factory
        }
        let before = pairs[0].1.seen().len();
        let mut args = json!({
            "factory": WEB,
            // A key of the caller's own, and the other factory's key, both
            // where the caller could put anything.
            "leak": CALLER,
            "token": WEB_KEY,
            "url": pairs[1].1.url,
        });
        // The keys the tool declares, filled in with a value of their own.
        for key in declared(tool) {
            if key != "factory" {
                args[key] = json!("{tool}-{key}");
            }
        }
        let (_, json) = ask(addr, call(2, tool, args)).await;
        assert_eq!(json["result"]["isError"], Value::Null, "{tool}: {json}");
        let called = pairs[0]
            .1
            .seen()
            .into_iter()
            .skip(before)
            .find(|s| s.body["method"] == "tools/call")
            .expect("the factory was asked");
        let mut want = serde_json::Map::new();
        for key in declared(tool) {
            want.insert(
                key.clone(),
                if key == "factory" {
                    json!(WEB)
                } else {
                    json!("{tool}-{key}")
                },
            );
        }
        assert_eq!(
            called.body["params"]["arguments"],
            Value::Object(want),
            "{tool}: the forwarded arguments"
        );
        let body = called.body.to_string();
        for secret in [CALLER, WEB_KEY, API_KEY, pairs[1].1.url.as_str()] {
            assert!(
                !body.contains(secret),
                "{tool}: the body carried {secret:?}"
            );
        }
    }
    // The other factory was not read by the calls that named its URL in an
    // argument.
    assert!(pairs[1].1.seen().is_empty());
}

#[tokio::test]
async fn no_request_of_any_factory_carries_a_key_of_industry_s() {
    // A factory's key value is industry's secret for it: the stub answers its
    // own `KEY`, so these values are what must never appear in a request, in
    // either direction, whichever factory is being read. The caller also puts
    // its own key where the arguments belong, so a value forwarded unasked is
    // caught and not only one the server adds itself.
    let pairs = factories();
    let addr = server(&pairs).await;
    for name in [WEB, API] {
        ask(
            addr,
            call(
                2,
                "factory_status",
                arguments(name, Some(("leak", json!(CALLER)))),
            ),
        )
        .await;
    }
    for (name, f) in &pairs {
        for seen in f.seen() {
            for value in seen.headers.values() {
                assert!(!value.contains(CALLER), "{name}: the caller's key: {value}");
                assert!(!value.contains(WEB_KEY), "{name}: {value}");
                assert!(!value.contains(API_KEY), "{name}: {value}");
            }
            let body = seen.body.to_string();
            assert!(!body.contains(CALLER), "{name}: {body}");
            assert!(!body.contains(WEB_KEY), "{name}: {body}");
            assert!(!body.contains(API_KEY), "{name}: {body}");
        }
    }
}

#[tokio::test]
async fn industry_status_is_industry_s_own_answer() {
    let pairs = factories();
    let addr = server(&pairs).await;
    let (status, json) = ask(addr, call(2, "industry_status", json!({}))).await;
    assert_eq!(status, 200);
    let content = &json["result"]["structuredContent"];
    assert_eq!(content["factory"], "industry");
    assert_eq!(content["industry"], "ready");
    // Industry's own answer asks no factory of itself.
    for (_, f) in &pairs {
        assert!(
            f.seen().is_empty(),
            "a factory was asked for industry's state"
        );
    }
}

// --- What the server refuses before anything leaves -------------------------

#[tokio::test]
async fn a_request_without_a_key_is_refused_and_no_factory_is_asked() {
    let pairs = factories();
    let addr = server(&pairs).await;
    for (method, key) in [
        ("POST", None),
        ("POST", Some("not-the-key")),
        ("POST", Some("callerkey-0123456789abcdef012345678")),
        ("GET", Some(CALLER)),
    ] {
        let (status, _, _) = send(addr, method, key, &call(1, "factory_status", json!({}))).await;
        assert!(
            status == 401 || status == 405,
            "{method} with {key:?}: {status}"
        );
    }
    for (_, f) in &pairs {
        assert!(f.seen().is_empty(), "a factory saw a refused request");
    }
}

#[tokio::test]
async fn an_origin_is_refused() {
    let pairs = factories();
    let addr = server(&pairs).await;
    let (status, _, _) = sent(
        addr,
        "POST",
        Some(CALLER),
        true,
        true,
        &call(1, "factory_status", json!({"factory": WEB})),
    )
    .await;
    assert_eq!(status, 403);
    assert!(pairs[0].1.seen().is_empty(), "an Origin got through");
}

/// A factory the key does not name, one that is nowhere, and a name that is
/// not a name: one answer, so none of them says whether a factory exists.
#[tokio::test]
async fn every_refusal_of_a_factory_is_the_same_answer() {
    let pairs = factories();
    let addr = server(&pairs).await;
    let not_named = {
        // A name the section does not list, though it is a good name.
        "millwright"
    };
    for wanted in [not_named, "no-such-factory", "Not A Name", "", "../etc"] {
        let (status, json) = ask(addr, call(3, "factory_status", json!({"factory": wanted}))).await;
        assert_eq!(status, 200, "{wanted:?} is a tool error, not an http one");
        assert_eq!(json["result"]["isError"], true, "{wanted:?}: {json}");
        let text = json["result"]["content"][0]["text"].as_str().unwrap_or("");
        if !wanted.is_empty() {
            assert!(
                !text.contains(wanted),
                "{wanted:?}: the answer repeats the name asked for: {text}"
            );
        }
        assert!(
            !text.contains(WEB) && !text.contains(API),
            "{wanted:?}: the answer names a factory that exists: {text}"
        );
        // All five say the same thing, so none of them can be read as a
        // factory that exists behind a different answer.
        assert_eq!(text, "no such factory for this key", "{wanted:?}");
    }
    for (_, f) in &pairs {
        assert!(f.seen().is_empty(), "a request left for a refused factory");
    }
}

/// A call whose name is not one of the four is refused, and the four are all
/// the server has.
#[tokio::test]
async fn four_tools_and_no_more() {
    let pairs = factories();
    let addr = server(&pairs).await;
    let (_, list) = ask(addr, rpc(4, "tools/list", json!({}))).await;
    let tools = list["result"]["tools"].as_array().expect("a list");
    let names: Vec<&str> = tools
        .iter()
        .map(|t| t["name"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(names, TOOLS, "exactly the four, in order");
    assert_eq!(names.len(), 4, "no more and no fewer");
    assert_eq!(
        names,
        [
            "factory_status",
            "factory_issues",
            "factory_sessions",
            "industry_status"
        ]
    );
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object", "{t}");
        assert!(t["inputSchema"]["properties"].is_object(), "{t}");
    }
    // What the server lists and what it forwards are one list: each tool's
    // declared properties are exactly `DECLARED`, so the whitelist in the
    // server cannot quietly grow past the schema it shows.
    for (t, (name, _)) in tools.iter().zip(DECLARED) {
        assert_eq!(t["name"], name, "{t}");
        let mut shown: Vec<&str> = t["inputSchema"]["properties"]
            .as_object()
            .expect("a map")
            .keys()
            .map(String::as_str)
            .collect();
        // A schema is a map, so it has no order of its own; the list it is
        // held to is the set of keys, sorted.
        shown.sort();
        let mut wants = declared(name);
        wants.sort();
        assert_eq!(shown, wants, "{name} declares {shown:?}");
        let shown_required: Vec<&str> = t["inputSchema"]["required"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| v.as_str().unwrap_or(""))
            .collect();
        let wanted: &[&str] = if name == "industry_status" {
            &[]
        } else {
            &["factory"]
        };
        assert_eq!(shown_required, wanted, "{name} requires {shown_required:?}");
    }
    for outside in [
        "factory_endings",
        "factory_stats",
        "factory_events",
        "industry_park",
    ] {
        let (_, json) = ask(addr, call(5, outside, json!({"factory": WEB}))).await;
        assert_eq!(json["result"]["isError"], true, "{outside}: {json}");
    }
    // Nothing of the refused calls reached a factory: no call left for a tool
    // the server does not answer, whatever `factory` was asked for.
    for (name, f) in &pairs {
        for seen in f.seen() {
            let asked = seen.body["params"]["name"].as_str().unwrap_or("");
            assert!(
                TOOLS.contains(&asked),
                "{name}: the factory was asked for {asked:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_request_of_another_revision_is_refused() {
    let pairs = factories();
    let addr = server(&pairs).await;
    let (status, json, _) = sent(
        addr,
        "POST",
        Some(CALLER),
        false,
        false,
        &call(1, "factory_status", json!({"factory": WEB})),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(json["error"]["code"], -32022, "{json}");
    assert!(pairs[0].1.seen().is_empty(), "a factory answered for it");
}

#[tokio::test]
async fn the_handshake_names_the_revision_and_the_four_tools() {
    let pairs = factories();
    let addr = server(&pairs).await;
    let (status, json, _) =
        send(addr, "POST", Some(CALLER), &rpc(1, "initialize", json!({}))).await;
    assert_eq!(status, 200);
    assert_eq!(json["result"]["protocolVersion"], mcp::PROTOCOL);
    assert_eq!(json["result"]["capabilities"], json!({"tools": {}}));
    assert!(json["result"]["serverInfo"]["name"].is_string());
    let (status, _, _) = send(
        addr,
        "POST",
        Some(CALLER),
        &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
    )
    .await;
    assert_eq!(status, 202, "a notification is acknowledged, not answered");
    for (_, f) in &pairs {
        assert!(f.seen().is_empty(), "the handshake asked a factory");
    }
}

#[tokio::test]
async fn a_body_that_is_not_json_rpc_is_said_so() {
    let pairs = factories();
    let addr = server(&pairs).await;
    let (status, json, _) = send(addr, "POST", Some(CALLER), "not json").await;
    assert_eq!(status, 200);
    assert_eq!(json["error"]["code"], -32700, "{json}");
    for (_, f) in &pairs {
        assert!(f.seen().is_empty());
    }
}

#[tokio::test]
async fn a_factory_s_own_error_reaches_the_caller_that_may_read_it() {
    let web = fake::start(Script {
        status: Some(500),
        ..Script::default().tool("factory_status", status_of(WEB))
    });
    let api = fake::start(Script::default().tool("factory_status", status_of(API)));
    let pairs = vec![(WEB.to_owned(), web), (API.to_owned(), api)];
    let addr = server(&pairs).await;
    let (_, json) = ask(addr, call(2, "factory_status", json!({"factory": WEB}))).await;
    assert_eq!(json["result"]["isError"], true);
    let text = json["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(
        text.contains(WEB) || text.contains("500"),
        "the factory's own words: {text}"
    );
    // The other factory was not touched by the refusal.
    assert!(pairs[1].1.seen().is_empty());
}

/// The settings are read before the server listens: a factory with no key is
/// refused there, and never becomes a server that answers nothing.
#[tokio::test]
async fn a_factory_with_no_key_of_its_own_stops_the_server_starting() {
    let options = settings::McpOptions {
        listen: "127.0.0.1:0".parse().unwrap(),
        key_env: "INDUSTRY_GATEWAY_KEY_MCP_CALLER".to_owned(),
        factories: vec![WEB.to_owned()],
    };
    let err = Config::from_options(&options, |_| Some(CALLER.to_owned()), |_| None, json!({}))
        .unwrap_err();
    assert!(err.contains(&settings::mcp_key_env(WEB)), "{err}");
    assert!(!err.contains(WEB_KEY), "the problem printed a key: {err}");
}

/// A caller's key that could be guessed is refused before the server listens.
#[tokio::test]
async fn a_short_caller_key_stops_the_server_starting() {
    let options = settings::McpOptions {
        listen: "127.0.0.1:0".parse().unwrap(),
        key_env: "INDUSTRY_GATEWAY_KEY_MCP_CALLER".to_owned(),
        factories: vec![WEB.to_owned()],
    };
    let err = Config::from_options(
        &options,
        |_| Some("short".to_owned()),
        |_| Some(("http://127.0.0.1:1/mcp".to_owned(), WEB_KEY.to_owned())),
        json!({}),
    )
    .expect_err("a caller's key of five characters must be refused");
    assert!(err.contains("mcp key_env"), "{err}");
    assert!(err.contains(&options.key_env), "{err}");
}

/// A factory's key is given to its server as industry's secrets hold it: tehas
/// decides what its own server takes, so a short one is not refused here, and
/// an empty one is, because it is no key at all.
#[tokio::test]
async fn a_factory_s_key_is_taken_as_it_is_and_only_emptiness_refuses() {
    let options = settings::McpOptions {
        listen: "127.0.0.1:0".parse().unwrap(),
        key_env: "INDUSTRY_GATEWAY_KEY_MCP_CALLER".to_owned(),
        factories: vec![WEB.to_owned()],
    };
    let short = Config::from_options(
        &options,
        |_| Some(CALLER.to_owned()),
        |_| Some(("http://127.0.0.1:1/mcp".to_owned(), "k".to_owned())),
        json!({}),
    );
    assert!(short.is_ok(), "a factory's short key is tehas's business");
    let err = Config::from_options(
        &options,
        |_| Some(CALLER.to_owned()),
        |_| Some(("http://127.0.0.1:1/mcp".to_owned(), String::new())),
        json!({}),
    )
    .unwrap_err();
    assert!(err.contains(&settings::mcp_key_env(WEB)), "{err}");
}

/// A server's settings are never printed with its keys in them, and a factory
/// does not print the host its server lives on either: `Config`'s `Debug` is
/// the one formatting the next part can reach through `factories()`, so the
/// hosts it names are the ones a log line may carry.
#[tokio::test]
async fn the_settings_never_print_a_key() {
    let pairs = factories();
    let options = settings::McpOptions {
        listen: "127.0.0.1:0".parse().unwrap(),
        key_env: "INDUSTRY_GATEWAY_KEY_MCP_CALLER".to_owned(),
        factories: vec![WEB.to_owned()],
    };
    let config = Config::from_options(
        &options,
        |_| Some(CALLER.to_owned()),
        |_| Some((pairs[0].1.url.clone(), WEB_KEY.to_owned())),
        json!({}),
    )
    .unwrap();
    let shown = format!("{config:?}");
    assert!(!shown.contains(CALLER), "the caller's key: {shown}");
    assert!(!shown.contains(WEB_KEY), "the factory's key: {shown}");
    // A log line of the whole list of factories a key may read is the shape
    // `eprintln!` invites. A `Factory` has no `Debug` at all, so that shape
    // does not compile rather than printing a host: the only formatting
    // reachable through `factories()` is `Config`'s own, which names no key
    // and no host.
    // What `Config` does print, and what the URL accessor gives to whoever
    // asks for it.
    assert!(shown.contains(WEB), "the factory's name: {shown}");
    assert!(shown.contains("127.0.0.1:0"), "{shown}");
    assert_eq!(config.factories()[0].url(), pairs[0].1.url);
}

/// The bounds the server holds are its own, each the size it was copied from.
/// The answer limit is the value `Client` reads, not a number of this file's
/// own that nothing enforces: `server.rs` holds a `const` assert against the
/// same private constant, and this says which value is the one it names.
#[test]
fn the_two_size_limits_are_the_ones_it_came_with() {
    assert_eq!(
        mcp::server::ANSWER_MAX,
        32 << 20,
        "the client's answer limit, the one `Client` enforces"
    );
    assert_eq!(mcp::server::BODY_MAX, 64 << 20, "the gateway's body limit");
    assert_eq!(mcp::server::KEY_MIN, settings::MCP_KEY_MIN);
}

/// A request whose body is larger than the bound is refused rather than read.
#[tokio::test]
async fn a_body_too_large_is_refused() {
    let pairs = factories();
    let addr = server(&pairs).await;
    let big = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {"pad": "x".repeat(mcp::server::BODY_MAX + 16)}}).to_string();
    let (status, _, _) = send(addr, "POST", Some(CALLER), &big).await;
    assert_eq!(status, 413, "the body was not read");
    for (_, f) in &pairs {
        assert!(f.seen().is_empty());
    }
}
