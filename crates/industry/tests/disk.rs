//! `industry disk guard --once` against a fake host (issue #449, parts 1 to
//! 3): what it reads, what it says for each line, what it records, the two
//! safe actions it takes when the prune step is on, their bounds, and the
//! hold the loop reads from each finding. Every answer comes from a string.

mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use common::Host;
use industry::create::Runner;
use industry::disk::{self, Act, Finding, Fs, Image, Outcome, State, Steps};
use settings::{Disk, Settings};

const SOURCE: &str = "/srv/pool";
const GIB: u64 = 1024 * 1024 * 1024;
const T: i64 = 1_763_000_000;

const PS: &str = "acme-web-issue-12\t2.1GB (virtual 13.6GB)\nacme-web-docs\t12MB (virtual 300MB)\n";
const STATS: &str = "acme-web-issue-12\t1.2GB / 34.7GB\nacme-web-docs\t3MB / 120MB\n";
const IMAGES: &str = "tehas/pi-rukas\trelease-v0.24.6\tsha256:aaa\t2026-11-04 10:00:00 +0000 UTC\t11.5GB\n\
tehas/pi-rukas\trelease-v0.24.5\tsha256:bbb\t2026-11-03 10:00:00 +0000 UTC\t11.5GB\n";

fn settings() -> Settings {
    let factory = |name: &str| {
        (
            name.to_owned(),
            settings::Factory {
                name: name.to_owned(),
                dir: PathBuf::from(format!("factories/{name}")),
                tag: "v0.8.0".to_owned(),
                pool: "main".to_owned(),
                size: "small".to_owned(),
                priority: decision::Priority::Normal,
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
            },
        )
    };
    Settings {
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
        concierge: None,
        wizard: None,
        mcp: None,
        archive: None,
        warehouse: None,
        fleet: None,
        disk: Disk::default(),
        developers: Default::default(),
        apps: Default::default(),
        patrol: None,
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
        let (ps, stats, images) = if f == "acme-web" {
            (PS, STATS, IMAGES)
        } else {
            ("", "", "")
        };
        h.answer(&docker(f, "ps"), 0, ps);
        h.answer(&docker(f, "ps -aq"), 0, "");
        h.answer(&docker(f, "stats"), 0, stats);
        h.answer(&docker(f, "images"), 0, images);
    }
    h
}

/// The line of one action, as the guard runs it in `factory`'s machine.
fn action(factory: &str, cmd: &str) -> String {
    format!(
        "incus exec {factory} --cwd /home/tehas -- runuser -u tehas -- timeout --kill-after=30s 1500 docker {cmd}"
    )
}

const PRUNE: &str = "builder prune --all --force";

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
        &docker("acme-web", "ps --size"),
        &docker("acme-web", "stats --no-stream"),
        &docker("acme-web", "images --no-trunc"),
        &docker("acme-docs", "ps --size"),
        &docker("acme-docs", "stats --no-stream"),
        &docker("acme-docs", "images --no-trunc"),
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
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "industry-disk-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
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
    std::fs::remove_dir_all(&dir).unwrap();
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
    let images = disk::parse_images(IMAGES).unwrap();
    assert_eq!(images.len(), 2);
    assert_eq!(images[0].tag, "release-v0.24.6");
    assert_eq!(images[0].bytes, 11_500_000_000);
    assert!(disk::parse_images("tehas/sandbox\tv1\n").is_err());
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
    let dir = std::env::temp_dir().join(format!("industry-disk-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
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
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Each action's bound is the documented one, 1500 s inside the machine and
/// 1800 s on the `incus` call, never the 25 s a question gets: a prune of a
/// large build cache must not be killed at 25 seconds.
#[test]
fn each_action_is_bounded_by_its_documented_constant() {
    assert_eq!(disk::STEP_TIMEOUT, Duration::from_secs(1500));
    assert_eq!(disk::STEP_BOUND, Duration::from_secs(1800));
    assert!(disk::STEP_BOUND > disk::STEP_TIMEOUT + disk::STEP_KILL_AFTER);

    let h = at(80);
    h.answer(
        &docker("acme-web", "images"),
        0,
        &format!(
            "{IMAGES}tehas/pi-rukas\trelease-v0.24.4\tsha256:ccc\t2026-11-02 10:00:00 +0000 UTC\t11.5GB\n"
        ),
    );
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    let bounds = h.bounds.borrow();
    let acts: Vec<&(String, Duration)> = bounds.iter().collect();
    // Two prunes and one removal, each at the step bound.
    assert_eq!(acts.len(), 3, "{acts:#?}");
    for (line, bound) in acts {
        assert_eq!(*bound, disk::STEP_BOUND, "{line}");
        assert_ne!(*bound, Duration::from_secs(25), "{line}");
        assert!(
            line.contains(" timeout --kill-after=30s 1500 docker "),
            "{line}"
        );
    }
    assert!(h.ran(&action("acme-web", PRUNE)));
    assert!(h.ran(&action("acme-docs", PRUNE)));
    assert!(h.ran(&action(
        "acme-web",
        "image rm tehas/pi-rukas:release-v0.24.4"
    )));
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

/// With the prune step on, each factory's build cache is pruned and its
/// sandbox images are kept to the two newest, and the finding says so.
#[test]
fn the_prune_step_prunes_and_keeps_two_images() {
    let h = at(80);
    h.answer(
        &action("acme-web", PRUNE),
        0,
        "ID\tRECLAIMABLE\nabc\ttrue\nTotal:\t6.4GB\n",
    );
    h.answer(
        &docker("acme-web", "images"),
        0,
        &format!(
            "{IMAGES}tehas/pi-rukas\trelease-v0.24.4\tsha256:ccc\t2026-11-02 10:00:00 +0000 UTC\t11.5GB\n\
tehas/pi-rukas\trelease-v0.24.3\tsha256:ddd\t2026-11-01 10:00:00 +0000 UTC\t11.5GB\n\
node\t22\tsha256:eee\t2026-10-01 10:00:00 +0000 UTC\t1GB\n"
        ),
    );
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert_eq!(f.steps, steps(On, Off, Off));
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    assert_eq!(f.acted, Some(T));
    let web: Vec<_> = f
        .actions
        .iter()
        .filter(|a| a.factory == "acme-web")
        .collect();
    assert_eq!(web[0].act, Act::Prune);
    assert_eq!(web[0].outcome, Outcome::Done("Total:\t6.4GB".to_owned()));
    assert_eq!(web[1].act, Act::Images);
    assert_eq!(
        web[1].outcome,
        Outcome::Done(
            "removed tehas/pi-rukas:release-v0.24.3, tehas/pi-rukas:release-v0.24.4".to_owned()
        )
    );
    assert!(
        said(&f, "acme-web: prune the build cache: done"),
        "{:#?}",
        f.lines
    );
    assert!(
        said(
            &f,
            "acme-docs: keep two sandbox images: done: no sandbox image to remove"
        ),
        "{:#?}",
        f.lines
    );
    for kept in ["release-v0.24.6", "release-v0.24.5", "node"] {
        assert!(
            !h.calls
                .borrow()
                .iter()
                .any(|c| c.contains("image rm") && c.contains(kept)),
            "{kept}"
        );
    }
    // No work directory, volume, container, hold or pause.
    for call in h.calls.borrow().iter() {
        for word in [
            "volume", "clean", "pause", "limit", "drain", "stop", "kill", "rmi",
        ] {
            assert!(
                !call.split_whitespace().any(|w| w == word),
                "{word} in {call}"
            );
        }
        assert!(!call.contains("--force") || call.contains(PRUNE), "{call}");
    }
}

/// A prune that fails is said, the images of that factory are left alone,
/// and the other factory, with its own Docker, is still pruned.
#[test]
fn a_failed_prune_stops_that_factory_s_next_step() {
    let h = at(80);
    h.answer(&action("acme-web", PRUNE), 1, "");
    h.answer(
        &docker("acme-web", "images"),
        0,
        &format!(
            "{IMAGES}tehas/pi-rukas\trelease-v0.24.4\tsha256:ccc\t2026-11-02 10:00:00 +0000 UTC\t11.5GB\n"
        ),
    );
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert!(!disk::act(&h, &s, &mut f));
    let web: Vec<_> = f
        .actions
        .iter()
        .filter(|a| a.factory == "acme-web")
        .collect();
    assert!(
        matches!(&web[0].outcome, Outcome::Failed(l) if l.contains("exit 1")),
        "{web:?}"
    );
    assert!(matches!(&web[1].outcome, Outcome::NotRun(_)), "{web:?}");
    assert!(!h.ran(&docker("acme-web", "ps -aq")));
    assert!(!h.calls.borrow().iter().any(|c| c.contains("image rm")));
    assert!(h.ran(&action("acme-docs", PRUNE)));
    assert!(
        said(&f, "acme-web: prune the build cache: failed"),
        "{:#?}",
        f.lines
    );
    assert!(
        said(
            &f,
            "acme-web: keep two sandbox images: not run: the prune before it failed"
        ),
        "{:#?}",
        f.lines
    );
}

/// A prune `timeout` ended says it did not finish in its bound.
#[test]
fn a_prune_that_outlives_its_bound_says_so() {
    for code in [124, 137] {
        let h = at(80);
        h.answer(&action("acme-web", PRUNE), code, "");
        let s = settings();
        let mut f = disk::read(&h, &s, T, None);
        assert!(!disk::act(&h, &s, &mut f));
        assert!(said(&f, "did not finish in 1500 s"), "{:#?}", f.lines);
    }
}

/// A removal that fails stops the rest of that factory's removals.
#[test]
fn a_failed_removal_leaves_the_rest() {
    let h = at(80);
    h.answer(
        &docker("acme-web", "images"),
        0,
        &format!(
            "{IMAGES}tehas/pi-rukas\trelease-v0.24.4\tsha256:ccc\t2026-11-02 10:00:00 +0000 UTC\t11.5GB\n\
tehas/pi-rukas\trelease-v0.24.3\tsha256:ddd\t2026-11-01 10:00:00 +0000 UTC\t11.5GB\n"
        ),
    );
    h.answer(
        &action("acme-web", "image rm tehas/pi-rukas:release-v0.24.3"),
        1,
        "",
    );
    let s = settings();
    let mut f = disk::read(&h, &s, T, None);
    assert!(!disk::act(&h, &s, &mut f));
    assert!(!h.ran(&action(
        "acme-web",
        "image rm tehas/pi-rukas:release-v0.24.4"
    )));
    assert!(said(&f, "the rest were left"), "{:#?}", f.lines);
}

/// What could not be read is not guessed at: images unread, or the
/// containers' images unread, remove nothing; the prune still runs.
#[test]
fn an_unread_listing_removes_no_image() {
    let s = settings();
    let h = at(80);
    h.answer(&docker("acme-web", "images"), 1, "");
    let mut f = disk::read(&h, &s, T, None);
    assert!(!disk::act(&h, &s, &mut f));
    assert!(h.ran(&action("acme-web", PRUNE)));
    assert!(
        said(
            &f,
            "acme-web: keep two sandbox images: not run: docker images could not be read"
        ),
        "{:#?}",
        f.lines
    );

    let old = format!(
        "{IMAGES}tehas/pi-rukas\trelease-v0.24.4\tsha256:ccc\t2026-11-02 10:00:00 +0000 UTC\t11.5GB\n"
    );
    let h = at(80);
    h.answer(&docker("acme-web", "images"), 0, &old);
    h.answer(&docker("acme-web", "ps -aq"), 1, "");
    let mut f = disk::read(&h, &s, T, None);
    assert!(!disk::act(&h, &s, &mut f));
    assert!(!h.calls.borrow().iter().any(|c| c.contains("image rm")));
    assert!(
        said(&f, "which images its containers use"),
        "{:#?}",
        f.lines
    );

    // A container made from the old image keeps it.
    let h = at(80);
    h.answer(&docker("acme-web", "images"), 0, &old);
    h.answer(&docker("acme-web", "ps -aq"), 0, "c1\n");
    h.answer(&docker("acme-web", "inspect"), 0, "sha256:ccc\n");
    let mut f = disk::read(&h, &s, T, None);
    assert!(disk::act(&h, &s, &mut f), "{:#?}", f.lines);
    assert!(!h.calls.borrow().iter().any(|c| c.contains("image rm")));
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
    assert!(!h.ran(&action("acme-web", PRUNE)));
}

fn image(tag: &str, id: &str, created: &str) -> Image {
    Image {
        repository: disk::SANDBOX.to_owned(),
        tag: tag.to_owned(),
        id: id.to_owned(),
        created: created.to_owned(),
        bytes: GIB,
    }
}

/// Which tags go: the two newest images stay, and so do one a `uid` tag
/// names and one a container was made from. An image with two tags counts
/// once, and another repository is never named.
#[test]
fn the_two_newest_sandbox_images_and_those_in_use_stay() {
    let day = |d: u32| format!("2026-11-0{d} 10:00:00 +0000 UTC");
    let images = vec![
        image("release-v0.24.6", "sha256:6", &day(6)),
        image("uid1000", "sha256:6", &day(6)),
        image("release-v0.24.5", "sha256:5", &day(5)),
        image("release-v0.24.4", "sha256:4", &day(4)),
        image("release-v0.24.3", "sha256:3", &day(3)),
        image("release-v0.24.2", "sha256:2", &day(2)),
        image("<none>", "sha256:1", &day(1)),
        Image {
            repository: "node".to_owned(),
            ..image("22", "sha256:0", &day(1))
        },
    ];
    assert_eq!(
        disk::removals(&images, &[]).unwrap(),
        [
            "tehas/pi-rukas:release-v0.24.2",
            "tehas/pi-rukas:release-v0.24.3",
            "tehas/pi-rukas:release-v0.24.4",
        ]
    );
    assert_eq!(
        disk::removals(&images, &["sha256:3".to_owned()]).unwrap(),
        [
            "tehas/pi-rukas:release-v0.24.2",
            "tehas/pi-rukas:release-v0.24.4"
        ]
    );
    let mut uid_old = images.clone();
    uid_old[1] = image("uid1000", "sha256:2", &day(2));
    assert_eq!(
        disk::removals(&uid_old, &[]).unwrap(),
        [
            "tehas/pi-rukas:release-v0.24.3",
            "tehas/pi-rukas:release-v0.24.4"
        ]
    );
    assert!(disk::removals(&images[..3], &[]).unwrap().is_empty());

    let mut bad = images.clone();
    bad[3].created = "yesterday".to_owned();
    assert!(disk::removals(&bad, &[]).is_err());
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
    assert!(text.contains(r#""act":"prune""#), "{text}");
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
