//! The alerts (tehas-industry#470): recorded statuses drive the decision
//! turn by turn, each alert's start and its end; the file the factory is
//! written; and the script that writes it, run here against a directory.

use std::collections::BTreeMap;
use std::io;
use std::sync::Mutex;

use factory_api::Status;
use industry::alerts::{self, Alert, Change, Kind, Links, Watch, Writer};
use industry::backend::{ALERTS_WRITE, Incus, Output};
use industry::tick::Memory;
use serde_json::{Value, json};

/// 2026-11-05T08:00:00Z.
const T0: i64 = 1_793_865_600;
const MIN: i64 = 60;
const HOUR: i64 = 3600;
const LINKS: Links = Links {
    repo: "acme/web",
    domain: Some("web.example.org"),
};

fn at(t: i64) -> String {
    alerts::stamp(t)
}

/// A status as tehas prints it: not paused, an expiring limit of industry's,
/// nothing running and nothing waiting, until `change` says otherwise.
fn status(change: impl FnOnce(&mut Value)) -> Status {
    let mut v = json!({
        "api": 1,
        "time": at(T0),
        "age": 10,
        "stale": false,
        "state": "pass",
        "reasons": [],
        "paused": {"local": false, "label": false},
        "allHands": false,
        "limit": {"state": "ok", "cycles": 1, "plan": true, "until": at(T0 + 90)},
        "running": [],
        "demand": {"waiting": 0},
        "room": {"cycles": 1, "maxAwaiting": 4, "slice": 2}
    });
    change(&mut v);
    Status::parse(&v.to_string()).unwrap()
}

fn drained() -> Status {
    status(|v| {
        v["limit"] = json!({"state": "ok", "cycles": 0, "plan": false});
        v["hold"] = json!({"why": "limit", "text": "the limit allows 0 cycles"});
    })
}

fn waiting(n: u32, running: &[(u64, i64)]) -> Status {
    status(|v| {
        v["demand"] = json!({"waiting": n});
        v["running"] = running
            .iter()
            .map(|(issue, since)| json!({"issue": issue, "since": at(*since)}))
            .collect();
    })
}

fn defaults() -> settings::Alerts {
    settings::Alerts::default()
}

/// The turns of one factory: each status at its time, from an empty watch.
/// Returns the watch after each turn and every change, as journal lines.
struct Run {
    watch: Watch,
    set: settings::Alerts,
    lines: Vec<String>,
}

impl Run {
    fn new(set: settings::Alerts) -> Self {
        Run {
            watch: Watch::default(),
            set,
            lines: Vec::new(),
        }
    }

    fn turn(&mut self, s: &Status, now: i64) -> &[Alert] {
        let next = alerts::observe(&self.watch, s, "web", &self.set, &LINKS, now);
        for c in alerts::changes(&self.watch.alerts, &next.alerts) {
            self.lines.push(c.line("web"));
        }
        self.watch = next;
        &self.watch.alerts
    }

    fn kinds(&self) -> Vec<Kind> {
        self.watch.alerts.iter().map(|a| a.kind).collect()
    }
}

#[test]
fn paused_starts_after_pause_after_and_ends_on_undrain() {
    let mut r = Run::new(defaults());
    assert!(r.turn(&drained(), T0).is_empty());
    assert!(
        r.turn(&drained(), T0 + HOUR).is_empty(),
        "an hour is not two"
    );
    let a = r.turn(&drained(), T0 + 2 * HOUR).to_vec();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].kind, Kind::Paused);
    assert_eq!(a[0].since, T0, "since the first turn it took no work");
    assert_eq!(a[0].link, "https://web.example.org/");
    assert_eq!(
        a[0].text,
        "Takes no new work: the limit allows 0 cycles. To end it: industry factory undrain web."
    );
    // Still drained: the same alert, said once.
    r.turn(&drained(), T0 + 3 * HOUR);
    assert_eq!(r.lines.len(), 1);
    assert!(r.lines[0].starts_with("web: alert paused: Takes no new work"));
    // Undrained: the limit is industry's own again, and the alert ends.
    assert!(r.turn(&status(|_| {}), T0 + 3 * HOUR + 30).is_empty());
    assert_eq!(
        r.lines[1],
        format!("web: alert paused ended; it held since {}", at(T0))
    );
    assert_eq!(r.watch.stopped_since, None);
}

#[test]
fn paused_by_either_switch_says_its_own_way_out() {
    let local = status(|v| {
        v["paused"] = json!({"local": true, "label": false});
        v["hold"] =
            json!({"why": "pause", "text": "paused by the flag tehas pause wrote: weekend"});
    });
    let mut r = Run::new(defaults());
    r.turn(&local, T0);
    let a = r.turn(&local, T0 + 2 * HOUR).to_vec();
    assert_eq!(
        a[0].text,
        "Takes no new work: paused by the flag tehas pause wrote: weekend. To end it: tehas resume on the factory."
    );

    let label = status(|v| v["paused"] = json!({"local": false, "label": true}));
    let mut r = Run::new(defaults());
    r.turn(&label, T0);
    let a = r.turn(&label, T0 + 2 * HOUR).to_vec();
    assert!(
        a[0].text
            .ends_with("To end it: take tehas:pause off the control issue.")
    );
}

#[test]
fn a_limit_industry_sets_is_not_a_pause() {
    // Industry's own limits of 0 expire: a factory held for priority or a
    // budget is not paused, however long.
    let held = status(|v| {
        v["limit"] = json!({"state": "ok", "cycles": 0, "plan": false, "until": at(T0 + 90)});
    });
    let mut r = Run::new(defaults());
    for t in 0..10 {
        r.turn(&held, T0 + t * HOUR);
    }
    assert!(r.kinds().is_empty());
}

#[test]
fn pause_after_off_raises_nothing() {
    let mut r = Run::new(settings::Alerts {
        pause_after: None,
        ..defaults()
    });
    r.turn(&drained(), T0);
    assert!(r.turn(&drained(), T0 + 30 * HOUR).is_empty());
}

#[test]
fn frozen_starts_when_work_waits_and_nothing_moves_and_ends_when_a_cycle_starts() {
    let mut r = Run::new(defaults());
    // One cycle runs, two wait, and nothing changes.
    let stuck = waiting(2, &[(12, T0 - HOUR)]);
    r.turn(&stuck, T0);
    assert!(r.turn(&stuck, T0 + 89 * MIN).is_empty());
    let a = r.turn(&stuck, T0 + 90 * MIN).to_vec();
    assert_eq!(r.kinds(), [Kind::Frozen]);
    assert_eq!(a[0].since, T0);
    assert_eq!(
        a[0].text,
        "2 issues wait and no cycle has started or ended; nothing has moved since industry began watching."
    );
    // The cycle ends and another starts: it moved, and the alert ends.
    let moved = waiting(1, &[(14, T0 + 91 * MIN)]);
    assert!(r.turn(&moved, T0 + 91 * MIN).is_empty());
    assert_eq!(r.lines.len(), 2);
    assert!(r.lines[1].starts_with("web: alert frozen ended"));
    // Frozen again later, it names what moved last.
    let a = r.turn(&moved, T0 + 181 * MIN).to_vec();
    assert_eq!(
        a[0].text,
        "1 issue waits and no cycle has started or ended; the last thing that moved: the cycle of #14 started."
    );
}

#[test]
fn nothing_waiting_is_not_frozen() {
    let mut r = Run::new(defaults());
    let quiet = waiting(0, &[]);
    for t in 0..48 {
        r.turn(&quiet, T0 + t * HOUR);
    }
    assert!(r.kinds().is_empty());
    // A long-running cycle with nothing waiting holds no one up either.
    let mut r = Run::new(defaults());
    let one = waiting(0, &[(12, T0)]);
    for t in 0..10 {
        r.turn(&one, T0 + t * HOUR);
    }
    assert!(r.kinds().is_empty());
}

#[test]
fn work_that_just_arrived_is_not_frozen() {
    // Quiet for a day, then an issue comes: the wait starts now.
    let mut r = Run::new(defaults());
    r.turn(&waiting(0, &[]), T0);
    r.turn(&waiting(0, &[]), T0 + 24 * HOUR);
    assert!(r.turn(&waiting(1, &[]), T0 + 24 * HOUR + 30).is_empty());
    let a = r.turn(&waiting(1, &[]), T0 + 25 * HOUR + 31 * MIN).to_vec();
    assert_eq!(a[0].kind, Kind::Frozen);
    assert_eq!(a[0].since, T0 + 24 * HOUR + 30);
}

#[test]
fn a_paused_factory_is_paused_not_frozen() {
    let mut r = Run::new(defaults());
    let s = status(|v| {
        v["limit"] = json!({"state": "ok", "cycles": 0, "plan": false});
        v["demand"] = json!({"waiting": 5});
    });
    r.turn(&s, T0);
    r.turn(&s, T0 + 3 * HOUR);
    assert_eq!(r.kinds(), [Kind::Paused]);
    // Undrained with the work still there: the wait starts now, not when
    // the drain did.
    let open = waiting(5, &[]);
    assert!(r.turn(&open, T0 + 3 * HOUR + 30).is_empty());
    assert!(r.turn(&open, T0 + 4 * HOUR).is_empty());
    let a = r.turn(&open, T0 + 4 * HOUR + 31 * MIN).to_vec();
    assert_eq!(a[0].kind, Kind::Frozen);
    assert_eq!(a[0].since, T0 + 3 * HOUR + 30);
}

#[test]
fn a_queue_that_did_not_read_keeps_the_last_count() {
    let mut r = Run::new(defaults());
    r.turn(&waiting(2, &[]), T0);
    let unread = status(|v| v["demand"] = Value::Null);
    r.turn(&unread, T0 + HOUR);
    let a = r.turn(&unread, T0 + 2 * HOUR).to_vec();
    assert_eq!(a[0].kind, Kind::Frozen);
    assert_eq!(r.lines.len(), 1);
}

#[test]
fn held_by_one_when_an_issue_starts_three_times_in_six_hours() {
    let mut r = Run::new(defaults());
    r.turn(&waiting(1, &[]), T0);
    // #7 starts, parks, starts again, and again.
    for (i, start) in [T0 + 10 * MIN, T0 + HOUR, T0 + 2 * HOUR].iter().enumerate() {
        r.turn(&waiting(1, &[(7, *start)]), *start);
        r.turn(&waiting(1, &[]), start + 20 * MIN);
        if i < 2 {
            assert!(r.kinds().is_empty(), "start {} is not yet three", i + 1);
        }
    }
    assert_eq!(r.kinds(), [Kind::HeldByOne]);
    let a = &r.watch.alerts[0];
    assert_eq!(a.since, T0 + 10 * MIN);
    assert_eq!(a.link, "https://github.com/acme/web/issues/7");
    assert_eq!(
        a.text,
        "#7 started 3 times in 6 hours: its cycles park or fail and it takes the lane again."
    );
    // Six hours after the first start it has started twice in the window,
    // and the alert ends.
    r.turn(&waiting(0, &[]), T0 + 6 * HOUR + 10 * MIN);
    assert!(r.kinds().is_empty());
    assert!(
        r.lines
            .last()
            .unwrap()
            .starts_with("web: alert held-by-one ended")
    );
}

#[test]
fn held_by_one_when_one_cycle_fills_the_slice_while_work_waits() {
    let mut r = Run::new(defaults());
    let held = status(|v| {
        v["running"] = json!([{"issue": 9, "since": at(T0 - 10 * MIN)}]);
        v["demand"] = json!({"waiting": 3});
        v["hold"] = json!({"why": "slice", "text": "tehas.slice has no room"});
    });
    r.turn(&held, T0);
    assert!(r.turn(&held, T0 + 89 * MIN).is_empty());
    let a = r.turn(&held, T0 + 90 * MIN).to_vec();
    assert_eq!(
        r.kinds(),
        [Kind::HeldByOne],
        "said as the ticket, not as frozen too"
    );
    assert_eq!(a[0].since, T0);
    assert_eq!(a[0].link, "https://github.com/acme/web/issues/9");
    assert_eq!(
        a[0].text,
        "#9's cycle alone fills the slice, and nothing else starts while 3 issues wait."
    );
    // The cycle ends: the slice has room again and the alert ends.
    assert!(r.turn(&waiting(3, &[]), T0 + 2 * HOUR).is_empty());
    assert_eq!(r.lines.len(), 2);
}

#[test]
fn freeze_after_off_turns_frozen_and_held_by_one_off() {
    let mut r = Run::new(settings::Alerts {
        freeze_after: None,
        ..defaults()
    });
    let stuck = waiting(2, &[(12, T0 - HOUR)]);
    r.turn(&stuck, T0);
    assert!(r.turn(&stuck, T0 + 10 * HOUR).is_empty());
}

#[test]
fn an_alert_keeps_its_since_and_newest_comes_first() {
    let mut r = Run::new(defaults());
    let s = status(|v| {
        v["limit"] = json!({"state": "ok", "cycles": 0, "plan": false});
    });
    r.turn(&s, T0);
    r.turn(&s, T0 + 2 * HOUR);
    let first = r.watch.alerts[0].clone();
    r.turn(&s, T0 + 5 * HOUR);
    assert_eq!(r.watch.alerts, vec![first]);

    let a = |kind, since| Alert {
        kind,
        since,
        text: String::new(),
        link: format!("{since}"),
    };
    let prev = vec![a(Kind::Paused, 1)];
    let next = vec![a(Kind::Frozen, 2)];
    assert_eq!(
        alerts::changes(&prev, &next),
        vec![
            Change::Started(a(Kind::Frozen, 2)),
            Change::Ended(a(Kind::Paused, 1))
        ]
    );
}

#[test]
fn a_watch_survives_a_restart() {
    let mut r = Run::new(defaults());
    r.turn(&drained(), T0);
    let saved = serde_json::to_string(&r.watch).unwrap();
    let back: Watch = serde_json::from_str(&saved).unwrap();
    assert_eq!(back, r.watch);
    // A saved file of a loop before alerts loads, with nothing watched.
    let old: industry::tick::Saved = serde_json::from_str(r#"{"pools":{},"running":{}}"#).unwrap();
    assert!(old.alerts.is_empty());
}

#[test]
fn the_file_holds_the_alerts_or_an_empty_list() {
    let empty: Value = serde_json::from_slice(&alerts::file(&[], T0)).unwrap();
    assert_eq!(empty, json!({"time": "2026-11-05T08:00:00Z", "alerts": []}));
    let one = Alert {
        kind: Kind::HeldByOne,
        since: T0 - HOUR,
        text: "#9 holds".to_owned(),
        link: "https://github.com/acme/web/issues/9".to_owned(),
    };
    let v: Value = serde_json::from_slice(&alerts::file(&[one], T0)).unwrap();
    assert_eq!(
        v,
        json!({"time": "2026-11-05T08:00:00Z", "alerts": [{
            "kind": "held-by-one",
            "since": "2026-11-05T07:00:00Z",
            "text": "#9 holds",
            "link": "https://github.com/acme/web/issues/9"
        }]})
    );
}

#[derive(Default)]
struct FakeWriter {
    written: Mutex<Vec<(String, Vec<u8>)>>,
    fails: Mutex<bool>,
}

impl Writer for FakeWriter {
    async fn write_alerts(&self, factory: &str, bytes: Vec<u8>) -> io::Result<Output> {
        if *self.fails.lock().unwrap() {
            return Ok(Output {
                status: Some(1),
                stdout: Vec::new(),
                stderr: "mkdir: Permission denied".to_owned(),
            });
        }
        self.written
            .lock()
            .unwrap()
            .push((factory.to_owned(), bytes));
        Ok(Output {
            status: Some(0),
            ..Output::default()
        })
    }
}

#[tokio::test]
async fn every_answering_factory_is_written_and_a_failure_said_once() {
    let mut memory = Memory {
        answered: ["quiet".to_owned(), "web".to_owned()].into(),
        ..Memory::default()
    };
    let mut r = Run::new(defaults());
    r.turn(&drained(), T0);
    r.turn(&drained(), T0 + 2 * HOUR);
    memory
        .saved
        .alerts
        .insert("web".to_owned(), r.watch.clone());

    let w = FakeWriter::default();
    assert!(
        alerts::write_all(&w, &mut memory, &BTreeMap::new(), T0)
            .await
            .is_empty()
    );
    let written = w.written.lock().unwrap().clone();
    assert_eq!(written.len(), 2);
    let quiet: Value = serde_json::from_slice(&written[0].1).unwrap();
    assert_eq!(written[0].0, "quiet");
    assert_eq!(quiet["alerts"], json!([]), "nothing is an empty list");
    let web: Value = serde_json::from_slice(&written[1].1).unwrap();
    assert_eq!(web["alerts"][0]["kind"], "paused");

    *w.fails.lock().unwrap() = true;
    let log = alerts::write_all(&w, &mut memory, &BTreeMap::new(), T0).await;
    assert_eq!(log.len(), 2);
    assert!(log[0].contains("state/industry/alerts.json not written: exit 1: mkdir"));
    assert!(
        alerts::write_all(&w, &mut memory, &BTreeMap::new(), T0)
            .await
            .is_empty(),
        "said once"
    );
    *w.fails.lock().unwrap() = false;
    let log = alerts::write_all(&w, &mut memory, &BTreeMap::new(), T0).await;
    assert_eq!(
        log,
        [
            "quiet: state/industry/alerts.json written again",
            "web: state/industry/alerts.json written again"
        ]
    );
}

#[test]
fn the_write_runs_as_the_factory_user_with_the_fixed_script() {
    let args = Incus {
        user: "tehas".to_owned(),
    }
    .alerts_args("web");
    assert_eq!(
        args,
        [
            "exec",
            "web",
            "--cwd",
            "/home/tehas",
            "--",
            "runuser",
            "-u",
            "tehas",
            "--",
            "sh",
            "-c",
            ALERTS_WRITE,
            "alerts-write",
            "/home/tehas"
        ]
    );
}

/// A directory of its own, removed when the test is done.
struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "industry-alerts-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// The script, run here as it runs on the machine: the home as its one
/// argument and the file on its standard input.
fn write_here(home: &std::path::Path, bytes: &[u8]) -> std::process::Output {
    use std::io::Write as _;
    let mut child = std::process::Command::new("sh")
        .args(["-c", ALERTS_WRITE, "alerts-write"])
        .arg(home)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn the_script_writes_beside_and_renames_into_place() {
    use std::os::unix::fs::PermissionsExt;
    let home = dir();
    let empty = alerts::file(&[], T0);
    let out = write_here(&home.0, &empty);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let dir = home.0.join("tehas/state/industry");
    let path = dir.join("alerts.json");
    assert_eq!(std::fs::read(&path).unwrap(), empty);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o644, "readable by the factory's user and its pages");
    // Written again over the first, with nothing left beside it.
    let later = alerts::file(&[], T0 + 30);
    assert!(write_here(&home.0, &later).status.success());
    assert_eq!(std::fs::read(&path).unwrap(), later);
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["alerts.json"]);
}

#[test]
fn a_write_that_fails_leaves_the_last_file_whole() {
    use std::os::unix::fs::PermissionsExt;
    let home = dir();
    let first = alerts::file(&[], T0);
    assert!(write_here(&home.0, &first).status.success());
    let dir = home.0.join("tehas/state/industry");
    // A directory that takes no new file: the temporary cannot be made,
    // and the file that was there stays as it was.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let out = write_here(&home.0, &alerts::file(&[], T0 + 30));
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    if out.status.success() {
        // Root writes anyway; nothing to show then.
        return;
    }
    assert_eq!(std::fs::read(dir.join("alerts.json")).unwrap(), first);
}
