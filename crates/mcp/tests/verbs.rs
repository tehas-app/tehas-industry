//! The adapter's verbs over MCP: `status-sweep`, `history` and `events`,
//! run as the command against the fake server.

mod fake;

use std::path::Path;
use std::process::{Command, Output};

use fake::{KEY, Script};
use serde_json::{Value, json};
use testing::TestDir;

/// A directory holding the key file `key`.
fn key_dir(name: &str) -> TestDir {
    let dir = TestDir::new(&format!("industry-mcp-verbs-{name}"));
    std::fs::write(dir.join("key"), format!("{KEY}\n")).unwrap();
    dir
}

fn run(fake: &fake::Fake, name: &str, args: &[&str]) -> Output {
    run_in(fake, &key_dir(name), args)
}

/// The command with the key file of `dir`, so a test can keep other files
/// beside it.
fn run_in(fake: &fake::Fake, dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_industry-mcp"))
        .args(args)
        .env("MW_MCP_URL", &fake.url)
        .env("MW_MCP_KEY_FILE", dir.join("key"))
        .output()
        .unwrap()
}

fn stdout(out: &Output) -> String {
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    String::from_utf8(out.stdout.clone()).unwrap()
}

fn status(extra: Value) -> Value {
    let mut s = json!({
        "api": 1, "status": "warn", "output": "One cycle failed.", "stale": false,
        "paused": false, "limit": {"state": "ok"},
        "queue": {"inLine": 0, "building": 1, "review": 0, "stopped": 1},
        "cycles": [{"issue": 9, "running": true, "status": "running", "step": "develop"}],
        "demand": {"waiting": 1},
    });
    for (k, v) in extra.as_object().unwrap() {
        s[k] = v.clone();
    }
    s
}

fn stopped() -> Value {
    json!({"api": 1, "stopped": [
        {"number": 12, "title": "t", "url": "u", "updatedAt": "2026-10-29T08:00:00Z"},
    ]})
}

fn sweep_script(status: Value) -> Script {
    Script::default()
        .tool("factory_status", status)
        .tool("factory_issues", stopped())
}

#[test]
fn status_sweep_prints_shared_words() {
    let fake = fake::start(sweep_script(status(json!({
        "queue": {"inLine": 2, "building": 0, "stopped": 1},
        "cycles": [],
    }))));
    let out = stdout(&run(&fake, "sweep", &["status-sweep"]));
    assert_eq!(
        out,
        "health warn One cycle failed.\nfree 1\nwaiting 1\nqueued 2\nstopped 12 2026-10-29T08:00:00Z\n"
    );
    let asked: Vec<Value> = fake
        .seen()
        .iter()
        .filter(|s| s.body["params"]["name"] == "factory_issues")
        .map(|s| s.body["params"]["arguments"].clone())
        .collect();
    assert_eq!(asked, [json!({"stage": "stopped"})]);
}

#[test]
fn status_sweep_has_no_free_slot_while_issues_wait_behind_a_build() {
    // The server does not say how many slots a factory has. With a cycle
    // building and issues in line, the line may be waiting for that slot.
    let fake = fake::start(sweep_script(status(
        json!({"queue": {"inLine": 2, "building": 1, "stopped": 0}}),
    )));
    let out = stdout(&run(&fake, "inline", &["status-sweep"]));
    assert!(out.contains("\nfree 0\n"), "{out}");
    assert!(out.contains("\nqueued 2\n"), "{out}");
}

#[test]
fn status_sweep_has_a_free_slot_when_nothing_builds() {
    // inLine counts held issues too (an open blocker, an open planning
    // session). With nothing building, a slot is free whatever is in line.
    let fake = fake::start(sweep_script(status(json!({
        "queue": {"inLine": 1, "building": 0, "stopped": 0},
        "cycles": [],
    }))));
    let out = stdout(&run(&fake, "held", &["status-sweep"]));
    assert!(out.contains("\nfree 1\n"), "{out}");
    assert!(out.contains("\nqueued 1\n"), "{out}");
}

#[test]
fn status_sweep_counts_a_running_cycle_as_building() {
    // A running cycle holds a slot even if the queue figure misses it.
    let fake = fake::start(sweep_script(status(
        json!({"queue": {"inLine": 1, "building": 0, "stopped": 0}}),
    )));
    let out = stdout(&run(&fake, "running", &["status-sweep"]));
    assert!(out.contains("\nfree 0\n"), "{out}");
}

#[test]
fn status_sweep_has_no_free_slot_when_nothing_can_start() {
    for (name, extra) in [
        ("paused", json!({"paused": true})),
        ("expired", json!({"limit": {"state": "expired"}})),
        ("unreadable", json!({"limit": {"state": "unreadable"}})),
    ] {
        let fake = fake::start(sweep_script(status(extra)));
        let out = stdout(&run(&fake, name, &["status-sweep"]));
        assert!(out.contains("\nfree 0\n"), "{name}: {out}");
    }
}

#[test]
fn status_sweep_says_stale() {
    let fake = fake::start(sweep_script(status(
        json!({"stale": true, "demand": null, "queue": null}),
    )));
    let out = stdout(&run(&fake, "stale", &["status-sweep"]));
    assert_eq!(
        out,
        "health stale\nfree 0\nwaiting 0\nqueued 0\nstopped 12 2026-10-29T08:00:00Z\n"
    );
}

/// A sweep whose newest work run of issue 12 is `run`.
fn sweep_with_run(run: Value) -> fake::Fake {
    fake::start(
        sweep_script(status(json!({})))
            .tool("factory_sessions", json!({"api": 1, "sessions": [run]})),
    )
}

#[test]
fn status_sweep_says_a_refused_start() {
    // A start the factory refused before any step (status 78, no pull
    // request): the cause is only in the park comment, so the stop says so.
    let fake = sweep_with_run(json!({"id": "work-12-1", "kind": "work", "issue": 12,
        "outcome": "refused", "seconds": 0, "ended": "2026-10-29T08:00:00Z"}));
    let out = stdout(&run(&fake, "refused", &["status-sweep"]));
    assert!(
        out.ends_with("\nstopped 12 2026-10-29T08:00:00Z refused\n"),
        "{out}"
    );
    let asked: Vec<Value> = fake
        .seen()
        .iter()
        .filter(|s| s.body["params"]["name"] == "factory_sessions")
        .map(|s| s.body["params"]["arguments"].clone())
        .collect();
    assert_eq!(asked, [json!({"issue": 12, "kind": "work", "limit": 1})]);
}

#[test]
fn status_sweep_leaves_other_stops_plain() {
    for (name, last) in [
        (
            "parked",
            json!({"issue": 12, "outcome": "parked", "failedStep": "develop"}),
        ),
        (
            "refused-step",
            json!({"issue": 12, "outcome": "refused", "failedStep": "review"}),
        ),
        ("other-issue", json!({"issue": 13, "outcome": "refused"})),
    ] {
        let fake = sweep_with_run(last);
        let out = stdout(&run(&fake, name, &["status-sweep"]));
        assert!(
            out.ends_with("\nstopped 12 2026-10-29T08:00:00Z\n"),
            "{name}: {out}"
        );
    }
}

#[test]
fn status_sweep_without_the_sessions_keeps_the_stop() {
    // A key the sessions are closed to still sweeps: the stop has no word.
    let fake = fake::start(sweep_script(status(json!({}))));
    let out = stdout(&run(&fake, "nosessions", &["status-sweep"]));
    assert!(
        out.ends_with("\nstopped 12 2026-10-29T08:00:00Z\n"),
        "{out}"
    );
}

#[test]
fn status_sweep_without_a_status_fails() {
    let fake = fake::start(sweep_script(json!({"api": 1})));
    let out = run(&fake, "nostatus", &["status-sweep"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
}

#[test]
fn history_keeps_ssh_keys() {
    let fake = fake::start(Script::default().tool(
        "factory_sessions",
        json!({"api": 1, "sessions": [
            {"id": "work-14-2", "kind": "work", "issue": 14, "how": "label",
             "started": "2026-10-29T09:00:00Z"},
            {"id": "work-12-1", "kind": "work", "issue": 12, "attempt": 1, "how": "millwright",
             "started": "2026-10-28T10:00:00Z", "ended": "2026-10-28T11:00:00Z", "seconds": 3600,
             "outcome": "parked", "failedStep": "review", "failureKind": "review",
             "failureCause": "findings open", "parkReason": "merge",
             "prUrl": "https://github.com/acme/acme-web/pull/9"},
            {"id": "plan-7-0", "kind": "plan", "issue": 7,
             "started": "2026-10-28T08:00:00Z", "ended": "2026-10-28T08:05:00Z",
             "outcome": "finished"},
        ]}),
    ));
    let out = stdout(&run(&fake, "history", &["history"]));
    let lines: Vec<Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    // Ended runs only, oldest first, as `tehas history --json` gives them.
    assert_eq!(lines.len(), 2, "{out}");
    assert_eq!(lines[0]["kind"], "plan");
    let run = &lines[1];
    for (key, want) in [
        ("kind", json!("work")),
        ("issue", json!(12)),
        ("how", json!("millwright")),
        ("started", json!("2026-10-28T10:00:00Z")),
        ("ended", json!("2026-10-28T11:00:00Z")),
        ("outcome", json!("parked")),
        ("step", json!("review")),
        ("failureKind", json!("review")),
        ("failureCause", json!("findings open")),
        ("parkReason", json!("merge")),
        ("pr", json!("https://github.com/acme/acme-web/pull/9")),
    ] {
        assert_eq!(run[key], want, "{key}: {run}");
    }
    assert!(
        run.get("prUrl").is_none() && run.get("failedStep").is_none(),
        "{run}"
    );
}

#[test]
fn history_of_an_issue_filters_the_sessions() {
    let fake = fake::start(Script::default().tool(
        "factory_sessions",
        json!({"api": 1, "sessions": [
            {"id": "work-12-2", "kind": "work", "issue": 12, "started": "2026-10-29T10:00:00Z",
             "ended": "2026-10-29T11:00:00Z", "outcome": "parked"},
            {"id": "work-12-1", "kind": "work", "issue": 12, "started": "2026-10-28T10:00:00Z",
             "ended": "2026-10-28T11:00:00Z", "outcome": "pr",
             "prUrl": "https://github.com/acme/acme-web/pull/9"},
        ]}),
    ));
    let out = stdout(&run(&fake, "issue", &["history", "--issue", "12"]));
    let lines: Vec<Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2, "{out}");
    // Oldest first, as `tehas history --json --issue` gives them.
    assert_eq!(lines[0]["pr"], "https://github.com/acme/acme-web/pull/9");
    assert_eq!(lines[1]["outcome"], "parked");
    let asked: Vec<Value> = fake
        .seen()
        .iter()
        .filter(|s| s.body["method"] == "tools/call")
        .map(|s| s.body["params"].clone())
        .collect();
    assert_eq!(
        asked,
        [json!({"name": "factory_sessions", "arguments": {"issue": 12, "limit": 200}})]
    );
}

#[test]
fn history_of_an_issue_that_never_ran_is_empty() {
    // `factory_issue` would be a tool error here, which the adapter would
    // read as a factory that did not answer. The SSH path prints nothing.
    let fake =
        fake::start(Script::default().tool("factory_sessions", json!({"api": 1, "sessions": []})));
    let out = run(&fake, "neverran", &["history", "--issue", "41"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(stdout(&out), "");
}

#[test]
fn history_refuses_a_bad_issue() {
    let fake = fake::start(Script::default());
    for bad in ["0", "x", "-3"] {
        let out = run(&fake, "badissue", &["history", "--issue", bad]);
        assert_eq!(out.status.code(), Some(64), "{bad}: {out:?}");
    }
}

#[test]
fn events_exit_69_until_the_factory_has_them() {
    let fake = fake::start(Script::default().tool("factory_status", json!({"status": "pass"})));
    let out = run(&fake, "noevents", &["events", "--after", "c-1"]);
    assert_eq!(out.status.code(), Some(69), "{out:?}");
}

#[test]
fn events_print_lines_and_keep_the_cursor() {
    let fake = fake::start(Script::default().tool(
        "factory_events",
        json!({"api": 1, "events": [
            {"cursor": "c-2", "kind": "start", "issue": 12},
            {"cursor": "c-3", "kind": "park", "issue": 12},
        ], "next": "c-3"}),
    ));
    let dir = key_dir("events");
    let mark = dir.join("mark");
    std::fs::write(&mark, "c-1\n").unwrap();
    let out = stdout(&run_in(
        &fake,
        &dir,
        &["events", "--mark", mark.to_str().unwrap()],
    ));
    assert_eq!(out.lines().count(), 2, "{out}");
    assert_eq!(std::fs::read_to_string(&mark).unwrap().trim(), "c-3");
    let asked: Vec<Value> = fake
        .seen()
        .iter()
        .filter(|s| s.body["method"] == "tools/call")
        .map(|s| s.body["params"]["arguments"].clone())
        .collect();
    assert_eq!(asked, [json!({"after": "c-1"})]);
}

#[test]
fn count_reads_a_number_or_a_list_and_refuses_the_rest() {
    use mcp::verbs::count;
    assert_eq!(count(&json!(null), "f"), Ok(None));
    assert_eq!(count(&json!(3), "f"), Ok(Some(3)));
    assert_eq!(count(&json!([1, 2]), "f"), Ok(Some(2)));
    for bad in [json!(2.5), json!(-1), json!("x"), json!(true), json!({})] {
        let err = count(&bad, "queue.building").unwrap_err();
        assert!(err.contains("queue.building"), "{bad}: {err}");
    }
}

#[test]
fn status_sweep_refuses_a_malformed_count() {
    for (name, field, bad) in [
        ("float", "building", json!(2.5)),
        ("negative", "building", json!(-1)),
        ("string", "building", json!("x")),
        ("inline", "inLine", json!("x")),
    ] {
        let fake = fake::start(sweep_script(status(json!({
            "queue": {"inLine": 0, "building": 0, field: bad},
            "cycles": [],
        }))));
        let out = run(&fake, name, &["status-sweep"]);
        assert_eq!(out.status.code(), Some(1), "{name}: {out:?}");
        assert!(out.stdout.is_empty(), "{name}: {out:?}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(&format!("queue.{field}")), "{name}: {err}");
    }
    let fake = fake::start(sweep_script(status(json!({"demand": {"waiting": -1}}))));
    let out = run(&fake, "waiting", &["status-sweep"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("demand.waiting"));
}

#[test]
fn status_sweep_without_a_building_count_reads_the_cycles() {
    let fake = fake::start(sweep_script(status(json!({"queue": {"inLine": 1}}))));
    let out = stdout(&run(&fake, "nobuilding", &["status-sweep"]));
    assert!(out.contains("\nfree 0\n"), "{out}");
}

/// A key the server refuses names the URL dialed and the key file by its
/// basename, so a key sent to another factory shows which pair it was.
#[test]
fn a_refused_call_names_the_url_and_the_key_file() {
    let fake = fake::start(sweep_script(status(json!({}))));
    let dir = TestDir::new("industry-mcp-verbs-refused");
    std::fs::write(dir.join("INDUSTRY_MCP_KEY_OTHER"), "wrong\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_industry-mcp"))
        .args(["status-sweep"])
        .env("MW_MCP_URL", &fake.url)
        .env("MW_MCP_KEY_FILE", dir.join("INDUSTRY_MCP_KEY_OTHER"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let err = String::from_utf8(out.stderr).unwrap();
    assert_eq!(
        err,
        format!(
            "industry-mcp: factory_status: the MCP server refused the request: 401 \
             (MW_MCP_URL {}, MW_MCP_KEY_FILE INDUSTRY_MCP_KEY_OTHER)\n",
            fake.url
        )
    );
    assert!(!err.contains(&dir.display().to_string()), "{err}");
}
