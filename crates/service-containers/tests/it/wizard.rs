//! `industry wizard create` against a fake runner: what is refused before
//! any machine, that no factory is touched, and that no secret is on a
//! command line.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use base64::Engine;
use provision::layout::Layout;
use provision::{Call, Nic, Op, Presence, Service, Target, Times};
use serde_json::json;
use service_containers::wizard::{self, CONFIG, CONTAINER, KEY_FILE, SECRETS, sandbox_holds};
use service_containers::workshop::Stop;

use crate::common::Fake;

const APP_KEY: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");
const GATEWAY_KEY: &str = "gwkey-millwright-0123456789abcdefghijklmn";
const WIZARD_KEY: &str = "wizard-key-0123456789abcdefghijklmnopqrst";
const SANDBOXED: &str = "Name:\tindustry-wizard\nNoNewPrivs:\t1\nCapEff:\t0000000000000000\n\
                         CapBnd:\t0000000000000000\n";
/// The wizard's fixed address on the example's bridge.
const ADDRESS: &str = "192.0.2.253";

const WORKSHOP: &str = "\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
    model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n\
    wizard = true\n";
const WIZARD: &str = "\n[wizard]\nlisten = \"0.0.0.0:8492\"\nurl = \"http://wizard.tehas\"\n\
    model = \"qwen3.8-flash-next\"\npool = \"main\"\n";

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
    root: testing::TestDir,
    l: Layout,
    repo: PathBuf,
    secrets: PathBuf,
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
    let root = testing::TestDir::new("industry-wizard-create");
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
    f.answer(&["exec wizard:"], 1, "");
    f.answer(&["exec wizard: sh -c cat /proc/"], 0, SANDBOXED);
    f.answer(&["exec wizard: hostname -I"], 0, ADDRESS);
    serves(f, &["acme-api", "acme-web"]);
}

fn wizard_at() -> Target {
    Target::Service(Service::Wizard)
}

/// The container there from an earlier run, and running.
fn there(f: &Fake) {
    f.running(Service::Wizard);
    f.answer(&["exec wizard: true"], 0, "");
}

/// The digest a run recorded, as the container keeps it.
fn applied(f: &Fake, digest: &str) {
    f.seed(Service::Wizard, "/var/lib/industry-wizard.applied", digest);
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
    f.running(Service::Workshop);
    f.answer(
        &["exec workshop:", "/wizard/serves"],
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
    f.input_of("industry-wizard.applied")
        .map(|t| t.trim().to_owned())
        .unwrap()
}

// --- No factory is touched ----------------------------------------------------

#[test]
fn create_touches_no_factory_now_the_bridge_has_the_menu() {
    let w = world();
    // Both on: "New ticket" is the bridge's, so neither gets a panel.
    let path = w.repo.join("factories/acme-api/factory.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("wizard = false", "wizard = true")).unwrap();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(f.factory_lines(), Vec::<String>::new());
}

#[test]
fn create_touches_no_factory_where_it_is_off() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(f.factory_lines(), Vec::<String>::new());
}

#[test]
fn with_the_wizard_off_everywhere_its_container_is_turned_off_and_no_factory_touched() {
    let w = world();
    w.industry_toml("wizard = true\n", "wizard = false\n");
    let f = Fake::default();
    fresh(&f);
    // The container is there from an earlier run.
    there(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(f.factory_lines(), Vec::<String>::new());
    let ran = f.ran();
    assert!(
        ran.iter()
            .any(|l| l.contains("systemctl disable --now industry-wizard.service")),
        "{ran:#?}"
    );
    assert!(!ran.iter().any(|l| l.starts_with("launch ")), "{ran:#?}");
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
        .find(|l| l.starts_with(&format!("launch {CONTAINER} ")))
        .unwrap_or_else(|| panic!("{ran:#?}"));
    assert!(
        launch.contains(&format!("isolated at {ADDRESS} filtered")),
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
    // And each call as the adapter writes it: no secret in a line, and
    // only the length of what went on its standard input kept.
    let lines = f.adapter_lines();
    let key = lines
        .iter()
        .find(|(argv, _)| argv.iter().any(|w| w == KEY_FILE))
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(key.1.is_some_and(|n| n > 0), "{key:?}");
    for (argv, _) in &lines {
        for secret in [GATEWAY_KEY, WIZARD_KEY, "BEGIN"] {
            assert!(!argv.iter().any(|w| w.contains(secret)), "{argv:?}");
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
fn a_second_run_writes_nothing_again() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let digest = f
        .input_of("industry-wizard.applied")
        .map(|t| t.trim().to_owned())
        .unwrap();
    let again = Fake::default();
    fresh(&again);
    again.running(Service::Wizard);
    running(&again);
    applied(&again, &digest);
    let said = run(&again, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    assert!(again.input_of(CONFIG).is_none());
}

#[test]
fn off_then_on_again_starts_the_wizard_again() {
    let w = world();
    let digest = applied_digest(&w);

    // Off everywhere, with the container running.
    w.industry_toml("wizard = true\n", "wizard = false\n");
    let off = Fake::default();
    fresh(&off);
    there(&off);
    run(&off, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = off.ran();
    let forgot = ran
        .iter()
        .position(|l| l == "exec wizard: rm -f /var/lib/industry-wizard.applied")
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
    on.running(Service::Wizard);
    applied(&on, &digest);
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
    f.running(Service::Wizard);
    applied(&f, &digest);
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
fn off_with_the_container_stopped_is_left_as_it_is() {
    let w = world();
    w.industry_toml("wizard = true\n", "wizard = false\n");
    let f = Fake::default();
    fresh(&f);
    // There, but stopped: nothing runs in it.
    f.there(Service::Wizard, Presence::Stopped);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!f.ran().iter().any(|l| l.contains("systemctl disable")));
}

#[test]
fn off_fails_when_the_unit_will_not_turn_off() {
    let w = world();
    w.industry_toml("wizard = true\n", "wizard = false\n");
    let f = Fake::default();
    fresh(&f);
    there(&f);
    f.fail("systemctl disable");
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("turn the wizard off"), "{e}"),
        other => panic!("{other:?}"),
    }
}

fn with_names(w: &World, suffix: &str) {
    provision::layout::answers::save(
        &w.l,
        &provision::layout::answers::Answers {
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
    for (_, path, body) in f.port().bodies() {
        let (path, text) = (path.as_str(), String::from_utf8_lossy(&body));
        assert!(!path.contains("INDUSTRY_WORKSHOP_APP_KEY"), "{path}");
        assert!(!path.contains("INDUSTRY_FOREMAN_APP_KEY"), "{path}");
        for key in ["PRIVATE KEY", "BEGIN", b64.as_str()] {
            assert!(!text.contains(key), "the App's key goes in with {path}");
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
fn a_factory_turned_on_that_the_workshop_does_not_serve_is_named() {
    let w = world();
    let path = w.repo.join("factories/acme-api/factory.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("wizard = false", "wizard = true")).unwrap();
    let f = Fake::default();
    fresh(&f);
    // The workshop started before acme-api was turned on.
    serves(&f, &["acme-web"]);
    match run(&f, &w) {
        Err(Stop::Failed(e)) => {
            assert!(
                e.contains(
                    "the workshop does not serve the wizard for acme-api yet: restart the \
                     workshop, then run this again"
                ),
                "{e}"
            );
            assert!(!e.contains("acme-web"), "acme-web is served: {e}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(f.factory_lines(), Vec::<String>::new());
    // The key went on curl's standard input, never its command line.
    let ask = f.input_of("/wizard/serves").unwrap();
    assert!(ask.contains(&format!("x-industry-wizard: {WIZARD_KEY}")));
    assert!(ask.contains("Host: industry.tehas"));
}

#[test]
fn when_the_workshop_cannot_be_asked_the_run_fails() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.answer(&["exec workshop:", "/wizard/serves"], 7, "");
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("could not be asked"), "{e}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_address_filter_is_checked_on_every_run() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    // The device is read before the address step and at the check.
    let asked = f.asked();
    let nic = format!("nic {CONTAINER}");
    assert!(
        asked.iter().filter(|l| **l == nic).count() >= 2,
        "{asked:#?}"
    );

    // Turned off by hand: put back.
    let f = Fake::default();
    fresh(&f);
    there(&f);
    let open = Nic {
        port_isolated: true,
        ipv4: Some(ADDRESS.parse().unwrap()),
        ipv4_filtered: false,
    };
    f.port().with_nic(&wizard_at(), Some(open));
    run(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        f.ran().contains(&format!(
            "set nic {CONTAINER} isolated at {ADDRESS} filtered"
        )),
        "{:#?}",
        f.ran()
    );

    // A filter the check does not see: refused. The device is read for
    // the three steps that keep it, then at the check.
    let f = Fake::default();
    fresh(&f);
    f.port()
        .fail(Op::Nic, Times::Nth(3), provision::times_out(Op::Nic));
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("security.ipv4_filtering"), "{e}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_failed_apply_fails_the_run_and_touches_no_factory() {
    for failing in [
        "systemctl restart industry-wizard.service",
        "sh -c test \"$(curl",
    ] {
        let w = world();
        let f = Fake::default();
        fresh(&f);
        f.fail(failing);
        assert!(matches!(run(&f, &w), Err(Stop::Failed(_))), "{failing}");
        assert_eq!(f.factory_lines(), Vec::<String>::new(), "{failing}");
    }
    // The sandbox that does not hold turns the unit off: the same.
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.answer(&["exec wizard: sh -c cat /proc/"], 0, "NoNewPrivs:\t0\n");
    assert!(matches!(run(&f, &w), Err(Stop::Failed(_))));
    assert_eq!(f.factory_lines(), Vec::<String>::new());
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
fn a_launch_with_no_answer_stops_the_run_before_anything_runs_in_it() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.port()
        .fail(Op::Launch, Times::Always, provision::times_out(Op::Launch));
    match run(&f, &w) {
        Err(Stop::Failed(e)) => {
            assert!(e.starts_with("make the container wizard: "), "{e}");
            assert!(e.contains("no answer"), "{e}");
        }
        other => panic!("{other:?}"),
    }
    let calls = f.port().calls();
    assert!(
        !calls
            .iter()
            .any(|c| matches!(c, Call::Exec(..) | Call::Put(..) | Call::InstallProgram(..))),
        "{calls:#?}"
    );
}

#[test]
fn a_device_that_does_not_read_is_refused_before_any_file() {
    let w = world();
    let f = Fake::default();
    fresh(&f);
    f.port()
        .fail(Op::Nic, Times::Always, provision::odd(Op::Nic, "eth9"));
    match run(&f, &w) {
        Err(Stop::Failed(e)) => assert!(e.contains("security.ipv4_filtering"), "{e}"),
        other => panic!("{other:?}"),
    }
    assert!(f.port().bodies().is_empty(), "{:#?}", f.port().calls());
}
