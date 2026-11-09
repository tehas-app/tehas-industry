//! `industry wizard create` against a fake runner, as `tests/concierge.rs`
//! runs `concierge create`: what is refused before any machine, which panel
//! each factory gets, what a factory without panels gets, and that no secret
//! is on a command line.

use std::cell::RefCell;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use base64::Engine;
use industry::backend::Output;
use industry::create::Runner;
use industry::host::layout::Layout;
use industry::wizard::{self, CONFIG, CONTAINER, KEY_FILE, SECRETS};
use industry::workshop::Stop;
use serde_json::json;

const APP_KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
const GATEWAY_KEY: &str = "gwkey-millwright-0123456789abcdefghijklmn";
const WIZARD_KEY: &str = "wizard-key-0123456789abcdefghijklmnopqrst";
const API: &str =
    r#"{"api":1,"tehas":"v0.20.0","repo":"example-org/acme-web","features":["status","panels"]}"#;
const NO_PANELS: &str =
    r#"{"api":1,"tehas":"v0.20.0","repo":"example-org/acme-api","features":["status"]}"#;
const SANDBOXED: &str = "Name:\tindustry-wizard\nNoNewPrivs:\t1\nCapEff:\t0000000000000000\n\
                         CapBnd:\t0000000000000000\n";
/// The wizard's fixed address on the example's bridge, below the concierge's.
const ADDRESS: &str = "192.0.2.253";

const WORKSHOP: &str = "\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
    app_id = 123456\ninstallation = 7890123\nlogin = \"acme-millwright[bot]\"\n\
    model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n\
    wizard = true\n";
const WIZARD: &str = "\n[wizard]\nlisten = \"0.0.0.0:8492\"\nurl = \"http://wizard.tehas\"\n\
    model = \"qwen3.8-flash-next\"\npool = \"main\"\n";

/// Answers a command line that holds every part of a key, the key with the
/// most text first; anything else exits 0.
#[derive(Default)]
struct Fake {
    answers: RefCell<Vec<(Vec<String>, i32, String)>>,
    asked: RefCell<Vec<String>>,
    ran: RefCell<Vec<String>>,
    inputs: RefCell<Vec<(String, String)>>,
    fails: RefCell<Vec<String>>,
}

impl Fake {
    fn answer(&self, parts: &[&str], status: i32, stdout: &str) {
        self.answers.borrow_mut().push((
            parts.iter().map(|p| (*p).to_owned()).collect(),
            status,
            stdout.to_owned(),
        ));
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
            .filter(|(parts, _, _)| parts.iter().all(|p| line.contains(p.as_str())))
            .max_by_key(|(parts, _, _)| parts.iter().map(String::len).sum::<usize>());
        let (status, stdout) = best.map_or((0, String::new()), |(_, s, o)| (*s, o.clone()));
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

    fn every_line(&self) -> Vec<String> {
        let mut all = self.asked.borrow().clone();
        all.extend(self.ran.borrow().iter().cloned());
        all
    }

    fn input_of(&self, contains: &str) -> Option<String> {
        self.inputs
            .borrow()
            .iter()
            .find(|(l, _)| l.contains(contains))
            .map(|(_, t)| t.clone())
    }

    fn panel_lines(&self, factory: &str) -> Vec<String> {
        self.ran()
            .into_iter()
            .filter(|l| {
                l.starts_with(&format!("incus exec {factory} ")) && l.contains("tehas panel")
            })
            .collect()
    }
}

fn line(program: &str, args: &[String]) -> String {
    format!("{program} {}", args.join(" "))
}

impl Runner for Fake {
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
        _env: &[(String, String)],
    ) -> io::Result<Output> {
        self.run(program, args)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let l = line(program, args);
        self.ran.borrow_mut().push(l.clone());
        self.inputs
            .borrow_mut()
            .push((l.clone(), String::from_utf8_lossy(stdin).into_owned()));
        // The one input that is a question: what the workshop serves.
        Ok(self.reply(&l, l.contains("/wizard/serves")))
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

fn append(path: &Path, text: &str) {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    std::fs::write(path, format!("{old}{text}")).unwrap();
}

struct World {
    root: PathBuf,
    l: Layout,
    repo: PathBuf,
    secrets: PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl World {
    fn settings(&self) -> settings::Settings {
        settings::load(&self.repo).unwrap_or_else(|p| panic!("{p}"))
    }

    fn write_secrets(&self, secrets: &[(&str, String)]) {
        let text: String = secrets.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        let path = self.secrets.join("industry.env");
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn industry_toml(&self, from: &str, to: &str) {
        let path = self.repo.join("industry.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{from:?}");
        std::fs::write(&path, text.replace(from, to)).unwrap();
    }
}

fn all_secrets() -> Vec<(&'static str, String)> {
    let b64 = base64::engine::general_purpose::STANDARD.encode(APP_KEY);
    vec![
        ("INDUSTRY_GATEWAY_KEY_MILLWRIGHT", GATEWAY_KEY.to_owned()),
        ("INDUSTRY_WORKSHOP_APP_KEY", b64),
        ("INDUSTRY_WIZARD_KEY", WIZARD_KEY.to_owned()),
        ("INDUSTRY_WORKSHOP_CLIENT_ID", "client".to_owned()),
        ("INDUSTRY_WORKSHOP_CLIENT_SECRET", "secret".to_owned()),
    ]
}

/// The example settings with `[workshop]` and `[wizard]`, the wizard on, and a
/// second factory, acme-api, that turns it off for itself.
fn world() -> World {
    static N: AtomicU32 = AtomicU32::new(0);
    let root = std::env::temp_dir().join(format!(
        "industry-wizard-create-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&root);
    let l = Layout::under(&root);
    let repo = l.settings();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap().replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    std::fs::write(&toml, format!("{text}{WORKSHOP}{WIZARD}")).unwrap();
    let web = repo.join("factories/acme-web");
    append(
        &web.join("instance.env"),
        "TEHAS_MILLWRIGHT_LOGIN=acme-millwright[bot]\n",
    );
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
    append(&api.join("factory.toml"), "\n[workshop]\nwizard = false\n");
    std::fs::create_dir_all(l.bin()).unwrap();
    std::fs::write(l.bin().join("industry-wizard"), "the program").unwrap();
    let dir = root.join("secrets");
    std::fs::create_dir_all(&dir).unwrap();
    let w = World {
        root,
        l,
        repo,
        secrets: dir,
    };
    w.write_secrets(&all_secrets());
    w
}

/// A well host with no wizard container yet.
fn fresh(f: &Fake) {
    f.answer(&["incus info wizard"], 1, "");
    f.answer(&["incus exec wizard --"], 1, "");
    f.answer(&["incus config device get wizard"], 1, "");
    f.answer(&["sh -c test"], 1, "");
    f.answer(&["id -u tehas"], 0, "1000\n");
    f.answer(&["id -g tehas"], 0, "1000\n");
    f.answer(&["tehas api --json"], 0, API);
    f.answer(&["incus exec wizard -- sh -c cat /proc/"], 0, SANDBOXED);
    f.answer(&["incus exec wizard -- hostname -I"], 0, ADDRESS);
    f.answer(
        &["incus exec wizard -- systemctl is-system-running"],
        0,
        "running\n",
    );
    f.answer(
        &["incus config device get wizard eth0 security.ipv4_filtering"],
        0,
        "true\n",
    );
    serves(f, &["acme-api", "acme-web"]);
}

fn run(f: &Fake, w: &World) -> Result<Vec<String>, Stop> {
    let mut said = Vec::new();
    wizard::create(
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

/// What the running workshop serves the wizard for.
fn serves(f: &Fake, factories: &[&str]) {
    f.answer(
        &["incus exec workshop --", "/wizard/serves"],
        0,
        &format!("{}\n200", json!({"factories": factories})),
    );
}

/// The unit is on at boot and running.
fn running(f: &Fake) {
    f.answer(
        &["systemctl is-enabled --quiet industry-wizard.service"],
        0,
        "",
    );
    f.answer(
        &["systemctl is-active --quiet industry-wizard.service"],
        0,
        "",
    );
}

/// The digest a first run on a fresh host records.
fn applied_digest(w: &World) -> String {
    let f = Fake::default();
    fresh(&f);
    run(&f, w).unwrap_or_else(|e| panic!("{e:?}"));
    let inputs = f.inputs.borrow();
    inputs
        .iter()
        .find(|(l, _)| l.contains("industry-wizard.applied"))
        .map(|(_, t)| t.trim().to_owned())
        .unwrap()
}

const CLEAR: &str = "tehas panel clear ticket";

// --- The panel ---------------------------------------------------------------

#[test]
fn create_clears_the_panel_on_each_factory_now_the_bridge_has_the_menu() {
    let w = world();
    // Both on: acme-api's own setting goes. "New ticket" is the bridge's.
    let path = w.repo.join("factories/acme-api/factory.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("wizard = false", "wizard = true")).unwrap();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    for factory in ["acme-web", "acme-api"] {
        let lines = f.panel_lines(factory);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].ends_with(CLEAR), "{}", lines[0]);
        // As the factory's user, through tehas.
        assert!(lines[0].contains("runuser -u tehas"), "{}", lines[0]);
    }
    assert!(
        f.ran().iter().all(|l| !l.contains("tehas panel set")),
        "a panel was set"
    );
}

#[test]
fn create_clears_it_where_it_is_off() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    for factory in ["acme-web", "acme-api"] {
        let lines = f.panel_lines(factory);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].ends_with(CLEAR), "{lines:?}");
    }
}

#[test]
fn with_the_wizard_off_everywhere_every_panel_is_cleared_and_its_container_turned_off() {
    let w = world();
    w.industry_toml("wizard = true\n", "wizard = false\n");
    let f = Fake::default();
    fresh(&f);
    // The container is there from an earlier run.
    f.answer(&["incus info wizard"], 0, "");
    f.answer(&["incus exec wizard -- true"], 0, "");
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    for factory in ["acme-web", "acme-api"] {
        let lines = f.panel_lines(factory);
        assert!(lines[0].ends_with("tehas panel clear ticket"), "{lines:?}");
    }
    let ran = f.ran();
    assert!(
        ran.iter()
            .any(|l| l.contains("systemctl disable --now industry-wizard.service")),
        "{ran:#?}"
    );
    assert!(!ran.iter().any(|l| l.contains("incus launch")), "{ran:#?}");
}

#[test]
fn a_factory_without_panels_is_named_and_skipped() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.answer(&["incus exec acme-api", "tehas api --json"], 0, NO_PANELS);
    let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(f.panel_lines("acme-api").is_empty());
    assert!(
        said.iter()
            .any(|l| l.contains("acme-api") && l.contains("no panels")),
        "{said:#?}"
    );
    // The others go on.
    assert_eq!(f.panel_lines("acme-web").len(), 1);
}

#[test]
fn a_factory_that_cannot_be_reached_is_named_and_the_run_fails_at_its_end() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.answer(&["incus exec acme-api", "tehas api --json"], 1, "");
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("acme-api"), "{e}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(f.panel_lines("acme-web").len(), 1, "the others were done");
    assert!(f.panel_lines("acme-api").is_empty());
}

#[test]
fn a_panel_tehas_refuses_is_named() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.fails.borrow_mut().push("tehas panel clear".to_owned());
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("acme-web") && e.contains("acme-api"), "{e}"),
        other => panic!("{other:?}"),
    }
    // One refused, the next still tried.
    assert_eq!(f.panel_lines("acme-web").len(), 1);
    assert_eq!(f.panel_lines("acme-api").len(), 1);
}

// --- Refused before any machine ----------------------------------------------

fn refused_before_any_machine(w: &World) -> String {
    let f = Fake::default();
    fresh(&f);
    let got = run(&f, w);
    assert!(f.every_line().is_empty(), "{:#?}", f.every_line());
    match got {
        Err(Stop::Settings(e)) => e,
        other => panic!("not refused as a setting: {other:?}"),
    }
}

#[test]
fn a_bad_setting_stops_create_before_any_machine() {
    // No wizard key.
    let w = world();
    let mut s = all_secrets();
    s.retain(|(k, _)| *k != "INDUSTRY_WIZARD_KEY");
    w.write_secrets(&s);
    assert!(refused_before_any_machine(&w).contains("INDUSTRY_WIZARD_KEY"));

    // A wizard key too short.
    let mut s = all_secrets();
    s.retain(|(k, _)| *k != "INDUSTRY_WIZARD_KEY");
    s.push(("INDUSTRY_WIZARD_KEY", "short".to_owned()));
    w.write_secrets(&s);
    let e = refused_before_any_machine(&w);
    assert!(
        e.contains("INDUSTRY_WIZARD_KEY") && !e.contains("short"),
        "{e}"
    );

    // No millwright gateway key.
    let mut s = all_secrets();
    s.retain(|(k, _)| *k != "INDUSTRY_GATEWAY_KEY_MILLWRIGHT");
    w.write_secrets(&s);
    assert!(refused_before_any_machine(&w).contains("INDUSTRY_GATEWAY_KEY_MILLWRIGHT"));

    // No [workshop] url: no landing site, and no dashboard origin.
    let w = world();
    w.industry_toml("url = \"http://industry.tehas\"\n", "");
    assert!(refused_before_any_machine(&w).contains("[workshop] url"));

    // A factory whose repository cannot be told when create reads it: the
    // settings were loaded while it was good, and the file changed since.
    let w = world();
    let loaded = w.settings();
    let env = w.repo.join("factories/acme-web/instance.env");
    let text = std::fs::read_to_string(&env).unwrap();
    std::fs::write(
        &env,
        text.replace("TEHAS_REPO=example-org/acme-web", "TEHAS_REPO=nope"),
    )
    .unwrap();
    let f = Fake::default();
    fresh(&f);
    match wizard::create(&f, &w.l, &loaded, &w.repo, &w.secrets, &mut |_| {}) {
        Err(Stop::Settings(e)) => assert!(e.contains("TEHAS_REPO"), "{e}"),
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert!(f.every_line().is_empty(), "{:#?}", f.every_line());
}

#[test]
fn a_missing_program_stops_create_before_any_machine() {
    let w = world();
    std::fs::remove_file(w.l.bin().join("industry-wizard")).unwrap();
    let f = Fake::default();
    fresh(&f);
    assert!(matches!(run(&f, &w), Err(Stop::Failed(_))));
    assert!(f.every_line().is_empty());
}

// --- The container -------------------------------------------------------------

#[test]
fn the_container_is_pinned_and_filtered_at_the_wizard_s_address() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = f.ran();
    let launch = ran
        .iter()
        .find(|l| l.starts_with("incus launch") && l.contains(CONTAINER))
        .unwrap_or_else(|| panic!("{ran:#?}"));
    assert!(
        launch.contains(&format!("eth0,ipv4.address={ADDRESS}")),
        "{launch}"
    );
    assert!(
        launch.contains("eth0,security.ipv4_filtering=true"),
        "{launch}"
    );
    assert!(
        ran.iter()
            .any(|l| l.contains("apt-get install") && l.contains("git"))
    );
    assert!(
        !ran.iter().any(|l| l.contains("vipune")),
        "no vipune for now"
    );
}

#[test]
fn no_secret_is_on_a_command_line() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    for l in f.every_line() {
        for secret in [GATEWAY_KEY, WIZARD_KEY, "BEGIN"] {
            assert!(!l.contains(secret), "{l}");
        }
    }
    let key = f.input_of(KEY_FILE).unwrap();
    assert_eq!(key, format!("INDUSTRY_WIZARD_KEY={WIZARD_KEY}\n"));
    let gateway = f
        .input_of(&format!("{SECRETS}/INDUSTRY_GATEWAY_KEY_MILLWRIGHT"))
        .unwrap();
    assert_eq!(gateway.trim(), GATEWAY_KEY);
    assert!(
        f.input_of(&format!("{SECRETS}/INDUSTRY_WIZARD_KEY"))
            .is_none()
    );
}

#[test]
fn the_config_is_one_the_wizard_takes() {
    let w = world();
    let text = wizard::config_json(&w.settings()).unwrap_or_else(|e| panic!("{e:?}"));
    let dir = w.root.join("config");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.json"), &text).unwrap();
    let c = wizard_service::config::load(&dir.join("config.json")).unwrap();
    assert_eq!(c.factories.keys().collect::<Vec<_>>(), ["acme-web"]);
    let web = &c.factories["acme-web"];
    assert_eq!(web.repo, "example-org/acme-web");
    assert_eq!(web.project, "acme-web");
    assert_eq!(
        web.dashboard.as_deref(),
        settings::dashboard_origin("http://industry.tehas", "acme-web").as_deref()
    );
    assert_eq!(web.dashboard.as_deref(), Some("http://acme-web.tehas"));
    // The workshop through Caddy on the bridge, as the landing site.
    assert_eq!(c.workshop.url, "http://192.0.2.1");
    assert_eq!(c.workshop.landing, "http://industry.tehas");
    assert_eq!(c.wizard.url, "http://wizard.tehas");
    for secret in [GATEWAY_KEY, WIZARD_KEY] {
        assert!(!text.contains(secret));
    }
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(f.input_of(CONFIG).unwrap(), text);
}

#[test]
fn a_second_run_writes_nothing_again_and_sets_the_panels_again() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let digest = f
        .inputs
        .borrow()
        .iter()
        .find(|(l, _)| l.contains("industry-wizard.applied"))
        .map(|(_, t)| t.trim().to_owned())
        .unwrap();
    let again = Fake::default();
    fresh(&again);
    again.answer(&["incus info wizard"], 0, "");
    running(&again);
    again.answer(
        &["incus exec wizard -- cat /var/lib/industry-wizard.applied"],
        0,
        &digest,
    );
    let said = run(&again, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    assert!(again.input_of(CONFIG).is_none());
    assert_eq!(again.panel_lines("acme-web").len(), 1);
}

#[test]
fn off_then_on_again_starts_the_wizard_again() {
    let w = world();
    let digest = applied_digest(&w);

    // Off everywhere, with the container running.
    w.industry_toml("wizard = true\n", "wizard = false\n");
    let off = Fake::default();
    fresh(&off);
    off.answer(&["incus exec wizard -- true"], 0, "");
    run(&off, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = off.ran();
    let forgot = ran
        .iter()
        .position(|l| l == "incus exec wizard -- rm -f /var/lib/industry-wizard.applied")
        .unwrap_or_else(|| panic!("{ran:#?}"));
    let disabled = ran
        .iter()
        .position(|l| l.contains("systemctl disable --now industry-wizard.service"))
        .unwrap();
    assert!(forgot < disabled, "{ran:#?}");

    // On again. Were the digest still there, it would match: the unit is
    // still disabled, so the apply runs and starts it.
    w.industry_toml("wizard = false\n", "wizard = true\n");
    let on = Fake::default();
    fresh(&on);
    on.answer(&["incus info wizard"], 0, "");
    on.answer(
        &["incus exec wizard -- cat /var/lib/industry-wizard.applied"],
        0,
        &digest,
    );
    on.answer(
        &["systemctl is-enabled --quiet industry-wizard.service"],
        1,
        "",
    );
    run(&on, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = on.ran();
    assert!(
        ran.iter()
            .any(|l| l.contains("systemctl enable industry-wizard.service")),
        "{ran:#?}"
    );
    assert!(
        ran.iter()
            .any(|l| l.contains("systemctl restart industry-wizard.service")),
        "{ran:#?}"
    );
}

#[test]
fn a_matching_digest_with_the_unit_stopped_applies_again() {
    let w = world();
    let digest = applied_digest(&w);
    let f = Fake::default();
    fresh(&f);
    f.answer(&["incus info wizard"], 0, "");
    f.answer(
        &["incus exec wizard -- cat /var/lib/industry-wizard.applied"],
        0,
        &digest,
    );
    f.answer(
        &["systemctl is-enabled --quiet industry-wizard.service"],
        0,
        "",
    );
    f.answer(
        &["systemctl is-active --quiet industry-wizard.service"],
        3,
        "",
    );
    let said = run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        !said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    assert!(
        f.ran()
            .iter()
            .any(|l| l.contains("systemctl restart industry-wizard.service"))
    );
}

#[test]
fn off_with_the_container_stopped_still_clears_every_panel() {
    let w = world();
    w.industry_toml("wizard = true\n", "wizard = false\n");
    let f = Fake::default();
    fresh(&f);
    // There, but stopped: incus exec fails.
    f.answer(&["incus info wizard"], 0, "");
    f.answer(&["incus exec wizard -- true"], 1, "");
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    for factory in ["acme-web", "acme-api"] {
        let lines = f.panel_lines(factory);
        assert!(lines[0].ends_with("tehas panel clear ticket"), "{lines:?}");
    }
    assert!(!f.ran().iter().any(|l| l.contains("systemctl disable")));
}

#[test]
fn off_clears_every_panel_even_when_the_unit_will_not_turn_off() {
    let w = world();
    w.industry_toml("wizard = true\n", "wizard = false\n");
    let f = Fake::default();
    fresh(&f);
    f.answer(&["incus exec wizard -- true"], 0, "");
    f.fails.borrow_mut().push("systemctl disable".to_owned());
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("turn the wizard off"), "{e}"),
        other => panic!("{other:?}"),
    }
    for factory in ["acme-web", "acme-api"] {
        let lines = f.panel_lines(factory);
        assert!(lines[0].ends_with("tehas panel clear ticket"), "{lines:?}");
    }
}

fn with_names(w: &World, suffix: &str) {
    industry::host::answers::save(
        &w.l,
        &industry::host::answers::Answers {
            settings_url: "git@github.com:acme/settings.git".to_owned(),
            settings_dir: None,
            names: Some(suffix.to_owned()),
        },
    )
    .unwrap();
}

#[test]
fn on_a_host_with_names_the_workshop_and_the_wizard_must_be_on_them() {
    // The world's urls are industry.tehas and wizard.tehas.
    let w = world();
    with_names(&w, "lan");
    let e = refused_before_any_machine(&w);
    assert!(
        e.contains("[workshop] url \"http://industry.tehas\" is not on industry.lan"),
        "{e}"
    );
    assert!(
        e.contains("wizard url \"http://wizard.tehas\" is not on wizard.lan"),
        "{e}"
    );

    let s = w.settings();
    assert!(wizard::names_problems(&s, "tehas").is_empty());
    assert_eq!(wizard::names_problems(&s, "example.org").len(), 2);
}

#[test]
fn on_a_host_whose_names_match_create_goes_on() {
    let w = world();
    with_names(&w, "tehas");
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let caddy = std::fs::read_to_string(w.l.root.join("etc/caddy/Caddyfile")).unwrap();
    assert!(caddy.contains("http://wizard.tehas {"), "{caddy}");
    assert!(caddy.contains("path_regexp ^/wizard/"), "{caddy}");
}

#[test]
fn create_puts_no_app_key_in_the_container() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let b64 = base64::engine::general_purpose::STANDARD.encode(APP_KEY);
    for (line, text) in f.inputs.borrow().iter() {
        assert!(!line.contains("INDUSTRY_WORKSHOP_APP_KEY"), "{line}");
        assert!(!line.contains(settings::OLD_APP_KEY), "{line}");
        for key in ["PRIVATE KEY", "BEGIN", b64.as_str()] {
            assert!(!text.contains(key), "the App's key goes in with {line}");
        }
    }
    for l in f.every_line() {
        assert!(!l.contains("INDUSTRY_WORKSHOP_APP_KEY"), "{l}");
    }
    // A key an earlier release put there goes: the sweep keeps only the
    // secrets written now, and the App's key is not one.
    let sweep = f
        .ran()
        .into_iter()
        .find(|l| l.contains(&format!("find {SECRETS}")) && l.ends_with("-delete"))
        .unwrap();
    assert!(
        sweep.contains("! -name INDUSTRY_GATEWAY_KEY_MILLWRIGHT"),
        "{sweep}"
    );
    // Nor does the wizard's config name the App.
    let config = f.input_of(CONFIG).unwrap();
    let v: serde_json::Value = serde_json::from_str(&config).unwrap();
    assert!(v.get("app").is_none(), "{config}");
}

#[test]
fn the_wizard_needs_no_app_key_in_industry_s_secrets() {
    let w = world();
    let mut s = all_secrets();
    s.retain(|(k, _)| *k != "INDUSTRY_WORKSHOP_APP_KEY");
    w.write_secrets(&s);
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn a_factory_turned_on_that_the_workshop_does_not_serve_gets_no_panel() {
    let w = world();
    let path = w.repo.join("factories/acme-api/factory.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("wizard = false", "wizard = true")).unwrap();
    let f = Fake::default();
    fresh(&f);
    // The workshop started before acme-api was turned on.
    serves(&f, &["acme-web"]);
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(
            e.contains(
                "the workshop does not serve the wizard for acme-api yet: restart the \
                 workshop, then run this again"
            ),
            "{e}"
        ),
        other => panic!("{other:?}"),
    }
    let api = f.panel_lines("acme-api");
    assert_eq!(api.len(), 1, "{api:?}");
    assert!(api[0].ends_with("tehas panel clear ticket"), "{api:?}");
    let web = f.panel_lines("acme-web");
    assert!(web[0].ends_with(CLEAR), "{web:?}");
    // The key went on curl's standard input, never its command line.
    let ask = f.input_of("/wizard/serves").unwrap();
    assert!(ask.contains(&format!("x-industry-wizard: {WIZARD_KEY}")));
    assert!(ask.contains("Host: industry.tehas"));
}

#[test]
fn when_the_workshop_cannot_be_asked_no_panel_is_set() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.answer(&["incus exec workshop --", "/wizard/serves"], 7, "");
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("could not be asked"), "{e}"),
        other => panic!("{other:?}"),
    }
    for factory in ["acme-web", "acme-api"] {
        let lines = f.panel_lines(factory);
        assert!(lines[0].ends_with("tehas panel clear ticket"), "{lines:?}");
    }
}

#[test]
fn the_address_filter_is_checked_on_every_run() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let check = f
        .asked
        .borrow()
        .iter()
        .find(|l| l.starts_with("sh -c test") && l.contains("ipv4.address"))
        .cloned()
        .unwrap();
    assert!(
        check.contains("security.ipv4_filtering)\" = true"),
        "{check}"
    );

    // Turned off by hand: refused, and no panel is set.
    let f = Fake::default();
    fresh(&f);
    f.answer(
        &["incus config device get wizard eth0 security.ipv4_filtering"],
        0,
        "false\n",
    );
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("security.ipv4_filtering"), "{e}"),
        other => panic!("{other:?}"),
    }
    assert!(
        f.ran().iter().all(|l| !l.contains("tehas panel set")),
        "{:#?}",
        f.ran()
    );
}

#[test]
fn a_failed_apply_clears_every_ticket_panel() {
    for failing in [
        "systemctl restart industry-wizard.service",
        "sh -c test \"$(curl",
    ] {
        let w = world();
        let f = Fake::default();
        fresh(&f);
        f.fails.borrow_mut().push(failing.to_owned());
        assert!(matches!(run(&f, &w), Err(Stop::Failed(_))), "{failing}");
        for factory in ["acme-web", "acme-api"] {
            let lines = f.panel_lines(factory);
            assert_eq!(lines.len(), 1, "{failing}: {lines:?}");
            assert!(
                lines[0].ends_with("tehas panel clear ticket"),
                "{failing}: {lines:?}"
            );
        }
    }
    // The sandbox that does not hold turns the unit off: the same.
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.answer(
        &["incus exec wizard -- sh -c cat /proc/"],
        0,
        "NoNewPrivs:\t0\n",
    );
    assert!(matches!(run(&f, &w), Err(Stop::Failed(_))));
    for factory in ["acme-web", "acme-api"] {
        assert!(f.panel_lines(factory)[0].ends_with("tehas panel clear ticket"));
    }
}
