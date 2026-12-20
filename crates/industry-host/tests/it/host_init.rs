//! `industry init` as a whole, and its health check, against a fake host.

use crate::common;

use std::path::{Path, PathBuf};

use common::{Host, Script, gateway};
use industry_host::Never;
use industry_host::creds::{elevate, elevate_annex, elevate_workshop};
use industry_host::init::{Outcome, Stop, run, take_away_left_behind, units_only};
use industry_host::{check_run, doctor};
use provision::layout::Layout;
use provision::layout::{Answers, save};
use provision::{
    Call, MachineName, Op, Presence, Reach, Refusal, Target, Times, refuses, times_out,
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
    // The example names the adapter listener, and a gateway with one reads
    // the App's key; this law is about a gateway with none.
    common::without_adapter_listener(&l.settings());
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
    assert!(!h.ran("useradd") && !h.ran("apt-get"));
    assert!(h.port().never(|c| matches!(c, Call::InitStorage)));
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
    let next = "next: sudo industry factory create acme-web".to_owned();
    let said_of = |h: &Host, l: &Layout| {
        let mut said = Vec::new();
        run(h, l, Some(answers()), &mut Never, &mut |s: &str| {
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

#[test]
fn check_probes_github_and_the_gateway_from_a_container() {
    let (_r, l, h) = ready();
    let s = settings::load(&l.settings()).unwrap();
    check_run(&h, &l, &s, &mut quiet()).unwrap();
    let calls = h.port().calls();
    assert!(
        calls.contains(&Call::Reach(vec![Reach::GitHub, gateway()])),
        "{calls:?}"
    );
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

#[test]
fn check_with_a_probe_says_github_is_out_of_reach() {
    let (_r, l, h) = ready();
    h.port().reachable(&[gateway()]);
    let s = settings::load(&l.settings()).unwrap();
    let e = check_run(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(
        e,
        vec!["a container on the bridge cannot reach https://github.com".to_owned()],
    );
    let (_r, l, h) = ready();
    h.port().reachable(&[Reach::GitHub]);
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

/// What stands before the `=` of a line the grammar refuses may be a part
/// of a value: the check names no key from it, and still names a key from a
/// line that reads.
#[test]
fn the_check_names_no_key_from_a_refused_line() {
    let (_r, l, h) = ready();
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        0,
        "success",
    );
    let s = with_millwright(&l, &["acme-web"]);
    for (line, named) in [
        ("INDUSTRY_GATEWAY_KEY_DEV_OLD=c2VjcmV0", true),
        ("INDUSTRY_GATEWAY_KEY_DEV_c2VjcmV0=x$y", false),
    ] {
        h.answer("systemd-creds decrypt", 0, &format!("{SECRETS}{line}\n"));
        let mut said = Vec::new();
        let failed = check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned()))
            .err()
            .unwrap_or_default();
        let out: Vec<&String> = said.iter().chain(&failed).collect();
        let key = out
            .iter()
            .any(|x| x.contains("INDUSTRY_GATEWAY_KEY_DEV_OLD is a key no developer"));
        assert_eq!(key, named, "{line}: {out:#?}");
        assert!(
            !out.iter().any(|x| x.contains("c2VjcmV0")),
            "{line}: {out:#?}"
        );
    }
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
    units_only(&h, &l, &mut |m| said.push(m.to_owned())).unwrap();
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
    match units_only(&h, &l, &mut quiet()) {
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
    assert!(units_only(&h, &l, &mut quiet()).unwrap());
    no_copy_left(&l);
}

/// Run as root, `init` loads the settings from a copy of root's own: a link
/// in the checkout is refused with its path.
#[test]
fn init_refuses_a_link_in_the_checkout() {
    let (r, l, h) = ready();
    linked_out(&r, &l);
    match run(&h, &l, Some(answers()), &mut Never, &mut quiet()) {
        Err(Stop::Settings(e)) => {
            assert!(e.contains("industry.toml is a symbolic link"), "{e}");
        }
        other => panic!("not refused as a setting: {other:?}"),
    }
    no_copy_left(&l);
}
