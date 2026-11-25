//! The report: each industry of `[fleet]`, its host and its factories, read
//! over ssh through the recorded runner, with nothing changed anywhere.
//! Every case calls `report` and asserts on what it returns and on the
//! calls the fake host recorded.

use crate::common;

use std::path::Path;

use common::Host;
use fleet::Seconds;
use fleet::report::{
    self, Factory, GATE, Host as HostRead, Industry, Machine, Report, Reported, Step, report,
};
use testing::TestDir;

const NOW: Seconds = 1_800_000_000;

const INDUSTRY: &str = r#"
[github]
app_id = 123456

[backend]
kind = "incus"
user = "tehas"
platform = "git@github.com:acme/tehas.git"

[pool.main]
ceiling = 4

[size.small]
cpus = 4
memory_gib = 8
concurrency = 1
"#;

const FLEET: &str = r#"
[fleet.tehas]
factories = ["tehas", "beta"]
tag = "v0.10.2"

[fleet.acme]
factories = ["acme-web"]
"#;

const ENV: &str = "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice bob\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n";
const MODELS: &str = r#"{"providers":{"local":{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#;

fn write(root: &Path, path: &str, text: &str) {
    let p = root.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn factory_toml(tag: &str) -> String {
    format!("tag = \"{tag}\"\npool = \"main\"\nsize = \"small\"\n")
}

/// A settings checkout with three factories and `fleet` after industry.toml.
fn settings(fleet: &str) -> TestDir {
    let dir = TestDir::new("fleet-report");
    write(&dir, "industry.toml", &format!("{INDUSTRY}{fleet}"));
    for (name, tag) in [
        ("tehas", "v0.25.0"),
        ("beta", "v0.25.0"),
        ("acme-web", "v0.24.0"),
    ] {
        write(
            &dir,
            &format!("factories/{name}/factory.toml"),
            &factory_toml(tag),
        );
        write(&dir, &format!("factories/{name}/instance.env"), ENV);
        write(&dir, &format!("factories/{name}/models.json"), MODELS);
    }
    dir
}

fn version(target: &str) -> String {
    format!("ssh {target} industry version")
}

fn state(target: &str, name: &str) -> String {
    format!("ssh {target} sudo incus query /1.0/instances/{name}/state")
}

fn api_line(target: &str, name: &str) -> String {
    format!(
        "ssh {target} sudo incus exec {name} --cwd /home/tehas -- runuser -u tehas -- \
         /home/tehas/tehas/bin/tehas 'api' '--json'"
    )
}

fn api(tag: &str) -> String {
    serde_json::json!({"api": 1, "tehas": tag, "repo": "acme/a", "features": ["status", "limit", "drain"]})
        .to_string()
}

const RUNNING: &str = r#"{"status":"Running"}"#;

/// Every host and factory answers: hosts at v0.10.1, factories at v0.24.0.
fn healthy() -> Host {
    let h = Host::default();
    for (target, factories) in [
        ("tehas", &["tehas", "beta"][..]),
        ("acme", &["acme-web"][..]),
    ] {
        h.answer(&version(target), 0, "v0.10.1\n");
        for f in factories {
            h.answer(&state(target, f), 0, RUNNING);
            h.answer(&api_line(target, f), 0, &api("v0.24.0"));
        }
    }
    h
}

fn industries(r: &Report) -> &[Industry] {
    match r {
        Report::Read { at, industries } => {
            assert_eq!(*at, NOW);
            industries
        }
        Report::Settings(p) => panic!("the settings were refused: {p:?}"),
    }
}

fn one<'a>(r: &'a Report, industry: &str, factory: &str) -> &'a Factory {
    industries(r)
        .iter()
        .find(|i| i.name == industry)
        .unwrap()
        .factories
        .iter()
        .find(|f| f.name == factory)
        .unwrap()
}

/// The commands a report may never run: host/check::run's `incus launch`,
/// any `curl` of api.github.com, and lifecycle::checkout_is_clean's
/// `git -C`, then anything that writes,
/// starts, stops or launches.
const BANNED: &[&str] = &[
    "incus launch",
    "curl",
    "api.github.com",
    "git -C",
    "git ",
    "tee",
    " rm ",
    " mv ",
    " cp ",
    "launch",
    " start",
    " stop",
    " restart",
    " delete",
    "systemctl",
    "systemd-run",
    " drain",
    " undrain",
    " limit",
    " upgrade",
    " create",
    " init",
    " push",
    " config set",
    " file push",
];

/// Every recorded call is one of the three reads, and none holds a banned
/// command.
fn only_reads(h: &Host) {
    let calls = h.calls.borrow();
    assert!(!calls.is_empty());
    for c in calls.iter() {
        for b in BANNED {
            assert!(!c.contains(b), "{c:?} holds {b:?}");
        }
        let read = c.ends_with(" industry version")
            || (c.contains(" sudo incus query /1.0/instances/") && c.ends_with("/state"))
            || c.ends_with("/tehas/bin/tehas 'api' '--json'");
        assert!(read, "not one of the reads: {c}");
        assert!(c.starts_with("ssh "), "{c}");
    }
    assert!(h.inputs.borrow().is_empty(), "something was given input");
}

#[test]
fn industries_in_the_settings_order_and_factories_as_fleet_lists_them() {
    let dir = settings(FLEET);
    let h = healthy();
    let r = report(&h, &dir, NOW);
    let names: Vec<(&str, Vec<&str>)> = industries(&r)
        .iter()
        .map(|i| {
            (
                i.name.as_str(),
                i.factories.iter().map(|f| f.name.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(
        names,
        [("acme", vec!["acme-web"]), ("tehas", vec!["tehas", "beta"])]
    );
    let fleet = settings::view::fleet::Fleet::of(&settings::load(&dir).unwrap()).unwrap();
    let order: Vec<&String> = fleet.industries.keys().collect();
    assert_eq!(order, ["acme", "tehas"]);
    only_reads(&h);
}

#[test]
fn the_planned_tag_comes_from_the_settings_checkout() {
    let dir = settings(FLEET);
    let h = healthy();
    let r = report(&h, &dir, NOW);
    let f = one(&r, "tehas", "tehas");
    assert_eq!(f.planned, "v0.25.0");
    assert_eq!(
        f.step(),
        Step::Moves {
            from: Some("v0.24.0".to_owned()),
            to: "v0.25.0".to_owned()
        }
    );
    let a = one(&r, "acme", "acme-web");
    assert_eq!(a.step(), Step::Stays("v0.24.0".to_owned()));
    // No call reached for GitHub or a release.
    for c in h.calls.borrow().iter() {
        assert!(!c.contains("github"), "{c}");
        assert!(!c.contains("release"), "{c}");
    }
}

#[test]
fn a_tag_outside_the_bounded_shape_is_unreadable_and_not_echoed() {
    let dir = settings(FLEET);
    for odd in [
        "v0.24.0\u{1b}[31m".to_owned(),
        "x".repeat(report::REPORTED_MAX + 1),
        "v0.24.0\nsecond line".to_owned(),
    ] {
        let h = healthy();
        h.answer(&api_line("tehas", "beta"), 0, &api(&odd));
        let r = report(&h, &dir, NOW);
        let f = one(&r, "tehas", "beta");
        assert_eq!(f.running, Some(Reported::Unusable));
        assert!(matches!(f.step(), Step::Blocked(_)));
        let text = r.lines().join("\n");
        assert!(!text.contains(&odd), "{text}");
        assert!(!text.contains('\u{1b}'), "{text}");
        assert!(text.contains("factory beta: blocked: what it reports running is unreadable"));
    }
}

#[test]
fn a_host_that_reports_an_odd_release_is_not_echoed() {
    let dir = settings(FLEET);
    let h = healthy();
    h.answer(&version("tehas"), 0, "not-a-tag\u{7}\n");
    let r = report(&h, &dir, NOW);
    let i = &industries(&r)[1];
    assert!(matches!(
        i.host,
        HostRead::Read {
            running: Reported::Unusable,
            ..
        }
    ));
    assert!(!r.lines().join("\n").contains("not-a-tag"));
}

#[test]
fn a_factory_toml_with_no_tag_or_a_malformed_one_is_a_settings_problem() {
    for (text, says) in [
        ("pool = \"main\"\nsize = \"small\"\n", "tag"),
        (
            &factory_toml("main") as &str,
            "tag \"main\" is not a release tag",
        ),
    ] {
        let dir = settings(FLEET);
        write(&dir, "factories/beta/factory.toml", text);
        let h = healthy();
        let r = report(&h, &dir, NOW);
        let Report::Settings(problems) = &r else {
            panic!("not refused: {r:?}");
        };
        assert!(
            problems
                .iter()
                .any(|p| p.contains("factories/beta/factory.toml") && p.contains(says)),
            "{problems:?}"
        );
        let text = r.lines().join("\n");
        assert!(!text.contains("blocked"), "{text}");
        assert!(h.calls.borrow().is_empty());
    }
}

/// The version industry-fleet ships with, industry's, as
/// crates/industry/Cargo.toml names it: read from the file, since fleet does
/// not depend on industry.
fn industry_version() -> String {
    include_str!("../../../industry/Cargo.toml")
        .lines()
        .find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"'))
        .expect("industry's Cargo.toml names its version")
        .to_owned()
}

#[test]
fn the_hosts_release_is_what_the_host_says_never_this_programs_version() {
    let dir = settings(FLEET);
    let h = healthy();
    let r = report(&h, &dir, NOW);
    assert!(h.ran(&version("tehas")));
    assert!(h.ran(&version("acme")));
    let i = &industries(&r)[1];
    assert_eq!(
        i.host,
        HostRead::Read {
            running: Reported::Tag("v0.10.1".to_owned()),
            planned: Some("v0.10.2".to_owned()),
        }
    );
    assert_eq!(
        i.host.step(),
        Step::Moves {
            from: Some("v0.10.1".to_owned()),
            to: "v0.10.2".to_owned()
        }
    );
    // The host answering this program's own version is shown as that, and
    // a host that answers something else is never shown as this version.
    let own = format!("v{}", industry_version());
    assert_ne!(own, "v0.10.1");
    // Only the host lines: a factory's tehas tag may be the same number.
    let lines = r.lines();
    let text = lines.join("\n");
    let hosts = lines.iter().filter(|l| l.trim_start().starts_with("host:"));
    assert!(hosts.clone().count() > 0, "{text}");
    assert!(hosts.into_iter().all(|l| !l.contains(&own)), "{text}");
    assert_eq!(industries(&r)[0].host.step(), Step::Unplanned);
}

#[test]
fn a_report_makes_only_the_three_reads() {
    let dir = settings(FLEET);
    let h = healthy();
    report(&h, &dir, NOW);
    only_reads(&h);
    // One release read per host and one state and api read per factory.
    assert_eq!(h.calls.borrow().len(), 2 + 3 * 2);
    assert_eq!(h.count("ssh tehas industry version"), 1);
    assert_eq!(h.count("ssh acme sudo incus query"), 1);
}

#[test]
fn nothing_changes_on_any_machine_whatever_the_answers() {
    let dir = settings(FLEET);
    let h = healthy();
    h.answer(&state("tehas", "tehas"), 0, r#"{"status":"Stopped"}"#);
    h.answer(&state("tehas", "beta"), 1, "");
    h.answer(&version("acme"), 64, "");
    let r = report(&h, &dir, NOW);
    only_reads(&h);
    for (program, args) in h.argvs.borrow().iter() {
        assert_eq!(program, "ssh");
        for a in args {
            for w in [
                "tee", "rm", "mv", "start", "stop", "launch", "delete", "push",
            ] {
                assert_ne!(a, w, "{args:?}");
            }
        }
    }
    let f = one(&r, "tehas", "tehas");
    assert_eq!(f.machine, Some(Ok(Machine::Stopped)));
    assert_eq!(f.step(), Step::Blocked("its machine is stopped".to_owned()));
    // A stopped machine's api is not asked: that would start nothing, but
    // it would not answer either.
    assert!(!h.ran(&api_line("tehas", "tehas")));
}

#[test]
fn a_host_that_cannot_be_reached_is_unreadable_and_the_rest_go_on() {
    let dir = settings(FLEET);
    let h = healthy();
    h.answer_containing("ssh acme ", 255, "");
    let r = report(&h, &dir, NOW);
    let all = industries(&r);
    assert_eq!(all[0].name, "acme");
    assert!(matches!(all[0].host, HostRead::Unreadable(_)));
    assert!(matches!(all[0].host.step(), Step::Blocked(_)));
    assert_eq!(all[0].factories[0].machine, None);
    // The host's factories are not asked once ssh cannot reach it.
    assert_eq!(h.count("ssh acme "), 1);
    // The next industry is read in full.
    assert_eq!(all[1].factories.len(), 2);
    assert!(
        all[1]
            .factories
            .iter()
            .all(|f| f.machine == Some(Ok(Machine::Running)))
    );
    let text = r.lines().join("\n");
    assert!(
        text.contains("industry acme (ssh acme)\n  host: blocked: the host is unreadable"),
        "{text}"
    );
    assert!(text.contains("factory beta: moves from v0.24.0 to v0.25.0"));
}

#[test]
fn an_older_host_without_the_version_command_still_reports_its_factories() {
    let dir = settings(FLEET);
    let h = healthy();
    h.answer(&version("tehas"), 64, "");
    let r = report(&h, &dir, NOW);
    let i = &industries(&r)[1];
    assert!(matches!(
        i.host,
        HostRead::Read {
            running: Reported::Unread(_),
            ..
        }
    ));
    assert!(matches!(i.host.step(), Step::Blocked(_)));
    assert_eq!(i.factories[0].machine, Some(Ok(Machine::Running)));
}

#[test]
fn an_unreadable_machine_blocks_and_an_untagged_install_moves() {
    let dir = settings(FLEET);
    let h = healthy();
    h.answer_containing("/1.0/instances/beta/state", 1, "");
    let r = report(&h, &dir, NOW);
    assert!(matches!(one(&r, "tehas", "beta").step(), Step::Blocked(_)));

    let h = healthy();
    h.answer(
        &api_line("acme", "acme-web"),
        0,
        r#"{"api":1,"repo":"acme/a","features":["status"]}"#,
    );
    let r = report(&h, &dir, NOW);
    assert_eq!(
        one(&r, "acme", "acme-web").step(),
        Step::Moves {
            from: None,
            to: "v0.24.0".to_owned()
        }
    );
}

#[test]
fn a_tree_settings_refuses_is_reported_as_that_and_nothing_else() {
    let dir = settings("\n[fleet.acme]\nfactories = [\"acme-site\"]\n");
    let h = healthy();
    let r = report(&h, &dir, NOW);
    assert_eq!(
        r,
        Report::Settings(vec![
            "industry.toml: fleet factory \"acme-site\" is not in factories/".to_owned()
        ])
    );
    assert!(h.calls.borrow().is_empty());
    let lines = r.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("industry ") && l.contains("ssh"))
    );

    let dir = settings("");
    let r = report(&h, &dir, NOW);
    assert!(matches!(&r, Report::Settings(p) if p[0].contains("no [fleet]")));
    assert!(h.calls.borrow().is_empty());
}

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/report.txt");
/// The fixture's path in the repository, as the names check sees it.
const FIXTURE_PATH: &str = "crates/fleet/tests/fixtures/report.txt";

/// The fixed answers the expected-output fixture was made from.
fn fixture_report() -> Report {
    let dir = settings(FLEET);
    let h = healthy();
    h.answer(&state("tehas", "beta"), 0, r#"{"status":"Stopped"}"#);
    report(&h, &dir, NOW)
}

#[test]
fn the_output_is_the_fixture_and_ends_with_the_gate_line() {
    let text = fixture_report().lines().join("\n") + "\n";
    let want = std::fs::read_to_string(FIXTURE).unwrap();
    assert_eq!(text, want);
    assert_eq!(text.lines().last(), Some(GATE));
    assert_eq!(text.matches(GATE).count(), 1);
}

/// The check `scripts/check-generic.sh` makes of names, over the report's
/// fixture and what it prints. The names list is not committed: without it
/// there is nothing to refuse, as the script says too.
#[test]
fn the_output_names_no_installation() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let printed = fixture_report().lines().join("\n");
    let fixture = std::fs::read_to_string(FIXTURE).unwrap();
    // Both name the gate without a repository: no word that reads as one.
    for text in [&printed, &fixture] {
        assert!(!text.contains("e2e"), "{text}");
        assert!(!text.contains("manifest"), "{text}");
    }
    let Ok(list) = std::fs::read_to_string(root.join("scripts/check-generic.names")) else {
        return;
    };
    for line in list.lines() {
        if line.is_empty() || line.starts_with('#') || line.starts_with("allow ") {
            continue;
        }
        let name = regex::RegexBuilder::new(line)
            .case_insensitive(true)
            .build()
            .unwrap();
        for (what, text) in [
            ("the output", printed.as_str()),
            ("the fixture", fixture.as_str()),
            ("the fixture's path", FIXTURE_PATH),
        ] {
            assert!(!name.is_match(text), "{what} holds a listed name");
        }
    }
}
