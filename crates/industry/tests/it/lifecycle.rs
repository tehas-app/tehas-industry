//! Drain, undrain, upgrade, start, stop and destroy against a fake Incus and
//! a fake factory: what each asks, what it refuses, and that no cycle is
//! stopped.

use crate::common;

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::Mutex;
use std::time::Duration;

use industry::backend::{Backend, Output, RUN_TIMEOUT};
use industry::create::Runner;
use industry::hold::{self, Hold};
use industry::lifecycle::{
    DRAIN_FOR, DRAIN_WAIT, Machine, STILL_EVERY, Stop, Upgrade, destroy, drain, drain_held,
    machine, start, stop, undrain, undrain_held, upgrade,
};
use serde_json::{Value, json};

const STATUS: &str = include_str!("../../../factory-api/tests/fixtures/status.json");

fn out(status: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
    }
}

/// Answers by the start of the command line. Several answers for one start
/// are given in turn, the last one again once the rest are used. A
/// `tehas limit clear` that succeeds clears the limit, as tehas does, so
/// `limit --json` reads no limit after it unless `clear_keeps` is set.
#[derive(Default)]
struct Fake {
    answers: Mutex<BTreeMap<String, VecDeque<Output>>>,
    calls: Mutex<Vec<String>>,
    clear_keeps: bool,
    /// The hold notes Incus keeps, by machine.
    notes: Mutex<BTreeMap<String, String>>,
    /// Answers for any line that has the text, asked before the others, the
    /// last one registered first: a command the factory's user runs has the
    /// working directory and the environment in front of it.
    containing: Mutex<Vec<(String, Output)>>,
    /// GitHub as the app: the installation on a repository's owner and the
    /// app's login.
    github: common::GitHub,
    /// What each `incus file push` carried, by destination, read while the
    /// source was still there.
    pushed: Mutex<Vec<(String, String)>>,
}

impl Fake {
    fn answer(&self, starts: &str, outs: &[Output]) -> &Self {
        self.answers
            .lock()
            .unwrap()
            .insert(starts.to_owned(), outs.iter().cloned().collect());
        self
    }

    /// Answer any command whose line contains `text`.
    fn containing(&self, text: &str, o: Output) -> &Self {
        self.containing.lock().unwrap().push((text.to_owned(), o));
        self
    }

    fn reply(&self, line: String) -> Output {
        self.calls.lock().unwrap().push(line.clone());
        if let Some((_, o)) = self
            .containing
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(t, _)| line.contains(t.as_str()))
        {
            return o.clone();
        }
        if let Some(answer) = self.note(&line) {
            return answer;
        }
        let mut answers = self.answers.lock().unwrap();
        let Some((_, queue)) = answers
            .iter_mut()
            .filter(|(k, _)| line.starts_with(k.as_str()))
            .max_by_key(|(k, _)| k.len())
        else {
            // Machine a is at its size, 4 CPUs and 8 GiB, and its systemd
            // sees it, unless a test answers otherwise.
            let sized = [
                ("incus config get a limits.cpu", "4\n"),
                ("incus config get a limits.memory", "8GiB\n"),
                ("incus exec a -- systemctl show tehas.slice", "6442450944\n"),
            ];
            // The release prints its settings rules for the install's
            // check, unless a test answers otherwise.
            if line.ends_with("/tehas/current/libexec/console settings rules --json") {
                return out(
                    0,
                    r#"{"api":1,"required":["TEHAS_REPO"],"roles":[],"settings":[
{"name":"TEHAS_REPO","rule":"repo","when":"required","default":null,"reason":"expected owner/name"}]}"#,
                    "",
                );
            }
            let stdout = sized
                .iter()
                .find(|(starts, _)| line.starts_with(starts))
                .map_or("", |(_, o)| o);
            let answer = out(0, stdout, "");
            Self::clear(&mut answers, &line, &answer, self.clear_keeps);
            return answer;
        };
        let answer = if queue.len() > 1 {
            queue.pop_front().unwrap()
        } else {
            queue[0].clone()
        };
        Self::clear(&mut answers, &line, &answer, self.clear_keeps);
        answer
    }

    fn clear(
        answers: &mut BTreeMap<String, VecDeque<Output>>,
        line: &str,
        answer: &Output,
        keeps: bool,
    ) {
        if let Some(factory) = line.strip_suffix(" limit clear")
            && answer.ok()
            && !keeps
        {
            answers.insert(format!("{factory} limit --json"), [no_limit()].into());
        }
    }

    /// `incus config get|set|unset <m> user.industry.hold`, kept as Incus
    /// keeps it, unless a test answers it.
    fn note(&self, line: &str) -> Option<Output> {
        if self.answers.lock().unwrap().contains_key(line) {
            return None;
        }
        let rest = line.strip_prefix("incus config ")?;
        let (verb, rest) = rest.split_once(' ')?;
        let (machine, rest) = rest.split_once(' ')?;
        let value = rest.strip_prefix(hold::KEY)?;
        let mut notes = self.notes.lock().unwrap();
        Some(match verb {
            "get" => out(
                0,
                &format!("{}\n", notes.get(machine).map_or("", String::as_str)),
                "",
            ),
            "set" => {
                notes.insert(machine.to_owned(), value.trim_start().to_owned());
                out(0, "", "")
            }
            "unset" => {
                notes.remove(machine);
                out(0, "", "")
            }
            _ => return None,
        })
    }

    fn held(&self, machine: &str) -> Option<Hold> {
        hold::read(self, machine).unwrap()
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn ran(&self, start: &str) -> bool {
        self.calls().iter().any(|c| c.starts_with(start))
    }
}

impl Runner for Fake {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Ok(self.reply(format!("{program} {}", args.join(" "))))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        if program == "incus"
            && args.len() > 3
            && args[..2] == ["file", "push"]
            && let Ok(text) = std::fs::read_to_string(&args[2])
        {
            self.pushed.lock().unwrap().push((args[3].clone(), text));
        }
        self.ask(program, args)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let line = format!("input: {program} {}", args.join(" "));
        // The release takes every value of the install's check: one answer
        // per name and value pair.
        if line.ends_with("/tehas/current/libexec/console settings valid") {
            self.calls.lock().unwrap().push(line);
            let pairs = stdin.iter().filter(|b| **b == 0).count() / 2;
            return Ok(Output {
                status: Some(0),
                stdout: b"0\0\0".repeat(pairs),
                stderr: String::new(),
            });
        }
        Ok(self.reply(line))
    }

    fn github_api(&self) -> String {
        self.github.url()
    }
}

impl Backend for Fake {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        Ok(self.reply(format!("tehas@{factory} {}", args.join(" "))))
    }
}

fn state(status: &str) -> Output {
    out(0, &json!({"status": status}).to_string(), "")
}

fn drain_answer(running: &[u64]) -> Output {
    let v = json!({
        "api": 1,
        "drained": running.is_empty(),
        "running": running,
        "limit": {"state": "ok", "cycles": 0, "plan": false, "reason": "draining"},
    });
    out(i32::from(!running.is_empty()), &v.to_string(), "")
}

/// The same from tehas 1.0, which exits 3 while cycles still run.
fn drain_answer_3(running: &[u64]) -> Output {
    Output {
        status: Some(if running.is_empty() { 0 } else { 3 }),
        ..drain_answer(running)
    }
}

fn status(limit: Value) -> Output {
    let mut v: Value = serde_json::from_str(STATUS).unwrap();
    v["limit"] = limit;
    out(0, &v.to_string(), "")
}

fn drained_limit() -> Value {
    json!({"state": "ok", "cycles": 0, "plan": false})
}

fn limit_shown(json: &str) -> Output {
    out(0, json, "")
}

fn no_limit() -> Output {
    limit_shown(r#"{"api":1,"state":"none"}"#)
}

fn a_drain() -> Output {
    limit_shown(r#"{"api":1,"state":"ok","cycles":0,"plan":false,"reason":"draining"}"#)
}

fn a_persons_limit() -> Output {
    limit_shown(r#"{"api":1,"state":"ok","cycles":1,"plan":false,"reason":"quiet weekend"}"#)
}

/// The note a person's drain or stop asks for.
fn asked(reason: Option<&str>) -> Hold {
    Hold {
        since: "2026-11-01T10:00:00Z".to_owned(),
        by: "tehas".to_owned(),
        reason: reason.map(str::to_owned),
        stopped: false,
    }
}

fn quiet() -> impl FnMut(&str) {
    |_: &str| {}
}

const PATH: &str = "PATH=/home/tehas/tehas/bin:/home/tehas/.local/bin:/home/tehas/.cargo/bin:\
/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

// --- The machine's state ----------------------------------------------------

#[test]
fn the_machine_state_comes_from_incus() {
    let f = Fake::default();
    f.answer("incus query /1.0/instances/a/state", &[state("Running")]);
    assert_eq!(machine(&f, "a"), Ok(Machine::Running));
    f.answer("incus query /1.0/instances/a/state", &[state("Stopped")]);
    assert_eq!(machine(&f, "a"), Ok(Machine::Stopped));
    f.answer(
        "incus query /1.0/instances/a/state",
        &[out(1, "", "Error: Instance not found")],
    );
    assert_eq!(machine(&f, "a"), Ok(Machine::Missing));
}

#[test]
fn an_unclear_machine_state_is_an_error_not_missing() {
    let f = Fake::default();
    f.answer(
        "incus query /1.0/instances/a/state",
        &[out(1, "", "Error: permission denied")],
    );
    assert!(machine(&f, "a").is_err());
    f.answer("incus query /1.0/instances/a/state", &[state("Frozen")]);
    assert!(machine(&f, "a").is_err());
}

// --- Drain ------------------------------------------------------------------

#[tokio::test]
async fn drain_asks_again_until_no_cycle_runs() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer(
        "tehas@a drain",
        &[
            drain_answer(&[12, 14]),
            drain_answer(&[12, 14]),
            drain_answer(&[12]),
            drain_answer(&[]),
        ],
    );
    let mut said = Vec::new();
    drain(&f, "a", DRAIN_FOR, &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    let mut expected = vec!["tehas@a limit --json".to_owned()];
    expected.extend(vec![format!("tehas@a drain --wait {DRAIN_WAIT} --json"); 4]);
    assert_eq!(f.calls(), expected);
    assert_eq!(
        said,
        [
            "draining; waiting for #12, #14 to finish",
            "draining; waiting for #12 to finish",
            "drained: no cycle runs, and none starts until undrain",
        ],
        "said once per change"
    );
}

#[tokio::test]
async fn drain_waits_on_a_tehas_1_factory_that_exits_3_while_cycles_run() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer(
        "tehas@a drain",
        &[drain_answer_3(&[12]), drain_answer_3(&[])],
    );
    let mut said = Vec::new();
    drain(&f, "a", DRAIN_FOR, &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(
        said,
        [
            "draining; waiting for #12 to finish",
            "drained: no cycle runs, and none starts until undrain",
        ]
    );
}

/// A factory whose `tehas drain --wait` takes its whole wait, as it does
/// while a cycle runs. With the clock paused the wait passes at once.
struct Slow<'a>(&'a Fake);

impl Backend for Slow<'_> {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        if args.first().is_some_and(|a| a == "drain") {
            tokio::time::sleep(Duration::from_secs(u64::from(DRAIN_WAIT))).await;
        }
        Backend::run(self.0, factory, args).await
    }
}

#[tokio::test(start_paused = true)]
async fn a_drain_stops_waiting_at_its_bound_and_keeps_the_drain() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[12, 14])]);
    let bound = Duration::from_secs(20 * 60);
    let began = tokio::time::Instant::now();
    let mut said = Vec::new();
    let e = drain(&Slow(&f), "a", bound, &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap_err();
    assert!(e.contains("#12, #14 still running after 20m"), "{e}");
    assert!(e.contains("the drain stays in place"), "{e}");
    assert!(e.contains("no cycle was stopped"), "{e}");
    assert!(tokio::time::Instant::now() - began >= bound);
    // Every call was a drain or the limit read: nothing stopped a cycle and
    // nothing cleared the drain.
    assert!(f.calls().iter().all(|c| {
        c == "tehas@a limit --json" || c == &format!("tehas@a drain --wait {DRAIN_WAIT} --json")
    }));
    assert_eq!(said[0], "draining; waiting for #12, #14 to finish");
}

#[tokio::test(start_paused = true)]
async fn a_drain_says_it_still_waits_while_the_same_cycles_run() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[12])]);
    let mut said = Vec::new();
    drain(
        &Slow(&f),
        "a",
        3 * STILL_EVERY + Duration::from_secs(10),
        &mut |l: &str| {
            said.push(l.to_owned());
        },
    )
    .await
    .unwrap_err();
    assert_eq!(
        said,
        [
            "draining; waiting for #12 to finish",
            "still waiting for #12 after 5m",
            "still waiting for #12 after 10m",
            "still waiting for #12 after 15m",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_change_in_the_cycles_is_said_at_once_and_restarts_the_still_line() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    // 5 s a call: 60 calls are the first 5 minutes.
    let mut answers = vec![drain_answer(&[12, 14]); 70];
    answers.extend(vec![drain_answer(&[12]); 70]);
    answers.push(drain_answer(&[]));
    f.answer("tehas@a drain", &answers);
    let mut said = Vec::new();
    drain(&Slow(&f), "a", DRAIN_FOR, &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap();
    assert_eq!(
        said,
        [
            "draining; waiting for #12, #14 to finish",
            "still waiting for #12, #14 after 5m",
            "draining; waiting for #12 to finish",
            "still waiting for #12 after 10m",
            "drained: no cycle runs, and none starts until undrain",
        ]
    );
}

#[test]
fn the_drain_wait_fits_the_run_timeout() {
    // At 15 s of a 20 s timeout the call was cut off before it answered
    // (#134): the rest must cover `incus`, `runuser` and tehas's start.
    const HEADROOM: Duration = Duration::from_secs(10);
    assert!(Duration::from_secs(u64::from(DRAIN_WAIT)) + HEADROOM <= RUN_TIMEOUT);
}

#[tokio::test]
async fn a_drain_that_fails_stops() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[out(78, "", "tehas: no instance")]);
    let e = drain(&f, "a", DRAIN_FOR, &mut quiet()).await.unwrap_err();
    assert!(e.contains("exit 78"), "{e}");
}

#[tokio::test]
async fn drain_does_not_replace_a_persons_limit() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[a_persons_limit()]);
    let e = drain(&f, "a", DRAIN_FOR, &mut quiet()).await.unwrap_err();
    assert!(e.contains("quiet weekend"), "{e}");
    assert!(!f.ran("tehas@a drain"));
}

#[tokio::test]
async fn a_limit_in_an_unknown_state_is_neither_drained_nor_undrained() {
    let unknown = || limit_shown(r#"{"api":1,"state":"frozen","cycles":0}"#);
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[unknown()]);
    let e = drain(&f, "a", DRAIN_FOR, &mut quiet()).await.unwrap_err();
    assert!(e.contains("does not know"), "{e}");
    assert!(!f.ran("tehas@a drain"));

    let f = Fake::default();
    f.answer("tehas@a limit --json", &[unknown()]);
    let e = undrain(&f, "a", &mut quiet()).await.unwrap_err();
    assert!(e.contains("does not know"), "{e}");
    assert!(!f.ran("tehas@a limit clear"));
}

// --- Undrain ----------------------------------------------------------------

#[tokio::test]
async fn undrain_clears_only_a_drain() {
    let f = Fake::default();
    f.answer(
        "tehas@a limit --json",
        &[out(
            0,
            r#"{"api":1,"state":"ok","cycles":0,"plan":false,"reason":"draining"}"#,
            "",
        )],
    );
    undrain(&f, "a", &mut quiet()).await.unwrap();
    assert!(f.ran("tehas@a limit clear"));

    let f = Fake::default();
    f.answer(
        "tehas@a limit --json",
        &[out(
            0,
            r#"{"api":1,"state":"ok","cycles":1,"plan":false,"reason":"quiet weekend"}"#,
            "",
        )],
    );
    let e = undrain(&f, "a", &mut quiet()).await.unwrap_err();
    assert!(e.contains("a person set it"), "{e}");
    assert!(!f.ran("tehas@a limit clear"));
}

#[tokio::test]
async fn undrain_leaves_an_expiring_limit_to_the_loop() {
    let f = Fake::default();
    f.answer(
        "tehas@a limit --json",
        &[out(
            0,
            r#"{"api":1,"state":"ok","cycles":1,"plan":true,"until":"2026-10-17T14:05:00Z","reason":"industry: room given"}"#,
            "",
        )],
    );
    undrain(&f, "a", &mut quiet()).await.unwrap();
    assert!(!f.ran("tehas@a limit clear"));
}

#[tokio::test]
async fn undrain_says_the_limit_it_left_and_the_one_it_cleared() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    let mut said = Vec::new();
    undrain(&f, "a", &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(said, ["not drained, nothing to clear; its limit: none"]);

    let f = Fake::default();
    f.answer(
        "tehas@a limit --json",
        &[limit_shown(
            r#"{"api":1,"state":"ok","cycles":1,"plan":true,"until":"2026-10-17T14:05:00Z","reason":"industry: room given"}"#,
        )],
    );
    let mut said = Vec::new();
    undrain(&f, "a", &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(
        said,
        ["not drained, nothing to clear; its limit: ok until 2026-10-17T14:05:00Z"]
    );

    let f = Fake::default();
    f.answer("tehas@a limit --json", &[a_drain()]);
    let mut said = Vec::new();
    undrain(&f, "a", &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(
        f.calls(),
        [
            "tehas@a limit --json",
            "tehas@a limit clear",
            "tehas@a limit --json"
        ],
        "the limit is read again after the clear"
    );
    assert_eq!(
        said,
        ["undrained: the drain is cleared and the loop sets its limits again; its limit: none"]
    );
}

#[tokio::test]
async fn an_undrain_whose_clear_did_not_take_fails() {
    let f = Fake {
        clear_keeps: true,
        ..Fake::default()
    };
    f.answer("tehas@a limit --json", &[a_drain()]);
    let mut said = Vec::new();
    let e = undrain(&f, "a", &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap_err();
    assert!(e.contains("still holds its drain"), "{e}");
    assert!(said.is_empty(), "no undrained line: {said:?}");
}

#[tokio::test]
async fn an_undrain_that_cannot_read_the_limit_after_the_clear_fails() {
    for after in [
        out(1, "", "tehas: limit file unreadable"),
        limit_shown(r#"{"api":1,"state":"unreadable"}"#),
        // A state industry does not know.
        limit_shown(r#"{"api":1,"state":"frozen"}"#),
        a_persons_limit(),
    ] {
        let f = Fake {
            clear_keeps: true,
            ..Fake::default()
        };
        f.answer("tehas@a limit --json", &[a_drain(), after]);
        let e = undrain(&f, "a", &mut quiet()).await.unwrap_err();
        assert!(e.starts_with("tehas limit clear ran, but"), "{e}");
    }
}

// --- The hold note -----------------------------------------------------------

#[tokio::test]
async fn a_drain_with_a_reason_is_held_until_undrain() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    let mut said = Vec::new();
    drain_held(
        &f,
        &f,
        "a",
        &asked(Some("the owner keeps it down for the move")),
        DRAIN_FOR,
        &mut |l: &str| said.push(l.to_owned()),
    )
    .await
    .unwrap();
    let held = f.held("a").expect("a note");
    assert_eq!(
        hold::shown(Some(&held)),
        "held drained since 2026-11-01T10:00:00Z by tehas: the owner keeps it down for the move"
    );
    assert!(said.iter().all(|l| !l.contains("hold note")), "{said:?}");

    f.answer("tehas@a limit --json", &[a_drain()]);
    let mut said = Vec::new();
    undrain_held(&f, &f, "a", &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(f.held("a"), None, "undrain clears the note");
    assert_eq!(hold::shown(None), "not held");
    assert_eq!(said.last().unwrap(), "the hold note is cleared");
}

#[tokio::test]
async fn a_drain_without_a_reason_says_so() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    drain_held(&f, &f, "a", &asked(None), DRAIN_FOR, &mut quiet())
        .await
        .unwrap();
    assert_eq!(
        f.held("a").unwrap().line(),
        "drained since 2026-11-01T10:00:00Z by tehas: no reason given"
    );
}

#[tokio::test(start_paused = true)]
async fn a_drain_that_stops_waiting_keeps_its_note() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[12])]);
    let bound = Duration::from_secs(u64::from(DRAIN_WAIT) * 2);
    drain_held(
        &f,
        &Slow(&f),
        "a",
        &asked(Some("move")),
        bound,
        &mut quiet(),
    )
    .await
    .unwrap_err();
    assert_eq!(f.held("a").unwrap().reason.as_deref(), Some("move"));
}

#[tokio::test]
async fn a_refused_drain_leaves_no_note() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[a_persons_limit()]);
    drain_held(&f, &f, "a", &asked(Some("move")), DRAIN_FOR, &mut quiet())
        .await
        .unwrap_err();
    assert_eq!(f.held("a"), None);
    assert!(!f.ran("incus config set"));
}

#[tokio::test]
async fn an_undrain_that_fails_keeps_the_note() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    drain_held(&f, &f, "a", &asked(Some("move")), DRAIN_FOR, &mut quiet())
        .await
        .unwrap();
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer("tehas@a limit clear", &[out(1, "", "tehas: no")]);
    undrain_held(&f, &f, "a", &mut quiet()).await.unwrap_err();
    assert!(f.held("a").is_some());
}

#[tokio::test]
async fn a_stop_marks_the_drains_note_stopped_and_a_start_unmarks_it() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    drain_held(&f, &f, "a", &asked(Some("move")), DRAIN_FOR, &mut quiet())
        .await
        .unwrap();
    f.answer("incus query", &[state("Running")]);
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    let later = Hold {
        since: "2026-11-01T11:00:00Z".to_owned(),
        ..asked(None)
    };
    stop(&f, &f, "a", later, &mut quiet()).await.unwrap();
    assert_eq!(
        f.held("a").unwrap().line(),
        "stopped since 2026-11-01T10:00:00Z by tehas: move",
        "held since the drain, with its reason"
    );

    f.answer("incus query", &[state("Stopped")]);
    start(&f, "a", &mut quiet()).unwrap();
    assert_eq!(
        f.held("a").unwrap().line(),
        "drained since 2026-11-01T10:00:00Z by tehas: move",
        "the drain still holds after a start"
    );
}

#[tokio::test]
async fn a_stop_with_a_reason_replaces_the_drains() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[no_limit()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    drain_held(&f, &f, "a", &asked(Some("move")), DRAIN_FOR, &mut quiet())
        .await
        .unwrap();
    f.answer("incus query", &[state("Stopped")]);
    stop(&f, &f, "a", asked(Some("down for the night")), &mut quiet())
        .await
        .unwrap();
    assert_eq!(
        f.held("a").unwrap().reason.as_deref(),
        Some("down for the night")
    );
}

#[test]
fn a_note_that_does_not_read_is_an_error() {
    let f = Fake::default();
    f.answer(
        &format!("incus config get a {}", hold::KEY),
        &[out(0, "{not json\n", "")],
    );
    assert!(hold::read(&f, "a").is_err());
    f.answer(
        &format!("incus config get a {}", hold::KEY),
        &[out(1, "", "Error: permission denied")],
    );
    assert!(hold::read(&f, "a").is_err());
    f.answer(
        &format!("incus config get a {}", hold::KEY),
        &[out(1, "", "Error: Instance not found")],
    );
    assert_eq!(hold::read(&f, "a"), Ok(None), "no machine holds no note");
}

#[test]
fn a_reason_stays_one_line_of_a_report() {
    assert!(hold::check_reason("down for the move").is_ok());
    assert!(hold::check_reason("  ").is_err());
    assert!(hold::check_reason("one\ntwo").is_err());
    assert!(hold::check_reason("one\ttwo").is_err());
    assert!(hold::check_reason(&"x".repeat(hold::REASON_MAX + 1)).is_err());
    assert!(hold::check_reason(&"x".repeat(hold::REASON_MAX)).is_ok());
}

#[test]
fn a_note_names_a_login_or_unknown() {
    assert_eq!(hold::who(Some("tehas")), "tehas");
    assert_eq!(hold::who(Some("")), "unknown");
    assert_eq!(hold::who(Some("a b")), "unknown");
    assert_eq!(hold::who(Some("x\n")), "unknown");
    assert_eq!(hold::who(None), "unknown");
}

// --- Start ------------------------------------------------------------------

#[test]
fn start_starts_a_stopped_machine_only() {
    let f = Fake::default();
    f.answer("incus query", &[state("Stopped")]);
    start(&f, "a", &mut quiet()).unwrap();
    assert!(f.ran("incus start a"));

    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    start(&f, "a", &mut quiet()).unwrap();
    assert!(!f.ran("incus start"));

    let f = Fake::default();
    f.answer("incus query", &[out(1, "", "Error: Instance not found")]);
    let e = start(&f, "a", &mut quiet()).unwrap_err();
    assert!(e.contains("industry factory create a"), "{e}");
}

// --- Stop (rule 3) ----------------------------------------------------------

#[tokio::test]
async fn stop_stops_a_drained_machine() {
    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    f.answer("tehas@a drain --json", &[drain_answer(&[])]);
    stop(&f, &f, "a", asked(None), &mut quiet()).await.unwrap();
    assert!(f.ran("incus stop a"));
}

#[tokio::test]
async fn stop_reads_a_status_that_exits_1() {
    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    let drained = status(drained_limit());
    f.answer(
        "tehas@a status --json",
        &[out(1, &String::from_utf8(drained.stdout).unwrap(), "")],
    );
    f.answer("tehas@a drain --json", &[drain_answer(&[])]);
    stop(&f, &f, "a", asked(None), &mut quiet()).await.unwrap();
    assert!(f.ran("incus stop a"));
}

#[tokio::test]
async fn stop_refuses_a_factory_that_is_not_drained() {
    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    f.answer(
        "tehas@a status --json",
        &[status(
            json!({"state": "ok", "cycles": 0, "plan": false, "until": "2026-10-17T14:05:00Z"}),
        )],
    );
    let e = stop(&f, &f, "a", asked(None), &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("industry factory drain a"), "{e}");
    assert!(!f.ran("tehas@a drain"), "stop does not start a drain");
    assert!(!f.ran("incus stop"));
}

#[tokio::test]
async fn stop_refuses_while_a_cycle_runs() {
    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    f.answer("tehas@a drain --json", &[drain_answer(&[12])]);
    let e = stop(&f, &f, "a", asked(None), &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains("#12"), "{e}");
    assert!(!f.ran("incus stop"));
}

#[tokio::test]
async fn stop_refuses_when_the_factory_cannot_say() {
    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    f.answer(
        "tehas@a status --json",
        &[out(78, "", "tehas: no instance")],
    );
    assert!(stop(&f, &f, "a", asked(None), &mut quiet()).await.is_err());
    assert!(!f.ran("incus stop"));
}

#[tokio::test]
async fn a_stopped_machine_is_left_as_it_is() {
    let f = Fake::default();
    f.answer("incus query", &[state("Stopped")]);
    stop(&f, &f, "a", asked(None), &mut quiet()).await.unwrap();
    assert!(!f.ran("incus stop"));
    assert!(!f.ran("tehas@"));
    assert!(
        f.held("a").is_some_and(|h| h.stopped),
        "a stop on purpose is noted"
    );
}

// --- Destroy ----------------------------------------------------------------

#[test]
fn destroy_needs_the_disk_named() {
    let f = Fake::default();
    f.answer("incus query", &[state("Stopped")]);
    let e = destroy(&f, "a", false, &mut quiet()).unwrap_err();
    assert!(e.contains("--delete-disk"), "{e}");
    assert!(f.calls().is_empty(), "refused before asking anything");
}

#[test]
fn destroy_deletes_only_a_stopped_machine() {
    let f = Fake::default();
    f.answer("incus query", &[state("Running")]);
    let e = destroy(&f, "a", true, &mut quiet()).unwrap_err();
    assert!(e.contains("industry factory stop a"), "{e}");
    assert!(!f.ran("incus delete"));

    let f = Fake::default();
    f.answer("incus query", &[state("Stopped")]);
    destroy(&f, "a", true, &mut quiet()).unwrap();
    assert_eq!(f.calls().last().unwrap(), "incus delete a");

    let f = Fake::default();
    f.answer("incus query", &[out(1, "", "Error: Instance not found")]);
    destroy(&f, "a", true, &mut quiet()).unwrap();
    assert!(!f.ran("incus delete"));
}

// --- Upgrade ----------------------------------------------------------------

/// The industry's app key as its secrets hold it.
fn key_line() -> String {
    use base64::Engine;
    let pem = include_str!("../../../github-app/tests/fixtures/test-app-key.pem");
    format!(
        "INDUSTRY_GITHUB_APP_KEY={}\n",
        base64::engine::general_purpose::STANDARD.encode(pem)
    )
}

/// A repository with one factory at `tag`, and its tokens outside it.
struct Dirs {
    root: testing::TestDir,
    repo: PathBuf,
    secrets: PathBuf,
    settings: settings::Settings,
}

impl Dirs {
    /// A factory made from a checkout, as the first ones were.
    fn new(tag: &str) -> Dirs {
        Dirs::with(
            tag,
            settings::Source::Checkout {
                platform: "/srv/tehas".to_owned(),
            },
        )
    }

    /// A factory made from a release, the default.
    fn release(tag: &str) -> Dirs {
        Dirs::with(
            tag,
            settings::Source::Release {
                repo: "tehas-app/tehas".to_owned(),
            },
        )
    }

    fn with(tag: &str, source: settings::Source) -> Dirs {
        let root = testing::TestDir::new("industry-lifecycle-test");
        let repo = root.join("repo");
        let secrets = root.join("secrets");
        let dir = repo.join("factories/a");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&secrets).unwrap();
        // The settings as the checkout holds them: `--tag` has a
        // factory.toml to change, and the command loads them again after it.
        let from = match &source {
            settings::Source::Checkout { platform } => format!("platform = {platform:?}"),
            settings::Source::Release { repo } => format!("release_repo = {repo:?}"),
        };
        std::fs::write(
            repo.join("industry.toml"),
            format!(
                "[github]\napp_id = 123456\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\n{from}\n\n\
                 [pool.main]\nceiling = 1\nmax_wait = 86400\n\n\
                 [size.small]\ncpus = 4\nmemory_gib = 8\nconcurrency = 3\n"
            ),
        )
        .unwrap();
        std::fs::write(dir.join("factory.toml"), factory_toml(tag)).unwrap();
        std::fs::write(
            dir.join("instance.env"),
            "TEHAS_REPO=acme/a\nTEHAS_CONTROL_ISSUE=7\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
             PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=m\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("models.json"),
            r#"{"providers":{"local":{"baseUrl":"https://models.example/v1","apiKey":"unused"}}}"#,
        )
        .unwrap();
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        let env = secrets.join("a.env");
        // A secret the command reads and never exec's, so the 0600 is set
        // here: nothing of ours has it open for writing at an exec.
        std::fs::write(&env, key_line()).unwrap();
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
        let settings = settings::Settings {
            models: Default::default(),
            refused: Default::default(),
            backend: settings::Backend::Incus {
                user: "tehas".to_owned(),
                image: settings::IMAGE_DEFAULT.to_owned(),
                source,
            },
            pools: BTreeMap::from([(
                "main".to_owned(),
                settings::Pool {
                    ceiling: 1,
                    max_wait: 86_400,
                    stuck_after: settings::STUCK_AFTER_DEFAULT,
                    budget: settings::Budget::default(),
                },
            )]),
            sizes: BTreeMap::from([(
                "small".to_owned(),
                settings::Size {
                    cpus: 4,
                    memory_gib: 8,
                    concurrency: 3,
                },
            )]),
            factories: BTreeMap::from([(
                "a".to_owned(),
                settings::Factory {
                    models: Default::default(),
                    name: "a".to_owned(),
                    dir,
                    tag: tag.to_owned(),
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
            )]),
            gateway: None,
            millwright: None,
            workshop: None,
            notes: Vec::new(),
            github: Some(settings::Github { app_id: 1 }),
            concierge: None,
            wizard: None,
            obeya: None,
            mcp: None,
            archive: None,
            warehouse: None,
            fleet: None,
            disk: Default::default(),
            developers: Default::default(),
            skills: Default::default(),
            apps: Default::default(),
            patrol: None,
            engineer: None,
        };
        Dirs {
            root,
            repo,
            secrets,
            settings,
        }
    }
}

/// `factories/a/factory.toml`, as the checkout holds it.
fn factory_toml(tag: &str) -> String {
    format!("tag = {tag:?}\npool = \"main\"\nsize = \"small\"\n")
}

impl Dirs {
    /// Where the test's `logger` writes, one line per call.
    fn journal_path(&self) -> PathBuf {
        self.root.join("journal")
    }

    /// What `factories/a/factory.toml` says now.
    fn factory(&self) -> String {
        std::fs::read_to_string(self.repo.join("factories/a/factory.toml")).unwrap()
    }
}

fn api(tag: &str) -> Output {
    out(
        0,
        &json!({"api": 1, "tehas": tag, "repo": "acme/a", "features": ["status", "limit", "drain"]})
            .to_string(),
        "",
    )
}

/// A machine that is there, at `from`, and reports `to` once installed.
fn upgradable(from: &str, to: &str) -> Fake {
    let f = Fake::default();
    f.answer("tehas@a api --json", &[api(from), api(to)]);
    f.answer("tehas@a limit --json", &[no_limit(), no_limit(), a_drain()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    f.answer("incus exec a -- id -u tehas", &[out(0, "1001\n", "")]);
    f.answer("incus exec a -- id -g tehas", &[out(0, "1001\n", "")]);
    // Not behind, unless a test says so.
    f.answer(
        "tehas@a status --json",
        &[versions(from, from, Some(false))],
    );
    f
}

/// `tehas status --json` with `versions.platform`: the release the factory
/// runs, the newest one it knows of, and whether it is behind.
fn versions(release: &str, latest: &str, behind: Option<bool>) -> Output {
    let mut v: Value = serde_json::from_str(STATUS).unwrap();
    v["versions"] = json!({
        "platform": {"release": release, "latest": latest, "behind": behind},
        "rukas": {}
    });
    out(0, &v.to_string(), "")
}

async fn run_upgrade(f: &Fake, d: &Dirs) -> (Result<(), Stop>, Vec<String>) {
    run_upgrade_with(f, d, false).await
}

async fn run_upgrade_with(f: &Fake, d: &Dirs, no_drain: bool) -> (Result<(), Stop>, Vec<String>) {
    run_at(f, d, no_drain, None).await
}

/// The command with `--tag`.
async fn run_tag(f: &Fake, d: &Dirs, tag: &str) -> (Result<(), Stop>, Vec<String>) {
    run_at(f, d, false, Some(tag)).await
}

async fn run_at(
    f: &Fake,
    d: &Dirs,
    no_drain: bool,
    tag: Option<&str>,
) -> (Result<(), Stop>, Vec<String>) {
    let mut said = Vec::new();
    let r = upgrade(
        f,
        f,
        &d.settings,
        Upgrade {
            repo: &d.repo,
            secrets: &d.secrets,
            name: "a",
            no_drain,
            tag,
        },
        &mut |l: &str| said.push(l.to_owned()),
    )
    .await;
    (r, said)
}

/// The exit code `industry factory upgrade` takes for this outcome, and what
/// it said: 78 for a value industry cannot use, having written nothing, and 1
/// for a factory or its machine that refused.
fn outcome(r: Result<(), Stop>) -> (u8, String) {
    match r {
        Ok(()) => (0, String::new()),
        Err(Stop::Settings(e)) => (78, e),
        Err(Stop::Failed(e)) => (1, e),
    }
}

/// The calls match `steps` in this order, each found by a part of it.
fn in_order(calls: &[String], steps: &[&str]) {
    let mut from = 0;
    for step in steps {
        let at = calls[from..]
            .iter()
            .position(|c| c.contains(step))
            .unwrap_or_else(|| panic!("{step} not after call {from} in {calls:#?}"));
        from += at + 1;
    }
}

/// Factory `a` on industry's models, its pool without a model server.
fn on_an_empty_pool(d: &mut Dirs) {
    std::fs::remove_file(d.repo.join("factories/a/models.json")).unwrap();
    d.settings.gateway = Some(settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: None,
        servers: BTreeMap::from([("main".to_owned(), Vec::new())]),
        models: r#"{"providers":{"local":{"models":[{"id":"m"}]}}}"#.to_owned(),
        catalog: None,
    });
}

#[tokio::test]
async fn upgrade_stops_before_the_drain_on_a_pool_with_no_servers() {
    let mut d = Dirs::release("v0.31.0");
    on_an_empty_pool(&mut d);
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    let Err(Stop::Failed(e)) = r else {
        panic!("a refusal: {r:?}");
    };
    assert!(e.contains("[pool.main] servers"), "{e}");
    let calls = f.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("drain") || c.contains("update")),
        "{calls:#?}"
    );
}

#[tokio::test]
async fn upgrade_of_an_instance_env_that_leaves_out_a_required_setting_stops_before_the_drain() {
    for d in [Dirs::release("v0.31.0"), Dirs::new("v0.31.0")] {
        std::fs::write(
            d.repo.join("factories/a/instance.env"),
            "TEHAS_REPO=acme/a\nTEHAS_CONTROL_ISSUE=7\n\
             PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=m\n",
        )
        .unwrap();
        let f = upgradable("v0.30.0", "v0.31.0");
        let (r, _) = run_upgrade(&f, &d).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 78, "{e}");
        assert!(e.contains("TEHAS_ALLOWED_LABELERS"), "{e}");
        assert!(e.contains("requires it"), "{e}");
        let calls = f.calls();
        assert!(
            !calls.iter().any(|c| c.contains("drain")
                || c.contains("limit")
                || c.contains("archive")
                || c.contains("update")),
            "{calls:#?}"
        );
    }
}

#[tokio::test]
async fn upgrade_without_a_drain_runs_no_setup_so_an_empty_pool_is_no_reason_to_stop() {
    let mut d = Dirs::release("v0.31.0");
    on_an_empty_pool(&mut d);
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
}

#[tokio::test]
async fn upgrade_at_its_tag_already_has_nothing_to_refuse() {
    let mut d = Dirs::release("v0.30.0");
    on_an_empty_pool(&mut d);
    let f = upgradable("v0.30.0", "v0.30.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
}

#[tokio::test]
async fn upgrade_drains_swaps_the_checkout_installs_checks_and_undrains() {
    let d = Dirs::new("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    in_order(
        &calls,
        &[
            "tehas@a drain --wait",
            "git clone --quiet --branch v0.31.0",
            "-- rm -rf -- /home/tehas/tehas-upgrade",
            "incus file push --recursive",
            "-- mv -T /home/tehas/tehas/platform /home/tehas/tehas-upgrade/old",
            "-- mv -T /home/tehas/tehas-upgrade/platform /home/tehas/tehas/platform",
            "./install.sh --check",
            "tehas@a api --json",
            "-- rm -rf -- /home/tehas/tehas-upgrade",
            "tehas@a limit clear",
        ],
    );
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("incus file push --recursive")
                && c.ends_with("a/home/tehas/tehas-upgrade/")),
        "staged beside ~/tehas, not in it: {calls:#?}"
    );
    assert!(said.contains(&"at v0.31.0".to_owned()), "{said:?}");
}

#[tokio::test]
async fn upgrade_at_the_tag_already_does_nothing() {
    let d = Dirs::new("v0.30.0");
    let f = upgradable("v0.30.0", "v0.30.0");
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert_eq!(
        f.calls(),
        [
            "tehas@a api --json",
            "incus config get a user.industry.drain"
        ]
    );
    assert_eq!(said, ["already at v0.30.0"]);
}

#[tokio::test]
async fn a_factory_drained_before_stays_drained() {
    let d = Dirs::new("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    f.answer("tehas@a limit --json", &[a_drain()]);
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(!f.ran("tehas@a limit clear"));
    assert!(said.iter().any(|l| l.contains("stays drained")), "{said:?}");
}

#[tokio::test]
async fn a_drain_an_earlier_upgrade_left_is_cleared_when_this_one_succeeds() {
    let d = Dirs::new("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer(
        "incus config get a user.industry.drain",
        &[out(0, "upgrade\n", "")],
    );
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    in_order(
        &f.calls(),
        &[
            "tehas@a drain --wait",
            "incus config set a user.industry.drain upgrade",
            "tehas@a limit clear",
            "incus config unset a user.industry.drain",
        ],
    );
    assert!(
        !said.iter().any(|l| l.contains("stays drained")),
        "{said:?}"
    );
}

#[tokio::test]
async fn an_upgrade_marks_its_drain_and_clears_the_mark_after() {
    let d = Dirs::new("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    in_order(
        &f.calls(),
        &[
            "tehas@a drain --wait",
            "incus config set a user.industry.drain upgrade",
            "tehas@a limit clear",
            "incus config unset a user.industry.drain",
        ],
    );
}

/// Issue 1507: an upgrade that stopped after the move leaves the factory at
/// its tag with the upgrade's drain on. The retry installs again and only
/// then undrains; it does not say "already at".
#[tokio::test]
async fn a_factory_at_its_tag_with_an_upgrades_drain_is_installed_again_before_the_undrain() {
    let d = Dirs::new("v0.30.0");
    let f = upgradable("v0.30.0", "v0.30.0");
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer(
        "incus config get a user.industry.drain",
        &[out(0, "upgrade\n", "")],
    );
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    in_order(
        &f.calls(),
        &[
            "tehas@a drain --wait",
            "git clone --quiet --branch v0.30.0",
            "./install.sh --check",
            "tehas@a api --json",
            "tehas@a limit clear",
            "incus config unset a user.industry.drain",
        ],
    );
    assert!(
        !said.iter().any(|l| l.starts_with("already at")),
        "{said:?}"
    );
    assert!(said.contains(&"at v0.30.0".to_owned()), "{said:?}");
}

#[tokio::test]
async fn a_release_at_its_tag_with_an_upgrades_drain_runs_setup_again_and_no_update() {
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.31.0", "v0.31.0");
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer(
        "incus config get a user.industry.drain",
        &[out(0, "upgrade\n", "")],
    );
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    assert!(
        !calls.iter().any(|c| c.contains("tehas update --to")),
        "{calls:#?}"
    );
    in_order(
        &calls,
        &[
            "tehas@a drain --wait",
            "/home/tehas/tehas/current/bin/tehas setup",
            "tehas@a api --json",
            "tehas@a limit clear",
            "incus config unset a user.industry.drain",
        ],
    );
}

/// The retry's setup fails again: the factory stays drained and marked.
#[tokio::test]
async fn a_retry_whose_setup_fails_again_keeps_the_drain() {
    let d = Dirs::new("v0.30.0");
    let f = upgradable("v0.30.0", "v0.30.0");
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer(
        "incus config get a user.industry.drain",
        &[out(0, "upgrade\n", "")],
    );
    f.answer("git clone --quiet --branch v0.30.0", &[out(128, "", "no")]);
    let (r, _) = run_upgrade(&f, &d).await;
    let (_, e) = outcome(r);
    assert!(e.contains("stays drained"), "{e}");
    assert!(!f.ran("tehas@a limit clear"), "{:#?}", f.calls());
    assert!(!f.ran("incus config unset a user.industry.drain"));
}

#[tokio::test]
async fn a_failed_upgrade_says_how_its_drain_ends() {
    let d = Dirs::new("v0.31.0");
    let f = upgradable("v0.30.0", "v0.30.0");
    let (r, _) = run_upgrade(&f, &d).await;
    let (_, e) = outcome(r);
    assert!(
        e.contains("until an upgrade succeeds or `industry factory undrain a`"),
        "{e}"
    );
    assert!(f.ran("incus config set a user.industry.drain upgrade"));
    assert!(!f.ran("incus config unset a user.industry.drain"));
}

#[tokio::test]
async fn upgrade_refuses_a_persons_limit() {
    let d = Dirs::new("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    f.answer("tehas@a limit --json", &[a_persons_limit()]);
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("quiet weekend"), "{e}");
    assert!(!f.ran("tehas@a drain") && !f.ran("git clone"));
}

#[tokio::test]
async fn a_failed_install_leaves_the_factory_drained() {
    let d = Dirs::new("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    f.answer(
        &format!(
            "incus exec a --cwd /home/tehas/tehas/platform --env XDG_RUNTIME_DIR=/run/user/1001 \
             --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env {PATH} -- runuser -u tehas -- \
             ./install.sh --check"
        ),
        &[out(1, "", "")],
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(
        e.contains("install.sh --check") && e.contains("stays drained"),
        "{e}"
    );
    assert!(!f.ran("tehas@a limit clear"));
    assert_eq!(
        f.calls()
            .iter()
            .filter(|c| c.contains("rm -rf -- /home/tehas/tehas-upgrade"))
            .count(),
        1,
        "only the clearing before; the old checkout is kept"
    );
}

#[tokio::test]
async fn a_wrong_tag_after_the_install_leaves_the_factory_drained() {
    let d = Dirs::new("v0.31.0");
    let f = upgradable("v0.30.0", "v0.30.0");
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("reports v0.30.0, not v0.31.0"), "{e}");
    assert!(!f.ran("tehas@a limit clear"));
}

// --- Upgrade from a release ---------------------------------------------------

const UPDATE: &str = "incus exec a --cwd /home/tehas --env XDG_RUNTIME_DIR=/run/user/1001 \
    --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus";

#[tokio::test]
async fn upgrade_to_a_release_that_moves_a_pin_levels_the_tools_before_the_check() {
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let check = format!(
        "incus exec a --cwd /home/tehas/tehas/current --env XDG_RUNTIME_DIR=/run/user/1001 \
         --env DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus --env {PATH} -- runuser -u tehas -- \
         ./install.sh --check"
    );
    // Dependencies NOT OK until bootstrap.sh user has run, then all OK.
    f.answer(&check, &[out(1, "", ""), out(0, "", "")]);
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    in_order(
        &f.calls(),
        &[
            "exec /home/tehas/tehas/current/bin/tehas update --to v0.31.0",
            "/home/tehas/tehas/current/bin/tehas setup",
            "./install.sh --check",
            "./bootstrap.sh user",
            "./install.sh --check",
            "tehas@a limit clear",
        ],
    );
    assert!(
        said.contains(&industry::create::LEVEL_TOOLS.to_owned()),
        "{said:?}"
    );
}

#[tokio::test]
async fn upgrade_from_a_release_is_tehas_update_to_then_the_install_again() {
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    in_order(
        &calls,
        &[
            "tehas@a drain --wait",
            "runuser -u tehas -- bash -c . /home/tehas/tehas/env.sh; \
             exec /home/tehas/tehas/current/bin/tehas update --to v0.31.0",
            "/home/tehas/tehas/current/bin/tehas setup --repo acme/a --labelers alice --control-issue 7",
            "--cwd /home/tehas/tehas/current ",
            "tehas@a api --json",
            "tehas@a limit clear",
        ],
    );
    assert!(
        calls
            .iter()
            .any(|c| c.contains("--cwd /home/tehas/tehas/current ")
                && c.ends_with("./install.sh --check")),
        "the install runs from the release: {calls:#?}"
    );
    let update = calls
        .iter()
        .find(|c| c.contains("tehas update --to"))
        .unwrap();
    assert!(
        update.starts_with(UPDATE),
        "as the factory's user, with its units reachable: {update}"
    );
    assert!(
        !calls.iter().any(|c| c.starts_with("git clone")
            || c.starts_with("gh release download")
            || c.contains("tehas-upgrade")
            || c.contains("/install --version")),
        "tehas downloads and checks the release itself: {calls:#?}"
    );
    assert!(said.contains(&"at v0.31.0".to_owned()), "{said:?}");
}

#[tokio::test]
async fn a_failed_tehas_update_leaves_the_factory_drained() {
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    f.answer(
        &format!(
            "{UPDATE} --env {PATH} -- runuser -u tehas -- bash -c . /home/tehas/tehas/env.sh; \
             exec /home/tehas/tehas/current/bin/tehas update --to v0.31.0"
        ),
        &[out(1, "", "")],
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(
        e.contains("tehas update --to v0.31.0") && e.contains("stays drained"),
        "{e}"
    );
    assert!(!f.ran("tehas@a limit clear"));
    assert!(!f.calls().iter().any(|c| c.contains("tehas setup")));
}

/// The instance files pushed before `tehas update`, as the fake recorded
/// them: each `incus file push` line naming a file of the instance directory.
fn early_pushes(calls: &[String]) -> Vec<String> {
    let at = calls
        .iter()
        .position(|c| c.contains("tehas update --to"))
        .expect("tehas update");
    calls[..at]
        .iter()
        .filter(|c| c.starts_with("incus file push ") && c.contains(".config/tehas/instance/"))
        .cloned()
        .collect()
}

#[tokio::test]
async fn upgrade_from_a_release_pushes_the_instance_files_before_tehas_update() {
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    // The image is built by `tehas update`, on the files it finds on the
    // machine: they have to be pushed first (issue 133).
    in_order(
        &calls,
        &[
            "tehas@a drain --wait",
            "instance/instance.env",
            "tehas update --to v0.31.0",
        ],
    );
    // The machine runs v0.30.0, which ignores the installation and the
    // login: neither is looked up, and no pushed copy names them.
    let github = f.github.lines();
    assert!(
        !github
            .iter()
            .any(|l| l.starts_with("GET /repos/") && l.ends_with("/installation")),
        "{github:?}"
    );
    assert!(!github.iter().any(|l| l == "GET /app"), "{github:?}");
    for (to, text) in f.pushed.lock().unwrap().iter() {
        if to.ends_with("/instance.env") {
            assert!(!text.contains("TEHAS_GITHUB_APP_INSTALLATION"), "{text}");
            assert!(!text.contains("TEHAS_BOT_LOGIN"), "{text}");
        }
    }
    let instance = industry::create::instance_on_machine("tehas");
    let dir = d.repo.join("factories/a");
    let pushed = early_pushes(&calls);
    // `incus file push <from> <to> --uid ...`: the machine's name is glued
    // to the destination, so compare the two paths on their own.
    let parts = |line: &str| {
        let a: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(a[..3], ["incus", "file", "push"], "{line}");
        assert_eq!(
            a[5..],
            ["--uid", "1001", "--gid", "1001", "--mode", "0600"],
            "{line}"
        );
        (a[3].to_owned(), a[4].to_owned())
    };
    // The push of `instance.env` is the only one industry reads from a
    // directory of its own: the copy with the size's concurrency, which is
    // gone once the run ends. Its contents are the install's tests.
    let copy = parts(&pushed[0]).0;
    // The prefix is the temp directory `create` writes into, not `/tmp`: a host
    // with TMPDIR set elsewhere, as a factory's sandbox has, puts that copy
    // there, and this assertion is about the copy's shape, not about where the
    // host keeps its temp files.
    let owned = format!("{}/industry-create-a-", std::env::temp_dir().display());
    assert!(
        copy.starts_with(&owned) && copy.ends_with("/instance.env"),
        "industry's own copy of instance.env: {copy}"
    );
    let dir_name = dir.display().to_string();
    let want = [
        (copy, format!("a{instance}/instance.env")),
        (
            format!("{dir_name}/models.json"),
            format!("a{instance}/models.json"),
        ),
        (
            format!("{dir_name}/settings.json"),
            format!("a{instance}/settings.json"),
        ),
    ];
    let got: Vec<(String, String)> = pushed.iter().map(|c| parts(c)).collect();
    assert_eq!(
        got, want,
        "every file of the factory's directory, the repository's own copy, \
         to the instance tehas builds its image on"
    );
}

#[tokio::test]
async fn upgrade_from_a_tehas_older_than_v0_27_0_gives_it_the_installation_and_login() {
    // The machine's tehas runs `tehas update` on the copy pushed before it,
    // and a tag older than v0.27.0 refuses an app ID with no installation.
    // The install after the update, at the new tag, pushes a copy without
    // them, so the new tehas has nothing to warn of.
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.26.0", "v0.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let github = f.github.lines();
    assert!(
        github
            .iter()
            .any(|l| l.starts_with("GET /repos/") && l.ends_with("/installation")),
        "{github:?}"
    );
    assert!(github.iter().any(|l| l == "GET /app"), "{github:?}");
    let envs: Vec<String> = f
        .pushed
        .lock()
        .unwrap()
        .iter()
        .filter(|(to, _)| to.ends_with("/instance.env"))
        .map(|(_, text)| text.clone())
        .collect();
    assert_eq!(envs.len(), 2, "before tehas update and at the install");
    assert!(
        envs[0].contains("TEHAS_GITHUB_APP_INSTALLATION=") && envs[0].contains("TEHAS_BOT_LOGIN="),
        "{}",
        envs[0]
    );
    assert!(
        !envs[1].contains("TEHAS_GITHUB_APP_INSTALLATION") && !envs[1].contains("TEHAS_BOT_LOGIN"),
        "{}",
        envs[1]
    );
}

#[tokio::test]
async fn upgrade_from_a_release_pushes_the_tokens_before_tehas_update() {
    // A factory's env from an older industry still held GH_CYCLE_TOKEN,
    // which tehas from v0.27.0 refuses: `tehas update` read it and stopped,
    // leaving the factory drained (issue 972). The upgrade pushes the tokens
    // `create` would, first.
    let d = Dirs::release("v0.31.0");
    let env = d.secrets.join("a.env");
    std::fs::write(&env, format!("{}GH_CYCLE_TOKEN=ghp_x\n", key_line())).unwrap();
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let calls = f.calls();
    let to = "a/home/tehas/.config/tehas/env";
    let update = calls
        .iter()
        .position(|c| c.contains("tehas update --to v0.31.0"))
        .expect("tehas update");
    assert!(
        calls[..update]
            .iter()
            .any(|c| c.starts_with("incus file push ") && c.contains(&format!(" {to} "))),
        "the tokens are pushed before tehas update: {calls:#?}"
    );
    let pushed = f.pushed.lock().unwrap().clone();
    let first = pushed
        .iter()
        .find(|(dest, _)| dest == to)
        .map(|(_, text)| text.clone())
        .expect("a push of the tokens");
    assert!(!first.contains("GH_CYCLE_TOKEN"), "{first}");
    assert!(first.contains("INDUSTRY_VERSION="), "{first}");
    // The install after it pushes the same text.
    let all: Vec<&String> = pushed
        .iter()
        .filter(|(dest, _)| dest == to)
        .map(|(_, text)| text)
        .collect();
    assert_eq!(all.len(), 2, "{pushed:#?}");
    assert_eq!(all[0], all[1]);
}

#[tokio::test]
async fn an_upgrade_that_cannot_make_the_tokens_touches_nothing() {
    // A token the settings refuse stops the upgrade before the drain, as it
    // stops `create` before the machine (AGENTS.md rule 2).
    let d = Dirs::release("v0.31.0");
    let env = d.secrets.join("a.env");
    std::fs::write(&env, format!("{}GH_TOKEN=ghp_x\n", key_line())).unwrap();
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("GH_TOKEN"), "{e}");
    assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
    assert!(!f.calls().iter().any(|c| c.contains("tehas update")));
}

#[tokio::test]
async fn an_upgrade_pushes_only_the_files_the_factory_has() {
    let d = Dirs::release("v0.31.0");
    std::fs::remove_file(d.repo.join("factories/a/settings.json")).unwrap();
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    let pushed: Vec<String> = early_pushes(&f.calls())
        .iter()
        .map(|c| {
            c.split_whitespace()
                .nth(3)
                .unwrap()
                .split('/')
                .next_back()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(
        pushed,
        ["instance.env", "models.json"],
        "a file the factory does not have is not pushed"
    );
}

#[tokio::test]
async fn no_drain_upgrade_pushes_no_instance_file() {
    // deploy/README.md: --no-drain runs only `tehas update --to <tag>`, so a
    // change to the instance still needs `industry factory create`.
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
    let calls = f.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("incus file push ") && c.contains(".config/tehas/")),
        "--no-drain writes nothing to the machine: {calls:#?}"
    );
    assert!(
        calls
            .iter()
            .any(|c| c.contains("tehas update --to v0.31.0"))
    );
}

#[tokio::test]
async fn a_failed_push_of_the_instance_files_leaves_the_factory_drained() {
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    f.answer(
        "incus file push",
        &[out(1, "", "incus: the container is read only")],
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("push instance.env"), "{e}");
    assert!(e.contains("stays drained"), "{e}");
    let calls = f.calls();
    assert!(
        !calls.iter().any(|c| c.contains("tehas update")),
        "no update after a push that failed: {calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains("tehas setup")),
        "{calls:#?}"
    );
    assert!(!f.ran("tehas@a limit clear"));
}

#[tokio::test]
async fn no_drain_upgrade_sends_no_drain() {
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, said) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
    let calls = f.calls();
    in_order(&calls, &["tehas update --to v0.31.0", "tehas@a api --json"]);
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("tehas@a drain") || c.contains("tehas@a limit")),
        "no drain, undrain or limit call: {calls:#?}"
    );
    assert!(said.contains(&"at v0.31.0".to_owned()), "{said:?}");
}

#[tokio::test]
async fn no_drain_upgrade_leaves_a_persons_limit() {
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    f.answer("tehas@a limit --json", &[a_persons_limit()]);
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
    assert!(!f.ran("tehas@a limit clear") && !f.ran("tehas@a drain"));
}

#[tokio::test]
async fn a_failed_no_drain_upgrade_does_not_claim_a_drain() {
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    f.answer(
        &format!(
            "{UPDATE} --env {PATH} -- runuser -u tehas -- bash -c . /home/tehas/tehas/env.sh; \
             exec /home/tehas/tehas/current/bin/tehas update --to v0.31.0"
        ),
        &[out(1, "", "")],
    );
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("tehas update --to v0.31.0"), "{e}");
    assert!(!e.contains("drained"), "{e}");
}

#[tokio::test]
async fn no_drain_upgrade_runs_only_tehas_update() {
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
    let calls = f.calls();
    assert!(
        calls
            .iter()
            .any(|c| c.contains("tehas update --to v0.31.0"))
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("setup") || c.contains("install.sh")),
        "{calls:#?}"
    );
}

#[tokio::test]
async fn no_drain_upgrade_refuses_a_checkout_source() {
    let d = Dirs::new("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("from a release"), "{e}");
    assert!(f.calls().iter().all(|c| !c.contains("git clone")));
}

// --- Upgrade with --tag -----------------------------------------------------

/// The command's own check of the settings checkout.
fn git_status(repo: &str) -> String {
    format!("git -C {repo} status --porcelain -- factories/a/factory.toml")
}

#[tokio::test]
async fn upgrade_with_a_tag_bumps_factory_toml_before_it_asks_the_machine() {
    let d = Dirs::release("v0.30.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, said) = run_tag(&f, &d, "v0.31.0").await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v0.31.0"), "the file is the key");
    let calls = f.calls();
    in_order(
        &calls,
        &[
            "git -C ",
            "tehas@a api --json",
            "tehas@a drain --wait",
            "tehas update --to v0.31.0",
            "tehas@a api --json",
            "tehas@a limit clear",
        ],
    );
    assert!(
        said.contains(&"factories/a/factory.toml now says v0.31.0".to_owned()),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|l| l.contains("v0.31.0 and is not committed") && l.contains("pull request")),
        "the owner commits the settings change: {said:?}"
    );
}

#[tokio::test]
async fn upgrade_moves_to_a_release_candidate_and_on_to_its_release() {
    let d = Dirs::release("v0.40.0");
    let f = upgradable("v0.40.0", "v0.41.0-rc.1");
    let (r, _) = run_tag(&f, &d, "v0.41.0-rc.1").await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v0.41.0-rc.1"));
    assert!(
        f.calls()
            .iter()
            .any(|c| c.contains("tehas update --to v0.41.0-rc.1")),
        "{:#?}",
        f.calls()
    );
    for (from, to) in [
        ("v0.41.0-rc.1", "v0.41.0-rc.2"),
        ("v0.41.0-rc.2", "v0.41.0"),
    ] {
        let f = upgradable(from, to);
        let (r, _) = run_tag(&f, &d, to).await;
        r.unwrap();
        assert_eq!(d.factory(), factory_toml(to));
        assert!(
            f.calls()
                .iter()
                .any(|c| c.contains(&format!("tehas update --to {to}"))),
            "{:#?}",
            f.calls()
        );
    }
}

#[tokio::test]
async fn upgrade_to_a_tehas_older_than_the_minimum_is_refused_naming_both() {
    let d = Dirs::release("v0.30.0");
    let before = d.factory();
    let f = upgradable("v0.30.0", "v0.26.9");
    let (r, _) = run_tag(&f, &d, "v0.26.9").await;
    let (code, why) = outcome(r);
    assert_eq!(code, 78, "{why}");
    assert!(why.contains("v0.26.9") && why.contains("v0.27.0"), "{why}");
    assert_eq!(d.factory(), before, "factory.toml is not bumped");
    untouched(&f);
}

#[tokio::test]
async fn upgrade_without_a_tag_refuses_a_factory_toml_below_the_minimum() {
    let d = Dirs::release("v0.25.0");
    let f = upgradable("v0.25.0", "v0.25.0");
    let (r, _) = run_at(&f, &d, false, None).await;
    let (code, why) = outcome(r);
    assert_eq!(code, 78, "{why}");
    assert!(why.contains("v0.25.0") && why.contains("v0.27.0"), "{why}");
    untouched(&f);
}

#[tokio::test]
async fn a_checkout_on_a_branch_is_not_a_release_to_refuse() {
    // --tag must be a release tag; a factory.toml may name a branch.
    let d = Dirs::new("main");
    let f = upgradable("main", "main");
    let (r, _) = run_at(&f, &d, false, None).await;
    r.unwrap();
}

#[tokio::test]
async fn upgrade_with_a_tag_installs_at_it_even_from_a_checkout() {
    // The machine follows factory.toml: the install clones at the tag the
    // file holds now, not the one the command started with.
    let d = Dirs::new("v0.30.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_tag(&f, &d, "v0.31.0").await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v0.31.0"));
    assert!(
        f.calls()
            .iter()
            .any(|c| c.contains("git clone --quiet --branch v0.31.0")),
        "{:#?}",
        f.calls()
    );
}

#[tokio::test]
async fn an_upgrade_that_bumps_the_tag_and_fails_on_the_machine_says_it_is_not_committed() {
    let d = Dirs::release("v0.30.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    f.answer(
        &format!(
            "{UPDATE} --env {PATH} -- runuser -u tehas -- bash -c . /home/tehas/tehas/env.sh; \
             exec /home/tehas/tehas/current/bin/tehas update --to v0.31.0"
        ),
        &[out(1, "", "")],
    );
    let (r, said) = run_tag(&f, &d, "v0.31.0").await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(
        e.contains("tehas update --to v0.31.0") && e.contains("stays drained"),
        "{e}"
    );
    // The bump stands, so the reminder is said whatever the machine did next.
    assert_eq!(
        said.iter()
            .filter(|l| l.contains("and is not committed"))
            .count(),
        1,
        "said once: {said:?}"
    );
    assert!(
        said.iter()
            .any(|l| l.contains("factories/a/factory.toml now says v0.31.0")
                && l.contains("pull request")),
        "{said:?}"
    );
    assert_eq!(
        d.factory(),
        factory_toml("v0.31.0"),
        "the bump is left for the owner, not rolled back"
    );
}

#[tokio::test]
async fn upgrade_with_a_tag_refuses_a_dirty_factory_toml() {
    let d = Dirs::release("v0.30.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    f.answer(
        &git_status(&d.repo.display().to_string()),
        &[out(0, " M factories/a/factory.toml\n", "")],
    );
    let (r, _) = run_tag(&f, &d, "v0.31.0").await;
    let (code, e) = outcome(r);
    // 78, not 1: the command refused a setting it cannot use, before it
    // wrote anything.
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("not committed"), "{e}");
    assert!(
        f.calls()
            .iter()
            .all(|c| !c.starts_with("tehas@a") && !c.starts_with("incus")),
        "nothing touched the machine: {:#?}",
        f.calls()
    );
    assert_eq!(
        d.factory(),
        factory_toml("v0.30.0"),
        "the file is left as it is"
    );
}

#[tokio::test]
async fn upgrade_with_a_tag_refuses_a_checkout_it_cannot_read() {
    let d = Dirs::release("v0.30.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    f.answer(
        &git_status(&d.repo.display().to_string()),
        &[out(128, "", "fatal: not a git repository")],
    );
    let (r, _) = run_tag(&f, &d, "v0.31.0").await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("git status"), "{e}");
    assert_eq!(d.factory(), factory_toml("v0.30.0"));
}

#[tokio::test]
async fn upgrade_refuses_a_tag_that_is_not_a_release_tag() {
    let d = Dirs::release("v0.30.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_tag(&f, &d, "0.9").await;
    let (code, e) = outcome(r);
    // 78, not 1: a flag value industry cannot use is refused before anything
    // is written.
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("release tag"), "{e}");
    assert!(f.calls().is_empty(), "refused before asking anything");
    assert_eq!(d.factory(), factory_toml("v0.30.0"));
}

#[tokio::test]
async fn upgrade_without_a_tag_changes_no_settings() {
    let d = Dirs::new("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    run_upgrade(&f, &d).await.0.unwrap();
    assert_eq!(d.factory(), factory_toml("v0.31.0"));
    assert!(
        f.calls().iter().all(|c| !c.starts_with("git -C")),
        "no settings check, no settings change: {:#?}",
        f.calls()
    );
}

/// Run the command itself against the settings of `d`: its exit code and
/// its error. A `logger` and an `incus` of the test's come first on the
/// PATH, so the command writes nothing to the test machine's journal and
/// touches no machine; what it gave `logger` is in `d.journal_path()`.
fn command(d: &Dirs, tag: &str) -> (i32, String) {
    let bin = d.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let scripts = [
        (
            "logger",
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n",
                d.journal_path().display()
            ),
        ),
        (
            "incus",
            "#!/bin/sh\necho 'Error: not allowed in this test' >&2\nexit 1\n".to_owned(),
        ),
    ];
    for (name, text) in scripts {
        let path = bin.join(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = std::env::var("PATH").unwrap_or_default();
    let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["factory", "upgrade", "a", "--repo"])
        .arg(&d.repo)
        .arg("--secrets")
        .arg(&d.secrets)
        .arg("--tag")
        .arg(tag)
        .env("PATH", format!("{}:{path}", bin.display()))
        .output()
        .expect("the command runs");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Run `script` in the settings checkout, failing the test when it fails.
fn sh(dir: &Path, script: &str) {
    let out = process::Command::new("bash")
        .arg("-c")
        .arg(script)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_tag_that_is_not_a_release_tag_exits_78_and_writes_nothing() {
    let d = Dirs::release("v0.30.0");
    let (code, err) = command(&d, "0.9");
    assert_eq!(code, 78, "{err}");
    assert!(err.contains("release tag"), "{err}");
    assert_eq!(d.factory(), factory_toml("v0.30.0"), "nothing was written");
    let journal = std::fs::read_to_string(d.journal_path()).unwrap_or_default();
    let lines: Vec<_> = journal.lines().collect();
    assert_eq!(lines.len(), 2, "{journal}");
    assert!(lines[0].starts_with("-t industry-factory -- "), "{journal}");
    assert!(
        lines[0].ends_with(" factory upgrade a: started"),
        "{journal}"
    );
    assert!(
        lines[1].contains(" factory upgrade a: stopped: "),
        "{journal}"
    );
}

#[test]
fn an_uncommitted_factory_toml_exits_78_and_writes_nothing() {
    let d = Dirs::release("v0.30.0");
    sh(
        &d.repo,
        "git init -q -b main . && git add factories/a/factory.toml industry.toml \
         && git -c user.name=Test -c user.email=test@example.org commit -qm factory",
    );
    // A person's edit that is not committed yet.
    std::fs::write(
        d.repo.join("factories/a/factory.toml"),
        factory_toml("v0.31.9"),
    )
    .unwrap();
    let (code, err) = command(&d, "v0.31.0");
    assert_eq!(code, 78, "{err}");
    assert!(err.contains("not committed"), "{err}");
    assert_eq!(
        d.factory(),
        factory_toml("v0.31.9"),
        "the edit is left to its author"
    );
}

#[tokio::test]
async fn upgrade_without_a_tag_moves_a_release_factory_to_the_newest_release() {
    let d = Dirs::release("v0.30.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    f.answer(
        "tehas@a status --json",
        &[versions("v0.30.0", "v0.31.0", Some(true))],
    );
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v0.31.0"), "bumped as --tag does");
    in_order(
        &f.calls(),
        &[
            "tehas@a status --json",
            "git -C ",
            "tehas@a drain --wait",
            "tehas update --to v0.31.0",
        ],
    );
    assert!(!f.ran("curl"), "the factory names its newest release");
    assert!(
        said.contains(&"the factory says v0.31.0 is the newest release".to_owned()),
        "{said:?}"
    );
    assert!(
        said.iter().any(|l| l.contains("is not committed")),
        "{said:?}"
    );
}

#[tokio::test]
async fn upgrade_without_a_tag_keeps_a_factory_toml_the_factory_does_not_run() {
    // A release candidate in the file, and the factory still on the release
    // before it, which says it is behind an older one.
    let d = Dirs::release("v0.31.0-rc.1");
    let f = upgradable("v0.30.0", "v0.31.0-rc.1");
    f.answer(
        "tehas@a status --json",
        &[versions("v0.30.0", "v0.30.1", Some(true))],
    );
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v0.31.0-rc.1"));
    assert!(
        f.calls()
            .iter()
            .any(|c| c.ends_with("tehas update --to v0.31.0-rc.1")),
        "{:#?}",
        f.calls()
    );
    assert!(
        !said.iter().any(|l| l.contains("newest release")),
        "{said:?}"
    );
}

#[tokio::test]
async fn upgrade_without_a_tag_of_a_factory_that_is_not_behind_moves_nothing_in_the_file() {
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.31.0", "v0.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert_eq!(d.factory(), factory_toml("v0.31.0"));
    assert!(!f.ran("git -C "), "no bump, so no check of the checkout");
}

#[tokio::test]
async fn upgrade_that_cannot_find_the_newest_release_stops_before_the_machine() {
    let mut no_versions: Value = serde_json::from_str(STATUS).unwrap();
    no_versions.as_object_mut().unwrap().remove("versions");
    let cases = [
        ("unreadable", out(1, "", "tehas: no")),
        ("no versions", out(0, &no_versions.to_string(), "")),
        ("behind unknown", versions("v0.30.0", "v0.31.0", None)),
        ("no latest", {
            let mut v: Value = serde_json::from_str(STATUS).unwrap();
            v["versions"] = json!({"platform": {"release": "v0.30.0", "behind": true}});
            out(0, &v.to_string(), "")
        }),
        ("latest not a tag", versions("v0.30.0", "main", Some(true))),
    ];
    for (case, answer) in cases {
        let d = Dirs::release("v0.30.0");
        let f = upgradable("v0.30.0", "v0.31.0");
        f.answer("tehas@a status --json", &[answer]);
        let (r, _) = run_upgrade(&f, &d).await;
        let (code, e) = outcome(r);
        assert_eq!(code, 1, "{case}");
        assert!(e.contains("Pass --tag"), "{case}: {e}");
        assert_eq!(d.factory(), factory_toml("v0.30.0"), "{case}");
        assert!(
            !f.calls()
                .iter()
                .any(|c| c.starts_with("tehas@a") && !c.starts_with("tehas@a status")),
            "{case}: {:#?}",
            f.calls()
        );
    }
}

#[tokio::test]
async fn upgrade_with_a_tag_asks_no_one_for_the_newest_release() {
    let d = Dirs::release("v0.30.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_tag(&f, &d, "v0.31.0").await;
    r.unwrap();
    assert!(!f.ran("tehas@a status --json"));
    assert!(!f.ran("curl"));
}

#[test]
fn newer_orders_release_tags() {
    use industry::lifecycle::newer;
    assert!(newer("v0.24.3", "v0.24.2"));
    assert!(newer("v0.32.0", "v0.31.9"));
    assert!(newer("v0.31.0", "v0.31.0-rc.1"));
    assert!(!newer("v0.31.0-rc.1", "v0.31.0"));
    assert!(!newer("v0.31.0", "v0.31.0"));
    assert!(!newer("v0.30.0", "v0.31.0-rc.1"));
    assert!(!newer("latest", "v0.1.0"));
    assert!(!newer("v1.2", "v0.1.0"));
}

/// A prerelease has its release's numbers: tehas v1.0.0-beta.1 reads what
/// v1.0.0 reads.
#[test]
fn release_numbers_take_prereleases_as_their_release() {
    use industry::lifecycle::{is_release_tag, release_numbers};
    assert_eq!(release_numbers("v0.32.0"), Some((0, 32, 0)));
    assert_eq!(release_numbers("v1.0.0-beta.1"), Some((1, 0, 0)));
    assert_eq!(release_numbers("v1.0.0-rc.2"), Some((1, 0, 0)));
    assert!(is_release_tag("v1.0.0-beta.1") && is_release_tag("v1.0.0-rc.2"));
    assert_eq!(release_numbers("v1.0"), None);
    assert_eq!(release_numbers("main"), None);
}

// --- A factory's keys are read before it is touched (AGENTS.md rule 2) --------

fn with_concierge(d: &mut Dirs) {
    d.settings.concierge = Some(settings::Concierge {
        listen: "127.0.0.1:8088".parse().unwrap(),
        url: "https://concierge.example.org".to_owned(),
        address_header: "X-Forwarded-For".to_owned(),
        label: "Ask".to_owned(),
        model: "m".to_owned(),
        pool: "main".to_owned(),
        limits: settings::Limits::default(),
        factories: BTreeMap::from([(
            "a".to_owned(),
            settings::ConciergeFactory {
                repo: "acme/a".to_owned(),
                dashboard: "https://a.example.org".to_owned(),
                mcp_url: "https://a.example.org/mcp".to_owned(),
                managed: true,
            },
        )]),
    });
}

/// Nothing that changes the factory ran.
fn untouched(f: &Fake) {
    for c in f.calls() {
        for changes in [
            "drain --wait",
            "tehas update --to",
            "tehas setup",
            " clone ",
        ] {
            assert!(!c.contains(changes), "{c}");
        }
    }
}

#[tokio::test]
async fn upgrade_with_no_key_stops_before_the_drain() {
    for mut d in [Dirs::release("v0.31.0"), Dirs::new("v0.31.0")] {
        with_concierge(&mut d);
        let f = upgradable("v0.30.0", "v0.31.0");
        let (r, _) = run_upgrade(&f, &d).await;
        let (code, why) = outcome(r);
        assert_ne!(code, 0);
        assert!(why.contains("INDUSTRY_CONCIERGE_MCP_KEY_A"), "{why}");
        assert!(!why.contains("drained"), "nothing was drained: {why}");
        untouched(&f);
    }
}

#[tokio::test]
async fn upgrade_with_a_malformed_key_stops_before_the_drain() {
    let mut d = Dirs::release("v0.31.0");
    with_concierge(&mut d);
    std::fs::write(
        d.secrets.join("a.env"),
        format!("{}INDUSTRY_CONCIERGE_MCP_KEY_A=short\n", key_line()),
    )
    .unwrap();
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, why) = outcome(r);
    assert_ne!(code, 0);
    assert!(why.contains("at least 32"), "{why}");
    untouched(&f);
}

#[tokio::test]
async fn upgrade_with_a_good_key_goes_on() {
    let mut d = Dirs::release("v0.31.0");
    with_concierge(&mut d);
    let key = "k".repeat(40);
    std::fs::write(
        d.secrets.join("a.env"),
        format!("{}INDUSTRY_CONCIERGE_MCP_KEY_A={key}\n", key_line()),
    )
    .unwrap();
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(f.ran("tehas@a drain --wait"));
    assert!(f.ran("tehas@a limit clear"));
}

#[tokio::test]
async fn no_drain_writes_no_env_so_it_needs_no_key() {
    let mut d = Dirs::release("v0.31.0");
    with_concierge(&mut d);
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
}

/// Factory `a` with `[archive]` in a directory of the test's own, and its
/// archive job's answers: `mktemp` names the export's directory, the export
/// moves the cursor on, and the factory's tehas has no analytics.
fn archived(d: &mut Dirs, f: &Fake) -> PathBuf {
    let dir = d.root.join("archive");
    std::fs::create_dir_all(&dir).unwrap();
    d.settings.archive = Some(settings::Archive { dir: dir.clone() });
    f.containing(
        "-- runuser -u tehas -- mktemp -d",
        out(0, "/tmp/industry-archive.up\n", ""),
    );
    f.containing(
        "tehas export --json",
        out(0, r#"{"cycles":2,"next":"5-1-1"}"#, ""),
    );
    f.containing(
        "tehas/current/bin/tehas api --json",
        out(
            0,
            r#"{"api":1,"tehas":"v0.30.0","repo":"acme/a","features":["status"]}"#,
            "",
        ),
    );
    dir
}

#[tokio::test]
async fn an_upgrade_archives_after_the_drain_and_before_the_move() {
    let mut d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let dir = archived(&mut d, &f);
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    in_order(
        &f.calls(),
        &[
            "tehas@a drain --wait",
            "incus config set a user.industry.drain upgrade",
            "mktemp -d",
            "tehas export --json --after '0-1-1' '/tmp/industry-archive.up'",
            "incus file pull",
            "rm -rf -- /tmp/industry-archive.up",
            "tehas update --to v0.31.0",
            "tehas@a limit clear",
        ],
    );
    assert_eq!(
        std::fs::read_to_string(industry::archive::cursor_path(&dir, "a")).unwrap(),
        "5-1-1\n"
    );
    assert!(
        said.contains(&"archive before the upgrade".to_owned()),
        "{said:?}"
    );
}

#[tokio::test]
async fn a_failed_export_stops_the_upgrade_before_the_move_and_keeps_the_drain() {
    let mut d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    archived(&mut d, &f);
    f.containing("tehas export --json", out(1, "", "export: disk full"));
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.starts_with("the archive before the upgrade: "), "{e}");
    assert!(
        e.contains("disk full") && e.contains("stays drained"),
        "{e}"
    );
    let calls = f.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("tehas update") || c.contains("incus file push")),
        "the factory is not touched after a failed archive: {calls:#?}"
    );
    assert!(!f.ran("tehas@a limit clear"));
    assert!(!f.ran("incus config unset a user.industry.drain"));
}

#[tokio::test]
async fn a_fetch_of_the_analytics_that_fails_stops_the_upgrade() {
    let mut d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    archived(&mut d, &f);
    f.containing(
        "tehas/current/bin/tehas api --json",
        out(1, "", "tehas: not found"),
    );
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.starts_with("the archive before the upgrade: "), "{e}");
    assert!(!f.calls().iter().any(|c| c.contains("tehas update")));
}

#[tokio::test]
async fn a_warehouse_that_does_not_take_the_copy_does_not_stop_the_upgrade() {
    let mut d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let dir = archived(&mut d, &f);
    d.settings.warehouse = Some(settings::Warehouse {
        url: "http://192.0.2.1:7480".to_owned(),
    });
    let env = d.secrets.join("industry.env");
    std::fs::write(&env, "INDUSTRY_WAREHOUSE_ARCHIVE_KEY=k\n").unwrap();
    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
    // A copy an earlier run left: this fake gives no standard input, so its
    // post does not reach the warehouse.
    let pending = industry::analytics::pending_dir(&dir);
    std::fs::create_dir_all(&pending).unwrap();
    let copy = pending.join(industry::analytics::pending_name("a", 1_792_000_000));
    std::fs::write(&copy, b"SQLite format 3\0").unwrap();
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(copy.is_file(), "the copy waits for the next run");
    assert!(said.iter().any(|l| l.contains("did not take")), "{said:?}");
    assert!(
        f.calls()
            .iter()
            .any(|c| c.contains("tehas update --to v0.31.0"))
    );
}

#[tokio::test]
async fn a_warehouse_with_no_key_stops_the_upgrade_before_anything() {
    let mut d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    archived(&mut d, &f);
    d.settings.warehouse = Some(settings::Warehouse {
        url: "http://192.0.2.1:7480".to_owned(),
    });
    let (r, _) = run_tag(&f, &d, "v0.31.1").await;
    let (code, e) = outcome(r);
    assert_eq!(code, 78, "{e}");
    assert!(e.contains("industry.env"), "{e}");
    assert_eq!(f.calls(), Vec::<String>::new());
    assert_eq!(d.factory(), factory_toml("v0.31.0"), "nothing is written");
}

#[tokio::test]
async fn an_archive_directory_that_is_not_there_stops_the_upgrade_before_anything() {
    let mut d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let dir = archived(&mut d, &f);
    std::fs::remove_dir(&dir).unwrap();
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("no archive directory"), "{e}");
    assert_eq!(f.calls(), Vec::<String>::new());
}

#[tokio::test]
async fn an_archive_another_run_holds_stops_the_upgrade_before_the_drain() {
    let mut d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let dir = archived(&mut d, &f);
    let _held = industry::archive::lock(&dir, "a").unwrap();
    let (r, _) = run_upgrade(&f, &d).await;
    let (code, e) = outcome(r);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("another archive holds"), "{e}");
    assert!(!f.ran("tehas@a drain"), "{:#?}", f.calls());
}

#[tokio::test]
async fn an_upgrade_without_a_drain_still_archives_before_the_move() {
    let mut d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    archived(&mut d, &f);
    let (r, _) = run_upgrade_with(&f, &d, true).await;
    r.unwrap();
    let calls = f.calls();
    in_order(
        &calls,
        &["tehas export --json", "tehas update --to v0.31.0"],
    );
    assert!(
        !calls.iter().any(|c| c.contains("tehas@a drain")),
        "{calls:#?}"
    );
}

#[tokio::test]
async fn an_upgrade_without_an_archive_says_so_and_goes_on() {
    let d = Dirs::release("v0.31.0");
    let f = upgradable("v0.30.0", "v0.31.0");
    let (r, said) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(
        said.iter().any(|l| l.contains("nothing is archived")),
        "{said:?}"
    );
    assert!(!f.calls().iter().any(|c| c.contains("tehas export")));
}

#[tokio::test]
async fn an_upgrade_at_its_tag_already_archives_nothing() {
    let mut d = Dirs::release("v0.30.0");
    let f = upgradable("v0.30.0", "v0.30.0");
    archived(&mut d, &f);
    let (r, _) = run_upgrade(&f, &d).await;
    r.unwrap();
    assert!(!f.calls().iter().any(|c| c.contains("tehas export")));
}

/// The first run of a factory never archived finds no history directory:
/// the lock makes it, at the history's mode.
#[test]
fn the_archive_lock_makes_the_history_directory() {
    let d = Dirs::release("v0.31.0");
    let dir = d.root.join("archive");
    std::fs::create_dir_all(&dir).unwrap();
    let _lock = industry::archive::lock(&dir, "a").unwrap();
    let history = industry::archive::history_dir(&dir, "a");
    let mode = std::fs::metadata(&history).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, industry::archive::HISTORY_DIR_MODE);
}
