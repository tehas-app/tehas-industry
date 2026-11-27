//! The report: each industry of `[fleet]`, its host and its factories, with
//! nothing changed anywhere. A host's release is read over ssh through the
//! recorded runner, its machines through the machine port's fake and its
//! factories through a backend of the test's own. Every case calls
//! `report_with` and asserts on what it returns and on the calls each fake
//! recorded. report_wire.rs holds the same reads over ssh.

use crate::common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::future::Future;
use std::io;
use std::path::Path;

use common::Host;
use factory_api::factory::{Backend, Output, api_args};
use fleet::Seconds;
use fleet::report::{
    self, Factory, GATE, Host as HostRead, HostReach, Industry, Machine, Report, Reported, Step,
    report_with,
};
use provision::{
    Call, FakeMachines, MachineName, MachineState, Op, Refusal, Target, Times, refuses,
};
use testing::TestDir;

pub(crate) const NOW: Seconds = 1_800_000_000;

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
pub(crate) fn settings(fleet: &str) -> TestDir {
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

fn api(tag: &str) -> String {
    serde_json::json!({"api": 1, "tehas": tag, "repo": "acme/a", "features": ["status", "limit", "drain"]})
        .to_string()
}

fn machine(name: &str) -> Target {
    Target::Factory(MachineName::new(name).unwrap())
}

/// One factory's command as the backend was asked it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Asked {
    target: String,
    user: String,
    factory: String,
    args: Vec<String>,
}

/// The hosts past their release: each host's machines, the machine port's
/// fake, and what each factory answers its command, by host and factory.
#[derive(Default)]
struct Hosts {
    machines: BTreeMap<String, FakeMachines>,
    answers: RefCell<BTreeMap<(String, String), Output>>,
    asked: RefCell<Vec<Asked>>,
}

impl Hosts {
    fn on(&self, target: &str) -> &FakeMachines {
        &self.machines[target]
    }

    fn answer(&self, target: &str, factory: &str, status: i32, stdout: &str) {
        self.answers.borrow_mut().insert(
            (target.to_owned(), factory.to_owned()),
            Output {
                status: Some(status),
                stdout: stdout.as_bytes().to_vec(),
                stderr: String::new(),
            },
        );
    }

    fn asked_of(&self, target: &str, factory: &str) -> bool {
        self.asked
            .borrow()
            .iter()
            .any(|a| a.target == target && a.factory == factory)
    }
}

/// A host's factories, as the test's backend.
struct Factories<'a> {
    hosts: &'a Hosts,
    target: &'a str,
    user: &'a str,
}

impl Backend for Factories<'_> {
    fn run(
        &self,
        factory: &str,
        args: &[String],
    ) -> impl Future<Output = io::Result<Output>> + Send {
        self.hosts.asked.borrow_mut().push(Asked {
            target: self.target.to_owned(),
            user: self.user.to_owned(),
            factory: factory.to_owned(),
            args: args.to_vec(),
        });
        let key = (self.target.to_owned(), factory.to_owned());
        let out = self.hosts.answers.borrow().get(&key).cloned();
        std::future::ready(out.ok_or_else(|| io::Error::other("no answer")))
    }
}

impl HostReach for Hosts {
    fn machines<'a>(&'a self, target: &'a str) -> impl MachineState + 'a {
        self.on(target)
    }

    fn factories<'a>(&'a self, target: &'a str, user: &'a str) -> impl Backend + 'a {
        Factories {
            hosts: self,
            target,
            user,
        }
    }
}

/// The laptop's runner, for the hosts' releases, and what is past them.
#[derive(Default)]
struct World {
    host: Host,
    hosts: Hosts,
}

impl World {
    fn report(&self, dir: &Path) -> Report {
        report_with(&self.host, &self.hosts, dir, NOW)
    }
}

/// Every host and factory answers: hosts at v0.10.1, factories at v0.24.0.
fn healthy() -> World {
    let mut w = World::default();
    for (target, factories) in [
        ("tehas", &["tehas", "beta"][..]),
        ("acme", &["acme-web"][..]),
    ] {
        w.host.answer(&version(target), 0, "v0.10.1\n");
        let m = FakeMachines::new();
        for f in factories {
            m.machine(&machine(f), Machine::Running);
            w.hosts.answer(target, f, 0, &api("v0.24.0"));
        }
        w.hosts.machines.insert(target.to_owned(), m);
    }
    w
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

/// Every call is one of the three reads: each host's release over ssh, a
/// machine's state, and a factory's `tehas api --json` as the factories'
/// user. Nothing was given an input.
fn only_reads(w: &World) {
    let calls = w.host.calls.borrow();
    assert!(!calls.is_empty());
    for c in calls.iter() {
        let read = c.starts_with("ssh ") && c.ends_with(" industry version");
        assert!(read, "not a host's release: {c}");
    }
    assert!(
        w.host.inputs.borrow().is_empty(),
        "something was given input"
    );
    for (target, m) in &w.hosts.machines {
        for c in m.calls() {
            assert!(c.is_read(), "{target}: {c:?}");
            assert!(matches!(c, Call::State(_)), "{target}: {c:?}");
        }
    }
    for a in w.hosts.asked.borrow().iter() {
        assert_eq!(a.args, api_args(), "{a:?}");
        assert_eq!(a.user, "tehas", "{a:?}");
    }
}

/// The calls of every host's machines.
fn machine_calls(w: &World) -> usize {
    w.hosts.machines.values().map(|m| m.calls().len()).sum()
}

#[test]
fn industries_in_the_settings_order_and_factories_as_fleet_lists_them() {
    let dir = settings(FLEET);
    let w = healthy();
    let r = w.report(&dir);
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
    only_reads(&w);
}

#[test]
fn the_planned_tag_comes_from_the_settings_checkout() {
    let dir = settings(FLEET);
    let w = healthy();
    let r = w.report(&dir);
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
    for c in w.host.calls.borrow().iter() {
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
        let w = healthy();
        w.hosts.answer("tehas", "beta", 0, &api(&odd));
        let r = w.report(&dir);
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
    let w = healthy();
    w.host.answer(&version("tehas"), 0, "not-a-tag\u{7}\n");
    let r = w.report(&dir);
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
        let w = healthy();
        let r = w.report(&dir);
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
        assert!(w.host.calls.borrow().is_empty());
        assert_eq!(machine_calls(&w), 0);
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
    let w = healthy();
    let r = w.report(&dir);
    assert!(w.host.ran(&version("tehas")));
    assert!(w.host.ran(&version("acme")));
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
    let w = healthy();
    w.report(&dir);
    only_reads(&w);
    // One release read per host and one state and api read per factory.
    assert_eq!(w.host.calls.borrow().len(), 2);
    assert_eq!(w.host.count("ssh tehas industry version"), 1);
    assert_eq!(machine_calls(&w), 3);
    assert_eq!(
        w.hosts.on("acme").calls(),
        [Call::State(machine("acme-web"))]
    );
    assert_eq!(w.hosts.asked.borrow().len(), 3);
}

#[test]
fn nothing_changes_on_any_machine_whatever_the_answers() {
    let dir = settings(FLEET);
    let w = healthy();
    let tehas = w.hosts.on("tehas");
    tehas.machine(&machine("tehas"), Machine::Stopped);
    // beta's state, asked after tehas's, is refused.
    tehas.fail(Op::State, Times::After(1), refuses(Refusal::Invalid));
    w.host.answer(&version("acme"), 64, "");
    let r = w.report(&dir);
    only_reads(&w);
    for (program, args) in w.host.argvs.borrow().iter() {
        assert_eq!(program, "ssh");
        for a in args {
            for word in [
                "tee", "rm", "mv", "start", "stop", "launch", "delete", "push",
            ] {
                assert_ne!(a, word, "{args:?}");
            }
        }
    }
    let f = one(&r, "tehas", "tehas");
    assert_eq!(f.machine, Some(Ok(Machine::Stopped)));
    assert_eq!(f.step(), Step::Blocked("its machine is stopped".to_owned()));
    assert_eq!(
        one(&r, "tehas", "beta").step(),
        Step::Blocked("refused".to_owned())
    );
    // A stopped machine's api is not asked: that would start nothing, but
    // it would not answer either.
    assert!(!w.hosts.asked_of("tehas", "tehas"));
}

#[test]
fn a_host_that_cannot_be_reached_is_unreadable_and_the_rest_go_on() {
    let dir = settings(FLEET);
    let w = healthy();
    w.host.answer_containing("ssh acme ", 255, "");
    let r = w.report(&dir);
    let all = industries(&r);
    assert_eq!(all[0].name, "acme");
    assert!(matches!(all[0].host, HostRead::Unreadable(_)));
    assert!(matches!(all[0].host.step(), Step::Blocked(_)));
    assert_eq!(all[0].factories[0].machine, None);
    // The host's factories are not asked once ssh cannot reach it.
    assert_eq!(w.host.count("ssh acme "), 1);
    assert!(w.hosts.on("acme").calls().is_empty());
    assert!(!w.hosts.asked_of("acme", "acme-web"));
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
    let w = healthy();
    w.host.answer(&version("tehas"), 64, "");
    let r = w.report(&dir);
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
    let w = healthy();
    w.hosts
        .on("tehas")
        .fail(Op::State, Times::After(1), refuses(Refusal::Invalid));
    let r = w.report(&dir);
    assert!(matches!(one(&r, "tehas", "beta").step(), Step::Blocked(_)));

    let w = healthy();
    w.hosts.answer(
        "acme",
        "acme-web",
        0,
        r#"{"api":1,"repo":"acme/a","features":["status"]}"#,
    );
    let r = w.report(&dir);
    assert_eq!(
        one(&r, "acme", "acme-web").step(),
        Step::Moves {
            from: None,
            to: "v0.24.0".to_owned()
        }
    );
}

#[test]
fn a_machine_that_is_gone_blocks_and_its_api_is_not_asked() {
    let dir = settings(FLEET);
    let w = healthy();
    w.hosts
        .on("tehas")
        .machine(&machine("beta"), Machine::Missing);
    let r = w.report(&dir);
    let beta = one(&r, "tehas", "beta");
    assert_eq!(beta.machine, Some(Ok(Machine::Missing)));
    assert_eq!(beta.step(), Step::Blocked("it has no machine".to_owned()));
    assert!(!w.hosts.asked_of("tehas", "beta"));
    // The state says beta is gone, and the strict read says the host's
    // list has it not: the report says the machine is gone.
    assert_eq!(
        w.hosts.on("tehas").calls(),
        [
            Call::State(machine("tehas")),
            Call::State(machine("beta")),
            Call::Exists(machine("beta")),
        ]
    );
}

/// The answer that a machine is gone is the strict read's: a pair that
/// disagrees blocks the line, and so does a strict read that cannot
/// answer, where the report said the machine was gone.
#[test]
fn a_machine_the_reads_disagree_about_is_blocked() {
    let dir = settings(FLEET);
    let w = healthy();
    w.hosts
        .on("tehas")
        .machine(&machine("beta"), Machine::Missing)
        .exists_as(&machine("beta"), Ok(true));
    let r = w.report(&dir);
    let beta = one(&r, "tehas", "beta");
    let word = "its state says it is not there and the host's list says it is";
    assert_eq!(beta.machine, Some(Err(word.to_owned())));
    assert_eq!(beta.step(), Step::Blocked(word.to_owned()));
    assert!(!w.hosts.asked_of("tehas", "beta"));

    let w = healthy();
    w.hosts
        .on("tehas")
        .machine(&machine("beta"), Machine::Missing)
        .exists_as(
            &machine("beta"),
            Err(provision::Fault::Unreachable(provision::Said::new(
                "cannot reach the machine host",
            ))),
        );
    let r = w.report(&dir);
    assert_eq!(
        one(&r, "tehas", "beta").step(),
        Step::Blocked("cannot reach the machine host".to_owned())
    );
    assert!(!w.hosts.asked_of("tehas", "beta"));
}

#[test]
fn a_state_that_does_not_read_is_not_shown() {
    let dir = settings(FLEET);
    let w = healthy();
    w.hosts.on("tehas").fail(
        Op::State,
        Times::After(1),
        provision::odd(Op::State, "Thawing\u{1b}[31m"),
    );
    let r = w.report(&dir);
    assert_eq!(
        one(&r, "tehas", "beta").step(),
        Step::Blocked("the machine's state is neither running nor stopped".to_owned())
    );
    let text = r.lines().join("\n");
    assert!(!text.contains("Thawing"), "{text}");
}

#[test]
fn a_tree_settings_refuses_is_reported_as_that_and_nothing_else() {
    let dir = settings("\n[fleet.acme]\nfactories = [\"acme-site\"]\n");
    let w = healthy();
    let r = w.report(&dir);
    assert_eq!(
        r,
        Report::Settings(vec![
            "industry.toml: fleet factory \"acme-site\" is not in factories/".to_owned()
        ])
    );
    assert!(w.host.calls.borrow().is_empty());
    assert_eq!(machine_calls(&w), 0);
    let lines = r.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("industry ") && l.contains("ssh"))
    );

    let dir = settings("");
    let r = w.report(&dir);
    assert!(matches!(&r, Report::Settings(p) if p[0].contains("no [fleet]")));
    assert!(w.host.calls.borrow().is_empty());
}

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/report.txt");
/// The fixture's path in the repository, as the names check sees it.
const FIXTURE_PATH: &str = "crates/fleet/tests/fixtures/report.txt";

/// The fixed answers the expected-output fixture was made from.
fn fixture_report() -> Report {
    let dir = settings(FLEET);
    let w = healthy();
    w.hosts
        .on("tehas")
        .machine(&machine("beta"), Machine::Stopped);
    w.report(&dir)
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
