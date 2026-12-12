//! The fake host, `testing::fake_host` on provision's `Runner`, whose
//! GitHub is an address nothing listens on, as provision's tests/it/common
//! has it. `Runner` is provision's trait, which testing cannot name.
//!
//! And the fixture the wizard's and Obeya's suites share: the settings
//! tree, the secrets file, and the fake host's answers their creates ask
//! for. What differs between them is in each suite's [`Suite`], in the
//! `prepare` it passes to [`world`] and in the address it passes to
//! [`well_host`].

#![allow(dead_code)]

use std::io;
use std::ops::Deref;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use provision::Output;
use provision::Service;
use provision::create::Runner;
use provision::layout::Layout;
use serde_json::json;
use testing::fake_host::{self, Reply};

/// The start of every token tehas's fake `World` mints for the App.
pub const MINTED: &str = "minted-";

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

/// The App key each suite's host keeps in its secrets.
pub const APP_KEY: &str = include_str!("../../../../github-client/tests/fixtures/test-app-key.pem");

/// The millwright gateway key each suite's host keeps in its secrets.
pub const GATEWAY_KEY: &str = "gwkey-millwright-0123456789abcdefghijklmn";

/// A service's create suite, in the names its answers go by: what the
/// settings append, what the second factory appends, and the unit, digest
/// path, route and secret names the container's steps are asked and
/// checked by. Each suite holds one of these as a const.
pub struct Suite {
    /// The test directory's name.
    pub dir: &'static str,
    /// The `[workshop]` section, the service on.
    pub workshop: &'static str,
    /// The service's own section.
    pub section: &'static str,
    /// The line the second factory appends to turn the service off for itself.
    pub factory_off: &'static str,
    pub service: Service,
    /// The unit's name, without its `.service`.
    pub unit: &'static str,
    /// The whole sandbox answer: the process's name and its privileges.
    pub sandboxed: &'static str,
    /// Where the container keeps the digest a run recorded.
    pub applied: &'static str,
    /// The workshop's route that answers which factories it serves.
    pub route: &'static str,
    /// The secrets' name of the App key.
    pub app_key_env: &'static str,
    /// The secrets' name of the service's key.
    pub service_key_env: &'static str,
    /// The service's key.
    pub service_key: &'static str,
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

fn append(path: &Path, text: &str) {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    std::fs::write(path, format!("{old}{text}")).unwrap();
}

/// The settings tree and secrets file a create run reads.
pub struct World {
    pub root: testing::TestDir,
    pub l: Layout,
    pub repo: PathBuf,
    pub secrets: PathBuf,
}

impl World {
    pub fn settings(&self) -> settings::Settings {
        settings::load(&self.repo).unwrap_or_else(|p| panic!("{p}"))
    }

    /// The settings as root loads them, from a copy of its own: the host
    /// is under a folder of the test's, whose owner stands in for root.
    pub fn loaded(&self) -> provision::layout::Loaded {
        provision::layout::load_settings(&self.l, &self.repo).unwrap_or_else(|p| panic!("{p}"))
    }

    pub fn write_secrets(&self, secrets: &[(&str, String)]) {
        let text: String = secrets.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        let path = self.secrets.join("industry.env");
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    pub fn industry_toml(&self, from: &str, to: &str) {
        let path = self.repo.join("industry.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{from:?}");
        std::fs::write(&path, text.replace(from, to)).unwrap();
    }
}

/// Every secret a suite's host starts with.
pub fn all_secrets(s: &Suite) -> Vec<(&'static str, String)> {
    let b64 = base64::engine::general_purpose::STANDARD.encode(APP_KEY);
    vec![
        ("INDUSTRY_GATEWAY_KEY_MILLWRIGHT", GATEWAY_KEY.to_owned()),
        (s.app_key_env, b64),
        (s.service_key_env, s.service_key.to_owned()),
        ("INDUSTRY_WORKSHOP_CLIENT_ID", "client".to_owned()),
        ("INDUSTRY_WORKSHOP_CLIENT_SECRET", "secret".to_owned()),
    ]
}

/// The example settings with `[workshop]` and the service's section on, a
/// second factory, acme-api, that turns it off for itself, and the
/// secrets. `prepare` adds what the service needs beyond that.
pub fn world(s: &Suite, prepare: impl FnOnce(&Layout, &Path)) -> World {
    let root = testing::TestDir::new(s.dir);
    let l = Layout::under(&root);
    let repo = l.settings();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap().replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    std::fs::write(&toml, format!("{text}{}{}", s.workshop, s.section)).unwrap();
    let web = repo.join("factories/acme-web");
    append(&web.join("instance.env"), "");
    std::fs::write(
        web.join("millwright.env"),
        "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n",
    )
    .unwrap();
    let api = repo.join("factories/acme-api");
    copy(&web, &api);
    let env = std::fs::read_to_string(api.join("instance.env"))
        .unwrap()
        .replace("example-org/acme-web", "example-org/acme-api");
    std::fs::write(api.join("instance.env"), env).unwrap();
    append(
        &api.join("factory.toml"),
        &format!("\n[workshop]\n{}\n", s.factory_off),
    );
    prepare(&l, &repo);
    let dir = root.join("secrets");
    std::fs::create_dir_all(&dir).unwrap();
    let w = World {
        root,
        l,
        repo,
        secrets: dir,
    };
    w.write_secrets(&all_secrets(s));
    w
}

/// What the running workshop serves the service for.
pub fn serves(f: &Fake, s: &Suite, factories: &[&str]) {
    f.running(Service::Workshop);
    f.answer(
        &["exec workshop:", s.route],
        0,
        &format!("{}\n200", json!({"factories": factories})),
    );
}

/// The unit is on at boot and running.
pub fn running(f: &Fake, s: &Suite) {
    f.answer(
        &[format!("systemctl is-enabled --quiet {}.service", s.unit).as_str()],
        0,
        "",
    );
    f.answer(
        &[format!("systemctl is-active --quiet {}.service", s.unit).as_str()],
        0,
        "",
    );
}

/// The container there from an earlier run, and running.
pub fn there(f: &Fake, s: &Suite) {
    f.running(s.service);
    f.answer(
        &[format!("exec {}: true", s.service.name()).as_str()],
        0,
        "",
    );
}

/// The digest a run recorded, as the container keeps it.
pub fn applied(f: &Fake, s: &Suite, digest: &str) {
    f.seed(s.service, s.applied, digest);
}

/// A well host with no container yet: not there, its sandbox holding, its
/// address, and the workshop serving both factories.
pub fn well_host(f: &Fake, s: &Suite, address: &str) {
    let name = s.service.name();
    f.answer(&[format!("exec {name}:").as_str()], 1, "");
    f.answer(
        &[format!("exec {name}: sh -c cat /proc/").as_str()],
        0,
        s.sandboxed,
    );
    f.answer(&[format!("exec {name}: hostname -I").as_str()], 0, address);
    serves(f, s, &["acme-api", "acme-web"]);
}

pub mod fake;
pub use fake::Fake;
