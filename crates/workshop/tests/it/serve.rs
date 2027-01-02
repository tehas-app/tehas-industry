//! `industry-workshop serve` as a whole: the example settings with `[workshop]`,
//! fake-pi, a fake MCP server, the tehas fake site behind the seam's test
//! host, and a fake `ssh` for the gate. The boot reads its GitHub through
//! the seam's sockets: the hidden `--adapter-rows` names the rows file the
//! test host wrote, as the millwright's child runs do.
//!
//! It starts as on a host ([`testing::Units`]): with the sockets that systemd
//! hands over, and with the Interface's program at the people's address. A start
//! without them answers nobody and ends with 78. A refusal of the arguments (64) comes before a
//! socket is looked at, so those starts have none.

use mcp::FactoryTool;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::rt::TokioIo;
use port_site::testing::{ById, Hosts};
use serde_json::{Value, json};
use tehas_ports::fake::{
    FACTORY, FACTORY_ID, FakeSite, Fault, Faulty, Gate, IdentityOp, Op, World,
};
use tehas_ports::{AccountKind, Actor, Caller, Item, Marker, Ref, Scope, Site, Standing, Write};
use testing::{Port, TestDir, write_exe};
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio::net::TcpStream;
use tokio::process::{Child, ChildStderr};

use testing::{ANSWERS, AS_ROOT, Sockets, Units, fake_mcp};

use crate::ports_fake;
use crate::program::{no_sandbox, no_sandbox_or_address};
use crate::support::app_key_pem;

mod presses;

const GATEWAY_KEY: &str = "gw-key-0123456789abcdef0123456789abcdef";
const MCP_KEY: &str = "mcp-key-fedcba9876543210fedcba9876543210";
const REPLY: &str = "It printed `hello-from-shell`.";
/// The repository every law's factory stands for, on the test host's rows.
const REPO: &str = "acme/acme-web";
/// The word a request of the host's proxy has here, hex digits as `workshop create`
/// makes it: the Interface's program is told of no proxy by another.
const PROXY_WORD: &str = "5ec2e7";
/// The user `--user` names, as the workshop's unit does.
const OWN_USER: &str = "millwright";
/// The repository the settings checkout is of, where a law gives it one.
const SETTINGS_REPO: &str = "acme/industry-settings";
/// GitHub's sign-in root as the boot is told it: the sign-in words alone,
/// since the exchange is the credential host's to serve (I-P15a).
const GITHUB_WEB: &str = "http://github.test";
/// The App's token and the signed-in person, as the scripted fake named
/// them. The port hands each sign its own credential, so what matters to
/// these laws is only that a name is said and scrubbed, never its shape.
const TOKEN: &str = "ghs_faketoken";
const LOGIN: &str = "signed-in-person";
/// The logins the code host gives for the codes `code-0`, `code-1` and on:
/// a managed user's, and some that no page, path or command should carry.
const ACCOUNTS: [&str; 9] = [
    "person-1_acme",
    "",
    "person 1",
    "person/1",
    "..",
    "-person",
    "person\n1",
    "person\u{1b}[2J",
    "aaaaaaaaaabbbbbbbbbbccccccccccdddddddddd",
];
/// The session token the row's credential host answers for the good
/// code. It rides once, on the press call to the adapter host, and is in
/// no file, page, log, URL or error.
const PERSON_TOKEN: &str = "gho_signed_in_person_session";
const USER_TOKEN: &str = ports_fake::USER_TOKEN;

fn dir() -> TestDir {
    TestDir::new("chat-serve")
}

use testing::copy_tree;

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

/// The factory of the chat, as the settings name it.
const CHAT_FACTORY: &str = "acme-web";

/// A host's sockets and the Interface's program, made at the first start with them
/// and there for each later one.
type Host = Arc<tokio::sync::Mutex<Option<Units>>>;

struct Setup {
    /// Before the folder, so that what runs there has ended when that goes.
    host: Host,
    d: TestDir,
    /// How the factory of the chat is read.
    reads: crate::support::Reads,
    repo: PathBuf,
    /// The port in `[workshop] listen`.
    port: Port,
    /// The annexes' port: on loopback, where it lets nobody in, but for
    /// [`setup_with_door`].
    door: Port,
    /// The address requests come from, where it is not loopback's: the bridge's, as
    /// the host's proxy has it.
    asks_from: Option<std::net::Ipv4Addr>,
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

/// Each pi ends by itself once its workshop has, and writes that down in the folder,
/// which is removed after this: so it is waited for a while.
impl Drop for Setup {
    fn drop(&mut self) {
        let log = std::fs::read_dir(self.d.path().join("log"));
        let pids = log.into_iter().flatten().flatten().filter(|file| {
            let name = file.file_name();
            name.to_str().is_some_and(|name| name.starts_with("pid-"))
        });
        let end = std::time::Instant::now() + Duration::from_secs(2);
        for pid in pids.filter_map(|file| std::fs::read_to_string(file.path()).ok()) {
            let runs = Path::new("/proc").join(pid.trim());
            while !pid.trim().is_empty() && runs.exists() && std::time::Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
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
    let port = Port::hold();
    append(
        &repo.join("industry.toml"),
        &format!(
            "\n[workshop]\nlisten = \"{}\"\nfactories = [\"acme-web\"]\n\
             model = \"qwen3.8-flash-next\"\npool = \"main\"\n\
             url = \"http://industry.tehas\"\n",
            port.at()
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
        host: Host::default(),
        d,
        reads: crate::support::Reads::over_mcp(CHAT_FACTORY),
        repo,
        port,
        door: Port::hold(),
        asks_from: None,
        cookie: std::sync::Mutex::new(None),
        world,
        hosts: std::sync::Mutex::new(Some(hosts)),
        cred,
    }
}

/// [`setup`] whose annexes' port the test may ask, as Caddy does on a host: the
/// bridge's address is one of this machine. The caller asks [`no_sandbox_or_address`]
/// first.
fn setup_with_door(mcp_url: &str) -> Setup {
    let mut s = setup(mcp_url);
    let ip = testing::own_address().unwrap();
    bridge_at(&s, &ip.to_string());
    s.door = Port::hold_at(ip);
    s
}

/// [`setup`] whose people come by the host's proxy, as on a host: every request is
/// from the bridge's address, which is one of this machine. The caller asks
/// [`no_sandbox_or_address`] first.
fn setup_behind_the_proxy(mcp_url: &str) -> Setup {
    let mut s = setup(mcp_url);
    let ip = testing::own_address().unwrap();
    bridge_at(&s, &ip.to_string());
    s.asks_from = Some(ip);
    s
}

/// Makes `ip` the bridge's address in the settings of `s`.
fn bridge_at(s: &Setup, ip: &str) {
    let toml = s.repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let bridge = "[gateway]\nlisten = \"192.0.2.1:";
    assert_eq!(text.matches(bridge).count(), 1);
    let text = text.replace(bridge, &format!("[gateway]\nlisten = \"{ip}:"));
    std::fs::write(&toml, text).unwrap();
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
                "#!/bin/sh\nenv -0 >'{log}/env'\necho \"${{INDUSTRY_WORKSHOP_LISTEN-none}}\" >'{log}/listen'\necho \"$MW_MILLWRIGHT_LOGIN\" >'{log}/login'\necho \"$MW_FACTORY_LOGIN\" >'{log}/factory-login'\nFAKE_PI_LOG='{log}' exec '{}' \"$@\"\n",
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

    /// The test host with the factory's row alone and none for Obeya's
    /// repository, as the settings give a workshop whose settings register
    /// no Obeya annex (`settings::view::reach`).
    fn without_obeya_s_row(&self) {
        let factory =
            ports_fake::person_keep(&self.world, LOGIN, Arc::new(FakeSite::new(&self.world)));
        *self.hosts.lock().unwrap() = Some(Hosts::with_credential(
            &[(REPO, factory)],
            self.cred.clone(),
        ));
    }

    /// Gives the settings checkout an origin, and that repository a row of
    /// its own, so the settings pull's keeper gets a token.
    fn settings_of_a_repository(&self) {
        let origin = format!("https://fake.test/{SETTINGS_REPO}.git");
        for words in [
            &["init", "--quiet"][..],
            &["remote", "add", "origin", origin.as_str()],
        ] {
            let did = std::process::Command::new("git")
                .arg("-C")
                .arg(&self.repo)
                .args(words)
                .status();
            assert!(did.unwrap().success(), "git {words:?}");
        }
        let [factory, report, settings] = [
            self.world.clone(),
            World::new().named(workshop::report::REPO),
            World::new().named(SETTINGS_REPO),
        ]
        .map(|w| ports_fake::person_keep(&w, LOGIN, Arc::new(FakeSite::new(&w))));
        *self.hosts.lock().unwrap() = Some(Hosts::with_credential(
            &[
                (REPO, factory),
                (workshop::report::REPO, report),
                (SETTINGS_REPO, settings),
            ],
            self.cred.clone(),
        ));
    }

    /// `serve` by itself, with no socket handed over: [`Setup::handed`] starts it as
    /// a host does.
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
            .arg("--read-records")
            .arg(self.reads.records())
            .arg("--read-keys")
            .arg(self.reads.keys())
            .arg("--pi")
            .arg(bin.join("pi"))
            .arg("--github-web")
            .arg(GITHUB_WEB)
            .arg("--tmp")
            .arg(self.d.path().join("tmp"))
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
        self.request_from(None, method, host, path, cookie, body)
            .await
    }

    /// The same, with the address the host's proxy names, and its word.
    async fn request_from(
        &self,
        from: Option<&str>,
        method: &str,
        host: &str,
        path: &str,
        cookie: Option<&str>,
        body: Option<Value>,
    ) -> (u16, hyper::HeaderMap, String) {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        if let Some(ip) = self.asks_from {
            socket.bind((ip, 0).into()).unwrap();
        }
        let stream = socket.connect(self.port.at()).await.unwrap();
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
        if body.is_some() {
            // A press as the page sends it, which names whom it was drawn for.
            req = req
                .header("origin", format!("http://{host}"))
                .header("content-type", "application/json")
                .header(settings::view::annex::LOGIN_HEADER, LOGIN);
        }
        if let Some(from) = from {
            req = req
                .header(settings::bridge::CALLER_HEADER, from)
                .header(settings::bridge::CALLER_WORD, PROXY_WORD);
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
        let stream = TcpStream::connect(self.door.at()).await.unwrap();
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
        self.start_sign_in_from(host, None).await
    }

    async fn start_sign_in_from(&self, host: &str, from: Option<&str>) -> (String, String) {
        let (status, headers, body) = self
            .request_from(from, "GET", host, "/auth/signin?back=%2F", None, None)
            .await;
        assert_eq!(status, 303, "{body}");
        let to = headers["location"].to_str().unwrap().to_owned();
        assert!(
            to.contains(&format!(
                "redirect_uri=http%3A%2F%2F{host}%2Fauth%2Fcallback"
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

    /// `command` as systemd starts it on a host, with every socket of the workshop's
    /// units, in the sandbox of [`testing::Units`]. The caller asks [`no_sandbox`]
    /// first.
    async fn handed(&self, secrets: &Path) -> tokio::process::Command {
        self.handed_as(secrets, &AS_ROOT).await
    }

    /// [`Setup::handed`], each call of `answers` answered with its errno.
    async fn handed_as(&self, secrets: &Path, answers: &[(&str, i32)]) -> tokio::process::Command {
        self.handed_by(secrets, answers, &[]).await
    }

    /// [`Setup::handed_as`], the program started by the words `by`.
    async fn handed_by(
        &self,
        secrets: &Path,
        answers: &[(&str, i32)],
        by: &[&str],
    ) -> tokio::process::Command {
        let plain = |program: &Path| std::process::Command::new(program);
        let mut host = self.host.lock().await;
        if host.is_none() {
            let of = Sockets {
                program: workshop::PROGRAM_USER,
                mills: &[workshop::mill_socket(CHAT_FACTORY)],
                others: &[OWN_USER],
                people: self.port.at(),
                annexes: self.door.at(),
            };
            let made = Units::new(self.d.path().join("run"), &of, plain).await;
            *host = Some(made.unwrap());
            // git is told it is root as well, whose checkout this is not.
            let config = self.home().join(".gitconfig");
            std::fs::write(config, "[safe]\n\tdirectory = *\n").unwrap();
        }
        let mut c = host.as_ref().unwrap().workshop(&[], plain);
        let of = self.command(secrets);
        let of = of.as_std();
        c.args(testing::calls_answered(answers))
            .args(by)
            .arg(of.get_program())
            .args(of.get_args())
            .envs(of.get_envs().filter_map(|(k, v)| Some((k, v?))))
            .env(port_site::sites::MILLS_ENV, CHAT_FACTORY)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut c = tokio::process::Command::from(c);
        c.kill_on_drop(true);
        c
    }

    /// `command`, started as systemd starts a service it hands one listening
    /// socket alone: the descriptor after the standard three, `name`d, and said to
    /// be for the process `pid` names, `$$` being its own. The socket's path
    /// is given back; no copy of it stays open here.
    fn handed_one(
        &self,
        secrets: &Path,
        name: &str,
        pid: &str,
    ) -> (tokio::process::Command, PathBuf) {
        let path = self.d.path().join("handed.sock");
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let of = self.command(secrets);
        let mut c = tokio::process::Command::new("sh");
        c.arg("-c")
            .arg(format!(
                "exec 3<&0 </dev/null; LISTEN_PID={pid} LISTEN_FDS=1 LISTEN_FDNAMES={name}; \
                 export LISTEN_PID LISTEN_FDS LISTEN_FDNAMES; exec \"$@\""
            ))
            .arg("sh")
            .arg(of.as_std().get_program())
            .args(of.as_std().get_args())
            .envs(of.as_std().get_envs().filter_map(|(k, v)| Some((k, v?))))
            .stdin(std::os::fd::OwnedFd::from(listener))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        (c, path)
    }

    fn port(&self) -> u16 {
        self.port.number()
    }

    /// Starts serve as a host does, the Interface's program beside it, and returns
    /// once people are answered.
    async fn serve(&self, secrets: &Path) -> Served {
        self.serve_with(secrets, &[]).await
    }

    /// `serve` with `env` set too, in the child alone.
    async fn serve_with(&self, secrets: &Path, env: &[(&str, &OsStr)]) -> Served {
        let mut c = self.handed(secrets).await;
        c.envs(env.iter().copied());
        self.serve_by(c).await
    }

    /// `serve` by the command `c`, which is [`Setup::handed`]'s.
    async fn serve_by(&self, c: tokio::process::Command) -> Served {
        let served = Served::start(c, Some(Arc::clone(&self.host)));
        let plain = |program: &Path| std::process::Command::new(program);
        let start = |host: &mut Units| host.start_program(&crate::program::interface(), plain);
        start(self.host.lock().await.as_mut().expect("sockets")).unwrap();
        let served = served.once_it_says(ANSWERS).await;
        let mut host = self.host.lock().await;
        host.as_mut().unwrap().program_is_up().await.unwrap();
        drop(host);
        served
    }

    /// Signs in once serve listens, and keeps the session cookie for `ask`.
    async fn up(&self) {
        let (status, cookie) = self.sign_in("good").await;
        assert_eq!(status, 303, "the sign-in did not go through");
        *self.cookie.lock().unwrap() = cookie;
    }
}

/// A running serve: killed when dropped. `said` is what it printed to stderr
/// up to the word that it answers, and `lines` the rest.
struct Served {
    child: Child,
    said: String,
    lines: Lines<BufReader<ChildStderr>>,
    /// What stands round it, where it was handed its sockets.
    host: Option<Host>,
}

impl Served {
    fn start(mut c: tokio::process::Command, host: Option<Host>) -> Served {
        let mut child = c.spawn().unwrap();
        let lines = BufReader::new(child.stderr.take().unwrap()).lines();
        Served {
            child,
            said: String::new(),
            lines,
            host,
        }
    }

    /// Waits until it says a line that begins with `sign`.
    async fn once_it_says(mut self, sign: &str) -> Served {
        let says = tokio::time::timeout(Duration::from_secs(30), async {
            while let Some(line) = self.lines.next_line().await.unwrap() {
                self.said.push_str(&line);
                self.said.push('\n');
                if line.starts_with(sign) {
                    return true;
                }
            }
            false
        });
        assert_eq!(says.await, Ok(true), "industry-workshop: {}", self.said);
        self
    }

    /// The process that serve is itself, which in a sandbox is not the child.
    async fn pid(&self) -> u32 {
        match &self.host {
            Some(host) => host.lock().await.as_ref().unwrap().workshop_pid().unwrap(),
            None => self.child.id().expect("the workshop's pid"),
        }
    }

    /// Kills serve alone, as a crash does: the sockets and the Interface's program
    /// go on.
    async fn kill(&mut self) {
        match &self.host {
            Some(host) => {
                let host = host.lock().await;
                let killed = host.as_ref().unwrap().kill_workshop(&mut self.child);
                killed.await.unwrap();
            }
            None => self.child.kill().await.unwrap(),
        }
    }

    /// Stops serve, the Interface's program before it as on a host, and returns all
    /// that both printed to stderr.
    async fn stop(mut self) -> String {
        let mut by_program = String::new();
        if let Some(host) = &self.host {
            let mut host = host.lock().await;
            by_program = host.as_mut().unwrap().stop_program().await.unwrap();
            assert!(by_program.contains("industry-interface: "), "{by_program}");
        }
        self.kill().await;
        let mut said = std::mem::take(&mut self.said);
        while let Ok(Some(line)) = self.lines.next_line().await {
            said.push_str(&line);
            said.push('\n');
        }
        said + &by_program
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let host = self.host.as_ref().and_then(|host| host.try_lock().ok());
        if let Some(host) = host.as_ref().and_then(|host| host.as_ref()) {
            host.end_workshop(&mut self.child);
        }
    }
}

/// The page says of which kind a failed read is, and sends the reader to the
/// log for the rest: there each of the two reads writes its error's text.
#[tokio::test]
async fn the_log_has_the_text_of_a_read_that_failed() {
    if no_sandbox() {
        return;
    }
    let s = setup("http://127.0.0.1:9/mcp");
    // This gate prints something for the token use that is no answer.
    s.fakes();
    let memory = s.d.path().join("no-memory.db");
    std::fs::write(&memory, "no database at all. ".repeat(100)).unwrap();
    let secrets = s.secrets();
    let mut c = s.handed(&secrets).await;
    c.arg("--memory").arg(&memory);
    let mut served = s.serve_by(c).await;
    let of_memory = format!("millwright activity: {}: ", memory.display());
    let want = [
        "token use: the gate's usage is not an answer the workshop reads",
        of_memory.as_str(),
    ];
    let mut said = std::mem::take(&mut served.said);
    let both = async {
        while !want.iter().all(|w| said.contains(w)) {
            let line = served.lines.next_line().await.unwrap();
            said.push_str(&line.expect("serve runs"));
            said.push('\n');
        }
    };
    let both = tokio::time::timeout(Duration::from_secs(30), both).await;
    assert!(both.is_ok(), "{want:?} not in the log: {said}");
}

#[tokio::test]
async fn without_chat_is_78() {
    if no_sandbox() {
        return;
    }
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
    let out = s.handed(&s.secrets()).await.output().await.unwrap();
    assert_eq!(out.status.code(), Some(78));
    assert!(String::from_utf8_lossy(&out.stderr).contains("[workshop]"));
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

/// Each socket is for its user alone: handed one on a machine that has no
/// such user, the workshop does not start, and says why. On a machine that
/// has the program's it does not start either: the other sockets are missing.
/// The queue's alone is not enough either.
#[tokio::test]
async fn a_socket_with_no_user_to_ask_on_it_is_78() {
    use workshop::{PROGRAM_SOCKET, PROGRAM_USER, mill_socket};
    no_user_to_ask(PROGRAM_SOCKET, PROGRAM_USER).await;
    let mill = mill_socket(FACTORY);
    no_user_to_ask(&mill, &mill).await;
}

async fn no_user_to_ask(name: &str, user: &str) {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    let (mut c, _) = s.handed_one(&secrets, name, "$$");
    c.env("INDUSTRY_WORKSHOP_MILLS", FACTORY);
    // One that starts after all would run for ever.
    let out = tokio::time::timeout(Duration::from_secs(30), c.output()).await;
    let out = out.expect("it runs, with one socket alone").unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{said}");
    let why = match workshop::user_named(user).unwrap() {
        None => format!("the socket {name:?} is for {user:?}, no user here"),
        Some(_) if name == workshop::PROGRAM_SOCKET => {
            format!("the socket {name:?} was handed over without")
        }
        Some(_) => workshop::NOT_HANDED.to_owned(),
    };
    assert!(said.contains(&why), "{said}");
    assert_opened_nothing(&s);
}

/// A start that ends before it began, by `c`: with 78 and the one line that says
/// so, and nothing of the workshop was opened or made. It says the rest that it
/// wrote.
async fn ends_unhanded(s: &Setup, mut c: tokio::process::Command, what: &str) -> String {
    use nix::sys::inotify::{AddWatchFlags, InitFlags, Inotify};
    let opened = Inotify::init(InitFlags::IN_NONBLOCK).unwrap();
    for folder in ["keys", "secrets", "state"] {
        let flags = AddWatchFlags::IN_OPEN | AddWatchFlags::IN_CREATE;
        opened.add_watch(&s.d.path().join(folder), flags).unwrap();
    }
    // One that starts after all would run for ever.
    let out = tokio::time::timeout(Duration::from_secs(20), c.output()).await;
    let touched: Vec<_> = opened.read_events().unwrap_or_default();
    let touched: Vec<_> = touched.into_iter().filter_map(|e| e.name).collect();
    assert!(touched.is_empty(), "{what}: {touched:?}");
    let out = out.unwrap_or_else(|_| panic!("{what}: it runs")).unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(78), "{what}: {said}");
    let line = format!("industry-workshop: {}\n", workshop::NOT_HANDED);
    assert!(said.ends_with(&line), "{what}: {said}");
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
    said
}

/// The folder of root's keys, with a file under each name serve asks for.
fn keys(s: &Setup) -> PathBuf {
    let keys = s.d.path().join("keys");
    std::fs::create_dir_all(&keys).unwrap();
    write_mode(&keys.join("INDUSTRY_GITHUB_APP_KEY"), &app_key_pem(), 0o600);
    write_mode(&keys.join("INDUSTRY_GITHUB_CLIENT_ID"), "client-id", 0o600);
    keys
}

/// Handed no socket of its own, a workshop answers nobody: it ends with 78 before
/// it reads a key or opens its store. So does one with the queue's sockets alone,
/// started as root with the keys, as its unit starts it, and one without them.
#[tokio::test]
async fn a_start_without_the_program_s_socket_is_78_and_touches_nothing() {
    if no_sandbox() {
        return;
    }
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    let keys = keys(&s);
    let mill = workshop::mill_socket(CHAT_FACTORY);
    for (what, stays) in [("none", "nothing"), ("the queue's alone", mill.as_str())] {
        // Each other socket has a name that is none of the workshop's.
        let by = "names=; for n in $(printf %s \"$LISTEN_FDNAMES\" | tr : ' '); do \
                  [ \"$n\" = \"$0\" ] || n=other; names=$names:$n; done; \
                  LISTEN_FDNAMES=${names#:} exec \"$@\"";
        let by = ["/bin/sh", "-c", by, stays];
        let c = s.handed_by(&secrets, &AS_ROOT, &by).await;
        let said = ends_unhanded(&s, c, what).await;
        let closed = said.matches("closed the descriptor \"other\"").count();
        assert_eq!(closed, if stays == mill { 2 } else { 3 }, "{said}");

        // With the sign-in in root's folder alone, serve would read it there next.
        for name in ["INDUSTRY_GITHUB_APP_KEY", "INDUSTRY_GITHUB_CLIENT_ID"] {
            std::fs::remove_file(secrets.join(name)).unwrap();
        }
        let mut c = s.handed_by(&secrets, &AS_ROOT, &by).await;
        c.arg("--keys").arg(&keys).args(["--user", OWN_USER]);
        ends_unhanded(&s, c, &format!("{what}, with --keys")).await;
        s.secrets();
    }
}

/// A descriptor of another name is closed and nothing answers on it, and one
/// handed to another process is not looked at. Either way the workshop ends as
/// one that was handed none.
#[tokio::test]
async fn a_descriptor_that_is_not_the_program_s_is_not_taken() {
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    keys(&s);
    let closed = "closed the descriptor \"other\"";
    for (name, pid, says) in [
        ("other", "$$", true),
        (workshop::PROGRAM_SOCKET, "1", false),
    ] {
        let (c, path) = s.handed_one(&secrets, name, pid);
        let said = ends_unhanded(&s, c, name).await;
        assert_opened_nothing(&s);
        assert_eq!(said.contains(closed), says, "{said}");
        let e = std::os::unix::net::UnixStream::connect(path).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::ConnectionRefused);
    }
    // Nor with no word of systemd's at all.
    ends_unhanded(&s, s.command(&secrets), "no word").await;
    assert_opened_nothing(&s);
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
    if no_sandbox() {
        return;
    }
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    std::fs::remove_file(secrets.join("INDUSTRY_MCP_KEY_ACME_WEB")).unwrap();
    std::fs::set_permissions(
        secrets.join("INDUSTRY_WORKSHOP_GATE_KEY"),
        std::fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    let out = s.handed(&secrets).await.output().await.unwrap();
    assert_eq!(out.status.code(), Some(78));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("INDUSTRY_MCP_KEY_ACME_WEB"), "{err}");
    assert!(err.contains("INDUSTRY_WORKSHOP_GATE_KEY"), "{err}");
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

/// An MCP key that no request can carry, as one of two lines, ends the program at its
/// start, and not each read later on.
#[tokio::test]
async fn an_mcp_key_that_no_request_can_carry_is_78_before_pi_starts() {
    if no_sandbox() {
        return;
    }
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    let key = secrets.join("INDUSTRY_MCP_KEY_ACME_WEB");
    write_mode(&key, "first-line\nsecond-line", 0o600);
    let mut c = s.handed(&secrets).await;
    // One that starts after all would run for ever.
    let out = tokio::time::timeout(Duration::from_secs(20), c.output()).await;
    let out = out.expect("it runs").unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(
        err.contains("acme-web: the MCP key is not a header value"),
        "{err}"
    );
    assert!(
        !err.contains("first-line") && !err.contains("second-line"),
        "{err}"
    );
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

#[tokio::test]
async fn a_gateway_key_beside_the_chats_secrets_is_78_before_pi_starts() {
    if no_sandbox() {
        return;
    }
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    // pi runs as the chat's user, so it could read a key left here.
    write_mode(
        &secrets.join("INDUSTRY_GATEWAY_KEY_MILLWRIGHT"),
        GATEWAY_KEY,
        0o600,
    );
    let out = s.handed(&secrets).await.output().await.unwrap();
    assert_eq!(out.status.code(), Some(78));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("INDUSTRY_GATEWAY_KEY_MILLWRIGHT"), "{err}");
    assert!(!err.contains(GATEWAY_KEY), "{err}");
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

#[tokio::test]
async fn serves_a_factory_end_to_end() {
    if no_sandbox() {
        return;
    }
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

    // pi is told of no address: its way to the queue is the socket.
    let listen = std::fs::read_to_string(s.d.path().join("log/listen")).unwrap();
    assert_eq!(listen.trim(), "none");
    // Its own login is the App's, kept as `<slug>[bot]`: the site answers
    // `Identity::me` with the bare slug, and the workshop gives the word
    // the millwright's verbs take an App by (I-P15b, tehas-app/tehas-industry#3114).
    let login = std::fs::read_to_string(s.d.path().join("log/login")).unwrap();
    assert_eq!(login.trim(), format!("{FACTORY}[bot]"));
    // The factory's bot is the same app.
    let factory = std::fs::read_to_string(s.d.path().join("log/factory-login")).unwrap();
    assert_eq!(factory.trim(), format!("{FACTORY}[bot]"));
    // No login of the code host is kept for it.
    assert!(!s.d.path().join("state/gh").exists());
}

/// The workshop's own reads of a factory whose record says HTTPS go there with
/// the key of the watch alone, and a page waits for none of them.
#[tokio::test]
async fn serves_a_factory_that_is_read_over_https() {
    if no_sandbox() {
        return;
    }
    let mcp = fake_mcp::start(
        fake_mcp::Script::default()
            .tool(FactoryTool::Status.name(), json!({"status": "pass"}))
            .tool(FactoryTool::Events.name(), json!({"events": []})),
    );
    let silent = testing::ReadScript {
        silent: true,
        ..Default::default()
    };
    let read = testing::FakeRead::start(silent);
    let s = setup(&mcp.url);
    s.reads.go_over_https(CHAT_FACTORY, &read);
    s.fakes();
    let secrets = s.secrets();
    let _served = s.serve(&secrets).await;
    s.up().await;
    for _ in 0..200 {
        if read.seen().len() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let began = std::time::Instant::now();
    let (status, body) = s.ask("GET", "/api/acme-web/queue", None).await;
    assert!(began.elapsed() < Duration::from_secs(5), "the page waited");
    assert_eq!(status, 200, "{body}");
    let queue: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        (&queue["view"], &queue["age"]),
        (&Value::Null, &Value::Null)
    );

    let (_, key) = crate::support::read_key(factory_read::Reader::Watch);
    let mut seen: Vec<_> = read.seen().into_iter().map(|s| (s.path, s.key)).collect();
    seen.sort();
    let want = ["/v1/events?limit=100", "/v1/status"].map(|path| (path.to_owned(), key.clone()));
    assert_eq!(seen, want);
    assert!(mcp.seen().is_empty(), "MCP was asked: {:?}", mcp.seen());
}

/// pi runs the verbs of `industry-millwright` bare, as its skills name them,
/// so what a verb needs is in the environment serve gives pi: here one runs
/// with exactly that, as pi wrote it down at its start.
#[tokio::test]
async fn a_verb_runs_with_the_environment_pi_is_given() {
    if no_sandbox() {
        return;
    }
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    append(
        &s.repo.join("factories/acme-web/millwright.env"),
        "MW_BACKLOG=acme/backlog\nMW_COMPONENTS=\"web=acme/acme-web docs=acme/docs host=-\"\n",
    );
    ports_fake::put(
        &s.world,
        &json!({"number": 9, "title": "Fix the map", "state": "OPEN"}),
    );
    s.fakes();
    let secrets = s.secrets();
    let _served = s.serve(&secrets).await;
    let log = s.d.path().join("log");
    for _ in 0..200 {
        if log.join("pid-1").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let env = std::fs::read_to_string(log.join("env")).expect("pi did not start");
    let given = |name: &str| {
        env.split('\0')
            .filter_map(|v| v.split_once('='))
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.to_owned())
    };

    // The verb's own order: the settings, the call, its repository, the site.
    let settings = millwright::ItemSettings::read(given).expect("the verb stops with 78");
    let call = millwright::item_parse("issue", &["9".to_owned()]).unwrap();
    let (repo, _) = call.target(&settings.repo);
    assert_eq!(repo, REPO);
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&s.world));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = millwright::item_run(&call.verb, &repo, &site, &mut out, &mut err).await;
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    assert_eq!(String::from_utf8_lossy(&out), "#9 state=open Fix the map\n");
    // `--repo` may name the backlog and each component.
    for named in ["acme/backlog", "acme/docs"] {
        assert!(settings.allows(named), "{named}");
    }
    assert!(!settings.allows("acme/other"));
}

/// The App's account as a site that names it by its bare slug: `me`
/// answers the slug with kind Unknown and an id, as the plugin's host
/// cannot say more of its own account, and the account is known by login
/// only as `tehas-bot[bot]`, a Bot of that same id, as GitHub's REST
/// names an App and its bare slug may name a person (slice 14).
struct SlugApp {
    inner: Box<dyn tehas_ports::Identity + Send>,
}

/// The slug such a site answers its own account with.
const SLUG: &str = "tehas-bot";
/// The id both of its answers name for it.
const SLUG_ID: &str = "777";

impl tehas_ports::Reports for SlugApp {
    fn take_reports(&mut self) -> tehas_ports::Got<Vec<tehas_ports::Report>> {
        self.inner.take_reports()
    }
}

impl tehas_ports::Identity for SlugApp {
    fn me(&mut self) -> tehas_ports::Got<tehas_ports::Account> {
        let mut a = tehas_ports::Account::new(
            tehas_ports::Realm::CodeHost,
            tehas_ports::Login::new(SLUG),
            tehas_ports::AccountKind::Unknown,
        );
        a.id = Some(tehas_ports::AccountId::new(SLUG_ID));
        Ok(a)
    }
    fn standing(
        &mut self,
        who: &tehas_ports::AccountId,
    ) -> tehas_ports::Got<tehas_ports::Standing> {
        self.inner.standing(who)
    }
    fn account_by_login(
        &mut self,
        login: &tehas_ports::Login,
    ) -> tehas_ports::Got<tehas_ports::Account> {
        let l = login.as_str();
        if queue::login::same_login(l, "tehas-bot[bot]") {
            // Only the suffixed word names the App here: the bare slug is
            // no account of this site, as it may name a person.
            if l.to_ascii_lowercase().ends_with("[bot]") {
                let mut a = tehas_ports::Account::new(
                    tehas_ports::Realm::CodeHost,
                    tehas_ports::Login::new("tehas-bot[bot]"),
                    tehas_ports::AccountKind::Bot,
                );
                a.id = Some(tehas_ports::AccountId::new(SLUG_ID));
                return Ok(a);
            }
            return Err(tehas_ports::Outcome::NotFound);
        }
        self.inner.account_by_login(login)
    }
    fn assignable(&mut self, who: &tehas_ports::AccountId) -> tehas_ports::Got<bool> {
        self.inner.assignable(who)
    }
}

/// The site answers the App by its bare slug and knows its account by the
/// suffixed word alone: the word the session hands pi, learned from what
/// that site says, takes the verb `stuck` to the factory's account, which
/// does not end with 2 (tehas-app/tehas-industry#3114). The serve rig reads
/// the App's account on a site of its own, so the word is learned here as
/// the workshop learns it, by `AppLogin::learn`.
#[tokio::test]
async fn a_verb_finds_the_app_the_site_names_by_its_bot_login() {
    let world = World::new();
    let inner = ports_fake::person_keep(&world, LOGIN, Arc::new(FakeSite::new(&world)));
    let hooks = crate::ports_forward::Hooks {
        identity: Some(Arc::new(|site, by, caller| {
            Ok(Box::new(SlugApp {
                inner: site.identity(by, caller)?,
            }) as Box<dyn tehas_ports::Identity + Send>)
        })),
        ..Default::default()
    };
    let site: Arc<dyn Site> = Arc::new(crate::ports_forward::PassSite::with(inner, hooks));
    // What the site says of the App's own account, as the workshop reads it.
    let (_, read) = port_site::pass::bot_id(&site, port_site::callers::WORKSHOP_TOKENS)
        .await
        .unwrap();
    assert_eq!(read, SLUG, "the site names the App by its bare slug");
    let told = workshop_sessions::AppLogin::default();
    told.learn(&read);
    assert_eq!(&*told, format!("{SLUG}[bot]"), "the login pi is told");
    // The verb takes that word and finds the factory's account: none
    // stuck is no line and no failure, where the bare slug names no
    // account of the App's and the read fails as the verb ends with 2.
    let said = millwright::Said::default();
    let found = millwright::stuck_of(&site, &said, &told, 0).await;
    assert!(found.is_ok(), "stuck with the told login: {found:?}");
    let bare = millwright::stuck_of(&site, &said, SLUG, 0).await;
    assert!(bare.is_err(), "the bare slug names no bot: {bare:?}");
}

/// pi's settings are written under the HOME serve is given, and so never
/// under the user's real home when a test runs serve.
#[tokio::test]
async fn pi_s_settings_are_written_under_serve_s_home() {
    if no_sandbox() {
        return;
    }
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
    // The program names itself with every link followed, and cargo names it
    // as the build folder was given: the same file, not always the same text.
    let real = |p: &str| {
        std::fs::canonicalize(p).unwrap_or_else(|e| panic!("{p:?}: {e}: {}", settings.display()))
    };
    assert_eq!(
        real(doc["shellPath"].as_str().unwrap_or_default()),
        real(env!("CARGO_BIN_EXE_industry-workshop")),
        "{}: {doc}",
        settings.display()
    );
}

/// A variable that is not Unicode stops nothing, whether pi would get it or
/// not. One of the four is left out, and the others still reach pi.
#[tokio::test]
async fn serve_starts_pi_when_a_variable_is_not_unicode() {
    if no_sandbox() {
        return;
    }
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
    if no_sandbox() {
        return;
    }
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes_with_own_turn();
    s.settings_of_a_repository();
    let secrets = s.secrets();
    write_mode(&secrets.join("INDUSTRY_MCP_KEY_ACME_WEB"), MCP_KEY, 0o600);
    let _served = s.serve(&secrets).await;
    s.up().await;

    // The one token serve mints is the settings pull's. pi cannot read it
    // before it is written, so neither does this.
    let pulls = s.d.path().join("state/pull-adapter/token");
    let mut written = String::new();
    for _ in 0..200 {
        written = std::fs::read_to_string(&pulls).unwrap_or_default();
        if !written.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(written.trim(), TOKEN, "the pull's token is minted");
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
    if no_sandbox() {
        return;
    }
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
        let button = format!("Sign in with {}", port_site::entry::label());
        assert!(body.contains(&button), "{host}{path}");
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

/// A factory of the settings that `[workshop]` does not name shows its page
/// to the labellers of its own `instance.env`, and the log names the one
/// whose list is empty.
#[tokio::test]
async fn a_factory_without_a_chat_shows_its_page_to_its_labellers() {
    if no_sandbox() {
        return;
    }
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example/factories/acme-web");
    for (name, labeller) in [("acme-api", LOGIN), ("acme-ops", "alice"), ("acme-dry", "")] {
        let dir = s.repo.join("factories").join(name);
        copy_tree(&example, &dir);
        let env = dir.join("instance.env");
        let text = std::fs::read_to_string(&env).unwrap();
        let text = text.replace("acme-web", name).replace("alice", labeller);
        std::fs::write(&env, text).unwrap();
    }
    s.fakes();
    let secrets = s.secrets();
    let served = s.serve(&secrets).await;
    s.up().await;
    let (code, cookie) = s.sign_in_on("industry.tehas", "good").await;
    assert!(cookie.is_some(), "{code}");
    for (name, status) in [("acme-api", 200), ("acme-ops", 403), ("acme-dry", 403)] {
        let path = format!("/factory/{name}");
        let got = s
            .request("GET", "industry.tehas", &path, cookie.as_deref(), None)
            .await;
        assert_eq!(got.0, status, "{name}: {}", got.2);
    }
    let said = served.stop().await;
    let shut: Vec<&str> = said
        .lines()
        .filter(|l| l.contains("answers nobody"))
        .collect();
    assert_eq!(
        shut,
        ["industry-workshop: acme-dry: its page answers nobody: \
             factories/acme-dry/instance.env: TEHAS_ALLOWED_LABELERS names nobody"]
    );
}

/// The page of a public repository answers without a sign-in, once the
/// workshop has read by itself that it is public.
#[tokio::test]
async fn a_public_repositorys_page_answers_without_a_sign_in() {
    if no_sandbox() {
        return;
    }
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    s.fakes();
    let secrets = s.secrets();
    let _served = s.serve(&secrets).await;
    s.up().await;
    let answers = async {
        loop {
            let page = s.request("GET", "industry.tehas", "/factory/acme-web", None, None);
            let (status, _, body) = page.await;
            assert_eq!(status, 200, "{body}");
            if !body.contains("href=\"/auth/signin?back=") {
                return body;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let answers = tokio::time::timeout(Duration::from_secs(30), answers).await;
    assert!(answers.expect("the page").contains("acme-web"));
}

#[tokio::test]
async fn a_sign_in_with_a_bad_state_or_code_opens_no_session() {
    if no_sandbox() {
        return;
    }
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

/// A managed user of an enterprise signs in, on the chat's site and on the
/// landing site, and the pages name them by their whole login.
#[tokio::test]
async fn a_managed_user_signs_in_and_is_shown() {
    if no_sandbox() {
        return;
    }
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup(&mcp.url);
    s.fakes();
    let secrets = s.secrets();
    let _served = s.serve(&secrets).await;
    s.up().await;
    for host in ["chat.tehas", "industry.tehas"] {
        let (status, cookie) = s.sign_in_on(host, "code-0").await;
        assert_eq!(status, 303, "{host}");
        let cookie = cookie.expect("a session");
        let (status, _, page) = s.request("GET", host, "/", Some(&cookie), None).await;
        assert_eq!(status, 200, "{host}");
        assert!(page.contains(ACCOUNTS[0]), "{host}: {page}");
    }
    for (n, login) in ACCOUNTS.iter().enumerate().skip(1) {
        let (status, cookie) = s.sign_in(&format!("code-{n}")).await;
        assert_eq!((status, cookie), (400, None), "{login:?}");
    }
}

#[tokio::test]
async fn a_state_is_used_once_and_only_by_the_browser_that_started_it() {
    if no_sandbox() {
        return;
    }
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

/// The proxy's word helps to count and holds nobody's session. While the proxy
/// names another address, or sends another word than the workshop has, a person
/// stays signed in and a sign-in under way ends well. A workshop that starts again
/// with another word has signed everyone out, as each start does, and a sign-in
/// begins again at once.
///
/// serve takes the bridge's address from the settings and the word from its
/// secrets, and tells the Interface's program of them: its log says of a request
/// with another word that it was not the proxy's. The word itself nobody says.
///
/// That one visitor's many begun sign-ins push out nobody's is held in the
/// Interface, which keeps no begun sign-in and so has no table to push from:
/// `a_sign_in_under_way_outlasts_any_number_of_others` of tehas-app/tehas-interface,
/// crates/auth/tests/it/under_way.rs.
#[tokio::test]
async fn another_address_or_word_ends_no_session_and_no_sign_in() {
    if no_sandbox_or_address() {
        return;
    }
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup_behind_the_proxy(&mcp.url);
    s.fakes();
    let secrets = s.secrets();
    let word = secrets.join(settings::bridge::CALLER_WORD);
    let host = "chat.tehas";
    let (one, two) = (Some("203.0.113.7"), Some("203.0.113.8"));
    let another = "5ec2e8";
    for (ours, next) in [(PROXY_WORD, another), (another, PROXY_WORD)] {
        write_mode(&word, &format!("{ours}\n"), 0o600);
        let served = s.serve(&secrets).await;
        s.up().await;
        let cookie = s.cookie.lock().unwrap().clone().unwrap();
        // Begun without the word and ended with it, the other way round, and by two
        // addresses.
        for (begins, ends) in [(None, one), (one, None), (one, two)] {
            let (state, nonce) = s.start_sign_in_from(host, begins).await;
            let back = format!("/auth/callback?code=good&state={state}");
            let got = s.request_from(ends, "GET", host, &back, Some(&nonce), None);
            let (status, _, body) = got.await;
            assert_eq!(status, 303, "{begins:?} {ends:?}: {body}");
            for from in [begins, ends] {
                let api = "/api/factories";
                let got = s.request_from(from, "GET", host, api, Some(&cookie), None);
                assert_eq!(got.await.0, 200, "{from:?}");
            }
        }
        let (state, nonce) = s.start_sign_in_from(host, one).await;
        let said = served.stop().await;
        for word in [PROXY_WORD, another] {
            assert!(!said.contains(word), "{said}");
        }

        write_mode(&word, &format!("{next}\n"), 0o600);
        let served = s.serve(&secrets).await;
        let back = format!("/auth/callback?code=good&state={state}");
        let got = s.request_from(one, "GET", host, &back, Some(&nonce), None);
        assert_eq!(got.await.0, 400);
        let (state, nonce) = s.start_sign_in_from(host, one).await;
        let back = format!("/auth/callback?code=good&state={state}");
        let got = s.request_from(one, "GET", host, &back, Some(&nonce), None);
        assert_eq!(got.await.0, 303);
        // Every request to this start had PROXY_WORD, which is the proxy's or not.
        let said = served.stop().await;
        let unproven = said.contains("and not with its word");
        assert_eq!(unproven, next != PROXY_WORD, "{said}");
    }
}

#[tokio::test]
async fn signout_forgets_the_session_from_the_site_only() {
    if no_sandbox() {
        return;
    }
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
    if no_sandbox() {
        return;
    }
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
    if no_sandbox() {
        return;
    }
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
    let mine = sockets(&served.pid().await.to_string());
    let theirs = sockets(&child_pid);
    let shared: Vec<_> = mine.intersection(&theirs).collect();
    assert!(
        shared.is_empty(),
        "pi holds the workshop's sockets: {shared:?}"
    );
}

#[tokio::test]
async fn without_the_sign_in_s_secrets_or_url_is_78_before_pi_starts() {
    if no_sandbox() {
        return;
    }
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
    let out = s.handed(&secrets).await.output().await.unwrap();
    assert_eq!(out.status.code(), Some(78));
    let err = String::from_utf8_lossy(&out.stderr);
    // The refusal names the new spelling.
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
    if no_sandbox() {
        return;
    }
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
                // scope it was asked for, with the id the row's own facts
                // give it. The files reads are the settings repository's
                // alone, and every other scope the home repository's.
                let of = match scope {
                    tehas_ports::Scope::Files => SETTINGS_REPO,
                    _ => REPO,
                };
                end_mint(&tehas_ports::Minted::new(
                    tehas_ports::Token::new(
                        tehas_ports::Secret::new(TOKEN),
                        tehas_ports::At::new(4_000_000_000),
                    ),
                    scope,
                    tehas_ports::ProjectName::new(of),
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
                let whose = code.strip_prefix("code-").and_then(|n| n.parse().ok());
                let login = match whose.map(|n: usize| ACCOUNTS[n]) {
                    Some(login) => login,
                    None if code == "good" => LOGIN,
                    // A code this host never took: refused, as the real
                    // host refuses it before anything is answered.
                    None => return Err(tehas_ports::Outcome::Forbidden),
                };
                let mut account = tehas_ports::Account::new(
                    tehas_ports::Realm::CodeHost,
                    tehas_ports::Login::new(login),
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
    if no_sandbox() {
        return;
    }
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
    if no_sandbox() {
        return;
    }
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
    if no_sandbox() {
        return;
    }
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    append(
        &s.repo.join("industry.toml"),
        "\n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"127.0.0.1:8493\"\n\
         \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    let out = s.handed(&secrets).await.output().await.unwrap();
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
    let s = setup_with_door("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    append(
        &s.repo.join("industry.toml"),
        "\n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"127.0.0.1:8493\"\n\
             \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n",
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
    let s = setup_with_door("http://127.0.0.1:9/mcp");
    s.fakes();
    let secrets = s.secrets();
    append(
        &s.repo.join("industry.toml"),
        &format!(
            "\n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"127.0.0.1:8493\"\n{grants}\n\
             \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n"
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
    if no_sandbox_or_address() {
        return;
    }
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
    if no_sandbox_or_address() {
        return;
    }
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
    if no_sandbox() {
        return;
    }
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
    let out = s.handed(&secrets).await.output().await.unwrap();
    assert_eq!(out.status.code(), Some(78));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("INDUSTRY_ANNEX_OBEYA_KEY"), "{err}");
    assert!(!err.contains("INDUSTRY_OBEYA_KEY"), "{err}");
    assert!(!err.contains("legacy-old-key"), "{err}");
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

#[tokio::test]
async fn obeya_out_with_the_2_0_key_left_boots_and_its_door_is_shut() {
    if no_sandbox_or_address() {
        return;
    }
    // Obeya out and the old key left: a host that took Obeya out (no
    // [annex.obeya]) and still holds 2.0's key file, as the guide leaves
    // it until its last step. The workshop boots, the annex door refuses
    // that key in the annex key header, and nothing it says names the old
    // file.
    let s = setup_with_door("http://127.0.0.1:9/mcp");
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
    if no_sandbox_or_address() {
        return;
    }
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

#[tokio::test]
async fn a_workshop_with_no_obeya_starts_with_no_row_for_obeya_s_repository() {
    if no_sandbox_or_address() {
        return;
    }
    // v2.2.0-beta.1 asked for the debug report's site always, and ended 78
    // where the settings set up no Obeya annex and so give no row for its
    // repository. Obeya is optional: the workshop starts and serves, keeps
    // no report site, and a debug report pressed there files nothing.
    let s = setup_with_door("http://127.0.0.1:9/mcp");
    s.without_obeya_s_row();
    s.fakes();
    let secrets = s.secrets();
    let served = s.serve(&secrets).await;
    s.up().await;
    let (status, body) = s.ask("GET", "/api/factories", None).await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("acme-web"), "{body}");
    // The press reaches no filing: with no Obeya, its door is shut, at the annexes'
    // port, where Caddy sends it, and at the people's address.
    let cookie = s.cookie.lock().unwrap().clone().unwrap();
    let wrote = s.world.wrote().len();
    let host = "industry.tehas";
    let path = "/annex/obeya/f/acme-web/report";
    let report = json!({"title": "T", "expected": "E", "instead": "", "body": "out"});
    let with = [("cookie", cookie.as_str())];
    let door = presses::send(&s, ("POST", host, path), &with, Some(report.clone())).await;
    let (status, _, body) = s
        .request("POST", host, path, Some(&cookie), Some(report))
        .await;
    for (status, body) in [door, (status, body)] {
        assert!(
            (400..500).contains(&status),
            "a debug report was taken: {status} {body}"
        );
    }
    assert_eq!(s.world.wrote().len(), wrote, "the press wrote to GitHub");
    let err = served.stop().await;
    assert!(!err.contains("the debug report's site"), "{err}");
    assert!(!err.contains(workshop::report::REPO), "{err}");
}

#[tokio::test]
async fn obeya_set_up_with_no_row_for_its_repository_is_78() {
    if no_sandbox() {
        return;
    }
    // Where the settings register the Obeya annex they give the workshop a
    // row for Obeya's repository; that row missing is a fault of the
    // settings, and the start ends 78 naming the debug report's site.
    let s = setup("http://127.0.0.1:9/mcp");
    s.without_obeya_s_row();
    s.fakes();
    let secrets = s.secrets();
    append(
        &s.repo.join("industry.toml"),
        "\n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"127.0.0.1:8493\"\n\
             \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    write_mode(
        &secrets.join("INDUSTRY_ANNEX_OBEYA_KEY"),
        "annex-key",
        0o600,
    );
    // Bounded: a workshop that started in place of ending is killed when
    // the wait drops it.
    let mut c = s.handed(&secrets).await;
    let out = tokio::time::timeout(Duration::from_secs(60), c.output())
        .await
        .expect("the workshop started with Obeya set up and no row for its repository")
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(
        err.contains(&format!(
            "industry-workshop: the debug report's site: no row names {}",
            workshop::report::REPO
        )),
        "{err}"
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
    if no_sandbox() {
        return;
    }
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
    if no_sandbox() {
        return;
    }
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
    assert!(body.contains(&format!("Sign in with {}", port_site::entry::label())));
}

/// systemd stops the service with SIGTERM. Workshop then closes each pi's
/// stdin and waits for it before it ends: a pi killed, or left writing into
/// a pipe no one reads, dies on EPIPE mid-action.
#[tokio::test]
async fn sigterm_stops_each_pi_in_order_and_exits_0() {
    if no_sandbox() {
        return;
    }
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

    let pid = served.pid().await.to_string();
    let killed = std::process::Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .unwrap();
    assert!(killed.success());
    // Four times the grace of a pi. No call here is slow, so the 75 seconds
    // that work already begun may have are not waited for.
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
    if no_sandbox() {
        return;
    }
    let s = setup("http://127.0.0.1:9/mcp");
    without_github(&s);
    s.fakes();
    let secrets = s.secrets();
    write_mode(&secrets.join("INDUSTRY_GITHUB_APP_ID"), "123456\n", 0o600);
    let out = s.handed(&secrets).await.output().await.unwrap();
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
    if no_sandbox() {
        return;
    }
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
    // Its own uid is not root's here, and the user it is to become is another than
    // those of the sockets.
    let out = s
        .handed_as(&s.secrets(), &[])
        .await
        .arg("--keys")
        .arg(&keys)
        .arg("--user")
        .arg(OWN_USER)
        .output()
        .await
        .unwrap();
    assert_eq!(out.status.code(), Some(78));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("must be started as root"), "{err}");
    assert!(!s.d.path().join("log/starts").exists(), "pi was started");
}

/// --keys and --user belong together: one without the other is a setting
/// missing, and serve stops with 78 before anything runs.
#[tokio::test]
async fn keys_without_user_is_78() {
    if no_sandbox() {
        return;
    }
    let s = setup("http://127.0.0.1:9/mcp");
    s.fakes();
    let keys = s.d.path().join("keys");
    std::fs::create_dir_all(&keys).unwrap();
    let out = s
        .handed(&s.secrets())
        .await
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

/// The requests the fake gate was asked, one a line.
fn gate_asked(s: &Setup) -> String {
    std::fs::read_to_string(s.d.path().join("log/gate")).unwrap_or_default()
}

/// The repository's World with ticket 9 waiting on ticket 8 by a link the
/// App made, whose marker is gone: the fields pass retracts it once it can
/// tell the link is the App's own. Its events name the App as `kind`; asked
/// who it is, the site cannot say the kind, as the plugin cannot. That answer
/// is written by hand: no recording of the plugin's own `me` is in this
/// repository.
fn linked_by_the_app(kind: AccountKind) -> World {
    let world = World::new()
        .named(REPO)
        .with_account(FACTORY, kind, Standing::Write);
    // Ticket 8 is ready, so the sync has an order to send.
    for (n, labels) in [(8, json!([{"name": "tehas:ready"}])), (9, json!([]))] {
        ports_fake::put(
            &world,
            &json!({"number": n, "title": format!("chore: part {n}"), "state": "OPEN",
                    "labels": {"nodes": labels}}),
        );
    }
    FakeSite::new(&world)
        .ticket_writes(&Actor::Ours(Scope::Full), Caller::new("workshop.test"))
        .unwrap()
        .wait_on(&world.key(9), &Item::Ticket(world.key(8)))
        .unwrap();
    world.with_account(FACTORY, AccountKind::Unknown, Standing::Write)
}

/// The App's account not read at the start, and read by a later sync: the
/// id reaches every site of the workshop, so a link the App made is told as
/// its own on a host that judges by the id each call names, and is
/// retracted. The line that says so is true (tehas-app/tehas-industry#3114).
#[tokio::test]
async fn an_app_account_read_by_a_later_sync_reaches_the_sites() {
    if no_sandbox() {
        return;
    }
    let mcp = fake_mcp::start(fake_mcp::Script::default().tool(
        FactoryTool::Status.name(),
        json!({"status": "pass", "cycles": []}),
    ));
    let s = setup(&mcp.url);
    append(
        &s.repo.join("factories/acme-web/factory.toml"),
        "\n[workshop]\ntickets = \"managed\"\n",
    );
    let named = linked_by_the_app(AccountKind::Ours);
    let unnamed = linked_by_the_app(AccountKind::Bot);
    let report: Arc<dyn Site> =
        Arc::new(FakeSite::new(&World::new().named(workshop::report::REPO)));
    let row = |named: Arc<dyn Site>, unnamed: Arc<dyn Site>| ById {
        id: FACTORY_ID,
        named,
        unnamed,
    };
    let failing = Faulty::new(FakeSite::new(&unnamed))
        .on(Op::Identity(IdentityOp::Me), Fault::Unreachable)
        .times(1);
    *s.hosts.lock().unwrap() = Some(Hosts::by_id(
        &[
            (
                REPO,
                row(Arc::new(FakeSite::new(&named)), Arc::new(failing)),
            ),
            (workshop::report::REPO, row(report.clone(), report)),
        ],
        Some(s.cred.clone()),
    ));
    s.fakes();
    let served = s.serve(&s.secrets()).await;
    let retracted = || {
        named.wrote().iter().any(
            |w| matches!(&w.what, Write::StopWaiting { ticket, .. } if *ticket == named.key(9)),
        )
    };
    for _ in 0..400 {
        if retracted() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let held = retracted();
    let said = served.stop().await;
    assert!(
        said.contains("the adapter's app's bot account could not be read"),
        "the start's read failed: {said}"
    );
    assert!(
        said.contains("acme-web: the adapter's app's bot account was read"),
        "a sync read it: {said}"
    );
    assert!(held, "the App's own link still stands: {said}");
}

/// The App's login not read at the start, and read by a later sync: each
/// place that holds it reads it as it stands now, with no restart. The
/// App's blocked marker holds its ticket, its question is an open ask in
/// Obeya, and the next pi is started with it (tehas-app/tehas-industry#3114).
#[tokio::test]
async fn the_apps_login_read_by_a_later_sync_reaches_the_markers_obeya_and_pi() {
    if no_sandbox_or_address() {
        return;
    }
    let mcp = fake_mcp::start(fake_mcp::Script::default().tool(
        FactoryTool::Status.name(),
        json!({"status": "pass", "cycles": []}),
    ));
    let s = setup_with_door(&mcp.url);
    append(
        &s.repo.join("industry.toml"),
        "annexes = [\"obeya\"]\n\n[annex.obeya]\nurl = \"http://obeya.tehas\"\n\
             listen = \"127.0.0.1:8493\"\ngrants = [\"factory.read\", \"tickets.read\"]\n\
             \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    let said_by_the_app = |n: u64, labels: Value, body: &str| {
        ports_fake::put(
            &s.world,
            &json!({"number": n, "title": format!("Part {n}"), "state": "OPEN",
                    "labels": {"nodes": labels},
                    "comments": {"nodes": [{"author": {"login": FACTORY}, "body": body}]}}),
        );
    };
    // Ticket 8 is ready, so the sync has an order to send.
    said_by_the_app(8, json!([{"name": "tehas:ready"}]), "Noted.");
    said_by_the_app(
        7,
        json!([{"name": "tehas:ready"}, {"name": "tehas:blocked"}]),
        "Waits.",
    );
    let blocked = Marker::Blocked {
        by: vec![Ref::Here(s.world.key(8))],
    };
    s.world
        .clone()
        .ticket(7, |t| t.comment_marked(FACTORY, "", vec![blocked]));
    said_by_the_app(
        9,
        json!([{"name": queue::ticket::NEEDS_PERSON}]),
        "<!-- tehas:millwright issue=9 action=ask -->\n**The question**\n\n> Which one?",
    );
    // The start's read fails, and every later read of the App's account
    // waits until the first pi has started: so that pi is started before
    // any sync learns the login, whichever runs first, and the next pi
    // after it.
    // The workshop promises no empty login to the first pi: on a host whose
    // sync reads the App's account before pi starts, pi is told it at once.
    // What it promises is the hand-over when the start's read failed: a pi
    // started before the first read that works gets the login at its next
    // start. This gate holds every later read until the first pi has
    // started, so that case is the one this test proves, on any runner.
    let first_pi = Gate::new();
    let failing = Faulty::new(FakeSite::new(&s.world))
        .on(Op::Identity(IdentityOp::Me), Fault::Unreachable)
        .times(1)
        .on(Op::Identity(IdentityOp::Me), Fault::Held(first_pi))
        .by(Actor::Ours(Scope::Read))
        .after(1);
    s.serve_site(ports_fake::person_keep(&s.world, LOGIN, Arc::new(failing)));
    s.fakes();
    let secrets = s.secrets();
    write_mode(
        &secrets.join("INDUSTRY_ANNEX_OBEYA_KEY"),
        "annex-key",
        0o600,
    );
    let served = s.serve(&secrets).await;
    s.up().await;
    let log = |name: &str| {
        let text = std::fs::read_to_string(s.d.path().join("log").join(name));
        text.map(|t| t.trim().to_owned()).ok()
    };
    let mut rows = Value::Null;
    for _ in 0..400 {
        let path = "/annex/obeya/f/acme-web/tickets";
        let (status, body) = s.door_ask_at("annex-key", path).await;
        assert_eq!(status, 200, "{body}");
        rows = serde_json::from_str::<Value>(&body).unwrap()["tickets"].take();
        if log("starts").is_some() {
            first_pi.open();
        }
        if rows.as_array().is_some_and(|r| !r.is_empty()) && log("starts").is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    first_pi.open();
    assert_eq!(log("login").as_deref(), Some(""), "pi started before it");
    // pi stops, and the session starts the next one.
    let (status, _) = s
        .ask("POST", "/api/acme-web/say", Some(json!({"text": "die"})))
        .await;
    assert_eq!(status, 200);
    let logins = || [log("login"), log("factory-login")].map(Option::unwrap_or_default);
    // The workshop keeps the App's login as `<slug>[bot]`, whichever way
    // the site named it (tehas-app/tehas-industry#3114).
    let bot = format!("{FACTORY}[bot]");
    for _ in 0..400 {
        if logins() == [bot.clone(), bot.clone()] {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let logins = logins();
    let said = served.stop().await;
    assert!(
        said.contains("the adapter's app's bot account could not be read"),
        "the start's read failed: {said}"
    );
    let row = |n: u64| {
        let all = rows.as_array().unwrap();
        all.iter().find(|r| r["issue"] == n).unwrap_or(&Value::Null)
    };
    assert_eq!(
        row(7)["waits"],
        json!([8]),
        "the App's marker: {rows} {said}"
    );
    assert_eq!(row(9)["asked"], true, "the millwright's question: {rows}");
    assert_eq!(logins, [bot.clone(), bot], "the next pi's logins: {said}");
}

/// One of a sender's calls: the status and the JSON.
async fn sender_asks(s: &Setup, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let stream = TcpStream::connect(s.door.at()).await.unwrap();
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(conn);
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "chat.tehas")
        .header("authorization", "Bearer key-of-the-sender")
        .body(Full::new(Bytes::from(
            body.map(|b| b.to_string()).unwrap_or_default(),
        )))
        .unwrap();
    let resp = tx.send_request(req).await.unwrap();
    let status = resp.status().as_u16();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// The state of the sender's message `id` once it is no longer `waiting`.
async fn settled(s: &Setup, id: i64) -> Value {
    let path = format!("/api/acme-web/messages/{id}");
    for _ in 0..600 {
        let (status, got) = sender_asks(s, "GET", &path, None).await;
        assert_eq!(status, 200, "{got}");
        if got["state"] != "waiting" {
            return got;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("message {id} waits still");
}

/// The workshop is killed in the middle of a sender's turn and started again
/// (#3367): the turn, which may have done a part of its work, is not begun
/// again, neither by the start nor by the same post under its key, and the
/// sender reads that no answer comes. What was answered before stays, and a
/// message posted now is answered.
#[tokio::test]
async fn a_turn_cut_by_a_restart_is_not_begun_again() {
    if no_sandbox_or_address() {
        return;
    }
    const PART: &str = "wait-for-go with the second part";
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let s = setup_with_door(&mcp.url);
    append(
        &s.repo.join("industry.toml"),
        "\n[workshop.senders.work-session]\nfactories = [\"acme-web\"]\n",
    );
    s.fakes();
    let secrets = s.secrets();
    write_mode(
        &secrets.join("INDUSTRY_WORKSHOP_SENDER_WORK_SESSION"),
        "key-of-the-sender",
        0o600,
    );
    let post = |key: &str, text: &str| {
        let body = json!({"key": key, "message": text});
        sender_asks(&s, "POST", "/api/acme-web/messages", Some(body))
    };
    let log = |name: &str| std::fs::read_to_string(s.d.path().join("log").join(name));

    let mut served = s.serve(&secrets).await;
    let first = post("k-1", "hello").await.1["id"].as_i64().unwrap();
    let answered = json!({"state": "answered", "answer": REPLY});
    assert_eq!(settled(&s, first).await, answered);
    let cut = post("k-2", PART).await.1["id"].as_i64().unwrap();
    for _ in 0..600 {
        if log("records-1").unwrap_or_default().contains(PART) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(log("records-1").unwrap().contains(PART), "no turn began");
    // The turn goes on only once the workshop is gone. Its log is not read
    // to the end: the fake pi, which holds it open too, waits for `go`.
    served.kill().await;
    std::fs::write(s.d.path().join("log/go"), "").unwrap();

    let _served = s.serve(&secrets).await;
    assert_eq!(settled(&s, cut).await["state"], "not-answered");
    assert_eq!(settled(&s, first).await, answered);
    let again = post("k-2", PART).await;
    assert_eq!(again, (202, json!({"id": cut, "repeated": true})));
    let new = post("k-3", "reply-quiet").await.1["id"].as_i64().unwrap();
    assert_eq!(settled(&s, new).await["state"], "answered");
    assert_eq!(settled(&s, cut).await["state"], "not-answered");

    // The new pi has the message once, quoted among what was said, with the
    // word that it is not to be taken up again.
    let read = log("records-2").unwrap();
    assert_eq!(read.matches(PART).count(), 1, "{read}");
    let (before, after) = read.split_once(PART).unwrap();
    assert!(before.contains("Where you left off"), "{read}");
    let word = "\\n[The workshop started again before this message was answered";
    assert!(after.starts_with(word), "{read}");
}
