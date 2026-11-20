//! `industry concierge create` and `status` against a fake runner, as
//! `tests/it/workshop.rs` runs `workshop create`: what is refused before anything runs,
//! which commands run, what a second run leaves alone, and that no secret is
//! on a command line.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::common;

use industry::backend::Output;
use industry::concierge::{self, CONFIG, CONTAINER, SECRETS, STATE, USER, public, sandbox_holds};
use industry::create::Runner;
use industry::host::layout::Layout;
use industry::workshop::Stop;

const APP_KEY: &str = include_str!("../../../github-app/tests/fixtures/test-app-key.pem");
const GATEWAY_KEY: &str = "gwkey-concierge-0123456789abcdefghijklmnop";
const WEB_KEY: &str = "dash-acme-web-0123456789abcdefghijkl";
const SITE_KEY: &str = "dash-acme-site-0123456789abcdefghijk";
const APP_TOKEN: &str = common::MINTED;
const PUBLIC: &str = r#"{"private":false,"visibility":"public"}"#;
/// The repositories of the example's concierge.
const REPOS: [&str; 2] = ["example-org/acme-web", "example-org/acme-site"];
const API: &str = r#"{"api":1,"tehas":"v0.20.0","repo":"example-org/acme-web","features":["status","mcp-dashboard-keys"]}"#;

const CONCIERGE: &str = r#"
[concierge]
listen = "0.0.0.0:8491"
url = "https://concierge.example.org"
address_header = "cf-connecting-ip"
label = "Ask us"
model = "qwen3.8-flash-next"
pool = "main"

[concierge.factory.acme-web]
repo = "example-org/acme-web"
dashboard = "https://acme-web.example.org"
mcp_url = "https://acme-web.example.org/mcp"

[concierge.factory.acme-site]
repo = "example-org/acme-site"
dashboard = "https://acme.example.org"
mcp_url = "https://acme.example.org/mcp"
"#;
/// The last address of the example's bridge.
const ADDRESS: &str = "192.0.2.254";
/// `/proc/<pid>/status` of a service under its sandbox, as far as it counts.
const SANDBOXED: &str = "Name:\tindustry-concier\nNoNewPrivs:\t1\nCapEff:\t0000000000000000\n\
                         CapBnd:\t0000000000000000\n";

/// Answers by the text a command line has, the longest match first; anything
/// else exits 0. Only what is asked is answered: a step that runs succeeds.
#[derive(Default)]
struct Fake {
    answers: RefCell<BTreeMap<String, (i32, String)>>,
    asked: RefCell<Vec<String>>,
    ran: RefCell<Vec<String>>,
    envs: RefCell<Vec<(String, String)>>,
    inputs: RefCell<Vec<(String, String)>>,
    fails: RefCell<Vec<String>>,
    github: common::GitHub,
    /// Another root of GitHub's API than the fake's.
    api: RefCell<Option<String>>,
}

impl Fake {
    fn answer(&self, has: &str, status: i32, stdout: &str) {
        self.answers
            .borrow_mut()
            .insert(has.to_owned(), (status, stdout.to_owned()));
    }

    fn reply(&self, line: &str, asked: bool) -> Output {
        if !asked {
            let failed = self.fails.borrow().iter().any(|f| line.contains(f));
            return Output {
                status: Some(i32::from(failed)),
                stderr: if failed {
                    "failed".into()
                } else {
                    String::new()
                },
                ..Output::default()
            };
        }
        let answers = self.answers.borrow();
        let best = answers
            .iter()
            .filter(|(k, _)| line.contains(k.as_str()))
            .max_by_key(|(k, _)| k.len());
        let (status, stdout) = best.map_or((0, String::new()), |(_, v)| v.clone());
        Output {
            status: Some(status),
            stdout: stdout.into_bytes(),
            stderr: if status == 0 {
                String::new()
            } else {
                "failed".into()
            },
        }
    }

    fn ran(&self) -> Vec<String> {
        self.ran.borrow().clone()
    }

    fn input_of(&self, contains: &str) -> Option<String> {
        self.inputs
            .borrow()
            .iter()
            .find(|(l, _)| l.contains(contains))
            .map(|(_, t)| t.clone())
    }

    fn every_line(&self) -> Vec<String> {
        let mut all = self.asked.borrow().clone();
        all.extend(self.ran.borrow().iter().cloned());
        all.extend(self.envs.borrow().iter().map(|(k, v)| format!("{k}={v}")));
        all
    }

    /// `METHOD path` of every request to GitHub.
    fn github_lines(&self) -> Vec<String> {
        self.github.lines()
    }

    /// The requests to GitHub whose path ends with `end`.
    fn github_at(&self, end: &str) -> Vec<testing::fake_http::Seen> {
        self.github
            .seen()
            .into_iter()
            .filter(|s| s.path.ends_with(end))
            .collect()
    }
}

fn line(program: &str, args: &[String]) -> String {
    format!("{program} {}", args.join(" "))
}

impl Runner for Fake {
    fn github_api(&self) -> String {
        self.api
            .borrow()
            .clone()
            .unwrap_or_else(|| self.github.url())
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let l = line(program, args);
        self.asked.borrow_mut().push(l.clone());
        Ok(self.reply(&l, true))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let l = line(program, args);
        self.ran.borrow_mut().push(l.clone());
        Ok(self.reply(&l, false))
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.envs.borrow_mut().extend(env.iter().cloned());
        self.run(program, args)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let l = line(program, args);
        self.ran.borrow_mut().push(l.clone());
        self.inputs
            .borrow_mut()
            .push((l.clone(), String::from_utf8_lossy(stdin).into_owned()));
        Ok(self.reply(&l, false))
    }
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

fn write_mode(path: &Path, text: &str, mode: u32) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

struct World {
    root: testing::TestDir,
    l: Layout,
    repo: PathBuf,
    secrets: PathBuf,
}

impl World {
    fn settings(&self) -> settings::Settings {
        match settings::load(&self.repo) {
            Ok(s) => s,
            Err(p) => panic!("{p}"),
        }
    }

    fn write_secrets(&self, secrets: &[(&str, &str)]) {
        let text: String = secrets.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        write_mode(&self.secrets.join("industry.env"), &text, 0o600);
    }
}

/// A host under a directory of its own: the example settings, with
/// `section` in `industry.toml`, and the program.
fn world(section: &str, secrets: &[(&str, &str)]) -> World {
    let root = testing::TestDir::new("industry-concierge-create");
    let l = Layout::under(&root);
    let repo = l.settings();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    let toml = repo.join("industry.toml");
    // The concierge's pool needs a model server.
    let mut text = std::fs::read_to_string(&toml).unwrap().replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    text.push_str(section);
    std::fs::write(&toml, text).unwrap();
    let env = repo.join("factories/acme-web/instance.env");
    let mut text = std::fs::read_to_string(&env).unwrap();
    text.push_str("TEHAS_DOMAIN=acme-web.example.org\n");
    std::fs::write(&env, text).unwrap();
    std::fs::create_dir_all(l.bin()).unwrap();
    std::fs::write(l.bin().join("industry-concierge"), "the program").unwrap();
    let dir = root.join("secrets");
    std::fs::create_dir_all(&dir).unwrap();
    let w = World {
        root,
        l,
        repo,
        secrets: dir,
    };
    w.write_secrets(secrets);
    w
}

fn all_secrets() -> Vec<(&'static str, String)> {
    use base64::Engine;
    vec![
        (
            "INDUSTRY_GITHUB_APP_KEY",
            base64::engine::general_purpose::STANDARD.encode(APP_KEY),
        ),
        ("INDUSTRY_GATEWAY_KEY_CONCIERGE", GATEWAY_KEY.to_owned()),
        ("INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB", WEB_KEY.to_owned()),
        ("INDUSTRY_CONCIERGE_MCP_KEY_ACME_SITE", SITE_KEY.to_owned()),
    ]
}

fn borrowed<'a>(s: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    s.iter().map(|(k, v)| (*k, v.as_str())).collect()
}

fn full_world() -> World {
    world(CONCIERGE, &borrowed(&all_secrets()))
}

/// What a well host answers, whether or not the container is there.
fn host_answers(f: &Fake) {
    for repo in REPOS {
        f.github.set(&format!("GET /repos/{repo}"), 200, PUBLIC);
        f.github
            .set(&format!("POST /repos/{repo}/labels"), 201, "{}");
    }
    f.answer("id -u tehas", 0, "1000\n");
    f.answer("id -g tehas", 0, "1000\n");
    f.answer("tehas api --json", 0, API);
    f.answer("incus exec concierge -- sh -c cat /proc/", 0, SANDBOXED);
    f.answer("incus exec concierge -- hostname -I", 0, ADDRESS);
    // The boot the launch waits for, asked until it is over.
    f.answer(
        "incus exec concierge -- systemctl is-system-running",
        0,
        "running\n",
    );
}

/// A host with no container yet.
fn fresh(f: &Fake) {
    f.answer("incus info concierge", 1, "");
    f.answer("incus exec concierge --", 1, "");
    f.answer("incus config device get concierge", 1, "");
    f.answer("sh -c test", 1, "");
    host_answers(f);
}

fn run(f: &Fake, w: &World) -> Result<Vec<String>, Stop> {
    let mut said = Vec::new();
    concierge::create(
        f,
        &w.l,
        &w.settings(),
        &w.repo,
        &w.secrets,
        &mut |l: &str| {
            said.push(l.to_owned());
        },
    )
    .map(|()| said)
}

fn position(lines: &[String], contains: &str) -> usize {
    lines
        .iter()
        .position(|l| l.contains(contains))
        .unwrap_or_else(|| panic!("no line with {contains:?} in {lines:#?}"))
}

fn refused(got: Result<Vec<String>, Stop>) -> String {
    match got {
        Err(Stop::Settings(e)) => e,
        other => panic!("not refused as a setting: {other:?}"),
    }
}

// --- Refused before anything runs -------------------------------------------

#[test]
fn no_concierge_settings_is_78() {
    let w = world("", &borrowed(&all_secrets()));
    let f = Fake::default();
    let got = concierge::create(&f, &w.l, &w.settings(), &w.repo, &w.secrets, &mut |_| {});
    assert!(matches!(got, Err(Stop::Settings(_))), "{got:?}");
    assert!(f.ran().is_empty() && f.asked.borrow().is_empty());
}

#[test]
fn private_repository_is_refused_before_anything_runs() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    f.github.set(
        "GET /repos/example-org/acme-site",
        200,
        "{\"private\":true,\"visibility\":\"private\"}",
    );
    let e = refused(run(&f, &w));
    assert!(e.contains("example-org/acme-site"), "{e}");
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
}

#[test]
fn a_repository_a_stranger_cannot_see_is_refused() {
    for (status, answer, what) in [
        (404, "{\"message\":\"Not Found\"}", "a 404"),
        (403, "{\"message\":\"rate limit\"}", "a 403"),
        (200, "not json", "an answer that does not read"),
    ] {
        let w = full_world();
        let f = Fake::default();
        fresh(&f);
        f.github
            .set("GET /repos/example-org/acme-web", status, answer);
        let e = refused(run(&f, &w));
        assert!(e.contains("example-org/acme-web"), "{what}: {e}");
        assert!(f.ran().is_empty(), "{what}");
    }
}

#[test]
fn github_out_of_reach_stops_before_anything_runs() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    *f.api.borrow_mut() = Some(format!("http://{}", gone.local_addr().unwrap()));
    drop(gone);
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("could not be reached"), "{e}"),
        other => panic!("{other:?}"),
    }
    assert!(f.ran().is_empty());
}

#[test]
fn visibility_is_asked_anonymously() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let mut asks = f.github_at("/acme-web");
    asks.extend(f.github_at("/acme-site"));
    assert_eq!(asks.len(), 2, "{:#?}", f.github_lines());
    for a in &asks {
        assert_eq!(a.method, "GET");
        assert_eq!(a.header("authorization"), None, "{}", a.line());
        assert_eq!(a.header("user-agent"), Some("industry"), "{}", a.line());
    }
}

#[test]
fn feature_missing_is_refused_before_anything_runs() {
    for features in ["[\"panels\"]", "[]"] {
        let w = full_world();
        let f = Fake::default();
        fresh(&f);
        f.answer(
            "tehas api --json",
            0,
            &format!("{{\"api\":1,\"repo\":\"example-org/acme-web\",\"features\":{features}}}"),
        );
        let e = refused(run(&f, &w));
        assert!(e.contains("acme-web"), "{e}");
        assert!(f.ran().is_empty(), "{:#?}", f.ran());
    }
}

#[test]
fn a_factory_that_cannot_answer_stops_before_anything_runs() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    f.answer("id -u tehas", 1, "");
    assert!(matches!(run(&f, &w), Err(Stop::Failed(_))));
    assert!(f.ran().is_empty());
    let f = Fake::default();
    fresh(&f);
    f.answer("tehas api --json", 1, "");
    assert!(matches!(run(&f, &w), Err(Stop::Failed(_))));
    assert!(f.ran().is_empty());
}

#[test]
fn a_factory_not_managed_is_not_reached() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    assert!(
        !f.every_line().iter().any(|l| l.contains("exec acme-site")),
        "it runs on another host"
    );
}

#[test]
fn missing_secret_is_named_never_shown() {
    for missing in [
        "INDUSTRY_GATEWAY_KEY_CONCIERGE",
        "INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB",
        "INDUSTRY_CONCIERGE_MCP_KEY_ACME_SITE",
    ] {
        let s: Vec<_> = all_secrets()
            .into_iter()
            .filter(|(k, _)| *k != missing)
            .collect();
        let w = world(CONCIERGE, &borrowed(&s));
        let f = Fake::default();
        fresh(&f);
        let e = refused(run(&f, &w));
        assert!(e.contains(missing), "{e}");
        for (_, v) in &s {
            assert!(!e.contains(v.as_str()), "{e}");
        }
        assert!(f.ran().is_empty(), "{missing}");
    }
}

#[test]
fn a_bad_secret_is_named_never_shown() {
    let bad = "not a key at all, with spaces in it";
    for name in [
        "INDUSTRY_GATEWAY_KEY_CONCIERGE",
        "INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB",
    ] {
        let mut s = all_secrets();
        s.iter_mut().find(|(k, _)| *k == name).unwrap().1 = bad.to_owned();
        let w = world(CONCIERGE, &borrowed(&s));
        let f = Fake::default();
        fresh(&f);
        let e = refused(run(&f, &w));
        assert!(e.contains(name) && !e.contains(bad), "{e}");
        assert!(f.ran().is_empty(), "{name}");
    }
}

#[test]
fn a_missing_program_stops_before_any_step() {
    let w = full_world();
    std::fs::remove_file(w.l.bin().join("industry-concierge")).unwrap();
    let f = Fake::default();
    fresh(&f);
    match run(&f, &w) {
        Err(Stop::Failed(e)) => {
            assert!(e.contains("industry-concierge"), "{e}");
            assert!(e.contains("--force --version"), "what puts it there: {e}");
        }
        other => panic!("{other:?}"),
    }
    assert!(f.ran().is_empty());
}

// --- The container ----------------------------------------------------------

#[test]
fn container_is_isolated_and_small() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let launch = &ran[position(&ran, "incus launch")];
    assert!(launch.contains(" concierge "), "{launch}");
    assert!(
        launch.contains("-c limits.cpu=1") && launch.contains("-c limits.memory=512MiB"),
        "{launch}"
    );
    assert!(
        launch.contains(
            "--device eth0,security.port_isolation=true --device eth0,ipv4.address=192.0.2.254 \
             --device eth0,security.ipv4_filtering=true"
        ),
        "{launch}"
    );
    assert!(!ran.iter().any(|l| l.contains("nesting")), "{ran:#?}");
    position(&ran, "config device set concierge eth0");
    let user = &ran[position(&ran, "useradd")];
    assert!(user.contains("--shell /usr/sbin/nologin"), "{user}");
    assert_eq!((CONTAINER, USER), ("concierge", "concierge"));
    assert_eq!(
        (STATE, CONFIG, SECRETS),
        (
            "/var/lib/industry-concierge",
            "/etc/industry-concierge/config.json",
            "/etc/industry-concierge/secrets"
        )
    );
}

#[test]
fn the_container_is_let_boot_without_nesting() {
    // Under a host's apparmor_restrict_unprivileged_userns, systemd's helpers
    // get a stacked label the container's own profile denies, and the boot
    // never ends. Nesting boots it too, at the price of far more.
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let launch = &ran[position(&ran, "incus launch")];
    assert!(
        launch.contains("-c raw.apparmor=signal (send) peer=**,\nptrace (read) peer=**,"),
        "{launch}"
    );
    assert!(!launch.contains("nesting"), "{launch}");
}

#[test]
fn a_container_made_by_hand_gets_its_address_too() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let line = &ran[position(&ran, "config device set concierge eth0 ipv4.address")];
    assert!(line.contains("ipv4.address=192.0.2.254"), "{line}");
    assert!(line.contains("security.ipv4_filtering=true"), "{line}");
}

#[test]
fn a_container_not_at_its_address_stops_the_run() {
    // Caddy shuts the chat by this address: elsewhere, nothing would.
    let w = full_world();
    for (status, said) in [(0, "192.0.2.17"), (1, "")] {
        let f = Fake::default();
        fresh(&f);
        f.answer("incus exec concierge -- hostname -I", status, said);
        let Err(Stop::Failed(why)) = run(&f, &w) else {
            panic!("the run went on");
        };
        assert!(why.contains(ADDRESS), "{why}");
        assert!(
            !f.ran().iter().any(|l| l.contains("file push")),
            "{:#?}",
            f.ran()
        );
    }
}

#[test]
fn a_boot_that_does_not_end_stops_the_run() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    f.fails.borrow_mut().push("timeout 180 sh -c".to_owned());
    assert!(matches!(run(&f, &w), Err(Stop::Failed(_))));
    assert!(
        !f.ran().iter().any(|l| l.contains("useradd")),
        "{:#?}",
        f.ran()
    );
}

#[test]
fn no_file_in_the_container_stays_setuid() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let strip = position(
        &ran,
        "find / -xdev -type f -perm /6000 -exec chmod ug-s {} +",
    );
    assert!(strip < position(&ran, "file push"), "{ran:#?}");
    assert!(ran[strip].contains(&format!("exec {CONTAINER} -- find")));
}

#[test]
fn a_sandbox_that_does_not_hold_turns_the_service_off_and_is_not_applied() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    f.answer(
        "incus exec concierge -- sh -c cat /proc/",
        0,
        "NoNewPrivs:\t0\nCapEff:\t0000000000000000\nCapBnd:\t0000000000000000\n",
    );
    let Err(Stop::Failed(why)) = run(&f, &w) else {
        panic!("the run went on");
    };
    assert!(why.contains("NoNewPrivs"), "{why}");
    let ran = f.ran();
    assert!(
        position(&ran, "systemctl restart industry-concierge.service")
            < position(&ran, "systemctl disable --now industry-concierge.service"),
        "{ran:#?}"
    );
    assert!(f.input_of("/var/lib/industry-concierge.applied").is_none());
    assert!(!ran.iter().any(|l| l.contains("tehas panel set")));
}

/// `/proc/<pid>/status` of a service with no sandbox.
const NO_SANDBOX: &str = "NoNewPrivs:\t0\nCapEff:\t0000000000000000\nCapBnd:\t0000000000000000\n";
const STATUS: &str = "incus exec concierge -- sh -c cat /proc/";

#[test]
fn a_service_that_does_not_answer_still_has_its_sandbox_checked() {
    let w = full_world();
    for failing in ["industry-concierge answers", "systemctl restart"] {
        let f = Fake::default();
        fresh(&f);
        f.answer(STATUS, 0, NO_SANDBOX);
        f.fails.borrow_mut().push(failing.to_owned());
        let Err(Stop::Failed(why)) = run(&f, &w) else {
            panic!("the run went on");
        };
        // Both are said: the failure, and that the unit is off.
        assert!(why.contains("failed"), "{why}");
        assert!(why.contains("NoNewPrivs"), "{why}");
        let ran = f.ran();
        position(&ran, "systemctl disable --now industry-concierge.service");
        assert!(f.input_of("/var/lib/industry-concierge.applied").is_none());
        assert!(!ran.iter().any(|l| l.contains("tehas panel set")));
    }
}

#[test]
fn a_service_that_does_not_answer_under_its_sandbox_stays_on() {
    // Its sandbox is known, so the unit may go on trying.
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    f.fails
        .borrow_mut()
        .push("industry-concierge answers".to_owned());
    let Err(Stop::Failed(why)) = run(&f, &w) else {
        panic!("the run went on");
    };
    assert!(why.contains("see the concierge answer"), "{why}");
    assert!(!why.contains("NoNewPrivs"), "{why}");
    let ran = f.ran();
    assert!(
        !ran.iter().any(|l| l.contains("systemctl disable")),
        "{ran:#?}"
    );
    // What it may still run on stays, and nothing is recorded as applied.
    assert!(!ran.iter().any(|l| l.contains("-delete")), "{ran:#?}");
    assert!(f.input_of("/var/lib/industry-concierge.applied").is_none());
}

#[test]
fn a_status_that_cannot_be_read_does_not_hold() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    f.answer("incus exec concierge -- sh -c cat /proc/", 1, "");
    assert!(matches!(run(&f, &w), Err(Stop::Failed(_))));
    assert!(f.input_of("/var/lib/industry-concierge.applied").is_none());
    let ran = f.ran();
    position(&ran, "systemctl disable --now industry-concierge.service");
}

#[test]
fn sandbox_holds_only_on_all_that_it_reads() {
    assert!(sandbox_holds(SANDBOXED));
    assert!(!sandbox_holds(""));
    assert!(!sandbox_holds("NoNewPrivs:\t1\n"));
    assert!(!sandbox_holds(
        "NoNewPrivs:\t0\nCapEff:\t0000000000000000\nCapBnd:\t0000000000000000\n"
    ));
    assert!(!sandbox_holds(
        "NoNewPrivs:\t1\nCapEff:\t0000000000000400\nCapBnd:\t0000000000000000\n"
    ));
    assert!(!sandbox_holds(
        "NoNewPrivs:\t1\nCapEff:\t0000000000000000\nCapBnd:\t000001ffffffffff\n"
    ));
}

#[test]
fn only_its_own_container_is_touched() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let workshops = f
        .every_line()
        .into_iter()
        .chain(f.inputs.borrow().iter().map(|(l, _)| l.clone()))
        .filter(|l| {
            ["millwright", "foreman", "workshop", "industry-chat"]
                .iter()
                .any(|n| l.contains(n))
        })
        .collect::<Vec<_>>();
    assert!(
        workshops.is_empty(),
        "the workshop's container: {workshops:#?}"
    );
    for l in f.ran().iter().filter(|l| l.starts_with("incus")) {
        assert!(
            l.contains("concierge") || l.contains("exec acme-web"),
            "{l}"
        );
    }
}

#[test]
fn no_package_is_installed() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    for l in f.ran() {
        for tool in ["apt-get", "apt ", "npm", "dpkg", "curl", "git "] {
            assert!(!l.contains(tool), "{tool}: {l}");
        }
    }
}

#[test]
fn steps_in_order() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let order: Vec<usize> = [
        "incus launch",
        "useradd",
        "INDUSTRY_GATEWAY_KEY_CONCIERGE",
        CONFIG,
        "file push",
        "mv -f /usr/local/bin/.industry-concierge.new /usr/local/bin/industry-concierge",
        "/etc/systemd/system/industry-concierge.service",
        "systemctl daemon-reload",
        "systemctl enable industry-concierge.service",
        "systemctl restart industry-concierge.service",
        "industry-concierge answers",
        "put /var/lib/industry-concierge.applied",
    ]
    .iter()
    .map(|l| position(&ran, l))
    .collect();
    assert!(order.is_sorted(), "{order:?}: {ran:#?}");
    let asked = f.github_lines();
    let label = position(&asked, "/labels");
    let mint = position(&asked, "/access_tokens");
    assert!(mint < label);
}

#[test]
fn the_program_is_pushed_aside_then_renamed_into_place() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let bin = w.l.bin().join("industry-concierge").display().to_string();
    position(
        &ran,
        &format!(
            "incus file push {bin} concierge/usr/local/bin/.industry-concierge.new --uid 0 --gid 0 --mode 0755"
        ),
    );
}

#[test]
fn secrets_go_by_stdin() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    for line in f.every_line() {
        for secret in [GATEWAY_KEY, WEB_KEY, SITE_KEY, APP_TOKEN, "PRIVATE KEY"] {
            assert!(!line.contains(secret), "{line}");
        }
    }
    let file = |name: &str| f.input_of(&format!("{SECRETS}/{name}")).unwrap();
    assert_eq!(file("INDUSTRY_GATEWAY_KEY_CONCIERGE").trim(), GATEWAY_KEY);
    assert_eq!(file("INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB").trim(), WEB_KEY);
    assert_eq!(
        file("INDUSTRY_CONCIERGE_MCP_KEY_ACME_SITE").trim(),
        SITE_KEY
    );
    for (l, _) in f.inputs.borrow().iter() {
        if l.contains(SECRETS) {
            assert!(l.contains("root:concierge 0640"), "{l}");
            assert!(l.contains(&format!("exec {CONTAINER} --")), "{l}");
        }
    }
    for label in f.github_at("/labels") {
        let auth = label.header("authorization");
        assert_eq!(auth, Some(format!("Bearer {APP_TOKEN}").as_str()));
    }
}

#[test]
fn the_container_gets_no_app_key() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    for (l, text) in f.inputs.borrow().iter() {
        if l.contains(CONTAINER) {
            assert!(!text.contains("PRIVATE KEY"), "{l}");
            assert!(!l.contains("APP_KEY"), "{l}");
        }
    }
    assert!(
        f.input_of(&format!("{SECRETS}/INDUSTRY_GITHUB_APP_KEY"))
            .is_none()
    );
    assert!(!f.ran().iter().any(|l| l.contains("APP_KEY")));
}

#[test]
fn the_service_cannot_write_its_config_or_its_secrets() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let config = &ran[position(&ran, &format!(" put {CONFIG} "))];
    assert!(config.contains("root:concierge 0640"), "{config}");
    assert!(!config.contains("runuser"), "{config}");
    for dir in ["/etc/industry-concierge", SECRETS] {
        let made = format!("install -d -m 0750 -o root -g concierge {dir}");
        assert!(ran.iter().any(|l| l.ends_with(&made)), "{made}: {ran:#?}");
    }
}

#[test]
fn nothing_in_the_store_is_written_as_root() {
    // A hole in the service can write there: a link it planted must not be
    // followed by root.
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    for l in f.ran().iter().filter(|l| !l.contains("runuser")) {
        assert!(
            !l.contains(&format!("{STATE}/")),
            "root touches the store: {l}"
        );
    }
}

#[test]
fn every_command_as_the_service_starts_in_its_own_directory() {
    // In root's home, which the service's user cannot read, GNU find exits 1
    // after it has done its work. Only a real container shows that.
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let as_it: Vec<String> = f
        .ran()
        .into_iter()
        .filter(|l| l.contains(&format!("runuser -u {USER}")))
        .collect();
    assert!(!as_it.is_empty());
    for l in as_it {
        assert!(l.contains(&format!("--cwd {STATE} --")), "{l}");
    }
}

#[test]
fn old_secrets_go_last_and_only_those_the_settings_dropped() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let cleared = position(&ran, &format!("find {SECRETS}"));
    for written in [
        "INDUSTRY_GATEWAY_KEY_CONCIERGE",
        "INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB",
        "systemctl restart industry-concierge.service",
    ] {
        assert!(position(&ran, written) < cleared, "{ran:#?}");
    }
    let line = &ran[cleared];
    assert!(line.contains("-mindepth 1 -maxdepth 1"), "{line}");
    assert!(!line.contains("runuser"), "the directory is root's: {line}");
    assert!(line.contains("-delete"), "{line}");
    for kept in [
        "INDUSTRY_GATEWAY_KEY_CONCIERGE",
        "INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB",
        "INDUSTRY_CONCIERGE_MCP_KEY_ACME_SITE",
    ] {
        assert!(line.contains(&format!("! -name {kept}")), "{line}");
    }
}

#[test]
fn a_run_that_fails_leaves_the_old_secrets_where_they_are() {
    let w = full_world();
    for failing in [
        "file push",
        "INDUSTRY_CONCIERGE_MCP_KEY_ACME_SITE",
        "systemctl restart industry-concierge.service",
    ] {
        let f = Fake::default();
        fresh(&f);
        f.fails.borrow_mut().push(failing.to_owned());
        assert!(run(&f, &w).is_err(), "{failing}");
        assert!(
            !f.ran()
                .iter()
                .any(|l| l.contains(&format!("find {SECRETS}"))),
            "{failing}: {:#?}",
            f.ran()
        );
    }
}

#[test]
fn without_an_app_there_is_no_apps_key() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    assert!(!f.ran().iter().any(|l| l.contains("APP_KEY")));
}

#[test]
fn config_json_has_no_secret() {
    let w = full_world();
    let text = concierge::config_json(&w.settings()).unwrap_or_else(|e| panic!("{e:?}"));
    for secret in [GATEWAY_KEY, WEB_KEY, SITE_KEY, "PRIVATE KEY", "KEY_"] {
        assert!(!text.contains(secret), "{text}");
    }
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    assert_eq!(f.input_of("config.json").unwrap(), text);
}

#[test]
fn the_service_reads_what_config_json_writes() {
    let w = full_world();
    let s = w.settings();
    let text = concierge::config_json(&s).unwrap_or_else(|e| panic!("{e:?}"));
    let path = w.root.join("config.json");
    std::fs::write(&path, text).unwrap();
    let read = concierge_service::config::load(&path).unwrap();
    // The address header is believed from Caddy on the bridge alone.
    let (bridge, _) = settings::bridge::bridge(&s).unwrap();
    assert_eq!(read.proxy, Some(std::net::IpAddr::V4(bridge)));
    assert_eq!(read.concierge, s.concierge.unwrap());
    assert_eq!(read.gateway_url, s.gateway.unwrap().url);
}

#[test]
fn config_json_links_the_wizard_of_each_factory_it_is_on_for() {
    let section = format!(
        "{CONCIERGE}\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
         app_id = 123456\ninstallation = 7890123\nlogin = \"acme-millwright[bot]\"\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\nhost_label = \"-host\"\n\
         wizard = true\n\n[wizard]\nlisten = \"0.0.0.0:8492\"\nurl = \"http://wizard.tehas\"\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\n"
    );
    let w = world(&section, &borrowed(&all_secrets()));
    let web = w.repo.join("factories/acme-web");
    let env = std::fs::read_to_string(web.join("instance.env")).unwrap();
    std::fs::write(
        web.join("instance.env"),
        format!("{env}TEHAS_MILLWRIGHT_LOGIN=acme-millwright[bot]\n"),
    )
    .unwrap();
    std::fs::write(
        web.join("millwright.env"),
        // Its TEHAS_DOMAIN is a public name, so the workshop reads it at its
        // local one.
        "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\nMW_MCP_URL=http://acme-web.tehas/mcp\n",
    )
    .unwrap();
    let text = concierge::config_json(&w.settings()).unwrap_or_else(|e| panic!("{e:?}"));
    let path = w.root.join("config.json");
    std::fs::write(&path, text).unwrap();
    let read = concierge_service::config::load(&path).unwrap();
    // acme-site is not industry's factory, so it has no wizard.
    assert_eq!(
        read.wizard.into_iter().collect::<Vec<_>>(),
        [(
            "acme-web".to_owned(),
            "http://wizard.tehas/f/acme-web".to_owned()
        )]
    );
}

#[test]
fn without_the_wizard_config_json_names_none() {
    let w = full_world();
    let text = concierge::config_json(&w.settings()).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!text.contains("wizard"), "{text}");
}

// --- The panel and the label ------------------------------------------------

/// Industry sets no panel and clears none (decision 7): it says the one line
/// a person runs as each factory's user, managed or not.
#[test]
fn no_panel_is_set_and_each_factory_is_given_its_line() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    let said = run(&f, &w).unwrap();
    assert!(
        !f.every_line().iter().any(|l| l.contains("panel")),
        "{:#?}",
        f.every_line()
    );
    for name in ["acme-web", "acme-site"] {
        let line = &said[position(&said, &format!("as {name}'s user"))];
        assert!(
            line.ends_with(&format!(
                ": tehas panel set concierge --label 'Ask us' \
                 --url https://concierge.example.org/f/{name}"
            )),
            "{line}"
        );
    }
}

#[test]
fn concierge_create_labels_with_the_app() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let labels = f.github_at("/labels");
    let lines: Vec<String> = labels.iter().map(|l| l.line()).collect();
    assert_eq!(
        lines,
        [
            "POST /repos/example-org/acme-site/labels",
            "POST /repos/example-org/acme-web/labels"
        ],
        "every repository it files on"
    );
    assert!(
        labels[0].body.contains("\"name\":\"concierge\""),
        "{}",
        labels[0].body
    );
    // The installation is looked up once for the repositories' owner, and
    // the token minted with the app's JSON Web Token.
    let lookups = f.github_at("/installation");
    assert_eq!(lookups.len(), 1, "{:#?}", f.github_lines());
    let mints = f.github_at("/access_tokens");
    assert_eq!(mints.len(), 1, "{:#?}", f.github_lines());
    let jwt = mints[0].header("authorization").unwrap();
    assert!(jwt.starts_with("Bearer ey"), "{jwt}");
}

#[test]
fn a_label_that_exists_is_fine() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    for repo in REPOS {
        f.github
            .set(&format!("POST /repos/{repo}/labels"), 422, "{}");
    }
    run(&f, &w).unwrap();
}

#[test]
fn a_label_refused_stops_and_is_tried_again() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    for repo in REPOS {
        f.github
            .set(&format!("POST /repos/{repo}/labels"), 403, "{}");
    }
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("403"), "{e}"),
        other => panic!("{other:?}"),
    }
    assert!(
        f.input_of("/var/lib/industry-concierge.applied").is_none(),
        "not recorded as applied, so the next run makes it"
    );
}

#[test]
fn an_industry_without_github_makes_no_concierge() {
    let w = full_world();
    let mut s = w.settings();
    s.github = None;
    let f = Fake::default();
    fresh(&f);
    let mut say = |_: &str| {};
    match concierge::create(&f, &w.l, &s, &w.repo, &w.secrets, &mut say) {
        Err(Stop::Settings(e)) => assert!(e.contains("[github]"), "{e}"),
        other => panic!("{other:?}"),
    }
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
}

#[test]
fn a_service_that_does_not_answer_is_not_recorded_as_applied() {
    // systemctl restart says 0 for a service that exits 78 at once.
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    f.fails
        .borrow_mut()
        .push("industry-concierge answers".to_owned());
    assert!(matches!(run(&f, &w), Err(Stop::Failed(_))));
    assert!(f.input_of("/var/lib/industry-concierge.applied").is_none());
    assert!(
        f.github_at("/labels").is_empty(),
        "no label for a service that is not up"
    );
    assert!(!f.ran().iter().any(|l| l.contains("tehas panel set")));
}

#[test]
fn the_service_is_asked_as_its_own_user_about_its_own_config() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let line = &ran[position(&ran, "industry-concierge answers")];
    assert!(line.contains(&format!("runuser -u {USER} --")), "{line}");
    assert!(line.contains("--config "), "{line}");
    assert!(line.contains("--wait 30"), "{line}");
}

#[test]
fn the_digest_goes_before_anything_is_changed() {
    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let removed = position(&ran, "rm -f /var/lib/industry-concierge.applied");
    assert!(removed < position(&ran, "INDUSTRY_GATEWAY_KEY_CONCIERGE"));
}

#[test]
fn a_run_stopped_halfway_is_done_again_when_the_settings_go_back() {
    let w = full_world();
    let first = Fake::default();
    fresh(&first);
    run(&first, &w).unwrap();
    // The settings change, and that run stops at the program.
    let again = again_after(&first);
    again.answer(
        "incus exec concierge -- cat /var/lib/industry-concierge.applied",
        1,
        "",
    );
    again.fails.borrow_mut().push("file push".to_owned());
    assert!(run(&again, &w).is_err());
    let ran = again.ran();
    assert!(
        position(&ran, "rm -f /var/lib/industry-concierge.applied")
            < position(&ran, "INDUSTRY_GATEWAY_KEY_CONCIERGE"),
        "the old digest would call a half-written container applied: {ran:#?}"
    );
}

#[test]
fn nothing_changed_leaves_the_digest_alone() {
    let w = full_world();
    let first = Fake::default();
    fresh(&first);
    run(&first, &w).unwrap();
    let again = again_after(&first);
    run(&again, &w).unwrap();
    assert!(
        !again
            .ran()
            .iter()
            .any(|l| l.contains("rm -f /var/lib/industry-concierge.applied"))
    );
}

fn again_after(first: &Fake) -> Fake {
    let applied = first
        .input_of("/var/lib/industry-concierge.applied")
        .unwrap();
    let again = Fake::default();
    host_answers(&again);
    again.answer(
        "incus exec concierge -- cat /var/lib/industry-concierge.applied",
        0,
        &applied,
    );
    again
}

#[test]
fn applied_digest_leaves_it_alone() {
    let w = full_world();
    let first = Fake::default();
    fresh(&first);
    run(&first, &w).unwrap();
    let again = again_after(&first);
    run(&again, &w).unwrap();
    let ran: Vec<String> = again
        .ran()
        .into_iter()
        .filter(|l| !l.contains("systemctl is-system-running"))
        // Repairs what an upgrade in the container brought back, and no more.
        .filter(|l| !l.contains("-perm /6000"))
        .collect();
    assert!(ran.is_empty(), "a second run made or changed: {ran:#?}");
    assert!(
        again.github_at("/access_tokens").is_empty(),
        "no token is minted"
    );
}

#[test]
fn the_lines_are_said_again_on_every_run() {
    let w = full_world();
    let first = Fake::default();
    fresh(&first);
    run(&first, &w).unwrap();
    let again = again_after(&first);
    let said = run(&again, &w).unwrap();
    position(&said, "tehas panel set concierge");
    assert!(!again.every_line().iter().any(|l| l.contains("panel")));
}

#[test]
fn a_changed_secret_is_applied_again() {
    let w = full_world();
    let first = Fake::default();
    fresh(&first);
    run(&first, &w).unwrap();
    let mut s = all_secrets();
    s.iter_mut()
        .find(|(k, _)| *k == "INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB")
        .unwrap()
        .1 = "dash-acme-web-rotated-0123456789abcd".to_owned();
    w.write_secrets(&borrowed(&s));
    let again = again_after(&first);
    run(&again, &w).unwrap();
    assert_eq!(
        again
            .input_of("INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB")
            .unwrap()
            .trim(),
        "dash-acme-web-rotated-0123456789abcd"
    );
    position(&again.ran(), "systemctl restart industry-concierge.service");
}

#[test]
fn a_new_program_is_applied_again() {
    let w = full_world();
    let first = Fake::default();
    fresh(&first);
    run(&first, &w).unwrap();
    std::fs::write(w.l.bin().join("industry-concierge"), "the next one").unwrap();
    let again = again_after(&first);
    run(&again, &w).unwrap();
    position(&again.ran(), "file push");
    position(&again.ran(), "systemctl restart industry-concierge.service");
}

// --- The unit ---------------------------------------------------------------

#[test]
fn the_unit_runs_serve_as_the_concierge() {
    let units = industry::host::units::concierge_units();
    let (name, unit) = &units[0];
    assert_eq!(name, "industry-concierge.service");
    assert!(unit.contains("\nUser=concierge\n"), "{unit}");
    assert!(unit.contains("\nNoNewPrivileges=yes\n"), "{unit}");
    assert!(unit.contains("\nRestart=always\n"), "{unit}");
    assert!(unit.contains("\nRestartSec=30\n"), "{unit}");
    assert!(
        unit.contains(
            "\nExecStart=/usr/local/bin/industry-concierge serve \
             --config /etc/industry-concierge/config.json \
             --secrets /etc/industry-concierge/secrets \
             --state /var/lib/industry-concierge\n"
        ),
        "{unit}"
    );
    for (_, text) in &units {
        let filled = text.replace("@system-service", "");
        assert!(!filled.contains('@'), "every placeholder is filled: {text}");
    }
}

#[test]
fn the_unit_lets_the_service_write_its_store_and_nothing_else() {
    let units = industry::host::units::concierge_units();
    let unit = &units[0].1;
    for line in [
        "ProtectSystem=strict",
        "ReadWritePaths=/var/lib/industry-concierge",
        // Each its own mount, reached by every service, and writes there
        // outlive the service: strict does not cover them.
        "ReadOnlyPaths=/run/lock /dev/shm /dev/mqueue",
        "PrivateTmp=yes",
        "ProtectHome=yes",
        "PrivateDevices=yes",
        "ProtectProc=invisible",
        "SystemCallFilter=@system-service",
    ] {
        assert!(unit.contains(&format!("\n{line}\n")), "{line}: {unit}");
    }
}

#[test]
fn the_sandbox_comes_after_what_the_image_turns_off() {
    // The image's generator writes service.d/zzz-lxc-service.conf, with
    // NoNewPrivileges=no for every service. systemd reads drop-ins by file
    // name, whichever directory they are in, and the last word holds.
    let units = industry::host::units::concierge_units();
    let (name, text) = &units[1];
    let (dir, file) = name.split_once('/').unwrap();
    assert_eq!(dir, "industry-concierge.service.d");
    assert!(file > "zzz-lxc-service.conf", "{file}");
    assert!(text.contains("\nNoNewPrivileges=yes\n"), "{text}");
    assert!(text.contains("\nProtectProc=invisible\n"), "{text}");

    let w = full_world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap();
    let ran = f.ran();
    assert!(
        position(
            &ran,
            "install -d -m 0755 -o root -g root /etc/systemd/system/industry-concierge.service.d"
        ) < position(&ran, &format!(" put /etc/systemd/system/{name} ")),
        "{ran:#?}"
    );
    assert!(
        position(&ran, &format!(" put /etc/systemd/system/{name} "))
            < position(&ran, "systemctl daemon-reload")
    );
}

// --- status -----------------------------------------------------------------

#[test]
fn status_reads_the_store_as_the_concierges_user() {
    let f = Fake::default();
    let stats = r#"{"today":[],"yesterday":[],"gates":[]}"#;
    f.answer("industry-concierge stats", 0, stats);
    assert_eq!(
        concierge::status(&f).unwrap_or_else(|e| panic!("{e:?}")),
        stats
    );
    assert_eq!(
        f.asked.borrow().as_slice(),
        [
            "incus exec concierge --cwd /var/lib/industry-concierge -- runuser -u concierge -- \
          /usr/local/bin/industry-concierge stats --state /var/lib/industry-concierge"
        ],
        "as root a stopped service could be left with root's WAL files"
    );
    assert!(f.ran().is_empty());
}

#[test]
fn status_says_when_it_cannot_read() {
    let f = Fake::default();
    f.answer("industry-concierge stats", 78, "");
    assert!(matches!(concierge::status(&f), Err(Stop::Failed(_))));
}

// --- What GitHub says -------------------------------------------------------

#[test]
fn public_takes_only_a_plain_answer() {
    assert!(public(br#"{"private":false,"visibility":"public"}"#, 200).is_ok());
    assert!(public(br#"{"private":false}"#, 200).is_ok());
    for (body, status) in [
        (r#"{"private":true,"visibility":"private"}"#, 200),
        (r#"{"private":false,"visibility":"internal"}"#, 200),
        (r#"{"visibility":"public"}"#, 200),
        (r#"{"private":"false"}"#, 200),
        ("not json", 200),
        (r#"{"private":false}"#, 404),
        (r#"{"private":false}"#, 301),
        (r#"{"private":false}"#, 403),
        (r#"{"private":false}"#, 500),
    ] {
        assert!(public(body.as_bytes(), status).is_err(), "{body} {status}");
    }
}
