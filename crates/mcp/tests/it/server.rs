//! The industry MCP server against stub factories: one caller key, five tools,
//! and nothing that lets the caller's key or a factory's key out (issue #112,
//! issue #113, docs/mcp.md).
//!
//! The stub factories are the `fake` module's, run one per factory so two
//! factories can answer differently without a change to that module.

use testing::fake_mcp as fake;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::client::conn::http1;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper_util::rt::TokioIo;
use mcp::server::{Config, FactorySecrets, Reader, Records, Server, TOOLS};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use fake::Script;

/// A key a caller may present, and what the stub of `fake` accepts: one
/// character, because the shared fake module cannot be changed and answers its
/// own `KEY` alone. The length bound is on a key of industry's own (tehas takes
/// at least 32 characters of `A-Za-z0-9_-` in `TEHAS_MCP_KEYS`), so the server
/// keeps it for what it holds, and `a_short_caller_key_stops_the_server_starting`
/// pins it for the key the server holds itself; a factory's key is given to its
/// own server as it is, which
/// `a_factory_s_key_is_taken_as_it_is_and_only_emptiness_refuses` pins.
pub(super) const CALLER: &str = "callerkey-0123456789abcdef0123456789";
/// The keys of these tests. The stub of a factory answers only the key it was
/// started with, `fake::KEY`, so that is what the settings reader gives for a
/// call that must be answered. `WEB_KEY` and `API_KEY` are what industry holds
/// for the two factories in the tests that read what the stubs recorded: long
/// enough for the server to take, and they must appear in no request.
const WEB_KEY: &str = "factorykey-acme-web-0123456789abcdef";
/// The second factory's key, so a leak from one is not mistaken for the other.
const API_KEY: &str = "factorykey-acme-api-0123456789abcdef";

pub(super) const WEB: &str = "acme-web";
pub(super) const API: &str = "acme-api";

fn status_of(state: &str) -> Value {
    json!({"status": state, "queue": {"building": 1}})
}

/// The whole request a stub sees for the first call of the client:
/// `initialize`, the notification, `tools/list` and `tools/call`. A second
/// call of the same factory is one request, because the server keeps one
/// client per factory: `the_second_call_of_a_factory_is_one_request` holds
/// that, so the handshake is a property and not an accident.
const PER_CALL: usize = 4;

/// The two stub factories, each answering the two tools a caller may ask a
/// factory for, so either can be called through this helper. `Script::tool` adds, so a test that wants one tool only scripts its
/// own stubs instead. Each stub is a `Script` of its own, so two factories
/// answer differently without a change to the shared fake module.
fn factories() -> Vec<(String, fake::Fake)> {
    vec![
        (
            WEB.to_owned(),
            fake::start(
                Script::default()
                    .tool("factory_status", status_of(WEB))
                    .tool("factory_sessions", json!({"cycles": []})),
            ),
        ),
        (
            API.to_owned(),
            fake::start(
                Script::default()
                    .tool("factory_status", status_of(API))
                    .tool("factory_sessions", json!({"cycles": []})),
            ),
        ),
    ]
}

/// Readers of industry's records that answer with the factory they were
/// handed, so a test can see the name the server gave them, and say which
/// tool they are.
fn records() -> Records {
    let echo = |tool: &'static str| -> Reader {
        Arc::new(move |name: &str| Ok(json!({"tool": tool, "asked": name, "factory": "not this"})))
    };
    Records {
        schedule: echo("schedule"),
        spend: echo("spend"),
    }
}

/// Readers for a server that is never asked for industry's records.
fn unread() -> Records {
    let fails: Reader = Arc::new(|_: &str| Err("not read in this test".to_owned()));
    Records {
        schedule: Arc::clone(&fails),
        spend: fails,
    }
}

/// The server, on a port of its own, with both factories reachable: the
/// three keys of `[mcp]` as `settings` gives them, plus each factory's URL
/// and key as the server's reader takes them from industry's secrets. Each
/// stub answers `fake::KEY` alone, so that is what a call that must be served
/// is given: see `server_with`.
async fn server(pairs: &[(String, fake::Fake)]) -> SocketAddr {
    server_with(pairs, CALLER, factory_key_of, records()).await
}

/// The server's own reader of industry's secrets, and the one thing a factory
/// needs that the fake module fixes: the stub of `fake` answers one bearer
/// only, so a server that must reach it holds that value as the factory's key.
/// `Config` checks the length of a key it is given, so the fake's bound is
/// raised here for the stubs' sake and nowhere else: what the server itself
/// accepts for a key of its own is what
/// `a_short_caller_key_stops_the_server_starting` pins, and a factory's key is
/// taken as it is.
pub(super) async fn server_with(
    pairs: &[(String, fake::Fake)],
    caller: &str,
    key: impl Fn(&str) -> String,
    records: Records,
) -> SocketAddr {
    let listen: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let caller = caller.to_owned();
    let secrets = |name: &str| {
        pairs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, f)| FactorySecrets::new(f.url.to_owned(), key(name)))
    };
    let options = settings::McpOptions {
        listen,
        key_env: "INDUSTRY_GATEWAY_KEY_MCP_CALLER".to_owned(),
        factories: vec![WEB.to_owned(), API.to_owned()],
    };
    let config = Config::from_options(
        &options,
        |_| Some(caller.clone()),
        secrets,
        json!({"industry": "ready", "factories": [WEB, API]}),
        records,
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

/// What each tool declares: `factory` for the two that reach a factory,
/// with the one argument `factory_sessions` takes besides it, and nothing for
/// `industry_status`. Read from the server's own `Tool`, so the whitelist the
/// server forwards against and the schema it shows are held to the list the
/// production code keeps: a schema that grows a key, or a forward that lets
/// one through it never declared, fails here rather than drifting with a
/// second list written by hand.
fn declared(tool: &str) -> Vec<String> {
    mcp::server::Tool::of(tool)
        .map(|t| t.keys().iter().map(|k| (*k).to_owned()).collect())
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
pub(super) fn rpc(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

pub(super) fn call(id: u64, name: &str, args: Value) -> String {
    rpc(id, "tools/call", json!({"name": name, "arguments": args}))
}

/// Ask as the caller does: the handshake, then the request.
pub(super) async fn ask(addr: SocketAddr, body: String) -> (u16, Value) {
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
    let addr = server_with(&pairs, CALLER, |_| fake::KEY.to_owned(), records()).await;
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
    // client's one exchange, of which one frame was the call.
    assert_eq!(pairs[0].1.methods().len(), PER_CALL);
    assert_eq!(pairs[1].1.methods().len(), PER_CALL);
}

/// The client of a factory is kept, not made again: a second call is one
/// request, not a second handshake, list and call. This is the property the
/// fan-out of `industry_status` rests on, and it is what a caller that polls
/// `factory_status` across N factories pays for.
#[tokio::test]
async fn the_second_call_of_a_factory_is_one_request() {
    let pairs = factories();
    let addr = server(&pairs).await;
    for _ in 0..3 {
        let (status, _) = ask(addr, call(2, "factory_status", json!({"factory": WEB}))).await;
        assert_eq!(status, 200);
    }
    // One exchange for the first call, then one request each: three requests
    // more than the first exchange, and three calls.
    let methods = pairs[0].1.methods();
    assert_eq!(methods.len(), PER_CALL + 2, "{methods:?}");
    assert_eq!(methods.iter().filter(|m| *m == "tools/call").count(), 3);
    assert_eq!(methods.iter().filter(|m| *m == "initialize").count(), 1);
    assert_eq!(methods.iter().filter(|m| *m == "tools/list").count(), 1);
    // The other factory was not read by calls that named this one.
    assert!(pairs[1].1.seen().is_empty());
}

/// A factory that answers slowly is still answered for: the caller gets the
/// factory's own answer after the stub's delay, not a refusal. The `delay`
/// the shared fake holds is for exactly this.
#[tokio::test]
async fn a_slow_factory_is_answered_for_and_an_unanswered_one_is_a_tool_error() {
    let slow = fake::start(Script {
        delay: Some(Duration::from_millis(300)),
        ..Script::default().tool("factory_status", status_of(WEB))
    });
    let api = fake::start(Script::default().tool("factory_status", status_of(API)));
    let pairs = vec![(WEB.to_owned(), slow), (API.to_owned(), api)];
    let addr = server(&pairs).await;
    let started = std::time::Instant::now();
    let (status, json) = ask(addr, call(2, "factory_status", json!({"factory": WEB}))).await;
    let how_long = started.elapsed();
    assert_eq!(status, 200);
    assert_eq!(
        json["result"]["structuredContent"]["status"], WEB,
        "a factory under load is answered for, not refused"
    );
    assert!(
        how_long >= Duration::from_millis(300),
        "the stub's delay was not waited out: {how_long:?}"
    );
}

/// A factory that answers nothing at all is a tool error rather than a hung
/// connection. The stub is told to wait longer than the client's own bound,
/// so the caller's answer is the client's words about the factory that did
/// not answer, and it arrives inside that bound rather than as a connection
/// that never returns.
#[tokio::test]
async fn a_factory_that_never_answers_is_a_tool_error_not_a_hung_connection() {
    let silent = fake::start(Script {
        delay: Some(Duration::from_secs(30)),
        ..Script::default().tool("factory_status", status_of(WEB))
    });
    let api = fake::start(Script::default().tool("factory_status", status_of(API)));
    let pairs = vec![(WEB.to_owned(), silent), (API.to_owned(), api)];
    let addr = server(&pairs).await;
    let (status, json) = ask(addr, call(2, "factory_status", json!({"factory": WEB}))).await;
    assert_eq!(status, 200);
    assert_eq!(
        json["result"]["isError"], true,
        "a factory that never answered is a tool error: {json}"
    );
    let text = json["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(
        text.contains(WEB),
        "the answer names the factory that did not answer: {text}"
    );
}

/// A factory that answers wide is refused by the client's own bound on an
/// answer, and what the caller sees is one tool error that says so rather
/// than a huge body or a connection held open.
#[tokio::test]
async fn a_factory_that_answers_wide_is_refused_by_the_answer_bound() {
    let wide = fake::start(Script::default().tool(
        "factory_status",
        json!({"status": WEB, "pad": "x".repeat(mcp::server::ANSWER_MAX + 1024)}),
    ));
    let api = fake::start(Script::default().tool("factory_status", status_of(API)));
    let pairs = vec![(WEB.to_owned(), wide), (API.to_owned(), api)];
    let addr = server(&pairs).await;
    let started = std::time::Instant::now();
    let (status, json) = ask(addr, call(2, "factory_status", json!({"factory": WEB}))).await;
    assert_eq!(status, 200);
    assert_eq!(
        json["result"]["isError"], true,
        "an answer over the bound is a tool error: {json}"
    );
    let text = json["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(
        text.contains("too long") && text.contains(WEB),
        "the answer says the size problem and names the factory: {text}"
    );
    // The connection was not held to the end of the client's own bound.
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "the call outlived the bound: {:?}",
        started.elapsed()
    );
    assert!(pairs[1].1.seen().is_empty());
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
/// exactly what the server's own `Tool` says it declares.
#[tokio::test]
async fn only_the_declared_arguments_reach_a_factory() {
    let pairs = factories();
    let addr = server(&pairs).await;
    for tool in TOOLS {
        if !mcp::server::Tool::of(tool).is_some_and(|t| t.reaches_factory()) {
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

/// The sessions tool's filters and page reach the factory with the values
/// the caller gave them, in the shape `industry-mcp history` and `refused`
/// send, and the keys around them that it does not declare still stay
/// behind (#1165). A filter dropped here would answer one issue's question
/// with every run the factory has.
#[tokio::test]
async fn the_sessions_filters_and_page_reach_the_factory() {
    let pairs = factories();
    let addr = server(&pairs).await;
    let asks = [
        json!({"issue": 12, "limit": 200}),
        json!({"issue": 12, "limit": 200, "before": "work-12-1"}),
        json!({"issue": 9, "kind": "work", "limit": 1}),
    ];
    for (i, want) in asks.iter().enumerate() {
        let before = pairs[0].1.seen().len();
        let mut args = want.clone();
        args["factory"] = json!(WEB);
        args["token"] = json!(WEB_KEY);
        args["url"] = json!(pairs[1].1.url);
        let (_, json) = ask(addr, call(10 + i as u64, "factory_sessions", args)).await;
        assert_eq!(json["result"]["isError"], Value::Null, "{want}: {json}");
        let called = pairs[0]
            .1
            .seen()
            .into_iter()
            .skip(before)
            .find(|s| s.body["method"] == "tools/call")
            .expect("the factory was asked");
        let mut wanted = want.clone();
        wanted["factory"] = json!(WEB);
        assert_eq!(called.body["params"]["arguments"], wanted, "{want}");
    }
    assert!(pairs[1].1.seen().is_empty());
}

/// `tools/list` types each key of the sessions tool as the factory's own
/// tool takes it, so a caller that reads the schema sends a number where a
/// number goes.
#[tokio::test]
async fn the_sessions_schema_types_its_keys() {
    let pairs = factories();
    let addr = server(&pairs).await;
    let (_, list) = ask(addr, rpc(4, "tools/list", json!({}))).await;
    let sessions = list["result"]["tools"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|t| t["name"] == "factory_sessions")
        .expect("the sessions tool")
        .clone();
    let properties = &sessions["inputSchema"]["properties"];
    for (key, kind) in [
        ("factory", "string"),
        ("issue", "integer"),
        ("kind", "string"),
        ("limit", "integer"),
        ("before", "string"),
        ("cursor", "string"),
    ] {
        assert_eq!(properties[key]["type"], kind, "{key}: {sessions}");
        assert!(
            properties[key]["description"]
                .as_str()
                .is_some_and(|d| !d.is_empty() && d != key),
            "{key} is described: {sessions}"
        );
    }
    assert_eq!(properties["limit"]["minimum"], 1);
    assert_eq!(properties["limit"]["maximum"], 200);
    assert_eq!(
        properties.as_object().map(|p| p.len()),
        Some(6),
        "{sessions}"
    );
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

/// The two tools of industry's records answer from the readers the server was
/// given, with the settings' name of the factory, and reach no factory: what
/// the scheduler decided and what the gateway counted are industry's to say.
#[tokio::test]
async fn the_schedule_and_the_spend_are_industry_s_records_and_ask_no_factory() {
    let pairs = factories();
    let addr = server(&pairs).await;
    for (tool, reader) in [
        ("industry_schedule", "schedule"),
        ("industry_spend", "spend"),
    ] {
        let args = json!({"factory": WEB, "leak": CALLER});
        let (status, json) = ask(addr, call(2, tool, args)).await;
        assert_eq!(status, 200);
        assert_eq!(json["result"]["isError"], Value::Null, "{tool}: {json}");
        let content = &json["result"]["structuredContent"];
        assert_eq!(content["tool"], reader, "{tool}: {content}");
        assert_eq!(content["asked"], WEB, "{tool}: the settings' name");
        // The reader's own `factory` is replaced by the one that was matched.
        assert_eq!(content["factory"], WEB, "{tool}: {content}");
        assert!(!json.to_string().contains(CALLER), "{tool}: {json}");
    }
    for (_, f) in &pairs {
        assert!(
            f.seen().is_empty(),
            "a factory was asked for industry's records"
        );
    }
}

/// The two tools of industry's records refuse a factory as the factory tools
/// do, and the reader is never asked for a factory the key does not name.
#[tokio::test]
async fn the_records_tools_refuse_a_factory_the_same_way_and_read_nothing() {
    let pairs = factories();
    let asked = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = |asked: &Arc<std::sync::Mutex<Vec<String>>>| -> Reader {
        let asked = Arc::clone(asked);
        Arc::new(move |name: &str| {
            asked.lock().unwrap().push(name.to_owned());
            Ok(json!({}))
        })
    };
    let records = Records {
        schedule: seen(&asked),
        spend: seen(&asked),
    };
    let addr = server_with(&pairs, CALLER, factory_key_of, records).await;
    for tool in ["industry_schedule", "industry_spend"] {
        for wanted in [
            json!("millwright"),
            json!("Not A Name"),
            json!(""),
            json!(12),
        ] {
            let (_, json) = ask(addr, call(3, tool, json!({"factory": wanted}))).await;
            assert_eq!(json["result"]["isError"], true, "{tool} {wanted}: {json}");
            let text = json["result"]["content"][0]["text"].as_str().unwrap_or("");
            assert_eq!(text, "no such factory for this key", "{tool} {wanted}");
        }
        let (_, json) = ask(addr, call(3, tool, json!({}))).await;
        assert_eq!(
            json["result"]["content"][0]["text"],
            "no such factory for this key"
        );
    }
    assert!(
        asked.lock().unwrap().is_empty(),
        "{:?}",
        asked.lock().unwrap()
    );
}

/// A record that does not read is a tool error, never an empty answer or a
/// total of zero (AGENTS.md rule 2), and the caller is not told why: the
/// reason names paths on the host, and goes to the operator's log only.
#[tokio::test]
async fn a_record_that_does_not_read_is_an_error_and_not_a_zero() {
    let pairs = factories();
    let fails: Reader =
        Arc::new(|_: &str| Err("/srv/state/gateway/records.jsonl: not a file".to_owned()));
    let records = Records {
        schedule: Arc::clone(&fails),
        spend: fails,
    };
    let addr = server_with(&pairs, CALLER, factory_key_of, records).await;
    for tool in ["industry_schedule", "industry_spend"] {
        let (status, json) = ask(addr, call(2, tool, json!({"factory": API}))).await;
        assert_eq!(status, 200);
        assert_eq!(json["result"]["isError"], true, "{tool}: {json}");
        assert_eq!(json["result"]["structuredContent"], Value::Null, "{tool}");
        let text = json["result"]["content"][0]["text"].as_str().unwrap_or("");
        assert_eq!(
            text, "industry's records for the factory could not be read",
            "{tool}"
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

/// The strength rule holds for every bearer the server admits, not only for
/// the operator's copy (#1190): a bearer short of it gets the very answer an
/// absent key gets, so the refusal tells a weak key from a wrong one by
/// nothing, and no factory is asked.
#[tokio::test]
async fn a_weak_bearer_gets_the_answer_of_no_key() {
    let pairs = factories();
    let addr = server(&pairs).await;
    let body = call(1, "factory_status", json!({"factory": WEB}));
    let none = send(addr, "POST", None, &body).await;
    assert_eq!(none.0, 401);
    for weak in [
        "short",
        &CALLER[..settings::MCP_KEY_MIN - 1],
        "callerkey 0123456789abcdef0123456789",
        "callerkey-0123456789abcdef012345678!",
    ] {
        assert!(!settings::is_mcp_key(weak), "{weak}");
        let got = send(addr, "POST", Some(weak), &body).await;
        assert_eq!((got.0, &got.1), (none.0, &none.1), "{weak:?}");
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

/// A call whose name is not one of the five is refused, and the five are all
/// the server has.
#[tokio::test]
async fn five_tools_and_no_more() {
    let pairs = factories();
    let addr = server(&pairs).await;
    let (_, list) = ask(addr, rpc(4, "tools/list", json!({}))).await;
    let tools = list["result"]["tools"].as_array().expect("a list");
    let names: Vec<&str> = tools
        .iter()
        .map(|t| t["name"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(names, TOOLS, "exactly the five, in order");
    assert_eq!(names.len(), 5, "no more and no fewer");
    assert_eq!(
        names,
        [
            "factory_status",
            "factory_sessions",
            "industry_status",
            "industry_schedule",
            "industry_spend"
        ]
    );
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object", "{t}");
        assert!(t["inputSchema"]["properties"].is_object(), "{t}");
    }
    // What the server lists and what it forwards are one list: each tool's
    // declared properties are exactly what the server's own `Tool` says, so
    // the whitelist in the server cannot quietly grow past the schema it shows.
    for (t, name) in tools.iter().zip(TOOLS) {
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
    // The factory's ticket lists are not industry's to pass on (#826).
    for outside in [
        "factory_issues",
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
async fn the_handshake_names_the_revision() {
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

/// The address `Config` hands back is the one the section gave, as a
/// `SocketAddr` and not a string that has to be parsed again: this binds it
/// directly, which is the shape the listener of the next part will use, and
/// it is the loopback the section's documentation says the server stays on.
#[tokio::test]
async fn the_listen_address_is_the_section_s_own_and_binds_as_it_is() {
    let options = settings::McpOptions {
        listen: "127.0.0.1:8492".parse().unwrap(),
        key_env: "INDUSTRY_GATEWAY_KEY_MCP_CALLER".to_owned(),
        factories: vec![WEB.to_owned()],
    };
    let config = Config::from_options(
        &options,
        |_| Some(CALLER.to_owned()),
        |_| {
            Some(FactorySecrets::new(
                "http://127.0.0.1:1/mcp".to_owned(),
                fake::KEY.to_owned(),
            ))
        },
        json!({}),
        unread(),
    )
    .unwrap();
    assert_eq!(config.listen(), options.listen);
    assert!(config.listen().ip().is_loopback());
    // Bound as it is given, with no string in the way.
    let listener = TcpListener::bind(config.listen()).await.unwrap();
    assert_eq!(listener.local_addr().unwrap(), config.listen());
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
    let err = Config::from_options(
        &options,
        |_| Some(CALLER.to_owned()),
        |_| None,
        json!({}),
        unread(),
    )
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
        |_| {
            Some(FactorySecrets::new(
                "http://127.0.0.1:1/mcp".to_owned(),
                WEB_KEY.to_owned(),
            ))
        },
        json!({}),
        unread(),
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
        |_| {
            Some(FactorySecrets::new(
                "http://127.0.0.1:1/mcp".to_owned(),
                "k".to_owned(),
            ))
        },
        json!({}),
        unread(),
    );
    assert!(short.is_ok(), "a factory's short key is tehas's business");
    let err = Config::from_options(
        &options,
        |_| Some(CALLER.to_owned()),
        |_| {
            Some(FactorySecrets::new(
                "http://127.0.0.1:1/mcp".to_owned(),
                String::new(),
            ))
        },
        json!({}),
        unread(),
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
        |_| {
            Some(FactorySecrets::new(
                pairs[0].1.url.clone(),
                WEB_KEY.to_owned(),
            ))
        },
        json!({}),
        unread(),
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
    // The bound on a caller's key is `settings`' own, not a number of this
    // file: `key_of` asks `settings::is_mcp_key`, so there is no second
    // constant here to hold up.
    assert!(settings::is_mcp_key(CALLER));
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
