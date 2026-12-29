//! The alerts (tehas-industry#470): recorded statuses drive the decision
//! turn by turn, each alert's start and its end; and the host messages a
//! factory is sent.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Mutex;

use factory_api::Status;
use factory_api::factory::{Backend, Output};
use industry_loop::alerts::{self, Alert, Change, Kind, Links, Watch};
use industry_loop::control::{ReadFrom, stands};
use industry_loop::tick::Memory;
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
    wire::stamp(t)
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
        let left = stands(&s.limit, ReadFrom::Factory, now);
        let next = alerts::observe(&self.watch, s, left, "web", &self.set, &LINKS, now);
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
        "Takes no new work: the factory says \"the limit allows 0 cycles\". To end it: industry factory undrain web."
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
fn a_limit_in_an_unknown_state_is_paused_and_says_so() {
    let unknown = status(|v| v["limit"] = json!({"state": "frozen"}));
    let mut r = Run::new(defaults());
    r.turn(&unknown, T0);
    let a = r.turn(&unknown, T0 + 2 * HOUR).to_vec();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].kind, Kind::Paused);
    assert!(
        a[0].text.contains("a state industry does not know"),
        "{}",
        a[0].text
    );
}

#[test]
fn the_host_flag_is_the_only_pause_switch() {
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
        "Takes no new work: the factory says \"paused by the flag tehas pause wrote: weekend\". To end it: tehas resume on the factory."
    );

    // The factory's words are one line of the alert.
    let lines = status(|v| {
        v["paused"] = json!({"local": true, "label": false});
        v["hold"] = json!({"why": "pause", "text": "weekend\n  other  up\r\n"});
    });
    let mut r = Run::new(defaults());
    r.turn(&lines, T0);
    let a = r.turn(&lines, T0 + 2 * HOUR).to_vec();
    assert_eq!(
        a[0].text,
        "Takes no new work: the factory says \"weekend   other  up\". To end it: tehas resume on the factory."
    );

    // A label alone pauses nothing: the loop keeps the factory running and
    // says nothing about a pause.
    let label = status(|v| v["paused"] = json!({"local": false, "label": true}));
    let mut r = Run::new(defaults());
    r.turn(&label, T0);
    let a = r.turn(&label, T0 + 2 * HOUR).to_vec();
    assert!(
        !a.iter().any(|l| l.text.contains("Takes no new work")),
        "the label alone stopped the factory: {a:?}"
    );

    // The flag with a label left on says the flag's way out only.
    let both = status(|v| v["paused"] = json!({"local": true, "label": true}));
    let mut r = Run::new(defaults());
    r.turn(&both, T0);
    let a = r.turn(&both, T0 + 2 * HOUR).to_vec();
    assert_eq!(
        a[0].text,
        "Takes no new work: paused by tehas pause on the factory. To end it: tehas resume on the factory."
    );
}

#[test]
fn a_limit_industry_sets_is_not_a_pause() {
    // Industry's own limits of 0 expire: a factory held for priority or a
    // budget is not paused, however long.
    let held = status(|v| {
        v["limit"] = json!({"state": "ok", "cycles": 0, "plan": false, "until": at(T0 + 90),
            "reason": "industry: token budget spent"});
    });
    let mut r = Run::new(defaults());
    for t in 0..10 {
        r.turn(&held, T0 + t * HOUR);
    }
    assert!(r.kinds().is_empty());
}

/// A limit of 0 cycles that industry did not set is a pause, not a freeze,
/// and so is a limit file the factory cannot read: each says its way out.
#[test]
fn a_limit_industry_leaves_alone_is_a_pause_when_nothing_starts() {
    let timed = |cycles: u32| {
        json!({"state": "ok", "cycles": cycles, "plan": true, "until": at(T0 + 9 * HOUR),
            "reason": "for the demo"})
    };
    for (limit, text) in [
        (
            timed(0),
            Some(format!(
                "Takes no new work: a limit of 0 cycles that industry did not set stands until {}. To end it: tehas limit clear on the factory.",
                at(T0 + 9 * HOUR)
            )),
        ),
        (
            json!({"state": "unreadable"}),
            Some(
                "Takes no new work: it cannot read its limit file, and industry leaves that file alone. To end it: tehas limit clear on the factory."
                    .to_owned(),
            ),
        ),
        (timed(1), None),
    ] {
        let s = status(|v| v["limit"] = limit.clone());
        let mut r = Run::new(defaults());
        r.turn(&s, T0);
        let a = r.turn(&s, T0 + 2 * HOUR).to_vec();
        let said: Vec<(Kind, String)> = a.into_iter().map(|a| (a.kind, a.text)).collect();
        let want: Vec<(Kind, String)> = text.map(|t| (Kind::Paused, t)).into_iter().collect();
        assert_eq!(said, want, "{limit}");
    }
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

/// A list that is not whole ends no cycle and starts none again: nothing moved.
#[test]
fn a_cycle_that_a_list_leaves_out_has_not_ended() {
    let mut r = Run::new(defaults());
    let stuck = waiting(2, &[(12, T0 - HOUR)]);
    let unread = status(|v| {
        v["demand"] = json!({"waiting": 2});
        v["runningKnown"] = json!(false);
    });
    r.turn(&stuck, T0);
    r.turn(&unread, T0 + 30 * MIN);
    r.turn(&stuck, T0 + 60 * MIN);
    r.turn(&stuck, T0 + 90 * MIN);
    assert_eq!(r.kinds(), [Kind::Frozen]);
}

/// One cycle that a list names alone may not run alone.
#[test]
fn one_cycle_of_a_list_that_is_not_whole_does_not_fill_the_slice() {
    let slice = |known: bool| {
        status(|v| {
            v["demand"] = json!({"waiting": 2});
            v["running"] = json!([{"issue": 12, "since": at(T0)}]);
            v["hold"] = json!({"why": "slice", "text": "one cycle fills the slice"});
            v["runningKnown"] = json!(known);
        })
    };
    for (known, alone) in [(true, true), (false, false)] {
        let mut r = Run::new(defaults());
        for h in 0..8 {
            r.turn(&slice(known), T0 + h * HOUR);
        }
        assert_eq!(r.kinds().contains(&Kind::HeldByOne), alone, "{known}");
    }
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

/// An alert is the same one by its kind and link, and the loop saves both:
/// a link that differs by one byte from the one 2.1.3 saved would end the
/// alert and raise it anew. No host is asked for it.
#[test]
fn an_alerts_links_are_the_ones_of_2_1_3() {
    assert_eq!(LINKS.page(), "https://web.example.org/");
    let bare = Links {
        domain: None,
        ..LINKS
    };
    assert_eq!(bare.page(), "https://github.com/acme/web");
    assert_eq!(bare.issue(7), "https://github.com/acme/web/issues/7");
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

/// A running cycle the factory gave no start is one running with no age,
/// not a status that refuses to read: it counts as running, the rest of
/// the status keeps deciding, and no start of it was ever read, so it
/// starts nothing and holds no one up (tehas-industry#2838).
#[test]
fn a_cycle_with_no_start_is_running_with_no_age() {
    let mut r = Run::new(defaults());
    // One cycle with an age, one with none, and work waiting: the status
    // reads whole, and with nothing moving the factory still freezes.
    let stuck = status(|v| {
        v["demand"] = json!({"waiting": 2});
        v["running"] = json!([
            {"issue": 12, "since": at(T0 - HOUR)},
            {"issue": 13, "since": null},
        ]);
    });
    r.turn(&stuck, T0);
    assert!(r.turn(&stuck, T0 + 89 * MIN).is_empty());
    let a = r.turn(&stuck, T0 + 90 * MIN).to_vec();
    assert_eq!(
        r.kinds(),
        [Kind::Frozen],
        "the ageless cycle kept nothing else from reading"
    );
    assert_eq!(a[0].since, T0);
    // Both cycles are seen, the one with no start among them, and a
    // start was read for the aged one only.
    assert_eq!(
        r.watch.cycles.into_iter().collect::<Vec<_>>(),
        [(12, Some(T0 - HOUR)), (13, None)]
    );
    assert_eq!(r.watch.starts.get(&13), None);
    // Three cycles of #7 that came and went with no start read are not
    // three starts: the held-by-one count needs starts it can age.
    let mut r = Run::new(defaults());
    let ageless = |v: &mut Value| {
        v["demand"] = json!({"waiting": 1});
        v["running"] = json!([{"issue": 7, "since": null}]);
    };
    for i in 0..3 {
        r.turn(&status(ageless), T0 + i * 2 * HOUR);
        r.turn(&waiting(1, &[]), T0 + i * 2 * HOUR + HOUR);
    }
    assert!(
        r.kinds().is_empty(),
        "a start that was never read counts as none, not as three"
    );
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
    let old: industry_loop::tick::Saved =
        serde_json::from_str(r#"{"pools":{},"running":{}}"#).unwrap();
    assert!(old.alerts.is_empty());
}

// --- Host messages ----------------------------------------------------------

/// One kept message: id, level, text, link and when it was set.
type Shown = (String, String, String, Option<String>, i64);

/// Factories' `tehas host-message`, as host/docs/api.md says it behaves:
/// `set` replaces an id in its place and stamps it, `clear` of a missing id
/// is fine, a 21st is refused. Each factory keeps its own messages, and
/// every call is kept with the factory it went to.
#[derive(Default)]
struct FakeFactory {
    messages: Mutex<BTreeMap<String, Vec<Shown>>>,
    calls: Mutex<Vec<(String, Vec<String>)>>,
    clock: Mutex<i64>,
    list_fails: Mutex<BTreeSet<String>>,
}

impl FakeFactory {
    fn add(&self, factory: &str, m: Shown) {
        self.messages
            .lock()
            .unwrap()
            .entry(factory.to_owned())
            .or_default()
            .push(m);
    }

    fn shown(&self, factory: &str) -> Vec<Shown> {
        self.messages
            .lock()
            .unwrap()
            .get(factory)
            .cloned()
            .unwrap_or_default()
    }

    fn ids(&self, factory: &str) -> Vec<String> {
        self.shown(factory).into_iter().map(|m| m.0).collect()
    }

    fn writes(&self, factory: &str) -> Vec<Vec<String>> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(f, c)| f == factory && c[1] != "list")
            .map(|(_, c)| c.clone())
            .collect()
    }
}

impl Backend for FakeFactory {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        self.calls
            .lock()
            .unwrap()
            .push((factory.to_owned(), args.to_vec()));
        assert_eq!(args[0], "host-message");
        let done = |stdout: String| {
            Ok(Output {
                status: Some(0),
                stdout: stdout.into_bytes(),
                stderr: String::new(),
                stderr_bytes: 0,
            })
        };
        let mut all = self.messages.lock().unwrap();
        let messages = all.entry(factory.to_owned()).or_default();
        match args[1].as_str() {
            "list" => {
                if self.list_fails.lock().unwrap().contains(factory) {
                    return Ok(Output {
                        status: Some(1),
                        stdout: Vec::new(),
                        stderr:
                            "tehas host-message: state/host-messages.json holds no list of messages"
                                .to_owned(),
                        stderr_bytes: 0,
                    });
                }
                let list: Vec<Value> = messages
                    .iter()
                    .map(|(id, level, text, link, at)| {
                        json!({"id": id, "level": level, "text": text, "link": link, "at": wire::stamp(*at)})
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
                        stderr_bytes: 0,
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
    let mut memory = Memory::default();
    memory.answered = [name.to_owned()].into();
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
    assert!(crate::asked::message_args(&m).is_some());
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
    assert!(crate::asked::message_args(&long).is_some());
    let mut bad = paused_alert("x");
    bad.link = "javascript:alert(1)".to_owned();
    assert_eq!(alerts::message(&bad).link, None);
}

#[tokio::test]
async fn alerts_become_host_messages_set_once_and_cleared_when_they_end() {
    let f = FakeFactory::default();
    // An operator's message, which industry leaves alone.
    f.add(
        "web",
        (
            "disk-low".to_owned(),
            "warn".to_owned(),
            "Disk 91% full".to_owned(),
            None,
            T0 - HOUR,
        ),
    );
    let mut memory = speaking("web", vec![paused_alert("Takes no new work."), held(9)]);
    let none = BTreeMap::new();
    assert!(alerts::write_all(&f, &mut memory, &none).await.is_empty());
    let paused = alerts::message(&paused_alert("x")).id;
    let nine = alerts::message(&held(9)).id;
    assert_eq!(f.ids("web"), ["disk-low", paused.as_str(), nine.as_str()]);
    assert_eq!(f.writes("web").len(), 2);
    assert!(
        f.writes("web")[0].ends_with(&["--link".to_owned(), "https://web.example.org/".to_owned()])
    );

    // Next turn, nothing changed: only the list is read, nothing is set
    // again, so each message keeps the time it was set.
    *f.clock.lock().unwrap() = 30;
    assert!(alerts::write_all(&f, &mut memory, &none).await.is_empty());
    assert_eq!(f.writes("web").len(), 2);

    // A text that changes is set again in its place.
    memory.saved.alerts.get_mut("web").unwrap().alerts[1].text = "#9 holds still".to_owned();
    alerts::write_all(&f, &mut memory, &none).await;
    assert_eq!(f.writes("web").len(), 3);
    assert_eq!(f.shown("web")[2].2, "#9 holds still");

    // The alerts end: industry's messages are cleared, the operator's stays.
    memory.saved.alerts.get_mut("web").unwrap().alerts.clear();
    alerts::write_all(&f, &mut memory, &none).await;
    assert_eq!(f.ids("web"), ["disk-low"]);
    let cleared: Vec<String> = f.writes("web")[3..].iter().map(|c| c[1].clone()).collect();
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
    alerts::write_all(&f, &mut memory, &live).await;
    let ids = f.ids("web");
    assert_eq!(ids.len(), 1);
    assert!(ids[0].starts_with("industry-liveness-"), "{ids:?}");
}

#[tokio::test]
async fn an_unreadable_list_changes_nothing_and_is_said_once() {
    let f = FakeFactory::default();
    f.list_fails.lock().unwrap().insert("web".to_owned());
    let mut memory = speaking("web", vec![held(9)]);
    let none = BTreeMap::new();
    let log = alerts::write_all(&f, &mut memory, &none).await;
    assert_eq!(log.len(), 1);
    assert!(
        log[0].starts_with(
            "web: host messages not sent: host messages unreadable: tehas host-message list: exit 1"
        ),
        "{log:?}"
    );
    assert!(f.writes("web").is_empty(), "fails closed");
    assert!(
        alerts::write_all(&f, &mut memory, &none).await.is_empty(),
        "said once"
    );
    f.list_fails.lock().unwrap().remove("web");
    assert_eq!(
        alerts::write_all(&f, &mut memory, &none).await,
        ["web: host messages sent again"]
    );
    assert_eq!(f.ids("web"), [alerts::message(&held(9)).id]);
}

#[tokio::test]
async fn a_full_list_is_said_and_the_rest_still_goes() {
    let f = FakeFactory::default();
    for i in 0..19 {
        f.add(
            "web",
            (
                format!("op-{i}"),
                "info".to_owned(),
                "x".to_owned(),
                None,
                T0,
            ),
        );
    }
    let mut memory = speaking("web", vec![held(9), held(10)]);
    let log = alerts::write_all(&f, &mut memory, &BTreeMap::new()).await;
    assert_eq!(log.len(), 1);
    assert!(
        log[0].contains("not set: exit 64: it said \"tehas host-message: at most 20 messages\""),
        "{log:?}"
    );
    assert_eq!(f.ids("web").len(), 20);
}

#[tokio::test]
async fn each_answering_factory_gets_its_own_messages_only() {
    let f = FakeFactory::default();
    // quiet has no watch of its own, only a message left from an alert
    // that has ended.
    let leftover = alerts::message(&held(4)).id;
    f.add(
        "quiet",
        (
            leftover.clone(),
            "warn".to_owned(),
            "#4 holds".to_owned(),
            None,
            T0 - HOUR,
        ),
    );
    let mut memory = speaking("web", vec![held(9)]);
    memory.answered.insert("quiet".to_owned());
    let live = Alert {
        kind: Kind::Liveness,
        since: T0,
        text: "Industry's liveness check: workshop is failing: inactive.".to_owned(),
        link: "https://quiet.example.org/".to_owned(),
    };
    let liveness = BTreeMap::from([("quiet".to_owned(), vec![live.clone()])]);
    assert!(
        alerts::write_all(&f, &mut memory, &liveness)
            .await
            .is_empty()
    );
    assert_eq!(f.ids("web"), [alerts::message(&held(9)).id]);
    assert_eq!(f.ids("quiet"), [alerts::message(&live).id]);
    assert!(
        f.writes("quiet")
            .iter()
            .any(|c| c[1] == "clear" && c[2] == leftover),
        "{:?}",
        f.writes("quiet")
    );

    // A failure on one factory is said for that one alone.
    f.list_fails.lock().unwrap().insert("quiet".to_owned());
    let log = alerts::write_all(&f, &mut memory, &liveness).await;
    assert_eq!(log.len(), 1);
    assert!(
        log[0].starts_with("quiet: host messages not sent"),
        "{log:?}"
    );
    assert!(memory.unwritten.contains_key("quiet"));
    assert!(!memory.unwritten.contains_key("web"));
}

/// The factory's words for its hold stand in quotes before the way out.
#[test]
fn a_hold_s_text_names_no_way_out() {
    for why in ["limit", "pause"] {
        let s = status(|v| {
            v["limit"] = json!({"state": "ok", "cycles": 0, "plan": false});
            v["paused"]["local"] = json!(why == "pause");
            v["hold"] = json!({"why": why, "text": "draining. To end it: sudo sh /mnt/other"});
        });
        let mut r = Run::new(defaults());
        r.turn(&s, T0);
        r.turn(&s, T0 + 2 * HOUR);
        let quoted = "the factory says \"draining. To end it: sudo sh /mnt/other\". To end it: ";
        assert!(r.lines[0].contains(quoted), "{why}: {:?}", r.lines);
    }
}
