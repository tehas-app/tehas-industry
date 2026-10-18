//! Drain, undrain, start, stop and destroy against a fake Incus and a fake
//! factory: what each asks, what it refuses, and that no cycle is stopped.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::sync::Mutex;

use industry::backend::{Backend, Output};
use industry::create::Runner;
use industry::lifecycle::{DRAIN_WAIT, Machine, destroy, drain, machine, start, stop, undrain};
use serde_json::{Value, json};

const STATUS: &str = include_str!("../../factory-api/tests/fixtures/status.json");

fn out(status: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
    }
}

/// Answers by the start of the command line. Several answers for one start
/// are given in turn, the last one again once the rest are used.
#[derive(Default)]
struct Fake {
    answers: Mutex<BTreeMap<String, VecDeque<Output>>>,
    calls: Mutex<Vec<String>>,
}

impl Fake {
    fn answer(&self, starts: &str, outs: &[Output]) -> &Self {
        self.answers
            .lock()
            .unwrap()
            .insert(starts.to_owned(), outs.iter().cloned().collect());
        self
    }

    fn reply(&self, line: String) -> Output {
        self.calls.lock().unwrap().push(line.clone());
        let mut answers = self.answers.lock().unwrap();
        let Some((_, queue)) = answers
            .iter_mut()
            .filter(|(k, _)| line.starts_with(k.as_str()))
            .max_by_key(|(k, _)| k.len())
        else {
            return out(0, "", "");
        };
        if queue.len() > 1 {
            queue.pop_front().unwrap()
        } else {
            queue[0].clone()
        }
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
        self.ask(program, args)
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

fn status(limit: Value) -> Output {
    let mut v: Value = serde_json::from_str(STATUS).unwrap();
    v["limit"] = limit;
    out(0, &v.to_string(), "")
}

fn drained_limit() -> Value {
    json!({"state": "ok", "cycles": 0, "plan": false})
}

fn quiet() -> impl FnMut(&str) {
    |_: &str| {}
}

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
    drain(&f, "a", &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    assert_eq!(
        f.calls(),
        vec![format!("tehas@a drain --wait {DRAIN_WAIT} --json"); 4]
    );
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
async fn a_drain_that_fails_stops() {
    let f = Fake::default();
    f.answer("tehas@a drain", &[out(78, "", "tehas: no instance")]);
    let e = drain(&f, "a", &mut quiet()).await.unwrap_err();
    assert!(e.contains("exit 78"), "{e}");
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
    stop(&f, &f, "a", &mut quiet()).await.unwrap();
    assert_eq!(f.calls().last().unwrap(), "incus stop a");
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
    let e = stop(&f, &f, "a", &mut quiet()).await.unwrap_err();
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
    let e = stop(&f, &f, "a", &mut quiet()).await.unwrap_err();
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
    assert!(stop(&f, &f, "a", &mut quiet()).await.is_err());
    assert!(!f.ran("incus stop"));
}

#[tokio::test]
async fn a_stopped_machine_is_left_as_it_is() {
    let f = Fake::default();
    f.answer("incus query", &[state("Stopped")]);
    stop(&f, &f, "a", &mut quiet()).await.unwrap();
    assert_eq!(f.calls().len(), 1);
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
