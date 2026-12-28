//! The disk guard as it asked and said at a5044f55, before IND-G1 slice 7
//! moved its reads of the pool and the machines, the factory's commands and
//! its cleaner onto the port: each line, the runner method it went through,
//! and each line it put in the finding, written out, so the guard is held to
//! them whichever way it asks. Two changes, on purpose: the cycles read is
//! ended in the machine at 75 s, within 120 s; and an error that kept a
//! factory command from running reads `incus: no answer`, no longer the
//! doubled `incus: incus: no answer`.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use super::parity::{Asked, BOOM, Rec, by};
use provision::disk::{self, Finding, Outcome};
use settings::Settings;
use settings::view::DiskSection as Disk;

const T: i64 = 1_763_000_000;
const GIB: u64 = 1024 * 1024 * 1024;

const SOURCE: &str = "incus storage get default source";
const DF: &str = "df -Pk -- /srv/pool";
const STATE: &str = "incus query /1.0/instances/a/state";
const USER: &str = "incus exec a --cwd /home/tehas -- /usr/sbin/runuser -u tehas --";
const CLEAN: &str = "incus exec a --cwd /home/tehas -- /usr/sbin/runuser -u tehas -- \
                     timeout --kill-after=30s 1500 env HOME=/home/tehas \
                     /home/tehas/tehas/bin/tehasbot clean";
const CYCLES: &str = r#"{"api": 1, "time": "2026-11-12T09:14:07Z", "filesystems": [], "cycles": {"state": "read", "list": []}}"#;
const HISTORY: &str = r#"{"api": 1, "runs": [], "next": null}"#;

fn tehas(args: &str) -> String {
    format!("{USER} /home/tehas/tehas/bin/tehas {args}")
}

/// The cycles read, ended in the machine at 75 s.
fn cycles() -> String {
    format!("{USER} timeout --kill-after=30s 75 /home/tehas/tehas/bin/tehas disk --cycles --json")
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
        project: None,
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
        .with(&tehas("api --json"), 0, &crate::common::api_needed(&[]), "")
        .with(&cycles(), 0, CYCLES, "")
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
        ("ask_within 120s", &cycles()),
        // Read up to a size of its own.
        ("ask_within 25s", &tehas("history --json")),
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
            format!("pool default: incus storage get default source: exit 1: it said \"{BOOM}\""),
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
/// a5044f55. A state that names no figure is no figure and nothing is said.
/// One that does not read is no figure too, and since slice 7 it is said:
/// a5044f55 said nothing, so malformed and absent read alike.
#[test]
fn the_root_disk_reads_and_fails_as_at_a5044f55() {
    for (stdout, held) in [
        (r#"{"disk":{"root":{"usage":0}}}"#, Some(0)),
        (r#"{"disk":{"root":{"usage":-1}}}"#, None),
        (r#"{"disk":{"root":{}}}"#, None),
        (r#"{"status":"Running"}"#, None),
    ] {
        let r = host(50).with(STATE, 0, stdout, "");
        let f = read(&r);
        assert_eq!(f.factories[0].held, held, "{stdout}");
        assert!(f.unread.is_empty(), "{stdout}: {:?}", f.unread);
        assert_eq!(r.take(), the_read());
    }
    for stdout in [r#"{"disk":{"root":{"usage":1.5}}}"#, r#"[1]"#, "not json"] {
        let r = host(50).with(STATE, 0, stdout, "");
        let f = read(&r);
        assert_eq!(f.factories[0].held, None, "{stdout}");
        assert_eq!(f.unread.len(), 1, "{stdout}: {:?}", f.unread);
        assert!(
            f.unread[0].starts_with("a: its machine's state: "),
            "{stdout}: {:?}",
            f.unread
        );
        assert_eq!(r.take(), the_read());
    }
    for (r, said) in [
        (
            host(50).with_bytes(STATE, 0, b"{\"disk\":\xff}"),
            "a: its machine's state: not UTF-8".to_owned(),
        ),
        (
            host(50).with(STATE, 1, "", "Error: not found"),
            "a: its machine's state: exit 1: it said \"Error: not found\"".to_owned(),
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

/// Only Incus's own line for the instance's absence, in both its forms, is
/// a machine that is not there: nothing more is asked of it and nothing is
/// a failed read (#3393). Any other answer stays one.
#[test]
fn only_the_machine_s_own_absence_is_no_failure() {
    const NAMED: &str =
        "Error: Failed to fetch instance \"a\" in project \"default\": Instance not found";
    for absent in ["Error: Instance not found", NAMED] {
        let r = host(50).with(STATE, 1, "", absent);
        let f = read(&r);
        assert!(f.unread.is_empty(), "{absent}: {:?}", f.unread);
        // The project the client selected is asked for the line.
        let mut asked = the_read()[..3].to_vec();
        asked.extend(by(&[("ask", "incus project list")]));
        assert_eq!(r.take(), asked, "{absent}");
        assert!(f.lines.iter().any(|l| l.starts_with("a: no machine yet")));
    }
    for other in [
        "Error: Project not found",
        "Error: --project cannot be used with the query command",
        "Error: Failed to fetch instance \"a\" in project \"p\": Project not found",
        "Error: The remote \"r\" doesn't exist",
        "Error: Instance is not running",
        "Error: Instance not found, said something else",
        "Error: Failed to connect to local daemon: Instance not found",
        "Error: Get \"http://unix.socket/1.0\": dial unix: permission denied",
        "",
    ] {
        let r = host(50).with(STATE, 1, "", other);
        let f = read(&r);
        assert_eq!(f.unread.len(), 1, "{other}: {:?}", f.unread);
        assert!(f.unread[0].starts_with("a: its machine's state: exit 1"));
        assert!(!f.lines.iter().any(|l| l.contains("no machine yet")));
    }
    let r = host(50).failing(STATE, io::ErrorKind::TimedOut, "incus: no answer in 25s");
    assert_eq!(read(&r).unread.len(), 1);
}

/// A machine that Incus says is stopped is asked nothing after its state, and
/// what it holds is kept. Any other word of its state, or none, is asked on.
#[test]
fn a_stopped_machine_is_asked_nothing_after_its_state() {
    for (rest, held) in [
        (r#","disk":{"root":{"usage":7}}"#, Some(7)),
        (r#","disk":null"#, None),
        ("", None),
    ] {
        let state = format!(r#"{{"status":"Stopped"{rest}}}"#);
        let r = host(50).with(STATE, 0, &state, "");
        let f = read(&r);
        assert!(f.unread.is_empty(), "{state}: {:?}", f.unread);
        assert_eq!(f.factories[0].held, held, "{state}");
        assert_eq!(r.take(), the_read()[..3], "{state}");
        assert!(
            f.lines
                .iter()
                .any(|l| l.starts_with("a: its machine is stopped"))
        );
    }
    for state in [
        r#"{"status":"Frozen"}"#,
        r#"{"status":"Error"}"#,
        r#"{"status":7}"#,
        "{}",
    ] {
        let r = host(50).with(STATE, 0, state, "");
        let f = read(&r);
        assert_eq!(r.take(), the_read(), "{state}");
        assert!(!f.lines.iter().any(|l| l.contains("is stopped")), "{state}");
    }
}

/// With a project in the settings the state is asked with it in the address,
/// since Incus refuses its flag on `query` (#3394), and each answer reads as
/// without one: only the machine's own absence is no failure.
#[test]
fn the_state_is_asked_in_the_project_of_the_settings() {
    let mut s = settings();
    let settings::Backend::Incus { project, .. } = &mut s.backend;
    *project = Some("lab".to_owned());
    let state = |status, stdout: &str, stderr: &str| {
        let r = host(50)
            .with(&format!("{STATE}?project=lab"), status, stdout, stderr)
            .in_project("lab");
        let f = disk::read(&r, &s, T, None);
        let states = r.take().into_iter().map(|(_, line, _)| line);
        let states: Vec<String> = states.filter(|l| l.contains(" query ")).collect();
        assert_eq!(states, [format!("{STATE}?project=lab")]);
        f
    };
    let f = state(0, r#"{"disk":{"root":{"usage":7}}}"#, "");
    assert_eq!(f.factories[0].held, Some(7));
    let f = state(1, "", "Error: Instance not found");
    assert!(f.unread.is_empty(), "{:?}", f.unread);
    assert!(f.lines.iter().any(|l| l.contains("Incus project lab, or")));
    let f = state(1, "", "Error: Project not found");
    let said = "a: its machine's state: exit 1: it said \"Error: Project not found\"";
    assert_eq!(f.unread[0], said, "{:?}", f.unread);
    assert!(f.absent.is_empty());
}

/// The factory's commands fail as at a5044f55, but for an error that kept
/// the command from running: its words are the transport's alone, with no
/// second `incus: ` in front.
#[test]
fn the_factory_s_commands_fail_in_their_words() {
    let broken = host(50).failing(
        &tehas("api --json"),
        io::ErrorKind::BrokenPipe,
        "incus: broken",
    );
    let f = read(&broken);
    assert_eq!(f.unread, ["a: tehas api --json: incus: broken".to_owned()]);
    let r = host(50).failing(
        &cycles(),
        io::ErrorKind::TimedOut,
        "incus: no answer in 120s",
    );
    let f = read(&r);
    assert_eq!(
        f.unread,
        ["a: tehas disk --cycles --json: incus: no answer in 120s".to_owned()]
    );
    let r = host(50).with(&tehas("history --json"), 1, "", BOOM);
    let f = read(&r);
    assert_eq!(
        f.unread,
        [format!(
            "a: tehas history --json: exit 1: the machine said \"{BOOM}\""
        )]
    );
}

/// The adapter reads a figure that is not a whole number, or is below -1,
/// as not read, never as none; -1 and a figure not there are not known.
#[test]
fn a_malformed_root_figure_does_not_read() {
    use provision::{Fault, MachineName, Machines, RootUsage, over_runner};
    let a = MachineName::new("a").unwrap();
    for (stdout, want) in [
        (
            r#"{"disk":{"root":{"usage":-1}}}"#,
            Some(RootUsage::NotKnown),
        ),
        (r#"{"disk":{"root":{}}}"#, Some(RootUsage::NotKnown)),
        (r#"{"status":"Running"}"#, Some(RootUsage::NotKnown)),
        (
            r#"{"disk":{"root":{"usage":5}}}"#,
            Some(RootUsage::Known(5)),
        ),
        (r#"{"disk":{"root":{"usage":-2}}}"#, None),
        (r#"{"disk":{"root":{"usage":1.5}}}"#, None),
        (r#"{"disk":{"root":{"usage":"5"}}}"#, None),
        ("not json", None),
    ] {
        let r = Rec::default().with(STATE, 0, stdout, "");
        match (over_runner(&r).root_disk(&a).map(|d| d.used), want) {
            (Ok(got), Some(want)) => assert_eq!(got, want, "{stdout}"),
            (Err(Fault::Unread { .. }), None) => {}
            (got, _) => panic!("{stdout}: {got:?}"),
        }
    }
    // An answer that is not text is no figure that does not read: it broke
    // on its way back.
    let r = Rec::default().with_bytes(STATE, 0, b"\xff");
    assert!(matches!(
        over_runner(&r).root_disk(&a).map(|d| d.used),
        Err(Fault::Lost { .. })
    ));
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
        Outcome::Done("the cleaner said \"clean: freed 6 bytes\"".to_owned())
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
            failed(&format!(
                "tehasbot clean: exit 2: the machine said \"{BOOM}\""
            )),
        ),
        (
            2,
            "clean: busy\n",
            BOOM,
            failed(&format!(
                "tehasbot clean: exit 2: the machine said \"{BOOM}\"; its last line: \"clean: busy\""
            )),
        ),
        (
            1,
            "",
            "Error: Instance not found",
            failed("tehasbot clean: exit 1: it said \"Error: Instance not found\""),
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
