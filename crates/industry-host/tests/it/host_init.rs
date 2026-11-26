//! `industry init` as a whole, and its health check, against a fake host.

use crate::common;

use std::io;
use std::path::{Path, PathBuf};

use common::{Host, Script};
use industry_host::check;
use industry_host::creds::{elevate, elevate_obeya, elevate_wizard, elevate_workshop};
use industry_host::init::{Outcome, Stop, run, take_away_left_behind, units_only};
use industry_host::prompt::Never;
use provision::backend::Output;
use provision::create::Runner;
use provision::layout::Layout;
use provision::layout::answers::{Answers, save};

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

fn root() -> testing::TestDir {
    testing::TestDir::new("industry-init-all")
}

fn answers() -> Answers {
    Answers {
        settings_url: "git@github.com:acme/settings.git".to_owned(),
        settings_dir: None,
        names: None,
    }
}

const SECRETS: &str = "INDUSTRY_GITHUB_APP_KEY=a\nINDUSTRY_MODEL_TOKEN_MAIN=b\nINDUSTRY_MODEL_TOKEN_BACKUP=c\n\
INDUSTRY_GATEWAY_KEY_ACME_WEB=0123456789abcdef0123456789abcdef0123\n";

/// The example's main and backup endpoints, each with a token to ask for.
fn with_servers(settings: &Path) {
    let toml = settings.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    assert!(text.contains("\nservers = []\n"));
    let text = text.replace(
        "\nservers = []\n",
        "\nservers = [\n  \
         { url = \"https://models.example.org/v1\", token_env = \"INDUSTRY_MODEL_TOKEN_MAIN\" },\n  \
         { url = \"https://backup.models.example.org/v1\", token_env = \"INDUSTRY_MODEL_TOKEN_BACKUP\" },\n]\n",
    );
    std::fs::write(toml, text).unwrap();
}

/// A host that is already right: Incus, the user, the bridge, the secrets,
/// the settings checkout, units running.
fn ready() -> (testing::TestDir, Layout, Host) {
    let r = root();
    let l = Layout::under(&r);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &l.settings(),
    );
    with_servers(&l.settings());
    let h = Host::default();
    h.answer("uname -r", 0, "6.18.0-1-amd64\n");
    h.answer("systemctl --version", 0, "systemd 257 (257.9)\n");
    h.answer("ip -j -4 addr", 0, "[]");
    h.answer("ip -j -4 route", 0, "[]");
    h.answer("incus --version", 0, "7.2\n");
    h.answer("sh -c snap list lxd", 1, "");
    h.answer("systemctl is-active --quiet docker", 1, "");
    h.answer("firewall-cmd --state", 1, "");
    h.answer(
        "incus network get incusbr0 ipv4.address",
        0,
        "192.0.2.1/24\n",
    );
    h.answer("systemd-creds decrypt", 0, SECRETS);
    (r, l, h)
}

fn quiet() -> impl FnMut(&str) {
    |_: &str| {}
}

#[test]
fn init_twice_changes_nothing() {
    let (_r, l, h) = ready();
    let out = run(&h, &l, Some(answers()), &mut Never, &mut quiet()).unwrap();
    assert_eq!(out, Outcome::Done);
    let first = h.calls.borrow().len();
    assert!(
        h.ran("systemctl daemon-reload"),
        "the first run wrote the units"
    );
    h.calls.borrow_mut().clear();
    let out = run(&h, &l, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(out, Outcome::Done, "the saved answers are used");
    let calls = h.calls.borrow();
    assert!(
        !calls.iter().any(|c| c == "systemctl daemon-reload"),
        "{calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.starts_with("systemctl enable")),
        "{calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.starts_with("systemctl restart")),
        "{calls:#?}"
    );
    assert!(!calls.iter().any(|c| c.starts_with("systemd-creds encrypt")));
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("useradd") || c.starts_with("apt-get"))
    );
    assert!(calls.len() <= first);
    drop(calls);
}

/// A second factory in the settings, as a merge brings it: init makes its
/// gateway key in the shared layer.
fn merge_factory(l: &Layout) {
    let from = l.settings().join("factories/acme-web");
    let to = l.settings().join("factories/acme-site");
    std::fs::create_dir_all(&to).unwrap();
    for f in ["factory.toml", "instance.env"] {
        let text = std::fs::read_to_string(from.join(f)).unwrap();
        std::fs::write(
            to.join(f),
            text.replace("example-org/acme-web", "example-org/acme-site"),
        )
        .unwrap();
    }
}

const GATEWAY_RESTART: &str = "systemctl try-restart industry-gateway.service";
const LOOP_RESTART: &str = "systemctl try-restart industry-loop.service";

#[test]
fn a_new_gateway_key_restarts_the_units_of_the_shared_layer_and_only_them() {
    let (_r, l, h) = ready();
    run(&h, &l, Some(answers()), &mut Never, &mut quiet()).unwrap();
    merge_factory(&l);
    h.calls.borrow_mut().clear();

    let out = run(&h, &l, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(out, Outcome::Done);
    assert_eq!(h.count(GATEWAY_RESTART), 1);
    assert_eq!(h.count(LOOP_RESTART), 1, "the loop reads the layer too");
    assert_eq!(
        h.count("systemctl try-restart"),
        2,
        "{:#?}",
        h.calls.borrow()
    );
}

#[test]
fn no_new_key_no_restart() {
    let (_r, l, h) = ready();
    run(&h, &l, Some(answers()), &mut Never, &mut quiet()).unwrap();
    h.calls.borrow_mut().clear();
    run(&h, &l, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(h.count("systemctl try-restart"), 0);
}

#[test]
fn a_secret_the_gateway_does_not_read_restarts_only_the_loop() {
    let (_r, l, h) = ready();
    run(&h, &l, Some(answers()), &mut Never, &mut quiet()).unwrap();
    h.answer(
        "systemd-creds decrypt",
        0,
        &SECRETS.replace("INDUSTRY_GITHUB_APP_KEY=a\n", ""),
    );
    h.calls.borrow_mut().clear();
    let mut p = Script::default();
    p.hidden.push_back("a-token".to_owned());
    run(&h, &l, None, &mut p, &mut quiet()).unwrap();
    assert!(h.ran("systemd-creds encrypt"), "the app key was written");
    assert_eq!(h.count(GATEWAY_RESTART), 0);
    assert_eq!(
        h.count(LOOP_RESTART),
        1,
        "the loop reads the App's key, given once at its start"
    );
    assert_eq!(h.count("systemctl try-restart"), 1);

    h.calls.borrow_mut().clear();
    run(&h, &l, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(h.count("systemctl try-restart"), 0, "once is enough");
}

#[test]
fn a_key_written_while_waiting_restarts_the_gateway_when_init_finishes() {
    let (_r, l, h) = ready();
    run(&h, &l, Some(answers()), &mut Never, &mut quiet()).unwrap();
    merge_factory(&l);
    // A pool's token is missing: a restart now would stop a gateway that runs.
    h.answer(
        "systemd-creds decrypt",
        0,
        &SECRETS.replace("INDUSTRY_MODEL_TOKEN_MAIN=b\n", ""),
    );
    h.calls.borrow_mut().clear();
    let out = run(&h, &l, None, &mut Never, &mut quiet()).unwrap();
    assert!(matches!(out, Outcome::Waiting(_)), "{out:?}");
    assert!(h.ran("systemd-creds encrypt"));
    assert_eq!(h.count(GATEWAY_RESTART), 0);

    // The next run writes nothing new: the key is already there.
    let keys =
        format!("{SECRETS}INDUSTRY_GATEWAY_KEY_ACME_SITE=0123456789abcdef0123456789abcdef9999\n");
    h.answer("systemd-creds decrypt", 0, &keys);
    h.calls.borrow_mut().clear();
    let out = run(&h, &l, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(out, Outcome::Done);
    assert!(!h.ran("systemd-creds encrypt"));
    assert_eq!(h.count(GATEWAY_RESTART), 1);

    h.calls.borrow_mut().clear();
    run(&h, &l, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(h.count(GATEWAY_RESTART), 0, "once is enough");
}

#[test]
fn preflight_problem_stops_before_any_step() {
    let (_r, l, h) = ready();
    h.answer("uname -r", 0, "6.8.0-31-generic\n");
    h.answer("sh -c snap list lxd", 0, "lxd 5.21\n");
    match run(&h, &l, Some(answers()), &mut Never, &mut quiet()) {
        Err(Stop::Settings(e)) => {
            assert!(
                e.contains("6.12") && e.contains("LXD"),
                "every problem: {e}"
            )
        }
        other => panic!("{other:?}"),
    }
    assert!(!h.ran("useradd") && !h.ran("apt-get") && !h.ran("incus admin"));
    assert!(!l.units().exists(), "no unit written");
}

#[test]
fn waiting_does_not_start_units() {
    let (_r, l, h) = ready();
    h.answer("systemd-creds decrypt", 0, "");
    h.answer("systemctl is-enabled", 1, "");
    let out = run(&h, &l, Some(answers()), &mut Never, &mut quiet()).unwrap();
    match out {
        Outcome::Waiting(needs) => assert_eq!(needs.secrets.len(), 3),
        other => panic!("{other:?}"),
    }
    assert!(!h.ran("systemctl enable"));
    assert!(
        l.units().join("industry-loop.service").exists(),
        "written, not started"
    );
}

#[test]
fn units_start_once_the_secrets_are_there() {
    let (_r, l, h) = ready();
    h.answer("sh -c systemctl is-enabled", 1, "");
    let mut p = Script::default();
    run(&h, &l, Some(answers()), &mut p, &mut quiet()).unwrap();
    for u in [
        "industry-gateway.service",
        "industry-loop.service",
        "industry-pull.timer",
        "industry-disk.timer",
    ] {
        assert!(h.ran(&format!("systemctl enable --now {u}")), "{u}");
    }
}

#[test]
fn done_prints_create_lines_for_missing_factories() {
    let (_r, l, h) = ready();
    h.answer("incus query /1.0/instances/acme-web/state", 1, "");
    let mut said = Vec::new();
    run(&h, &l, Some(answers()), &mut Never, &mut |s: &str| {
        said.push(s.to_owned())
    })
    .unwrap();
    assert!(
        said.iter()
            .any(|s| s == "next: sudo industry factory create acme-web"),
        "{said:#?}"
    );
}

/// The storage, in init's words at b76a24f5: done already on a host that
/// has its pool, made where it has none, and failed in front of the reason.
#[test]
fn the_storage_says_and_fails_in_init_s_words() {
    let said_of = |h: &Host, l: &Layout| {
        let mut said = Vec::new();
        let done = run(h, l, Some(answers()), &mut Never, &mut |s: &str| {
            said.push(s.to_owned())
        });
        (done, said)
    };
    let (_r, l, h) = ready();
    let (_, said) = said_of(&h, &l);
    assert!(
        said.contains(&"Incus storage: already done".to_owned()),
        "{said:#?}"
    );
    let (_r, l, h) = ready();
    h.answer_containing("storage show default", 1, "");
    let (_, said) = said_of(&h, &l);
    assert!(said.contains(&"Incus storage".to_owned()), "{said:#?}");
    let (_r, l, h) = ready();
    h.answer_containing("storage show default", 1, "");
    h.answer_containing("admin init", 1, "");
    match said_of(&h, &l).0 {
        Err(Stop::Failed(e)) => assert_eq!(e, "Incus storage: exit 1: failed"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn no_answers_and_no_one_to_ask_stops() {
    let (_r, l, h) = ready();
    match run(&h, &l, None, &mut Never, &mut quiet()) {
        Err(Stop::Settings(e)) => assert!(e.contains("settings"), "{e}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn asked_answers_are_kept() {
    let (_r, l, h) = ready();
    let mut p = Script::default();
    p.lines
        .extend(["git@github.com:acme/settings.git".into(), String::new()]);
    run(&h, &l, None, &mut p, &mut quiet()).unwrap();
    let kept = provision::layout::answers::load(&l).unwrap().unwrap();
    assert_eq!(kept, answers());
}

#[test]
fn check_collects_every_failure() {
    let (_r, l, h) = ready();
    h.answer(
        "systemctl is-active --quiet industry-gateway.service",
        3,
        "",
    );
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    h.answer("incus exec industry-check -- sh -c", 1, "");
    let s = settings::load(&l.settings()).unwrap();
    let e = check::run(&h, &l, &s, &mut quiet()).unwrap_err();
    assert!(e.len() >= 3, "{e:#?}");
    assert!(
        h.ran("incus delete --force industry-check"),
        "the probe is removed"
    );
}

#[test]
fn check_probes_github_and_the_gateway_from_a_container() {
    let (_r, l, h) = ready();
    let s = settings::load(&l.settings()).unwrap();
    check::run(&h, &l, &s, &mut quiet()).unwrap();
    let calls = h.calls.borrow().join("\n");
    assert!(calls.contains("https://github.com"), "{calls}");
    assert!(calls.contains("nc -z -w 3 192.0.2.1 8480"), "{calls}");
    drop(calls);
}

/// The fake host, with the probe's launch answered by `launch`: a launch
/// that cannot spawn, or one that exits with a message.
struct Launch<'a> {
    host: &'a Host,
    launch: fn() -> io::Result<Output>,
}

impl Runner for Launch<'_> {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.host.ask(program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.run_last_error(program, args, &[])
    }

    fn run_last_error(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        if program == "incus" && args.first().is_some_and(|a| a == "launch") {
            self.host
                .calls
                .borrow_mut()
                .push(format!("{program} {}", args.join(" ")));
            return (self.launch)();
        }
        self.host.run_last_error(program, args, env)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        self.host.input(program, args, stdin)
    }

    fn github_api(&self) -> String {
        self.host.github_api()
    }
}

impl industry_host::HostRunner for Launch<'_> {}

/// The check's failures with no probe container and a launch answered by
/// `launch`.
fn no_probe(launch: fn() -> io::Result<Output>) -> (Vec<String>, Host) {
    let (_r, l, h) = ready();
    h.answer("incus info industry-check", 1, "");
    h.answer("incus exec industry-check", 1, "");
    let s = settings::load(&l.settings()).unwrap();
    let e = check::run(&Launch { host: &h, launch }, &l, &s, &mut quiet()).unwrap_err();
    (e, h)
}

fn no_reach_line(failed: &[String]) {
    assert!(
        !failed.iter().any(|f| f.contains("cannot reach")),
        "no probe ran, so nothing is said of the network: {failed:#?}"
    );
}

#[test]
fn check_says_why_the_probe_cannot_launch() {
    let (failed, h) = no_probe(|| {
        Ok(Output {
            status: Some(1),
            stdout: Vec::new(),
            stderr: "Error: Failed instance creation: no storage pool".to_owned(),
        })
    });
    let launch: Vec<&String> = failed
        .iter()
        .filter(|f| f.contains("cannot start a container"))
        .collect();
    assert_eq!(
        launch,
        [
            "cannot start a container from images:alpine/3.22 on the bridge: exit 1: \
          Error: Failed instance creation: no storage pool"
        ],
        "{failed:#?}"
    );
    no_reach_line(&failed);
    assert!(!h.ran("incus exec industry-check"), "no probe to run in");
    assert!(
        h.ran("incus delete --force industry-check"),
        "the probe is still removed"
    );
}

#[test]
fn check_says_incus_cannot_run_for_the_probe() {
    let (failed, h) = no_probe(|| {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "incus: No such file or directory",
        ))
    });
    let launch: Vec<&String> = failed
        .iter()
        .filter(|f| f.contains("cannot start a container"))
        .collect();
    assert_eq!(
        launch,
        [
            "cannot start a container from images:alpine/3.22 on the bridge: \
          incus: No such file or directory"
        ],
        "{failed:#?}"
    );
    no_reach_line(&failed);
    assert!(!h.ran("incus exec industry-check"), "no probe to run in");
}

#[test]
fn check_with_a_launched_probe_still_says_github_is_out_of_reach() {
    let (_r, l, h) = ready();
    h.answer("incus info industry-check", 1, "");
    h.answer("incus exec industry-check -- sh -c", 1, "");
    let s = settings::load(&l.settings()).unwrap();
    let e = check::run(&h, &l, &s, &mut quiet()).unwrap_err();
    assert!(h.ran("incus launch images:alpine/3.22 industry-check"));
    assert_eq!(
        e,
        vec!["a container on the bridge cannot reach https://github.com".to_owned()],
    );
}

/// The example's settings with `[millwright]` over acme-web, and its unit
/// written for `factories`.
fn with_millwright(l: &Layout, factories: &[&str]) -> settings::Settings {
    let mut s = settings::load(&l.settings()).unwrap();
    let decides = settings::Decides {
        repo: "acme/web".to_owned(),
        control: 1,
        allowed: Vec::new(),
    };
    s.millwright = Some(settings::Millwright {
        model: "small-model".to_owned(),
        pool: "main".to_owned(),
        tickets: PathBuf::from("tickets"),
        factories: [("acme-web".to_owned(), decides)].into(),
    });
    let written: Vec<String> = factories.iter().map(|f| (*f).to_owned()).collect();
    industry_host::machine::write_units(l, &l.settings(), Some(&written)).unwrap();
    s
}

#[test]
fn check_passes_a_millwright_unit_that_matches_the_settings() {
    let (_r, l, h) = ready();
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        0,
        "success\n",
    );
    let s = with_millwright(&l, &["acme-web"]);
    check::run(&h, &l, &s, &mut quiet()).unwrap();
}

#[test]
fn check_reports_a_millwright_unit_without_a_factory_layer_line() {
    // The lines stay for this release (the previous release's check wants
    // them), so the check wants them too and never calls them stale.
    let (_r, l, h) = ready();
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        0,
        "success\n",
    );
    let s = with_millwright(&l, &["acme-web"]);
    let path = l.units().join("industry-millwright.service");
    let have = std::fs::read_to_string(&path).unwrap();
    assert!(
        have.contains("LoadCredentialEncrypted=acme-web.env\n"),
        "{have}"
    );
    std::fs::write(
        &path,
        have.replace("LoadCredentialEncrypted=acme-web.env\n", ""),
    )
    .unwrap();
    let e = check::run(&h, &l, &s, &mut quiet()).unwrap_err();
    assert!(
        e.iter()
            .any(|x| x.contains("lacks LoadCredentialEncrypted=acme-web.env")),
        "{e:#?}"
    );
}

#[test]
fn check_fails_when_millwrights_last_run_failed_under_an_active_timer() {
    let (_r, l, h) = ready();
    h.answer(
        "systemctl is-active --quiet industry-millwright.timer",
        0,
        "",
    );
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        0,
        "exit-code\n",
    );
    let s = with_millwright(&l, &["acme-web"]);
    let e = check::doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e.len(), 1, "{e:#?}");
    assert!(e[0].contains("last run failed: exit-code"), "{e:#?}");
}

#[test]
fn the_check_init_and_upgrade_end_with_says_millwrights_failed_last_run() {
    let (_r, l, h) = ready();
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        0,
        "exit-code\n",
    );
    let s = with_millwright(&l, &["acme-web"]);
    let mut said = Vec::new();
    check::run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
    assert!(
        said.iter()
            .any(|x| x.contains("last run failed: exit-code")),
        "{said:#?}"
    );
}

#[test]
fn doctor_fails_when_millwrights_last_result_cannot_be_read() {
    let (_r, l, h) = ready();
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        1,
        "",
    );
    let s = with_millwright(&l, &["acme-web"]);
    let e = check::doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert!(
        e.iter().any(|x| x.contains("cannot read the last result")),
        "{e:#?}"
    );
    check::run(&h, &l, &s, &mut quiet()).unwrap();
}

#[test]
fn units_only_reads_the_units_only_when_one_changed() {
    let (_r, l, h) = ready();
    save(&l, &answers()).unwrap();
    assert!(units_only(&h, &l, &mut quiet()).unwrap());
    assert_eq!(h.count("systemctl daemon-reload"), 1);
    assert!(!units_only(&h, &l, &mut quiet()).unwrap());
    assert_eq!(h.count("systemctl daemon-reload"), 1, "nothing changed");
}

#[test]
fn a_program_the_release_leaves_out_is_taken_away_with_its_prev() {
    let r = root();
    let l = Layout::under(&r);
    std::fs::create_dir_all(l.bin()).unwrap();
    for p in ["industry", "industry-concierge", "industry-concierge.prev"] {
        std::fs::write(l.bin().join(p), "x").unwrap();
    }
    let mut said = Vec::new();
    take_away_left_behind(&l, &["industry", "industry-concierge"], &mut |m| {
        said.push(m.to_owned())
    });
    assert!(l.bin().join("industry-concierge").is_file(), "it is listed");
    assert!(said.is_empty(), "{said:?}");
    take_away_left_behind(&l, &["industry"], &mut |m| said.push(m.to_owned()));
    assert!(!l.bin().join("industry-concierge").exists());
    assert!(!l.bin().join("industry-concierge.prev").exists());
    assert!(l.bin().join("industry").is_file(), "only the one left out");
    assert_eq!(said.len(), 2, "{said:?}");
    take_away_left_behind(&l, &["industry"], &mut |m| said.push(m.to_owned()));
    assert_eq!(said.len(), 2, "nothing there is nothing said: {said:?}");
}

#[test]
fn units_only_takes_away_the_program_left_out_with_its_prev() {
    let (_r, l, h) = ready();
    save(&l, &answers()).unwrap();
    std::fs::create_dir_all(l.bin()).unwrap();
    std::fs::write(l.bin().join("industry-concierge"), "x").unwrap();
    std::fs::write(l.bin().join("industry-concierge.prev"), "x").unwrap();
    let mut said = Vec::new();
    units_only(&h, &l, &mut |m| said.push(m.to_owned())).unwrap();
    let listed = industry_host::release::host_programs().unwrap();
    assert!(
        !listed.contains(&"industry-concierge"),
        "this release carries no concierge program"
    );
    assert!(!l.bin().join("industry-concierge").exists());
    assert!(!l.bin().join("industry-concierge.prev").exists());
    assert!(
        said.iter()
            .any(|m| m.contains("/industry-concierge: taken away")),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|m| m.contains("/industry-concierge.prev: taken away")),
        "{said:?}"
    );
}

#[test]
fn a_left_behind_program_that_cannot_be_taken_away_is_said() {
    let (_r, l, h) = ready();
    save(&l, &answers()).unwrap();
    std::fs::create_dir_all(l.bin()).unwrap();
    // Something else sits where the program was: the removal fails, and
    // the run says it rather than pass it by.
    std::fs::create_dir(l.bin().join("industry-concierge")).unwrap();
    let mut said = Vec::new();
    units_only(&h, &l, &mut |m| said.push(m.to_owned())).unwrap();
    assert!(l.bin().join("industry-concierge").is_dir(), "still there");
    assert!(
        said.iter()
            .any(|m| m.contains("bin/industry-concierge:") && !m.contains("taken away")),
        "the failed removal was not said: {said:?}"
    );
}

#[test]
fn units_only_writes_nothing_from_settings_that_do_not_load() {
    let (_r, l, h) = ready();
    save(&l, &answers()).unwrap();
    std::fs::write(l.settings().join("industry.toml"), "not = [toml").unwrap();
    assert!(matches!(
        units_only(&h, &l, &mut quiet()),
        Err(Stop::Settings(_))
    ));
    assert!(!l.units().join("industry-pull.service").exists());
    assert!(!h.ran("systemctl daemon-reload"));
}

#[test]
fn elevate_loads_the_factory_layer() {
    let l = Layout::system();
    let a = elevate(&l, &l.settings(), &["create".into(), "acme-web".into()]);
    let line = a.join(" ");
    assert!(
        line.starts_with("--pipe --wait --collect --quiet --uid=industry"),
        "{line}"
    );
    assert!(line.contains("-p SupplementaryGroups=incus-admin"));
    assert!(line.contains("-p LoadCredentialEncrypted=industry.env"));
    assert!(line.contains("-p LoadCredentialEncrypted=acme-web.env"));
    assert!(
        line.ends_with(
            "-- /usr/local/bin/industry factory create acme-web --repo /var/lib/industry/settings"
        ),
        "{line}"
    );
}

#[test]
fn elevate_workshop_loads_millwrights_layer_when_there() {
    let l = Layout::system();
    let line = elevate_workshop(&l, &l.settings(), true).join(" ");
    assert!(
        line.starts_with("--pipe --wait --collect --quiet --uid=root -p"),
        "the gate's sudoers rule and key are root's: {line}"
    );
    assert!(line.contains("-p LoadCredentialEncrypted=industry.env"));
    assert!(line.contains("-p LoadCredentialEncrypted=millwright.env"));
    assert!(
        line.ends_with(
            "-- /usr/local/bin/industry workshop create --repo /var/lib/industry/settings"
        ),
        "{line}"
    );
    let without = elevate_workshop(&l, &l.settings(), false).join(" ");
    assert!(
        !without.contains("millwright.env"),
        "a layer that is not there would stop the unit: {without}"
    );
}

#[test]
fn elevate_wizard_runs_as_root_with_millwrights_layer_when_there() {
    let l = Layout::system();
    let line = elevate_wizard(&l, &l.settings(), true).join(" ");
    assert!(
        line.starts_with("--pipe --wait --collect --quiet --uid=root -p"),
        "Caddy's names are root's: {line}"
    );
    assert!(line.contains("-p LoadCredentialEncrypted=industry.env"));
    assert!(line.contains("-p LoadCredentialEncrypted=millwright.env"));
    assert!(
        line.ends_with(
            "-- /usr/local/bin/industry wizard create --repo /var/lib/industry/settings"
        ),
        "{line}"
    );
    assert!(
        !elevate_wizard(&l, &l.settings(), false)
            .join(" ")
            .contains("millwright.env")
    );
}

#[test]
fn elevate_obeya_runs_as_root_with_millwrights_layer_when_there() {
    let l = Layout::system();
    let line = elevate_obeya(&l, &l.settings(), true).join(" ");
    assert!(
        line.starts_with("--pipe --wait --collect --quiet --uid=root -p"),
        "Caddy's names are root's: {line}"
    );
    assert!(line.contains("-p LoadCredentialEncrypted=millwright.env"));
    assert!(
        line.ends_with("-- /usr/local/bin/industry obeya create --repo /var/lib/industry/settings"),
        "{line}"
    );
    assert!(
        !elevate_obeya(&l, &l.settings(), false)
            .join(" ")
            .contains("millwright.env")
    );
}

#[test]
fn dump_has_no_secret() {
    let r = root();
    let l = Layout::under(&r);
    save(&l, &answers()).unwrap();
    let text = std::fs::read_to_string(l.answers()).unwrap();
    assert_eq!(text, answers().to_toml());
    assert!(!text.contains("TOKEN") && !text.contains("KEY"));
}

#[test]
fn a_stopped_unit_is_started_again() {
    let (_r, l, h) = ready();
    h.answer(
        "sh -c systemctl is-enabled --quiet industry-loop.service && systemctl is-active",
        3,
        "",
    );
    run(&h, &l, Some(answers()), &mut Never, &mut quiet()).unwrap();
    assert!(h.ran("systemctl enable --now industry-loop.service"));
    assert!(
        !h.ran("systemctl enable --now industry-gateway.service"),
        "a running one is left"
    );
}

#[test]
fn the_lxd_check_asks_the_packages_not_the_path() {
    let (_r, l, h) = ready();
    run(&h, &l, Some(answers()), &mut Never, &mut quiet()).unwrap();
    let calls = h.calls.borrow();
    let lxd = calls.iter().find(|c| c.contains("lxd")).unwrap();
    assert!(
        !lxd.contains("command -v"),
        "Ubuntu's lxd-installer puts a wrapper there: {lxd}"
    );
    assert!(
        lxd.contains("snap list lxd") && lxd.contains("dpkg-query"),
        "{lxd}"
    );
    drop(calls);
}
