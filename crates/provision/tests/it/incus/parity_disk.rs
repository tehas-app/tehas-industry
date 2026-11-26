//! The disk guard as it asked and said at a5044f55, before IND-G1 slice 7
//! moved its reads of the pool and the machines, and the factory's cleaner,
//! onto the port: each line, the runner method it went through, and each
//! line it put in the finding, written out, so the guard is held to them
//! whichever way it asks.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use super::parity::{Asked, BOOM, Rec, by};
use provision::disk::{self, Finding, Outcome};
use settings::Settings;
use settings::view::disk::Section as Disk;

const T: i64 = 1_763_000_000;
const GIB: u64 = 1024 * 1024 * 1024;

const SOURCE: &str = "incus storage get default source";
const DF: &str = "df -Pk -- /srv/pool";
const STATE: &str = "incus query /1.0/instances/a/state";
const USER: &str = "incus exec a --cwd /home/tehas -- runuser -u tehas --";
const CLEAN: &str = "incus exec a --cwd /home/tehas -- runuser -u tehas -- \
                     timeout --kill-after=30s 1500 env HOME=/home/tehas \
                     /home/tehas/tehas/bin/tehasbot clean";
const API: &str =
    r#"{"api": 1, "repo": "acme/web", "features": ["history", "clean", "cycle-writes"]}"#;
const CYCLES: &str = r#"{"api": 1, "time": "2026-11-12T09:14:07Z", "filesystems": [], "cycles": {"state": "read", "list": []}}"#;
const HISTORY: &str = r#"{"api": 1, "runs": [], "next": null}"#;

fn tehas(args: &str) -> String {
    format!("{USER} /home/tehas/tehas/bin/tehas {args}")
}

/// One factory, `a`, on the incus backend with the user `tehas`.
fn settings() -> Settings {
    let mut s = crate::common::loaded();
    s.backend = settings::Backend::Incus {
        user: "tehas".to_owned(),
        image: settings::IMAGE_DEFAULT.to_owned(),
        source: settings::Source::Checkout {
            platform: "/srv/tehas".to_owned(),
        },
    };
    let mut f = s.factories.values().next().cloned().expect("a factory");
    f.name = "a".to_owned();
    f.dir = PathBuf::from("factories/a");
    s.factories = BTreeMap::from([("a".to_owned(), f)]);
    s.disk = Disk::default();
    s
}

/// `df -Pk` of 1000 GiB at `percent` in use.
fn df(percent: u64) -> String {
    let total = 1000 * GIB;
    let free = total * (100 - percent) / 100;
    format!(
        "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/x {} {} {} 50% /mnt/pool\n",
        total / 1024,
        (total - free) / 1024,
        free / 1024
    )
}

/// A host whose pool and factory answer, at `percent` in use.
fn host(percent: u64) -> Rec {
    Rec::default()
        .with(SOURCE, 0, "/srv/pool\n", "")
        .with(DF, 0, &df(percent), "")
        .with(
            STATE,
            0,
            r#"{"status":"Running","disk":{"root":{"usage":7340032}}}"#,
            "",
        )
        .with(&tehas("api --json"), 0, API, "")
        .with(&tehas("disk --cycles --json"), 0, CYCLES, "")
        .with(&tehas("history --json"), 0, HISTORY, "")
}

fn read(r: &Rec) -> Finding {
    disk::read(r, &settings(), T, None)
}

fn the_read() -> Vec<Asked> {
    by(&[
        ("ask", SOURCE),
        ("ask", DF),
        ("ask", STATE),
        ("ask", &tehas("api --json")),
        ("ask_within 90s", &tehas("disk --cycles --json")),
        ("ask", &tehas("history --json")),
    ])
}

#[test]
fn a_turn_reads_as_at_a5044f55() {
    let r = host(50);
    let f = read(&r);
    assert_eq!(r.take(), the_read());
    assert!(f.unread.is_empty(), "{:?}", f.unread);
    assert_eq!(f.fs.as_ref().unwrap().source, "/srv/pool");
    assert_eq!(f.factories[0].held, Some(7_340_032));
}

/// The pool's source failing, in each way, is said in the finding in the
/// words of a5044f55, and the disk is unknown.
#[test]
fn the_pool_s_source_fails_as_at_a5044f55() {
    for (r, said) in [
        (
            host(50).with(SOURCE, 1, "", BOOM),
            format!("pool default: incus storage get default source: exit 1: {BOOM}"),
        ),
        (
            host(50).failing(SOURCE, io::ErrorKind::BrokenPipe, "incus: broken"),
            "pool default: incus storage get default source: incus: incus: broken".to_owned(),
        ),
        (
            host(50).with(SOURCE, 0, "  \n", ""),
            "pool default: incus storage get default source: no path".to_owned(),
        ),
    ] {
        let f = read(&r);
        assert!(f.fs.is_none());
        assert_eq!(f.unread, [said]);
        assert_eq!(r.take()[..1], the_read()[..1]);
    }
}

/// The machine's state: a figure, none, or a failure said in the words of
/// a5044f55. A state that does not read, or names no figure, is no figure
/// and nothing is said.
#[test]
fn the_root_disk_reads_and_fails_as_at_a5044f55() {
    for (stdout, held) in [
        (r#"{"disk":{"root":{"usage":0}}}"#, Some(0)),
        (r#"{"disk":{"root":{"usage":-1}}}"#, None),
        (r#"{"disk":{"root":{"usage":1.5}}}"#, None),
        (r#"{"disk":{"root":{}}}"#, None),
        (r#"{"status":"Running"}"#, None),
        (r#"[1]"#, None),
        ("not json", None),
    ] {
        let r = host(50).with(STATE, 0, stdout, "");
        let f = read(&r);
        assert_eq!(f.factories[0].held, held, "{stdout}");
        assert!(f.unread.is_empty(), "{stdout}: {:?}", f.unread);
        assert_eq!(r.take(), the_read());
    }
    for (r, said) in [
        (
            host(50).with(STATE, 1, "", "Error: not found"),
            "a: its machine's state: exit 1: Error: not found".to_owned(),
        ),
        (
            host(50).failing(STATE, io::ErrorKind::BrokenPipe, "incus: broken"),
            "a: its machine's state: incus: incus: broken".to_owned(),
        ),
    ] {
        let f = read(&r);
        assert_eq!(f.factories[0].held, None);
        assert_eq!(f.unread, [said]);
        assert_eq!(r.take(), the_read());
    }
}

/// The factory's commands, which this slice leaves on the runner, read and
/// fail as at a5044f55: an error that kept the command from running has
/// `incus: ` in front of it.
#[test]
fn the_factory_s_commands_fail_as_at_a5044f55() {
    let broken = host(50).failing(
        &tehas("api --json"),
        io::ErrorKind::BrokenPipe,
        "incus: broken",
    );
    let f = read(&broken);
    assert_eq!(
        f.unread,
        ["a: tehas api --json: incus: incus: broken".to_owned()]
    );
    let r = host(50).failing(
        &tehas("disk --cycles --json"),
        io::ErrorKind::TimedOut,
        "incus: no answer in 90s",
    );
    let f = read(&r);
    assert_eq!(
        f.unread,
        ["a: tehas disk --cycles --json: incus: incus: no answer in 90s".to_owned()]
    );
}

/// A turn with the prune step on runs the cleaner as at a5044f55: within
/// 1800 s, bounded by `timeout` in the machine at 1500 s.
#[test]
fn the_cleaner_runs_as_at_a5044f55() {
    let r = host(80).with(CLEAN, 0, "clean: a\nclean: freed 6 bytes\n\n", "");
    let s = settings();
    let mut f = disk::read(&r, &s, T, None);
    r.take();
    assert!(disk::act(&r, &s, &mut f));
    assert_eq!(r.take(), by(&[("ask_within 1800s", CLEAN)]));
    assert_eq!(
        f.actions[0].outcome,
        Outcome::Done("clean: freed 6 bytes".to_owned())
    );
}

/// Each way the cleaner ends, said as at a5044f55.
#[test]
fn the_cleaner_ends_as_at_a5044f55() {
    let done = |s: &str| Outcome::Done(s.to_owned());
    let failed = |s: &str| Outcome::Failed(s.to_owned());
    let outcome = |r: Rec| {
        let s = settings();
        let mut f = disk::read(&r, &s, T, None);
        disk::act(&r, &s, &mut f);
        f.actions[0].outcome.clone()
    };
    for (status, stdout, stderr, want) in [
        (0, "", "", done("the cleaner said nothing")),
        (
            3,
            "held\n",
            "",
            done(
                "another run of the factory's cleaner holds its lock, so this one changed nothing",
            ),
        ),
        (
            124,
            "half\n",
            "",
            failed("tehasbot clean: did not finish in 1500 s"),
        ),
        (
            137,
            "",
            "",
            failed("tehasbot clean: did not finish in 1500 s"),
        ),
        (
            2,
            "",
            BOOM,
            failed(&format!("tehasbot clean: exit 2: {BOOM}")),
        ),
        (
            2,
            "clean: busy\n",
            BOOM,
            failed(&format!("tehasbot clean: exit 2: {BOOM}: clean: busy")),
        ),
        (
            1,
            "",
            "Error: Instance not found",
            failed("tehasbot clean: exit 1: Error: Instance not found"),
        ),
    ] {
        let r = host(80).with(CLEAN, status, stdout, stderr);
        assert_eq!(outcome(r), want, "{status} {stdout:?}");
    }
    let broken = host(80).failing(CLEAN, io::ErrorKind::BrokenPipe, "incus: broken");
    assert_eq!(outcome(broken), failed("tehasbot clean: incus: broken"));
    let late = host(80).failing(CLEAN, io::ErrorKind::TimedOut, "incus: no answer in 1800s");
    assert_eq!(
        outcome(late),
        failed("tehasbot clean: incus: no answer in 1800s")
    );
}
