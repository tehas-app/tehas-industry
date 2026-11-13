//! The alerts (tehas-industry#470): recorded statuses drive the decision
//! turn by turn, each alert's start and its end; the host messages a factory
//! of tehas v0.29.0 is sent, and the file an older one is written; and the
//! script that writes it, run here against a directory.

use std::collections::BTreeMap;
use std::io;
use std::sync::Mutex;

use factory_api::Status;
use industry::alerts::{self, Alert, Change, Kind, Links, Watch, Writer};
use industry::backend::{ALERTS_WRITE, Backend, Incus, Output};
use industry::tick::Memory;
use serde_json::{Value, json};
use testing::TestDir;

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

/// An older factory runs no tehas command for its alerts.
impl Backend for FakeWriter {
    async fn run(&self, _: &str, args: &[String]) -> io::Result<Output> {
        panic!("a factory without host messages is run {args:?}");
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

fn dir() -> TestDir {
    TestDir::new("industry-alerts")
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
    let out = write_here(home.path(), &empty);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let dir = home.path().join("tehas/state/industry");
    let path = dir.join("alerts.json");
    assert_eq!(std::fs::read(&path).unwrap(), empty);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o644, "readable by the factory's user and its pages");
    // Written again over the first, with nothing left beside it.
    let later = alerts::file(&[], T0 + 30);
    assert!(write_here(home.path(), &later).status.success());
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
    assert!(write_here(home.path(), &first).status.success());
    let dir = home.path().join("tehas/state/industry");
    // A directory that takes no new file: the temporary cannot be made,
    // and the file that was there stays as it was.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let out = write_here(home.path(), &alerts::file(&[], T0 + 30));
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    if out.status.success() {
        // Root writes anyway; nothing to show then.
        return;
    }
    assert_eq!(std::fs::read(dir.join("alerts.json")).unwrap(), first);
}

// --- Host messages, for a factory that lists `host-message-health` ---------

/// One kept message: id, level, text, link and when it was set.
type Shown = (String, String, String, Option<String>, i64);

/// A factory's `tehas host-message`, as host/docs/api.md says it behaves:
/// `set` replaces an id in its place and stamps it, `clear` of a missing id
/// is fine, a 21st is refused. Every call is kept.
#[derive(Default)]
struct FakeFactory {
    messages: Mutex<Vec<Shown>>,
    calls: Mutex<Vec<Vec<String>>>,
    clock: Mutex<i64>,
    list_fails: Mutex<bool>,
}

impl FakeFactory {
    fn ids(&self) -> Vec<String> {
        self.messages
            .lock()
            .unwrap()
            .iter()
            .map(|m| m.0.clone())
            .collect()
    }

    fn writes(&self) -> Vec<Vec<String>> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c[1] != "list")
            .cloned()
            .collect()
    }
}

impl Writer for FakeFactory {
    async fn write_alerts(&self, factory: &str, _: Vec<u8>) -> io::Result<Output> {
        panic!("{factory} speaks host messages and is written no file");
    }
}

impl Backend for FakeFactory {
    async fn run(&self, _: &str, args: &[String]) -> io::Result<Output> {
        self.calls.lock().unwrap().push(args.to_vec());
        assert_eq!(args[0], "host-message");
        let done = |stdout: String| {
            Ok(Output {
                status: Some(0),
                stdout: stdout.into_bytes(),
                stderr: String::new(),
            })
        };
        let mut messages = self.messages.lock().unwrap();
        match args[1].as_str() {
            "list" => {
                if *self.list_fails.lock().unwrap() {
                    return Ok(Output {
                        status: Some(1),
                        stdout: Vec::new(),
                        stderr:
                            "tehas host-message: state/host-messages.json holds no list of messages"
                                .to_owned(),
                    });
                }
                let list: Vec<Value> = messages
                    .iter()
                    .map(|(id, level, text, link, at)| {
                        json!({"id": id, "level": level, "text": text, "link": link, "at": alerts::stamp(*at)})
                    })
                    .collect();
                done(json!({"api": 1, "messages": list}).to_string())
            }
            "clear" => {
                messages.retain(|m| m.0 != args[2]);
                done(String::new())
            }
            "set" => {
                let opt = |name: &str| {
                    args.iter()
                        .position(|a| a == name)
                        .map(|i| args[i + 1].clone())
                };
                let at = *self.clock.lock().unwrap();
                let m = (
                    args[2].clone(),
                    opt("--level").unwrap(),
                    opt("--text").unwrap(),
                    opt("--link"),
                    at,
                );
                if let Some(old) = messages.iter_mut().find(|o| o.0 == m.0) {
                    *old = m;
                } else if messages.len() >= factory_api::HOST_MESSAGES_MAX {
                    return Ok(Output {
                        status: Some(64),
                        stdout: Vec::new(),
                        stderr: "tehas host-message: at most 20 messages".to_owned(),
                    });
                } else {
                    messages.push(m);
                }
                done(String::new())
            }
            other => panic!("host-message {other}"),
        }
    }
}

fn paused_alert(text: &str) -> Alert {
    Alert {
        kind: Kind::Paused,
        since: T0 - HOUR,
        text: text.to_owned(),
        link: "https://web.example.org/".to_owned(),
    }
}

fn held(issue: u64) -> Alert {
    Alert {
        kind: Kind::HeldByOne,
        since: T0 - HOUR,
        text: format!("#{issue} holds"),
        link: format!("https://github.com/acme/web/issues/{issue}"),
    }
}

fn speaking(name: &str, alerts: Vec<Alert>) -> Memory {
    let mut memory = Memory {
        answered: [name.to_owned()].into(),
        host_messages: [name.to_owned()].into(),
        ..Memory::default()
    };
    memory.saved.alerts.insert(
        name.to_owned(),
        Watch {
            alerts,
            ..Watch::default()
        },
    );
    memory
}

#[test]
fn an_alert_is_a_warn_message_with_a_stable_id() {
    let m = alerts::message(&paused_alert("Takes no new work."));
    assert_eq!(m.level, factory_api::HostMessageLevel::Warn);
    assert_eq!(m.text, "Takes no new work.");
    assert_eq!(m.link.as_deref(), Some("https://web.example.org/"));
    assert!(m.id.starts_with("industry-paused-"), "{}", m.id);
    assert!(m.args().is_some());
    // The same alert with another text is the same message.
    assert_eq!(alerts::message(&paused_alert("Other words.")).id, m.id);
    // Two tickets holding one factory are two messages, each within tehas's
    // 32 characters.
    let (a, b) = (alerts::message(&held(9)), alerts::message(&held(10)));
    assert_ne!(a.id, b.id);
    assert!(
        a.id.len() <= 32 && a.id.starts_with("industry-held-by-one-"),
        "{}",
        a.id
    );
    // Two failing parts link one page and are two messages; the reason of
    // one may change without making it another.
    let live = |part: &str, why: &str| Alert {
        kind: Kind::Liveness,
        since: T0,
        text: format!("Industry's liveness check: {part} is failing: {why}."),
        link: "https://web.example.org/".to_owned(),
    };
    assert_ne!(
        alerts::message(&live("workshop", "inactive")).id,
        alerts::message(&live("relay", "inactive")).id
    );
    assert_eq!(
        alerts::message(&live("workshop", "inactive")).id,
        alerts::message(&live("workshop", "restarted 5 times")).id
    );
}

#[test]
fn a_long_or_odd_alert_is_made_one_tehas_takes() {
    let long = alerts::message(&paused_alert(&format!("{}\nend", "word ".repeat(60))));
    assert_eq!(long.text.chars().count(), 200);
    assert!(long.text.ends_with('…') && !long.text.contains('\n'));
    assert!(long.args().is_some());
    let mut bad = paused_alert("x");
    bad.link = "javascript:alert(1)".to_owned();
    assert_eq!(alerts::message(&bad).link, None);
}

#[tokio::test]
async fn alerts_become_host_messages_set_once_and_cleared_when_they_end() {
    let f = FakeFactory::default();
    // An operator's message, which industry leaves alone.
    f.messages.lock().unwrap().push((
        "disk-low".to_owned(),
        "warn".to_owned(),
        "Disk 91% full".to_owned(),
        None,
        T0 - HOUR,
    ));
    let mut memory = speaking("web", vec![paused_alert("Takes no new work."), held(9)]);
    let none = BTreeMap::new();
    assert!(
        alerts::write_all(&f, &mut memory, &none, T0)
            .await
            .is_empty()
    );
    let paused = alerts::message(&paused_alert("x")).id;
    let nine = alerts::message(&held(9)).id;
    assert_eq!(f.ids(), ["disk-low", paused.as_str(), nine.as_str()]);
    assert_eq!(f.writes().len(), 2);
    assert!(f.writes()[0].ends_with(&["--link".to_owned(), "https://web.example.org/".to_owned()]));

    // Next turn, nothing changed: only the list is read, nothing is set
    // again, so each message keeps the time it was set.
    *f.clock.lock().unwrap() = 30;
    assert!(
        alerts::write_all(&f, &mut memory, &none, T0 + 30)
            .await
            .is_empty()
    );
    assert_eq!(f.writes().len(), 2);

    // A text that changes is set again in its place.
    memory.saved.alerts.get_mut("web").unwrap().alerts[1].text = "#9 holds still".to_owned();
    alerts::write_all(&f, &mut memory, &none, T0 + 60).await;
    assert_eq!(f.writes().len(), 3);
    assert_eq!(f.messages.lock().unwrap()[2].2, "#9 holds still");

    // The alerts end: industry's messages are cleared, the operator's stays.
    memory.saved.alerts.get_mut("web").unwrap().alerts.clear();
    alerts::write_all(&f, &mut memory, &none, T0 + 90).await;
    assert_eq!(f.ids(), ["disk-low"]);
    let cleared: Vec<String> = f.writes()[3..].iter().map(|c| c[1].clone()).collect();
    assert_eq!(cleared, ["clear", "clear"]);
}

#[tokio::test]
async fn liveness_alerts_go_as_host_messages_too() {
    let f = FakeFactory::default();
    let mut memory = speaking("web", Vec::new());
    let live = BTreeMap::from([(
        "web".to_owned(),
        vec![Alert {
            kind: Kind::Liveness,
            since: T0,
            text: "Industry's liveness check: workshop is failing: inactive.".to_owned(),
            link: "https://web.example.org/".to_owned(),
        }],
    )]);
    alerts::write_all(&f, &mut memory, &live, T0).await;
    let ids = f.ids();
    assert_eq!(ids.len(), 1);
    assert!(ids[0].starts_with("industry-liveness-"), "{ids:?}");
}

#[tokio::test]
async fn an_unreadable_list_changes_nothing_and_is_said_once() {
    let f = FakeFactory::default();
    *f.list_fails.lock().unwrap() = true;
    let mut memory = speaking("web", vec![held(9)]);
    let none = BTreeMap::new();
    let log = alerts::write_all(&f, &mut memory, &none, T0).await;
    assert_eq!(log.len(), 1);
    assert!(
        log[0].starts_with("web: host messages not sent: host messages unreadable: exit 1"),
        "{log:?}"
    );
    assert!(f.writes().is_empty(), "fails closed");
    assert!(
        alerts::write_all(&f, &mut memory, &none, T0)
            .await
            .is_empty(),
        "said once"
    );
    *f.list_fails.lock().unwrap() = false;
    assert_eq!(
        alerts::write_all(&f, &mut memory, &none, T0).await,
        ["web: host messages sent again"]
    );
    assert_eq!(f.ids(), [alerts::message(&held(9)).id]);
}

#[tokio::test]
async fn a_full_list_is_said_and_the_rest_still_goes() {
    let f = FakeFactory::default();
    for i in 0..19 {
        f.messages.lock().unwrap().push((
            format!("op-{i}"),
            "info".to_owned(),
            "x".to_owned(),
            None,
            T0,
        ));
    }
    let mut memory = speaking("web", vec![held(9), held(10)]);
    let log = alerts::write_all(&f, &mut memory, &BTreeMap::new(), T0).await;
    assert_eq!(log.len(), 1);
    assert!(
        log[0].contains("not set: exit 64: tehas host-message: at most 20 messages"),
        "{log:?}"
    );
    assert_eq!(f.ids().len(), 20);
}

#[tokio::test]
async fn each_factory_goes_the_way_it_speaks() {
    struct Both {
        file: FakeWriter,
        messages: FakeFactory,
    }
    impl Writer for Both {
        async fn write_alerts(&self, factory: &str, bytes: Vec<u8>) -> io::Result<Output> {
            self.file.write_alerts(factory, bytes).await
        }
    }
    impl Backend for Both {
        async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
            assert_eq!(factory, "new");
            self.messages.run(factory, args).await
        }
    }
    let both = Both {
        file: FakeWriter::default(),
        messages: FakeFactory::default(),
    };
    let mut memory = speaking("new", vec![held(9)]);
    memory.answered.insert("old".to_owned());
    memory.saved.alerts.insert(
        "old".to_owned(),
        Watch {
            alerts: vec![held(9)],
            ..Watch::default()
        },
    );
    assert!(
        alerts::write_all(&both, &mut memory, &BTreeMap::new(), T0)
            .await
            .is_empty()
    );
    let written = both.file.written.lock().unwrap().clone();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].0, "old");
    let old: Value = serde_json::from_slice(&written[0].1).unwrap();
    assert_eq!(old["alerts"][0]["kind"], "held-by-one");
    assert_eq!(both.messages.ids(), [alerts::message(&held(9)).id]);
}
