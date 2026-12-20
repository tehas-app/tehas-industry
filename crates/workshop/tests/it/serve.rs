//! `industry-workshop serve` as a whole: the example settings with `[workshop]`,
//! fake-pi, a fake MCP server, the tehas fake site behind the seam's test
//! host, and a fake `ssh` for the gate. The boot reads its GitHub through
//! the seam's sockets: the hidden `--adapter-rows` names the rows file the
//! test host wrote, as the millwright's child runs do.

use mcp::FactoryTool;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::rt::TokioIo;
use port_site::testing::Hosts;
use serde_json::{Value, json};
use tehas_ports::Site;
use tehas_ports::fake::{BoardOp, FakeSite, Fault, Faulty, Op, World};
use testing::{TestDir, free_port, write_exe};
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio::net::TcpStream;
use tokio::process::{Child, ChildStderr};

use testing::fake_mcp;

use crate::ports_fake;
use crate::support::app_key_pem;

const GATEWAY_KEY: &str = "gw-key-0123456789abcdef0123456789abcdef";
const MCP_KEY: &str = "mcp-key-fedcba9876543210fedcba9876543210";
const REPLY: &str = "It printed `hello-from-shell`.";
/// The repository every law's factory stands for, on the test host's rows.
const REPO: &str = "acme/acme-web";
/// GitHub's sign-in root as the boot is told it: the sign-in words alone,
/// since the exchange is the credential host's to serve (I-P15a).
const GITHUB_WEB: &str = "http://github.test";
/// The App's token and the signed-in person, as the scripted fake named
/// them. The port hands each sign its own credential, so what matters to
/// these laws is only that a name is said and scrubbed, never its shape.
const TOKEN: &str = "ghs_faketoken";
const LOGIN: &str = "signed-in-person";
/// The session token the row's credential host answers for the good
/// code. It rides once, on the press call to the adapter host, and is in
/// no file, page, log, URL or error.
const PERSON_TOKEN: &str = "gho_signed_in_person_session";
const USER_TOKEN: &str = ports_fake::USER_TOKEN;

fn dir() -> TestDir {
    TestDir::new("chat-serve")
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn append(path: &Path, text: &str) {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    std::fs::write(path, format!("{old}{text}")).unwrap();
}

/// A secrets file of `mode`. Not `write_exe`: `industry-workshop` reads these
/// and never exec's them, so no fork can hold one open, and the mode is the
/// rule the command itself enforces.
fn write_mode(path: &Path, text: &str, mode: u32) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// fake-pi and the turn it prints, beside the sessions that run pi.
fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../workshop-sessions/tests/fixtures")
}

struct Setup {
    d: TestDir,
    repo: PathBuf,
    /// The port in `[workshop] listen`. `serve` moves it to another when
    /// something else took this one first.
    port: AtomicU16,
    /// The session cookie once `up` signed in.
    cookie: std::sync::Mutex<Option<String>>,
    /// The facts the boot reads of the code host, written in by the law.
    world: World,
    /// The seam's test host: its rows file and each repository's sockets,
    /// which the boot opens on the hidden `--adapter-rows`. A law that
    /// must fail one read replaces the served site with `serve_site`.
    hosts: std::sync::Mutex<Option<Hosts>>,
    /// The row's adapter host answering the credential port: it records
    /// the sign-in trades and answers the person these laws sign in as.
    cred: Arc<CredHost>,
}

/// The example's pool, which ships with no servers, with one: `[workshop]` needs it.
fn with_a_server(toml: &Path) {
    let text = std::fs::read_to_string(toml).unwrap();
    assert!(text.contains("\nservers = []\n"));
    let text = text.replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    std::fs::write(toml, text).unwrap();
}

/// The example settings with `[workshop]` for acme-web, its MCP at `mcp_url`.
fn setup(mcp_url: &str) -> Setup {
    let d = dir();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let repo = d.path().join("repo");
    copy_tree(&example, &repo);
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
    with_a_server(&repo.join("industry.toml"));
    let port = free_port();
    append(
        &repo.join("industry.toml"),
        &format!(
            "\n[workshop]\nlisten = \"127.0.0.1:{port}\"\nfactories = [\"acme-web\"]\n\
             model = \"qwen3.8-flash-next\"\npool = \"main\"\n\
             url = \"http://industry.tehas\"\n"
        ),
    );
    let factory = repo.join("factories/acme-web");
    // The person the fake signs in may act in the chat (#1154).
    let env = factory.join("instance.env");
    let text = std::fs::read_to_string(&env).unwrap();
    let text = text.replace(
        "TEHAS_ALLOWED_LABELERS=\"alice\"",
        &format!("TEHAS_ALLOWED_LABELERS=\"alice {LOGIN}\""),
    );
    assert!(text.contains(LOGIN), "{text}");
    std::fs::write(&env, text).unwrap();
    append(
        &factory.join("instance.env"),
        &format!("TEHAS_REPO={REPO}\n"),
    );
    std::fs::write(
        factory.join("millwright.env"),
        format!("MW_REPO={REPO}\nMW_ADAPTER=tehas\nMW_MCP_URL={mcp_url}\n"),
    )
    .unwrap();
    std::fs::create_dir_all(d.path().join("state")).unwrap();
    std::fs::create_dir_all(d.path().join("log")).unwrap();
    std::fs::create_dir_all(d.path().join("bin")).unwrap();
    std::fs::create_dir_all(d.path().join("home")).unwrap();
    // The code host of the boot: one World for the factory's repository,
    // served on the test host's sockets, and an empty one for the Obeya
    // repository the debug report is filed in. The boot asks for both
    // rows, fail closed. Each row's sockets answer the credential port
    // too, so a finished sign-in's code can be traded there.
    let world = World::new().named(REPO);
    let report = World::new().named(workshop::report::REPO);
    let cred = Arc::new(CredHost::default());
    let hosts = Hosts::with_credential(
        &[
            (
                REPO,
                ports_fake::person_keep(&world, LOGIN, Arc::new(FakeSite::new(&world))),
            ),
            (
                workshop::report::REPO,
                ports_fake::person_keep(&report, LOGIN, Arc::new(FakeSite::new(&report))),
            ),
        ],
        cred.clone(),
    );
    Setup {
        d,
        repo,
        port: AtomicU16::new(port),
        cookie: std::sync::Mutex::new(None),
        world,
        hosts: std::sync::Mutex::new(Some(hosts)),
        cred,
    }
}

impl Setup {
    /// serve's HOME, where it writes pi's settings.
    fn home(&self) -> PathBuf {
        self.d.path().join("home")
    }

    fn secrets(&self) -> PathBuf {
        let s = self.d.path().join("secrets");
        std::fs::create_dir_all(&s).unwrap();
        write_mode(&s.join("INDUSTRY_GITHUB_APP_KEY"), &app_key_pem(), 0o600);
        write_mode(&s.join("INDUSTRY_MCP_KEY_ACME_WEB"), fake_mcp::KEY, 0o600);
        write_mode(
            &s.join("INDUSTRY_WORKSHOP_GATE_KEY"),
            "not a real key",
            0o600,
        );
        write_mode(&s.join("INDUSTRY_GITHUB_CLIENT_ID"), "client-id", 0o600);
        write_mode(
            &s.join("INDUSTRY_GITHUB_CLIENT_SECRET"),
            "client-secret",
            0o600,
        );
        s
    }

    /// fake-pi, with its log folder, which the session's clean environment
    /// would not pass; and a fake `ssh` that answers the gate's status.
    fn fakes(&self) {
        self.fakes_with(&fixtures().join("fake-pi"));
    }

    /// `fakes` with a copy of fake-pi, which answers a prompt with the
    /// `pi-turn.jsonl` beside it, so a test can change what pi prints.
    fn fakes_with_own_turn(&self) {
        let bin = self.d.path().join("bin");
        std::fs::copy(fixtures().join("fake-pi"), bin.join("fake-pi")).unwrap();
        std::fs::copy(fixtures().join("pi-turn.jsonl"), bin.join("pi-turn.jsonl")).unwrap();
        self.fakes_with(&bin.join("fake-pi"));
    }

    /// From now on pi answers a prompt with `records`. Moved into place, so
    /// pi never reads half of them.
    fn set_turn(&self, records: &[Value]) {
        let bin = self.d.path().join("bin");
        let text: Vec<String> = records.iter().map(Value::to_string).collect();
        std::fs::write(bin.join("turn.new"), text.join("\n") + "\n").unwrap();
        std::fs::rename(bin.join("turn.new"), bin.join("pi-turn.jsonl")).unwrap();
    }

    fn fakes_with(&self, fake_pi: &Path) {
        let bin = self.d.path().join("bin");
        // Both are run, so both come from `write_exe`: this process never has
        // either open for writing, so a thread forking elsewhere in the test
        // binary cannot hold one and fail its exec.
        write_exe(
            &bin.join("pi"),
            &format!(
                "#!/bin/sh\necho \"$INDUSTRY_WORKSHOP_LISTEN\" >'{log}/listen'\necho \"$MW_MILLWRIGHT_LOGIN\" >'{log}/login'\necho \"$MW_FACTORY_LOGIN\" >'{log}/factory-login'\nFAKE_PI_LOG='{log}' exec '{}' \"$@\"\n",
                fake_pi.display(),
                log = self.d.path().join("log").display(),
            ),
        );
        // Each request the gate is asked is logged, one line a request, so a
        // test can see which reads the workshop made. `factory api` answers
        // as a tehas 2.0 factory, with every feature industry needs, and `factory order` holds the
        // issues it was sent.
        write_exe(
            &bin.join("ssh"),
            &format!(
                "#!/bin/sh\necho \"$*\" >>'{log}/gate'\ncase \"$*\" in\n*' factory api '*) echo '{{\"api\":1,\"repo\":\"acme/acme-web\",\"features\":[\"status\",\"limit\",\"start-order\",\"host-message\",\"refresh-pr\",\"host-start\",\"history\",\"mcp-dashboard-keys\",\"state-move\",\"clean\",\"disk\",\"cycle-writes\",\"settings-rules\",\"status-previews\",\"answer\",\"question\"]}}' ;;\n*' factory order '*) i=$(printf '%s' \"$*\" | sed -n 's/.*--issues \\([0-9,]*\\).*/\\1/p'); echo \"{{\\\"api\\\":1,\\\"state\\\":\\\"ok\\\",\\\"issues\\\":[$i],\\\"only\\\":true,\\\"reason\\\":\\\"industry queue\\\"}}\" ;;\n*) echo '{{\"pools\":[]}}' ;;\nesac\n",
                log = self.d.path().join("log").display(),
            ),
        );
    }

    /// Serves `site` for the factory's repository on the test host's
    /// sockets in place of the plain fake, so a law can fail or slow one
    /// read of the boot.
    fn serve_site(&self, site: Arc<dyn Site>) {
        let report = World::new().named(workshop::report::REPO);
        *self.hosts.lock().unwrap() = Some(Hosts::with_credential(
            &[
                (REPO, site),
                (
                    workshop::report::REPO,
                    ports_fake::person_keep(&report, LOGIN, Arc::new(FakeSite::new(&report))),
                ),
            ],
            self.cred.clone(),
        ));
    }

    fn command(&self, secrets: &Path) -> tokio::process::Command {
        let mut c = tokio::process::Command::from(crate::program::workshop(&self.home()));
        let bin = self.d.path().join("bin");
        let rows = self.hosts.lock().unwrap();
        let rows = rows.as_ref().expect("the test host stands").args();
        c.arg("serve")
            .arg("--repo")
            .arg(&self.repo)
            .arg("--state")
            .arg(self.d.path().join("state"))
            .arg("--secrets")
            .arg(secrets)
            .arg("--pi")
            .arg(bin.join("pi"))
            .arg("--github-web")
            .arg(GITHUB_WEB)
            .args(rows)
            .env(
                "PATH",
                format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        c
    }

    async fn ask(&self, method: &str, path: &str, body: Option<Value>) -> (u16, String) {
        let cookie = self.cookie.lock().unwrap().clone();
        let (status, _, body) = self
            .request(method, "chat.tehas", path, cookie.as_deref(), body)
            .await;
        (status, body)
    }

    /// One request as a browser sends it: the status, the headers and the body.
    async fn request(
        &self,
        method: &str,
        host: &str,
        path: &str,
        cookie: Option<&str>,
        body: Option<Value>,
    ) -> (u16, hyper::HeaderMap, String) {
        let stream = TcpStream::connect(("127.0.0.1", self.port()))
            .await
            .unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", host)
            .header("x-viewer", "w1");
        if let Some(c) = cookie {
            req = req.header("cookie", c);
        }
        let req = req
            .body(Full::new(Bytes::from(
                body.map(|b| b.to_string()).unwrap_or_default(),
            )))
            .unwrap();
        let resp = tx.send_request(req).await.unwrap();
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        (status, headers, String::from_utf8_lossy(&body).into_owned())
    }

    /// Asks an annex route at the door, naming the annex and giving one
    /// key (#2261). The status and the body, as the door answered.
    async fn door_ask(&self, key: &str) -> (u16, String) {
        self.door_ask_at(key, "/annex/obeya/serves").await
    }

    /// `GET path` at Obeya's door with `key`, as Obeya asks with no session.
    async fn door_ask_at(&self, key: &str, path: &str) -> (u16, String) {
        let stream = TcpStream::connect(("127.0.0.1", self.port()))
            .await
            .unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let req = Request::builder()
            .method("GET")
            .uri(path)
            .header("host", "industry.tehas")
            .header("x-industry-annex", "obeya")
            .header("x-industry-annex-key", key)
            .body(Full::new(Bytes::new()))
            .unwrap();
        let resp = tx.send_request(req).await.unwrap();
        let status = resp.status().as_u16();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    /// Signs in on the chat's site as GitHub's web flow does: the button,
    /// which sets the nonce, GitHub's answer with the state workshop gave,
    /// and the session cookie workshop sets. Returns the status and the
    /// cookie as a browser would send it back.
    async fn sign_in(&self, code: &str) -> (u16, Option<String>) {
        self.sign_in_on("chat.tehas", code).await
    }

    /// The same on `host`.
    async fn sign_in_on(&self, host: &str, code: &str) -> (u16, Option<String>) {
        let (start, nonce) = self.start_sign_in(host).await;
        let (status, headers, _) = self
            .request(
                "GET",
                host,
                &format!("/auth/callback?code={code}&state={start}"),
                Some(&nonce),
                None,
            )
            .await;
        let cookie = headers
            .get_all("set-cookie")
            .iter()
            .map(|c| c.to_str().unwrap().split(';').next().unwrap().to_owned())
            .find(|c| c.starts_with("industry_session=") && c.len() > "industry_session=".len());
        (status, cookie)
    }

    /// The button on `host`: the state GitHub is sent, and the nonce cookie
    /// as the browser sends it back.
    async fn start_sign_in(&self, host: &str) -> (String, String) {
        let (status, headers, body) = self
            .request("GET", host, "/auth/signin?back=%2F", None, None)
            .await;
        assert_eq!(status, 303, "{body}");
        let to = headers["location"].to_str().unwrap().to_owned();
        assert!(
            to.contains(&format!(
                "redirect_uri=https%3A%2F%2F{host}%2Fauth%2Fcallback"
            )),
            "{to}"
        );
        let state = to
            .split("state=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap()
            .to_owned();
        let nonce = headers["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned();
        assert!(nonce.starts_with("industry_signin="), "{nonce}");
        (state, nonce)
    }

    /// A sign-out POST as a browser sends it, with its `Origin`.
    async fn signout(&self, host: &str, cookie: &str, origin: Option<&str>) -> (u16, String) {
        let stream = TcpStream::connect(("127.0.0.1", self.port()))
            .await
            .unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method("POST")
            .uri("/auth/signout")
            .header("host", host)
            .header("cookie", cookie);
        if let Some(o) = origin {
            req = req.header("origin", o);
        }
        let resp = tx
            .send_request(req.body(Full::new(Bytes::new())).unwrap())
            .await
            .unwrap();
        let status = resp.status().as_u16();
        let set = resp
            .headers()
            .get("set-cookie")
            .map(|c| c.to_str().unwrap().to_owned())
            .unwrap_or_default();
        (status, set)
    }

    fn port(&self) -> u16 {
        self.port.load(Ordering::SeqCst)
    }

    /// Starts serve and returns once it says it is listening, which it says
    /// only after it bound the port: before then, whatever answers there is
    /// another test's server. `free_port` gives a port that was free a moment
    /// ago, and another test can bind it first, so when serve cannot listen
    /// there it starts again on another one, as `free_port` asks.
    async fn serve(&self, secrets: &Path) -> Served {
        self.serve_with(secrets, &[]).await
    }

    /// `serve` with `env` set too, in the child alone.
    async fn serve_with(&self, secrets: &Path, env: &[(&str, &OsStr)]) -> Served {
        let toml = self.repo.join("industry.toml");
        for _ in 0..10 {
            let mut child = self
                .command(secrets)
                .envs(env.iter().copied())
                .spawn()
                .unwrap();
            let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
            let mut said = String::new();
            let listening = tokio::time::timeout(Duration::from_secs(30), async {
                while let Some(line) = lines.next_line().await.unwrap() {
                    said.push_str(&line);
                    said.push('\n');
                    if line.starts_with("industry-workshop: listening on ") {
                        return true;
                    }
                }
                false
            })
            .await
            .unwrap_or_else(|_| panic!("industry-workshop did not listen: {said}"));
            if listening {
                return Served { child, said, lines };
            }
            assert!(
                said.contains("Address already in use"),
                "industry-workshop ended before it listened: {said}"
            );
            let _ = child.wait().await;
            let (old, new) = (self.port(), free_port());
            let text = std::fs::read_to_string(&toml).unwrap().replace(
                &format!("listen = \"127.0.0.1:{old}\"\n"),
                &format!("listen = \"127.0.0.1:{new}\"\n"),
            );
            std::fs::write(&toml, text).unwrap();
            self.port.store(new, Ordering::SeqCst);
        }
        panic!("industry-workshop found no free port in ten tries");
    }

    /// Signs in once serve listens, and keeps the session cookie for `ask`.
    async fn up(&self) {
        let (status, cookie) = self.sign_in("good").await;
        assert_eq!(status, 303, "the sign-in did not go through");
        *self.cookie.lock().unwrap() = cookie;
    }
}

/// A running serve: killed when dropped. `said` is what it printed to stderr
/// up to "listening on", and `lines` the rest.
struct Served {
    child: Child,
    said: String,
    lines: Lines<BufReader<ChildStderr>>,
}

impl Served {
    /// Stops serve and returns all it printed to stderr.
    async fn stop(mut self) -> String {
        self.child.kill().await.unwrap();
        let mut said = self.said;
        while let Ok(Some(line)) = self.lines.next_line().await {
            said.push_str(&line);
            said.push('\n');
        }
        said
    }
}

#[tokio::test]
async fn without_chat_is_78() {
    let s = setup("http://127.0.0.1:9/mcp");
    std::fs::write(
        s.repo.join("industry.toml"),
        std::fs::read_to_string(s.repo.join("industry.toml"))
            .unwrap()
            .split("\n[workshop]")
            .next()
            .unwrap(),
    )
    .unwrap();
    s.fakes();
    let out = s.command(&s.secrets()).output().await.unwrap();
    assert_eq!(out.status.code(), Some(78));
    assert!(String::from_utf8_lossy(&out.stderr).contains("[workshop]"));
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

#[tokio::test]
async fn a_relay_that_is_not_loopback_http_is_64_before_pi_starts() {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    for relay in [
        "http://192.0.2.1:47810",
        "https://127.0.0.1:47810",
        "http://127.0.0.1:47810/main",
        "127.0.0.1:47810",
    ] {
        let out = s
            .command(&s.secrets())
            .arg("--relay")
            .arg(relay)
            .output()
            .await
            .unwrap();
        assert_eq!(out.status.code(), Some(64), "{relay}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("--relay"),
            "{relay}"
        );
    }
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

/// The hidden rows file argument is the test host's to give, no person's:
/// the usage the program prints when its arguments do not parse never
/// names it.
#[tokio::test]
async fn the_help_never_names_the_rows_argument() {
    let d = dir();
    let home = d.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let out = tokio::process::Command::from(crate::program::workshop(&home))
        .stdin(Stdio::null())
        .output()
        .await
        .unwrap();
    assert_eq!(out.status.code(), Some(64));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("usage: industry-workshop serve"), "{err}");
    assert!(!err.contains("--adapter-rows"), "{err}");
}

/// What a start that ends before anything runs opened: no chat port
/// standing, and no pi started.
fn assert_opened_nothing(s: &Setup) {
    assert!(
        std::net::TcpStream::connect(("127.0.0.1", s.port())).is_err(),
        "the chat's port stands, so serve opened it"
    );
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

/// The hidden rows file argument given twice is an argument given twice:
/// its reason on stderr, 64, and nothing opened.
#[tokio::test]
async fn the_rows_argument_given_twice_is_64_and_opens_nothing() {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let out = s
        .command(&s.secrets())
        .arg("--adapter-rows")
        .arg(s.d.path().join("other-rows.json"))
        .output()
        .await
        .unwrap();
    assert_eq!(out.status.code(), Some(64));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("--adapter-rows"), "{err}");
    assert_opened_nothing(&s);
}

/// The hidden rows file argument without a value names a file nowhere:
/// the same 64 and the same nothing opened.
#[tokio::test]
async fn the_rows_argument_without_a_value_is_64_and_opens_nothing() {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let out = s
        .command(&s.secrets())
        .arg("--adapter-rows")
        .output()
        .await
        .unwrap();
    assert_eq!(out.status.code(), Some(64));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("--adapter-rows"), "{err}");
    assert_opened_nothing(&s);
}

#[tokio::test]
async fn missing_or_open_secrets_are_78_before_pi_starts() {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    std::fs::remove_file(secrets.join("INDUSTRY_MCP_KEY_ACME_WEB")).unwrap();
    std::fs::set_permissions(
        secrets.join("INDUSTRY_WORKSHOP_GATE_KEY"),
        std::fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    let out = s.command(&secrets).output().await.unwrap();
    assert_eq!(out.status.code(), Some(78));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("INDUSTRY_MCP_KEY_ACME_WEB"), "{err}");
    assert!(err.contains("INDUSTRY_WORKSHOP_GATE_KEY"), "{err}");
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

#[tokio::test]
async fn a_gateway_key_beside_the_chats_secrets_is_78_before_pi_starts() {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    // pi runs as the chat's user, so it could read a key left here.
    write_mode(
        &secrets.join("INDUSTRY_GATEWAY_KEY_MILLWRIGHT"),
        GATEWAY_KEY,
        0o600,
    );
    let out = s.command(&secrets).output().await.unwrap();
    assert_eq!(out.status.code(), Some(78));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("INDUSTRY_GATEWAY_KEY_MILLWRIGHT"), "{err}");
    assert!(!err.contains(GATEWAY_KEY), "{err}");
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

#[tokio::test]
async fn serves_a_factory_end_to_end() {
    let mcp = fake_mcp::start(
        fake_mcp::Script::default()
            .tool(
                FactoryTool::Status.name(),
                json!({"status": "pass", "cycles": []}),
            )
            .tool(
                FactoryTool::Events.name(),
                json!({"events": [], "next": "c1"}),
            ),
    );
    let s = setup(&mcp.url);
    // Issue 9, open and ready, as the board's question of the open work
    // reads it: the World holds it with its label, and the World names its
    // repository, as the read gate of tehas-app/tehas-industry#2943 asks
    // the facts to.
    ports_fake::put(
        &s.world,
        &json!({"number": 9, "title": "Fix <b>map</b>", "state": "OPEN",
                "labels": {"nodes": [{"name": "tehas:ready"}]}}),
    );
    s.fakes();
    let secrets = s.secrets();
    let _served = s.serve(&secrets).await;
    s.up().await;

    let (status, body) = s.ask("GET", "/api/factories", None).await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!([{"name": "acme-web", "waiting": false, "repo": "acme/acme-web",
                "origin": "http://acme-web.tehas",
                "tickets": "http://industry.tehas/f/acme-web/t/"}])
    );

    // The factory's own site answers the host bridge, with its ticket pages.
    let (status, headers, body) = s
        .request("GET", "acme-web.tehas", "/host/bridge.json", None, None)
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(headers["cache-control"], "no-store");
    let bridge: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(bridge["ticketLink"], "/host/ticket/{n}", "{body}");
    // The dashboard's ticket link goes on to the ticket's page in the
    // shell on the landing site, which holds the session (#2098); the
    // factory's own site sets no cookie.
    let (status, headers, _) = s
        .request("GET", "acme-web.tehas", "/host/ticket/9", None, None)
        .await;
    assert_eq!(status, 303);
    assert_eq!(
        headers["location"], "http://industry.tehas/f/acme-web/t/9",
        "{headers:?}"
    );
    assert!(headers.get("set-cookie").is_none(), "{headers:?}");

    // The queue is read from GitHub, and the rule's ranking goes to the
    // factory as its start order.
    let mut q = Value::Null;
    for _ in 0..200 {
        q = serde_json::from_str(&s.ask("GET", "/api/acme-web/queue", None).await.1).unwrap();
        if !q["view"].is_null() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(q["view"]["loose"]["9"]["title"], "Fix <b>map</b>", "{q}");
    assert_eq!(q["next"], json!([9]));
    assert!(
        gate_asked(&s).contains("factory order acme-web --issues 9 --only"),
        "{}",
        gate_asked(&s)
    );

    // A message reaches pi and its reply comes back as a line.
    let (status, _) = s
        .ask("POST", "/api/acme-web/say", Some(json!({"text": "hello"})))
        .await;
    assert_eq!(status, 200);
    let mut texts = Vec::new();
    for _ in 0..200 {
        let lines: Value =
            serde_json::from_str(&s.ask("GET", "/api/acme-web/lines?after=0", None).await.1)
                .unwrap();
        texts = lines
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["line"]["text"].as_str().unwrap_or("").to_owned())
            .collect();
        if texts.iter().any(|t| t == REPLY) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(texts.iter().any(|t| t == REPLY), "{texts:?}");

    // pi was told where the server is, and its gh has the App's token.
    let listen = std::fs::read_to_string(s.d.path().join("log/listen")).unwrap();
    assert_eq!(listen.trim(), format!("127.0.0.1:{}", s.port()));
    // Its own login is the App's, as the site says who the App is: the
    // word the App's own account answers `Identity::me` with (I-P15b).
    let login = std::fs::read_to_string(s.d.path().join("log/login")).unwrap();
    assert_eq!(login.trim(), tehas_ports::fake::FACTORY);
    // The factory's bot is the same app.
    let factory = std::fs::read_to_string(s.d.path().join("log/factory-login")).unwrap();
    assert_eq!(factory.trim(), tehas_ports::fake::FACTORY);
    let hosts = std::fs::read_to_string(s.d.path().join("state/gh/hosts.yml")).unwrap();
    assert!(hosts.contains(TOKEN));
}

/// pi's settings are written under the HOME serve is given, and so never
/// under the user's real home when a test runs serve.
#[tokio::test]
async fn pi_s_settings_are_written_under_serve_s_home() {
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    s.fakes();
    let secrets = s.secrets();
    let _served = s.serve(&secrets).await;
    let settings = s.home().join(".pi/agent/settings.json");
    let mut doc = Value::Null;
    for _ in 0..600 {
        if let Ok(text) = std::fs::read_to_string(&settings)
            && let Ok(v) = serde_json::from_str::<Value>(&text)
        {
            doc = v;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        doc["shellPath"],
        env!("CARGO_BIN_EXE_industry-workshop"),
        "{}: {doc}",
        settings.display()
    );
}

/// A variable that is not Unicode stops nothing, whether pi would get it or
/// not. One of the four is left out, and the others still reach pi.
#[tokio::test]
async fn serve_starts_pi_when_a_variable_is_not_unicode() {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let bad = OsStr::from_bytes(b"bad-\xff");
    let env = [
        ("LANG", bad),
        ("INDUSTRY_TEST_UNRELATED", bad),
        ("USER", OsStr::new("ann")),
    ];
    let _served = s.serve_with(&s.secrets(), &env).await;

    let pid = s.d.path().join("log/pid-1");
    let mut environ = Vec::new();
    for _ in 0..200 {
        if let Ok(pid) = std::fs::read_to_string(&pid)
            && let Ok(e) = std::fs::read(format!("/proc/{}/environ", pid.trim()))
            && !e.is_empty()
        {
            environ = e;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let vars: Vec<&[u8]> = environ.split(|b| *b == 0).collect();
    let has = |start: &str| vars.iter().any(|v| v.starts_with(start.as_bytes()));
    assert!(has("PATH="), "pi was started with its PATH");
    assert!(vars.contains(&format!("HOME={}", s.home().display()).as_bytes()));
    assert!(vars.contains(&b"USER=ann".as_slice()));
    assert!(!has("LANG="), "a value that is not Unicode is left out");
    assert!(!has("INDUSTRY_TEST_UNRELATED="), "never pi's to read");
}

/// `redact::Known` has tests of its own. This one is of the wiring: that what serve
/// reads and what it mints reach the session's `Known`.
#[tokio::test]
async fn serve_keeps_each_secret_it_holds_out_of_what_the_chat_writes() {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes_with_own_turn();
    let secrets = s.secrets();
    write_mode(&secrets.join("INDUSTRY_MCP_KEY_ACME_WEB"), MCP_KEY, 0o600);
    let _served = s.serve(&secrets).await;
    s.up().await;

    // pi cannot read a token before it is written, so neither does this.
    let hosts = s.d.path().join("state/gh/hosts.yml");
    for _ in 0..200 {
        if std::fs::read_to_string(&hosts).is_ok_and(|h| h.contains(TOKEN)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let pem = std::fs::read_to_string(secrets.join("INDUSTRY_GITHUB_APP_KEY")).unwrap();
    let gate = std::fs::read_to_string(secrets.join("INDUSTRY_WORKSHOP_GATE_KEY")).unwrap();
    let printed = format!("printed: {MCP_KEY} {} {gate} {pem}", TOKEN);
    let content = json!([{"type": "text", "text": printed}]);
    s.set_turn(&[
        json!({"type": "response", "command": "prompt", "success": true,
               "data": {"disposition": "started"}}),
        json!({"type": "tool_execution_start", "toolName": "bash",
               "args": {"command": "cat secrets"}}),
        json!({"type": "tool_execution_end", "toolName": "bash",
               "result": {"content": content}}),
        json!({"type": "message_update",
               "assistantMessageEvent": {"type": "text_delta", "delta": printed}}),
        json!({"type": "message_end", "message": {"role": "assistant",
               "stopReason": "stop", "content": content}}),
        json!({"type": "agent_settled"}),
    ]);

    let (status, _) = s
        .ask("POST", "/api/acme-web/say", Some(json!({"text": "hello"})))
        .await;
    assert_eq!(status, 200);
    let mut lines = String::new();
    for _ in 0..200 {
        lines = s.ask("GET", "/api/acme-web/lines?after=0", None).await.1;
        if lines.contains("printed:") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(lines.contains("printed:"), "{lines}");
    let transcript =
        std::fs::read_to_string(s.d.path().join("state/transcripts/acme-web.jsonl")).unwrap();
    assert!(transcript.contains("printed:"), "{transcript}");

    // A shorter line of a key is not looked for alone: see `scrub`.
    let mut held = vec![MCP_KEY, TOKEN, gate.as_str()];
    held.extend(pem.lines().filter(|l| l.len() >= 16));
    assert!(held.len() > 3, "the key has no line to look for");
    for secret in held {
        assert!(!transcript.contains(secret), "{secret}: {transcript}");
        assert!(!lines.contains(secret), "{secret}: {lines}");
    }
}

// --- The sign-in (spec 2026-11-05-ticket-state.md, "Sign-in") ---------------

#[tokio::test]
async fn without_a_sign_in_pages_are_the_signin_page_and_data_is_401() {
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    // The read gate (#2943) opens a known factory's page to anyone once
    // GitHub's word says its repository is public. This law is about the
    // sign-in's own answers, so the repository carries GitHub's word of a
    // private one: the gate's answer stands as it did before the rule.
    s.world.clone().private();
    s.fakes();
    let secrets = s.secrets();
    let _served = s.serve(&secrets).await;
    s.up().await;
    for (host, path) in [
        ("industry.tehas", "/"),
        ("industry.tehas", "/factory/acme-web"),
    ] {
        let (status, _, body) = s.request("GET", host, path, None, None).await;
        assert_eq!(status, 200, "{host}{path}");
        assert!(body.contains("Sign in with GitHub"), "{host}{path}");
        assert!(body.contains("href=\"/auth/signin?back="), "{host}{path}");
    }
    // The chat's pages ask the landing site, where a person signs in.
    let (status, headers, _) = s.request("GET", "chat.tehas", "/", None, None).await;
    assert_eq!(status, 303);
    let to = headers["location"].to_str().unwrap();
    assert!(
        to.starts_with("http://industry.tehas/auth/pass?state="),
        "{to}"
    );
    for (host, path) in [
        ("industry.tehas", "/usage.json"),
        ("industry.tehas", "/live"),
        ("chat.tehas", "/api/factories"),
        ("chat.tehas", "/api/acme-web/queue"),
        ("chat.tehas", "/api/acme-web/lines?after=0"),
    ] {
        let (status, _, _) = s.request("GET", host, path, None, None).await;
        assert_eq!(status, 401, "{host}{path}");
    }
    // The assets the sign-in page needs are served to anyone.
    for path in ["/favicon.svg", "/tehas-logotype.svg"] {
        let (status, _, _) = s.request("GET", "industry.tehas", path, None, None).await;
        assert_eq!(status, 200, "{path}");
    }
    // Signed in, the same page is the page.
    let (status, body) = s.ask("GET", "/api/factories", None).await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn a_sign_in_with_a_bad_state_or_code_opens_no_session() {
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    s.fakes();
    let secrets = s.secrets();
    let _served = s.serve(&secrets).await;
    s.up().await;
    let (status, headers, _) = s
        .request(
            "GET",
            "industry.tehas",
            &format!("/auth/callback?code=good&state={}", "0".repeat(64)),
            None,
            None,
        )
        .await;
    assert_eq!(status, 400);
    assert!(headers.get("set-cookie").is_none());
    let (status, cookie) = s.sign_in("bad").await;
    assert_eq!(status, 400);
    assert_eq!(cookie, None);
}

#[tokio::test]
async fn a_state_is_used_once_and_only_by_the_browser_that_started_it() {
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    s.fakes();
    let secrets = s.secrets();
    let _served = s.serve(&secrets).await;
    s.up().await;
    let host = "chat.tehas";
    // Someone else's callback, handed to a person: no nonce, no session.
    let (state, _) = s.start_sign_in(host).await;
    let path = format!("/auth/callback?code=good&state={state}");
    let (status, _, _) = s.request("GET", host, &path, None, None).await;
    assert_eq!(status, 400);
    // The right browser, once.
    let (state, nonce) = s.start_sign_in(host).await;
    let path = format!("/auth/callback?code=good&state={state}");
    let (first, _, _) = s.request("GET", host, &path, Some(&nonce), None).await;
    let (again, _, _) = s.request("GET", host, &path, Some(&nonce), None).await;
    assert_eq!((first, again), (303, 400));
    // A state started on one site is not taken on the other.
    let (state, nonce) = s.start_sign_in("industry.tehas").await;
    let path = format!("/auth/callback?code=good&state={state}");
    let (status, _, _) = s.request("GET", host, &path, Some(&nonce), None).await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn signout_forgets_the_session_from_the_site_only() {
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    s.fakes();
    let secrets = s.secrets();
    let _served = s.serve(&secrets).await;
    s.up().await;
    let cookie = s.cookie.lock().unwrap().clone().unwrap();
    let host = "chat.tehas";
    let (status, _) = s.signout(host, &cookie, Some("http://evil.example")).await;
    assert_eq!(status, 403);
    let (status, _, _) = s
        .request("GET", host, "/api/factories", Some(&cookie), None)
        .await;
    assert_eq!(status, 200, "a sign-out from another site changed nothing");
    let (status, set) = s.signout(host, &cookie, Some("http://chat.tehas")).await;
    assert_eq!(status, 303);
    assert!(set.contains("Max-Age=0"), "{set}");
    let (status, _, _) = s
        .request("GET", host, "/api/factories", Some(&cookie), None)
        .await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn a_token_is_never_in_the_state_or_the_output() {
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    s.fakes();
    let secrets = s.secrets();
    let served = s.serve(&secrets).await;
    s.up().await;
    let _ = s.ask("GET", "/api/factories", None).await;
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out)
            } else {
                out.push(p)
            }
        }
    }
    // The person's token is held in memory alone (I-P15b): neither it nor
    // the App's words reach a file under the state folder, or serve's own
    // output.
    let said = served.stop().await;
    assert!(!said.contains(PERSON_TOKEN), "{said}");
    let mut files = Vec::new();
    walk(&s.d.path().join("state"), &mut files);
    for f in files {
        let bytes = std::fs::read(&f).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains(USER_TOKEN), "{}", f.display());
        assert!(!text.contains(PERSON_TOKEN), "{}", f.display());
        assert!(!text.contains("client-secret"), "{}", f.display());
    }
    // The row's credential host took the code and the https back, and
    // nothing else that could name the person's credential: the token is
    // its answer, never a question.
    let asked = s
        .cred
        .asked
        .lock()
        .unwrap()
        .iter()
        .map(|(code, back)| format!("{code} {back}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(asked.contains("good"), "the trade: {asked}");
    assert!(!asked.contains(PERSON_TOKEN), "{asked}");
}

#[tokio::test]
async fn the_agent_shell_holds_no_token_and_no_adapter_socket() {
    // The environment the agent's shell (pi) inherits is the boot's own,
    // scrubbed and never carrying the session token; and its open files
    // are only the ones the boot opened for it: the person's token rides
    // once, on the pass call to the adapter host, whose sockets belong to
    // the workshop alone and are never handed down (I-P15b).
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    s.fakes();
    let secrets = s.secrets();
    let served = s.serve(&secrets).await;
    s.up().await;
    // A read as the person, so the lender has lent the token to the
    // adapter host and the pass has opened its socket once.
    let cookie = s.cookie.lock().unwrap().clone().unwrap();
    let _ = s
        .request(
            "GET",
            "industry.tehas",
            "/f/acme-web/t/9",
            Some(&cookie),
            None,
        )
        .await;
    let pid = s.d.path().join("log/pid-1");
    let mut child_pid = String::new();
    for _ in 0..200 {
        if let Ok(p) = std::fs::read_to_string(&pid) {
            child_pid = p.trim().to_owned();
            if !child_pid.is_empty() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!child_pid.is_empty(), "pi did not start");
    let environ = std::fs::read(format!("/proc/{child_pid}/environ")).unwrap();
    assert!(
        !environ
            .windows(PERSON_TOKEN.len())
            .any(|w| w == PERSON_TOKEN.as_bytes()),
        "the person's token reached pi's environment"
    );
    // The sockets open in pi are none of the workshop's: the pass's
    // adapter socket, the workshop's listener, and the test host's
    // sockets all belong to the workshop's own file table.
    fn sockets(pid: &str) -> std::collections::HashSet<String> {
        std::fs::read_dir(format!("/proc/{pid}/fd"))
            .unwrap()
            .flatten()
            .filter_map(|e| {
                let target = std::fs::read_link(e.path()).ok()?;
                let target = target.to_string_lossy().into_owned();
                target.starts_with("socket:").then_some(target)
            })
            .collect()
    }
    let mine = sockets(&served.child.id().expect("the workshop's pid").to_string());
    let theirs = sockets(&child_pid);
    let shared: Vec<_> = mine.intersection(&theirs).collect();
    assert!(
        shared.is_empty(),
        "pi holds the workshop's sockets: {shared:?}"
    );
}

#[tokio::test]
async fn without_the_sign_in_s_secrets_or_url_is_78_before_pi_starts() {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    std::fs::remove_file(secrets.join("INDUSTRY_GITHUB_CLIENT_ID")).unwrap();
    let toml = std::fs::read_to_string(s.repo.join("industry.toml")).unwrap();
    std::fs::write(
        s.repo.join("industry.toml"),
        toml.replace("url = \"http://industry.tehas\"\n", ""),
    )
    .unwrap();
    let out = s.command(&secrets).output().await.unwrap();
    assert_eq!(out.status.code(), Some(78));
    let err = String::from_utf8_lossy(&out.stderr);
    // The refusal names the spelling 2.3 keeps reading.
    assert!(err.contains("INDUSTRY_ADAPTER_CLIENT_ID"), "{err}");
    assert!(err.contains("[workshop] url is needed"), "{err}");
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

/// The location the sign-in button sends a person to, on a workshop with
/// the sign-in's client secret files gone.
async fn signin_location() -> (String, String) {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    for name in [
        "INDUSTRY_GITHUB_CLIENT_SECRET",
        "INDUSTRY_ADAPTER_CLIENT_SECRET",
    ] {
        let _ = std::fs::remove_file(secrets.join(name));
    }
    let served = s.serve(&secrets).await;
    s.up().await;
    let (status, headers, _) = s
        .request("GET", "industry.tehas", "/auth/signin?back=%2F", None, None)
        .await;
    assert_eq!(status, 303);
    let to = headers["location"].to_str().unwrap().to_owned();
    (to, served.stop().await)
}

#[tokio::test]
async fn sign_in_needs_the_client_id_and_no_secret() {
    // The workshop needs the client id for the link, and holds no secret
    // of its own for the sign-in: the code is traded on the row's
    // credential host, which asks none of the workshop (I-P15b, #2926).
    // The client secret files are gone, and the sign-in still goes
    // through.
    let (to, err) = signin_location().await;
    assert!(to.contains("client_id=client-id"), "{to}");
    assert!(!err.contains("CLIENT_SECRET"), "{err}");
}

/// The project id the row's site answers of `REPO`, as its own facts give
/// it. The mint answer carries the same one, and `the_rig_mints...` pins it
/// to what the row's site says, so the rig answers the truth about the
/// project it stands for.
const PROJECT_ID: &str = "project-1";

/// The row's adapter host answering the credential port: it records the
/// code and the back it was asked with, answers the good code with the
/// person these laws sign in as and their token with its end, mints the
/// App's token over the home under the scope it was asked for, and refuses
/// any other code and a mint for no scope, as the host refuses a code it
/// never took and a mint for nothing. No web exchange stands anywhere on
/// this road (I-P15b).
#[derive(Default)]
struct CredHost {
    /// Each `signed_in` ask: the code and the back, in the clear words of
    /// the question only. The answer's token is never a question.
    asked: std::sync::Mutex<Vec<(String, String)>>,
    /// Each `mint` ask: the scope word of the question alone, empty when
    /// the args carried no scope. The answered token is never a question.
    mints: std::sync::Mutex<Vec<String>>,
}

impl tehas_adapter_api::credential::CredentialHost for CredHost {
    fn credential(
        &self,
        _socket: tehas_adapter_api::sockets::Socket,
        method: tehas_adapter_api::credential::Method,
        args: &tehas_adapter_api::credential::Args,
        _for_project: Option<&str>,
        _at: Option<tehas_ports::At>,
        _desk: &tehas_adapter_api::lend::Desk,
    ) -> Result<tehas_adapter_api::frame::Item, tehas_ports::Outcome> {
        use tehas_adapter_api::credential::{Method, end_mint, end_signed_in};
        match method {
            Method::Mint => {
                // The ask goes down first, its scope word alone, as the
                // sign-in arm records its asks: the answered token is
                // never a question.
                self.mints.lock().unwrap().push(
                    args.scope
                        .and_then(tehas_adapter_api::words::scope_word)
                        .unwrap_or_default()
                        .to_owned(),
                );
                let Some(scope) = args.scope else {
                    // A mint for nothing: refused, as the real host
                    // refuses a mint whose args name no scope.
                    return Err(tehas_ports::Outcome::Refused(tehas_ports::Refusal::Invalid));
                };
                // The honest stand-in of a host that holds the App and its
                // upstream: the App token these laws wait for, under the
                // scope it was asked for, over the home repository, with
                // the id the row's own facts give it.
                end_mint(&tehas_ports::Minted::new(
                    tehas_ports::Token::new(
                        tehas_ports::Secret::new(TOKEN),
                        tehas_ports::At::new(4_000_000_000),
                    ),
                    scope,
                    tehas_ports::ProjectName::new(REPO),
                    tehas_ports::ProjectId::new(PROJECT_ID),
                ))
                .ok_or(tehas_ports::Outcome::Unread(tehas_ports::Unread::Malformed))
            }
            Method::SignedIn => {
                let code = args.code.as_ref().map_or("", |c| c.expose()).to_owned();
                self.asked
                    .lock()
                    .unwrap()
                    .push((code.clone(), args.back.clone().unwrap_or_default()));
                if code != "good" {
                    // A code this host never took: refused, as the real
                    // host refuses it before anything is answered.
                    return Err(tehas_ports::Outcome::Forbidden);
                }
                let mut account = tehas_ports::Account::new(
                    tehas_ports::Realm::CodeHost,
                    tehas_ports::Login::new(LOGIN),
                    tehas_ports::AccountKind::Person,
                );
                account.id = Some(tehas_ports::AccountId::new("7"));
                Ok(end_signed_in(&tehas_ports::SignedIn::new(
                    account,
                    tehas_ports::Token::new(
                        tehas_ports::Secret::new(PERSON_TOKEN),
                        tehas_ports::At::new(4_000_000_000),
                    ),
                )))
            }
            _ => Err(tehas_ports::Outcome::Refused(
                tehas_ports::Refusal::Unsupported,
            )),
        }
    }
}

/// The rig's mint arm, asked directly: it answers the App token these
/// laws wait for, under the scope it was asked for, over the home the row
/// stands for, with the id the row's own site gives it, and records the
/// ask as the sign-in arm records its asks. A mint whose args name no
/// scope is refused, as the host refuses a mint for nothing.
#[test]
fn the_rig_mints_the_app_token_and_refuses_a_mint_for_nothing() {
    use tehas_adapter_api::credential::{Args, CredentialHost, Method, of_mint};
    let cred = CredHost::default();
    let ask = |scope: Option<tehas_ports::Scope>| Args {
        scope,
        name: None,
        code: None,
        back: None,
    };
    let desk = tehas_adapter_api::lend::Desk::new(tehas_adapter_api::lend::RENEW);
    let console = tehas_adapter_api::sockets::Socket::Console;
    let answered = cred
        .credential(
            console,
            Method::Mint,
            &ask(Some(tehas_ports::Scope::Agent)),
            None,
            None,
            &desk,
        )
        .expect("the rig answers a mint over the home");
    let minted = of_mint(&answered).expect("the end reads back as the port's reader reads it");
    assert_eq!(
        minted.token.secret.expose(),
        TOKEN,
        "the App token the laws wait for"
    );
    assert_eq!(
        minted.scope,
        tehas_ports::Scope::Agent,
        "the scope it was asked under"
    );
    assert_eq!(minted.project.as_str(), REPO, "the home the row stands for");
    // The rig tells the truth about the row it stands for: the id is the
    // one the row's own site answers of the same project.
    assert_eq!(minted.id, World::new().named(REPO).project_id());
    assert_eq!(
        *cred.mints.lock().unwrap(),
        vec!["agent".to_string()],
        "the ask, its scope word alone"
    );
    // A mint for nothing: refused, as the real host refuses it, and the
    // ask still stands recorded.
    let refused = cred
        .credential(console, Method::Mint, &ask(None), None, None, &desk)
        .expect_err("a mint for no scope is refused");
    assert_eq!(
        refused,
        tehas_ports::Outcome::Refused(tehas_ports::Refusal::Invalid),
        "the rig refuses a mint that names no scope"
    );
    assert_eq!(
        *cred.mints.lock().unwrap(),
        vec!["agent".to_string(), String::new()],
        "a refused ask is recorded too, as a refused code is"
    );
}

#[tokio::test]
async fn the_sign_in_trades_the_code_on_the_rows_credential_port() {
    // `signin/exchange` stands on the adapter listener alone: the workshop
    // opens the credential port of the home's row and trades the code
    // there, once, with the https back; the session opens with the
    // account and the token the row's host answered (I-P15b, #2926). No
    // web exchange stands anywhere on this road.
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    s.world.clone().ticket(9, |t| t.title("nine").author(LOGIN));
    s.fakes();
    let secrets = s.secrets();
    let served = s.serve(&secrets).await;
    s.up().await;
    // `up` signed in once already; clear what the host saw, so what it
    // sees now is this trade alone.
    s.cred.asked.lock().unwrap().clear();
    let (status, cookie) = s.sign_in("good").await;
    assert_eq!(
        status, 303,
        "the sign-in must finish on the credential port"
    );
    let cookie = cookie.expect("the session cookie");
    // The row's host saw the trade, once: the code and the https back.
    // Nothing of the answer rode the question.
    let asked = s.cred.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].0, "good", "the code, once, in the clear");
    assert_eq!(asked[0].1, "https://chat.tehas/auth/callback", "the back");
    assert!(!asked[0].1.contains(PERSON_TOKEN), "{asked:?}");
    // The session is the person the row's host answered, and it stands:
    // a press reads through the seam as them.
    let (status, _, _) = s
        .request(
            "GET",
            "industry.tehas",
            "/f/acme-web/t/9",
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(status, 200, "the signed-in ticket page");
    served.stop().await;
}

#[tokio::test]
async fn a_refused_trade_names_its_kind_on_the_workshop_line_and_nothing_else() {
    // The rig's host refuses a code it never took, as the real host does.
    // The person keeps the one plain sentence; the operator's line names
    // the refusal's kind, and nothing of the trade rides it (I-P15b, #2926).
    const REFUSED: &str = "The sign-in did not finish. Try again.";
    const LINE: &str = "industry-workshop: the sign-in's row: this actor may not do this";
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    let served = s.serve(&secrets).await;
    let (state, nonce) = s.start_sign_in("chat.tehas").await;
    let path = format!("/auth/callback?code=no-such-code&state={state}");
    let got = s.request("GET", "chat.tehas", &path, Some(&nonce), None);
    let (status, _, page) = got.await;
    assert_eq!(status, 400, "{page}");
    assert!(page.contains(REFUSED), "{page}");
    assert!(!page.contains("this actor may not do this"), "{page}");
    let said = served.stop().await;
    assert!(said.contains(LINE), "{said}");
    assert!(!said.contains("no-such-code"), "{said}");
    assert!(!said.contains(PERSON_TOKEN), "{said}");
    assert!(!said.contains("https://chat.tehas/auth/callback"), "{said}");
}

#[tokio::test]
async fn obeya_without_its_key_is_78_before_pi_starts() {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    append(
        &s.repo.join("industry.toml"),
        "\n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"127.0.0.1:8493\"\n\
         \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    let out = s.command(&secrets).output().await.unwrap();
    assert_eq!(out.status.code(), Some(78));
    let err = String::from_utf8_lossy(&out.stderr);
    // #2263 part 2: the demand names the annex's variable alone; 2.0's
    // is read nowhere, so nothing points a person at it.
    assert!(err.contains("INDUSTRY_ANNEX_OBEYA_KEY"), "{err}");
    assert!(!err.contains("INDUSTRY_OBEYA_KEY"), "{err}");
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

/// Serves a workshop with an `[annex.obeya]` entry whose annex key files are
/// written as `new` and `old` name them, and asks the door with each key
/// in `asks`. The answers come back; the boot itself is the test.
async fn obeya_boot_door(
    new: Option<&str>,
    old: Option<&str>,
    asks: &[&str],
) -> Vec<(u16, String)> {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    append(
        &s.repo.join("industry.toml"),
        &format!(
            "\n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"127.0.0.1:{}\"\n\
             \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n",
            free_port()
        ),
    );
    for (name, value) in [
        ("INDUSTRY_ANNEX_OBEYA_KEY", new),
        ("INDUSTRY_OBEYA_KEY", old),
    ] {
        if let Some(v) = value {
            write_mode(&secrets.join(name), v, 0o600);
        }
    }
    let served = s.serve(&secrets).await;
    s.up().await;
    let mut out = Vec::new();
    for key in asks {
        out.push(s.door_ask(key).await);
    }
    served.stop().await;
    out
}

/// Serves a workshop whose `[annex.obeya]` entry holds `grants` (a TOML
/// line, empty for none), and asks the door `GET path` with the key.
async fn obeya_granted_door(grants: &str, path: &str) -> (u16, String) {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    append(
        &s.repo.join("industry.toml"),
        &format!(
            "\n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"127.0.0.1:{}\"\n{grants}\n\
             \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n",
            free_port()
        ),
    );
    write_mode(
        &secrets.join("INDUSTRY_ANNEX_OBEYA_KEY"),
        "annex-key",
        0o600,
    );
    let served = s.serve(&secrets).await;
    s.up().await;
    let answer = s.door_ask_at("annex-key", path).await;
    served.stop().await;
    answer
}

#[tokio::test]
async fn the_boot_gives_the_door_the_entry_s_grants() {
    // #2271: the grants written in [annex.obeya] reach the door. With
    // `person`, `who` asks a session as before; with none written (the
    // default) it is refused with the one sentence; the key's own route
    // answers either way.
    let (status, body) = obeya_granted_door("grants = [\"person\"]", "/annex/obeya/who").await;
    assert_eq!(status, 401, "{body}");
    assert!(body.contains("sign in first"), "{body}");
    let (status, body) = obeya_granted_door("", "/annex/obeya/who").await;
    assert_eq!(status, 403, "{body}");
    assert!(
        body.contains("The annex holds no grant for this route."),
        "{body}"
    );
    let (status, body) = obeya_granted_door("", "/annex/obeya/serves").await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn the_boot_gives_the_door_the_new_key_when_both_are_read() {
    // #2261 R9, #2263: with both variables present the door opens on the
    // new one alone, and 2.0's is read nowhere. The workshop's own asks of
    // Obeya send the new one too:
    // host_bridge::the_workshops_asks_of_obeya_send_the_annex_key_when_the_2_0_key_is_there_too.
    let answers = obeya_boot_door(
        Some("annex-new-key"),
        Some("legacy-old-key"),
        &["annex-new-key", "legacy-old-key"],
    )
    .await;
    assert_eq!(
        answers[0].0, 200,
        "the new key at the door: {}",
        answers[0].1
    );
    assert_eq!(
        answers[1].0, 401,
        "the 2.0 key must not open the door: {}",
        answers[1].1
    );
    assert!(
        answers[1].1.contains("Obeya's key is missing or wrong"),
        "{}",
        answers[1].1
    );
}

#[tokio::test]
async fn the_2_0_key_alone_refuses_the_boot_naming_the_annex_key() {
    // #2263 part 2: 2.0's INDUSTRY_OBEYA_KEY is no fallback. With it the
    // only key file, the boot is the missing key's 78, which names the
    // annex's variable and not the file that is there.
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    append(
        &s.repo.join("industry.toml"),
        "\n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"127.0.0.1:8493\"\n\
         \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    write_mode(&secrets.join("INDUSTRY_OBEYA_KEY"), "legacy-old-key", 0o600);
    let out = s.command(&secrets).output().await.unwrap();
    assert_eq!(out.status.code(), Some(78));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("INDUSTRY_ANNEX_OBEYA_KEY"), "{err}");
    assert!(!err.contains("INDUSTRY_OBEYA_KEY"), "{err}");
    assert!(!err.contains("legacy-old-key"), "{err}");
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

#[tokio::test]
async fn obeya_out_with_the_2_0_key_left_boots_and_its_door_is_shut() {
    // Obeya out and the old key left: a host that took Obeya out (no
    // [annex.obeya]) and still holds 2.0's key file, as the guide leaves
    // it until its last step. The workshop boots, the annex door refuses
    // that key in the annex key header, and nothing it says names the old
    // file.
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    write_mode(&secrets.join("INDUSTRY_OBEYA_KEY"), "legacy-old-key", 0o600);
    let served = s.serve(&secrets).await;
    s.up().await;
    let (status, body) = s.door_ask("legacy-old-key").await;
    let err = served.stop().await;
    assert_eq!(status, 401, "{body}");
    assert!(body.contains("Obeya's key is missing or wrong"), "{body}");
    assert!(!err.contains("INDUSTRY_OBEYA_KEY"), "{err}");
    assert!(!err.contains("legacy-old-key"), "{err}");
}

#[tokio::test]
async fn the_boot_opens_the_door_with_the_new_key_alone() {
    // The third way of the three the review names: the annex's own file
    // is the only one present. The boot must read it, fail closed
    // without it, and open the door with it.
    let answers = obeya_boot_door(Some("annex-new-key"), None, &["annex-new-key"]).await;
    assert_eq!(
        answers[0].0, 200,
        "the new key alone at the door: {}",
        answers[0].1
    );
}

/// The redirect's target and the cookies it sets, as `name=value`.
fn sent(headers: &hyper::HeaderMap) -> (String, Vec<String>) {
    let to = headers
        .get("location")
        .map(|l| l.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let cookies = headers
        .get_all("set-cookie")
        .iter()
        .map(|c| c.to_str().unwrap().split(';').next().unwrap().to_owned())
        .collect();
    (to, cookies)
}

fn cookie_named(cookies: &[String], name: &str) -> String {
    cookies
        .iter()
        .find(|c| c.starts_with(&format!("{name}=")) && c.len() > name.len() + 1)
        .cloned()
        .unwrap_or_else(|| panic!("no {name} in {cookies:?}"))
}

/// The path and query of an absolute URL.
fn path_of(url: &str) -> String {
    let rest = url.split_once("://").unwrap().1;
    rest[rest.find('/').unwrap()..].to_owned()
}

#[tokio::test]
async fn one_sign_in_on_the_landing_site_signs_in_the_chat() {
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    s.fakes();
    let secrets = s.secrets();
    let _served = s.serve(&secrets).await;
    s.up().await;
    let (_, landing) = s.sign_in_on("industry.tehas", "good").await;
    let landing = landing.unwrap();

    // The chat, without a session: to the landing site, with a nonce here.
    let (status, headers, _) = s
        .request("GET", "chat.tehas", "/acme-web", None, None)
        .await;
    assert_eq!(status, 303);
    let (to, cookies) = sent(&headers);
    let nonce = cookie_named(&cookies, "industry_signin");
    let pass = path_of(&to);

    // The landing site knows the person, and hands back a code.
    let (status, headers, _) = s
        .request("GET", "industry.tehas", &pass, Some(&landing), None)
        .await;
    assert_eq!(status, 303);
    let (to, _) = sent(&headers);
    assert!(to.starts_with("http://chat.tehas/auth/take?code="), "{to}");
    let take = path_of(&to);
    // The state is used up.
    let (status, _, _) = s
        .request("GET", "industry.tehas", &pass, Some(&landing), None)
        .await;
    assert_eq!(status, 400);

    // Another browser cannot take the code; and a failed try spends it.
    let (status, headers, _) = s.request("GET", "chat.tehas", &take, None, None).await;
    assert_eq!(status, 400);
    assert!(headers.get("set-cookie").is_none());
    let (status, _, _) = s
        .request("GET", "chat.tehas", &take, Some(&nonce), None)
        .await;
    assert_eq!(status, 400, "a code is good for one try");

    // Again, and this time the browser that asked takes it.
    let (_, headers, _) = s
        .request("GET", "chat.tehas", "/acme-web", None, None)
        .await;
    let (to, cookies) = sent(&headers);
    let nonce = cookie_named(&cookies, "industry_signin");
    let (_, headers, _) = s
        .request("GET", "industry.tehas", &path_of(&to), Some(&landing), None)
        .await;
    let (to, _) = sent(&headers);
    let (status, headers, _) = s
        .request("GET", "chat.tehas", &path_of(&to), Some(&nonce), None)
        .await;
    assert_eq!(status, 303);
    let (to, cookies) = sent(&headers);
    assert_eq!(to, "http://chat.tehas/acme-web");
    let chat = cookie_named(&cookies, "industry_session");
    assert_ne!(chat, landing, "each site holds a cookie of its own");
    let (status, _, _) = s
        .request("GET", "chat.tehas", "/api/factories", Some(&chat), None)
        .await;
    assert_eq!(status, 200);

    // Signing out on the chat signs out on the landing site too.
    let (status, _) = s
        .signout("chat.tehas", &chat, Some("http://chat.tehas"))
        .await;
    assert_eq!(status, 303);
    let (status, _, _) = s
        .request("GET", "industry.tehas", "/usage.json", Some(&landing), None)
        .await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn a_hand_off_waits_for_the_sign_in_and_takes_only_the_chat_s_states() {
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    s.fakes();
    let secrets = s.secrets();
    let _served = s.serve(&secrets).await;
    s.up().await;
    let (_, headers, _) = s.request("GET", "chat.tehas", "/", None, None).await;
    let (to, _) = sent(&headers);
    let pass = path_of(&to);
    let state = pass.split("state=").nth(1).unwrap().to_owned();
    // Not signed in on the landing site: its sign-in page, which comes back
    // to the hand-off.
    let (status, _, body) = s.request("GET", "industry.tehas", &pass, None, None).await;
    assert_eq!(status, 200);
    assert!(
        body.contains(&format!(
            "href=\"/auth/signin?back=%2Fauth%2Fpass%3Fstate%3D{state}\""
        )),
        "{body}"
    );
    // The state waited for the sign-in.
    let (_, landing) = s.sign_in_on("industry.tehas", "good").await;
    let (status, _, _) = s
        .request("GET", "industry.tehas", &pass, landing.as_deref(), None)
        .await;
    assert_eq!(status, 303);
    // A state of the landing site's own sign-in, or none, hands nothing over.
    let (own, _) = s.start_sign_in("industry.tehas").await;
    for path in [format!("/auth/pass?state={own}"), "/auth/pass".to_owned()] {
        let (status, _, _) = s
            .request("GET", "industry.tehas", &path, landing.as_deref(), None)
            .await;
        assert_eq!(status, 400, "{path}");
    }
    // The hand-off's two ends live on their own sites only.
    let (status, _, _) = s.request("GET", "chat.tehas", &pass, None, None).await;
    assert_eq!(
        status, 303,
        "the chat has no /auth/pass; it asks the landing site"
    );
    let (status, _, body) = s
        .request("GET", "industry.tehas", "/auth/take?code=x", None, None)
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("Sign in with GitHub"));
}

/// systemd stops the service with SIGTERM. Workshop then closes each pi's
/// stdin and waits for it before it ends: a pi killed, or left writing into
/// a pipe no one reads, dies on EPIPE mid-action.
#[tokio::test]
async fn sigterm_stops_each_pi_in_order_and_exits_0() {
    let mcp = fake_mcp::start(
        fake_mcp::Script::default()
            .tool(
                FactoryTool::Status.name(),
                json!({"status": "pass", "cycles": []}),
            )
            .tool(
                FactoryTool::Events.name(),
                json!({"events": [], "next": "c1"}),
            ),
    );
    let s = setup(&mcp.url);
    s.fakes();
    let secrets = s.secrets();
    let mut served = s.serve(&secrets).await;
    s.up().await;
    let log = s.d.path().join("log");
    let beat_file = s.d.path().join("state/liveness/acme-web.json");
    for _ in 0..200 {
        if log.join("pid-1").exists() && beat_file.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(log.join("pid-1").exists(), "pi did not start");
    // The session wrote its liveness file as it started.
    let beat: Value = serde_json::from_str(&std::fs::read_to_string(&beat_file).unwrap()).unwrap();
    assert!(beat["started"].as_i64().is_some(), "{beat}");
    assert_eq!(beat["pass"], Value::Null, "{beat}");

    let pid = served.child.id().unwrap().to_string();
    let killed = std::process::Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .unwrap();
    assert!(killed.success());
    let status = tokio::time::timeout(Duration::from_secs(20), served.child.wait())
        .await
        .expect("industry-workshop did not end")
        .unwrap();
    assert!(status.success(), "{status}");
    assert!(
        log.join("eof-1").exists(),
        "pi was killed, not stopped: its stdin never closed"
    );
}

/// The settings of `s` with no `[adapter]`, as a host has them before the
/// `[adapter]` pull request is merged.
fn without_github(s: &Setup) {
    let toml = s.repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml)
        .unwrap()
        .replace("[adapter]\napp_id = 123456\n", "");
    assert!(!text.contains("[adapter]"));
    std::fs::write(&toml, text).unwrap();
}

/// The app's ID is `[adapter] app_id` alone: the file a 1.0.x `workshop
/// create` left beside the key is not read.
#[tokio::test]
async fn without_github_is_78_before_pi_starts_whatever_file_holds_an_old_app_id() {
    let s = setup("http://127.0.0.1:9/mcp");
    without_github(&s);
    s.fakes();
    let secrets = s.secrets();
    write_mode(&secrets.join("INDUSTRY_GITHUB_APP_ID"), "123456\n", 0o600);
    let out = s.command(&secrets).output().await.unwrap();
    assert_eq!(out.status.code(), Some(78));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("has no [adapter]"), "{err}");
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

/// The App's sign-in folder is root's, and `serve` reads it only as root,
/// before it becomes `--user`: a start that is not root cannot do that, and
/// stops with 78 naming root. The suite never runs as root; under root the
/// drop would go through and serve would listen, which no unprivileged test
/// may ask of this program.
#[tokio::test]
async fn serve_with_keys_refuses_a_start_that_is_not_root() {
    let s = setup("http://127.0.0.1:9/mcp");
    if std::fs::metadata(s.d.path()).unwrap().uid() == 0 {
        return;
    }
    s.fakes();
    let keys = s.d.path().join("keys");
    std::fs::create_dir_all(&keys).unwrap();
    write_mode(&keys.join("INDUSTRY_GITHUB_APP_KEY"), &app_key_pem(), 0o600);
    write_mode(&keys.join("INDUSTRY_GITHUB_CLIENT_ID"), "client-id", 0o600);
    write_mode(
        &keys.join("INDUSTRY_GITHUB_CLIENT_SECRET"),
        "client-secret",
        0o600,
    );
    let out = s
        .command(&s.secrets())
        .arg("--keys")
        .arg(&keys)
        .arg("--user")
        .arg("millwright")
        .output()
        .await
        .unwrap();
    assert_eq!(out.status.code(), Some(78));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("root"), "{err}");
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

/// --keys and --user belong together: one without the other is a setting
/// missing, and serve stops with 78 before anything runs.
#[tokio::test]
async fn keys_without_user_is_78() {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let keys = s.d.path().join("keys");
    std::fs::create_dir_all(&keys).unwrap();
    let out = s
        .command(&s.secrets())
        .arg("--keys")
        .arg(&keys)
        .output()
        .await
        .unwrap();
    assert_eq!(out.status.code(), Some(78));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("--keys") && err.contains("--user"), "{err}");
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

/// Runs serve until a line of stderr holds `until`, and returns what serve
/// printed to stderr up to then. The first achievements pass of acme-web logs
/// its closed-issue read once both reads of the pass are done, and then its
/// history read when that failed.
async fn first_achievements_pass(s: &Setup, until: &str) -> String {
    s.fakes();
    let Served {
        child: _child,
        mut said,
        mut lines,
    } = s.serve(&s.secrets()).await;
    if said.contains(until) {
        return said;
    }
    tokio::time::timeout(Duration::from_secs(30), async {
        while let Some(line) = lines.next_line().await.unwrap() {
            said.push_str(&line);
            said.push('\n');
            if line.contains(until) {
                return;
            }
        }
        panic!("serve ended before the achievements pass: {said}");
    })
    .await
    .unwrap_or_else(|_| panic!("no achievements pass: {said}"));
    said
}

/// The requests the fake gate was asked, one a line.
fn gate_asked(s: &Setup) -> String {
    std::fs::read_to_string(s.d.path().join("log/gate")).unwrap_or_default()
}

/// Closed issue `n`, as the achievements' closed read takes it through the
/// seam: the World closes it at its clock, inside the pass's window.
fn closed_issue(n: u64) -> Value {
    json!({"number": n, "title": format!("Closed {n}"), "state": "CLOSED",
           "body": "What it asked for.", "author": {"login": "jules"}})
}

#[tokio::test]
async fn without_an_archive_the_history_is_never_asked_for_and_said_once() {
    let s = setup("http://127.0.0.1:9/mcp");
    // The World holds closed issues for the read; the seam fails its first
    // one, so the pass says it, after the gate was asked whatever the pass
    // asks it.
    ports_fake::put(&s.world, &closed_issue(41));
    s.serve_site(Arc::new(
        Faulty::new(FakeSite::new(&s.world))
            .on(Op::Board(BoardOp::ClosedWork), Fault::Unreachable)
            .times(1),
    ));
    let said = first_achievements_pass(&s, "acme-web: closed issues").await;
    let off = "achievements history is off: industry.toml has no [archive]";
    assert_eq!(said.matches(off).count(), 1, "{said}");
    assert!(!said.contains("acme-web: history:"), "{said}");
    let asked = gate_asked(&s);
    assert!(
        !asked
            .lines()
            .any(|l| l.ends_with("factory history acme-web")),
        "{asked}"
    );
}

#[tokio::test]
async fn with_an_archive_the_history_is_asked_for() {
    let s = setup("http://127.0.0.1:9/mcp");
    let archive = s.d.path().join("archive");
    std::fs::create_dir_all(&archive).unwrap();
    append(
        &s.repo.join("industry.toml"),
        &format!("\n[archive]\ndir = \"{}\"\n", archive.display()),
    );
    // The closed tickets read through the seam, and the fake gate answers
    // with something that is not a history.
    ports_fake::put(&s.world, &closed_issue(42));
    let said = first_achievements_pass(&s, "acme-web: history:").await;
    assert!(!said.contains("achievements history is off"), "{said}");
    let asked = gate_asked(&s);
    assert!(
        asked
            .lines()
            .any(|l| l.ends_with("factory history acme-web")),
        "{asked}"
    );
}
