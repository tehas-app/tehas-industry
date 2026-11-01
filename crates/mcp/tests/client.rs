mod fake;

use std::path::PathBuf;
use std::process::{Command, Output};

use fake::{KEY, Script};
use mcp::{Client, McpError};
use serde_json::json;

fn status_script() -> Script {
    Script::default().tool("factory_status", json!({"status": "pass"}))
}

#[tokio::test]
async fn call_returns_structured_content() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    let v = client.call("factory_status", json!({})).await.unwrap();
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
    assert_eq!(
        fake.seen()[0].body["params"]["protocolVersion"],
        "2025-11-25"
    );
}

#[tokio::test]
async fn sends_bearer_and_no_origin() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    client.call("factory_status", json!({})).await.unwrap();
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
    let err = client.call("factory_events", json!({})).await.unwrap_err();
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
    let err = client.call("factory_events", json!({})).await.unwrap_err();
    assert_eq!(err, McpError::Unavailable("factory_events".into()));
}

#[tokio::test]
async fn status_401_is_refused() {
    let fake = fake::start(status_script());
    let client = Client::new(&fake.url, "wrong".to_owned()).unwrap();
    let err = client.call("factory_status", json!({})).await.unwrap_err();
    assert_eq!(err, McpError::Refused(401));
}

#[tokio::test]
async fn status_405_is_refused() {
    let fake = fake::start(Script {
        status: Some(405),
        ..status_script()
    });
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    let err = client.call("factory_status", json!({})).await.unwrap_err();
    assert_eq!(err, McpError::Refused(405));
}

#[tokio::test]
async fn keeps_the_session_id() {
    let fake = fake::start(Script {
        session: Some("s-1".into()),
        ..status_script()
    });
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    client.call("factory_status", json!({})).await.unwrap();
    client.call("factory_status", json!({})).await.unwrap();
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
    client.call("factory_status", json!({})).await.unwrap();
    // The factory is upgraded while the client lives.
    fake.set(status_script().tool("factory_events", json!({"events": []})));
    let v = client.call("factory_events", json!({})).await.unwrap();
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
    client.call("factory_status", json!({})).await.unwrap();
    let err = client.call("factory_events", json!({})).await.unwrap_err();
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
    client.call("factory_status", json!({})).await.unwrap();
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
    // The concierge proves a key's scope from this list, and a first page
    // would hide the tools it must not have.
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
    client.call("factory_status", json!({})).await.unwrap();
    // The factory restarts: one answer is a 404, then it is back.
    fake.set(Script {
        status: Some(404),
        ..status_script()
    });
    let err = client.call("factory_status", json!({})).await.unwrap_err();
    assert!(matches!(err, McpError::Failed(_)), "{err:?}");
    fake.set(status_script());
    client.call("factory_status", json!({})).await.unwrap();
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
    client.call("factory_status", json!({})).await.unwrap();
    fake.set(Script {
        status: Some(403),
        ..status_script()
    });
    let err = client.call("factory_status", json!({})).await.unwrap_err();
    assert_eq!(err, McpError::Refused(403));
    fake.set(status_script());
    client.call("factory_status", json!({})).await.unwrap();
    assert_eq!(
        fake.methods(),
        methods(&[&HANDSHAKE, &["tools/call", "tools/call", "tools/call"]])
    );
}

#[tokio::test]
async fn reads_an_event_stream_answer() {
    let fake = fake::start(Script {
        sse: true,
        ..status_script()
    });
    let client = Client::new(&fake.url, KEY.to_owned()).unwrap();
    let v = client.call("factory_status", json!({})).await.unwrap();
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

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("industry-mcp-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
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

fn key_file(name: &str) -> PathBuf {
    let path = scratch(name).join("key");
    std::fs::write(&path, format!("{KEY}\n")).unwrap();
    path
}

#[test]
fn cli_prints_one_line_of_json() {
    let fake = fake::start(status_script());
    let key = key_file("ok");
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
    let key = key_file("missing");
    let out = cli(Some(&fake.url), Some(&key), &["call", "factory_events"]);
    assert_eq!(out.status.code(), Some(69), "{out:?}");
}

#[test]
fn cli_exits_78_without_url() {
    let key = key_file("nourl");
    let out = cli(None, Some(&key), &["call", "factory_status"]);
    assert_eq!(out.status.code(), Some(78), "{out:?}");
}

#[test]
fn cli_exits_78_without_the_key_file() {
    let missing = scratch("nokey").join("absent");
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
fn cli_exits_64_for_a_bad_argument() {
    let key = key_file("bad");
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
fn cli_exits_1_when_refused() {
    let fake = fake::start(status_script());
    let path = scratch("refused").join("key");
    std::fs::write(&path, "wrong\n").unwrap();
    let out = cli(Some(&fake.url), Some(&path), &["call", "factory_status"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(!String::from_utf8_lossy(&out.stderr).contains("wrong"));
}
