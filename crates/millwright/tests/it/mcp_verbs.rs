//! The adapter's verbs over MCP: `status-sweep`, `history`, `events`,
//! `decisions` and `park-evidence`,
//! run as the command against the fake server.

use testing::fake_mcp as fake;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use fake::{KEY, Script};
use mcp::FactoryTool;
use serde_json::{Value, json};
use testing::TestDir;

/// A directory holding the key file `key`.
fn key_dir(name: &str) -> TestDir {
    let dir = TestDir::new(&format!("industry-mcp-verbs-{name}"));
    std::fs::write(dir.join("key"), format!("{KEY}\n")).unwrap();
    // The host writes a key at 600; the reader refuses looser modes.
    std::fs::set_permissions(dir.join("key"), std::fs::Permissions::from_mode(0o600)).unwrap();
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

fn sweep_script(status: Value) -> Script {
    Script::default().tool("factory_status", status)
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
        "health warn One cycle failed.\nfree 1\nwaiting 1\nqueued 2\n"
    );
    // Which issues are stopped is GitHub's: the factory's lists are not
    // read (#826), and the status is the one tool asked.
    let asked: Vec<Value> = fake
        .seen()
        .iter()
        .filter(|s| s.body["method"] == "tools/call")
        .map(|s| s.body["params"]["name"].clone())
        .collect();
    assert_eq!(asked, [json!("factory_status")]);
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
    assert_eq!(out, "health stale\nfree 0\nwaiting 0\nqueued 0\n");
}

/// A factory whose newest work run of issue 12 is `run`.
fn with_run(run: Value) -> fake::Fake {
    fake::start(Script::default().tool(
        "factory_sessions",
        json!({"api": 1, "sessions": [run], "stale": false}),
    ))
}

#[test]
fn refused_says_a_refused_start() {
    // A start the factory refused before any step (status 78, no pull
    // request): the cause is only in the park comment, so the stop says so.
    let fake = with_run(json!({"id": "work-12-1", "kind": "work", "issue": 12,
        "outcome": "refused", "seconds": 0, "ended": "2026-10-29T08:00:00Z"}));
    let out = stdout(&run(&fake, "refused", &["refused", "12"]));
    assert_eq!(out, "refused 12\n");
    let asked: Vec<Value> = fake
        .seen()
        .iter()
        .filter(|s| s.body["params"]["name"] == "factory_sessions")
        .map(|s| s.body["params"]["arguments"].clone())
        .collect();
    assert_eq!(asked, [json!({"issue": 12, "kind": "work", "limit": 1})]);
}

#[test]
fn refused_leaves_other_stops_out() {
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
        let fake = with_run(last);
        let out = stdout(&run(&fake, name, &["refused", "12"]));
        assert_eq!(out, "", "{name}");
    }
}

/// A read that does not answer says the issues as not read, never that
/// they were not refusals: a key the sessions are closed to, an answer
/// with no list of runs, or one whose list does not read. No failure: the
/// command still answers, with the word it does know.
#[test]
fn refused_says_the_issues_whose_runs_were_not_read() {
    for (name, fake) in [
        ("closed", fake::start(Script::default())),
        (
            "nolist",
            fake::start(Script::default().tool("factory_sessions", json!({"api": 1}))),
        ),
        (
            "damaged",
            fake::start(
                Script::default().tool("factory_sessions", json!({"api": 1, "sessions": 5})),
            ),
        ),
    ] {
        let out = stdout(&run(&fake, name, &["refused", "12", "13"]));
        assert_eq!(out, "not read 12\nnot read 13\n", "{name}");
    }
}

#[test]
fn refused_takes_issue_numbers_only() {
    let fake = fake::start(Script::default());
    for args in [
        &["refused"][..],
        &["refused", "0"],
        &["refused", "x"],
        &["refused", "12", "-3"],
    ] {
        let out = run(&fake, "badrefused", args);
        assert_eq!(out.status.code(), Some(64), "{args:?}: {out:?}");
    }
    let many: Vec<String> = (1..=101).map(|n| n.to_string()).collect();
    let mut args = vec!["refused"];
    args.extend(many.iter().map(String::as_str));
    assert_eq!(run(&fake, "toomany", &args).status.code(), Some(64));
    assert!(fake.seen().is_empty(), "nothing asked");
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

/// An ended run of issue 12 with the id `work-12-<n>`.
fn ended_run(n: u64) -> Value {
    json!({"id": format!("work-12-{n}"), "kind": "work", "issue": 12,
           "started": format!("2026-10-{:02}T10:00:00Z", n), "ended": format!("2026-10-{:02}T11:00:00Z", n),
           "outcome": "parked"})
}

fn page(runs: &[u64], next: Option<&str>) -> Value {
    let mut p = json!({"api": 1, "stale": false,
               "sessions": runs.iter().map(|n| ended_run(*n)).collect::<Vec<_>>()});
    if let Some(n) = next {
        p["next"] = json!(n);
    }
    p
}

fn ids(out: &str) -> Vec<String> {
    out.lines()
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

fn sessions_asked(fake: &fake::Fake) -> Vec<Value> {
    fake.seen()
        .iter()
        .filter(|s| s.body["method"] == "tools/call")
        .map(|s| s.body["params"]["arguments"].clone())
        .collect()
}

/// The read follows `next` with `before`, and a run that two pages both
/// carry is printed once (#1104).
#[test]
fn history_pages_on_and_counts_an_overlapping_run_once() {
    let fake = fake::start(
        Script::default()
            .page("factory_sessions", None, page(&[5, 4], Some("c1")))
            .page("factory_sessions", Some("c1"), page(&[4, 3], Some("c2")))
            .page("factory_sessions", Some("c2"), page(&[2], None)),
    );
    let out = run(&fake, "pages", &["history", "--issue", "12"]);
    assert_eq!(String::from_utf8_lossy(&out.stderr), "", "{out:?}");
    assert_eq!(
        ids(&stdout(&out)),
        ["work-12-2", "work-12-3", "work-12-4", "work-12-5"]
    );
    assert_eq!(
        sessions_asked(&fake),
        [
            json!({"issue": 12, "limit": 200}),
            json!({"issue": 12, "limit": 200, "before": "c1"}),
            json!({"issue": 12, "limit": 200, "before": "c2"}),
        ]
    );
}

/// A page the factory gives again under a fresh cursor brings no new run:
/// the read stops there and says so, and nothing is printed twice.
#[test]
fn history_stops_on_a_repeated_page_and_says_so() {
    let fake = fake::start(
        Script::default()
            .page("factory_sessions", None, page(&[5, 4], Some("c1")))
            .page("factory_sessions", Some("c1"), page(&[3], Some("c2")))
            .page("factory_sessions", Some("c2"), page(&[3], Some("c3")))
            .page("factory_sessions", Some("c3"), page(&[1], None)),
    );
    let out = run(&fake, "repeat", &["history", "--issue", "12"]);
    assert_eq!(ids(&stdout(&out)), ["work-12-3", "work-12-4", "work-12-5"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("page 3 brought no new run"), "{err}");
    assert_eq!(sessions_asked(&fake).len(), 3);
}

/// A factory that ignores `before` answers the first page again with the
/// cursor it was given: the runs print once and the stop is said.
#[test]
fn history_of_a_factory_that_ignores_the_cursor_prints_each_run_once() {
    let fake = fake::start(Script::default().tool("factory_sessions", page(&[5, 4], Some("c1"))));
    let out = run(&fake, "ignored", &["history", "--issue", "12"]);
    assert_eq!(ids(&stdout(&out)), ["work-12-4", "work-12-5"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("page 2 brought no new run"), "{err}");
}

/// A walk that reaches the page bound with more to come says the older runs
/// were not read, rather than looking like the start of the record.
#[test]
fn history_says_when_it_stops_at_the_page_bound() {
    let mut script = Script::default();
    for i in 0..=100u64 {
        let before = (i > 0).then(|| format!("c{i}"));
        let next = format!("c{}", i + 1);
        let mut p = json!({"api": 1, "sessions": [ended_run(1)], "next": next});
        p["sessions"][0]["id"] = json!(format!("work-12-{}", 1000 - i));
        script = script.page("factory_sessions", before.as_deref(), p);
    }
    let fake = fake::start(script);
    let out = run(&fake, "bound", &["history", "--issue", "12"]);
    assert_eq!(stdout(&out).lines().count(), 100);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("stopped at 100 pages with more to come"),
        "{err}"
    );
    assert_eq!(sessions_asked(&fake).len(), 100);
}

/// A factory that did not filter by issue does not lend its other runs the
/// issue that was asked about.
#[test]
fn history_of_an_issue_leaves_out_another_issue_s_runs() {
    let mut other = ended_run(3);
    other["id"] = json!("work-14-1");
    other["issue"] = json!(14);
    let fake = fake::start(Script::default().tool(
        "factory_sessions",
        json!({"api": 1, "sessions": [ended_run(4), other, ended_run(2)]}),
    ));
    let out = stdout(&run(&fake, "other", &["history", "--issue", "12"]));
    assert_eq!(ids(&out), ["work-12-2", "work-12-4"]);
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
    let out = run(&fake, "noevents", &["events", "--after", "c.1"]);
    assert_eq!(out.status.code(), Some(69), "{out:?}");
}

#[test]
fn events_print_lines_and_keep_the_cursor() {
    let fake = fake::start(Script::default().tool(
        "factory_events",
        json!({"api": 1, "events": [
            {"cursor": "c.2", "kind": "start", "issue": 12},
            {"cursor": "c.3", "kind": "park", "issue": 12},
        ], "next": "c.3"}),
    ));
    let dir = key_dir("events");
    let mark = dir.join("mark");
    std::fs::write(&mark, "c.1\n").unwrap();
    let out = stdout(&run_in(
        &fake,
        &dir,
        &["events", "--mark", mark.to_str().unwrap()],
    ));
    assert_eq!(out.lines().count(), 2, "{out}");
    assert_eq!(std::fs::read_to_string(&mark).unwrap().trim(), "c.3");
    let asked: Vec<Value> = fake
        .seen()
        .iter()
        .filter(|s| s.body["method"] == "tools/call")
        .map(|s| s.body["params"]["arguments"].clone())
        .collect();
    assert_eq!(asked, [json!({"after": "c.1"})]);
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

/// A health page as `tehasbot health` writes it, written `age` seconds ago.
fn health_page(age: i64) -> Value {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let at = chrono::DateTime::from_timestamp(i64::try_from(now).unwrap() - age, 0)
        .unwrap()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    json!({
        "status": "pass", "time": at, "output": "Working on #7.",
        "checks": {
            "queue": {"paused": false, "inLine": 2, "building": 1, "review": 1, "stopped": 1},
            "cycles": [{"issue": 7, "running": true, "status": "running", "step": "develop"}],
            "demand": {"waiting": 3},
            "limit": {"state": "none"},
            "pause": null,
        },
    })
}

fn refused(status: u16, health: Option<(u16, Value)>) -> Script {
    Script {
        status: Some(status),
        health,
        ..Script::default()
    }
}

#[test]
fn a_refused_sweep_reads_the_health_page() {
    let fake = fake::start(refused(401, Some((200, health_page(30)))));
    let out = stdout(&run(&fake, "refused-sweep", &["status-sweep"]));
    assert_eq!(
        out,
        "source health-page (mcp refused: 401)\nhealth pass Working on #7.\nfree 0\nwaiting 3\nqueued 2\n"
    );
    // The page is asked with no key: it is the factory's public file.
    let page: Vec<_> = fake
        .seen()
        .into_iter()
        .filter(|s| s.body["get"] == "/health")
        .collect();
    assert_eq!(page.len(), 1);
    assert!(!page[0].headers.contains_key("authorization"), "{page:?}");
}

#[test]
fn a_proxy_with_no_server_behind_it_is_a_refusal_too() {
    let fake = fake::start(refused(502, Some((200, health_page(30)))));
    let out = stdout(&run(&fake, "bad-gateway", &["status-sweep"]));
    assert!(
        out.starts_with("source health-page (mcp refused: 502)\n"),
        "{out}"
    );
}

#[test]
fn a_failing_factory_s_page_is_still_read() {
    // The docs server answers 503 on fail, with the same page.
    let mut page = health_page(30);
    page["status"] = json!("fail");
    page["output"] = json!("The last cycle failed.");
    let fake = fake::start(refused(403, Some((503, page))));
    let out = stdout(&run(&fake, "fail-page", &["status-sweep"]));
    assert!(
        out.contains("\nhealth fail The last cycle failed.\n"),
        "{out}"
    );
}

#[test]
fn an_old_health_page_is_stale() {
    let fake = fake::start(refused(401, Some((200, health_page(3600)))));
    let out = stdout(&run(&fake, "old-page", &["status-sweep"]));
    assert!(out.contains("\nhealth stale\nfree 0\n"), "{out}");
}

#[test]
fn a_paused_page_has_no_free_slot() {
    let mut page = health_page(30);
    page["checks"]["queue"]["building"] = json!(0);
    page["checks"]["cycles"] = json!([]);
    page["checks"]["pause"] = json!({"flag": null, "label": true, "lifted": false});
    let fake = fake::start(refused(401, Some((200, page))));
    let out = stdout(&run(&fake, "paused-page", &["status-sweep"]));
    assert!(out.contains("\nfree 0\n"), "{out}");
}

#[test]
fn a_refusal_with_no_health_page_exits_77() {
    for (name, health) in [("no-page", None), ("not-json", Some((200, json!("text"))))] {
        let fake = fake::start(refused(401, health));
        let out = run(&fake, name, &["status-sweep"]);
        assert_eq!(out.status.code(), Some(77), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("refused the request: 401"), "{err}");
        assert!(err.contains("health:"), "{err}");
    }
}

#[test]
fn a_refused_call_exits_77() {
    // `call` reads no health page: the tool's answer is not on it.
    let fake = fake::start(refused(401, Some((200, health_page(30)))));
    let out = run(&fake, "refused-call", &["call", "factory_status"]);
    assert_eq!(out.status.code(), Some(77), "{out:?}");
    assert!(fake.seen().iter().all(|s| s.body["get"].is_null()));
}

#[test]
fn a_failed_read_is_still_1() {
    let fake = fake::start(refused(500, Some((200, health_page(30)))));
    let out = run(&fake, "server-error", &["status-sweep"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
}

#[test]
fn status_prints_factory_status_or_the_page_after_a_refusal() {
    let fake = fake::start(sweep_script(status(json!({}))));
    let out = stdout(&run(&fake, "status-json", &["status", "--json"]));
    let got: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(got["status"], "warn");
    let page = health_page(30);
    let fake = fake::start(refused(401, Some((200, page.clone()))));
    let out = stdout(&run(&fake, "status-refused", &["status", "--json"]));
    let (first, rest) = out.split_once('\n').unwrap();
    assert_eq!(first, "source health-page (mcp refused: 401)");
    assert_eq!(serde_json::from_str::<Value>(rest.trim()).unwrap(), page);
}

/// Bare, status prints short lines, not the object (#302).
#[test]
fn status_prints_short_lines() {
    let fake = fake::start(sweep_script(status(json!({}))));
    let out = stdout(&run(&fake, "status-lines", &["status"]));
    // A line of pairs follows the answer's key order, which serde_json keeps
    // or sorts by the features the build has, so its words are compared as
    // a set.
    let lines: Vec<String> = out
        .lines()
        .map(|l| {
            let mut words: Vec<&str> = l.split(' ').collect();
            if l.starts_with("queue ") {
                words[1..].sort_unstable();
            }
            words.join(" ")
        })
        .collect();
    assert_eq!(
        lines,
        [
            "health warn",
            "output One cycle failed.",
            "paused no",
            "limit state=ok",
            "queue building=1 inLine=0 review=0 stopped=1",
            "cycle 9 running develop",
            "demand waiting=1",
        ]
    );
    let page = health_page(30);
    let fake = fake::start(refused(401, Some((200, page))));
    let out = stdout(&run(&fake, "status-lines-refused", &["status"]));
    let mut lines = out.lines();
    assert_eq!(lines.next(), Some("source health-page (mcp refused: 401)"));
    assert!(lines.next().unwrap().starts_with("health "), "{out}");
    assert!(!out.contains('{'), "{out}");
    let out = run(&fake, "status-bad-flag", &["status", "--full"]);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
}

/// A key the server refuses names the URL dialed and the key file by its
/// basename, so a key sent to another factory shows which pair it was.
#[test]
fn a_refused_call_names_the_url_and_the_key_file() {
    let fake = fake::start(sweep_script(status(json!({}))));
    let dir = TestDir::new("industry-mcp-verbs-refused");
    std::fs::write(dir.join("INDUSTRY_MCP_KEY_OTHER"), "wrong\n").unwrap();
    std::fs::set_permissions(
        dir.join("INDUSTRY_MCP_KEY_OTHER"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_industry-mcp"))
        .args(["call", "factory_status"])
        .env("MW_MCP_URL", &fake.url)
        .env("MW_MCP_KEY_FILE", dir.join("INDUSTRY_MCP_KEY_OTHER"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(77), "{out:?}");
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

/// A fake chat (workshop) for `chat-send`: `POST /api/tehas/messages` with
/// the sender's key gives the id 412, and `GET /api/tehas/messages/412` is
/// waiting for the first `waits` reads, then answered with `answer`, or
/// waiting for ever when `answer` is None.
struct FakeChat {
    url: String,
    seen: std::sync::Arc<std::sync::Mutex<Vec<(String, String, Value)>>>,
}

impl FakeChat {
    fn posted(&self) -> Vec<Value> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, _, _)| m == "POST")
            .map(|(_, _, b)| b.clone())
            .collect()
    }

    fn reads(&self) -> usize {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, _, _)| m == "GET")
            .count()
    }
}

fn fake_chat(waits: usize, answer: Option<&str>) -> FakeChat {
    use http_body_util::{BodyExt, Full};
    use hyper::body::Incoming;
    use hyper::{Request, Response};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = seen.clone();
    let answer = answer.map(str::to_owned);
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let record = record.clone();
                let answer = answer.clone();
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |req: Request<Incoming>| {
                        let record = record.clone();
                        let answer = answer.clone();
                        async move {
                            let method = req.method().to_string();
                            let path = req.uri().path().to_owned();
                            let keyed = req
                                .headers()
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                == Some(&format!("Bearer {KEY}"));
                            let bytes = req.into_body().collect().await.unwrap().to_bytes();
                            let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                            let reads = {
                                let mut seen = record.lock().unwrap();
                                seen.push((method.clone(), path.clone(), body));
                                seen.iter().filter(|(m, _, _)| m == "GET").count()
                            };
                            let (status, reply) = if !keyed {
                                (401, json!({"error": "a sender's key is needed"}))
                            } else {
                                match (method.as_str(), path.as_str()) {
                                    ("POST", "/api/tehas/messages") => (202, json!({"id": 412})),
                                    ("GET", "/api/tehas/messages/412") => match &answer {
                                        Some(a) if reads > waits => {
                                            (200, json!({"state": "answered", "answer": a}))
                                        }
                                        _ => (200, json!({"state": "waiting"})),
                                    },
                                    _ => (404, json!({"error": "not found"})),
                                }
                            };
                            Ok::<_, std::convert::Infallible>(
                                Response::builder()
                                    .status(status)
                                    .header("content-type", "application/json")
                                    .body(Full::new(bytes::Bytes::from(reply.to_string())))
                                    .unwrap(),
                            )
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                        .await;
                });
            }
        });
    });
    FakeChat {
        url: format!("http://127.0.0.1:{port}"),
        seen,
    }
}

/// `chat-send` with `text` on standard input, the chat at `url` and the key
/// file `key`, with no MCP settings at all: the verb needs none.
fn chat_send(url: Option<&str>, key: Option<&Path>, args: &[&str], text: &str) -> Output {
    use std::io::Write;
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_industry-mcp"));
    cmd.arg("chat-send")
        .args(args)
        .env_remove("MW_MCP_URL")
        .env_remove("MW_MCP_KEY_FILE")
        .env_remove("MW_CHAT_URL")
        .env_remove("MW_CHAT_KEY_FILE")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if let Some(u) = url {
        cmd.env("MW_CHAT_URL", u);
    }
    if let Some(k) = key {
        cmd.env("MW_CHAT_KEY_FILE", k);
    }
    let mut child = cmd.spawn().unwrap();
    // The command may stop before it reads, on a setting that is missing.
    let _ = child.stdin.take().unwrap().write_all(text.as_bytes());
    child.wait_with_output().unwrap()
}

#[test]
fn chat_send_prints_the_answer_to_its_message() {
    let chat = fake_chat(2, Some("Noted: #12 waits for the release."));
    let dir = key_dir("chat-answer");
    let out = chat_send(
        Some(&chat.url),
        Some(&dir.join("key")),
        &["tehas", "--wait", "30"],
        "hold #12 until the release\n",
    );
    assert_eq!(stdout(&out), "Noted: #12 waits for the release.\n");
    let posted = chat.posted();
    let key = posted[0]["key"].clone();
    assert!(key.is_string(), "{posted:?}");
    assert_eq!(
        posted,
        [json!({"key": key, "message": "hold #12 until the release\n"})]
    );
    assert_eq!(chat.reads(), 3);
}

#[test]
fn chat_send_answered_with_nothing_new_prints_nothing() {
    let chat = fake_chat(0, Some(""));
    let dir = key_dir("chat-nothing");
    let out = chat_send(Some(&chat.url), Some(&dir.join("key")), &["tehas"], "ping");
    assert_eq!(stdout(&out), "");
}

#[test]
fn chat_send_that_runs_out_says_the_message_was_delivered() {
    let chat = fake_chat(0, None);
    let dir = key_dir("chat-timeout");
    let out = chat_send(
        Some(&chat.url),
        Some(&dir.join("key")),
        &["tehas", "--wait", "1"],
        "hold #12",
    );
    assert_eq!(out.status.code(), Some(75), "{out:?}");
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("message 412 was delivered to tehas"), "{err}");
    let end = "no answer in 1 seconds. Look in the chat before you send it again\n";
    assert!(err.ends_with(end), "{err}");
    assert!(out.stdout.is_empty());
    assert_eq!(chat.posted().len(), 1);
}

#[test]
fn chat_send_without_its_settings_exits_78_and_sends_nothing() {
    let chat = fake_chat(0, Some("x"));
    let dir = key_dir("chat-missing");
    let gone = dir.join("no-such-key");
    for (url, key) in [
        (Some(chat.url.as_str()), Some(gone.as_path())),
        (Some(chat.url.as_str()), None),
        (None, Some(dir.join("key").as_path())),
    ] {
        let out = chat_send(url, key, &["tehas"], "hold #12");
        assert_eq!(out.status.code(), Some(78), "{url:?} {key:?}: {out:?}");
    }
    let seen = chat.seen.lock().unwrap();
    assert!(seen.is_empty(), "{seen:?}");
}

#[test]
fn chat_send_with_a_key_the_chat_refuses_exits_77_without_the_key() {
    let chat = fake_chat(0, Some("x"));
    let dir = TestDir::new("industry-mcp-verbs-chat-refused");
    std::fs::write(dir.join("INDUSTRY_WORKSHOP_SENDER_OTHER"), "wrong-key\n").unwrap();
    let out = chat_send(
        Some(&chat.url),
        Some(&dir.join("INDUSTRY_WORKSHOP_SENDER_OTHER")),
        &["tehas"],
        "hold #12",
    );
    assert_eq!(out.status.code(), Some(77), "{out:?}");
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("refused the key: 401"), "{err}");
    assert!(
        err.contains("MW_CHAT_KEY_FILE INDUSTRY_WORKSHOP_SENDER_OTHER"),
        "{err}"
    );
    assert!(!err.contains("wrong-key"), "{err}");
    assert!(!err.contains(&dir.display().to_string()), "{err}");
}

/// A chat that reads one whole post, writes `answer` as it stands and closes
/// the connection. Without an answer it holds the connection open.
fn chat_that_writes(answer: Option<String>) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut seen = Vec::new();
        let mut some = [0; 4096];
        while !seen.ends_with(b"\"}") {
            match stream.read(&mut some).unwrap() {
                0 => return,
                n => seen.extend_from_slice(&some[..n]),
            }
        }
        match answer {
            Some(answer) => stream.write_all(answer.as_bytes()).unwrap(),
            // Until the sender gives up.
            None => drop(stream.read(&mut some)),
        }
    });
    url
}

fn http_answer(status: &str, body: &str) -> Option<String> {
    let length = body.len();
    Some(format!(
        "HTTP/1.1 {status}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
    ))
}

/// A post that failed says "not delivered" where that is certain, and
/// otherwise that nobody knows. The exit code is 1 in both.
#[test]
fn chat_send_says_not_delivered_only_where_that_is_certain() {
    let dir = key_dir("chat-post-fails");
    // A port of the system's range, where nothing listens.
    let nobody = "http://127.0.0.1:1".to_owned();
    let titled = |status: u16| json!({"title": "Wait.", "status": status}).to_string();
    let page = "<html>no such page</html>";
    let cut = "HTTP/1.1 202 Accepted\r\ncontent-length: 11\r\n\r\n{\"id\"";
    for (what, url, certain) in [
        ("nobody listens", nobody, true),
        (
            "refused for now",
            chat_that_writes(http_answer("429 Too Many Requests", &titled(429))),
            true,
        ),
        (
            "no such factory",
            chat_that_writes(http_answer("404 Not Found", &titled(404))),
            true,
        ),
        (
            "a page of another server",
            chat_that_writes(http_answer("404 Not Found", page)),
            false,
        ),
        (
            "closed without an answer",
            chat_that_writes(Some(String::new())),
            false,
        ),
        (
            "an answer that broke off",
            chat_that_writes(Some(cut.into())),
            false,
        ),
        ("no answer in time", chat_that_writes(None), false),
        (
            "a proxy's 502",
            chat_that_writes(http_answer("502 Bad Gateway", "")),
            false,
        ),
        (
            "the chat's own 500",
            chat_that_writes(http_answer("500 Internal Server Error", &titled(500))),
            false,
        ),
        (
            "sent elsewhere, with a title",
            chat_that_writes(http_answer("307 Temporary Redirect", &titled(307))),
            false,
        ),
        (
            "a 503 with a title",
            chat_that_writes(http_answer("503 Service Unavailable", &titled(503))),
            false,
        ),
        (
            "taken, with no id",
            chat_that_writes(http_answer("202 Accepted", "{}")),
            false,
        ),
        (
            "taken, not JSON",
            chat_that_writes(http_answer("202 Accepted", page)),
            false,
        ),
    ] {
        let once = ["tehas", "--retry", "0"];
        let out = chat_send(Some(&url), Some(&dir.join("key")), &once, "hold #12");
        assert_eq!(out.status.code(), Some(1), "{what}: {out:?}");
        assert!(out.stdout.is_empty(), "{what}: {out:?}");
        let err = String::from_utf8(out.stderr).unwrap();
        let not = err.contains("the message was not delivered");
        let unknown = err.contains(
            "it is not known whether the message arrived: look in the chat before you send it again",
        );
        assert_eq!((not, unknown), (certain, !certain), "{what}: {err}");
    }
}

/// Once the chat took the message, it is delivered: no connection while the
/// answer is waited for does not make it "not delivered".
#[test]
fn chat_send_says_delivered_though_the_chat_is_gone_after_the_post() {
    let dir = key_dir("chat-gone-after");
    let url = chat_that_writes(http_answer("202 Accepted", "{\"id\": 412}"));
    let out = chat_send(
        Some(&url),
        Some(&dir.join("key")),
        &["tehas", "--wait", "1"],
        "hold #12",
    );
    assert_eq!(out.status.code(), Some(75), "{out:?}");
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("message 412 was delivered to tehas"), "{err}");
    assert!(err.contains("the last read failed"), "{err}");
    assert!(
        !err.contains("not delivered") && !err.contains("not known"),
        "{err}"
    );
}

/// A chat that answers one connection after the other with the next of
/// `answers`, each after it read the request whole, and then is gone. An
/// empty answer closes the connection. It keeps what was posted.
struct ScriptedChat {
    url: String,
    posted: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
}

fn scripted_chat(answers: Vec<String>) -> ScriptedChat {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    scripted_at(listener, answers)
}

fn scripted_at(listener: std::net::TcpListener, answers: Vec<String>) -> ScriptedChat {
    use std::io::{BufRead, BufReader, Read, Write};
    let url = format!("http://{}", listener.local_addr().unwrap());
    let posted = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = posted.clone();
    std::thread::spawn(move || {
        for answer in answers {
            let (stream, _) = listener.accept().unwrap();
            let mut stream = BufReader::new(stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                let line = line.trim_end().to_ascii_lowercase();
                if let Some(n) = line.strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                if line.is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            if length > 0 {
                let body = serde_json::from_slice(&body).unwrap();
                record.lock().unwrap().push(body);
            }
            stream.get_mut().write_all(answer.as_bytes()).unwrap();
        }
    });
    ScriptedChat { url, posted }
}

fn answers(them: &[(&str, Value)]) -> Vec<String> {
    them.iter()
        .map(|(status, body)| match *status {
            "" => String::new(),
            status => http_answer(status, &body.to_string()).unwrap(),
        })
        .collect()
}

const NOT_KNOWN: &str =
    "it is not known whether the message arrived: look in the chat before you send it again";

/// `chat-send` to `chat`: its exit code and what it said.
fn sent_to(url: &str, args: &[&str]) -> (Option<i32>, String, String) {
    let dir = key_dir("chat-again");
    let args = [&["tehas"], args].concat();
    let out = chat_send(Some(url), Some(&dir.join("key")), &args, "hold #12");
    let said = String::from_utf8(out.stderr).unwrap();
    (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap(),
        said,
    )
}

/// A message that gets no answer ends the wait at once, whichever word of a
/// later release says it, and is posted once.
#[test]
fn chat_send_ends_at_a_message_that_gets_no_answer() {
    let why = "the workshop started again before this message was answered";
    for (body, why) in [
        (json!({"state": "not-answered", "why": why}), why),
        (json!({"state": "given-up"}), "given-up"),
    ] {
        let chat = scripted_chat(answers(&[
            ("202 Accepted", json!({"id": 412, "repeated": false})),
            ("200 OK", json!({"state": "waiting"})),
            ("200 OK", body),
        ]));
        let (code, out, err) = sent_to(&chat.url, &["--wait", "10"]);
        assert_eq!((code, out.as_str()), (Some(4), ""), "{err}");
        assert_eq!(
            err,
            format!(
                "industry-mcp: chat-send: message 412 was delivered to tehas, but it was not \
                 answered: {why}. Look in the chat before you send it again: a part of it may \
                 be done\n"
            )
        );
        assert_eq!(chat.posted.lock().unwrap().len(), 1);
    }
}

/// A try with no answer, and one that a server on the way failed: the next
/// has the same key, and the message's number answers it.
#[test]
fn chat_send_tries_again_under_the_same_key() {
    let chat = scripted_chat(answers(&[
        ("", Value::Null),
        ("502 Bad Gateway", Value::Null),
        ("202 Accepted", json!({"id": 412, "repeated": true})),
        ("200 OK", json!({"state": "answered", "answer": "Held."})),
    ]));
    let (code, out, err) = sent_to(&chat.url, &[]);
    assert_eq!((code, out.as_str()), (Some(0), "Held.\n"), "{err}");
    let posted = chat.posted.lock().unwrap();
    assert_eq!(posted.len(), 3);
    let key = posted[0]["key"].as_str().unwrap();
    assert!(
        key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()),
        "{key}"
    );
    for body in posted.iter() {
        assert_eq!(*body, json!({"key": key, "message": "hold #12"}));
    }
}

#[test]
fn chat_send_gives_each_message_a_key_of_its_own() {
    let chat = fake_chat(0, Some(""));
    for _ in 0..2 {
        assert_eq!(sent_to(&chat.url, &[]).0, Some(0));
    }
    let posted = chat.posted();
    assert_eq!(posted[0]["message"], posted[1]["message"]);
    assert_ne!(posted[0]["key"], posted[1]["key"]);
}

/// The chat is not there at first, as while it restarts.
#[test]
fn chat_send_waits_for_a_chat_that_comes_up() {
    // Held until the chat listens there, so that nobody else is given it.
    let port = testing::Port::hold();
    let at = port.at();
    let later = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let script = answers(&[
            ("202 Accepted", json!({"id": 412, "repeated": false})),
            ("200 OK", json!({"state": "answered", "answer": "Held."})),
        ]);
        scripted_at(std::net::TcpListener::bind(at).unwrap(), script)
    });
    let (code, out, err) = sent_to(&format!("http://{at}"), &[]);
    assert_eq!((code, out.as_str()), (Some(0), "Held.\n"), "{err}");
    assert_eq!(later.join().unwrap().posted.lock().unwrap().len(), 1);
}

/// The time to try again runs out. "Not delivered" is said only when no try
/// may have arrived, whatever the last one met.
#[test]
fn chat_send_ends_with_what_is_known_of_every_try() {
    let start = std::time::Instant::now();
    let (code, _, err) = sent_to("http://127.0.0.1:1", &["--retry", "2"]);
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains("the message was not delivered"), "{err}");
    assert!(start.elapsed() >= std::time::Duration::from_secs(2));

    // At once, a second later, and at the end of the three.
    let chat = scripted_chat(vec![String::new(); 9]);
    let (code, _, err) = sent_to(&chat.url, &["--retry", "3"]);
    assert_eq!(code, Some(1), "{err}");
    assert_eq!(chat.posted.lock().unwrap().len(), 3);

    let refused = |status: u16| json!({"title": "Wait.", "status": status});
    for (then, code) in [
        (vec![], 1),
        (vec![("429 Too Many Requests", refused(429))], 1),
        (vec![("401 Unauthorized", refused(401))], 77),
        // A chat of an older release answers now: the first try may have
        // been taken by a newer one.
        (vec![("400 Bad Request", no_text())], 1),
    ] {
        let script = [vec![("", Value::Null)], then].concat();
        let chat = scripted_chat(answers(&script));
        let (got, _, err) = sent_to(&chat.url, &["--retry", "1"]);
        assert_eq!(got, Some(code), "{script:?}: {err}");
        assert!(err.contains(NOT_KNOWN), "{script:?}: {err}");
        assert!(!err.contains("not delivered"), "{script:?}: {err}");
        assert_eq!(chat.posted.lock().unwrap().len(), script.len());
    }
}

#[test]
fn chat_send_does_not_try_again_after_a_refusal() {
    for (status, code) in [
        ("401 Unauthorized", 77),
        ("404 Not Found", 1),
        ("409 Conflict", 1),
        ("413 Content Too Large", 1),
        ("429 Too Many Requests", 1),
    ] {
        let refused = (status, json!({"title": "No."}));
        let chat = scripted_chat(answers(&[refused.clone(), refused]));
        let (got, _, err) = sent_to(&chat.url, &["--retry", "3"]);
        assert_eq!(got, Some(code), "{status}: {err}");
        assert!(
            err.contains("the message was not delivered"),
            "{status}: {err}"
        );
        assert_eq!(chat.posted.lock().unwrap().len(), 1, "{status}");
    }
}

/// What a chat of a release that reads no keys says to a message with one.
fn no_text() -> Value {
    json!({"title": "the message has no text", "status": 400})
}

/// Such a chat gets the message in the form it knows, and once: a second try
/// could put it in the chat twice.
#[test]
fn chat_send_posts_once_to_a_chat_that_reads_no_keys() {
    let refusal = ("400 Bad Request", no_text());
    let chat = scripted_chat(answers(&[
        refusal.clone(),
        ("202 Accepted", json!({"id": 412})),
        ("200 OK", json!({"state": "answered", "answer": "Held."})),
    ]));
    let (code, out, err) = sent_to(&chat.url, &[]);
    assert_eq!((code, out.as_str()), (Some(0), "Held.\n"), "{err}");
    assert_eq!(
        chat.posted.lock().unwrap()[1..],
        [json!({"text": "hold #12"})]
    );

    let taken = ("202 Accepted", json!({"id": 412}));
    let chat = scripted_chat(answers(&[refusal, ("", Value::Null), taken]));
    let (code, _, err) = sent_to(&chat.url, &["--retry", "3"]);
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains(NOT_KNOWN), "{err}");
    assert_eq!(chat.posted.lock().unwrap().len(), 2);
}

#[test]
fn chat_send_takes_a_name_text_and_a_bounded_wait() {
    let chat = fake_chat(0, Some("x"));
    let dir = key_dir("chat-args");
    let key = dir.join("key");
    for (args, text) in [
        (&["Not_A_Name"][..], "hold"),
        (&["tehas", "--wait", "0"][..], "hold"),
        (&["tehas", "--wait", "3601"][..], "hold"),
        (&["tehas", "--wait"][..], "hold"),
        (&["tehas", "--wait", "1", "--wait", "1"][..], "hold"),
        (&["tehas", "--retry"][..], "hold"),
        (&["tehas", "--retry", "601"][..], "hold"),
        (&["tehas", "--retry", "-1"][..], "hold"),
        (&["tehas", "--again", "1"][..], "hold"),
        (&["tehas"][..], " \n"),
    ] {
        let out = chat_send(Some(&chat.url), Some(&key), args, text);
        assert_eq!(out.status.code(), Some(64), "{args:?}: {out:?}");
    }
    let long = "x".repeat(8 * 1024 + 1);
    let out = chat_send(Some(&chat.url), Some(&key), &["tehas"], &long);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
    assert!(chat.seen.lock().unwrap().is_empty());
}

/// Every command prints the usage for `--help` and `-h`, and the program for `help`, on standard output
/// and with 0, and does nothing else: no setting is asked for. A word that is
/// no command is refused as before, with the usage on standard error.
#[test]
fn help_is_the_usage_and_no_failure() {
    let ask = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_industry-mcp"))
            .args(args)
            .env_clear()
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        (out.status.code(), text(out.stdout), text(out.stderr))
    };
    let (code, usage, err) = ask(&["--help"]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert!(usage.starts_with("usage: industry-mcp call "), "{usage}");
    let verbs = [
        "call",
        "status",
        "status-sweep",
        "refused",
        "history",
        "decisions",
        "park-evidence",
        "events",
        "millwright-decisions",
        "millwright-inbox",
        "chat-send",
    ];
    for verb in verbs {
        assert!(usage.contains(&format!("industry-mcp {verb}")), "{verb}");
        for args in [vec![verb, "--help"], vec![verb, "x", "-h"]] {
            let got = ask(&args);
            assert_eq!(got, (Some(0), usage.clone(), String::new()), "{args:?}");
        }
    }
    for args in [&["-h"][..], &["help"], &["help", "chat-send"]] {
        assert_eq!(
            ask(args),
            (Some(0), usage.clone(), String::new()),
            "{args:?}"
        );
    }
    for args in [
        &["chat-sent", "--help"][..],
        &["helps"],
        &["status", "--hepl"],
        &[],
    ] {
        let (code, out, err) = ask(args);
        assert_eq!((code, out.as_str()), (Some(64), ""), "{args:?}");
        assert!(err.contains(usage.trim_end()), "{args:?}: {err}");
    }
}

/// Whoever reads the usage may stop early.
#[test]
fn help_that_is_not_read_is_no_failure() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_industry-mcp"))
        .arg("--help")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
}

/// How many times `tool` was called.
fn calls(fake: &fake::Fake, tool: FactoryTool) -> usize {
    fake.seen()
        .iter()
        .filter(|s| s.body["method"] == "tools/call" && s.body["params"]["name"] == tool.name())
        .count()
}

#[test]
fn decisions_and_park_evidence_print_the_answer_whole() {
    let decisions = json!({"decisions": [{"decision": "wait", "issue": 5}], "lane": 1});
    let park = json!({"issue": 12, "step": "gate"});
    let fake = fake::start(
        Script::default()
            .tool(FactoryTool::Decisions.name(), decisions.clone())
            .tool(FactoryTool::Park.name(), park.clone()),
    );
    for (args, answer) in [
        (&["decisions"][..], &decisions),
        (&["decisions", "200"], &decisions),
        (&["park-evidence", "12"], &park),
    ] {
        let out = stdout(&run(&fake, "whole", args));
        assert_eq!(out.lines().count(), 1, "{args:?}: {out}");
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap(), *answer);
    }
    assert_eq!(calls(&fake, FactoryTool::Decisions), 2);
    assert_eq!(calls(&fake, FactoryTool::Park), 1);
    for bad in [
        &["decisions", "0"][..],
        &["decisions", "201"],
        &["decisions", "x"],
        &["park-evidence"],
        &["park-evidence", "012"],
    ] {
        let out = run(&fake, "whole-bad", bad);
        assert_eq!(out.status.code(), Some(64), "{bad:?}: {out:?}");
    }
    assert_eq!(
        calls(&fake, FactoryTool::Decisions),
        2,
        "nothing more asked"
    );
}

#[test]
fn park_evidence_exits_69_until_the_factory_has_it() {
    let fake = fake::start(Script::default().tool(FactoryTool::Status.name(), json!({})));
    let out = run(&fake, "nopark", &["park-evidence", "12"]);
    assert_eq!(out.status.code(), Some(69), "{out:?}");
}
