//! `industry disk guard --once` against a fake host (issue #449): what it
//! reads, what it says for each line, what it records, the factory's own
//! cleaner it runs when the prune step is on or a factory stopped a cycle for
//! its disk, its bounds, the hold the loop reads from each finding, and the
//! thaw of what an earlier guard froze. Every answer comes from a string.

use crate::common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use common::Host;
use provision::create::Runner;
use provision::disk::{
    self, Act, Finding, Frozen, Fs, Hand, Outcome, Owed, State, Steps, Stop, Via,
};
use settings::{Disk, Settings};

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
                obeya: None,
                milestones: None,
                release: None,
                alerts: settings::Alerts::default(),
                repo: "acme/web".to_owned(),
                domain: None,
                remanufacture: settings::Remanufacture::default(),
                patrol_product: false,
                om_outbox: None,
                retract_links: None,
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
        refused: Default::default(),
        github: Some(settings::Github { app_id: 1 }),
        concierge: None,
        wizard: None,
        obeya: None,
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
        let cycles = if f == "acme-web" {
            web_cycles()
        } else {
            cycles_answer(&[])
        };
        h.answer(&disk_cycles(f), 0, &cycles);
        h.answer(&tehas(f, "api --json"), 0, API_CYCLES);
        h.answer(&tehas(f, "history --json"), 0, NO_HISTORY);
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
    h.calls.borrow().iter().any(|c| {
        c.starts_with(&tehas(factory, ""))
            && !reads.contains(c)
            && !c.starts_with(&tehas(factory, "history --json"))
    })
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
    h.answer("incus storage get default source", 1, "");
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
    h.answer("incus storage get default source", 1, "");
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
    h.answer(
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
    h.answer(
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
    assert_eq!(f.steps, steps(On, On));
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
        &disk_cycles("acme-web"),
        &disk_cycles("acme-docs"),
        &tehas("acme-web", "history --json"),
        &tehas("acme-docs", "history --json"),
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
    assert_eq!(disk::STEP_BOUND, Duration::from_secs(1800));
    assert!(disk::STEP_BOUND > disk::STEP_TIMEOUT + disk::STEP_KILL_AFTER);

    let h = at(80);
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    let bounds = h.bounds.borrow();
    let acts: Vec<&(String, Duration)> = bounds
        .iter()
        .filter(|(line, _)| !line.ends_with("disk --cycles --json"))
        .collect();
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

/// With the prune step on, each factory runs its own cleaner as its user,
/// and the finding says what it freed. Industry makes no Docker call of its
/// own, to clean or to read.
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
    assert_eq!(f.steps, steps(On, Off));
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
    assert!(!disk::due(&steps(Off, Off), None, T));
    assert!(!disk::due(&steps(Unknown, Unknown), None, T));
    assert!(disk::due(&steps(On, Off), None, T));
    assert!(!disk::due(&steps(On, Off), Some(T - 60), T));
    assert!(disk::due(&steps(On, Off), Some(T - disk::ACT_AGAIN), T));

    let s = settings();
    let h = at(50);
    h.answer("incus storage get default source", 1, "");
    let mut f = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut f));
    assert!(f.actions.is_empty());
    assert!(
        h.bounds
            .borrow()
            .iter()
            .all(|(line, _)| line.ends_with("disk --cycles --json"))
    );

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

// What an earlier guard froze is thawed, and nothing is frozen any more.

/// `tehas <args>` as `factory`'s user, as the guard runs it.
fn tehas(factory: &str, args: &str) -> String {
    format!(
        "incus exec {factory} --cwd /home/tehas -- runuser -u tehas -- /home/tehas/tehas/bin/tehas {args}"
    )
}

const THAWED: &str = r#"{"api": 1, "issue": 12, "running": true, "asked": false, "frozen": false}"#;
/// `cycle-writes` and `history` without `freeze`.
const API_NO_FREEZE: &str =
    r#"{"api": 1, "repo": "acme/web", "features": ["status", "limit", "history", "cycle-writes"]}"#;
const API_OLD: &str = r#"{"api": 1, "repo": "acme/web", "features": ["status", "limit"]}"#;
/// An empty `tehas history --json`.
const NO_HISTORY: &str = r#"{"api": 1, "cycles": [], "next": null}"#;

/// acme-web's #12, as an earlier guard froze it.
fn web_12() -> Frozen {
    Frozen {
        factory: "acme-web".to_owned(),
        issue: 12,
        container: "tehas-work-12".to_owned(),
        at: T - 600,
    }
}

/// A last finding at `percent` in use that holds what an earlier guard
/// froze: acme-web's #12.
fn earlier_froze(s: &Settings, percent: u64) -> Finding {
    Finding {
        frozen: vec![web_12()],
        ..disk::read(&at(percent), s, T - 60, None)
    }
}

/// One turn as the guard's unit takes it: read, thaw, act.
fn turn(h: &Host, s: &Settings, at: i64, last: Option<&Finding>) -> (Finding, bool) {
    let mut f = disk::read(h, s, at, last);
    let thawed = disk::thaw(h, s, &mut f);
    let acted = disk::act(h, s, &mut f);
    (f, thawed && acted)
}

/// Nothing the guard runs freezes, stops, kills, removes or pauses a cycle:
/// it asks tehas only what it reads, the cleaner, and a thaw.
fn no_stop_in(h: &Host) {
    for call in h.calls.borrow().iter() {
        let words: Vec<&str> = call.split_whitespace().collect();
        for w in [
            "freeze", "pause", "unpause", "stop", "kill", "rm", "drain", "limit",
        ] {
            assert!(!words.contains(&w), "{w} in {call}");
        }
        if let Some(after) = call.split("/tehas/bin/tehas ").nth(1) {
            assert!(
                after == "api --json"
                    || after == "disk --cycles --json"
                    || after.starts_with("history --json")
                    || after.starts_with("thaw "),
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
    assert!(f.frozen.is_empty() && f.freezes.is_empty());
    assert!(
        !f.lines.iter().any(|l| l.starts_with("pause")),
        "{:#?}",
        f.lines
    );
    no_stop_in(&h);
}

/// What an earlier guard froze is thawed on the first turn, whatever the
/// disk, said, and forgotten. The hold carries it until then.
#[test]
fn what_an_earlier_guard_froze_is_thawed() {
    let s = settings();
    let last = earlier_froze(&s, 95);
    let hold = disk::hold(Ok(Some(&last)), T - 60);
    assert_eq!(hold.frozen, vec![web_12()]);
    assert!(
        disk::lines(&s.disk, &last)
            .iter()
            .any(|l| l.contains("#12 (tehas-work-12) is frozen by an earlier disk guard")),
    );

    let h = at(95);
    h.answer(&tehas("acme-web", "thaw 12 --json"), 0, THAWED);
    let (f, ok) = turn(&h, &s, T, Some(&last));
    assert!(ok, "{:#?}", f.lines);
    assert!(f.frozen.is_empty());
    assert_eq!(f.freezes.len(), 1);
    assert_eq!(f.freezes[0].hand, Hand::Thaw);
    assert!(
        said(&f, "acme-web: thaw #12 (tehas-work-12): done: thawed"),
        "{:#?}",
        f.lines
    );
    assert_eq!(h.count(&tehas("acme-web", "thaw 12")), 1);
    no_stop_in(&h);

    // The next turn has nothing to thaw.
    let (g, _) = turn(&h, &s, T + 60, Some(&f));
    assert!(g.frozen.is_empty() && g.freezes.is_empty());
    assert_eq!(h.count(&tehas("acme-web", "thaw 12")), 1);
}

/// A frozen cycle that has ended is thawed too, which tehas answers with
/// nothing to do, and the line says its cycle ended.
#[test]
fn a_freeze_whose_cycle_ended_is_forgotten() {
    let s = settings();
    let h = at(50);
    h.answer(&disk_cycles("acme-web"), 0, &cycles_answer(&[]));
    h.answer(
        &tehas("acme-web", "thaw 12 --json"),
        0,
        r#"{"api": 1, "issue": 12, "running": false, "asked": false, "frozen": false}"#,
    );
    let (f, ok) = turn(&h, &s, T, Some(&earlier_froze(&s, 50)));
    assert!(ok);
    assert!(f.frozen.is_empty());
    assert!(said(&f, "its cycle has ended"), "{:#?}", f.lines);
}

/// A thaw that fails, or that tehas answers is still asked, keeps the
/// freeze for the next turn to try again.
#[test]
fn a_failed_thaw_keeps_the_freeze() {
    let s = settings();
    let last = earlier_froze(&s, 50);
    let h = at(50);
    h.answer(&tehas("acme-web", "thaw 12 --json"), 1, "");
    let (f, ok) = turn(&h, &s, T, Some(&last));
    assert!(!ok);
    assert_eq!(f.frozen, last.frozen);
    h.answer(
        &tehas("acme-web", "thaw 12 --json"),
        0,
        r#"{"api": 1, "issue": 12, "running": true, "asked": true, "frozen": true}"#,
    );
    let (g, ok) = turn(&h, &s, T + 60, Some(&f));
    assert!(!ok);
    assert_eq!(g.frozen, last.frozen);
    assert!(said(&g, "the freeze is still asked"), "{:#?}", g.lines);
}

/// A factory whose tehas does not list `freeze` gets no command, and one
/// line says why.
#[test]
fn a_factory_without_freeze_gets_no_command() {
    let s = settings();
    let h = at(50);
    h.answer(&tehas("acme-web", "api --json"), 0, API_NO_FREEZE);
    let (f, ok) = turn(&h, &s, T, Some(&earlier_froze(&s, 50)));
    assert!(ok, "a factory without the feature is not a failure");
    assert_eq!(h.count(&tehas("acme-web", "thaw")), 0);
    assert_eq!(f.frozen.len(), 1);
    assert!(
        said(
            &f,
            r#"thaw #12 (tehas-work-12): not run: its tehas does not list the feature "freeze""#
        ),
        "{:#?}",
        f.lines
    );
}

/// A finding without `frozen`, `freezes`, the history fields, or with the
/// pause step and an earlier guard's freezes, still reads.
#[test]
fn an_older_finding_still_reads() {
    let f = disk::read(&at(60), &settings(), T, None);
    let mut v = serde_json::to_value(&f).unwrap();
    let o = v.as_object_mut().unwrap();
    for key in ["frozen", "freezes", "cursors", "stops", "owed"] {
        o.remove(key);
    }
    let back: Finding = serde_json::from_value(v.clone()).unwrap();
    assert!(back.frozen.is_empty() && back.freezes.is_empty());
    assert!(back.cursors.is_empty() && back.owed.is_empty());

    v["steps"]["pause"] = "on".into();
    v["freezes"] = serde_json::json!([{"factory": "acme-web", "container": "tehas-work-12",
        "issue": 12, "hand": "freeze", "outcome": {"state": "done", "line": "frozen"}}]);
    let back: Finding = serde_json::from_value(v).unwrap();
    assert_eq!(back.steps, steps(Off, Off));
    assert_eq!(back.freezes[0].hand, Hand::Freeze);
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
    serde_json::json!({"api": 1, "cycles": lines, "next": next}).to_string()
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
    h.answer(
        &tehas("acme-web", "history --json --after 1-1-1"),
        0,
        &history(
            &[line(12, T - 30, "disk"), line(13, T - 20, "wall-clock")],
            "5-12-9",
        ),
    );
    h.answer(&cleaner("acme-web"), 0, "clean: freed 9000000000 bytes\n");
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
    assert!(h.ran(&cleaner("acme-web")));
    assert!(!h.ran(&cleaner("acme-docs")));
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
            "acme-web: clean after a disk stop (tehasbot clean): done: clean: freed"
        ),
        "{:#?}",
        f.lines
    );
    no_stop_in(&h);

    // The next turn reads from the new cursor and cleans nothing more.
    let (g, ok) = turn(&h, &s, T + 60, Some(&f));
    assert!(ok, "{:#?}", g.lines);
    assert!(h.ran(&tehas("acme-web", "history --json --after 5-12-9")));
    assert_eq!(h.count(&cleaner("acme-web")), 1);
    assert!(g.stops.is_empty());
}

/// With the prune step on too, the factory is cleaned once that turn, as
/// the prune step's clean, and owes nothing after.
#[test]
fn a_disk_stop_with_the_prune_step_cleans_once() {
    let s = settings();
    let h = at(80);
    h.answer(
        &tehas("acme-web", "history --json --after 1-1-1"),
        0,
        &history(&[line(12, T - 30, "disk")], "5-12-9"),
    );
    let (f, ok) = turn(&h, &s, T, Some(&with_cursors(&s)));
    assert!(ok, "{:#?}", f.lines);
    assert_eq!(h.count(&cleaner("acme-web")), 1);
    assert_eq!(h.count(&cleaner("acme-docs")), 1);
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
    h.answer(
        &tehas("acme-web", "history --json"),
        0,
        &history(&[line(3, T - 2 * disk::ACT_AGAIN, "disk")], "7-3-2"),
    );
    let (f, ok) = turn(&h, &s, T, None);
    assert!(ok, "{:#?}", f.lines);
    assert!(f.stops.is_empty());
    assert!(!h.ran(&cleaner("acme-web")));
    assert_eq!(f.cursors["acme-web"], "7-3-2");

    let h = at(50);
    h.answer(
        &tehas("acme-web", "history --json"),
        0,
        &history(&[line(3, T - 600, "disk")], "7-3-2"),
    );
    let (f, _) = turn(&h, &s, T, None);
    assert_eq!(f.stops.len(), 1);
    assert!(h.ran(&cleaner("acme-web")));
}

/// A clean after a stop that fails is owed, said, and tried again no sooner
/// than an hour later; once done it is settled.
#[test]
fn a_failed_clean_after_a_stop_is_tried_again_in_an_hour() {
    let s = settings();
    let h = at(50);
    h.answer(
        &tehas("acme-web", "history --json --after 1-1-1"),
        0,
        &history(&[line(12, T - 30, "disk")], "5-12-9"),
    );
    h.answer(&cleaner("acme-web"), 1, "clean: step 1 failed\n");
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
    assert_eq!(h.count(&cleaner("acme-web")), 1);
    assert_eq!(g.owed, f.owed);

    h.answer(&cleaner("acme-web"), 0, "clean: freed 5 bytes\n");
    let (k, ok) = turn(&h, &s, T + disk::ACT_AGAIN, Some(&g));
    assert!(ok, "{:#?}", k.lines);
    assert_eq!(h.count(&cleaner("acme-web")), 2);
    assert!(k.owed.is_empty());
}

/// A clean the prune step runs settles what the factory owes, even when the
/// owed run is still waiting out its hour, so it is not cleaned again later.
#[test]
fn a_prune_clean_settles_an_owed_run_not_yet_ready() {
    let s = settings();
    let h = at(50);
    h.answer(
        &tehas("acme-web", "history --json --after 1-1-1"),
        0,
        &history(&[line(12, T - 30, "disk")], "5-12-9"),
    );
    h.answer(&cleaner("acme-web"), 1, "clean: step 1 failed\n");
    let (f, _) = turn(&h, &s, T, Some(&with_cursors(&s)));
    assert_eq!(f.owed.len(), 1);

    let h = at(80);
    let (g, ok) = turn(&h, &s, T + 60, Some(&f));
    assert!(ok, "{:#?}", g.lines);
    assert_eq!(h.count(&cleaner("acme-web")), 1);
    assert!(g.actions.iter().all(|a| a.act == Act::Clean));
    assert!(g.owed.is_empty(), "{:#?}", g.owed);
}

/// A stop in a factory without the cleaner owes nothing: it is said, not
/// run, and settled.
#[test]
fn a_disk_stop_without_the_cleaner_is_settled() {
    let s = settings();
    let h = at(50);
    h.answer(&tehas("acme-web", "api --json"), 0, API_NO_FREEZE);
    h.answer(
        &tehas("acme-web", "history --json --after 1-1-1"),
        0,
        &history(&[line(12, T - 30, "disk")], "5-12-9"),
    );
    let (f, ok) = turn(&h, &s, T, Some(&with_cursors(&s)));
    assert!(ok, "{:#?}", f.lines);
    assert!(!h.ran(&cleaner("acme-web")));
    assert!(f.owed.is_empty());
    assert!(
        said(
            &f,
            r#"clean after a disk stop (tehasbot clean): not run: its tehas does not list the feature "clean""#
        ),
        "{:#?}",
        f.lines
    );
}

/// A history that does not answer is said, keeps its cursor, and cleans
/// nothing; a factory without `history` is said too.
#[test]
fn an_unread_history_keeps_its_cursor() {
    let s = settings();
    let h = at(50);
    h.answer(&tehas("acme-web", "history --json --after 1-1-1"), 1, "");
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
    h.answer(&tehas("acme-docs", "api --json"), 0, API_OLD);
    let (f, _) = turn(&h, &s, T, None);
    assert!(
        f.unread
            .iter()
            .any(|u| u.starts_with(r#"acme-docs: its tehas does not list the feature "history""#)),
        "{:#?}",
        f.unread
    );
    assert!(!h.ran(&tehas("acme-docs", "history")));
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

/// A finding a guard before #1010 wrote, which read Docker itself, still
/// reads: its factories were read by an earlier guard, and its containers
/// have no issue.
#[test]
fn a_finding_from_the_docker_read_still_reads() {
    let f = disk::read(&at(60), &settings(), T, None);
    let mut v = serde_json::to_value(&f).unwrap();
    for factory in v["factories"].as_array_mut().unwrap() {
        let o = factory.as_object_mut().unwrap();
        o.remove("read");
        o.insert("ps_read".to_owned(), true.into());
        o.insert("stats_read".to_owned(), true.into());
        o.insert("via".to_owned(), "docker".into());
        for c in o["containers"].as_array_mut().unwrap() {
            c.as_object_mut().unwrap().remove("issue");
        }
    }
    v["writer"].as_object_mut().unwrap().remove("issue");
    let back: Finding = serde_json::from_value(v.clone()).unwrap();
    assert!(back.factories.iter().all(|x| x.via == Via::Earlier));
    assert_eq!(back.writer.as_ref().unwrap().issue, None);

    // With no `via` at all, as before #828, too.
    for factory in v["factories"].as_array_mut().unwrap() {
        factory.as_object_mut().unwrap().remove("via");
    }
    let back: Finding = serde_json::from_value(v).unwrap();
    assert!(back.factories.iter().all(|x| x.via == Via::Earlier));
}

// The read of who writes: a factory whose tehas lists `cycle-writes` is read
// with `tehas disk --cycles --json`, and no Docker call is made inside it.

/// A factory's `tehas api --json` with the cleaner, the freeze, the history
/// and `cycle-writes`.
const API_CYCLES: &str = r#"{"api": 1, "repo": "acme/web", "features": ["status", "limit", "freeze", "history", "clean", "cycle-writes"]}"#;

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

/// [`at`], with acme-web answering `web` and acme-docs `docs`.
fn all_on_cycles(percent: u64, web: &str, docs: &str) -> Host {
    let h = at(percent);
    h.answer(&disk_cycles("acme-web"), 0, web);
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

/// A factory whose tehas does not list `cycle-writes` is asked nothing more,
/// with no Docker call in its place: who writes there is unknown, and the
/// finding says so. The other factory's writer is still named.
#[test]
fn a_factory_without_cycle_writes_is_asked_nothing_more() {
    let h = all_on_cycles(
        50,
        &cycles_answer(&[(12, Some(GIB), Some(3 * GIB), None)]),
        &cycles_answer(&[]),
    );
    h.answer(&tehas("acme-docs", "api --json"), 0, API_OLD);
    let f = disk::read(&h, &settings(), T, None);
    assert_eq!(docker_calls_in(&h, "acme-docs"), Vec::<String>::new());
    assert!(!h.ran(&disk_cycles("acme-docs")));
    let via: Vec<(&str, Via)> = f
        .factories
        .iter()
        .map(|x| (x.name.as_str(), x.via))
        .collect();
    assert_eq!(
        via,
        [("acme-docs", Via::Feature), ("acme-web", Via::Cycles)]
    );
    assert!(
        said(
            &f,
            r#"who writes is unknown in acme-docs: its tehas api does not list "cycle-writes""#
        ),
        "{:#?}",
        f.lines
    );
    assert!(
        f.unread
            .iter()
            .any(|u| u
                .starts_with(r#"acme-docs: its tehas does not list the feature "cycle-writes""#)),
        "{:#?}",
        f.unread
    );
    let w = f.writer.unwrap();
    assert_eq!((w.container.as_str(), w.issue), ("tehas-work-12", Some(12)));
}

/// `tehas api` is asked once per factory in a turn: the read asks it, and
/// the history, the cleaner and the thaw go by that answer.
#[test]
fn tehas_api_is_asked_once_per_factory_per_turn() {
    let h = all_on_cycles(
        95,
        &cycles_answer(&[(12, Some(GIB), Some(30 * GIB), None)]),
        &cycles_answer(&[]),
    );
    h.answer(&tehas("acme-web", "thaw 12 --json"), 0, THAWED);
    let s = settings();
    let last = disk::read(&at(50), &s, T - 60, None);
    let last = Finding {
        frozen: vec![web_12()],
        ..last
    };
    let mut f = disk::read(&h, &s, T, Some(&last));
    assert_eq!(f.steps, steps(On, On));
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    assert!(disk::thaw(&h, &s, &mut f), "{:#?}", f.lines);
    assert!(f.frozen.is_empty(), "{:#?}", f.lines);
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
        writer: None,
        unread: Vec::new(),
        actions: Vec::new(),
        acted: None,
        frozen: Vec::new(),
        freezes: Vec::new(),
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

/// What an earlier guard froze, and what the last turn did to it, come with
/// the hold, one line each, for `industry status`.
#[test]
fn the_hold_beside_carries_what_an_earlier_guard_froze() {
    let d = testing::TestDir::new("industry-disk-frozen");
    let mut f = guard_wrote(&d, T - 30, 93, On);
    f.frozen = vec![Frozen {
        factory: "acme-web".to_owned(),
        issue: 12,
        container: "tehas-work-12".to_owned(),
        at: T - 30,
    }];
    f.freezes = vec![disk::Freezing {
        factory: "acme-web".to_owned(),
        container: "tehas-work-12".to_owned(),
        issue: Some(12),
        hand: Hand::Freeze,
        outcome: Outcome::Done("frozen".to_owned()),
    }];
    disk::save(&d.join("disk"), &f).unwrap();
    let h = disk::hold_beside(&d.join("loop"), T);
    assert_eq!(h.frozen, f.frozen);
    assert_eq!(
        h.freezes,
        ["acme-web: freeze #12 (tehas-work-12): done: frozen"]
    );
    assert!(
        h.frozen[0]
            .line()
            .starts_with("acme-web: #12 (tehas-work-12) is frozen by an earlier disk guard since"),
        "{h:?}"
    );
}
