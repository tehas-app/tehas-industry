//! `industry init` as a whole, and its health check, against a fake host.

use crate::common;

use std::path::{Path, PathBuf};

use common::{Asked, Host, Script, Tehas, code_hosts, gateway};
use industry_host::Never;
use industry_host::creds::{elevate, elevate_annex, elevate_workshop};
use industry_host::init::{Outcome, Stop, run, take_away_left_behind, units_only};
use industry_host::{check_run, doctor};
use provision::layout::Layout;
use provision::layout::{Answers, save};
use provision::{
    Call, HostName, MachineName, Op, Presence, Reach, Refusal, Target, Times, refuses, times_out,
};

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
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&l.settings(), settings::adapter_cert_set);
    with_servers(&l.settings());
    let h = Host::default();
    h.answer("uname -r", 0, "6.18.0-1-amd64\n");
    h.answer("systemctl --version", 0, "systemd 257 (257.9)\n");
    h.answer("ip -j -4 addr", 0, "[]");
    h.answer("ip -j -4 route", 0, "[]");
    h.answer("sh -c snap list lxd", 1, "");
    h.answer("systemctl is-active --quiet docker", 1, "");
    h.answer("firewall-cmd --state", 1, "");
    h.answer("systemd-creds decrypt", 0, SECRETS);
    (r, l, h)
}

fn quiet() -> impl FnMut(&str) {
    |_: &str| {}
}

#[test]
fn init_twice_changes_nothing() {
    let (_r, l, h) = ready();
    let out = run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    assert_eq!(out, Outcome::Done);
    let first = h.calls.borrow().len();
    assert!(
        h.ran("systemctl daemon-reload"),
        "the first run wrote the units"
    );
    h.calls.borrow_mut().clear();
    let out = run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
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
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    merge_factory(&l);
    h.calls.borrow_mut().clear();

    let out = run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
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
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    h.calls.borrow_mut().clear();
    run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(h.count("systemctl try-restart"), 0);
}

#[test]
fn a_secret_the_gateway_does_not_read_restarts_only_the_loop() {
    let (_r, l, h) = ready();
    // The example names the adapter listener, and a gateway with one reads
    // the App's key; this law is about a gateway with none.
    common::without_adapter_listener(&l.settings());
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    h.answer(
        "systemd-creds decrypt",
        0,
        &SECRETS.replace("INDUSTRY_GITHUB_APP_KEY=a\n", ""),
    );
    h.calls.borrow_mut().clear();
    let mut p = Script::default();
    p.hidden.push_back("a-token".to_owned());
    run(&h, &l, None, None, &mut p, &mut quiet()).unwrap();
    assert!(h.ran("systemd-creds encrypt"), "the app key was written");
    assert_eq!(h.count(GATEWAY_RESTART), 0);
    assert_eq!(
        h.count(LOOP_RESTART),
        1,
        "the loop reads the App's key, given once at its start"
    );
    assert_eq!(h.count("systemctl try-restart"), 1);

    h.calls.borrow_mut().clear();
    run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(h.count("systemctl try-restart"), 0, "once is enough");
}

#[test]
fn a_key_written_while_waiting_restarts_the_gateway_when_init_finishes() {
    let (_r, l, h) = ready();
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    merge_factory(&l);
    // A pool's token is missing: a restart now would stop a gateway that runs.
    h.answer(
        "systemd-creds decrypt",
        0,
        &SECRETS.replace("INDUSTRY_MODEL_TOKEN_MAIN=b\n", ""),
    );
    h.calls.borrow_mut().clear();
    let out = run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert!(matches!(out, Outcome::Waiting(_)), "{out:?}");
    assert!(h.ran("systemd-creds encrypt"));
    assert_eq!(h.count(GATEWAY_RESTART), 0);

    // The next run writes nothing new: the key is already there.
    let keys =
        format!("{SECRETS}INDUSTRY_GATEWAY_KEY_ACME_SITE=0123456789abcdef0123456789abcdef9999\n");
    h.answer("systemd-creds decrypt", 0, &keys);
    h.calls.borrow_mut().clear();
    let out = run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(out, Outcome::Done);
    assert!(!h.ran("systemd-creds encrypt"));
    assert_eq!(h.count(GATEWAY_RESTART), 1);

    h.calls.borrow_mut().clear();
    run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(h.count(GATEWAY_RESTART), 0, "once is enough");
}

#[test]
fn preflight_problem_stops_before_any_step() {
    let (_r, l, h) = ready();
    h.answer("uname -r", 0, "6.8.0-31-generic\n");
    h.answer("sh -c snap list lxd", 0, "lxd 5.21\n");
    match run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()) {
        Err(Stop::Settings(e)) => {
            assert!(
                e.contains("6.12") && e.contains("LXD"),
                "every problem: {e}"
            )
        }
        other => panic!("{other:?}"),
    }
    assert!(!h.ran("useradd") && !h.ran("apt-get"));
    assert!(h.port().never(|c| matches!(c, Call::InitStorage)));
    assert!(!l.units().exists(), "no unit written");
}

#[test]
fn waiting_does_not_start_units() {
    let (_r, l, h) = ready();
    h.answer("systemd-creds decrypt", 0, "");
    h.answer("systemctl is-enabled", 1, "");
    let out = run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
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
    run(&h, &l, None, Some(answers()), &mut p, &mut quiet()).unwrap();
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
    let next = "next: sudo industry factory create acme-web".to_owned();
    let said_of = |h: &Host, l: &Layout| {
        let mut said = Vec::new();
        run(h, l, None, Some(answers()), &mut Never, &mut |s: &str| {
            said.push(s.to_owned())
        })
        .unwrap();
        said
    };
    let (_r, l, h) = ready();
    let said = said_of(&h, &l);
    assert!(said.contains(&next), "{said:#?}");
    // A machine that is there, running or not, has nothing next; nor has
    // one whose state does not read, which answered.
    let acme = Target::Factory(MachineName::new("acme-web").unwrap());
    for p in [Presence::Running, Presence::Stopped] {
        let (_r, l, h) = ready();
        h.port().machine(&acme, p);
        assert!(!said_of(&h, &l).contains(&next), "{p:?}");
    }
    let (_r, l, h) = ready();
    h.port().machine(&acme, Presence::Running).fail(
        Op::State,
        Times::Always,
        provision::odd(Op::State, "Frozen"),
    );
    assert!(!said_of(&h, &l).contains(&next));
    // One whose presence the host cannot tell is not said to be made
    // either: only the strict read's answer says a machine is not there.
    let (_r, l, h) = ready();
    h.port()
        .machine(&acme, Presence::Running)
        .fail(Op::State, Times::Always, times_out(Op::State));
    assert!(!said_of(&h, &l).contains(&next));
}

/// The storage, in init's words at b76a24f5: done already on a host that
/// has its pool, made where it has none, and failed in front of the reason.
#[test]
fn the_storage_says_and_fails_in_init_s_words() {
    let said_of = |h: &Host, l: &Layout| {
        let mut said = Vec::new();
        let done = run(h, l, None, Some(answers()), &mut Never, &mut |s: &str| {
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
    assert!(h.port().never(|c| matches!(c, Call::InitStorage)));
    let no_pool = || {
        let (r, l, h) = ready();
        h.incus(false, true);
        (r, l, h)
    };
    let (_r, l, h) = no_pool();
    let (_, said) = said_of(&h, &l);
    assert!(said.contains(&"Incus storage".to_owned()), "{said:#?}");
    assert!(h.port().calls().contains(&Call::InitStorage));
    // A pool the host cannot be asked about is made too.
    let (_r, l, h) = ready();
    h.port().fail(Op::Pool, Times::Always, times_out(Op::Pool));
    said_of(&h, &l).0.unwrap();
    assert!(h.port().calls().contains(&Call::InitStorage));
    let (_r, l, h) = no_pool();
    h.port()
        .fail(Op::InitStorage, Times::Always, times_out(Op::InitStorage));
    match said_of(&h, &l).0 {
        Err(Stop::Failed(e)) => assert_eq!(e, "Incus storage: incus: no answer in 25s"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn no_answers_and_no_one_to_ask_stops() {
    let (_r, l, h) = ready();
    match run(&h, &l, None, None, &mut Never, &mut quiet()) {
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
    run(&h, &l, None, None, &mut p, &mut quiet()).unwrap();
    let kept = provision::layout::load(&l).unwrap().unwrap();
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
    h.port().reachable(&[gateway()]);
    let s = settings::load(&l.settings()).unwrap();
    let e = check_run(&h, &l, &s, &mut quiet()).unwrap_err();
    assert!(e.len() >= 3, "{e:#?}");
}

/// Every origin of the shipped entry is asked, and no host beside them.
#[test]
fn check_asks_each_host_of_the_code_host_and_the_gateway_from_a_container() {
    let (_r, l, h) = ready();
    let s = settings::load(&l.settings()).unwrap();
    check_run(&h, &l, &s, &mut quiet()).unwrap();
    let calls = h.port().calls();
    let asked: Vec<&Vec<Reach>> = calls
        .iter()
        .filter_map(|c| match c {
            Call::Reach(targets) => Some(targets),
            _ => None,
        })
        .collect();
    let [targets] = asked.as_slice() else {
        panic!("one probe: {calls:?}");
    };
    let entry = provision::releases::vetted_entry().unwrap();
    let mut want: Vec<Reach> = entry
        .origins
        .iter()
        .map(|o| Reach::CodeHost(HostName::new(&o.host).unwrap()))
        .collect();
    want.push(gateway());
    assert!(want.len() > 2, "{want:?}");
    assert_eq!(**targets, want);
}

/// A probe that cannot be made is the check's failure, in the probe's own
/// words, and nothing is said of the network.
#[test]
fn check_says_why_the_probe_cannot_be_made() {
    let (_r, l, h) = ready();
    h.port()
        .fail(Op::Reach, Times::Always, refuses(Refusal::Invalid));
    let s = settings::load(&l.settings()).unwrap();
    let e = check_run(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e, ["refused"], "{e:#?}");
}

/// The host a credential rides to and the one git clones from fail the check
/// by name. The others serve files, and a firewall may close one: each is
/// said, and the check passes.
#[test]
fn check_names_each_host_of_the_code_host_that_is_out_of_reach() {
    let (needed, files) = code_hosts();
    let (_r, l, h) = ready();
    h.port()
        .reachable(&[files.clone(), vec![gateway()]].concat());
    let s = settings::load(&l.settings()).unwrap();
    let e = check_run(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(
        e,
        [
            "a container on the bridge cannot reach api.github.com",
            "a container on the bridge cannot reach github.com"
        ]
    );
    let (_r, l, h) = ready();
    h.port()
        .reachable(&[needed.clone(), files[1..].to_vec(), vec![gateway()]].concat());
    let mut said = Vec::new();
    check_run(&h, &l, &s, &mut |t: &str| said.push(t.to_owned())).unwrap();
    let of_hosts: Vec<&String> = said.iter().filter(|t| t.contains("cannot reach")).collect();
    assert_eq!(
        of_hosts,
        [
            "a container on the bridge cannot reach release-assets.githubusercontent.com: \
          the factories download no file from it"
        ]
    );
    let (_r, l, h) = ready();
    h.port().reachable(&[needed, files].concat());
    let e = check_run(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(
        e,
        vec!["a container on the bridge cannot reach the gateway at 192.0.2.1:8480".to_owned()],
    );
}

/// The example's settings with `[millwright]` over acme-web, and its unit
/// written for `factories`.
fn with_millwright(l: &Layout, factories: &[&str]) -> settings::Settings {
    let mut s = settings::load(&l.settings()).unwrap();
    let decides = settings::Decides {
        repo: "acme/web".to_owned(),
        allowed: Vec::new(),
    };
    s.millwright = Some(settings::Millwright {
        model: "small-model".to_owned(),
        pool: "main".to_owned(),
        tickets: PathBuf::from("tickets"),
        factories: [("acme-web".to_owned(), decides)].into(),
    });
    let written: Vec<String> = factories.iter().map(|f| (*f).to_owned()).collect();
    industry_host::write_units(l, &l.settings(), Some(&written)).unwrap();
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
    check_run(&h, &l, &s, &mut quiet()).unwrap();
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
    let e = check_run(&h, &l, &s, &mut quiet()).unwrap_err();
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
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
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
    check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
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
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert!(
        e.iter().any(|x| x.contains("cannot read the last result")),
        "{e:#?}"
    );
    check_run(&h, &l, &s, &mut quiet()).unwrap();
}

/// The line for the main server's token, which [`lacks_a_token`] leaves out.
const TOKEN_NOT_SET: &str = "INDUSTRY_MODEL_TOKEN_MAIN is not set: \
    printf '%s' \"$VALUE\" | sudo industry secrets set INDUSTRY_MODEL_TOKEN_MAIN";

/// A host like [`ready`] whose layer lacks the main server's token and holds
/// the App's key under its old spelling.
fn lacks_a_token() -> (testing::TestDir, Layout, Host) {
    let (r, l, h) = ready();
    let layer = "INDUSTRY_GITHUB_APP_KEY=value-of-the-app-key\n\
        INDUSTRY_MODEL_TOKEN_BACKUP=value-of-the-backup\n\
        INDUSTRY_GATEWAY_KEY_ACME_WEB=value-of-the-factory\n";
    h.answer("systemd-creds decrypt", 0, layer);
    (r, l, h)
}

#[test]
fn the_doctor_names_a_secret_not_set_with_its_command() {
    let (_r, l, h) = lacks_a_token();
    let s = settings::load(&l.settings()).unwrap();
    let mut said = Vec::new();
    let e = doctor(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap_err();
    assert_eq!(e, [TOKEN_NOT_SET]);
    said.extend(e);
    assert!(!said.iter().any(|x| x.contains("value-of")), "{said:#?}");
}

/// A failed check puts the old release back, and a host may have run well
/// without the secret: the upgrade says it. `init` waits before its check.
#[test]
fn the_check_an_upgrade_ends_with_says_a_missing_secret_and_passes() {
    let (_r, l, h) = lacks_a_token();
    let s = settings::load(&l.settings()).unwrap();
    let mut said = Vec::new();
    check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
    assert!(said.iter().any(|x| x == TOKEN_NOT_SET), "{said:#?}");
}

#[test]
fn the_doctor_tells_an_unreadable_layer_as_that() {
    let (_r, l, h) = ready();
    h.answer("systemd-creds decrypt", 1, "");
    let s = settings::load(&l.settings()).unwrap();
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e.len(), 3, "each layer once: {e:#?}");
    assert!(e[0].contains("cannot decrypt industry.env"), "{e:#?}");
}

/// Millwright's layer and that of a factory with no App of its own hold no
/// secret the doctor asks for by name. One that cannot be read is told all
/// the same, as the shared one is: the doctor fails and the check that init
/// ends with says it (#3112).
#[test]
fn the_doctor_tells_an_unreadable_layer_that_it_asks_nothing_of() {
    for layer in ["millwright.env", "acme-web.env"] {
        let (_r, l, h) = ready();
        let s = settings::load(&l.settings()).unwrap();
        doctor(&h, &l, &s, &mut quiet()).unwrap();
        let at = l.credstore().join(layer);
        let read = format!("systemd-creds decrypt {}", at.display());
        h.answer(&read, 1, "");
        let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
        assert_eq!(e.len(), 1, "{layer}: {e:#?}");
        let want = format!("cannot decrypt {layer}: ");
        assert!(e[0].starts_with(&want), "{layer}: {e:#?}");
        let mut said = Vec::new();
        check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
        assert!(said.contains(&e[0]), "{layer}: {said:#?}");
    }
}

/// Adds `text` at the end of `file` in the host's settings.
fn add(l: &Layout, file: &str, text: &str) {
    let at = l.settings().join(file);
    let had = std::fs::read_to_string(&at).unwrap();
    std::fs::write(&at, format!("{had}\n{text}")).unwrap();
}

const WAREHOUSE: &str = "[archive]\ndir = \"/var/lib/industry/archive\"\n\n\
    [warehouse]\nurl = \"http://192.0.2.1:7480\"\n";
const ARCHIVE_KEY_NOT_SET: &str = "INDUSTRY_WAREHOUSE_ARCHIVE_KEY is not set: \
    printf '%s' \"$VALUE\" | sudo industry secrets set INDUSTRY_WAREHOUSE_ARCHIVE_KEY";
const OWN_APP: &str = "[adapter]\napp_id = 77\nslug = \"acme-web-app\"\n";

/// The archive job reads the key and stops without it; the gateway does not
/// read it, so its own list does not ask for it (#3112).
#[test]
fn the_doctor_names_the_warehouses_key_when_it_is_not_set() {
    let (_r, l, h) = ready();
    add(&l, "industry.toml", WAREHOUSE);
    let s = settings::load(&l.settings()).unwrap();
    assert!(settings::secrets::unset(&s, |n| SECRETS.contains(n)).is_empty());
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e, [ARCHIVE_KEY_NOT_SET]);
    let mut said = Vec::new();
    check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
    assert!(said.iter().any(|x| x == ARCHIVE_KEY_NOT_SET), "{said:#?}");

    let held = format!("{SECRETS}INDUSTRY_WAREHOUSE_ARCHIVE_KEY=d\n");
    h.answer("systemd-creds decrypt", 0, &held);
    doctor(&h, &l, &s, &mut quiet()).unwrap();
}

/// The key of a factory's own App is in the factory's layer, and the shared
/// one does not stand in for it (#3112).
#[test]
fn the_doctor_names_a_factorys_own_app_key_when_its_layer_lacks_it() {
    let (_r, l, h) = ready();
    add(&l, "factories/acme-web/factory.toml", OWN_APP);
    let s = settings::load(&l.settings()).unwrap();
    assert!(settings::secrets::unset(&s, |n| SECRETS.contains(n)).is_empty());
    let own = l.credstore().join("acme-web.env");
    let own = format!("systemd-creds decrypt {}", own.display());
    h.answer(&own, 0, "OTHER=value-of-another\n");
    let shared = format!("{SECRETS}INDUSTRY_FACTORY_APP_KEY=value-of-the-shared\n");
    h.answer("systemd-creds decrypt", 0, &shared);
    let not_set = settings::factory_app_key("", "acme-web").unwrap_err();
    assert!(not_set.contains("INDUSTRY_FACTORY_APP_KEY --factory acme-web"));
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e, [not_set.as_str()]);
    let mut said = Vec::new();
    check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
    assert!(said.contains(&not_set), "{said:#?}");
    assert!(!said.iter().any(|x| x.contains("value-of")), "{said:#?}");

    h.answer(&own, 0, "INDUSTRY_FACTORY_APP_KEY=value-of-its-own\n");
    doctor(&h, &l, &s, &mut quiet()).unwrap();
}

/// A factory's layer that cannot be read is told as that, and a shared one
/// that cannot be read does not hide what a factory's lacks.
#[test]
fn the_doctor_tells_each_unreadable_layer_as_that() {
    let (_r, l, h) = ready();
    add(&l, "factories/acme-web/factory.toml", OWN_APP);
    let s = settings::load(&l.settings()).unwrap();
    let own = l.credstore().join("acme-web.env");
    let own = format!("systemd-creds decrypt {}", own.display());
    h.answer(&own, 1, "");
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e.len(), 1, "{e:#?}");
    assert!(e[0].contains("cannot decrypt acme-web.env"), "{e:#?}");

    h.answer(&own, 0, "");
    h.answer("systemd-creds decrypt", 1, "");
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e.len(), 3, "{e:#?}");
    assert!(e[0].contains("cannot decrypt industry.env"), "{e:#?}");
    assert!(e[1].contains("cannot decrypt millwright.env"), "{e:#?}");
    assert!(e[2].contains("INDUSTRY_FACTORY_APP_KEY"), "{e:#?}");
}

/// A line that may be a value with no name is told by its layer and number,
/// in a factory's layer as in the shared one, and fails nothing (#3112).
#[test]
fn the_doctor_says_a_line_that_may_have_no_name_and_passes() {
    let (_r, l, h) = ready();
    let s = settings::load(&l.settings()).unwrap();
    let shared = format!("{SECRETS}c2VjcmV0XZhbHVl=\n");
    h.answer("systemd-creds decrypt", 0, &shared);
    let own = l.credstore().join("acme-web.env");
    let own = format!("systemd-creds decrypt {}", own.display());
    h.answer(&own, 0, "c2VjcmV0XZhbHVl==\nTEHAS_X=\n");
    let mut said = Vec::new();
    doctor(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
    for at in [
        "note: industry.env: line 5: has nothing after its name's = but more = or what begins \
         with = or #,",
        "note: acme-web.env: line 1: has nothing after its name's = but more = or what begins \
         with = or #,",
    ] {
        let told = said.iter().filter(|x| x.starts_with(at)).count();
        assert_eq!(told, 1, "{at}: {said:#?}");
    }
    assert!(!said.iter().any(|x| x.contains("c2Vj")), "{said:#?}");
    assert!(!said.iter().any(|x| x.contains("acme-web.env: line 2")));
}

/// The doctor names a key no developer uses, but never what stands before
/// the `=` of a line told by its number alone, refused or one that may be a
/// value with no name: it may be a part of a value.
#[test]
fn doctor_names_no_refused_line_of_the_secrets_as_a_key() {
    let (_r, l, h) = ready();
    let s = with_millwright(&l, &["acme-web"]);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!(
            "{SECRETS}INDUSTRY_GATEWAY_KEY_DEV_OLD=a\nINDUSTRY_GATEWAY_KEY_DEV_c2VjcmV0=x$y\n\
             INDUSTRY_GATEWAY_KEY_DEV_bmFtZWxlc3M=\n"
        ),
    );
    let mut said = Vec::new();
    let _ = check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned()));
    assert!(
        said.iter()
            .any(|x| x.starts_with("INDUSTRY_GATEWAY_KEY_DEV_OLD is a key no developer")),
        "{said:#?}"
    );
    assert!(!said.iter().any(|x| x.contains("c2VjcmV0")), "{said:#?}");
    assert!(!said.iter().any(|x| x.contains("bmFtZWxlc3M")), "{said:#?}");
}

/// Who runs the workshop's unit is not what the check asks: `doctor` reads
/// the host's units and the container's files, and never a unit's User=
/// line. The workshop's unit starts as root and becomes the workshop's user
/// itself, naming no User=; the check moves neither way.
#[test]
fn doctor_asks_nothing_of_who_runs_the_workshop_unit() {
    let (_r, l, h) = ready();
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        0,
        "success",
    );
    let s = with_millwright(&l, &["acme-web"]);
    doctor(&h, &l, &s, &mut quiet()).unwrap();
    for c in h.calls.borrow().iter() {
        assert!(
            !c.contains("industry-workshop.service"),
            "the doctor read the workshop's unit: {c}"
        );
        assert!(!c.contains("User="), "the doctor read a User= line: {c}");
    }
}

#[test]
fn units_only_reads_the_units_only_when_one_changed() {
    let (_r, l, h) = ready();
    save(&l, &answers()).unwrap();
    assert!(units_only(&h, &l, None, &mut quiet()).unwrap());
    assert_eq!(h.count("systemctl daemon-reload"), 1);
    assert!(!units_only(&h, &l, None, &mut quiet()).unwrap());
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
    units_only(&h, &l, None, &mut |m| said.push(m.to_owned())).unwrap();
    let listed = industry_host::host_programs().unwrap();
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

/// A host upgraded from 2.0 holds the ticket wizard's program, which 2.1
/// carries no more (#2745): the next `init --units-only` takes it away.
#[test]
fn units_only_takes_away_the_2_0_wizard_program() {
    let (_r, l, h) = ready();
    save(&l, &answers()).unwrap();
    std::fs::create_dir_all(l.bin()).unwrap();
    std::fs::write(l.bin().join("industry-wizard"), "x").unwrap();
    let mut said = Vec::new();
    units_only(&h, &l, None, &mut |m| said.push(m.to_owned())).unwrap();
    assert!(
        !industry_host::host_programs()
            .unwrap()
            .contains(&"industry-wizard")
    );
    assert!(!l.bin().join("industry-wizard").exists());
    assert!(
        said.iter()
            .any(|m| m.contains("/industry-wizard: taken away")),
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
    units_only(&h, &l, None, &mut |m| said.push(m.to_owned())).unwrap();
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
        units_only(&h, &l, None, &mut quiet()),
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
            "industry-elevated /usr/local/bin/industry factory create acme-web --repo /var/lib/industry/settings"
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
            "industry-elevated /usr/local/bin/industry workshop create --repo /var/lib/industry/settings"
        ),
        "{line}"
    );
    let without = elevate_workshop(&l, &l.settings(), false).join(" ");
    assert!(
        !without.contains("millwright.env"),
        "a layer that is not there would stop the unit: {without}"
    );
}

/// `annex apply` on a host runs as root with millwright's layer when it is
/// there, as `workshop create` does: Caddy's names are root's, and Obeya
/// shares millwright's gateway key. The name the person gave, or none, is
/// passed on as given.
#[test]
fn elevate_annex_runs_as_root_with_millwrights_layer_when_there() {
    let l = Layout::system();
    let line = elevate_annex(&l, &l.settings(), true, Some("obeya")).join(" ");
    assert!(
        line.starts_with("--pipe --wait --collect --quiet --uid=root -p"),
        "Caddy's names are root's: {line}"
    );
    assert!(line.contains("-p LoadCredentialEncrypted=millwright.env"));
    assert!(
        line.ends_with(
            "industry-elevated /usr/local/bin/industry annex apply obeya --repo /var/lib/industry/settings"
        ),
        "{line}"
    );
    let every = elevate_annex(&l, &l.settings(), false, None).join(" ");
    assert!(
        every.ends_with("industry-elevated /usr/local/bin/industry annex apply --repo /var/lib/industry/settings"),
        "{every}"
    );
    assert!(!every.contains("millwright.env"), "{every}");
}

/// The unit must not take a stop for a clean end: systemd counts a command
/// ended by SIGTERM or a like signal as a clean end and reports it as exit
/// 0, so the elevated line runs its command under a supervisor that reports
/// such an end as stopped instead (tehas-app/tehas-industry#2942).
#[test]
fn elevate_runs_the_command_under_a_stop_supervisor() {
    let l = Layout::system();
    let line = elevate(&l, &l.settings(), &["upgrade".into(), "acme-web".into()]).join(" ");
    assert!(line.contains("-- /bin/sh -c"), "{line}");
    assert!(
        line.contains("trap 'exit 143' HUP INT PIPE TERM"),
        "a stop signal must end the run as stopped: {line}"
    );
    assert!(
        line.contains("\"$@\""),
        "the command stays quoted as given: {line}"
    );
    assert!(
        line.contains("industry-elevated /usr/local/bin/industry factory upgrade acme-web --repo"),
        "the command runs guarded, not replaced: {line}"
    );
}

/// The end of an elevated run, read from the code its client gave: only
/// the stopped code is stopped. A normal success and every failure code
/// say what they said before: the run ended on its own with that code.
#[test]
fn a_stopped_run_is_told_apart_from_its_exit_codes() {
    use industry_host::creds::{End, end};
    assert!(
        matches!(end(Some(0)), End::Code(0)),
        "the done path stays done"
    );
    assert!(matches!(end(Some(1)), End::Code(1)));
    assert!(
        matches!(end(Some(78)), End::Code(78)),
        "a setting's refusal is its own"
    );
    assert!(matches!(end(Some(143)), End::Stopped));
    assert!(
        matches!(end(None), End::Stopped),
        "a client ended by a signal is a stopped run"
    );
}

/// A stopped factory upgrade says the factory stays drained and names the
/// command that finishes it; other factory ops name theirs. A stopped root
/// command names its own.
#[test]
fn a_stopped_run_says_it_was_stopped_and_how_to_continue() {
    use industry_host::creds::{stopped_factory, stopped_host};
    assert_eq!(
        stopped_factory(&["upgrade".into(), "acme-web".into()]),
        "the run was stopped by a termination signal: the factory stays drained; \
         run sudo industry factory upgrade acme-web again"
    );
    let drain = stopped_factory(&["drain".into(), "acme-web".into()]);
    assert_eq!(
        drain,
        "the run was stopped by a termination signal: run sudo industry factory drain acme-web again"
    );
    assert!(
        !drain.contains("drained"),
        "only an upgrade leaves a drained factory: {drain}"
    );
    assert_eq!(
        stopped_host("workshop create"),
        "the run was stopped by a termination signal: run sudo industry workshop create again"
    );
    let tagged = stopped_factory(&[
        "upgrade".into(),
        "acme".into(),
        "--tag".into(),
        "v9.0.0".into(),
    ]);
    assert_eq!(
        tagged,
        "the run was stopped by a termination signal: the factory stays drained; \
         run sudo industry factory upgrade acme --tag v9.0.0 again",
        "the hint names the whole command the person ran, flags and all: {tagged}"
    );
}

/// The guarded line keeps the option terminator before the guard: without
/// it, words of the unit could be taken for the guarded command, and the
/// guard would guard the wrong thing (tehas-app/tehas-industry#2942).
#[test]
fn the_guarded_line_keeps_its_option_terminator() {
    let l = Layout::system();
    let factory = elevate(&l, &l.settings(), &["upgrade".into(), "acme-web".into()]).join(" ");
    assert!(
        factory.contains("-- /bin/sh -c"),
        "the terminator sits before the guard: {factory}"
    );
    let workshop = elevate_workshop(&l, &l.settings(), false).join(" ");
    assert!(
        workshop.contains("-- /bin/sh -c"),
        "the root line keeps it too: {workshop}"
    );
    let annex = elevate_annex(&l, &l.settings(), true, Some("obeya")).join(" ");
    assert!(
        annex.contains("-- /bin/sh -c"),
        "as does the annex line: {annex}"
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
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    assert!(h.ran("systemctl enable --now industry-loop.service"));
    assert!(
        !h.ran("systemctl enable --now industry-gateway.service"),
        "a running one is left"
    );
}

#[test]
fn the_lxd_check_asks_the_packages_not_the_path() {
    let (_r, l, h) = ready();
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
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

/// The checkout of `l` with `industry.toml` moved out of it, to a file of
/// the test's folder `r`, and a link to it in its place: a file root may
/// read and the industry user may not, as root would meet it.
fn linked_out(r: &Path, l: &Layout) {
    let toml = l.settings().join("industry.toml");
    let outside = r.join("elsewhere.toml");
    std::fs::rename(&toml, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &toml).unwrap();
}

/// No copy of the settings is left in root's folder once a load is done.
fn no_copy_left(l: &Layout) {
    let left: Vec<_> = std::fs::read_dir(l.upgrade())
        .map(|it| it.map(|e| e.unwrap().file_name()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
}

/// Run as root, `--units-only`, which runs after every pull and at the end
/// of every upgrade, loads the settings from a copy of root's own: a link
/// in the checkout is refused with its path, and nothing is written from
/// the file it names. The host is in a folder of the test's, whose owner
/// stands in for root.
#[test]
fn units_only_refuses_a_link_in_the_checkout() {
    let (r, l, h) = ready();
    save(&l, &answers()).unwrap();
    linked_out(&r, &l);
    match units_only(&h, &l, None, &mut quiet()) {
        Err(Stop::Settings(e)) => {
            assert!(e.contains("industry.toml is a symbolic link"), "{e}");
        }
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert!(!l.units().join("industry-pull.service").exists());
    assert!(!h.ran("systemctl daemon-reload"));
    no_copy_left(&l);
    // The same checkout as it was, with the file in its place, loads.
    std::fs::remove_file(l.settings().join("industry.toml")).unwrap();
    std::fs::rename(r.join("elsewhere.toml"), l.settings().join("industry.toml")).unwrap();
    assert!(units_only(&h, &l, None, &mut quiet()).unwrap());
    no_copy_left(&l);
}

/// Run as root, `init` loads the settings from a copy of root's own: a link
/// in the checkout is refused with its path.
#[test]
fn init_refuses_a_link_in_the_checkout() {
    let (r, l, h) = ready();
    linked_out(&r, &l);
    match run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()) {
        Err(Stop::Settings(e)) => {
            assert!(e.contains("industry.toml is a symbolic link"), "{e}");
        }
        other => panic!("not refused as a setting: {other:?}"),
    }
    no_copy_left(&l);
}

/// The own tag of the release the laws below install, whose installer
/// fills the folder of that name and no other.
const OWN: &str = "v8.8.8";

fn hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A release `tag` of tehas: each member of the adapter holds the tag, and
/// so does the command in its tarball.
fn tehas(tag: &str) -> Tehas {
    let body = format!("the files of {tag}\n");
    let adapter = common::carried_pin()
        .files
        .into_keys()
        .map(|name| (name, hex(body.as_bytes())))
        .collect();
    let member = provision::layout::TEHAS_FRONT_MEMBER;
    let front = industry_host::parse(&format!(
        "tag {tag}\nfile {} {member}\n",
        hex(body.as_bytes())
    ))
    .unwrap();
    let tar = common::release_tar(&[(&format!("tehas-{tag}/{member}"), body.as_bytes(), 0o755)]);
    let repo = settings::RELEASE_REPO_DEFAULT;
    let world = tehas_ports::fake::World::new().named(repo).release(
        tag,
        &[(
            provision::layout::tehas_tarball(tag).as_str(),
            tar.as_slice(),
        )],
    );
    Tehas {
        adapter: industry_host::adapter::Pin {
            tag: tag.to_owned(),
            files: adapter,
        },
        front,
        site: std::sync::Arc::new(tehas_ports::fake::FakeSite::new(&world)),
    }
}

/// The installer's work for a release named `own` that pins `pin`: the
/// files in the folder of the industry's own tag.
fn installed(l: &Layout, own: &str, pin: &industry_host::adapter::Pin) {
    let dir = industry_host::adapter::program_dir(l, own);
    for name in pin.files.keys() {
        let at = dir.join(name);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, format!("the files of {}\n", pin.tag)).unwrap();
    }
}

/// A new host with the installer's work done and nothing else: no account,
/// no folder of the pin, no `tehas`.
fn new_host(tag: &str) -> (testing::TestDir, Layout, Host) {
    let (r, l, h) = ready();
    h.until("useradd --system --create-home", "id industry", 1, "");
    let t = tehas(tag);
    installed(&l, OWN, &t.adapter);
    h.of_tehas(t);
    (r, l, h)
}

/// `tehas` stands as the command of release `tag`.
fn has_command(l: &Layout, tag: &str) {
    assert_eq!(
        std::fs::read_to_string(l.bin().join("tehas")).unwrap_or_default(),
        format!("the files of {tag}\n"),
        "no tehas command of {tag} on this host"
    );
}

/// Each line about the files or the command is said once.
fn said_once(said: &[String], tag: &str) {
    for line in [
        "the pinned adapter program, hashed where it runs",
        &format!("the front of tehas {tag}"),
    ] {
        let n = said.iter().filter(|s| s.contains(line)).count();
        assert_eq!(n, 1, "{line:?} said {n} times: {said:#?}");
    }
}

/// What every ask for the command must find: the files it is read through
/// and the account they run as.
const READY: Asked = Asked {
    folder: true,
    account: true,
};

#[test]
fn one_init_puts_the_tehas_command_on_a_new_host() {
    let (_r, l, h) = new_host("v9.9.9");
    let mut said = Vec::new();
    let out = run(
        &h,
        &l,
        Some(OWN),
        Some(answers()),
        &mut Never,
        &mut |s: &str| said.push(s.to_owned()),
    )
    .unwrap();
    assert_eq!(out, Outcome::Done);
    assert_eq!(h.asked_tehas(), [READY]);
    has_command(&l, "v9.9.9");
    said_once(&said, "v9.9.9");
    // The installer's folder goes once the pin's stands, and a second run
    // finds all of it done.
    assert!(!industry_host::adapter::program_dir(&l, OWN).exists());
    h.calls.borrow_mut().clear();
    run(&h, &l, Some(OWN), None, &mut Never, &mut quiet()).unwrap();
    assert!(!h.ran("systemctl daemon-reload"));
    has_command(&l, "v9.9.9");
}

#[test]
fn an_init_that_waits_for_a_secret_puts_the_tehas_command_there_too() {
    let (_r, l, h) = new_host("v9.9.9");
    h.answer("systemd-creds decrypt", 0, "");
    let mut said = Vec::new();
    let out = run(
        &h,
        &l,
        Some(OWN),
        Some(answers()),
        &mut Never,
        &mut |s: &str| said.push(s.to_owned()),
    )
    .unwrap();
    assert!(
        matches!(&out, Outcome::Waiting(n) if n.deploy_key.is_none()),
        "{out:?}"
    );
    assert_eq!(h.asked_tehas(), [READY]);
    has_command(&l, "v9.9.9");
    said_once(&said, "v9.9.9");
}

#[test]
fn an_init_that_waits_for_the_deploy_key_puts_the_tehas_command_there_too() {
    let (_r, l, h) = new_host("v9.9.9");
    h.answer(&format!("test -d {}/.git", l.settings().display()), 1, "");
    h.answer_containing("ls-remote", 1, "");
    let out = run(&h, &l, Some(OWN), Some(answers()), &mut Never, &mut quiet()).unwrap();
    assert!(
        matches!(&out, Outcome::Waiting(n) if n.deploy_key.is_some()),
        "{out:?}"
    );
    assert_eq!(h.asked_tehas(), [READY]);
    has_command(&l, "v9.9.9");
}

/// An upgrade to a release that pins another tehas: its installer fills
/// the folder of its own tag, and the one `init --units-only` it runs ends
/// with the new command.
#[test]
fn units_only_puts_the_command_of_a_moved_pin_there() {
    let (_r, l, h) = new_host("v9.9.9");
    run(&h, &l, Some(OWN), Some(answers()), &mut Never, &mut quiet()).unwrap();
    assert_eq!(h.asked_tehas(), [READY]);
    let moved = tehas("v9.9.10");
    installed(&l, "v8.8.9", &moved.adapter);
    h.of_tehas(moved);
    let mut said = Vec::new();
    units_only(&h, &l, Some("v8.8.9"), &mut |s| said.push(s.to_owned())).unwrap();
    assert_eq!(h.asked_tehas(), [READY]);
    has_command(&l, "v9.9.10");
    said_once(&said, "v9.9.10");
}

/// The adapter hosts that run are told of files put in place under them,
/// also when the run that put them there ended waiting and told nobody.
#[test]
fn files_placed_while_waiting_restart_the_adapter_hosts_when_init_finishes() {
    let (_r, l, h) = new_host("v9.9.9");
    run(&h, &l, Some(OWN), Some(answers()), &mut Never, &mut quiet()).unwrap();
    let restart = "systemctl try-restart industry-adapter@";
    let dir = industry_host::adapter::program_dir(&l, "v9.9.9");
    std::fs::write(dir.join("tehas-adapter"), "broken").unwrap();
    installed(&l, OWN, &tehas("v9.9.9").adapter);
    h.answer("systemd-creds decrypt", 0, "");
    h.calls.borrow_mut().clear();
    let out = run(&h, &l, Some(OWN), None, &mut Never, &mut quiet()).unwrap();
    assert!(matches!(out, Outcome::Waiting(_)), "{out:?}");
    assert_eq!(h.count(restart), 0);

    h.answer("systemd-creds decrypt", 0, SECRETS);
    run(&h, &l, Some(OWN), None, &mut Never, &mut quiet()).unwrap();
    assert!(h.count(restart) > 0, "{:#?}", h.calls.borrow());

    h.calls.borrow_mut().clear();
    run(&h, &l, Some(OWN), None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(h.count(restart), 0, "once is enough");
}

/// A command that cannot be had is said once and stops nothing; files that
/// are not the pin's stop the run before the command is asked for.
#[test]
fn a_missing_command_is_said_and_files_of_another_hash_stop_the_run() {
    let (_r, l, h) = new_host("v9.9.9");
    let t = tehas("v9.9.9");
    h.of_tehas(Tehas {
        site: tehas("v9.9.8").site,
        ..t
    });
    let mut said = Vec::new();
    let out = run(
        &h,
        &l,
        Some(OWN),
        Some(answers()),
        &mut Never,
        &mut |s: &str| said.push(s.to_owned()),
    )
    .unwrap();
    assert_eq!(out, Outcome::Done);
    let refusals = said
        .iter()
        .filter(|s| s.contains("read the front of tehas v9.9.9"))
        .count();
    assert_eq!(refusals, 1, "{said:#?}");
    assert!(!l.bin().join("tehas").exists());

    let (_r, l, h) = new_host("v9.9.9");
    h.of_tehas(tehas("v9.9.10"));
    let e = run(&h, &l, Some(OWN), Some(answers()), &mut Never, &mut quiet()).unwrap_err();
    assert!(
        matches!(&e, Stop::Failed(e) if e.contains("its hash is not the pin's")),
        "{e:?}"
    );
    assert_eq!(h.asked_tehas(), []);
    assert!(!l.bin().join("tehas").exists());
}

/// The same on the real release, over the network and through the real
/// child host: a root that holds only the installer's folder, one `init`,
/// and one `--units-only` on a host left by a release of another pin. A
/// person runs it with `TEHAS_SERVED_PROOF` naming a root that holds the
/// pinned adapter release under its own paths; the root is read, never
/// written.
#[test]
#[ignore]
fn the_served_init_puts_the_real_command_on_a_new_host() {
    let Some(from) = std::env::var_os("TEHAS_SERVED_PROOF") else {
        panic!("the proof stands only with TEHAS_SERVED_PROOF naming its own root");
    };
    let pin = common::carried_pin();
    let front = industry_host::pinned().unwrap();
    let release = industry_host::adapter::program_dir(&Layout::under(Path::new(&from)), &pin.tag);
    let (_r, l, h) = ready();
    let home = industry_host::adapter::program_dir(&l, &pin.tag);
    let proof = |what: &str, said: &[String]| {
        for s in said {
            eprintln!("proof: {what}: {s}");
        }
        let at = std::fs::read_link(l.bin().join("tehas")).expect("a tehas command");
        let bytes = std::fs::read(l.bin().join("tehas")).expect("a command that reads");
        assert_eq!(hex(&bytes), front.sha256, "{what}");
        assert!(industry_host::adapter::folder_holds(&home, &pin), "{what}");
        eprintln!(
            "proof: {what}: tehas is {} at {}",
            at.display(),
            hex(&bytes)
        );
    };

    copy(&release, &industry_host::adapter::program_dir(&l, OWN));
    assert!(!home.exists() && !l.bin().join("tehas").exists());
    let mut said = Vec::new();
    run(
        &h,
        &l,
        Some(OWN),
        Some(answers()),
        &mut Never,
        &mut |s: &str| said.push(s.to_owned()),
    )
    .unwrap();
    proof("one init", &said);

    // The host as a release of another pin leaves it: its folder and its
    // command carry that tag, and the new installer fills its own folder.
    let old = "v0.0.1";
    std::fs::rename(&home, industry_host::adapter::program_dir(&l, old)).unwrap();
    let lib = industry_host::dir(&l);
    let old_front = lib.join(provision::layout::tehas_front(old));
    std::fs::rename(
        lib.join(provision::layout::tehas_front(&front.tag)),
        &old_front,
    )
    .unwrap();
    std::fs::write(&old_front, "the command of another pin\n").unwrap();
    std::fs::remove_file(l.bin().join("tehas")).unwrap();
    std::os::unix::fs::symlink(
        Path::new("../lib/industry").join(provision::layout::tehas_front(old)),
        l.bin().join("tehas"),
    )
    .unwrap();
    copy(&release, &industry_host::adapter::program_dir(&l, "v8.8.9"));
    let mut said = Vec::new();
    units_only(&h, &l, Some("v8.8.9"), &mut |s| said.push(s.to_owned())).unwrap();
    proof("one units-only after a moved pin", &said);
    assert!(!old_front.exists(), "the command of the old pin goes");
}
