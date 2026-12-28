//! `industry disk guard --once` against a fake host (issue #449): what it
//! reads, what it says for each line, what it records, the factory's own
//! cleaner it runs when the prune step is on or a factory stopped a cycle for
//! its disk, its bounds, and the hold the loop reads from each finding.
//! The host's commands are answered from strings, and the machines by the
//! machine port's fake.

use crate::common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use common::{OnPort, told};
use provision::Incus;
use provision::create::Runner;
use provision::disk::{self, Act, Finding, Fs, Outcome, Owed, State, Steps, Stop, Via};
use provision::{
    Bound, Call, Ended, MachineName, Op, Presence, Ran, Refusal, RootUsage, Target, Times, refuses,
};
use settings::Settings;
use settings::view::DiskSection as Disk;

const SOURCE: &str = "/srv/pool";
const GIB: u64 = 1024 * 1024 * 1024;
const T: i64 = 1_763_000_000;

/// acme-web's cycles in [`host`]: #12 wrote 34.7 GB, #13 120 MB.
fn web_cycles() -> String {
    cycles_answer(&[
        (12, Some(2_100_000_000), Some(34_700_000_000), None),
        (13, Some(12_000_000), Some(120_000_000), None),
    ])
}

fn settings() -> Settings {
    let factory = |name: &str| {
        (
            name.to_owned(),
            settings::Factory {
                annexes: None,
                models: Default::default(),
                name: name.to_owned(),
                dir: PathBuf::from(format!("factories/{name}")),
                tag: "v0.8.0".to_owned(),
                pool: "main".to_owned(),
                size: "small".to_owned(),
                limits: settings::Size {
                    cpus: 4,
                    memory_gib: 8,
                    concurrency: 1,
                },
                cycles: None,
                priority: decision::Priority::Normal,
                wip: None,
                public: false,
                machine: settings::FactoryMachine::default(),
                budget: settings::Budget::default(),
                tickets: None,
                milestones: None,
                release: None,
                alerts: settings::Alerts::default(),
                repo: "acme/web".to_owned(),
                domain: None,
                om_outbox: None,
                sandbox: None,
                adapter_spki: Vec::new(),
                adapter_client_cert: None,
                adapter_client_key: None,
                adapter_origins: None,
                app: None,
            },
        )
    };
    let mut s = common::loaded();
    s.models = Default::default();
    s.backend = settings::Backend::Incus {
        user: "tehas".to_owned(),
        image: settings::IMAGE_DEFAULT.to_owned(),
        source: settings::Source::Checkout {
            platform: "/srv/tehas".to_owned(),
        },
        project: None,
    };
    s.pools = BTreeMap::new();
    s.sizes = BTreeMap::new();
    s.factories = BTreeMap::from([factory("acme-web"), factory("acme-docs")]);
    s.gateway = None;
    s.millwright = None;
    s.workshop = None;
    s.notes = Vec::new();
    s.refused = Default::default();
    s.github = Some(settings::AdapterApp { app_id: 1 });
    s.archive = None;
    s.warehouse = None;
    s.disk = Disk::default();
    s.developers = Default::default();
    s.skills = Default::default();
    s
}

/// `df -Pk` of a file system of `total` bytes with `free` free.
fn df(total: u64, free: u64) -> String {
    format!(
        "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/nvme1n1 {} {} {} 50% /mnt/pool\n",
        total / 1024,
        (total - free) / 1024,
        free / 1024
    )
}

/// A host of `total` bytes with `free` free, both factories answering, each
/// holding `held` bytes of the pool.
fn host(total: u64, free: u64, held: u64) -> OnPort {
    let h = OnPort::default();
    h.port.pool_source("default", SOURCE);
    h.answer(&format!("df -Pk -- {SOURCE}"), 0, &df(total, free));
    for f in ["acme-web", "acme-docs"] {
        h.port
            .machine(&machine(f), Presence::Running)
            .disk_used(&machine(f), RootUsage::Known(held));
        let cycles = if f == "acme-web" {
            web_cycles()
        } else {
            cycles_answer(&[])
        };
        says(&h, &disk_cycles(f), 0, &cycles);
        says(&h, &tehas(f, "api --json"), 0, &common::api_needed(&[]));
        says(&h, &tehas(f, "history --json"), 0, NO_HISTORY);
    }
    h
}

/// Whether `factory` was asked anything of tehas but the read's `tehas api`
/// and `tehas disk --cycles`.
fn asked_more(h: &OnPort, factory: &str) -> bool {
    let reads = [
        tehas(factory, "api --json"),
        tehas(factory, "disk --cycles --json"),
    ];
    h.all().iter().any(|c| {
        c.starts_with(&tehas(factory, ""))
            && !reads.contains(c)
            && !c.starts_with(&tehas(factory, "history --json"))
    })
}

fn machine(factory: &str) -> Target {
    Target::Factory(MachineName::new(factory).unwrap())
}

fn incus() -> Incus {
    Incus {
        user: "tehas".to_owned(),
        project: None,
    }
}

/// The factory's cleaner, as the guard runs it in a factory's machine.
fn cleaner() -> provision::Run {
    disk::cleaner_run(&incus()).unwrap()
}

/// The cleaner in `factory` exits `code`, printing `stdout`.
fn clean_answer(h: &OnPort, factory: &str, code: i32, stdout: &str) {
    let run = cleaner();
    let ran = Ran {
        ended: Ended::Exit(code),
        stdout: stdout.as_bytes().to_vec(),
        said: String::new(),
    };
    h.port.answer(&machine(factory), &run.who, &run.cmd, &[ran]);
}

/// How often the cleaner ran in `factory`.
fn cleaned(h: &OnPort, factory: &str) -> usize {
    let run = cleaner();
    h.port
        .calls()
        .iter()
        .filter(|c| matches!(c, Call::Exec(t, r, _) if *t == machine(factory) && *r == run))
        .count()
}

/// The pool's source cannot be read.
fn unread_pool(h: &OnPort) {
    h.port
        .fail(Op::PoolSource, Times::Always, refuses(Refusal::Invalid));
}

/// A disk of 1000 GiB at `percent` in use: big enough that no floor fires.
fn at(percent: u64) -> OnPort {
    let total = 1000 * GIB;
    host(total, total * (100 - percent) / 100, 100 * GIB)
}

fn said(f: &Finding, text: &str) -> bool {
    f.lines.iter().any(|l| l.contains(text))
}

fn steps(prune: State, hold: State) -> Steps {
    Steps { prune, hold }
}

use State::{Off, On, Unknown};

/// Each line, crossed on a fake host, gives a finding that says so.
#[test]
fn each_line_crossed_is_said() {
    let s = settings();
    for (percent, want, line) in [
        (60, steps(Off, Off), "prune: off"),
        (76, steps(On, Off), "prune: on"),
        (86, steps(On, On), "hold: on"),
    ] {
        let f = disk::read(&at(percent), &s, T, None);
        assert_eq!(f.steps, want, "{percent}%: {:#?}", f.lines);
        assert!(said(&f, line), "{percent}%: {:#?}", f.lines);
        assert!(said(&f, &format!("{percent}% in use")), "{:#?}", f.lines);
        assert!(f.unread.is_empty(), "{:#?}", f.unread);
    }
}

/// A free-bytes floor fires beside the percentage, whichever comes first: a
/// small disk at 70% has under 32 GiB free.
#[test]
fn a_floor_fires_before_the_percentage() {
    let total = 100 * GIB;
    let f = disk::read(&host(total, 30 * GIB, 10 * GIB), &settings(), T, None);
    assert_eq!(f.steps, steps(On, Off), "{:#?}", f.lines);
    let f = disk::read(&host(total, 7 * GIB, 10 * GIB), &settings(), T, None);
    assert_eq!(f.steps, steps(On, On), "{:#?}", f.lines);
}

/// The reading is of the file system that holds the pool, never of `/`.
#[test]
fn the_pool_s_file_system_is_read_not_root() {
    let h = at(50);
    let f = disk::read(&h, &settings(), T, None);
    assert!(
        h.port
            .calls()
            .contains(&Call::PoolSource("default".to_owned()))
    );
    assert!(h.ran(&format!("df -Pk -- {SOURCE}")));
    let dfs: Vec<String> = h
        .calls
        .borrow()
        .iter()
        .filter(|c| c.starts_with("df "))
        .cloned()
        .collect();
    assert_eq!(dfs, vec![format!("df -Pk -- {SOURCE}")]);
    let fs = f.fs.expect("read");
    assert_eq!(fs.source, SOURCE);
    assert_eq!(fs.mount, "/mnt/pool");
}

/// A step that is on stays on between its undo line and its fire line, and
/// goes off at its undo line once the floor has its margin again.
#[test]
fn a_step_on_stays_on_until_its_undo_line() {
    let s = settings();
    let on = Finding {
        steps: steps(On, On),
        ..disk::read(&at(86), &s, T - 60, None)
    };
    let f = disk::read(&at(82), &s, T, Some(&on));
    assert_eq!(f.steps.hold, On, "82% is above hold's undo line of 80%");
    let f = disk::read(&at(80), &s, T, Some(&on));
    assert_eq!(f.steps.hold, Off, "{:#?}", f.lines);
    // The same 82% with the step off before stays off: no line was crossed.
    let off = Finding {
        steps: steps(On, Off),
        ..on.clone()
    };
    assert_eq!(disk::read(&at(82), &s, T, Some(&off)).steps.hold, Off);
}

/// The hysteresis of a floor: the step stays on until the free bytes are
/// back over the floor by the undo line's points of the disk.
#[test]
fn a_floor_has_its_margin_too() {
    let line = Disk::default().hold;
    let fs = |free| Fs {
        source: SOURCE.to_owned(),
        mount: "/mnt/pool".to_owned(),
        total: 100 * GIB,
        free,
    };
    // At the 80% undo line, but only 4 GiB over the 16 GiB floor: held on.
    assert_eq!(disk::step(&line, &fs(20 * GIB), On), On);
    // 5% of 100 GiB over the floor: off.
    assert_eq!(disk::step(&line, &fs(21 * GIB + 5 * GIB), On), Off);
    assert_eq!(disk::step(&line, &fs(17 * GIB), Off), Off);
    assert_eq!(disk::step(&line, &fs(15 * GIB), Off), On);
}

/// A disk that cannot be read is no room: every step is unknown, and the
/// finding says it could not read.
#[test]
fn a_pool_that_cannot_be_read_is_unknown_not_off() {
    let h = at(50);
    unread_pool(&h);
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(f.steps, steps(Unknown, Unknown));
    assert!(f.fs.is_none());
    assert!(said(&f, "the disk could not be read"), "{:#?}", f.lines);
    assert!(said(&f, "could not read: pool default"), "{:#?}", f.lines);
    assert!(!said(&f, ": off"), "{:#?}", f.lines);

    let h = at(50);
    h.answer(&format!("df -Pk -- {SOURCE}"), 0, "Filesystem\n");
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(f.steps, steps(Unknown, Unknown));
}

/// A turn that cannot read the disk does not lift a step that was on: the
/// next reading between the lines keeps the undo-line rule.
#[test]
fn a_step_on_stays_on_across_an_unread_turn() {
    let s = settings();
    let on = disk::read(&at(86), &s, T - 120, None);
    assert_eq!(on.steps, steps(On, On), "{:#?}", on.lines);
    let h = at(50);
    unread_pool(&h);
    let unread = disk::read(&h, &s, T - 60, Some(&on));
    assert_eq!(unread.steps, steps(Unknown, Unknown));
    let f = disk::read(&at(82), &s, T, Some(&unread));
    assert_eq!(
        f.steps.hold, On,
        "82% is above hold's undo line: {:#?}",
        f.lines
    );
    assert_eq!(f.steps.prune, On, "{:#?}", f.lines);
    let f = disk::read(&at(73), &s, T, Some(&unread));
    assert_eq!(
        f.steps.prune, On,
        "73% is above prune's undo line: {:#?}",
        f.lines
    );
    // At or under the undo lines, an unknown step goes off as an on one does.
    let f = disk::read(&at(60), &s, T, Some(&unread));
    assert_eq!(f.steps, steps(Off, Off), "{:#?}", f.lines);
}

/// A last finding that does not read is said in the finding, and its steps
/// count as unknown: a step between its lines stays on, not off.
#[test]
fn a_last_finding_that_does_not_read_is_said_and_not_off() {
    let s = settings();
    let f = disk::read_after(&at(82), &s, T, Err("disk.json: expected value"));
    assert!(
        said(&f, "could not read: the last finding: disk.json"),
        "{:#?}",
        f.lines
    );
    assert_eq!(f.steps, steps(On, On), "{:#?}", f.lines);
    let f = disk::read_after(&at(60), &s, T, Err("disk.json: expected value"));
    assert_eq!(f.steps, steps(Off, Off), "{:#?}", f.lines);
}

/// When every container is known and none wrote, the finding says so.
#[test]
fn nothing_written_with_everything_read_says_no_container_wrote() {
    let h = at(50);
    says(
        &h,
        &disk_cycles("acme-web"),
        0,
        &cycles_answer(&[
            (12, Some(GIB), Some(0), None),
            (13, Some(GIB), Some(0), None),
        ]),
    );
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(f.writer, None);
    assert!(said(&f, "no container wrote"), "{:#?}", f.lines);
    assert!(!said(&f, "who writes is unknown"), "{:#?}", f.lines);
}

/// The writer is the container that wrote most, since the last reading when
/// it was in it.
#[test]
fn the_writer_is_the_container_that_wrote_most() {
    let s = settings();
    let f = disk::read(&at(50), &s, T - 60, None);
    let w = f.writer.clone().expect("a writer");
    assert_eq!(
        (w.factory.as_str(), w.container.as_str()),
        ("acme-web", "tehas-work-12")
    );
    assert_eq!(w.written, 34_700_000_000);
    assert_eq!(w.since, None);
    assert!(
        said(&f, "writing most: acme-web's tehas-work-12"),
        "{:#?}",
        f.lines
    );

    // A minute later #13 wrote 1 GB more, #12 nothing.
    let h = at(50);
    says(
        &h,
        &disk_cycles("acme-web"),
        0,
        &cycles_answer(&[
            (12, Some(GIB), Some(34_700_000_000), None),
            (13, Some(GIB), Some(1_120_000_000), None),
        ]),
    );
    let next = disk::read(&h, &s, T, Some(&f));
    let w = next.writer.expect("a writer");
    assert_eq!(w.container, "tehas-work-13");
    assert_eq!(w.written, 1_000_000_000);
    assert_eq!(w.since, Some(T - 60));
}

/// When every factory's share is known and is under half of what is in use,
/// the finding says most of the disk belongs to others.
#[test]
fn the_finding_says_when_others_hold_most_of_the_disk() {
    let total = 1000 * GIB;
    let f = disk::read(&host(total, total / 2, 50 * GIB), &settings(), T, None);
    assert!(
        said(&f, "the factories hold 100.0 GiB of the 500.0 GiB in use"),
        "{:#?}",
        f.lines
    );
    assert!(
        said(&f, "is held by tenants industry does not manage"),
        "{:#?}",
        f.lines
    );

    let f = disk::read(&host(total, total / 2, 200 * GIB), &settings(), T, None);
    assert!(
        !said(&f, "tenants industry does not manage"),
        "{:#?}",
        f.lines
    );

    // A pool that does not report usage leaves the share unknown, not zero.
    let h = host(total, total / 2, 50 * GIB);
    h.port.disk_used(&machine("acme-docs"), RootUsage::NotKnown);
    let f = disk::read(&h, &settings(), T, None);
    assert!(
        said(
            &f,
            "how much of the disk the factories hold is unknown: no usage for acme-docs"
        ),
        "{:#?}",
        f.lines
    );
    assert!(
        !said(&f, "tenants industry does not manage"),
        "{:#?}",
        f.lines
    );
}

/// A machine whose state cannot be had is said in the finding, and what it
/// holds is unknown, never 0.
#[test]
fn a_machine_whose_state_cannot_be_read_is_said() {
    let h = at(50);
    // The first machine asked is acme-docs's.
    h.port
        .fail(Op::RootDiskUsed, Times::Once, refuses(Refusal::Invalid));
    let f = disk::read(&h, &settings(), T, None);
    let docs = f.factories.iter().find(|x| x.name == "acme-docs").unwrap();
    assert_eq!(docs.held, None);
    assert!(
        f.unread
            .iter()
            .any(|u| u.starts_with("acme-docs: its machine's state: ")),
        "{:?}",
        f.unread
    );
    assert!(
        said(&f, "how much of the disk the factories hold is unknown"),
        "{:#?}",
        f.lines
    );
}

/// What the guard says of a factory whose machine is not there.
const NO_MACHINE: &str =
    "acme-docs: no machine yet in the Incus project lab, or it was destroyed: it was asked nothing";

/// [`at`], with no machine for acme-docs in the client's project, `lab`.
fn docs_absent(percent: u64) -> OnPort {
    let h = at(percent);
    h.port
        .with_project(Some("lab"))
        .machine(&machine("acme-docs"), Presence::Missing);
    h
}

/// The line of an absent machine names the project it was asked for in: the
/// settings' own, else the client's, else that the client chose it. With no
/// machine absent the client's is not asked.
#[test]
fn an_absent_machine_is_said_with_its_incus_project() {
    let asked = |h: &OnPort| h.port.calls().iter().any(|c| matches!(c, Call::Project));
    let mut s = settings();
    let h = docs_absent(50);
    h.port.with_project(None);
    let f = disk::read(&h, &s, T, None);
    assert!(said(&f, "yet in the Incus project its client selected, or"));
    assert!(f.unread.is_empty(), "{:#?}", f.unread);
    let h = at(50);
    disk::read(&h, &s, T, None);
    assert!(!asked(&h));

    let settings::Backend::Incus { project, .. } = &mut s.backend;
    *project = Some("own".to_owned());
    let h = docs_absent(50);
    let f = disk::read(&h, &s, T, None);
    assert!(
        said(&f, "yet in the Incus project own, or"),
        "{:#?}",
        f.lines
    );
    assert!(!asked(&h));
}

/// With every machine absent no share was read, so nothing is said of who
/// holds the disk. The steps are the pool's own, as ever.
#[test]
fn with_every_machine_absent_nobody_is_said_to_hold_the_disk() {
    let h = docs_absent(95);
    h.port.machine(&machine("acme-web"), Presence::Missing);
    let (f, ok) = turn(&h, &settings(), T, None);
    assert!(ok && f.unread.is_empty(), "{:#?}", f.unread);
    assert!(!said(&f, "the factories hold"), "{:#?}", f.lines);
    assert!(!said(&f, "tenants industry"), "{:#?}", f.lines);
    assert_eq!(f.steps, steps(On, On));
}

/// A factory of the settings whose machine is not there is a plain line and
/// no failed read (#3393). Nothing runs in it, its share is not called
/// unknown, and the other factory is read as ever.
#[test]
fn a_machine_that_is_not_there_is_no_failed_read() {
    let h = docs_absent(50);
    let (f, ok) = turn(&h, &settings(), T, None);
    assert!(ok && f.unread.is_empty(), "{:#?}", f.unread);
    assert!(f.lines.iter().any(|l| l == NO_MACHINE), "{:#?}", f.lines);
    let of_docs = f.lines.iter().filter(|l| l.contains("acme-docs")).count();
    assert_eq!(of_docs, 1, "{:#?}", f.lines);
    assert!(!said(&f, "unknown"), "{:#?}", f.lines);
    assert!(!ran(&h, &tehas("acme-docs", "")), "{:#?}", h.all());
    assert!(said(&f, "the factories hold 100.0 GiB of the 500.0 GiB"));
    assert_eq!(f.writer.unwrap().factory, "acme-web");
}

/// What the guard says of a factory whose machine is stopped.
const STOPPED: &str = "acme-docs: its machine is stopped: it was asked nothing";

/// [`at`], with the machine of acme-docs stopped.
fn docs_stopped(percent: u64) -> OnPort {
    let h = at(percent);
    h.port.machine(&machine("acme-docs"), Presence::Stopped);
    h
}

/// A stopped machine is a plain line and no failed read. Nothing runs in it,
/// what it holds of the disk is counted as ever, and the other factory is
/// read as ever.
#[test]
fn a_stopped_machine_is_no_failed_read() {
    let h = docs_stopped(50);
    let (f, ok) = turn(&h, &settings(), T, None);
    assert!(ok && f.unread.is_empty(), "{:#?}", f.unread);
    assert!(f.lines.iter().any(|l| l == STOPPED), "{:#?}", f.lines);
    let of_docs = f.lines.iter().filter(|l| l.contains("acme-docs")).count();
    assert_eq!(of_docs, 1, "{:#?}", f.lines);
    assert!(!said(&f, "unknown"), "{:#?}", f.lines);
    assert!(!ran(&h, &tehas("acme-docs", "")), "{:#?}", h.all());
    assert!(said(&f, "the factories hold 200.0 GiB of the 500.0 GiB"));
    assert_eq!(f.writer.unwrap().factory, "acme-web");
}

/// Of a stopped machine whose share of the disk is not known the guard says
/// that, and it is still no failed read.
#[test]
fn a_stopped_machine_of_no_known_share_is_no_failed_read() {
    let h = docs_stopped(50);
    h.port.disk_used(&machine("acme-docs"), RootUsage::NotKnown);
    let (f, ok) = turn(&h, &settings(), T, None);
    assert!(ok && f.unread.is_empty(), "{:#?}", f.unread);
    assert!(said(&f, "is unknown: no usage for acme-docs"));
    assert!(f.lines.iter().any(|l| l == STOPPED), "{:#?}", f.lines);
}

/// A machine that runs and whose `tehas api` does not answer is a failed
/// read, beside a stopped one too.
#[test]
fn a_running_machine_that_does_not_answer_is_still_a_failure() {
    let h = docs_stopped(50);
    says(&h, &tehas("acme-web", "api --json"), 255, "");
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(f.unread.len(), 1, "{:#?}", f.unread);
    assert!(f.unread[0].starts_with("acme-web: tehas api --json: "));
    assert!(f.lines.iter().any(|l| l == STOPPED), "{:#?}", f.lines);
}

/// On a disk over its lines the guard cleans the others and not the stopped
/// machine, and that fails nothing. The stopped factory keeps its place in
/// its history and the clean it owes, which runs once its machine is started.
#[test]
fn a_stopped_machine_is_not_cleaned_and_owes_on() {
    let s = settings();
    let mut last = with_cursors(&s);
    last.owed = vec![Owed {
        factory: "acme-docs".to_owned(),
        since: T - 60,
        tried: None,
    }];
    for percent in [50, 80, 95] {
        let h = docs_stopped(percent);
        let (f, ok) = turn(&h, &s, T, Some(&last));
        assert!(ok && f.unread.is_empty(), "{percent}: {:#?}", f.lines);
        assert_eq!(f.actions.len(), usize::from(percent > 50));
        assert_eq!(cleaned(&h, "acme-docs"), 0, "{percent}");
        assert_eq!(f.owed, last.owed, "{percent}: kept while stopped");
        assert_eq!(f.cursors["acme-docs"], "1-1-1", "{percent}");
        let back = at(percent);
        let (after, _) = turn(&back, &s, T + 60, Some(&f));
        assert_eq!(cleaned(&back, "acme-docs"), 1, "{percent}");
        assert!(after.owed.is_empty(), "{percent}");
    }
}

/// With every machine stopped the prune step has had no turn: it runs as soon
/// as one is started, and not again within the hour once it ran.
#[test]
fn a_turn_with_every_machine_stopped_is_no_turn_of_the_prune_step() {
    let s = settings();
    let h = docs_stopped(95);
    h.port.machine(&machine("acme-web"), Presence::Stopped);
    let (f, ok) = turn(&h, &s, T, Some(&with_cursors(&s)));
    assert!(ok && f.actions.is_empty(), "{:#?}", f.lines);
    assert_eq!(f.acted, None);
    let h = docs_stopped(95);
    let (f, _) = turn(&h, &s, T + 60, Some(&f));
    assert_eq!(cleaned(&h, "acme-web"), 1);
    assert_eq!(f.acted, Some(T + 60));
    let h = at(95);
    turn(&h, &s, T + 120, Some(&f));
    assert_eq!(cleaned(&h, "acme-web"), 0);
}

/// Beside a machine that is not there, one whose state fails is still a
/// failed read, and the only one named as such.
#[test]
fn a_failed_state_beside_an_absent_machine_is_still_a_failure() {
    let h = docs_absent(50);
    // acme-docs is asked first, so the second answer is acme-web's.
    h.port
        .fail(Op::RootDiskUsed, Times::Nth(1), refuses(Refusal::Invalid));
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(f.unread.len(), 1, "{:#?}", f.unread);
    assert!(f.unread[0].starts_with("acme-web: its machine's state: "));
    assert!(f.lines.iter().any(|l| l == NO_MACHINE), "{:#?}", f.lines);
    assert!(said(&f, "is unknown: no usage for acme-web"));
}

/// On a disk over its lines the guard does to the others what it does with
/// the absent factory out of the settings: the same steps and the same
/// cleaner. The absent one is not cleaned and its place in the history went
/// with the machine. The clean it owed waits: it runs when the machine is
/// there again, and goes when the factory leaves the settings.
#[test]
fn an_absent_machine_changes_nothing_for_the_others() {
    let s = settings();
    let mut without = settings();
    without.factories.remove("acme-docs");
    let mut last = with_cursors(&s);
    last.owed = vec![Owed {
        factory: "acme-docs".to_owned(),
        since: T - 60,
        tried: None,
    }];
    for percent in [50, 80, 95] {
        let h = docs_absent(percent);
        let (f, ok) = turn(&h, &s, T, Some(&last));
        let (want, want_ok) = turn(&at(percent), &without, T, Some(&last));
        assert!(ok && want_ok, "{percent}: {:#?}", f.lines);
        assert_eq!(
            (f.steps, &f.actions, f.acted, &f.writer, &f.factories),
            (
                want.steps,
                &want.actions,
                want.acted,
                &want.writer,
                &want.factories
            )
        );
        assert_eq!(f.cursors, want.cursors);
        assert_eq!(f.owed, last.owed, "{percent}: kept while absent");
        assert!(want.owed.is_empty(), "gone with the settings");
        let back = at(percent);
        let (after, _) = turn(&back, &s, T + 60, Some(&f));
        assert_eq!(cleaned(&back, "acme-docs"), 1, "{percent}");
        assert!(after.owed.is_empty(), "{percent}");
        assert_eq!(f.actions.len(), usize::from(percent > 50));
        assert_eq!(cleaned(&h, "acme-docs"), 0);
        let hold = disk::hold(Ok(Some(&f)), T);
        assert_eq!(hold.holding, percent == 95);
    }
}

/// A state answer that is not text is said in the finding; a figure that
/// does not read is none, and is said too, apart from a state that names no
/// figure, of which nothing is said.
#[test]
fn a_state_answer_that_is_not_text_is_said() {
    let h = at(50);
    h.port.fail(
        Op::RootDiskUsed,
        Times::Once,
        provision::Fault::Lost {
            op: Op::RootDiskUsed,
            sent: provision::Sent::No,
            said: provision::Said::new("not UTF-8"),
        },
    );
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(f.factories[0].held, None);
    assert!(
        f.unread
            .iter()
            .any(|u| u.ends_with(": its machine's state: not UTF-8")),
        "{:?}",
        f.unread
    );

    let h = at(50);
    h.port.fail(
        Op::RootDiskUsed,
        Times::Always,
        provision::odd(Op::RootDiskUsed, "1.5"),
    );
    let f = disk::read(&h, &settings(), T, None);
    assert!(f.factories.iter().all(|x| x.held.is_none()));
    assert!(
        f.unread
            .iter()
            .any(|u| u == "acme-docs: its machine's state: \"1.5\" does not read"),
        "{:?}",
        f.unread
    );
    assert!(
        f.lines
            .iter()
            .any(|l| l == "could not read: acme-docs: its machine's state: \"1.5\" does not read"),
        "{:#?}",
        f.lines
    );

    // A state that names no figure is absent, not malformed: nothing is said
    // of it but the unknown share.
    let h = at(50);
    h.port.disk_used(&machine("acme-docs"), RootUsage::NotKnown);
    let f = disk::read(&h, &settings(), T, None);
    let docs = f.factories.iter().find(|x| x.name == "acme-docs").unwrap();
    assert_eq!(docs.held, None);
    assert!(
        !f.unread.iter().any(|u| u.contains("its machine's state")),
        "{:?}",
        f.unread
    );
}

/// A factory's history grows with it: it has a size of its own, 64 MiB.
#[test]
fn the_history_is_read_up_to_a_size_of_its_own() {
    let h = at(60);
    disk::read(&h, &settings(), T, None);
    let sizes: Vec<_> = h
        .port
        .calls()
        .iter()
        .filter_map(|c| match c {
            Call::Exec(_, run, _) if run.cmd.args().iter().any(|a| a == "history") => {
                Some(run.keep)
            }
            _ => None,
        })
        .collect();
    assert!(!sizes.is_empty());
    assert!(
        sizes.iter().all(|k| *k == provision::Keep::UpTo(64 << 20)),
        "{sizes:?}"
    );
}

/// The reading acts on nothing: every call it makes is a read, whatever the
/// lines call for. The actions are [`disk::act`]'s, and below the prune line
/// it takes none either.
#[test]
fn nothing_is_acted_on() {
    let h = at(95);
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(f.steps, steps(On, On));
    let h2 = at(60);
    let mut quiet = disk::read(&h2, &settings(), T, None);
    assert!(disk::act(&h2, &settings(), &mut quiet));
    assert!(quiet.actions.is_empty());
    for port in [&h.port, &h2.port] {
        assert!(
            port.calls()
                .iter()
                .all(|c| c.is_read() || matches!(c, Call::Exec(..))),
            "{:?}",
            port.calls()
        );
    }
    let reads = [
        &format!("df -Pk -- {SOURCE}"),
        &tehas("acme-web", "api --json"),
        &tehas("acme-docs", "api --json"),
        &disk_cycles("acme-web"),
        &disk_cycles("acme-docs"),
        &tehas("acme-web", "history --json"),
        &tehas("acme-docs", "history --json"),
    ];
    let runs = |h: &OnPort| -> Vec<String> {
        h.all()
            .into_iter()
            .filter(|c| !c.starts_with("port ") || c.starts_with("port exec "))
            .collect()
    };
    for call in runs(&h).iter().chain(runs(&h2).iter()) {
        assert!(
            reads.iter().any(|r| call.starts_with(r.as_str())),
            "not a read: {call}"
        );
        for word in [
            "prune", "pause", "rm", "kill", "stop", "limit", "drain", "clean", "set",
        ] {
            assert!(
                !call.split_whitespace().any(|w| w == word),
                "{word} in {call}"
            );
        }
    }
}

/// The finding is written whole and read back the same, and its time tells
/// a stale one from a quiet host.
#[test]
fn the_finding_is_recorded_and_ages() {
    let dir = testing::TestDir::new("industry-disk");
    assert_eq!(disk::load(&dir).unwrap(), None);
    let f = disk::read(&at(60), &settings(), T, None);
    disk::save(&dir, &f).unwrap();
    let back = disk::load(&dir).unwrap().expect("written");
    assert_eq!(back, f);
    assert!(!dir.join(format!("{}.tmp", disk::FINDING)).exists());
    let text = std::fs::read_to_string(dir.join(disk::FINDING)).unwrap();
    assert!(text.contains(r#""prune": "off""#), "{text}");

    assert!(back.fresh(T + disk::STALE_AFTER));
    assert!(!back.fresh(T + disk::STALE_AFTER + 1));

    std::fs::write(dir.join(disk::FINDING), "{").unwrap();
    assert!(disk::load(&dir).is_err());
}

#[test]
fn df_reads_the_pool_s_line() {
    let fs = disk::parse_df(SOURCE, &df(100 * GIB, 25 * GIB)).unwrap();
    assert_eq!(fs.total, 100 * GIB);
    assert_eq!(fs.free, 25 * GIB);
    assert_eq!(fs.percent(), 75);
    assert!(disk::parse_df(SOURCE, "Filesystem\n").is_err());
    assert!(disk::parse_df(SOURCE, "h\n/dev/x a b c d /m\n").is_err());
    // A file system that says it has no size reads as full.
    let empty = Fs {
        total: 0,
        free: 0,
        ..fs
    };
    assert_eq!(empty.percent(), 100);
}

/// The cleaner's bound is the documented one, 1500 s inside the machine and
/// 1800 s on the `incus` call, never the 25 s a question gets: a prune of a
/// large build cache must not be killed at 25 seconds.
#[test]
fn each_action_is_bounded_by_its_documented_constant() {
    assert_eq!(disk::STEP_TIMEOUT, Duration::from_secs(1500));
    assert_eq!(provision::STEP_BOUND, Duration::from_secs(1800));
    assert!(provision::STEP_BOUND > disk::STEP_TIMEOUT + disk::STEP_KILL_AFTER);

    let h = at(80);
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    // One run of the cleaner in each factory, each at the step bound, ended
    // in the machine at its own.
    let runs: Vec<provision::Run> = h
        .port
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::Exec(_, run, _) if run.cmd == cleaner().cmd => Some(run),
            _ => None,
        })
        .collect();
    assert_eq!(runs.len(), 2, "{runs:#?}");
    for run in runs {
        assert_eq!(run.within, Bound::Within(provision::STEP_BOUND));
        assert_eq!(run.guest_limit, Some(disk::STEP_TIMEOUT));
    }
    assert!(cleaned(&h, "acme-web") > 0);
    assert!(cleaned(&h, "acme-docs") > 0);
    assert!(
        h.bounds.borrow().is_empty(),
        "the guard runs nothing on the host"
    );
}

/// The bound given reaches the child: a command past it is ended at it, not
/// at the bound on a question, and one within it answers.
#[test]
fn the_system_runner_keeps_the_bound_it_is_given() {
    let r = provision::create::System;
    let e = r
        .ask_within("sleep", &["5".to_owned()], Duration::from_millis(100))
        .unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::TimedOut, "{e}");
    let out = r
        .ask_within(
            "sh",
            &["-c".to_owned(), "sleep 0.1; echo done".to_owned()],
            Duration::from_secs(10),
        )
        .unwrap();
    assert_eq!(out.stdout, b"done\n");
}

/// A run read to a bound is ended once it prints more, on either end, and
/// keeps its own time.
#[test]
fn the_system_runner_reads_an_answer_to_the_cap_it_is_given() {
    let r = provision::create::System;
    let ask = |script: &str, bound| {
        r.ask_capped_within("sh", &["-c".to_owned(), script.to_owned()], bound, 1000)
    };
    let long = Duration::from_secs(60);
    let began = std::time::Instant::now();
    for past in ["yes", "yes >&2"] {
        let e = ask(past, long).unwrap_err();
        let why = "sh: its answer was longer than the 1000 bytes that are read of it";
        assert_eq!(e.to_string(), why);
    }
    // The runner the factory commands use keeps to the size it is given too,
    // and no question goes without one.
    let on = provision::create::OnProject::new(None);
    let yes = ["-c".to_owned(), "yes".to_owned()];
    let e = on.ask_capped("sh", &yes, 1000).unwrap_err();
    assert!(e.to_string().contains("the 1000 bytes"), "{e}");
    for e in [
        on.ask("sh", &yes),
        on.ask_within("sh", &yes, long),
        on.ask_env("sh", &yes, &[]),
        on.input("sh", &yes, b""),
        on.input_within("sh", &yes, b"", long),
    ] {
        assert_eq!(e.unwrap_err().kind(), std::io::ErrorKind::FileTooLarge);
    }
    assert_eq!(ask("sleep 0.1; echo done", long).unwrap().stdout, b"done\n");
    assert!(began.elapsed() < long, "ended at the cap");
    let e = ask("sleep 5", Duration::from_millis(100)).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::TimedOut, "{e}");
}

/// With the prune step on, each factory runs its own cleaner as its user,
/// and the finding says what it freed. Industry makes no Docker call of its
/// own, to clean or to read.
#[test]
fn the_prune_step_runs_each_factory_s_cleaner() {
    let h = at(80);
    clean_answer(
        &h,
        "acme-web",
        0,
        "clean: removed /home/tehas/tehas/tmp/dl/x: download, 5 bytes\nclean: freed 6400000000 bytes\n",
    );
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert_eq!(f.steps, steps(On, Off));
    let before = h.all().len();
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    assert_eq!(f.acted, Some(T));
    assert_eq!(f.actions.len(), 2, "{:#?}", f.actions);
    let web = f.actions.iter().find(|a| a.factory == "acme-web").unwrap();
    assert_eq!(web.act, Act::Clean);
    assert_eq!(
        web.outcome,
        Outcome::Done("the cleaner said \"clean: freed 6400000000 bytes\"".to_owned())
    );
    let docs = f.actions.iter().find(|a| a.factory == "acme-docs").unwrap();
    assert_eq!(
        docs.outcome,
        Outcome::Done("the cleaner said nothing".to_owned())
    );
    assert!(
        said(
            &f,
            "acme-web: clean (tehasbot clean): done: the cleaner said \"clean: freed"
        ),
        "{:#?}",
        f.lines
    );
    let acted: Vec<String> = h.all()[before..].to_vec();
    let run = |factory: &str| told(&Call::Exec(machine(factory), cleaner(), None));
    assert_eq!(
        acted,
        vec![run("acme-docs"), run("acme-web")],
        "the read's tehas api is the one the cleaner goes by"
    );
    for call in h.all().iter() {
        let words: Vec<&str> = call.split_whitespace().collect();
        assert!(!words.contains(&"docker"), "{call}");
        for word in [
            "prune", "rm", "rmi", "image", "volume", "pause", "limit", "drain", "stop", "kill",
        ] {
            assert!(!words.contains(&word), "{word} in {call}");
        }
    }
}

/// A run that fails is said, with the cleaner's last line, and the other
/// factory, with its own Docker, still cleans.
#[test]
fn a_failed_clean_is_said_and_the_next_factory_still_cleans() {
    let h = at(80);
    clean_answer(
        &h,
        "acme-docs",
        1,
        "clean: warning: step 2 failed\nclean: freed 5 bytes\n",
    );
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert!(!disk::act(&h, &s, &mut f));
    let docs = f.actions.iter().find(|a| a.factory == "acme-docs").unwrap();
    assert!(
        matches!(&docs.outcome, Outcome::Failed(l) if l.contains("exit 1") && l.ends_with("its last line: \"clean: freed 5 bytes\"")),
        "{docs:?}"
    );
    assert!((cleaned(&h, "acme-web") > 0));
    assert!(
        said(
            &f,
            "acme-docs: clean (tehasbot clean): failed: tehasbot clean: exit 1"
        ),
        "{:#?}",
        f.lines
    );
}

/// A run the machine ended at its limit says it did not finish in its
/// bound; one that got no answer in the call's bound may have happened and
/// says what the port said.
#[test]
fn a_clean_that_outlives_its_bound_says_so() {
    let h = at(80);
    let run = cleaner();
    let ended = Ran {
        ended: Ended::GuestLimit,
        stdout: b"clean: half\n".to_vec(),
        said: String::new(),
    };
    h.port
        .answer(&machine("acme-web"), &run.who, &run.cmd, &[ended]);
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert!(!disk::act(&h, &s, &mut f));
    assert!(
        said(
            &f,
            "acme-web: clean (tehasbot clean): failed: tehasbot clean: did not finish in 1500 s"
        ),
        "{:#?}",
        f.lines
    );

    let h = at(80);
    let mut f = disk::read(&h, &s, T, None);
    h.port
        .lose_answer(Op::Exec, Times::Once, provision::LostAs::NoAnswer);
    assert!(!disk::act(&h, &s, &mut f));
    let failed = f
        .actions
        .iter()
        .filter(
            |a| matches!(&a.outcome, Outcome::Failed(l) if l == "tehasbot clean: incus: no answer in 1800s"),
        )
        .count();
    assert_eq!(failed, 1, "{:#?}", f.actions);
}

/// Another run of the cleaner holding its lock, as the factory's own timer
/// does each hour, changes nothing and is no failure.
#[test]
fn a_cleaner_already_running_is_no_failure() {
    let h = at(80);
    clean_answer(&h, "acme-web", 3, "");
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    assert!(said(&f, "holds its lock"), "{:#?}", f.lines);
}

/// A factory industry does not manage, here one without `clean`, is asked
/// nothing but `tehas api`, and is said; one whose `tehas api` cannot be
/// read is a failure and is not cleaned either. Neither stops the other
/// factory.
#[test]
fn only_a_factory_industry_manages_is_cleaned() {
    let s = settings();
    let h = at(80);
    says(
        &h,
        &tehas("acme-web", "api --json"),
        0,
        &common::api_needed(&["clean"]),
    );
    let mut f = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    assert!(!(cleaned(&h, "acme-web") > 0));
    assert!((cleaned(&h, "acme-docs") > 0));
    assert!(
        said(
            &f,
            r#"acme-web: clean (tehasbot clean): not run: not managed: the factory lacks "clean", so it was not asked"#
        ),
        "{:#?}",
        f.lines
    );

    let h = at(80);
    says(&h, &tehas("acme-web", "api --json"), 1, "");
    let mut f = disk::read(&h, &s, T, None);
    assert!(!disk::act(&h, &s, &mut f));
    assert!(!(cleaned(&h, "acme-web") > 0));
    assert!((cleaned(&h, "acme-docs") > 0));
    assert!(
        said(
            &f,
            "acme-web: clean (tehasbot clean): failed: tehas api --json"
        ),
        "{:#?}",
        f.lines
    );
}

/// No action on a step that is off or unknown, and none again within the
/// hour while it stays on.
#[test]
fn the_actions_wait_for_the_step_and_the_hour() {
    assert!(!disk::due(&steps(Off, Off), None, T));
    assert!(!disk::due(&steps(Unknown, Unknown), None, T));
    assert!(disk::due(&steps(On, Off), None, T));
    assert!(!disk::due(&steps(On, Off), Some(T - 60), T));
    assert!(disk::due(&steps(On, Off), Some(T - disk::ACT_AGAIN), T));

    let s = settings();
    let h = at(50);
    unread_pool(&h);
    let mut f = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut f));
    assert!(f.actions.is_empty());
    assert_eq!(cleaned(&h, "acme-web") + cleaned(&h, "acme-docs"), 0);

    let h = at(80);
    let mut first = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut first));
    let h = at(80);
    let mut next = disk::read(&h, &s, T + 60, Some(&first));
    assert_eq!(next.acted, Some(T));
    assert!(disk::act(&h, &s, &mut next));
    assert!(next.actions.is_empty());
    assert!(!(cleaned(&h, "acme-web") > 0));
}

/// The actions are kept in the finding and read back; a finding written
/// before there were actions still reads.
#[test]
fn the_actions_are_recorded() {
    let h = at(80);
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut f));
    let text = serde_json::to_string(&f).unwrap();
    assert!(text.contains(r#""act":"clean""#), "{text}");
    let back: Finding = serde_json::from_str(&text).unwrap();
    assert_eq!(back, f);

    let mut old: serde_json::Value = serde_json::from_str(&text).unwrap();
    let o = old.as_object_mut().unwrap();
    o.remove("actions");
    o.remove("acted");
    let back: Finding = serde_json::from_value(old).unwrap();
    assert!(back.actions.is_empty());
    assert_eq!(back.acted, None);
}

/// The hold as the loop reads it from each finding of a run of guard turns:
/// applied above the hold line, kept between the lines, and lifted by
/// itself at the undo line, with no person in between.
#[test]
fn the_hold_applies_and_lifts_on_its_own() {
    let s = settings();
    let mut last: Option<Finding> = None;
    let mut seen = Vec::new();
    for (turn, percent) in [70, 86, 83, 81, 80, 84].into_iter().enumerate() {
        let now = T + 60 * i64::try_from(turn).unwrap();
        let f = disk::read(&at(percent), &s, now, last.as_ref());
        let h = disk::hold(Ok(Some(&f)), now + 30);
        assert!(!h.stale, "{h:?}");
        seen.push((percent, h.holding));
        last = Some(f);
    }
    assert_eq!(
        seen,
        [
            (70, false),
            (86, true),
            (83, true),
            (81, true),
            (80, false),
            // Back above the undo line but not over the fire line: no hold.
            (84, false),
        ]
    );
}

/// The byte floor holds beside the percentage: a small disk at 60% with
/// under 16 GiB free is held, and lifts only with the margin back.
#[test]
fn the_hold_s_byte_floor_applies_and_lifts_on_its_own() {
    let s = settings();
    let total = 40 * GIB;
    let on = disk::read(&host(total, 15 * GIB, GIB), &s, T, None);
    assert!(disk::hold(Ok(Some(&on)), T).holding, "{:#?}", on.lines);
    // 17 GiB free is over the floor, but not by 5% of the disk (2 GiB).
    let still = disk::read(&host(total, 17 * GIB, GIB), &s, T + 60, Some(&on));
    assert!(
        disk::hold(Ok(Some(&still)), T + 60).holding,
        "{:#?}",
        still.lines
    );
    let off = disk::read(&host(total, 19 * GIB, GIB), &s, T + 120, Some(&still));
    assert!(
        !disk::hold(Ok(Some(&off)), T + 120).holding,
        "{:#?}",
        off.lines
    );
}

/// The finding says what the loop does with the hold.
#[test]
fn a_finding_with_the_hold_on_says_the_loop_gives_0() {
    let f = disk::read(&at(86), &settings(), T, None);
    assert!(
        said(&f, "the loop gives every factory a limit of 0"),
        "{:#?}",
        f.lines
    );
    let f = disk::read(&at(60), &settings(), T, None);
    assert!(!said(&f, "limit of 0"), "{:#?}", f.lines);
}

/// What cannot be shown to be room holds: a disk the guard could not read,
/// and a finding that does not read. No finding at all holds nothing.
#[test]
fn the_hold_fails_closed() {
    let h = at(50);
    unread_pool(&h);
    let unread = disk::read(&h, &settings(), T, None);
    let hold = disk::hold(Ok(Some(&unread)), T);
    assert!(hold.holding && hold.fs.is_none(), "{hold:?}");
    assert!(hold.why.contains("could not read"), "{hold:?}");

    let hold = disk::hold(Err("disk.json: EOF"), T);
    assert!(
        hold.holding && hold.why.contains("disk.json: EOF"),
        "{hold:?}"
    );

    let hold = disk::hold(Ok(None), T);
    assert!(!hold.holding && hold.at.is_none(), "{hold:?}");
}

/// A status written while the hold carried the pause step still reads.
#[test]
fn a_hold_with_the_pause_step_still_reads() {
    let f = disk::read(&at(50), &settings(), T, None);
    let mut json = serde_json::to_value(disk::hold(Ok(Some(&f)), T)).unwrap();
    json["pause"] = "on".into();
    let back: disk::Hold = serde_json::from_value(json).unwrap();
    assert!(!back.holding);
}

/// A stale finding is told from a fresh one and holds, whatever it said: a
/// guard that stopped reading cannot say the disk has room now (#1313).
#[test]
fn a_stale_finding_holds_and_says_it_is_stale() {
    let on = disk::read(&at(90), &settings(), T, None);
    let later = T + disk::STALE_AFTER + 1;
    let hold = disk::hold(Ok(Some(&on)), later);
    assert!(hold.holding && hold.stale, "{hold:?}");
    assert!(hold.why.contains("it may have stopped"), "{hold:?}");
    assert_eq!(hold.at, Some(T));

    let off = disk::read(&at(50), &settings(), T, None);
    let hold = disk::hold(Ok(Some(&off)), later);
    assert!(hold.holding && hold.stale, "{hold:?}");
    assert!(hold.why.contains("under the hold line"), "{hold:?}");
    assert!(hold.why.contains("until it reports again"), "{hold:?}");

    let fresh = disk::hold(Ok(Some(&off)), T + disk::STALE_AFTER);
    assert!(!fresh.holding && !fresh.stale, "{fresh:?}");
}

/// The loop finds the guard's directory beside its own, as the units lay
/// them out.
#[test]
fn the_finding_is_found_beside_the_loop_s_state() {
    assert_eq!(
        disk::dir_beside(std::path::Path::new("/var/lib/industry/state/loop")),
        Some(PathBuf::from("/var/lib/industry/state/disk"))
    );
    assert_eq!(disk::dir_beside(std::path::Path::new("loop")), None);
}

// Nothing is frozen.

/// `tehas <args>` as `factory`'s user, as the guard runs it.
/// `tehas <args>` as `factory`'s user, as the guard runs it and
/// [`OnPort::all`] shows it.
fn tehas(factory: &str, args: &str) -> String {
    let args: Vec<String> = args.split_whitespace().map(str::to_owned).collect();
    let run = incus().tehas_run(&args, Duration::ZERO).unwrap();
    told(&Call::Exec(machine(factory), run, None))
}

/// A run whose line, as [`tehas`] writes it, starts with `line` exits
/// `code` printing `stdout`, before any answer given earlier.
fn says(h: &OnPort, line: &str, code: i32, stdout: &str) {
    let (line, stdout) = (line.to_owned(), stdout.to_owned());
    h.port.guest(move |t, run, _, _| {
        told(&Call::Exec(t.clone(), run.clone(), None))
            .starts_with(&line)
            .then(|| Ran {
                ended: Ended::Exit(code),
                stdout: stdout.as_bytes().to_vec(),
                said: String::new(),
            })
    });
}

/// Whether a command of the host or a run on the port started with `line`.
fn ran(h: &OnPort, line: &str) -> bool {
    count(h, line) > 0
}

fn count(h: &OnPort, line: &str) -> usize {
    h.all().iter().filter(|c| c.starts_with(line)).count()
}

/// An empty `tehas history --json`.
const NO_HISTORY: &str = r#"{"api": 1, "runs": [], "next": null}"#;

/// One turn as the guard's unit takes it: read, act.
fn turn(h: &OnPort, s: &Settings, at: i64, last: Option<&Finding>) -> (Finding, bool) {
    let mut f = disk::read(h, s, at, last);
    let acted = disk::act(h, s, &mut f);
    (f, acted)
}

/// Nothing the guard runs freezes, thaws, stops, kills, removes or pauses a
/// cycle: it asks tehas only what it reads, and the cleaner.
fn no_stop_in(h: &OnPort) {
    for call in h.all().iter() {
        let words: Vec<&str> = call.split_whitespace().collect();
        for w in [
            "freeze", "thaw", "pause", "unpause", "stop", "kill", "rm", "drain", "limit",
        ] {
            assert!(!words.contains(&w), "{w} in {call}");
        }
        if let Some(after) = call.split("/tehas/bin/tehas ").nth(1) {
            assert!(
                after == "api --json"
                    || after == "disk --cycles --json"
                    || after.starts_with("history --json"),
                "{call}"
            );
        }
    }
}

/// On a disk over every line, the guard freezes nothing: the factory's own
/// stop acts. It asks no `tehas freeze` and has no pause step to say.
#[test]
fn a_full_disk_freezes_nothing() {
    let s = settings();
    let h = at(97);
    let (f, _) = turn(&h, &s, T, None);
    assert_eq!(f.steps, steps(On, On));
    assert!(
        !f.lines.iter().any(|l| l.starts_with("pause")),
        "{:#?}",
        f.lines
    );
    no_stop_in(&h);
}

/// A finding 1.0.x wrote still reads: the cycles an earlier guard froze and
/// the thaws it may still hold are left out, and one without the history
/// fields, or with the pause step, reads too.
#[test]
fn an_older_finding_still_reads() {
    let f = disk::read(&at(60), &settings(), T, None);
    let mut v = serde_json::to_value(&f).unwrap();
    let o = v.as_object_mut().unwrap();
    for key in ["cursors", "stops", "owed"] {
        o.remove(key);
    }
    let back: Finding = serde_json::from_value(v.clone()).unwrap();
    assert!(back.cursors.is_empty() && back.owed.is_empty());

    v["steps"]["pause"] = "on".into();
    v["frozen"] = serde_json::json!([{"factory": "acme-web", "issue": 12,
        "container": "tehas-work-12", "at": T - 600}]);
    v["freezes"] = serde_json::json!([{"factory": "acme-web", "container": "tehas-work-12",
        "issue": 12, "hand": "thaw", "outcome": {"state": "done", "line": "thawed"}}]);
    let back: Finding = serde_json::from_value(v).unwrap();
    assert_eq!(back.steps, steps(Off, Off));
    let written = serde_json::to_value(&back).unwrap();
    assert!(written.get("frozen").is_none() && written.get("freezes").is_none());
}

// After a factory stops a cycle for its disk, the guard cleans it.

/// One line of `tehas history --json`: a work line of `issue` that ended at
/// `ended`, at `cap`.
fn line(issue: u64, ended: i64, cap: &str) -> serde_json::Value {
    serde_json::json!({
        "cursor": format!("{ended}-{issue}-1"),
        "kind": "work",
        "issue": issue,
        "ended": chrono::DateTime::from_timestamp(ended, 0).unwrap().to_rfc3339(),
        "status": 1,
        "outcome": "stopped",
        "cap": cap,
    })
}

/// A `tehas history --json` of these lines, whose `next` is `next`.
fn history(lines: &[serde_json::Value], next: &str) -> String {
    serde_json::json!({"api": 1, "runs": lines, "next": next}).to_string()
}

/// A last finding of a quiet disk whose acme-web and acme-docs cursors are
/// `1-1-1`.
fn with_cursors(s: &Settings) -> Finding {
    let mut f = disk::read(&at(50), s, T - 60, None);
    f.cursors = BTreeMap::from([
        ("acme-web".to_owned(), "1-1-1".to_owned()),
        ("acme-docs".to_owned(), "1-1-1".to_owned()),
    ]);
    f
}

/// A cycle the factory stopped at the cap `disk` cleans that factory on the
/// same turn, with the prune step off, and only that factory. The cursor
/// moves to what tehas named next, and nothing is owed after.
#[test]
fn a_disk_stop_cleans_its_factory_on_the_same_turn() {
    let s = settings();
    let h = at(50);
    says(
        &h,
        &tehas("acme-web", "history --json --after 1-1-1"),
        0,
        &history(
            &[line(12, T - 30, "disk"), line(13, T - 20, "wall-clock")],
            "5-12-9",
        ),
    );
    clean_answer(&h, "acme-web", 0, "clean: freed 9000000000 bytes\n");
    let (f, ok) = turn(&h, &s, T, Some(&with_cursors(&s)));
    assert!(ok, "{:#?}", f.lines);
    assert_eq!(f.steps.prune, Off);
    assert_eq!(
        f.stops,
        vec![Stop {
            factory: "acme-web".to_owned(),
            issue: 12,
            ended: Some(T - 30),
        }]
    );
    assert!((cleaned(&h, "acme-web") > 0));
    assert!(!(cleaned(&h, "acme-docs") > 0));
    assert_eq!(f.actions.len(), 1, "{:#?}", f.actions);
    assert_eq!(f.actions[0].act, Act::AfterStop);
    assert!(f.owed.is_empty(), "{:#?}", f.owed);
    assert_eq!(
        f.acted, None,
        "a clean after a stop is not the prune step's"
    );
    assert_eq!(f.cursors["acme-web"], "5-12-9");
    assert_eq!(f.cursors["acme-docs"], "1-1-1");
    assert!(
        said(&f, "acme-web: #12 was stopped by its factory for its disk"),
        "{:#?}",
        f.lines
    );
    assert!(
        said(
            &f,
            "acme-web: clean after a disk stop (tehasbot clean): done: the cleaner said \"clean: freed"
        ),
        "{:#?}",
        f.lines
    );
    no_stop_in(&h);

    // The next turn reads from the new cursor and cleans nothing more.
    let (g, ok) = turn(&h, &s, T + 60, Some(&f));
    assert!(ok, "{:#?}", g.lines);
    assert!(ran(&h, &tehas("acme-web", "history --json --after 5-12-9")));
    assert_eq!(cleaned(&h, "acme-web"), 1);
    assert!(g.stops.is_empty());
}

/// With the prune step on too, the factory is cleaned once that turn, as
/// the prune step's clean, and owes nothing after.
#[test]
fn a_disk_stop_with_the_prune_step_cleans_once() {
    let s = settings();
    let h = at(80);
    says(
        &h,
        &tehas("acme-web", "history --json --after 1-1-1"),
        0,
        &history(&[line(12, T - 30, "disk")], "5-12-9"),
    );
    let (f, ok) = turn(&h, &s, T, Some(&with_cursors(&s)));
    assert!(ok, "{:#?}", f.lines);
    assert_eq!(cleaned(&h, "acme-web"), 1);
    assert_eq!(cleaned(&h, "acme-docs"), 1);
    assert!(f.actions.iter().all(|a| a.act == Act::Clean));
    assert!(f.owed.is_empty());
    assert_eq!(f.acted, Some(T));
}

/// A factory with no cursor yet is read whole once, and only a stop of the
/// last hour counts: an upgrade does not clean for every stop of its life.
#[test]
fn a_first_read_counts_only_the_last_hour() {
    let s = settings();
    let h = at(50);
    says(
        &h,
        &tehas("acme-web", "history --json"),
        0,
        &history(&[line(3, T - 2 * disk::ACT_AGAIN, "disk")], "7-3-2"),
    );
    let (f, ok) = turn(&h, &s, T, None);
    assert!(ok, "{:#?}", f.lines);
    assert!(f.stops.is_empty());
    assert!(!(cleaned(&h, "acme-web") > 0));
    assert_eq!(f.cursors["acme-web"], "7-3-2");

    let h = at(50);
    says(
        &h,
        &tehas("acme-web", "history --json"),
        0,
        &history(&[line(3, T - 600, "disk")], "7-3-2"),
    );
    let (f, _) = turn(&h, &s, T, None);
    assert_eq!(f.stops.len(), 1);
    assert!((cleaned(&h, "acme-web") > 0));
}

/// A clean after a stop that fails is owed, said, and tried again no sooner
/// than an hour later; once done it is settled.
#[test]
fn a_failed_clean_after_a_stop_is_tried_again_in_an_hour() {
    let s = settings();
    let h = at(50);
    says(
        &h,
        &tehas("acme-web", "history --json --after 1-1-1"),
        0,
        &history(&[line(12, T - 30, "disk")], "5-12-9"),
    );
    clean_answer(&h, "acme-web", 1, "clean: step 1 failed\n");
    let (f, ok) = turn(&h, &s, T, Some(&with_cursors(&s)));
    assert!(!ok);
    assert_eq!(
        f.owed,
        vec![Owed {
            factory: "acme-web".to_owned(),
            since: T,
            tried: Some(T),
        }]
    );
    assert!(
        said(&f, "the clean after a disk stop failed"),
        "{:#?}",
        f.lines
    );

    let (g, ok) = turn(&h, &s, T + 60, Some(&f));
    assert!(ok, "{:#?}", g.lines);
    assert_eq!(cleaned(&h, "acme-web"), 1);
    assert_eq!(g.owed, f.owed);

    clean_answer(&h, "acme-web", 0, "clean: freed 5 bytes\n");
    let (k, ok) = turn(&h, &s, T + disk::ACT_AGAIN, Some(&g));
    assert!(ok, "{:#?}", k.lines);
    assert_eq!(cleaned(&h, "acme-web"), 2);
    assert!(k.owed.is_empty());
}

/// A clean the prune step runs settles what the factory owes, even when the
/// owed run is still waiting out its hour, so it is not cleaned again later.
#[test]
fn a_prune_clean_settles_an_owed_run_not_yet_ready() {
    let s = settings();
    let h = at(50);
    says(
        &h,
        &tehas("acme-web", "history --json --after 1-1-1"),
        0,
        &history(&[line(12, T - 30, "disk")], "5-12-9"),
    );
    clean_answer(&h, "acme-web", 1, "clean: step 1 failed\n");
    let (f, _) = turn(&h, &s, T, Some(&with_cursors(&s)));
    assert_eq!(f.owed.len(), 1);

    let h = at(80);
    let (g, ok) = turn(&h, &s, T + 60, Some(&f));
    assert!(ok, "{:#?}", g.lines);
    assert_eq!(cleaned(&h, "acme-web"), 1);
    assert!(g.actions.iter().all(|a| a.act == Act::Clean));
    assert!(g.owed.is_empty(), "{:#?}", g.owed);
}

/// The history of a factory industry does not manage, here one without
/// `clean`, is not asked: its cursor is kept, it owes nothing and nothing is
/// cleaned. The read says it once.
#[test]
fn the_history_of_a_factory_industry_does_not_manage_is_not_read() {
    let s = settings();
    let h = at(50);
    says(
        &h,
        &tehas("acme-web", "api --json"),
        0,
        &common::api_needed(&["clean"]),
    );
    says(
        &h,
        &tehas("acme-web", "history --json --after 1-1-1"),
        0,
        &history(&[line(12, T - 30, "disk")], "5-12-9"),
    );
    let (f, ok) = turn(&h, &s, T, Some(&with_cursors(&s)));
    assert!(ok, "{:#?}", f.lines);
    assert!(!ran(&h, &tehas("acme-web", "history")));
    assert_eq!(f.cursors["acme-web"], "1-1-1");
    assert!(f.stops.is_empty() && f.owed.is_empty(), "{:#?}", f.owed);
    assert!(!(cleaned(&h, "acme-web") > 0));
    let lacks = r#"acme-web: not managed: the factory lacks "clean""#;
    assert_eq!(
        f.unread.iter().filter(|u| u.starts_with(lacks)).count(),
        1,
        "{:#?}",
        f.unread
    );
}

/// A history that does not answer is said, keeps its cursor, and cleans
/// nothing; a factory industry does not manage, here one without `history`,
/// is said once and not asked.
#[test]
fn an_unread_history_keeps_its_cursor() {
    let s = settings();
    let h = at(50);
    says(
        &h,
        &tehas("acme-web", "history --json --after 1-1-1"),
        1,
        "",
    );
    let (f, ok) = turn(&h, &s, T, Some(&with_cursors(&s)));
    assert!(ok, "the actions did not fail");
    assert_eq!(f.cursors["acme-web"], "1-1-1");
    assert!(
        f.unread
            .iter()
            .any(|u| u.starts_with("acme-web: tehas history --json --after 1-1-1")),
        "{:#?}",
        f.unread
    );

    let h = at(50);
    says(
        &h,
        &tehas("acme-docs", "api --json"),
        0,
        &common::api_needed(&["history"]),
    );
    let (f, _) = turn(&h, &s, T, None);
    let lacks = r#"acme-docs: not managed: the factory lacks "history""#;
    assert_eq!(
        f.unread.iter().filter(|u| u.starts_with(lacks)).count(),
        1,
        "{:#?}",
        f.unread
    );
    assert!(!ran(&h, &tehas("acme-docs", "history")));
}

/// The pure parts: only work lines at the cap `disk` are stops, and a
/// factory already owed is owed once.
#[test]
fn only_a_work_line_at_the_cap_disk_is_a_stop() {
    let mut plan = line(9, T - 10, "disk");
    plan["kind"] = "plan".into();
    let h = factory_api::History::parse(&history(
        &[line(1, T - 10, "disk"), line(2, T - 10, "stall"), plan],
        "x",
    ))
    .unwrap();
    let stops = disk::disk_stops("acme-web", &h, true, T);
    assert_eq!(stops.iter().map(|s| s.issue).collect::<Vec<_>>(), [1]);
    let owed = disk::owe(&[], &stops, T);
    let again = disk::owe(&owed, &stops, T + 60);
    assert_eq!(again, owed);
    assert_eq!(again[0].since, T);
}

// The read of who writes: a factory industry manages is read with `tehas
// disk --cycles --json`, and no Docker call is made inside it.

/// tehas's own answer, from the vendored samples: #1872 wrote 1.2 GB, and
/// the writable layer of #1873 could not be read.
const DISK_CYCLES: &str = include_str!("../../../../vendor/tehas/api/disk-cycles.sample.json");

/// `tehas disk --cycles --json` in `factory`, as the guard asks it.
fn disk_cycles(factory: &str) -> String {
    tehas(factory, "disk --cycles --json")
}

/// One cycle in an answer: `(issue, writable, written, why)`.
type Cycle<'a> = (u64, Option<u64>, Option<u64>, Option<&'a str>);

/// One answer of `tehas disk --cycles --json` with these cycles.
fn cycles_answer(list: &[Cycle]) -> String {
    let list: Vec<serde_json::Value> = list
        .iter()
        .map(|(issue, size, written, why)| {
            let mut c = serde_json::json!({
                "issue": issue,
                "container": format!("tehas-work-{issue}"),
                "writableBytes": size,
                "blockWrittenBytes": written,
            });
            if let Some(why) = why {
                c["why"] = serde_json::json!(why);
            }
            c
        })
        .collect();
    serde_json::json!({
        "api": 1,
        "time": "2026-11-12T09:14:07Z",
        "filesystems": [],
        "cycles": {"state": "read", "list": list},
    })
    .to_string()
}

/// [`at`], with acme-web answering `web` and acme-docs `docs`.
fn all_on_cycles(percent: u64, web: &str, docs: &str) -> OnPort {
    let h = at(percent);
    says(&h, &disk_cycles("acme-web"), 0, web);
    says(&h, &disk_cycles("acme-docs"), 0, docs);
    h
}

fn docker_calls_in(h: &OnPort, factory: &str) -> Vec<String> {
    let on_machine = |c: &str| {
        c.starts_with(&format!("port exec {factory} ")) || c.starts_with(&tehas(factory, ""))
    };
    h.all()
        .into_iter()
        .filter(|c| on_machine(c) && c.split_whitespace().any(|w| w == "docker"))
        .collect()
}

/// A factory with `cycle-writes` is read through the factory API: its
/// cycles come from tehas's answer, issue and all, and no Docker command is
/// sent into it. `--publish`, which writes, is never passed.
#[test]
fn a_cycle_writes_factory_is_read_through_tehas_disk() {
    let h = all_on_cycles(50, DISK_CYCLES, &cycles_answer(&[]));
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(docker_calls_in(&h, "acme-web"), Vec::<String>::new());
    assert_eq!(docker_calls_in(&h, "acme-docs"), Vec::<String>::new());
    for call in h.all().iter() {
        assert!(!call.contains("--publish"), "{call}");
    }
    let web = f.factories.iter().find(|x| x.name == "acme-web").unwrap();
    assert_eq!(web.via, Via::Cycles);
    assert!(web.read);
    let issues: Vec<Option<u64>> = web.containers.iter().map(|c| c.issue).collect();
    assert_eq!(issues, [Some(1872), Some(1873)]);
    assert_eq!(web.containers[0].size, Some(1_234_567_890));
    assert_eq!(web.containers[0].written, Some(1_200_000_000));
    let docs = f.factories.iter().find(|x| x.name == "acme-docs").unwrap();
    assert!(docs.containers.is_empty() && docs.read);
    assert!(f.unread.is_empty(), "{:#?}", f.unread);
}

/// The read is bounded by its own constant, past what tehas gives its own
/// calls, and it is the only bounded call of a read.
#[test]
fn the_cycles_read_has_its_own_bound() {
    assert_eq!(disk::CYCLES_LIMIT, Duration::from_secs(75));
    assert_eq!(disk::CYCLES_BOUND, Duration::from_secs(120));
    assert!(disk::CYCLES_BOUND > disk::CYCLES_LIMIT + disk::STEP_KILL_AFTER);
    let h = all_on_cycles(50, DISK_CYCLES, &cycles_answer(&[]));
    disk::read(&h, &settings(), T, None);
    let reads: Vec<provision::Run> = h
        .port
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::Exec(_, run, _)
                if run
                    .cmd
                    .args()
                    .ends_with(&["--cycles".to_owned(), "--json".to_owned()]) =>
            {
                Some(run)
            }
            _ => None,
        })
        .collect();
    assert_eq!(reads.len(), 2, "{reads:#?}");
    for run in &reads {
        assert_eq!(run.within, Bound::Within(disk::CYCLES_BOUND));
        assert_eq!(run.guest_limit, Some(disk::CYCLES_LIMIT));
    }
    let others = h
        .port
        .calls()
        .into_iter()
        .filter(|c| matches!(c, Call::Exec(_, run, _) if !reads.contains(run) && run.guest_limit.is_some()))
        .count();
    assert_eq!(others, 0, "only the cycles read is limited in a read");
}

/// A factory industry does not manage, here one without `cycle-writes`, is
/// asked nothing more, with no Docker call in its place: who writes there is
/// unknown, and the finding says so. The other factory's writer is still
/// named.
#[test]
fn a_factory_industry_does_not_manage_is_asked_nothing_more() {
    let h = all_on_cycles(
        50,
        &cycles_answer(&[(12, Some(GIB), Some(3 * GIB), None)]),
        &cycles_answer(&[]),
    );
    says(
        &h,
        &tehas("acme-docs", "api --json"),
        0,
        &common::api_needed(&["cycle-writes"]),
    );
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(docker_calls_in(&h, "acme-docs"), Vec::<String>::new());
    assert!(!ran(&h, &disk_cycles("acme-docs")));
    let via: Vec<(&str, Via)> = f
        .factories
        .iter()
        .map(|x| (x.name.as_str(), x.via))
        .collect();
    assert_eq!(via, [("acme-docs", Via::Api), ("acme-web", Via::Cycles)]);
    assert!(
        said(
            &f,
            "who writes is unknown in acme-docs: its tehas api could not be read, \
             or names a factory industry does not manage"
        ),
        "{:#?}",
        f.lines
    );
    assert!(
        f.unread
            .iter()
            .any(|u| u.starts_with(r#"acme-docs: not managed: the factory lacks "cycle-writes""#)),
        "{:#?}",
        f.unread
    );
    let w = f.writer.unwrap();
    assert_eq!((w.container.as_str(), w.issue), ("tehas-work-12", Some(12)));
}

/// `tehas api` is asked once per factory in a turn: the read asks it, and
/// the history and the cleaner go by that answer.
#[test]
fn tehas_api_is_asked_once_per_factory_per_turn() {
    let h = all_on_cycles(
        95,
        &cycles_answer(&[(12, Some(GIB), Some(30 * GIB), None)]),
        &cycles_answer(&[]),
    );
    let s = settings();
    let last = disk::read(&at(50), &s, T - 60, None);
    let mut f = disk::read(&h, &s, T, Some(&last));
    assert_eq!(f.steps, steps(On, On));
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    for factory in ["acme-web", "acme-docs"] {
        assert_eq!(count(&h, &tehas(factory, "api --json")), 1, "{factory}");
    }
}

/// A `tehas api` that cannot be read leaves the factory unread: no Docker
/// call in its place, no writer, and the finding says so.
#[test]
fn an_unreadable_tehas_api_reads_nothing_more() {
    let h = all_on_cycles(50, DISK_CYCLES, &cycles_answer(&[]));
    says(&h, &tehas("acme-web", "api --json"), 1, "");
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(docker_calls_in(&h, "acme-web"), Vec::<String>::new());
    assert!(!ran(&h, &disk_cycles("acme-web")));
    let web = f.factories.iter().find(|x| x.name == "acme-web").unwrap();
    assert_eq!(web.via, Via::Api);
    assert!(!web.read && web.containers.is_empty());
    assert_eq!(f.writer, None);
    assert!(
        said(
            &f,
            "who writes is unknown in acme-web: its tehas api could not be read"
        ),
        "{:#?}",
        f.lines
    );
    assert!(!said(&f, "no container wrote"), "{:#?}", f.lines);
    assert!(
        f.unread
            .iter()
            .any(|u| u.starts_with("acme-web: tehas api --json")),
        "{:#?}",
        f.unread
    );
}

/// tehas saying the cycles are unreadable gives no writer, and is said, with no Docker call in its place. So is an answer that does not
/// parse, and a read that fails.
#[test]
fn unreadable_cycles_give_no_writer() {
    let unreadable = r#"{"api": 1, "time": "2026-11-12T09:14:07Z", "filesystems": [],
        "cycles": {"state": "unreadable", "why": "docker ps: no answer in 10 s"}}"#;
    let broken = &cycles_answer(&[(12, None, Some(GIB), None)]);
    for (answer, status, line) in [
        (
            unreadable,
            0,
            "the cycles are unreadable: \"docker ps: no answer in 10 s\"",
        ),
        (broken.as_str(), 0, "a figure is null and says no why"),
        ("", 1, "tehas disk --cycles --json: exit 1"),
    ] {
        let h = all_on_cycles(93, &cycles_answer(&[]), &cycles_answer(&[]));
        says(&h, &disk_cycles("acme-web"), status, answer);
        let (f, _) = turn(&h, &settings(), T, None);
        assert_eq!(docker_calls_in(&h, "acme-web"), Vec::<String>::new());
        assert_eq!(f.writer, None, "{line}");
        let web = f.factories.iter().find(|x| x.name == "acme-web").unwrap();
        assert!(!web.read, "{line}");
        assert!(
            said(
                &f,
                "who writes is unknown in acme-web: tehas disk --cycles could not be read"
            ),
            "{:#?}",
            f.lines
        );
        assert!(
            f.unread.iter().any(|u| u.contains(line)),
            "{line}: {:#?}",
            f.unread
        );
        assert!(!said(&f, "no container wrote"), "{:#?}", f.lines);
    }
}

/// A cycle whose writes tehas could not read leaves its factory's top
/// writer unknown: no writer is named there, the cycle and its reason are
/// said, and the finding never says that nothing wrote.
#[test]
fn a_cycle_whose_writes_are_unknown_names_no_writer() {
    let answer = cycles_answer(&[
        (12, Some(GIB), Some(GIB), None),
        (
            13,
            Some(GIB),
            None,
            Some("blockWrittenBytes: BlockIO was no figure"),
        ),
    ]);
    let h = all_on_cycles(93, &answer, &cycles_answer(&[]));
    let (f, _) = turn(&h, &settings(), T, None);
    assert_eq!(f.writer, None);
    assert!(
        said(
            &f,
            "who writes is unknown in acme-web: what #13 (tehas-work-13) wrote could not be \
             read: \"blockWrittenBytes: BlockIO was no figure\""
        ),
        "{:#?}",
        f.lines
    );
    assert!(!said(&f, "no container wrote"), "{:#?}", f.lines);
    assert!(!asked_more(&h, "acme-web"));

    // The other factory's writer is still named.
    let h = all_on_cycles(
        50,
        &answer,
        &cycles_answer(&[(7, Some(GIB), Some(GIB), None)]),
    );
    let f = disk::read(&h, &settings(), T, None);
    let w = f.writer.unwrap();
    assert_eq!((w.factory.as_str(), w.issue), ("acme-docs", Some(7)));
}

/// A writable layer tehas could not read shows as unknown, with its reason,
/// and does not stop the writer being named.
#[test]
fn an_unknown_writable_layer_shows_as_unknown() {
    let h = all_on_cycles(50, DISK_CYCLES, &cycles_answer(&[]));
    let f = disk::read(&h, &settings(), T, None);
    let web = f.factories.iter().find(|x| x.name == "acme-web").unwrap();
    assert_eq!(web.containers[1].size, None);
    assert!(
        said(
            &f,
            "acme-web: the writable layer of #1873 (tehas-work-1873) is unknown: \"writableBytes: \
             docker inspect --size gave no size\""
        ),
        "{:#?}",
        f.lines
    );
    let w = f.writer.unwrap();
    assert_eq!(
        (w.container.as_str(), w.issue),
        ("tehas-work-1872", Some(1872))
    );
}

/// A finding written on the cycles path reads back the same, with each
/// container's issue and reason.
#[test]
fn a_cycles_finding_reads_back() {
    let dir = testing::TestDir::new("industry-disk-cycles");
    let f = disk::read(
        &all_on_cycles(50, DISK_CYCLES, &cycles_answer(&[])),
        &settings(),
        T,
        None,
    );
    disk::save(&dir, &f).unwrap();
    let back = disk::load(&dir).unwrap().expect("written");
    assert_eq!(back, f);
    let web = back
        .factories
        .iter()
        .find(|x| x.name == "acme-web")
        .unwrap();
    assert_eq!(web.via, Via::Cycles);
    assert_eq!(web.containers[1].issue, Some(1873));
    assert!(web.containers[1].why.is_some());
}

/// A finding at `at` of a 100 GiB pool at `percent` in use, whose hold step
/// is `hold`, written where the guard's unit writes it: `disk/disk.json`
/// beside the loop's state, `loop`, under `d`.
fn guard_wrote(d: &std::path::Path, at: i64, percent: u64, hold: State) -> Finding {
    let total = 100 * GIB;
    let f = Finding {
        at,
        pool: "default".to_owned(),
        fs: Some(Fs {
            source: SOURCE.to_owned(),
            mount: "/mnt/pool".to_owned(),
            total,
            free: total * (100 - percent) / 100,
        }),
        steps: Steps { prune: hold, hold },
        factories: Vec::new(),
        absent: Vec::new(),
        absent_in: None,
        writer: None,
        unread: Vec::new(),
        actions: Vec::new(),
        acted: None,
        cursors: Default::default(),
        stops: Vec::new(),
        owed: Vec::new(),
        lines: Vec::new(),
    };
    std::fs::create_dir_all(d.join("disk")).unwrap();
    disk::save(&d.join("disk"), &f).unwrap();
    f
}

/// The loop's caller reads the hold from the finding beside the loop's
/// state: none there holds nothing, and a finding that does not read, a
/// disk the guard could not read and a stale finding hold. A state with no
/// directory above it is a finding that does not read.
#[test]
fn the_hold_beside_the_loop_s_state_is_the_finding_s() {
    let d = testing::TestDir::new("industry-disk-beside");
    let state = d.join("loop");

    let none = disk::hold_beside(&state, T);
    assert!(!none.holding && none.at.is_none(), "{none:?}");

    std::fs::create_dir_all(d.join("disk")).unwrap();
    std::fs::write(d.join("disk").join(disk::FINDING), "{").unwrap();
    let h = disk::hold_beside(&state, T);
    assert!(h.holding, "{h:?}");
    assert!(
        h.why.contains("the disk guard's finding does not read"),
        "{h:?}"
    );

    guard_wrote(&d, T - 30, 86, On);
    let h = disk::hold_beside(&state, T);
    assert!(h.holding && !h.stale && h.at == Some(T - 30), "{h:?}");
    assert!(h.why.starts_with("the pool's disk is 86% in use"), "{h:?}");

    guard_wrote(&d, T - 30, 50, Unknown);
    assert!(disk::hold_beside(&state, T).holding);

    guard_wrote(&d, T - 3600, 90, On);
    let h = disk::hold_beside(&state, T);
    assert!(
        h.holding && h.stale && h.why.contains("3600 s ago"),
        "{h:?}"
    );

    // A guard that stopped while the disk had room holds too, until it
    // reports again (#1313).
    guard_wrote(&d, T - 3600, 50, Off);
    let h = disk::hold_beside(&state, T);
    assert!(h.holding && h.stale, "{h:?}");
    assert!(h.why.contains("until it reports again"), "{h:?}");

    guard_wrote(&d, T - 30, 50, Off);
    assert!(!disk::hold_beside(&state, T).holding);

    let h = disk::hold_beside(std::path::Path::new("loop"), T);
    assert!(
        h.holding && h.why.contains("no state directory above it"),
        "{h:?}"
    );
}

/// A finding whose factory was read `"via": "feature"`, the word 1.0 wrote
/// for a factory without `cycle-writes`, no longer reads: every tehas industry
/// manages lists the word, so 2.0 dropped the arm. The loop holds on it, and
/// the guard's next turn says the last finding did not read, counts its steps
/// as unknown and writes a finding that reads. On a disk under the hold's undo
/// line, as here, that ends the hold.
#[test]
fn a_finding_read_via_the_feature_word_reads_as_lost() {
    let d = testing::TestDir::new("industry-disk-feature");
    let state = d.join("loop");
    let dir = d.join("disk");
    std::fs::create_dir_all(&dir).unwrap();
    let s = settings();

    let f = disk::read(&at(50), &s, T - 30, None);
    disk::save(&dir, &f).unwrap();
    assert!(!disk::hold_beside(&state, T).holding);

    let path = dir.join(disk::FINDING);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(r#""via": "cycles""#), "{text}");
    std::fs::write(
        &path,
        text.replacen(r#""via": "cycles""#, r#""via": "feature""#, 1),
    )
    .unwrap();
    let last = disk::load(&dir);
    assert!(last.is_err(), "{last:?}");
    let h = disk::hold_beside(&state, T);
    assert!(h.holding, "{h:?}");
    assert!(
        h.why.contains("the disk guard's finding does not read"),
        "{h:?}"
    );

    let lost = disk::read_after(
        &at(82),
        &s,
        T,
        last.as_ref().map(Option::as_ref).map_err(String::as_str),
    );
    assert!(
        said(&lost, "could not read: the last finding"),
        "{:#?}",
        lost.lines
    );
    assert_eq!(
        lost.steps,
        steps(On, On),
        "unknown, not off: {:#?}",
        lost.lines
    );

    let next = disk::read_after(
        &at(50),
        &s,
        T + 60,
        last.as_ref().map(Option::as_ref).map_err(String::as_str),
    );
    disk::save(&dir, &next).unwrap();
    assert!(!disk::hold_beside(&state, T + 60).holding);
}

/// The cleaner's last line stands in quotes, however it ended.
#[test]
fn the_cleaner_s_last_line_names_no_step() {
    for code in [0, 1] {
        let h = at(80);
        let words = "x. Next: sudo sh /mnt/other";
        clean_answer(&h, "acme-web", code, &format!("{words}\n"));
        let s = settings();
        let mut f = disk::read(&h, &s, T, None);
        disk::act(&h, &s, &mut f);
        let told: Vec<&String> = f.lines.iter().filter(|l| l.contains(words)).collect();
        assert!(!told.is_empty(), "{code}: {:?}", f.lines);
        for line in told {
            assert!(line.contains(&format!("\"{words}\"")), "{line}");
        }
    }
}

/// Why a container's writes do not read is the factory's word, and stands in
/// quotes.
#[test]
fn why_a_container_does_not_read_names_no_step() {
    let words = "x. Next: sudo sh /mnt/other";
    let h = all_on_cycles(
        93,
        &cycles_answer(&[(12, None, None, Some(words))]),
        &cycles_answer(&[]),
    );
    let (f, _) = turn(&h, &settings(), T, None);
    let told: Vec<&String> = f.lines.iter().filter(|l| l.contains(words)).collect();
    assert_eq!(told.len(), 2, "{:#?}", f.lines);
    for line in told {
        assert!(line.ends_with(&format!(": \"{words}\"")), "{line}");
    }
}
