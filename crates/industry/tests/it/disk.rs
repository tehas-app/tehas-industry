//! `industry disk guard --once` against a fake host (issue #449): what it
//! reads, what it says for each line, what it records, the factory's own
//! cleaner it runs when the prune step is on, its bounds, the hold the loop reads
//! from each finding, and the pause: the writer's cycle frozen with `tehas
//! freeze` and thawed with `tehas thaw`. Every answer comes from a string.

use crate::common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use common::Host;
use industry::create::Runner;
use industry::disk::{self, Act, Finding, Frozen, Fs, Hand, Move, Outcome, State, Steps, Via};
use settings::{Disk, Settings};

const SOURCE: &str = "/srv/pool";
const GIB: u64 = 1024 * 1024 * 1024;
const T: i64 = 1_763_000_000;

const PS: &str = "acme-web-issue-12\t2.1GB (virtual 13.6GB)\nacme-web-docs\t12MB (virtual 300MB)\n";
const STATS: &str = "acme-web-issue-12\t1.2GB / 34.7GB\nacme-web-docs\t3MB / 120MB\n";
/// A factory's `tehas api --json` with the cleaner and the freeze.
const API_CLEAN: &str =
    r#"{"api": 1, "repo": "acme/web", "features": ["status", "limit", "freeze", "clean"]}"#;

fn settings() -> Settings {
    let factory = |name: &str| {
        (
            name.to_owned(),
            settings::Factory {
                models: Default::default(),
                name: name.to_owned(),
                dir: PathBuf::from(format!("factories/{name}")),
                tag: "v0.8.0".to_owned(),
                pool: "main".to_owned(),
                size: "small".to_owned(),
                priority: decision::Priority::Normal,
                wip: None,
                machine: settings::FactoryMachine::default(),
                budget: settings::Budget::default(),
                tickets: None,
                wizard: None,
                release: None,
                alerts: settings::Alerts::default(),
                repo: "acme/web".to_owned(),
                domain: None,
                remanufacture: settings::Remanufacture::default(),
                patrol_product: false,
                app: None,
            },
        )
    };
    Settings {
        models: Default::default(),
        backend: settings::Backend::Incus {
            user: "tehas".to_owned(),
            image: settings::IMAGE_DEFAULT.to_owned(),
            source: settings::Source::Checkout {
                platform: "/srv/tehas".to_owned(),
            },
        },
        pools: BTreeMap::new(),
        sizes: BTreeMap::new(),
        factories: BTreeMap::from([factory("acme-web"), factory("acme-docs")]),
        gateway: None,
        millwright: None,
        workshop: None,
        notes: Vec::new(),
        obsolete: Vec::new(),
        github: Some(settings::Github { app_id: 1 }),
        concierge: None,
        wizard: None,
        mcp: None,
        archive: None,
        warehouse: None,
        fleet: None,
        disk: Disk::default(),
        developers: Default::default(),
        skills: Default::default(),
        apps: Default::default(),
        patrol: None,
        engineer: None,
    }
}

fn docker(factory: &str, cmd: &str) -> String {
    format!("incus exec {factory} --cwd /home/tehas -- runuser -u tehas -- docker {cmd}")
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
fn host(total: u64, free: u64, held: u64) -> Host {
    let h = Host::default();
    h.answer(
        "incus storage get default source",
        0,
        &format!("{SOURCE}\n"),
    );
    h.answer(&format!("df -Pk -- {SOURCE}"), 0, &df(total, free));
    for f in ["acme-web", "acme-docs"] {
        h.answer(
            &format!("incus query /1.0/instances/{f}/state"),
            0,
            &format!(r#"{{"status":"Running","disk":{{"root":{{"usage":{held},"total":0}}}}}}"#),
        );
        let (ps, stats) = if f == "acme-web" {
            (PS, STATS)
        } else {
            ("", "")
        };
        h.answer(&docker(f, "ps"), 0, ps);
        h.answer(&docker(f, "stats"), 0, stats);
        h.answer(&tehas(f, "api --json"), 0, API_CLEAN);
    }
    h
}

/// Whether `factory` was asked anything of tehas but the read's `tehas api`
/// and `tehas disk --cycles`.
fn asked_more(h: &Host, factory: &str) -> bool {
    let reads = [
        tehas(factory, "api --json"),
        tehas(factory, "disk --cycles --json"),
    ];
    h.calls
        .borrow()
        .iter()
        .any(|c| c.starts_with(&tehas(factory, "")) && !reads.contains(c))
}

/// The factory's cleaner, as the guard runs it in `factory`'s machine.
fn cleaner(factory: &str) -> String {
    format!(
        "incus exec {factory} --cwd /home/tehas -- runuser -u tehas -- timeout --kill-after=30s 1500 \
         env HOME=/home/tehas /home/tehas/tehas/bin/tehasbot clean"
    )
}

/// A disk of 1000 GiB at `percent` in use: big enough that no floor fires.
fn at(percent: u64) -> Host {
    let total = 1000 * GIB;
    host(total, total * (100 - percent) / 100, 100 * GIB)
}

fn said(f: &Finding, text: &str) -> bool {
    f.lines.iter().any(|l| l.contains(text))
}

fn steps(prune: State, hold: State, pause: State) -> Steps {
    Steps { prune, hold, pause }
}

use State::{Off, On, Unknown};

/// Each line, crossed on a fake host, gives a finding that says so.
#[test]
fn each_line_crossed_is_said() {
    let s = settings();
    for (percent, want, line) in [
        (60, steps(Off, Off, Off), "prune: off"),
        (76, steps(On, Off, Off), "prune: on"),
        (86, steps(On, On, Off), "hold: on"),
        (93, steps(On, On, On), "pause: on"),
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
    assert_eq!(f.steps, steps(On, Off, Off), "{:#?}", f.lines);
    let f = disk::read(&host(total, 7 * GIB, 10 * GIB), &settings(), T, None);
    assert_eq!(f.steps, steps(On, On, On), "{:#?}", f.lines);
}

/// The reading is of the file system that holds the pool, never of `/`.
#[test]
fn the_pool_s_file_system_is_read_not_root() {
    let h = at(50);
    let f = disk::read(&h, &settings(), T, None);
    assert!(h.ran("incus storage get default source"));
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
        steps: steps(On, On, Off),
        ..disk::read(&at(86), &s, T - 60, None)
    };
    let f = disk::read(&at(82), &s, T, Some(&on));
    assert_eq!(f.steps.hold, On, "82% is above hold's undo line of 80%");
    let f = disk::read(&at(80), &s, T, Some(&on));
    assert_eq!(f.steps.hold, Off, "{:#?}", f.lines);
    // The same 82% with the step off before stays off: no line was crossed.
    let off = Finding {
        steps: steps(On, Off, Off),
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
    h.answer("incus storage get default source", 1, "");
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(f.steps, steps(Unknown, Unknown, Unknown));
    assert!(f.fs.is_none());
    assert!(said(&f, "the disk could not be read"), "{:#?}", f.lines);
    assert!(said(&f, "could not read: pool default"), "{:#?}", f.lines);
    assert!(!said(&f, ": off"), "{:#?}", f.lines);

    let h = at(50);
    h.answer(&format!("df -Pk -- {SOURCE}"), 0, "Filesystem\n");
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(f.steps, steps(Unknown, Unknown, Unknown));
}

/// A turn that cannot read the disk does not lift a step that was on: the
/// next reading between the lines keeps the undo-line rule.
#[test]
fn a_step_on_stays_on_across_an_unread_turn() {
    let s = settings();
    let on = disk::read(&at(86), &s, T - 120, None);
    assert_eq!(on.steps, steps(On, On, Off), "{:#?}", on.lines);
    let h = at(50);
    h.answer("incus storage get default source", 1, "");
    let unread = disk::read(&h, &s, T - 60, Some(&on));
    assert_eq!(unread.steps, steps(Unknown, Unknown, Unknown));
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
    assert_eq!(f.steps, steps(Off, Off, Off), "{:#?}", f.lines);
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
    assert_eq!(f.steps, steps(On, On, Off), "{:#?}", f.lines);
    let f = disk::read_after(&at(60), &s, T, Err("disk.json: expected value"));
    assert_eq!(f.steps, steps(Off, Off, Off), "{:#?}", f.lines);
}

/// A failed `docker stats` is a failure in the finding, never "nothing
/// wrote": no writer is named and the finding says who writes is unknown.
#[test]
fn a_failed_docker_stats_says_it_could_not_read() {
    let h = at(50);
    h.answer(&docker("acme-web", "stats"), 1, "");
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(f.writer, None);
    assert!(
        said(
            &f,
            "who writes is unknown in acme-web: docker stats could not be read"
        ),
        "{:#?}",
        f.lines
    );
    assert!(!said(&f, "no container wrote"), "{:#?}", f.lines);
    assert!(
        f.unread
            .iter()
            .any(|u| u.starts_with("acme-web: docker stats")),
        "{:#?}",
        f.unread
    );
    let web = f.factories.iter().find(|x| x.name == "acme-web").unwrap();
    assert!(!web.stats_read);
    assert!(web.containers.iter().all(|c| c.written.is_none()));
}

/// A failed `docker ps` leaves no containers to count even when `docker
/// stats` answers. That is not "nothing wrote" either: no writer is named and
/// the finding says who writes is unknown.
#[test]
fn a_failed_docker_ps_with_stats_answering_says_who_writes_is_unknown() {
    let h = at(50);
    h.answer(&docker("acme-web", "ps"), 1, "");
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(f.writer, None);
    assert!(
        said(
            &f,
            "who writes is unknown in acme-web: docker ps could not be read"
        ),
        "{:#?}",
        f.lines
    );
    assert!(!said(&f, "no container wrote"), "{:#?}", f.lines);
    assert!(!said(&f, "acme-docs: docker"), "{:#?}", f.lines);
    assert!(
        f.unread
            .iter()
            .any(|u| u.starts_with("acme-web: docker ps")),
        "{:#?}",
        f.unread
    );
    let web = f.factories.iter().find(|x| x.name == "acme-web").unwrap();
    assert!(!web.ps_read);
    assert!(web.stats_read);
    assert!(web.containers.is_empty());
}

/// When every container is known and none wrote, the finding says so.
#[test]
fn nothing_written_with_everything_read_says_no_container_wrote() {
    let h = at(50);
    h.answer(
        &docker("acme-web", "stats"),
        0,
        "acme-web-issue-12\t1.2GB / 0B\nacme-web-docs\t3MB / 0B\n",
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
        ("acme-web", "acme-web-issue-12")
    );
    assert_eq!(w.written, 34_700_000_000);
    assert_eq!(w.since, None);
    assert!(
        said(&f, "writing most: acme-web's acme-web-issue-12"),
        "{:#?}",
        f.lines
    );

    // A minute later the docs server wrote 1 GB more, the cycle nothing.
    let h = at(50);
    h.answer(
        &docker("acme-web", "stats"),
        0,
        "acme-web-issue-12\t1.2GB / 34.7GB\nacme-web-docs\t3MB / 1.12GB\n",
    );
    let next = disk::read(&h, &s, T, Some(&f));
    let w = next.writer.expect("a writer");
    assert_eq!(w.container, "acme-web-docs");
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
    h.answer(
        "incus query /1.0/instances/acme-docs/state",
        0,
        r#"{"disk":{}}"#,
    );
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

/// The reading acts on nothing: every call it makes is a read, whatever the
/// lines call for. The actions are [`disk::act`]'s, and below the prune line
/// it takes none either.
#[test]
fn nothing_is_acted_on() {
    let h = at(95);
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(f.steps, steps(On, On, On));
    let h2 = at(60);
    let mut quiet = disk::read(&h2, &settings(), T, None);
    assert!(disk::act(&h2, &settings(), &mut quiet));
    assert!(quiet.actions.is_empty());
    let reads = [
        "incus storage get default source",
        &format!("df -Pk -- {SOURCE}"),
        "incus query /1.0/instances/",
        &tehas("acme-web", "api --json"),
        &tehas("acme-docs", "api --json"),
        &docker("acme-web", "ps --size"),
        &docker("acme-web", "stats --no-stream"),
        &docker("acme-docs", "ps --size"),
        &docker("acme-docs", "stats --no-stream"),
    ];
    for call in h.calls.borrow().iter().chain(h2.calls.borrow().iter()) {
        assert!(
            reads.iter().any(|r| call.starts_with(r)),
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
fn docker_sizes_read_in_bytes() {
    for (text, want) in [
        ("0B", Some(0)),
        ("512B", Some(512)),
        ("1.2kB", Some(1200)),
        ("11.5GB", Some(11_500_000_000)),
        ("34.7GB", Some(34_700_000_000)),
        ("2TB", Some(2_000_000_000_000)),
        ("512MiB", Some(512 * 1024 * 1024)),
        ("1.5GiB", Some(1_610_612_736)),
        ("12", None),
        ("GB", None),
        ("-1GB", None),
        ("1.2 bananas", None),
        ("", None),
    ] {
        assert_eq!(disk::bytes(text), want, "{text:?}");
    }
}

#[test]
fn docker_lines_parse_or_are_refused() {
    assert_eq!(
        disk::parse_ps(PS).unwrap(),
        vec![
            ("acme-web-issue-12".to_owned(), 2_100_000_000),
            ("acme-web-docs".to_owned(), 12_000_000),
        ]
    );
    assert!(disk::parse_ps("acme-web-docs 12MB\n").is_err());
    assert_eq!(
        disk::parse_stats("acme-web-issue-12\t1.2GB / 34.7GB\nstarting\t-- / --\n").unwrap(),
        vec![
            ("acme-web-issue-12".to_owned(), Some(34_700_000_000)),
            ("starting".to_owned(), None),
        ]
    );
    assert!(disk::parse_stats("acme-web-issue-12\tlots\n").is_err());
    assert_eq!(disk::parse_ps("").unwrap(), vec![]);
}

/// A docker line that does not parse makes that read a failure, not a
/// shorter list.
#[test]
fn a_docker_answer_that_does_not_parse_is_unread() {
    let h = at(50);
    h.answer(&docker("acme-docs", "ps"), 0, "garbage\n");
    let f = disk::read(&h, &settings(), T, None);
    assert!(
        f.unread
            .iter()
            .any(|u| u.starts_with("acme-docs: docker ps")),
        "{:#?}",
        f.unread
    );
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

/// The binary takes only `--once`, and refuses malformed settings with 78
/// before it reads anything.
#[test]
fn the_command_takes_once_and_fails_closed() {
    let bin = env!("CARGO_BIN_EXE_industry");
    let dir = testing::TestDir::new("industry-disk-cli");
    let d = dir.display().to_string();
    let run = |args: &[&str]| {
        std::process::Command::new(bin)
            .args(args)
            .env_clear()
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(
        run(&["disk", "guard", "--repo", &d, "--state", &d]),
        Some(64)
    );
    assert_eq!(
        run(&["disk", "guard", "--once", "--repo", &d, "--state", &d]),
        Some(78)
    );
    assert!(!dir.join(disk::FINDING).exists());
}

/// The cleaner's bound is the documented one, 1500 s inside the machine and
/// 1800 s on the `incus` call, never the 25 s a question gets: a prune of a
/// large build cache must not be killed at 25 seconds.
#[test]
fn each_action_is_bounded_by_its_documented_constant() {
    assert_eq!(disk::STEP_TIMEOUT, Duration::from_secs(1500));
    assert_eq!(disk::STEP_BOUND, Duration::from_secs(1800));
    assert!(disk::STEP_BOUND > disk::STEP_TIMEOUT + disk::STEP_KILL_AFTER);

    let h = at(80);
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    let bounds = h.bounds.borrow();
    let acts: Vec<&(String, Duration)> = bounds.iter().collect();
    // One run of the cleaner in each factory, each at the step bound.
    assert_eq!(acts.len(), 2, "{acts:#?}");
    for (line, bound) in acts {
        assert_eq!(*bound, disk::STEP_BOUND, "{line}");
        assert!(
            line.contains(" timeout --kill-after=30s 1500 env "),
            "{line}"
        );
    }
    assert!(h.ran(&cleaner("acme-web")));
    assert!(h.ran(&cleaner("acme-docs")));
}

/// The bound given reaches the child: a command past it is ended at it, not
/// at the bound on a question, and one within it answers.
#[test]
fn the_system_runner_keeps_the_bound_it_is_given() {
    let r = industry::create::System;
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

/// With the prune step on, each factory runs its own cleaner as its user,
/// and the finding says what it freed. Industry makes no Docker call of its
/// own to clean: the only Docker calls are the reads of who writes.
#[test]
fn the_prune_step_runs_each_factory_s_cleaner() {
    let h = at(80);
    h.answer(
        &cleaner("acme-web"),
        0,
        "clean: removed /home/tehas/tehas/tmp/dl/x: download, 5 bytes\nclean: freed 6400000000 bytes\n",
    );
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert_eq!(f.steps, steps(On, Off, Off));
    let before = h.calls.borrow().len();
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    assert_eq!(f.acted, Some(T));
    assert_eq!(f.actions.len(), 2, "{:#?}", f.actions);
    let web = f.actions.iter().find(|a| a.factory == "acme-web").unwrap();
    assert_eq!(web.act, Act::Clean);
    assert_eq!(
        web.outcome,
        Outcome::Done("clean: freed 6400000000 bytes".to_owned())
    );
    let docs = f.actions.iter().find(|a| a.factory == "acme-docs").unwrap();
    assert_eq!(
        docs.outcome,
        Outcome::Done("the cleaner said nothing".to_owned())
    );
    assert!(
        said(&f, "acme-web: clean (tehasbot clean): done: clean: freed"),
        "{:#?}",
        f.lines
    );
    let acted: Vec<String> = h.calls.borrow()[before..].to_vec();
    assert_eq!(
        acted,
        vec![cleaner("acme-docs"), cleaner("acme-web")],
        "the read's tehas api is the one the cleaner goes by"
    );
    for call in h.calls.borrow().iter() {
        let words: Vec<&str> = call.split_whitespace().collect();
        if words.contains(&"docker") {
            assert!(
                call.starts_with(&docker("acme-web", "ps --size"))
                    || call.starts_with(&docker("acme-web", "stats --no-stream"))
                    || call.starts_with(&docker("acme-docs", "ps --size"))
                    || call.starts_with(&docker("acme-docs", "stats --no-stream")),
                "a Docker call that is no read: {call}"
            );
        }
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
    h.answer(
        &cleaner("acme-docs"),
        1,
        "clean: warning: step 2 failed\nclean: freed 5 bytes\n",
    );
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert!(!disk::act(&h, &s, &mut f));
    let docs = f.actions.iter().find(|a| a.factory == "acme-docs").unwrap();
    assert!(
        matches!(&docs.outcome, Outcome::Failed(l) if l.contains("exit 1") && l.ends_with("clean: freed 5 bytes")),
        "{docs:?}"
    );
    assert!(h.ran(&cleaner("acme-web")));
    assert!(
        said(
            &f,
            "acme-docs: clean (tehasbot clean): failed: tehasbot clean: exit 1"
        ),
        "{:#?}",
        f.lines
    );
}

/// A run `timeout` ended says it did not finish in its bound.
#[test]
fn a_clean_that_outlives_its_bound_says_so() {
    for code in [124, 137] {
        let h = at(80);
        h.answer(&cleaner("acme-web"), code, "");
        let s = settings();
        let mut f = disk::read(&h, &s, T, None);
        assert!(!disk::act(&h, &s, &mut f));
        assert!(said(&f, "did not finish in 1500 s"), "{:#?}", f.lines);
    }
}

/// Another run of the cleaner holding its lock, as the factory's own timer
/// does each hour, changes nothing and is no failure.
#[test]
fn a_cleaner_already_running_is_no_failure() {
    let h = at(80);
    h.answer(&cleaner("acme-web"), 3, "");
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    assert!(said(&f, "holds its lock"), "{:#?}", f.lines);
}

/// A factory whose tehas does not list `clean` is asked nothing but
/// `tehas api`, and is said; one whose `tehas api` cannot be read is a
/// failure and is not cleaned either. Neither stops the other factory.
#[test]
fn only_a_factory_with_the_cleaner_is_cleaned() {
    let s = settings();
    let h = at(80);
    h.answer(&tehas("acme-web", "api --json"), 0, API_OLD);
    let mut f = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    assert!(!h.ran(&cleaner("acme-web")));
    assert!(h.ran(&cleaner("acme-docs")));
    assert!(
        said(
            &f,
            r#"acme-web: clean (tehasbot clean): not run: its tehas does not list the feature "clean""#
        ),
        "{:#?}",
        f.lines
    );

    let h = at(80);
    h.answer(&tehas("acme-web", "api --json"), 1, "");
    let mut f = disk::read(&h, &s, T, None);
    assert!(!disk::act(&h, &s, &mut f));
    assert!(!h.ran(&cleaner("acme-web")));
    assert!(h.ran(&cleaner("acme-docs")));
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
    assert!(!disk::due(&steps(Off, Off, Off), None, T));
    assert!(!disk::due(&steps(Unknown, Unknown, Unknown), None, T));
    assert!(disk::due(&steps(On, Off, Off), None, T));
    assert!(!disk::due(&steps(On, Off, Off), Some(T - 60), T));
    assert!(disk::due(
        &steps(On, Off, Off),
        Some(T - disk::ACT_AGAIN),
        T
    ));

    let s = settings();
    let h = at(50);
    h.answer("incus storage get default source", 1, "");
    let mut f = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut f));
    assert!(f.actions.is_empty());
    assert!(h.bounds.borrow().is_empty());

    let h = at(80);
    let mut first = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut first));
    let h = at(80);
    let mut next = disk::read(&h, &s, T + 60, Some(&first));
    assert_eq!(next.acted, Some(T));
    assert!(disk::act(&h, &s, &mut next));
    assert!(next.actions.is_empty());
    assert!(!h.ran(&cleaner("acme-web")));
}

/// The actions are kept in the finding and read back; a finding written
/// before there were actions still reads, and so does one a guard before
/// #828 wrote, with its own prune and image actions and image listings.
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

    let mut earlier: serde_json::Value = serde_json::from_str(&text).unwrap();
    earlier["actions"][0]["act"] = "prune".into();
    earlier["actions"][1]["act"] = "images".into();
    earlier["factories"][0]["images"] = serde_json::json!([{"repository": "tehas/pi-rukas",
        "tag": "release-v0.24.6", "id": "sha256:aaa",
        "created": "2026-11-04 10:00:00 +0000 UTC", "bytes": 11_500_000_000_u64}]);
    earlier["factories"][0]["images_read"] = true.into();
    let back: Finding = serde_json::from_value(earlier).unwrap();
    assert_eq!(back.actions[0].act, Act::Earlier);
    assert_eq!(back.actions[1].act, Act::Earlier);
    assert!(
        disk::lines(&s.disk, &back)
            .iter()
            .any(|l| l.contains("an earlier guard's action"))
    );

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
    h.answer("incus storage get default source", 1, "");
    let unread = disk::read(&h, &settings(), T, None);
    let hold = disk::hold(Ok(Some(&unread)), T);
    assert!(hold.holding && hold.fs.is_none(), "{hold:?}");
    assert!(hold.why.contains("could not read"), "{hold:?}");
    assert_eq!(hold.pause, Some(State::Unknown), "{hold:?}");

    let hold = disk::hold(Err("disk.json: EOF"), T);
    assert!(
        hold.holding && hold.why.contains("disk.json: EOF"),
        "{hold:?}"
    );
    assert_eq!(hold.pause, Some(State::Unknown), "{hold:?}");

    let hold = disk::hold(Ok(None), T);
    assert!(!hold.holding && hold.at.is_none(), "{hold:?}");
    assert_eq!(hold.pause, None, "{hold:?}");
}

/// The hold carries the finding's pause step, so the workshop can say it is
/// on while nothing is frozen yet, and the status says it as a word.
#[test]
fn the_hold_carries_the_pause_step() {
    let h = at(50);
    let mut f = disk::read(&h, &settings(), T, None);
    f.steps = steps(State::Off, State::Off, State::On);
    let hold = disk::hold(Ok(Some(&f)), T);
    assert_eq!(hold.pause, Some(State::On), "{hold:?}");
    let json = serde_json::to_value(&hold).unwrap();
    assert_eq!(json["pause"], "on", "{json}");
    // A status written before the step was carried still reads.
    let mut old = json.clone();
    old.as_object_mut().unwrap().remove("pause");
    let back: disk::Hold = serde_json::from_value(old).unwrap();
    assert_eq!(back.pause, None);
}

/// A stale finding is told from a fresh one, and keeps what it said: a hold
/// the guard set stays until a turn of the guard lifts it, and a stale
/// finding of room makes no hold.
#[test]
fn a_stale_finding_keeps_what_it_said_and_says_it_is_stale() {
    let on = disk::read(&at(90), &settings(), T, None);
    let later = T + disk::STALE_AFTER + 1;
    let hold = disk::hold(Ok(Some(&on)), later);
    assert!(hold.holding && hold.stale, "{hold:?}");
    assert!(hold.why.contains("it may have stopped"), "{hold:?}");
    assert_eq!(hold.at, Some(T));

    let off = disk::read(&at(50), &settings(), T, None);
    let hold = disk::hold(Ok(Some(&off)), later);
    assert!(!hold.holding && hold.stale, "{hold:?}");
    assert!(!disk::hold(Ok(Some(&off)), T + 60).stale);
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

// The pause: freeze the writer's cycle, thaw what the guard froze.

/// `tehas <args>` as `factory`'s user, as the guard runs it.
fn tehas(factory: &str, args: &str) -> String {
    format!(
        "incus exec {factory} --cwd /home/tehas -- runuser -u tehas -- /home/tehas/tehas/bin/tehas {args}"
    )
}

/// tehas's own answer of a freeze that took, from the vendored samples. It is
/// about #7; [`frozen`] puts it on another issue.
const FREEZE_SAMPLE: &str = include_str!("../../../../vendor/tehas/api/freeze.frozen.json");

/// [`FREEZE_SAMPLE`] about `issue`.
fn frozen(issue: u64) -> String {
    let same = FREEZE_SAMPLE.replace("\"issue\": 7,", &format!("\"issue\": {issue},"));
    assert_ne!(same, FREEZE_SAMPLE, "the sample is no longer about #7");
    same
}
const THAWED: &str = r#"{"api": 1, "issue": 12, "running": true, "asked": false, "frozen": false}"#;
const API_FREEZE: &str =
    r#"{"api": 1, "repo": "acme/web", "features": ["status", "limit", "freeze"]}"#;
const API_OLD: &str = r#"{"api": 1, "repo": "acme/web", "features": ["status", "limit"]}"#;

/// A host at `percent` in use on which acme-web runs the cycle of #12 in
/// its container `tehas-work-12`, which has written `gb` GB, and acme-docs
/// the cycle of #7, which has written 1 GB. Both factories have `freeze`.
fn cycles(h: &Host, percent: u64, gb: u64) {
    let total = 1000 * GIB;
    h.answer(
        &format!("df -Pk -- {SOURCE}"),
        0,
        &df(total, total * (100 - percent) / 100),
    );
    h.answer(
        &docker("acme-web", "ps"),
        0,
        "tehas-work-12\t2.1GB (virtual 13.6GB)\nacme-web-docs\t12MB (virtual 300MB)\n",
    );
    h.answer(
        &docker("acme-web", "stats"),
        0,
        &format!("tehas-work-12\t1.2GB / {gb}GB\nacme-web-docs\t3MB / 120MB\n"),
    );
    h.answer(
        &docker("acme-docs", "ps"),
        0,
        "tehas-work-7\t1GB (virtual 9GB)\n",
    );
    h.answer(
        &docker("acme-docs", "stats"),
        0,
        "tehas-work-7\t1MB / 1GB\n",
    );
    for f in ["acme-web", "acme-docs"] {
        h.answer(&tehas(f, "api --json"), 0, API_FREEZE);
    }
    h.answer(&tehas("acme-web", "freeze 12 --json"), 0, &frozen(12));
    h.answer(&tehas("acme-web", "thaw 12 --json"), 0, THAWED);
}

/// One turn as the guard's unit takes it: read, then freeze or thaw.
fn turn(h: &Host, s: &Settings, at: i64, last: Option<&Finding>) -> (Finding, bool) {
    let mut f = disk::read(h, s, at, last);
    let ok = disk::guard(h, s, &mut f);
    (f, ok)
}

fn frozen_issues(f: &Finding) -> Vec<(String, u64)> {
    f.frozen
        .iter()
        .map(|z| (z.factory.clone(), z.issue))
        .collect()
}

/// Nothing the guard runs stops, kills, removes or pauses a container by
/// itself, and no cycle is stopped: the pause is `tehas freeze` alone.
fn no_stop_in(h: &Host) {
    for call in h.calls.borrow().iter() {
        let words: Vec<&str> = call.split_whitespace().collect();
        for w in ["pause", "unpause", "stop", "kill", "rm", "drain", "limit"] {
            assert!(!words.contains(&w), "{w} in {call}");
        }
        if call.contains("/tehas/bin/tehas ") {
            let after = call.split("/tehas/bin/tehas ").nth(1).unwrap();
            assert!(
                [
                    "api --json",
                    "disk --cycles --json",
                    "freeze 12 --json",
                    "thaw 12 --json"
                ]
                .contains(&after),
                "{call}"
            );
        }
    }
}

/// 90, 93, 90, 88, 87, 90% in use: the pause step goes off, on, stays on
/// between its lines, lifts at its undo line, and stays off. The writer's
/// cycle is frozen once when the step goes on and thawed once when it lifts.
#[test]
fn the_pause_freezes_the_writer_and_thaws_it_at_the_undo_line() {
    let s = settings();
    let h = at(50);
    let mut last: Option<Finding> = None;
    let want = [
        (90, Off, 0, 0),
        (93, On, 1, 0),
        (90, On, 1, 0),
        (88, On, 1, 0),
        (87, Off, 1, 1),
        (90, Off, 1, 1),
    ];
    for (n, (percent, pause, freezes, thaws)) in want.into_iter().enumerate() {
        let gb = 10 + 5 * n as u64;
        cycles(&h, percent, gb);
        let (f, ok) = turn(&h, &s, T + 60 * n as i64, last.as_ref());
        assert!(ok, "{percent}%: {:#?}", f.lines);
        assert_eq!(f.steps.pause, pause, "{percent}%: {:#?}", f.lines);
        assert_eq!(
            h.count(&tehas("acme-web", "freeze 12")),
            freezes,
            "{percent}%"
        );
        assert_eq!(h.count(&tehas("acme-web", "thaw 12")), thaws, "{percent}%");
        let held = if pause == On {
            vec![("acme-web".to_owned(), 12)]
        } else {
            vec![]
        };
        assert_eq!(frozen_issues(&f), held, "{percent}%: {:#?}", f.lines);
        last = Some(f);
    }
    // Neither the other factory's cycle nor anything else was asked.
    assert_eq!(h.count(&tehas("acme-docs", "freeze")), 0);
    assert_eq!(h.count(&tehas("acme-docs", "thaw")), 0);
    no_stop_in(&h);
}

/// The turn that froze says so, records when, and the next turns say the
/// cycle is frozen; the thaw is said too.
#[test]
fn freezes_and_thaws_are_said_and_recorded() {
    let s = settings();
    let h = at(50);
    cycles(&h, 93, 10);
    let (f, _) = turn(&h, &s, T, None);
    assert_eq!(
        f.frozen,
        vec![Frozen {
            factory: "acme-web".to_owned(),
            issue: 12,
            container: "tehas-work-12".to_owned(),
            at: T,
        }]
    );
    assert_eq!(f.freezes.len(), 1);
    assert_eq!(f.freezes[0].hand, Hand::Freeze);
    assert!(
        said(&f, "acme-web: freeze #12 (tehas-work-12): done: frozen"),
        "{:#?}",
        f.lines
    );
    assert!(said(&f, "#12 (tehas-work-12) is frozen by the disk guard"));

    // What was frozen reaches the loop's hold, and from it the status.
    let hold = disk::hold(Ok(Some(&f)), T);
    assert_eq!(hold.frozen, f.frozen);
    assert_eq!(
        hold.freezes,
        ["acme-web: freeze #12 (tehas-work-12): done: frozen"]
    );

    cycles(&h, 80, 11);
    let (g, _) = turn(&h, &s, T + 60, Some(&f));
    assert!(g.frozen.is_empty());
    assert!(
        said(&g, "acme-web: thaw #12 (tehas-work-12): done: thawed"),
        "{:#?}",
        g.lines
    );
}

/// A turn that cannot read the disk keeps what is frozen: unknown is not
/// room. It freezes nothing more either.
#[test]
fn an_unknown_disk_keeps_the_freeze() {
    let s = settings();
    let h = at(50);
    cycles(&h, 93, 10);
    let (f, _) = turn(&h, &s, T, None);
    assert_eq!(frozen_issues(&f), [("acme-web".to_owned(), 12)]);
    h.answer(&format!("df -Pk -- {SOURCE}"), 1, "");
    let (g, _) = turn(&h, &s, T + 60, Some(&f));
    assert_eq!(g.steps.pause, Unknown);
    assert_eq!(g.frozen, f.frozen);
    assert!(g.freezes.is_empty());
    assert!(
        said(&g, "what the guard froze stays frozen"),
        "{:#?}",
        g.lines
    );
    assert_eq!(h.count(&tehas("acme-web", "thaw")), 0);
    // And the disk read back under the undo line thaws it.
    cycles(&h, 80, 12);
    let (k, _) = turn(&h, &s, T + 120, Some(&g));
    assert!(k.frozen.is_empty());
    assert_eq!(h.count(&tehas("acme-web", "thaw 12")), 1);
}

/// A factory whose tehas does not list `freeze` is asked nothing but
/// `tehas api`, and one line says why its writer was not frozen.
#[test]
fn a_factory_without_freeze_gets_no_command() {
    let s = settings();
    let h = at(50);
    cycles(&h, 93, 10);
    h.answer(&tehas("acme-web", "api --json"), 0, API_OLD);
    let (f, ok) = turn(&h, &s, T, None);
    assert!(ok, "a factory without the feature is not a failure");
    assert!(f.frozen.is_empty());
    assert_eq!(h.count(&tehas("acme-web", "freeze")), 0);
    let lines: Vec<&String> = f
        .lines
        .iter()
        .filter(|l| l.contains("\"freeze\""))
        .collect();
    assert_eq!(lines.len(), 1, "{:#?}", f.lines);
    assert!(lines[0].contains("not run"), "{lines:?}");
    no_stop_in(&h);
}

/// A writer whose container is not named as a cycle's freezes nothing, and
/// a line says why. Nothing is asked of the factory.
#[test]
fn a_writer_that_is_no_cycle_freezes_nothing() {
    let s = settings();
    // The fixture's writer, acme-web-issue-12, is not `tehas-work-<n>`.
    let h = at(93);
    let (f, ok) = turn(&h, &s, T, None);
    assert!(ok);
    assert_eq!(f.steps.pause, On);
    assert!(f.frozen.is_empty());
    assert!(
        said(&f, "acme-web: freeze acme-web-issue-12: not run"),
        "{:#?}",
        f.lines
    );
    assert!(!asked_more(&h, "acme-web"));
}

/// No writer known with the pause step on freezes nothing, and says so.
#[test]
fn no_writer_freezes_nothing() {
    let s = settings();
    let h = at(93);
    h.answer(&docker("acme-web", "stats"), 1, "");
    let (f, _) = turn(&h, &s, T, None);
    assert_eq!(f.writer, None);
    assert!(f.frozen.is_empty());
    assert!(
        said(&f, "nothing is frozen: no writer is known"),
        "{:#?}",
        f.lines
    );
    assert!(!asked_more(&h, "acme-web"));
}

/// The guard thaws only what it froze: a cycle frozen by someone else, or
/// running unfrozen, is never thawed.
#[test]
fn the_guard_thaws_only_what_it_froze() {
    let s = settings();
    let h = at(50);
    cycles(&h, 80, 10);
    let (f, _) = turn(&h, &s, T, None);
    assert!(f.freezes.is_empty());
    assert!(!asked_more(&h, "acme-web"));
    assert!(!asked_more(&h, "acme-docs"));

    // The pure decision, with acme-web's #12 frozen by the guard.
    let mine = Frozen {
        factory: "acme-web".to_owned(),
        issue: 12,
        container: "tehas-work-12".to_owned(),
        at: T,
    };
    assert_eq!(
        disk::moves(Off, None, std::slice::from_ref(&mine), &f.factories),
        vec![Move::Thaw {
            frozen: mine.clone(),
            ended: false
        }]
    );
    assert_eq!(disk::moves(Off, None, &[], &f.factories), vec![]);
    assert_eq!(
        disk::moves(
            Unknown,
            f.writer.as_ref(),
            std::slice::from_ref(&mine),
            &f.factories
        ),
        vec![]
    );
    // On, with the writer frozen already, nothing more.
    assert_eq!(
        disk::moves(
            On,
            f.writer.as_ref(),
            std::slice::from_ref(&mine),
            &f.factories
        ),
        vec![]
    );
}

/// A freeze ends with its cycle: a frozen cycle whose container is gone is
/// thawed, which tehas answers with nothing to do, and forgotten.
#[test]
fn a_freeze_whose_cycle_ended_is_forgotten() {
    let s = settings();
    let h = at(50);
    cycles(&h, 93, 10);
    let (f, _) = turn(&h, &s, T, None);
    assert_eq!(f.frozen.len(), 1);
    h.answer(
        &docker("acme-web", "ps"),
        0,
        "acme-web-docs\t12MB (virtual 300MB)\n",
    );
    h.answer(
        &docker("acme-web", "stats"),
        0,
        "acme-web-docs\t3MB / 120MB\n",
    );
    h.answer(
        &tehas("acme-web", "thaw 12 --json"),
        0,
        r#"{"api": 1, "issue": 12, "running": false, "asked": false, "frozen": false}"#,
    );
    let (g, ok) = turn(&h, &s, T + 60, Some(&f));
    assert!(ok);
    assert_eq!(g.steps.pause, On);
    assert!(g.frozen.is_empty(), "{:#?}", g.lines);
    assert!(said(&g, "its cycle has ended"), "{:#?}", g.lines);
}

/// What tehas answers decides what is recorded: no running cycle records
/// nothing, and an exit of 1, 64 or 78 is a failure that records nothing.
#[test]
fn only_an_asked_freeze_is_recorded() {
    let s = settings();
    let h = at(50);
    cycles(&h, 93, 10);
    h.answer(
        &tehas("acme-web", "freeze 12 --json"),
        0,
        r#"{"api": 1, "issue": 12, "running": false, "asked": false, "frozen": false}"#,
    );
    let (f, ok) = turn(&h, &s, T, None);
    assert!(ok);
    assert!(f.frozen.is_empty());
    assert!(said(&f, "no cycle of #12 is running"), "{:#?}", f.lines);

    for code in [1, 64, 78] {
        h.answer(&tehas("acme-web", "freeze 12 --json"), code, "");
        let (f, ok) = turn(&h, &s, T, None);
        assert!(!ok, "exit {code}");
        assert!(f.frozen.is_empty(), "exit {code}");
        assert!(
            said(&f, "acme-web: freeze #12 (tehas-work-12): failed"),
            "{:#?}",
            f.lines
        );
    }

    // An answer about another issue is not taken for this one.
    h.answer(&tehas("acme-web", "freeze 12 --json"), 0, &frozen(13));
    let (f, ok) = turn(&h, &s, T, None);
    assert!(!ok);
    assert!(f.frozen.is_empty());
}

/// A thaw that fails keeps the freeze for the next turn to try again.
#[test]
fn a_failed_thaw_keeps_the_freeze() {
    let s = settings();
    let h = at(50);
    cycles(&h, 93, 10);
    let (f, _) = turn(&h, &s, T, None);
    cycles(&h, 80, 11);
    h.answer(&tehas("acme-web", "thaw 12 --json"), 1, "");
    let (g, ok) = turn(&h, &s, T + 60, Some(&f));
    assert!(!ok);
    assert_eq!(g.frozen, f.frozen);
    let (k, ok) = turn(&h, &s, T + 120, Some(&g));
    assert!(!ok);
    assert_eq!(k.frozen, f.frozen);
}

/// Only `tehas-work-<issue>` names a cycle's container.
#[test]
fn a_cycle_is_known_by_its_container_s_name() {
    assert_eq!(disk::cycle_issue("tehas-work-12"), Some(12));
    assert_eq!(disk::cycle_issue("tehas-work-1"), Some(1));
    for name in [
        "acme-web-issue-12",
        "tehas-work-",
        "tehas-work-012",
        "tehas-work-0",
        "tehas-work-12a",
        "tehas-work--12",
        "x-tehas-work-12",
        "tehas-work-12 ",
    ] {
        assert_eq!(disk::cycle_issue(name), None, "{name:?}");
    }
}

/// A finding written before the pause, without `frozen` or `freezes`,
/// still reads, as one with nothing frozen.
#[test]
fn an_older_finding_still_reads() {
    let f = disk::read(&at(60), &settings(), T, None);
    let mut v = serde_json::to_value(&f).unwrap();
    let o = v.as_object_mut().unwrap();
    o.remove("frozen");
    o.remove("freezes");
    let back: Finding = serde_json::from_value(v).unwrap();
    assert!(back.frozen.is_empty());
    assert!(back.freezes.is_empty());
}

// The cycles path: a factory whose tehas lists `cycle-writes` is read with
// `tehas disk --cycles --json`, and no Docker call is made inside it.

/// A factory's `tehas api --json` with the cleaner, the freeze and
/// `cycle-writes`.
const API_CYCLES: &str = r#"{"api": 1, "repo": "acme/web", "features": ["status", "limit", "freeze", "clean", "cycle-writes"]}"#;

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
        "generatedAt": "2026-11-12T09:14:07Z",
        "filesystems": [],
        "cycles": {"state": "read", "list": list},
    })
    .to_string()
}

/// [`at`], with acme-web on the cycles path answering `answer`. acme-docs
/// stays on the Docker path.
fn on_cycles(percent: u64, answer: &str) -> Host {
    let h = at(percent);
    h.answer(&tehas("acme-web", "api --json"), 0, API_CYCLES);
    h.answer(&disk_cycles("acme-web"), 0, answer);
    h
}

/// Both factories on the cycles path.
fn all_on_cycles(percent: u64, web: &str, docs: &str) -> Host {
    let h = on_cycles(percent, web);
    h.answer(&tehas("acme-docs", "api --json"), 0, API_CYCLES);
    h.answer(&disk_cycles("acme-docs"), 0, docs);
    h
}

fn docker_calls_in(h: &Host, factory: &str) -> Vec<String> {
    let prefix = format!("incus exec {factory} ");
    h.calls
        .borrow()
        .iter()
        .filter(|c| c.starts_with(&prefix) && c.split_whitespace().any(|w| w == "docker"))
        .cloned()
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
    for call in h.calls.borrow().iter() {
        assert!(!call.contains("--publish"), "{call}");
    }
    let web = f.factories.iter().find(|x| x.name == "acme-web").unwrap();
    assert_eq!(web.via, Via::Cycles);
    assert!(web.ps_read && web.stats_read);
    let issues: Vec<Option<u64>> = web.containers.iter().map(|c| c.issue).collect();
    assert_eq!(issues, [Some(1872), Some(1873)]);
    assert_eq!(web.containers[0].size, Some(1_234_567_890));
    assert_eq!(web.containers[0].written, Some(1_200_000_000));
    let docs = f.factories.iter().find(|x| x.name == "acme-docs").unwrap();
    assert!(docs.containers.is_empty() && docs.ps_read);
    assert!(f.unread.is_empty(), "{:#?}", f.unread);
}

/// The read is bounded by its own constant, past what tehas gives its own
/// calls, and it is the only bounded call of a read.
#[test]
fn the_cycles_read_has_its_own_bound() {
    assert_eq!(disk::CYCLES_BOUND, Duration::from_secs(90));
    let h = all_on_cycles(50, DISK_CYCLES, &cycles_answer(&[]));
    disk::read(&h, &settings(), T, None);
    let bounds = h.bounds.borrow();
    assert_eq!(bounds.len(), 2, "{bounds:?}");
    for (line, bound) in bounds.iter() {
        assert!(line.ends_with("disk --cycles --json"), "{line}");
        assert_eq!(*bound, disk::CYCLES_BOUND, "{line}");
    }
}

/// Each factory takes its own path in one turn: acme-web through tehas,
/// acme-docs, whose tehas has no `cycle-writes`, through Docker still.
#[test]
fn mixed_factories_each_take_their_own_path() {
    let h = on_cycles(50, &cycles_answer(&[(12, Some(GIB), Some(3 * GIB), None)]));
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(docker_calls_in(&h, "acme-web"), Vec::<String>::new());
    assert!(h.ran(&docker("acme-docs", "ps --size")));
    assert!(h.ran(&docker("acme-docs", "stats --no-stream")));
    assert!(!h.ran(&disk_cycles("acme-docs")));
    let via: Vec<(&str, Via)> = f
        .factories
        .iter()
        .map(|x| (x.name.as_str(), x.via))
        .collect();
    assert_eq!(via, [("acme-docs", Via::Docker), ("acme-web", Via::Cycles)]);
    let w = f.writer.unwrap();
    assert_eq!((w.container.as_str(), w.issue), ("tehas-work-12", Some(12)));
}

/// `tehas api` is asked once per factory in a turn: the read asks it, and
/// the cleaner and the freeze go by that answer.
#[test]
fn tehas_api_is_asked_once_per_factory_per_turn() {
    let h = all_on_cycles(
        95,
        &cycles_answer(&[(12, Some(GIB), Some(30 * GIB), None)]),
        &cycles_answer(&[]),
    );
    h.answer(&tehas("acme-web", "freeze 12 --json"), 0, &frozen(12));
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert_eq!(f.steps, steps(On, On, On));
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    assert!(disk::guard(&h, &s, &mut f), "{:#?}", f.lines);
    assert_eq!(f.frozen.len(), 1, "{:#?}", f.lines);
    for factory in ["acme-web", "acme-docs"] {
        assert_eq!(h.count(&tehas(factory, "api --json")), 1, "{factory}");
    }
}

/// A `tehas api` that cannot be read leaves the factory unread: no Docker
/// call in its place, no writer, and the finding says so.
#[test]
fn an_unreadable_tehas_api_reads_nothing_more() {
    let h = all_on_cycles(50, DISK_CYCLES, &cycles_answer(&[]));
    h.answer(&tehas("acme-web", "api --json"), 1, "");
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(docker_calls_in(&h, "acme-web"), Vec::<String>::new());
    assert!(!h.ran(&disk_cycles("acme-web")));
    let web = f.factories.iter().find(|x| x.name == "acme-web").unwrap();
    assert_eq!(web.via, Via::Api);
    assert!(!web.ps_read && !web.stats_read && web.containers.is_empty());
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

/// tehas saying the cycles are unreadable gives no writer and no thaw, and
/// is said, with no Docker call in its place. So is an answer that does not
/// parse, and a read that fails.
#[test]
fn unreadable_cycles_give_no_writer() {
    let unreadable = r#"{"api": 1, "generatedAt": "2026-11-12T09:14:07Z", "filesystems": [],
        "cycles": {"state": "unreadable", "why": "docker ps: no answer in 10 s"}}"#;
    let broken = &cycles_answer(&[(12, None, Some(GIB), None)]);
    for (answer, status, line) in [
        (
            unreadable,
            0,
            "the cycles are unreadable: docker ps: no answer in 10 s",
        ),
        (broken.as_str(), 0, "a figure is null and says no why"),
        ("", 1, "tehas disk --cycles --json: exit 1"),
    ] {
        let h = all_on_cycles(93, &cycles_answer(&[]), &cycles_answer(&[]));
        h.answer(&disk_cycles("acme-web"), status, answer);
        let mine = Frozen {
            factory: "acme-web".to_owned(),
            issue: 12,
            container: "tehas-work-12".to_owned(),
            at: T,
        };
        let mut last = disk::read(&at(93), &settings(), T - 60, None);
        last.frozen = vec![mine];
        let (f, _) = turn(&h, &settings(), T, Some(&last));
        assert_eq!(docker_calls_in(&h, "acme-web"), Vec::<String>::new());
        assert_eq!(f.writer, None, "{line}");
        let web = f.factories.iter().find(|x| x.name == "acme-web").unwrap();
        assert!(!web.ps_read && !web.stats_read, "{line}");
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
        // Not read is not ended: what the guard froze stays frozen.
        assert_eq!(frozen_issues(&f), [("acme-web".to_owned(), 12)], "{line}");
        assert_eq!(h.count(&tehas("acme-web", "thaw")), 0, "{line}");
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
    assert!(f.frozen.is_empty());
    assert!(
        said(
            &f,
            "who writes is unknown in acme-web: what #13 (tehas-work-13) wrote could not be \
             read: blockWrittenBytes: BlockIO was no figure"
        ),
        "{:#?}",
        f.lines
    );
    assert!(!said(&f, "no container wrote"), "{:#?}", f.lines);
    assert!(
        said(&f, "nothing is frozen: no writer is known"),
        "{:#?}",
        f.lines
    );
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
            "acme-web: the writable layer of #1873 (tehas-work-1873) is unknown: writableBytes: \
             docker inspect --size gave no size"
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

/// The pause on the cycles path: the writer is frozen by the issue tehas
/// gave, stays frozen while tehas lists its cycle, and is thawed once the
/// cycle is gone from the list or the step is off.
#[test]
fn the_pause_works_off_the_issue_tehas_gives() {
    let s = settings();
    let writing = cycles_answer(&[(12, Some(GIB), Some(30 * GIB), None)]);
    let h = all_on_cycles(93, &writing, &cycles_answer(&[]));
    h.answer(&tehas("acme-web", "freeze 12 --json"), 0, &frozen(12));
    h.answer(&tehas("acme-web", "thaw 12 --json"), 0, THAWED);
    let (f, ok) = turn(&h, &s, T, None);
    assert!(ok, "{:#?}", f.lines);
    assert_eq!(frozen_issues(&f), [("acme-web".to_owned(), 12)]);
    assert!(
        said(&f, "acme-web: freeze #12 (tehas-work-12): done: frozen"),
        "{:#?}",
        f.lines
    );

    // Still listed, still over the line: kept, nothing more asked.
    let (g, _) = turn(&h, &s, T + 60, Some(&f));
    assert_eq!(frozen_issues(&g), [("acme-web".to_owned(), 12)]);
    assert_eq!(h.count(&tehas("acme-web", "thaw")), 0);

    // The cycle ended: tehas no longer lists it, so the freeze goes with it.
    h.answer(&disk_cycles("acme-web"), 0, &cycles_answer(&[]));
    let (e, ok) = turn(&h, &s, T + 120, Some(&g));
    assert!(ok, "{:#?}", e.lines);
    assert!(e.frozen.is_empty(), "{:#?}", e.lines);
    assert!(
        said(
            &e,
            "acme-web: thaw #12 (tehas-work-12): done: its cycle has ended"
        ),
        "{:#?}",
        e.lines
    );

    // Off: thawed by the undo line.
    let h = all_on_cycles(50, &writing, &cycles_answer(&[]));
    h.answer(&tehas("acme-web", "thaw 12 --json"), 0, THAWED);
    let (t, ok) = turn(&h, &s, T + 180, Some(&g));
    assert!(ok, "{:#?}", t.lines);
    assert!(t.frozen.is_empty());
    assert!(
        said(&t, "acme-web: thaw #12 (tehas-work-12): done: thawed"),
        "{:#?}",
        t.lines
    );
    no_stop_in(&h);
    assert_eq!(docker_calls_in(&h, "acme-web"), Vec::<String>::new());
    assert_eq!(docker_calls_in(&h, "acme-docs"), Vec::<String>::new());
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
