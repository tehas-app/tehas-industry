use testing::fake_mcp as fake;

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use fake::{KEY, Script};
use mcp::{Client, McpError, PROTOCOL, ToolArgs};
use serde_json::json;
use testing::TestDir;

// The two bounds are the crate's own policy, so it does not export them; the
// tests name them here, and `the_two_bounds_stay_apart` in the crate's unit
// tests is what says these two lines still describe the client.
const TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// The room a timing assertion allows a machine that is busy with something
/// else: enough that a slow box fails a bound late rather than passing it by
/// accident, small enough that a bound which never fires still fails.
const SLOP: Duration = Duration::from_secs(3);

fn status_script() -> Script {
    Script::default().tool("factory_status", json!({"status": "pass"}))
}

#[tokio::test]
async fn call_returns_structured_content() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    let v: serde_json::Value = serde_json::from_str(
        &client
            .call_text("factory_status", &ToolArgs::none())
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(v, json!({"status": "pass"}));
    assert_eq!(
        fake.methods(),
        [
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/call"
        ]
    );
    assert_eq!(fake.seen()[0].body["params"]["protocolVersion"], PROTOCOL);
}

#[tokio::test]
async fn sends_bearer_and_no_origin() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap();
    for seen in fake.seen() {
        assert_eq!(seen.headers["authorization"], "Bearer k");
        assert!(!seen.headers.contains_key("origin"), "{seen:?}");
        assert!(seen.headers.contains_key("content-length"), "{seen:?}");
    }
    // The version header comes with every request after initialize, and
    // only then: tehas refuses a later request without it.
    let seen = fake.seen();
    assert!(!seen[0].headers.contains_key("mcp-protocol-version"));
    for s in &seen[1..] {
        assert_eq!(s.headers["mcp-protocol-version"], "2025-11-25", "{s:?}");
    }
}

#[tokio::test]
async fn missing_tool_is_unavailable() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    let err = client
        .call_text("factory_events", &ToolArgs::none())
        .await
        .unwrap_err();
    assert_eq!(err, McpError::Unavailable("factory_events".into()));
    assert!(!fake.methods().contains(&"tools/call".to_owned()));
}

#[tokio::test]
async fn unknown_tool_error_is_unavailable() {
    let fake = fake::start(Script {
        listed_only: vec!["factory_events".into()],
        ..status_script()
    });
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    let err = client
        .call_text("factory_events", &ToolArgs::none())
        .await
        .unwrap_err();
    assert_eq!(err, McpError::Unavailable("factory_events".into()));
}

#[tokio::test]
async fn status_401_is_refused() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, "wrong".to_owned()).unwrap();
    let err = client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap_err();
    assert_eq!(err, McpError::Refused(401));
}

#[tokio::test]
async fn status_405_is_refused() {
    let fake = fake::start(Script {
        status: Some(405),
        ..status_script()
    });
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    let err = client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap_err();
    assert_eq!(err, McpError::Refused(405));
}

#[tokio::test]
async fn keeps_the_session_id() {
    let fake = fake::start(Script {
        session: Some("s-1".into()),
        ..status_script()
    });
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap();
    client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap();
    let seen = fake.seen();
    assert!(!seen[0].headers.contains_key("mcp-session-id"));
    for s in &seen[1..] {
        assert_eq!(s.headers["mcp-session-id"], "s-1");
    }
    // One handshake and one list for both calls.
    assert_eq!(
        fake.methods(),
        [
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/call",
            "tools/call"
        ]
    );
}

const HANDSHAKE: [&str; 3] = ["initialize", "notifications/initialized", "tools/list"];

fn methods(parts: &[&[&str]]) -> Vec<String> {
    parts.concat().iter().map(|m| (*m).to_owned()).collect()
}

#[tokio::test]
async fn sees_a_tool_added_after_the_first_list() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap();
    // The factory is upgraded while the client lives.
    fake.set(status_script().tool("factory_events", json!({"events": []})));
    let v: serde_json::Value = serde_json::from_str(
        &client
            .call_text("factory_events", &ToolArgs::none())
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(v, json!({"events": []}));
    assert_eq!(
        fake.methods(),
        methods(&[&HANDSHAKE, &["tools/call"], &HANDSHAKE, &["tools/call"]])
    );
}

#[tokio::test]
async fn lists_again_only_once_for_a_missing_tool() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap();
    let err = client
        .call_text("factory_events", &ToolArgs::none())
        .await
        .unwrap_err();
    assert_eq!(err, McpError::Unavailable("factory_events".into()));
    assert_eq!(
        fake.methods(),
        methods(&[&HANDSHAKE, &["tools/call"], &HANDSHAKE])
    );
}

#[tokio::test]
async fn tools_lists_again_after_forget() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    assert_eq!(client.tools().await.unwrap(), ["factory_status"]);
    // A key's scope can change under a client that keeps its list.
    fake.set(status_script().tool("factory_log", json!({})));
    assert_eq!(
        client.tools().await.unwrap(),
        ["factory_log", "factory_status"]
    );
    assert_eq!(fake.methods(), methods(&[&HANDSHAKE, &HANDSHAKE]));
}

#[tokio::test]
async fn tools_keeps_the_handshake_for_the_next_call() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    client.tools().await.unwrap();
    client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap();
    assert_eq!(fake.methods(), methods(&[&HANDSHAKE, &["tools/call"]]));
}

#[tokio::test]
async fn tools_says_how_it_failed() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, "wrong".to_owned()).unwrap();
    assert_eq!(client.tools().await.unwrap_err(), McpError::Refused(401));
}

#[tokio::test]
async fn a_list_with_more_pages_is_not_read_as_whole() {
    // A first page alone would hide the tools past it.
    let fake = fake::start(Script {
        next_cursor: Some("2".into()),
        ..status_script()
    });
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    assert!(matches!(
        client.tools().await.unwrap_err(),
        McpError::Failed(_)
    ));
}

#[tokio::test]
async fn shakes_hands_again_after_a_failure() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap();
    // The factory restarts: one answer is a 404, then it is back.
    fake.set(Script {
        status: Some(404),
        ..status_script()
    });
    let err = client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap_err();
    assert!(matches!(err, McpError::Failed(_)), "{err:?}");
    fake.set(status_script());
    client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap();
    assert_eq!(
        fake.methods(),
        methods(&[
            &HANDSHAKE,
            &["tools/call", "tools/call"],
            &HANDSHAKE,
            &["tools/call"]
        ])
    );
}

#[tokio::test]
async fn keeps_the_handshake_after_a_refusal() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap();
    fake.set(Script {
        status: Some(403),
        ..status_script()
    });
    let err = client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap_err();
    assert_eq!(err, McpError::Refused(403));
    fake.set(status_script());
    client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap();
    assert_eq!(
        fake.methods(),
        methods(&[&HANDSHAKE, &["tools/call", "tools/call", "tools/call"]])
    );
}

// A port nothing listens on: the connect is refused at once, so a client
// that waits for the whole of `TIMEOUT` is waiting for nothing. The socket is
// bound but never listening, and held for the run: a port let go of can be
// taken by a test running beside this one, and then the connect succeeds and
// nothing answers.
fn closed_port() -> u16 {
    let s = tokio::net::TcpSocket::new_v4().unwrap();
    s.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = s.local_addr().unwrap().port();
    std::mem::forget(s);
    port
}

// A port that takes every connection and says nothing on it: the kernel
// completes the handshake into the backlog, so the connect succeeds and the
// answer never comes. A factory whose process is wedged looks exactly like
// this, which is why it is a slow answer and not a failed connect. The thread
// holds the streams it took and never returns: a stream dropped would answer
// with a refusal instead, so they are held for the run. One client connects
// in any test that asks for this port, so the handful of sockets it can reach
// is its whole footprint.
fn unanswering_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut taken = Vec::new();
        for stream in listener.incoming().flatten() {
            taken.push(stream);
            if taken.len() >= 8 {
                break;
            }
        }
        // Both held to the end: the listener dropped stops the port from
        // answering at all, and a stream dropped closes that connection.
        std::mem::forget((listener, taken));
    });
    port
}

#[tokio::test]
async fn a_closed_port_fails_well_under_the_whole_bound() {
    // #166: a connection that cannot be made showed as a generic client
    // error only after `TIMEOUT`. `CONNECT_TIMEOUT` bounds the lookup and
    // the connect together, so this fails in a fraction of that.
    let port = closed_port();
    let client = Client::new(&format!("http://127.0.0.1:{port}/mcp"), KEY.to_owned()).unwrap();
    let began = Instant::now();
    let err = client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap_err();
    let spent = began.elapsed();
    // The port refuses at once, so what this measures is the time the
    // machine spends scheduling the call, not a wait the client takes:
    // the bound is the connect bound at worst plus the room `SLOP` leaves
    // a busy box (#2361). #166's whole-bound answer stays far outside it,
    // and the words below are what name the step that ended the call.
    assert!(spent < CONNECT_TIMEOUT + SLOP, "took {spent:?}");
    let why = err.to_string();
    // The port refused, which is the connect's own answer, not the whole
    // call running out.
    assert!(why.contains("refused"), "{why}");
    assert!(why.contains(&format!("127.0.0.1:{port}")), "{why}");
    assert!(why.contains("the connect"), "{why}");
    assert!(!why.contains("the name lookup"), "{why}");
    assert!(!why.contains("no answer in"), "{why}");
}

#[tokio::test]
async fn a_whole_bound_of_twenty_seconds_still_bounds_the_call() {
    // The other bound, which #169 must not shorten. A peer that takes the
    // connection and then answers nothing is not a connect that ran out — the
    // connect succeeded into the kernel's backlog — so `CONNECT_TIMEOUT` must
    // not fire for it and `TIMEOUT` must. It is the read that is slow, and the
    // read belongs to the whole call.
    let port = unanswering_port();
    let client = Client::new(&format!("http://127.0.0.1:{port}/mcp"), KEY.to_owned()).unwrap();
    let began = Instant::now();
    let err = client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap_err();
    let spent = began.elapsed();
    // The whole bound, not the connect bound: a client that gave up at
    // `CONNECT_TIMEOUT` here would break a factory that is merely slow.
    assert!(
        spent > CONNECT_TIMEOUT + SLOP,
        "gave up too soon: {spent:?}"
    );
    assert!(spent < TIMEOUT + SLOP, "took {spent:?}");
    let why = err.to_string();
    assert!(why.contains("no answer in"), "{why}");
    assert!(!why.contains("the name lookup"), "{why}");
}

#[tokio::test]
async fn a_connect_that_answers_nothing_fails_at_the_connect_bound() {
    // The other half of #166, and the half the closed port cannot show: a
    // peer that never answers a connect. `192.0.2.0/24` is TEST-NET-1
    // (RFC 5737), which routes nowhere, so the SYN is never answered and the
    // connect neither succeeds nor is refused — it just stops. `TIMEOUT` is
    // four times too long an answer for that, so one of the two connect bounds
    // must end it, and the words must say the connect rather than the lookup.
    let host = "192.0.2.53";
    let client = Client::new(&format!("http://{host}:9/mcp"), KEY.to_owned()).unwrap();
    let began = Instant::now();
    let err = client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .unwrap_err();
    let spent = began.elapsed();
    // It is a connect bound that ended it, not the whole call: either the
    // inner one, which hyper-util divides over the addresses of a host, or the
    // outer one, `CONNECT_TIMEOUT`.
    assert!(spent < CONNECT_TIMEOUT + SLOP, "took {spent:?}");
    // Whichever of the two fired, the error names the step and the host. It
    // must not carry the sentence of the whole bound, which would read as
    // `TIMEOUT` having given up on a factory that was only slow to answer.
    let why = err.to_string();
    assert!(why.contains("the connect"), "{why}");
    assert!(why.contains(host), "{why}");
    assert!(!why.contains("the name lookup"), "{why}");
    assert!(
        !why.contains(&format!("no answer in {} seconds", TIMEOUT.as_secs())),
        "{why}"
    );
}

#[tokio::test]
async fn an_answer_past_the_connect_bound_still_arrives() {
    // The connect bound must not shorten a slow call: a factory that answers
    // after `CONNECT_TIMEOUT` is still answered within `TIMEOUT`.
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    // The handshake and the list are asked while the fake is quick, and
    // kept: the call below is then a single round trip on the warm
    // connection, so the time spent is one slow answer and not three.
    client
        .tools()
        .await
        .map_err(|e| panic!("the handshake: {e}"))
        .unwrap();
    fake.set(Script {
        delay: Some(CONNECT_TIMEOUT + Duration::from_millis(500)),
        ..status_script()
    });
    let began = Instant::now();
    let v = client
        .call_text("factory_status", &ToolArgs::none())
        .await
        .map_err(|e| panic!("gave up after {:?}: {e}", began.elapsed()))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&v).unwrap(),
        json!({"status": "pass"}),
        "the slow answer arrived, and whole"
    );
    let spent = began.elapsed();
    assert!(spent > CONNECT_TIMEOUT, "took {spent:?}");
    assert!(spent < TIMEOUT + SLOP, "took {spent:?}");
}

#[tokio::test]
async fn reads_an_event_stream_answer() {
    let fake = fake::start(Script {
        sse: true,
        ..status_script()
    });
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    let v: serde_json::Value = serde_json::from_str(
        &client
            .call_text("factory_status", &ToolArgs::none())
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(v, json!({"status": "pass"}));
}

#[test]
fn new_refuses_another_scheme() {
    assert!(Client::new("ftp://192.0.2.1/mcp", KEY.to_owned()).is_err());
    assert!(Client::new("not a url", KEY.to_owned()).is_err());
}

#[test]
fn debug_hides_the_key() {
    let secret = "a-key-that-must-not-be-printed-0123456789";
    let client = Client::new("https://acme.example/mcp", secret.to_owned()).unwrap();
    let text = format!("{client:?}");
    assert!(!text.contains(secret), "{text}");
    assert!(text.contains("acme.example"), "{text}");
}

fn scratch(name: &str) -> TestDir {
    TestDir::new(&format!("industry-mcp-{name}"))
}

fn cli(url: Option<&str>, key_file: Option<&PathBuf>, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_industry-mcp"));
    cmd.args(args)
        .env_remove("MW_MCP_URL")
        .env_remove("MW_MCP_KEY_FILE");
    if let Some(u) = url {
        cmd.env("MW_MCP_URL", u);
    }
    if let Some(k) = key_file {
        cmd.env("MW_MCP_KEY_FILE", k);
    }
    cmd.output().unwrap()
}

/// The key file, which lives as long as the `TestDir` that holds it.
fn key_file(name: &str) -> (TestDir, PathBuf) {
    let dir = scratch(name);
    let path = dir.join("key");
    std::fs::write(&path, format!("{KEY}\n")).unwrap();
    // The host writes a key at 600; the reader refuses looser modes.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    (dir, path)
}

#[test]
fn cli_prints_one_line_of_json() {
    let fake = fake::start(status_script());
    let (_dir, key) = key_file("ok");
    let out = cli(
        Some(&fake.url),
        Some(&key),
        &["call", "factory_status", "{}"],
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "{\"status\":\"pass\"}\n"
    );
}

#[test]
fn cli_exits_69_for_missing_tool() {
    let fake = fake::start(status_script());
    let (_dir, key) = key_file("missing");
    let out = cli(Some(&fake.url), Some(&key), &["call", "factory_events"]);
    assert_eq!(out.status.code(), Some(69), "{out:?}");
}

#[test]
fn cli_exits_78_without_url() {
    let (_dir, key) = key_file("nourl");
    let out = cli(None, Some(&key), &["call", "factory_status"]);
    assert_eq!(out.status.code(), Some(78), "{out:?}");
}

#[test]
fn cli_exits_78_without_the_key_file() {
    let dir = scratch("nokey");
    let missing = dir.join("absent");
    let out = cli(
        Some("http://192.0.2.1/mcp"),
        Some(&missing),
        &["call", "factory_status"],
    );
    assert_eq!(out.status.code(), Some(78), "{out:?}");
    let out = cli(
        Some("http://192.0.2.1/mcp"),
        None,
        &["call", "factory_status"],
    );
    assert_eq!(out.status.code(), Some(78), "{out:?}");
}

#[test]
fn cli_exits_78_when_the_key_file_is_loose_or_special() {
    let dir = scratch("loose-key");
    let path = dir.join("key");
    // A distinctive value, not the one-character fake key, so the guard
    // that the refusal leaks nothing says something.
    const BYTES: &str = "loose-key-bytes-must-not-appear";
    std::fs::write(&path, format!("{BYTES}\n")).unwrap();
    // Group, other or special bits on the key's file are a wrong setting:
    // the key is read through the rule every other secret goes by.
    for loose in [0o640, 0o604, 0o4600, 0o2600] {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(loose)).unwrap();
        let out = cli(
            Some("http://192.0.2.1/mcp"),
            Some(&path),
            &["call", "factory_status"],
        );
        assert_eq!(out.status.code(), Some(78), "{out:?} for {loose:o}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("mode 600"), "{err}");
        assert!(!err.contains(BYTES), "the key's bytes stay out: {err}");
    }
}

#[test]
fn cli_exits_78_when_the_key_path_is_not_a_regular_file() {
    let dir = scratch("dir-key");
    let d = dir.join("key");
    std::fs::create_dir(&d).unwrap();
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
    let out = cli(
        Some("http://192.0.2.1/mcp"),
        Some(&d),
        &["call", "factory_status"],
    );
    assert_eq!(out.status.code(), Some(78), "{out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("not a regular file"), "{err}");
}

#[test]
fn cli_exits_64_for_a_bad_argument() {
    let (_dir, key) = key_file("bad");
    let out = cli(
        Some("http://192.0.2.1/mcp"),
        Some(&key),
        &["call", "factory_status", "not json"],
    );
    assert_eq!(out.status.code(), Some(64), "{out:?}");
    let out = cli(Some("http://192.0.2.1/mcp"), Some(&key), &["nope"]);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
}

#[test]
fn cli_exits_77_when_refused() {
    let fake = fake::start(status_script());
    let dir = scratch("refused");
    let path = dir.join("key");
    std::fs::write(&path, "wrong\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let out = cli(Some(&fake.url), Some(&path), &["call", "factory_status"]);
    // Its own code, apart from 1: the read path is broken, the factory may
    // well be up.
    assert_eq!(out.status.code(), Some(77), "{out:?}");
    assert!(!String::from_utf8_lossy(&out.stderr).contains("wrong"));
}

/// The factory's key goes over plain http only to a local address (#1083):
/// an address off the network is refused before any request is made, and a
/// name is held to the same rule where it connects.
#[test]
fn a_plain_http_url_off_the_network_is_refused_before_any_request() {
    for url in ["http://8.8.8.8/mcp", "http://1.1.1.1/mcp"] {
        let e = Client::new(url, KEY.to_owned()).unwrap_err();
        assert!(e.contains("use https"), "{url}: {e}");
    }
    for url in [
        "https://8.8.8.8/mcp",
        "http://192.0.2.1/mcp",
        "http://factory.example/mcp",
    ] {
        assert!(Client::new(url, KEY.to_owned()).is_ok(), "{url}");
    }
}

#[test]
fn cli_exits_78_for_a_plain_http_url_off_the_network() {
    let (_dir, key) = key_file("public");
    let out = cli(
        Some("http://8.8.8.8/mcp"),
        Some(&key),
        &["call", "factory_status"],
    );
    assert_eq!(out.status.code(), Some(78), "{out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("MW_MCP_URL") && err.contains("use https"),
        "{err}"
    );
}

/// A person's call takes a JSON object as its arguments and nothing else,
/// and the tool gets them as given.
#[tokio::test]
async fn a_call_takes_an_object_of_arguments() {
    for bad in ["not json", "[]", "1", "\"x\""] {
        assert!(ToolArgs::parse(bad).is_err(), "{bad}");
    }
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    let args = ToolArgs::parse(r#"{"limit": 3}"#).unwrap();
    let got = client.call_text("factory_status", &args).await.unwrap();
    assert_eq!(got, r#"{"status":"pass"}"#);
    let call = fake.seen().into_iter().last().unwrap();
    assert_eq!(call.body["params"]["arguments"], json!({"limit": 3}));
}
