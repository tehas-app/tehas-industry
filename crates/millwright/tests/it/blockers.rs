//! What stands in a factory's queue, from the workshop's answer (#1410).

use std::collections::BTreeSet;

use millwright::blockers;
use queue::{By, Hard, OLDEST_REPORT, Report, Why, plan, report};
use serde_json::{Value, json};

/// The time of the report, 12:00 UTC.
const READ: i64 = 1_800_014_400;

/// The report on the shop, where #6 waits on #5 when that is held.
fn of(held: &[(u64, Why)]) -> Report {
    let edge = Hard {
        from: 6,
        on: 5,
        by: By::Marker,
    };
    let held = held.iter().copied().collect();
    let plan = plan(&[edge], &held, &BTreeSet::new()).unwrap();
    report("shop", READ, &BTreeSet::new(), Ok(plan))
}

/// The queue's answer as the workshop gives it, with this report.
fn answer(report: impl serde::Serialize) -> String {
    let order = json!({"priority": [], "epics": [], "loose": [6, 5]});
    json!({"order": order, "view": null, "paused": null, "report": report}).to_string()
}

#[test]
fn a_dead_end_is_told_with_its_exit_code() {
    let (text, code) = blockers("shop", &answer(of(&[(5, Why::Approval)])), READ + 60);
    let want = "shop, read at 12:00 UTC: dead ends\n\
                - #5 needs approval. 1 issue waits on it: #6\n";
    assert_eq!((text.as_str(), code), (want, 1));
    let (text, code) = blockers("shop", &answer(of(&[])), READ);
    assert_eq!(
        (text.as_str(), code),
        ("shop, read at 12:00 UTC: no dead ends\n", 0)
    );
}

/// No answer that leaves the queue unknown is one of a queue that moves.
#[test]
fn an_answer_without_a_report_that_counts_is_not_read() {
    let not_read = |answer: &str, now: i64, why: &str| {
        let (text, code) = blockers("shop", answer, now);
        assert_eq!(code, 2, "{text}");
        assert!(text.contains(&format!(": not read: {why}")), "{text}");
        assert_eq!(text.lines().count(), 1, "{text}");
    };
    // An older workshop has no such field, one before its first sync a null.
    let mut older: Value = serde_json::from_str(&answer(Value::Null)).unwrap();
    not_read(&older.to_string(), READ, "there is no report");
    older.as_object_mut().unwrap().remove("report");
    not_read(&older.to_string(), READ, "there is no report");
    // The workshop did not answer, or not whole.
    let good = answer(of(&[]));
    for text in ["", "null", "no such factory", &good[..good.len() / 2]] {
        not_read(text, READ, "the queue's answer does not read");
    }
    not_read(
        &answer(json!({"verdict": "no_dead_ends"})),
        READ,
        "the report does not read",
    );
    let mut other = of(&[]);
    other.factory = "mill".into();
    not_read(&answer(other), READ, "the report is on mill");
    let late = READ + OLDEST_REPORT as i64 + 1;
    not_read(&good, late, "the report is 601 seconds old");
}
