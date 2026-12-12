//! The fake host, `testing::fake_host` on provision's `Runner`, whose
//! GitHub is an address nothing listens on, so no test reaches the real
//! one. A test that reads GitHub gives its runner tehas's fake site over a
//! `World` (`Runner::code_host_site`).

#![allow(dead_code)]

use std::io;
use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use provision::Output;
use provision::create::Runner;
use testing::fake_host::{self, Reply};

/// The example tree, loaded from a copy of its own whose gateway names a
/// listener certificate that reads ([`testing::give_example_listener_cert`]):
/// the example names it at a host path no test host has. The folder outlives
/// this value on purpose: a loaded `Settings` names the copied files, and a
/// test reads a factory's files from it. It has no `[fleet]` or `[obeya]`,
/// fields only the loader sets, and stops here if it gains one; a test sets
/// the public fields it needs.
pub fn loaded() -> settings::Settings {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let dir = testing::TestDir::new("provision-example");
    testing::copy_example(&root, &dir, settings::adapter_cert_set);
    let s = settings::load(&dir).unwrap();
    assert!(!s.obeya_on());
    assert!(settings::view::Fleet::of(&s).is_err());
    std::mem::forget(dir);
    s
}

/// The fake host.
#[derive(Default)]
pub struct Host(fake_host::Host);

impl Deref for Host {
    type Target = fake_host::Host;

    fn deref(&self) -> &fake_host::Host {
        &self.0
    }
}

fn out(reply: Reply) -> io::Result<Output> {
    Ok(Output {
        status: Some(reply.status),
        stderr: if reply.ok() {
            String::new()
        } else {
            "failed".to_owned()
        },
        stdout: reply.stdout,
        stderr_bytes: 0,
    })
}

impl Runner for Host {
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        out(self.call(program, args))
    }

    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        out(self.call_within(program, args, bound))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        out(self.call(program, args))
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        out(self.call_input(program, args, stdin))
    }

    fn github_api(&self) -> String {
        "http://127.0.0.1:9".to_owned()
    }
}

/// The host command a step runs.
pub fn step_line(s: &provision::create::Step) -> &provision::create::HostLine {
    s.line().expect("a step on the host")
}

/// The command line a step runs, as its runner is asked it: a step on the
/// host as it is, a step on a machine as the machine port writes it. Its
/// `unless` is not asked.
pub fn line_of(s: &provision::create::Step) -> String {
    let host = Host::default();
    let step = provision::create::Step {
        unless: None,
        ..s.clone()
    };
    provision::create::run_steps(&host, &[step], &mut |_: &str| {}).expect("the step runs");
    host.calls.borrow().last().cloned().expect("a call")
}

/// The fake host for the host's commands, and the machine port's fake for
/// the machines: a test of a caller that asks both.
#[derive(Default)]
pub struct OnPort {
    pub host: Host,
    pub port: provision::FakeMachines,
    /// How many calls the port had been asked at each of the host's calls.
    seen: std::cell::RefCell<Vec<usize>>,
}

impl Deref for OnPort {
    type Target = Host;

    fn deref(&self) -> &Host {
        &self.host
    }
}

impl OnPort {
    fn keep(&self) {
        self.seen.borrow_mut().push(self.port.calls().len());
    }

    /// Every command of the host and every call of the port, in the order
    /// asked, a call of the port as [`told`] says it.
    pub fn all(&self) -> Vec<String> {
        let port: Vec<String> = self.port.calls().iter().map(told).collect();
        let mut all = Vec::new();
        let mut at = 0;
        for (line, n) in self.calls.borrow().iter().zip(self.seen.borrow().iter()) {
            all.extend_from_slice(&port[at..*n]);
            at = *n;
            all.push(line.clone());
        }
        all.extend_from_slice(&port[at..]);
        all
    }

    /// The runs the port was asked, as [`words`] says them.
    pub fn runs(&self) -> Vec<String> {
        self.port
            .calls()
            .iter()
            .filter_map(|c| match c {
                provision::Call::Exec(_, run, _) => Some(words(run)),
                _ => None,
            })
            .collect()
    }
}

/// A run's command, its program and its words.
pub fn words(run: &provision::Run) -> String {
    std::iter::once(run.cmd.program())
        .chain(run.cmd.args().iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A call of the port as [`OnPort::all`] shows it among the host's commands.
pub fn told(c: &provision::Call) -> String {
    match c {
        provision::Call::Exec(t, run, _) => format!(
            "port exec {}{}: {}",
            t.name(),
            run.cwd
                .as_ref()
                .map_or(String::new(), |c| format!(" in {}", c.as_str())),
            words(run)
        ),
        other => format!("port {other:?}"),
    }
}

impl Runner for OnPort {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.keep();
        self.host.ask(program, args)
    }

    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        self.keep();
        self.host.ask_within(program, args, bound)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.keep();
        self.host.run(program, args)
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.keep();
        self.host.run_env(program, args, env)
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.keep();
        self.host.ask_env(program, args, env)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        self.keep();
        self.host.input(program, args, stdin)
    }

    fn github_api(&self) -> String {
        self.host.github_api()
    }

    fn machines(&self) -> impl provision::Machines + '_ {
        &self.port
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        &self.port
    }
}

/// A factory's `tehas api --json`, naming every word of
/// [`factory_api::NEEDED`] but `without`: with none left out it is a factory
/// industry manages, and with one it is a factory it does not.
pub fn api_needed(without: &[&str]) -> String {
    let features: Vec<&str> = factory_api::NEEDED
        .into_iter()
        .filter(|f| !without.contains(f))
        .collect();
    serde_json::json!({"api": 1, "tehas": "v2.0.0", "repo": "acme/web", "features": features})
        .to_string()
}

/// A factory's client certificate and key for the adapter upstream
/// (#2634): the p256 fixture of the settings' `adapter-upstream/keys`,
/// copied into a directory (the key mode 0600), and the sha256 of its key,
/// which the factory pins.
pub struct ClientFiles {
    _dir: Option<testing::TestDir>,
    pub cert: std::path::PathBuf,
    pub key: std::path::PathBuf,
    pub cert_bytes: Vec<u8>,
    pub key_bytes: Vec<u8>,
    pub pin: [u8; 32],
}

impl ClientFiles {
    /// The files in a directory of their own, removed when dropped.
    pub fn new() -> ClientFiles {
        let dir = testing::TestDir::new("provision-client-files");
        let mut files = ClientFiles::at(&dir);
        files._dir = Some(dir);
        files
    }

    /// The files in `dir`, which outlives them.
    pub fn at(dir: &std::path::Path) -> ClientFiles {
        use std::os::unix::fs::PermissionsExt;
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../settings/tests/fixtures/adapter-upstream/keys");
        let read = |ext: &str| std::fs::read(fixtures.join(format!("p256.{ext}"))).unwrap();
        std::fs::create_dir_all(dir).unwrap();
        let cert = dir.join("client.pem");
        let key = dir.join("client.key");
        let (cert_bytes, key_bytes) = (read("pem"), read("key"));
        std::fs::write(&cert, &cert_bytes).unwrap();
        std::fs::write(&key, &key_bytes).unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let hex = String::from_utf8(read("spki")).unwrap();
        let mut pin = [0u8; 32];
        for (i, b) in pin.iter_mut().enumerate() {
            *b = u8::from_str_radix(&hex.trim()[2 * i..2 * i + 2], 16).unwrap();
        }
        ClientFiles {
            _dir: None,
            cert,
            key,
            cert_bytes,
            key_bytes,
            pin,
        }
    }

    /// Factory `f` given these files and their pin.
    pub fn give(&self, f: &mut settings::Factory) {
        f.adapter_spki = vec![self.pin];
        f.adapter_client_cert = Some(self.cert.clone());
        f.adapter_client_key = Some(self.key.clone());
    }
}

/// The bytes of the installer member of the fixture releases: what
/// [`signed_release`] writes at `host/release/install` of the tarball, and
/// what a create is held to push as `install` and root to run.
pub const INSTALLER_BYTES: &[u8] =
    b"#!/bin/sh\n# tehas's release installer, a fixture of these tests\n";

/// A hook on the machine port's fake that copies the installer pushed by
/// the run under test out of that run's own work folder, while the create
/// or upgrade that pushed it still holds the folder open: the hook fires
/// when root runs `sh .../install --version ... --from <dir>`, takes the
/// name of `<dir>`, the folder the fetch wrote on the host, and reads the
/// `install` file held under that name in every live `industry-create-*`
/// folder of this host's temp directory. It records only bytes equal to
/// `expect`, so a folder of another run, live or stale, holds other bytes
/// and cannot answer for this one. A test packs `expect` into the
/// installer member of its own fixture tarball, so bytes recorded here
/// are that run's checked tarball's member, byte for byte; if the run
/// pushed other bytes or none, the copy stays empty and the test says so.
/// The work folder is removed when the run returns, so a test cannot read
/// it afterwards. The hook answers nothing and leaves every run to the
/// answers that were given it.
pub fn watch_installer(port: &provision::FakeMachines, expect: &[u8]) -> Arc<Mutex<Vec<u8>>> {
    let got = Arc::new(Mutex::new(Vec::new()));
    let store = Arc::clone(&got);
    let want = expect.to_owned();
    port.guest(move |_, run, _, _| {
        if run.who == provision::Who::Root
            && run.cmd.program() == "sh"
            && let Some(at) = run
                .cmd
                .args()
                .windows(2)
                .find(|w| w[0] == "--from")
                .map(|w| w[1].clone())
            && let Some(name) = std::path::Path::new(&at)
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_owned)
            && let Ok(dirs) = std::fs::read_dir(std::env::temp_dir())
        {
            for entry in dirs.flatten() {
                let path = entry.path();
                if !path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("industry-create-"))
                {
                    continue;
                }
                if let Ok(bytes) = std::fs::read(path.join(&name).join("install"))
                    && bytes == want
                {
                    let mut held = store.lock().unwrap_or_else(|e| e.into_inner());
                    if held.is_empty() {
                        *held = bytes;
                    }
                    break;
                }
            }
        }
        None
    });
    got
}

/// tehas's release `tag` as the fake code host takes it: the three tarball
/// files only, a real gzip tar signed with the seeded test key and holding
/// the installer at [`provision::layout::TEHAS_INSTALLER`], with the public
/// half of the key that holds them. The fetch's in-process check holds the
/// seeded key beside the vendored one under the `fakes` feature, so a law
/// that publishes these needs no answer of a key file.
pub fn signed_release(tag: &str) -> (Vec<(String, Vec<u8>)>, String) {
    provision::layout::signed_tehas_release(
        tag,
        &[(provision::layout::TEHAS_INSTALLER, INSTALLER_BYTES)],
    )
}

/// Industry's gateway with its adapter listener on 192.0.2.1:8481, named
/// `gw.example.org`, with a current and a next pin of the listener's.
pub fn named_gateway() -> settings::Gateway {
    settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: None,
        servers: Default::default(),
        models: r#"{"providers":{}}"#.to_owned(),
        catalog: None,
        adapter_listen: Some("192.0.2.1:8481".parse().unwrap()),
        adapter_cert: None,
        adapter_cert_key: None,
        adapter_name: Some("gw.example.org".to_owned()),
        adapter_cert_next: None,
        adapter_server_spki: vec![[0x11; 32], [0x22; 32]],
    }
}

/// The upstream the push gives the example's first factory beside
/// [`named_gateway`], with the word open and a release past the kit's, and
/// the client files it read, which must outlive it.
pub fn example_upstream() -> (ClientFiles, provision::create::Upstream) {
    let files = ClientFiles::new();
    let mut s = loaded();
    s.gateway = Some(named_gateway());
    let name = s.factories.keys().next().unwrap().clone();
    files.give(s.factories.get_mut(&name).unwrap());
    let mut words = factory_api::kit_words();
    words.push(factory_api::ADAPTER_UPSTREAM);
    let up = provision::create::upstream_push(&s, &s.factories[&name], &words, "v2.31.0")
        .unwrap()
        .unwrap();
    (files, up)
}
