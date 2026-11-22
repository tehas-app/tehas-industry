//! A factory's status into the decision, and an allowance into a limit.

use decision::{Allowance, Priority, Why};
use factory_api::Status;
use industry_loop::control::{Answer, LIMIT_FOR, Sent, limit_to_send, observe, reason};
use serde_json::{Value, json};

const STATUS: &str = include_str!("../../../factory-api/tests/fixtures/status.json");

fn status(change: impl FnOnce(&mut Value)) -> Status {
    let mut v: Value = serde_json::from_str(STATUS).unwrap();
    change(&mut v);
    Status::parse(&v.to_string()).unwrap()
}

fn unix(t: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(t).unwrap().timestamp()
}

#[test]
fn a_fresh_status_is_a_report() {
    let s = status(|_| {});
    let f = observe("acme", Priority::High, Answer::Status(&s), 9, false);
    assert_eq!(f.name, "acme");
    assert_eq!(f.priority, Priority::High);
    assert_eq!(f.running, 1, "from the answer, not the last known");
    let r = f.report.unwrap();
    assert!(!r.paused && !r.all_hands);
    assert_eq!(r.waiting, 2);
    assert_eq!(r.room, Some(2), "the tightest of the room fields");
    assert_eq!(r.last_start, Some(unix("2026-10-17T11:20:00Z")));
}

#[test]
fn paused_and_all_hands_reach_the_report() {
    let s = status(|v| {
        v["paused"]["label"] = json!(true);
        v["allHands"] = json!(true);
    });
    let r = observe("a", Priority::Normal, Answer::Status(&s), 0, false)
        .report
        .unwrap();
    assert!(r.paused && r.all_hands);
}

#[test]
fn a_limit_until_cleared_starts_nothing_like_a_pause() {
    let s = status(|v| v["limit"] = json!({"state": "ok", "cycles": 0, "plan": false}));
    let r = observe("a", Priority::Normal, Answer::Status(&s), 0, false)
        .report
        .unwrap();
    assert!(r.paused);
    let s = status(|v| {
        v["limit"] =
            json!({"state": "ok", "cycles": 1, "plan": true, "until": "2026-10-17T14:05:00Z"});
    });
    let r = observe("a", Priority::Normal, Answer::Status(&s), 0, false)
        .report
        .unwrap();
    assert!(!r.paused, "industry's own limit expires");
}

#[test]
fn a_limit_in_an_unknown_state_starts_nothing_like_a_pause() {
    let s = status(|v| {
        v["limit"] = json!({"state": "frozen", "cycles": 3, "until": "2026-10-17T14:05:00Z"})
    });
    assert!(!industry_loop::control::limit_known(&s.limit));
    let r = observe("a", Priority::Normal, Answer::Status(&s), 0, false)
        .report
        .unwrap();
    assert!(r.paused);
}

#[test]
fn no_answer_is_down_with_the_last_known_running() {
    let f = observe("a", Priority::Low, Answer::None, 3, false);
    assert_eq!(f.running, 3);
    assert!(f.report.is_none());
}

#[test]
fn stale_is_down_but_its_running_cycles_count() {
    let s = status(|v| v["stale"] = json!(true));
    let f = observe("a", Priority::Normal, Answer::Status(&s), 0, false);
    assert!(f.report.is_none());
    assert_eq!(f.running, 1);
}

#[test]
fn unknown_all_hands_is_down() {
    let s = status(|v| {
        v.as_object_mut().unwrap().remove("allHands");
    });
    assert!(
        observe("a", Priority::Normal, Answer::Status(&s), 0, false)
            .report
            .is_none()
    );
}

#[test]
fn an_unread_queue_is_nothing_waiting_and_unread_room_no_cap() {
    let s = status(|v| {
        v["demand"] = Value::Null;
        v["room"] = Value::Null;
        v["running"] = json!([]);
    });
    let f = observe("a", Priority::Normal, Answer::Status(&s), 5, false);
    assert_eq!(f.running, 0);
    let r = f.report.unwrap();
    assert_eq!((r.waiting, r.room, r.last_start), (0, None, None));
}

#[test]
fn the_budget_answer_reaches_the_factory_whether_it_answered_or_not() {
    // The loop read the totals for a factory that did not answer: it is both
    // down and at its budget, and the decision says down, which holds what
    // runs the same way.
    let s = status(|_| {});
    let f = observe("a", Priority::Normal, Answer::Status(&s), 0, true);
    assert!(f.budget_spent, "a factory that answered");
    let f = observe("a", Priority::Normal, Answer::None, 2, true);
    assert!(f.budget_spent, "one that did not");
    assert_eq!(f.running, 2);
}

#[test]
fn a_factory_at_its_budget_is_held_with_the_spec_s_reason() {
    let mut a = allowance(2, true);
    a.why = Why::BudgetSpent;
    let l = limit_to_send(&a, None, 0).unwrap();
    assert_eq!(l.reason.as_deref(), Some("industry: token budget spent"));
    assert_eq!(reason(Why::BudgetSpent), "industry: token budget spent");
    assert!(l.args().is_some(), "tehas would take it");
}

fn allowance(cycles: u32, plan: bool) -> Allowance {
    Allowance {
        cycles,
        plan,
        slots: 0,
        why: Why::Priority,
    }
}

#[test]
fn a_first_limit_is_sent_with_an_expiry_of_three_periods() {
    let l = limit_to_send(&allowance(2, true), None, 1000).unwrap();
    assert_eq!((l.cycles, l.plan, l.for_seconds), (2, true, LIMIT_FOR));
    assert_eq!(LIMIT_FOR, 90);
    assert_eq!(l.reason.as_deref(), Some(reason(Why::Priority)));
    assert!(l.args().is_some(), "tehas would take it");
}

#[test]
fn the_same_limit_is_not_sent_again_within_a_minute() {
    let last = Some(Sent {
        cycles: 2,
        plan: true,
        at: 1000,
    });
    assert!(limit_to_send(&allowance(2, true), last, 1030).is_none());
    assert!(limit_to_send(&allowance(2, true), last, 1059).is_none());
    assert!(
        limit_to_send(&allowance(2, true), last, 1060).is_some(),
        "refreshed each minute"
    );
}

#[test]
fn a_changed_limit_is_sent_at_once() {
    let last = Some(Sent {
        cycles: 2,
        plan: true,
        at: 1000,
    });
    assert!(limit_to_send(&allowance(3, true), last, 1001).is_some());
    assert!(limit_to_send(&allowance(2, false), last, 1001).is_some());
}

#[test]
fn a_clock_that_went_back_sends_again() {
    let last = Some(Sent {
        cycles: 2,
        plan: true,
        at: 1000,
    });
    assert!(limit_to_send(&allowance(2, true), last, 900).is_some());
}

#[test]
fn every_reason_is_one_short_line_tehas_takes() {
    for why in [
        Why::Down,
        Why::Paused,
        Why::NothingWaiting,
        Why::AtOwnLimit,
        Why::WipFull,
        Why::AllHands,
        Why::Given,
        Why::WaitingLimit,
        Why::Priority,
        Why::PoolFull,
        Why::BudgetSpent,
        Why::DiskHeld,
    ] {
        let mut a = allowance(1, true);
        a.why = why;
        assert!(
            limit_to_send(&a, None, 0).unwrap().args().is_some(),
            "{why:?}"
        );
    }
}

#[test]
fn a_disk_hold_is_sent_as_a_limit_of_0_that_expires() {
    let mut a = allowance(0, false);
    a.why = Why::DiskHeld;
    let args = limit_to_send(&a, None, 0).unwrap().args().unwrap();
    assert_eq!(
        args,
        [
            "limit",
            "set",
            "--cycles",
            "0",
            "--plan",
            "off",
            "--for",
            &LIMIT_FOR.to_string(),
            "--reason",
            "industry: the host's disk is over its hold line",
        ]
    );
}
