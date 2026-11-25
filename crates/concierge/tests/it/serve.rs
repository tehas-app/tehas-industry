//! `industry-concierge` as a program: what stops it, what it prints, and one
//! message through the whole of it against fakes.

use mcp::FactoryTool;
use testing::fake_mcp;

use testing::fake_http as fake;

use net::now;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use concierge::store::{self, Kind, Secret, Store};
use serde_json::{Value, json};
use testing::{TestDir, free_port};

const F: &str = "acme-web";
const PROGRAM: &str = env!("CARGO_BIN_EXE_industry-concierge");
const GATEWAY_FILE: &str = "INDUSTRY_GATEWAY_KEY_CONCIERGE";
const MCP_FILE: &str = "INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB";

fn dir() -> TestDir {
    let d = TestDir::new("concierge-serve");
    fs::create_dir_all(d.join("secrets")).unwrap();
    fs::create_dir_all(d.join("state")).unwrap();
    d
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
            "limits": {
                "tokens_per_day": 500_000,
                "conversations_per_day": 100,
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
        "proxy": "127.0.0.1",
    })
}

fn secret(d: &Path, name: &str, value: &str, mode: u32) {
    let path = d.join("secrets").join(name);
    fs::write(&path, value).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
}

fn good_dir() -> TestDir {
    let d = dir();
    let c = config(free_port(), "http://127.0.0.1:1", "http://127.0.0.1:1/mcp");
    fs::write(d.path().join("config.json"), c.to_string()).unwrap();
    secret(d.path(), GATEWAY_FILE, "a-gateway-key", 0o600);
    secret(d.path(), MCP_FILE, "a-dashboard-key", 0o600);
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
    fs::write(d.path().join("config.json"), "{}").unwrap();
    assert_eq!(run(&serve_args(d.path())).status.code(), Some(78));

    fs::remove_file(d.path().join("config.json")).unwrap();
    assert_eq!(run(&serve_args(d.path())).status.code(), Some(78));
}

#[test]
fn secret_of_mode_644_exits_78() {
    let d = good_dir();
    secret(d.path(), MCP_FILE, "a-dashboard-key", 0o644);
    let out = run(&serve_args(d.path()));
    assert_eq!(out.status.code(), Some(78));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains(MCP_FILE), "{said}");
    assert!(!said.contains("a-dashboard-key"), "{said}");
}

#[test]
fn a_missing_secret_exits_78_and_names_every_one() {
    let d = good_dir();
    fs::remove_file(d.path().join("secrets").join(GATEWAY_FILE)).unwrap();
    fs::remove_file(d.path().join("secrets").join(MCP_FILE)).unwrap();
    let out = run(&serve_args(d.path()));
    assert_eq!(out.status.code(), Some(78));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        said.contains(GATEWAY_FILE) && said.contains(MCP_FILE),
        "{said}"
    );
}

#[test]
fn bad_arguments_exit_64() {
    let d = good_dir();
    let mut unknown = serve_args(d.path());
    unknown.push("--nope".to_owned());
    let mut twice = serve_args(d.path());
    twice.extend(["--state".to_owned(), "/x".to_owned()]);
    let missing = serve_args(d.path())[..3].to_vec();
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
    let state = d.path().join("state");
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
        d.path().join("state").display().to_string(),
    ];
    assert_eq!(run(&args).status.code(), Some(78));
    assert!(!d.path().join("state").join("concierge.db").exists());
}

/// How long the service has to say it listens. Starting under load is slow.
const START: Duration = Duration::from_secs(60);
/// How long the service has to say what a test waits for once it listens.
/// A line that comes ends the wait at once, so this is only ever waited out
/// by a service that went wrong.
const SAY: Duration = Duration::from_secs(20);

struct Server {
    child: Child,
    /// Each line the service writes to stderr, as it comes.
    lines: Receiver<String>,
    /// Every stderr line read so far, each with whether a wait has
    /// already taken it.
    seen: Vec<(String, bool)>,
}

impl Server {
    /// Starts the service on a free port and waits for it to say it listens.
    /// A free port can be taken by another test between the pick and the
    /// bind, so a start that cannot listen tries again on another port.
    fn start(d: &Path, config: impl Fn(u16) -> Value, extra: &[String]) -> (Server, u16) {
        let mut args = serve_args(d);
        args.extend_from_slice(extra);
        let mut last = String::new();
        for _ in 0..5 {
            let port = free_port();
            fs::write(d.join("config.json"), config(port).to_string()).unwrap();
            let mut child = Command::new(PROGRAM)
                .args(&args)
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let stderr = child.stderr.take().unwrap();
            let (tx, lines) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        return;
                    }
                }
            });
            let mut server = Server {
                child,
                lines,
                seen: Vec::new(),
            };
            if server.saw("listening", START) {
                return (server, port);
            }
            last = server.said();
            if !last.contains("listen:") {
                break;
            }
        }
        panic!("the service did not start: {last}");
    }

    /// True once a line holds `what`, for at most `bound`. Each line is
    /// kept as it is read, so a line that came while an earlier wait read
    /// on is still found here; each line ends one wait only. False when
    /// the service stopped or the bound went first.
    fn saw(&mut self, what: &str, bound: Duration) -> bool {
        if let Some(line) = self
            .seen
            .iter_mut()
            .find(|(line, taken)| !*taken && line.contains(what))
        {
            line.1 = true;
            return true;
        }
        let end = Instant::now() + bound;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => {
                    let found = line.contains(what);
                    self.seen.push((line, found));
                    if found {
                        return true;
                    }
                }
                Err(_) => return false,
            }
        }
    }

    /// All of stderr read so far, one line each.
    fn text(&self) -> String {
        self.seen
            .iter()
            .map(|(line, _)| format!("{line}\n"))
            .collect()
    }

    /// Waits for the service to say `what`: the readiness signal of a step
    /// that happens inside it, in place of asking until it seems done.
    fn wait_for(&mut self, what: &str) {
        assert!(
            self.saw(what, SAY),
            "the service never said {what:?}: {}",
            self.text()
        );
    }

    /// Stops the service and returns all it wrote to stderr.
    fn said(&mut self) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // The pipe closes with the process, which ends the reader.
        while let Ok(line) = self.lines.recv() {
            self.seen.push((line, false));
        }
        let text = self.text();
        self.seen.clear();
        text
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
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

fn answers(config: &Path, wait: &str) -> Output {
    run(&[
        "answers".to_owned(),
        "--config".to_owned(),
        config.display().to_string(),
        "--wait".to_owned(),
        wait.to_owned(),
    ])
}

#[test]
fn answers_is_0_once_the_service_answers() {
    let d = good_dir();
    let (_server, _) = Server::start(
        d.path(),
        |port| config(port, "http://127.0.0.1:1", "http://127.0.0.1:1/mcp"),
        &["--github-api".to_owned(), "http://127.0.0.1:1".to_owned()],
    );
    // It said it listens, so the first question is answered: the wait is
    // only a bound.
    let out = answers(&d.path().join("config.json"), "20");
    assert_eq!(out.status.code(), Some(0), "{out:?}");
}

#[test]
fn answers_is_1_when_nothing_listens() {
    let d = good_dir();
    let out = answers(&d.path().join("config.json"), "1");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("no answer"),
        "{out:?}"
    );
}

#[test]
fn answers_is_1_when_what_listens_is_not_the_service() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let d = dir();
    fs::write(
        d.path().join("config.json"),
        config(port, "http://127.0.0.1:1", "http://127.0.0.1:1").to_string(),
    )
    .unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let _ = stream.write_all(b"HTTP/1.1 500 Nope\r\nContent-Length: 2\r\n\r\nok");
        }
    });
    let out = answers(&d.path().join("config.json"), "1");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
}

#[test]
fn answers_with_a_bad_config_exits_78() {
    let d = dir();
    let path = d.path().join("config.json");
    fs::write(&path, "{bad").unwrap();
    assert_eq!(answers(&path, "1").status.code(), Some(78));
}

#[test]
fn answers_needs_a_whole_number_of_seconds() {
    let d = good_dir();
    let out = answers(&d.path().join("config.json"), "soon");
    assert_eq!(out.status.code(), Some(64), "{out:?}");
}

#[test]
fn a_start_ends_a_turn_the_last_stop_cut() {
    let github = fake::start();
    github.set("/repos/acme/web", 200, &json!({"private": false}));
    let script = fake_mcp::Script::default()
        .tool(FactoryTool::Status.name(), json!({"repo": "acme/web"}))
        .tool(FactoryTool::Issues.name(), json!({}));
    let mcp = fake_mcp::start(script);
    let gateway = fake::start();

    let d = dir();
    let (secret_text, id) = {
        let s = Store::open(&d.path().join("state").join("concierge.db")).unwrap();
        let today = now();
        let hash = s.address(store::day(today), "203.0.113.7").unwrap();
        let secret_text = "a-kept-secret";
        let id = s
            .open_conversation(F, &Secret::hash(secret_text), &hash, today)
            .unwrap();
        s.append(id, Kind::Visitor, "a question", today).unwrap();
        (secret_text, id)
    };
    secret(d.path(), GATEWAY_FILE, "a-gateway-key", 0o600);
    secret(d.path(), MCP_FILE, fake_mcp::KEY, 0o600);
    let github_api = ["--github-api".to_owned(), github.url.clone()];
    let (mut server, port) = Server::start(
        d.path(),
        |port| config(port, &gateway.url, &mcp.url),
        &github_api,
    );
    // Every factory starts closed, and the first round of the gate opens it.
    server.wait_for(&format!("{F} gate open"));

    let lines = format!("GET /f/{F}/lines HTTP/1.1\r\nAuthorization: Bearer {secret_text}");
    let (status, answer) = ask(port, &lines, "").unwrap();
    assert_eq!(status, 200, "{answer}");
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
            FactoryTool::Status.name(),
            json!({"repo": "acme/web", "paused": false}),
        )
        .tool(FactoryTool::Issues.name(), json!({}));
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
    secret(d.path(), GATEWAY_FILE, "a-gateway-key", 0o600);
    secret(d.path(), MCP_FILE, fake_mcp::KEY, 0o600);
    let github_api = ["--github-api".to_owned(), github.url.clone()];
    let (mut server, port) = Server::start(
        d.path(),
        |port| config(port, &gateway.url, &mcp.url),
        &github_api,
    );

    let (status, _) = ask(port, "GET /health HTTP/1.1", "").unwrap();
    assert_eq!(status, 200);
    // Every factory starts closed, and the first round of the gate opens it.
    server.wait_for(&format!("{F} gate open"));
    let marker = "a-marker-from-the-visitor";
    let body = json!({"text": marker}).to_string();
    let message = format!(
        "POST /f/{F}/messages HTTP/1.1\r\nContent-Type: application/json\r\nx-visitor: 203.0.113.7"
    );
    let (status, opened) = ask(port, &message, &body).unwrap();
    assert_eq!(status, 202, "{opened}");
    // The reply is stored before the turn says so, so the read that follows
    // has it at once and the log has the line when the service is stopped.
    server.wait_for(&format!("{F} replied"));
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
        d.path().join("state").display().to_string(),
    ];
    let printed: Value = serde_json::from_slice(&run(&stats).stdout).unwrap();
    assert_eq!(printed["gates"][F]["open"], true);
    assert_eq!(printed["today"]["factories"][F]["tokens"], 42);

    let said = server.said();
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
