//! What the industry MCP server's `industry_schedule` and `industry_spend`
//! read (`industry::mcp`, docs/mcp.md): the loop's snapshot and the gateway's
//! records, one factory at a time, and an error rather than an empty answer
//! when a record is not there.

use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};

use chrono::{DateTime, TimeZone, Utc};
use gateway::records::{Record, Tokens};
use gateway::usage::Usage;
use industry::status::{Factory, Pool, STOPPED_AFTER, Snapshot};

/// A directory of its own, removed when the test is done.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "industry-mcp-records-{}-{}",
        process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 1, 12, 0, 7).unwrap()
}

fn factory(name: &str, running: u32) -> Factory {
    Factory {
        name: name.to_owned(),
        priority: "normal".to_owned(),
        tag: "v0.9.0".to_owned(),
        installed: Some("v0.9.0".to_owned()),
        running,
        cycles: Some(0),
        plan: Some(true),
        why: Some("held for priority".to_owned()),
        held: 600,
        passed_over: true,
        waiting: Some(3),
        all_hands: Some(false),
        stuck: false,
        stuck_for: 0,
        blockers: Vec::new(),
        problem: None,
        limit_at: None,
        hold: None,
        analytics: None,
        versions: None,
        alerts: Vec::new(),
    }
}

/// A turn written `age` seconds before `now`, with two factories in one pool
/// and the limit of the first set at the turn.
fn snapshot(age: i64) -> Snapshot {
    let at = now().timestamp() - age;
    let mut web = factory("acme-web", 0);
    web.limit_at = Some(at);
    Snapshot {
        at,
        pools: vec![Pool {
            name: "main".to_owned(),
            ceiling: 2,
            max_wait: 3600,
            factories: vec![web, factory("acme-api", 2)],
        }],
        liveness: Vec::new(),
        alerts: Vec::new(),
        features: Vec::new(),
        lines: Vec::new(),
        disk: None,
        skill_repos: Vec::new(),
    }
}

#[test]
fn the_schedule_is_the_factory_s_row_of_the_last_turn_and_its_pool() {
    let d = dir();
    industry::save_status(&d.0, &snapshot(30)).unwrap();
    let at = now().timestamp() - 30;
    let got = industry::mcp::schedule(&d.0, "acme-web", now()).unwrap();
    assert_eq!(got["at"], at);
    assert_eq!(got["age"], 30);
    assert_eq!(got["stopped"], false);
    assert_eq!(got["pool"]["name"], "main");
    assert_eq!(got["pool"]["ceiling"], 2);
    assert_eq!(got["pool"]["max_wait"], 3600);
    assert_eq!(got["pool"]["running"], 2, "the pool's slots, shared");
    let f = &got["factory"];
    assert_eq!(f["name"], "acme-web");
    assert_eq!(f["priority"], "normal");
    assert_eq!(f["waiting"], 3);
    assert_eq!(f["all_hands"], false);
    assert_eq!(f["passed_over"], true, "the turn it takes with acme-api");
    assert_eq!(f["why"], "held for priority", "the decision's reason");
    assert_eq!(got["held_since"], at - 600);
    assert_eq!(
        got["limit_until"],
        at + i64::from(control::LIMIT_FOR),
        "a limit lasts LIMIT_FOR from when it was set"
    );
    assert_eq!(got["limit_expired"], false);
    // The other factory's row is not in the answer.
    assert!(!got.to_string().contains("acme-api"), "{got}");

    let other = industry::mcp::schedule(&d.0, "acme-api", now()).unwrap();
    assert_eq!(other["limit_until"], serde_json::Value::Null, "never set");
    assert_eq!(other["limit_expired"], false);
}

#[test]
fn a_stopped_loop_says_so_and_its_limit_has_run_out() {
    let d = dir();
    industry::save_status(&d.0, &snapshot(STOPPED_AFTER + 1)).unwrap();
    let got = industry::mcp::schedule(&d.0, "acme-web", now()).unwrap();
    assert_eq!(got["stopped"], true);
    assert_eq!(got["limit_expired"], true, "{got}");
}

#[test]
fn no_snapshot_and_a_factory_it_does_not_hold_are_errors() {
    let d = dir();
    let err = industry::mcp::schedule(&d.0, "acme-web", now()).unwrap_err();
    assert!(err.contains("has the loop run here"), "{err}");
    industry::save_status(&d.0, &snapshot(30)).unwrap();
    let err = industry::mcp::schedule(&d.0, "acme-new", now()).unwrap_err();
    assert!(err.contains("acme-new"), "{err}");
}

fn line(caller: &str, tokens: Tokens) -> String {
    let line = serde_json::to_string(&Record {
        time: now(),
        caller: caller.to_owned(),
        project: None,
        issue: None,
        pool: "main".to_owned(),
        model: Some("m".to_owned()),
        status: 200,
        stream: false,
        tokens,
        ended: None,
    })
    .unwrap();
    format!("{line}\n")
}

fn counted(input: u64) -> Tokens {
    Tokens::Counted(Usage {
        input,
        output: 1,
        cached: None,
    })
}

#[test]
fn the_spend_is_the_factory_s_hours_and_days_with_unknown_usage_counted() {
    let d = dir();
    let records = d.0.join("records.jsonl");
    std::fs::write(
        &records,
        [
            line("acme-web", counted(100)),
            line("acme-web", Tokens::Unknown { reason: None }),
            line("acme-api", counted(7)),
        ]
        .concat(),
    )
    .unwrap();
    let got = industry::mcp::spend(&records, "acme-web", now()).unwrap();
    for span in ["hours", "days"] {
        let rows: Vec<&serde_json::Value> = got[span]
            .as_array()
            .unwrap()
            .iter()
            .filter(|g| g["person"] == "-" && g["issue"].is_null())
            .collect();
        assert_eq!(rows.len(), 1, "{span}: {got}");
        let row = rows[0];
        assert_eq!(row["factory"], "acme-web");
        assert_eq!(row["pool"], "main");
        assert_eq!(row["model"], "m");
        assert_eq!(row["requests"], 2, "{span}");
        assert_eq!(row["unknown"], 1, "{span}: an unread usage is not zero");
        assert_eq!(row["input"], 100, "{span}");
    }
    assert!(!got.to_string().contains("acme-api"), "{got}");
}

#[test]
fn a_records_file_that_does_not_read_is_an_error_not_a_zero() {
    let d = dir();
    let records = d.0.join("records.jsonl");
    std::fs::create_dir(&records).unwrap();
    assert!(industry::mcp::spend(&records, "acme-web", now()).is_err());
    let gone = d.0.join("no-such-dir/records.jsonl");
    let err = industry::mcp::spend(&gone, "acme-web", now()).unwrap_err();
    assert!(err.contains("no state directory"), "{err}");
}
