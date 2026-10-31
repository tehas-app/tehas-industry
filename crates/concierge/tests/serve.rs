//! `industry-concierge` as a program: what stops it, what it prints, and one
//! message through the whole of it against fakes.

#[path = "../../mcp/tests/fake/mod.rs"]
mod fake_mcp;

mod fake;

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use concierge::store::{self, Kind, Secret, Store};
use serde_json::{Value, json};

const F: &str = "acme-web";
const PROGRAM: &str = env!("CARGO_BIN_EXE_industry-concierge");
const GATEWAY_FILE: &str = "INDUSTRY_GATEWAY_KEY_CONCIERGE";
const MCP_FILE: &str = "INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB";
const APP_FILE: &str = "INDUSTRY_CONCIERGE_APP_KEY";
const PEM: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");

static NEXT: AtomicU64 = AtomicU64::new(0);

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("concierge-serve-{}-{n}", std::process::id()));
    fs::create_dir_all(d.join("secrets")).unwrap();
    fs::create_dir_all(d.join("state")).unwrap();
    Dir(d)
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn config(port: u16, gateway: &str, mcp: &str) -> Value {
    json!({
        "concierge": {
            "listen": format!("127.0.0.1:{port}"),
            "url": "https://concierge.example.org",
            "address_header": "x-visitor",
            "label": "Ask the concierge",
            "model": "a-model",
            "pool": "main",
            "app": null,
            "limits": {
                "tokens_per_day": 500_000,
                "conversations_per_day": 100,
                "filed_per_day": 5,
                "messages_per_conversation": 12,
            },
            "factories": {
                F: {
                    "repo": "acme/web",
                    "dashboard": "https://acme-web.example.org",
                    "mcp_url": mcp,
                    "managed": true,
                },
            },
        },
        "gateway_url": gateway,
    })
}

fn secret(d: &Path, name: &str, value: &str, mode: u32) {
    let path = d.join("secrets").join(name);
    fs::write(&path, value).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
}

fn good_dir() -> Dir {
    let d = dir();
    let c = config(free_port(), "http://127.0.0.1:1", "http://127.0.0.1:1/mcp");
    fs::write(d.0.join("config.json"), c.to_string()).unwrap();
    secret(&d.0, GATEWAY_FILE, "a-gateway-key", 0o600);
    secret(&d.0, MCP_FILE, "a-dashboard-key", 0o600);
    d
}

fn serve_args(d: &Path) -> Vec<String> {
    let at = |name: &str| d.join(name).display().to_string();
    vec![
        "serve".to_owned(),
        "--config".to_owned(),
        at("config.json"),
        "--secrets".to_owned(),
        at("secrets"),
        "--state".to_owned(),
        at("state"),
    ]
}

fn run(args: &[String]) -> Output {
    Command::new(PROGRAM).args(args).output().unwrap()
}

#[test]
fn bad_config_exits_78() {
    let d = good_dir();
    fs::write(d.0.join("config.json"), "{}").unwrap();
    assert_eq!(run(&serve_args(&d.0)).status.code(), Some(78));

    fs::remove_file(d.0.join("config.json")).unwrap();
    assert_eq!(run(&serve_args(&d.0)).status.code(), Some(78));
}

#[test]
fn secret_of_mode_644_exits_78() {
    let d = good_dir();
    secret(&d.0, MCP_FILE, "a-dashboard-key", 0o644);
    let out = run(&serve_args(&d.0));
    assert_eq!(out.status.code(), Some(78));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains(MCP_FILE), "{said}");
    assert!(!said.contains("a-dashboard-key"), "{said}");
}

#[test]
fn a_missing_secret_exits_78_and_names_every_one() {
    let d = good_dir();
    fs::remove_file(d.0.join("secrets").join(GATEWAY_FILE)).unwrap();
    fs::remove_file(d.0.join("secrets").join(MCP_FILE)).unwrap();
    let out = run(&serve_args(&d.0));
    assert_eq!(out.status.code(), Some(78));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        said.contains(GATEWAY_FILE) && said.contains(MCP_FILE),
        "{said}"
    );
}

/// A good directory whose config has an App.
fn app_dir() -> Dir {
    let d = good_dir();
    let mut c = config(free_port(), "http://127.0.0.1:1", "http://127.0.0.1:1/mcp");
    c["concierge"]["app"] = json!({
        "id": 1,
        "installation": 2,
        "login": "acme-concierge[bot]",
    });
    fs::write(d.0.join("config.json"), c.to_string()).unwrap();
    d
}

#[test]
fn an_app_with_no_key_exits_78() {
    let d = app_dir();
    let out = run(&serve_args(&d.0));
    assert_eq!(out.status.code(), Some(78));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains(APP_FILE), "{said}");
}

#[test]
fn an_app_with_a_bad_key_exits_78() {
    let d = app_dir();
    let not_a_key = STANDARD.encode("a-secret-that-is-no-key");
    let good = STANDARD.encode(PEM);
    for (bad, mode) in [
        ("not base64 %%%", 0o600),
        (&not_a_key, 0o600),
        // As GitHub gave it: the secret is its base64.
        (PEM, 0o600),
        (&good, 0o644),
    ] {
        secret(&d.0, APP_FILE, bad, mode);
        let out = run(&serve_args(&d.0));
        assert_eq!(out.status.code(), Some(78), "mode {mode:o}");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains(APP_FILE), "{said}");
        assert!(!said.contains("a-secret-that-is-no-key"), "{said}");
        assert!(!said.contains(&not_a_key), "{said}");
        assert!(!said.contains("PRIVATE KEY"), "{said}");
    }
}

#[test]
fn an_app_with_a_good_key_files_through_the_program() {
    let github = fake::start();
    github.set("/repos/acme/web", 200, &json!({"private": false}));
    github.set(
        "/app/installations/2/access_tokens",
        201,
        &json!({"token": "a-token"}),
    );
    let url = "https://github.com/acme/web/issues/9";
    github.set("/repos/acme/web/issues", 201, &json!({"html_url": url}));
    let mcp = fake_mcp::start(
        fake_mcp::Script::default()
            .tool("factory_status", json!({"repo": "acme/web"}))
            .tool("factory_issues", json!({})),
    );
    let gateway = fake::start();
    let call = json!({
        "id": "c1",
        "function": {
            "name": "propose_issue",
            "arguments": json!({"title": "A title", "body": "A body."}).to_string(),
        },
    });
    // Each round offers tools and the fake always asks for one, so the fourth
    // call, with none on offer, is what ends the turn.
    gateway.set(
        "/main/v1/chat/completions",
        200,
        &json!({
            "choices": [{
                "finish_reason": "tool_calls",
                "message": {"content": "a reply", "tool_calls": [call]},
            }],
            "usage": {"total_tokens": 42},
        }),
    );

    let d = app_dir();
    let port = free_port();
    let mut c = config(port, &gateway.url, &mcp.url);
    c["concierge"]["app"] = json!({
        "id": 1,
        "installation": 2,
        "login": "acme-concierge[bot]",
    });
    fs::write(d.0.join("config.json"), c.to_string()).unwrap();
    secret(&d.0, MCP_FILE, fake_mcp::KEY, 0o600);
    secret(&d.0, APP_FILE, &STANDARD.encode(PEM), 0o600);
    let mut args = serve_args(&d.0);
    args.extend(["--github-api".to_owned(), github.url.clone()]);
    let child = Command::new(PROGRAM)
        .args(&args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _server = Server(child);

    let body = json!({"text": "please make a draft"}).to_string();
    let message = format!(
        "POST /f/{F}/messages HTTP/1.1\r\nContent-Type: application/json\r\nx-visitor: 203.0.113.7"
    );
    let (_, opened) = until("the gate never opened", || {
        ask(port, &message, &body).filter(|(s, _)| *s == 202)
    });
    let opened: Value = serde_json::from_str(&opened).unwrap();
    let key = opened["secret"].as_str().unwrap();
    let auth = format!("Authorization: Bearer {key}");
    let lines = format!("GET /f/{F}/lines?after=0 HTTP/1.1\r\n{auth}");
    let shown = until("no card came", || {
        let (_, text) = ask(port, &lines, "")?;
        let v: Value = serde_json::from_str(&text).ok()?;
        let lines = v["lines"].as_array()?.clone();
        lines.into_iter().find(|l| l["kind"] == "draft")
    });
    assert_eq!(shown["file"], true);

    let press = format!("POST /f/{F}/drafts/1/file HTTP/1.1\r\n{auth}\r\nx-visitor: 203.0.113.7");
    let (status, answer) = ask(port, &press, "").unwrap();
    assert_eq!(status, 201, "{answer}");
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(answer["url"], url);
    assert_eq!(github.asked("/repos/acme/web/issues"), 1);
}

#[test]
fn bad_arguments_exit_64() {
    let d = good_dir();
    let mut unknown = serve_args(&d.0);
    unknown.push("--nope".to_owned());
    let mut twice = serve_args(&d.0);
    twice.extend(["--state".to_owned(), "/x".to_owned()]);
    let missing = serve_args(&d.0)[..3].to_vec();
    let empty: Vec<String> = Vec::new();
    let verb = vec!["dance".to_owned()];
    let stats = vec!["stats".to_owned()];
    for args in [unknown, twice, missing, empty, verb, stats] {
        assert_eq!(run(&args).status.code(), Some(64), "{args:?}");
    }
}

#[test]
fn stats_prints_counts() {
    let d = dir();
    let state = d.0.join("state");
    let visitor = "a-visitor-said-this";
    let today = now();
    {
        let s = Store::open(&state.join("concierge.db")).unwrap();
        let hash = s.address(store::day(today), "203.0.113.7").unwrap();
        let id = s
            .open_conversation(F, &Secret::hash("x"), &hash, today)
            .unwrap();
        s.append(id, Kind::Visitor, visitor, today).unwrap();
        s.note_refusal(F, store::day(today), "busy").unwrap();
        s.note_gate(F, false, "private", today).unwrap();
        let earlier = today - 86_400;
        s.note_refusal(F, store::day(earlier), "rest").unwrap();
    }
    let args = vec![
        "stats".to_owned(),
        "--state".to_owned(),
        state.display().to_string(),
    ];
    let out = run(&args);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(!text.contains(visitor));
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["today"]["factories"][F]["messages"], 1);
    assert_eq!(v["today"]["factories"][F]["refusals"]["busy"], 1);
    assert_eq!(v["yesterday"]["factories"][F]["refusals"]["rest"], 1);
    assert_eq!(v["gates"][F]["open"], false);
    assert_eq!(v["gates"][F]["why"], "private");
}

#[test]
fn stats_with_no_store_exits_78() {
    let d = dir();
    let args = vec![
        "stats".to_owned(),
        "--state".to_owned(),
        d.0.join("state").display().to_string(),
    ];
    assert_eq!(run(&args).status.code(), Some(78));
    assert!(!d.0.join("state").join("concierge.db").exists());
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// One request and the whole answer.
fn ask(port: u16, head: &str, body: &str) -> Option<(u16, String)> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let head = format!(
        "{head}\r\nHost: concierge.example.org\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(head.as_bytes()).ok()?;
    let mut text = String::new();
    stream.read_to_string(&mut text).ok()?;
    let status = text.split(' ').nth(1)?.parse().ok()?;
    let (_, body) = text.split_once("\r\n\r\n")?;
    Some((status, body.to_owned()))
}

fn until<T>(what: &str, mut got: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if let Some(v) = got() {
            return v;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("{what}");
}

#[test]
fn a_start_ends_a_turn_the_last_stop_cut() {
    let github = fake::start();
    github.set("/repos/acme/web", 200, &json!({"private": false}));
    let script = fake_mcp::Script::default()
        .tool("factory_status", json!({"repo": "acme/web"}))
        .tool("factory_issues", json!({}));
    let mcp = fake_mcp::start(script);
    let gateway = fake::start();

    let d = dir();
    let (secret_text, id) = {
        let s = Store::open(&d.0.join("state").join("concierge.db")).unwrap();
        let today = now();
        let hash = s.address(store::day(today), "203.0.113.7").unwrap();
        let secret_text = "a-kept-secret";
        let id = s
            .open_conversation(F, &Secret::hash(secret_text), &hash, today)
            .unwrap();
        s.append(id, Kind::Visitor, "a question", today).unwrap();
        (secret_text, id)
    };
    let port = free_port();
    let c = config(port, &gateway.url, &mcp.url);
    fs::write(d.0.join("config.json"), c.to_string()).unwrap();
    secret(&d.0, GATEWAY_FILE, "a-gateway-key", 0o600);
    secret(&d.0, MCP_FILE, fake_mcp::KEY, 0o600);
    let mut args = serve_args(&d.0);
    args.extend(["--github-api".to_owned(), github.url.clone()]);
    let child = Command::new(PROGRAM)
        .args(&args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _server = Server(child);

    let lines = format!("GET /f/{F}/lines HTTP/1.1\r\nAuthorization: Bearer {secret_text}");
    let (_, answer) = until("the gate never opened", || {
        ask(port, &lines, "").filter(|(s, _)| *s == 200)
    });
    let v: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(v["lines"][1]["kind"], "note", "chat {id}: {v}");
    assert_eq!(v["thinking"], false);
}

#[test]
fn a_message_goes_through_the_program() {
    let github = fake::start();
    github.set("/repos/acme/web", 200, &json!({"private": false}));
    let script = fake_mcp::Script::default()
        .tool(
            "factory_status",
            json!({"repo": "acme/web", "paused": false}),
        )
        .tool("factory_issues", json!({}));
    let mcp = fake_mcp::start(script);
    let gateway = fake::start();
    gateway.set(
        "/main/v1/chat/completions",
        200,
        &json!({
            "choices": [{"message": {"content": "a reply from the model"}, "finish_reason": "stop"}],
            "usage": {"total_tokens": 42},
        }),
    );

    let d = dir();
    let port = free_port();
    let c = config(port, &gateway.url, &mcp.url);
    fs::write(d.0.join("config.json"), c.to_string()).unwrap();
    secret(&d.0, GATEWAY_FILE, "a-gateway-key", 0o600);
    secret(&d.0, MCP_FILE, fake_mcp::KEY, 0o600);
    let mut args = serve_args(&d.0);
    args.extend(["--github-api".to_owned(), github.url.clone()]);
    let child = Command::new(PROGRAM)
        .args(&args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut server = Server(child);

    until("the service never answered", || {
        ask(port, "GET /health HTTP/1.1", "").filter(|(s, _)| *s == 200)
    });
    let marker = "a-marker-from-the-visitor";
    let body = json!({"text": marker}).to_string();
    let message = format!(
        "POST /f/{F}/messages HTTP/1.1\r\nContent-Type: application/json\r\nx-visitor: 203.0.113.7"
    );
    // Every factory starts closed, and the first round of the gate opens it.
    let (_, opened) = until("the gate never opened", || {
        ask(port, &message, &body).filter(|(s, _)| *s == 202)
    });
    let secret_text = serde_json::from_str::<Value>(&opened).unwrap()["secret"]
        .as_str()
        .unwrap()
        .to_owned();

    let lines = format!("GET /f/{F}/lines?after=1 HTTP/1.1\r\nAuthorization: Bearer {secret_text}");
    let (_, answer) = ask(port, &lines, "").unwrap();
    let v: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(v["lines"][0]["text"], "a reply from the model");

    let stats = vec![
        "stats".to_owned(),
        "--state".to_owned(),
        d.0.join("state").display().to_string(),
    ];
    let printed: Value = serde_json::from_slice(&run(&stats).stdout).unwrap();
    assert_eq!(printed["gates"][F]["open"], true);
    assert_eq!(printed["today"]["factories"][F]["tokens"], 42);

    server.0.kill().unwrap();
    let mut said = String::new();
    server
        .0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    assert!(said.contains(&format!("{F} replied")), "{said}");
    for held in [marker, "203.0.113.7", secret_text.as_str(), "a-gateway-key"] {
        assert!(!said.contains(held), "{held} in {said}");
    }
    assert!(
        gateway
            .seen()
            .iter()
            .all(|s| !s.path.contains(&secret_text))
    );
}
