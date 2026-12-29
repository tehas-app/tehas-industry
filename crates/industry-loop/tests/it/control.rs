//! A factory's status into the decision, and an allowance into a limit.

use decision::{Allowance, DiskHold, Priority, Why};
use factory_api::Status;
use industry_loop::control::{
    Answer, LIMIT_FOR, ReadFrom, Sent, Stands, limit_to_send, observe, stands, theirs,
};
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
    assert!(!r.paused);
    assert_eq!(r.waiting, 2);
    assert_eq!(r.room, Some(2), "the tightest of the room fields");
    assert_eq!(r.last_start, Some(unix("2026-10-17T11:20:00Z")));
}

/// A factory of tehas 2.4 that could not read all of its cycles lists some of them or none and
/// is not stale by it: it counts what is the higher, and gets no room, as a silent one.
#[test]
fn cycles_that_were_not_all_read_are_not_an_idle_factory() {
    for (known, listed_none, counted) in [(9, true, 9), (9, false, 9), (0, false, 1)] {
        let s = status(|v| {
            v["runningKnown"] = json!(false);
            if listed_none {
                v["running"] = json!([]);
            }
        });
        let f = observe("a", Priority::Normal, Answer::Status(&s), known, false);
        assert_eq!((f.running, f.report), (counted, None));
    }
    // With all of them read, or from a factory that does not say, the list counts.
    for said in [json!(true), Value::Null] {
        let s = status(|v| v["runningKnown"] = said);
        let f = observe("a", Priority::Normal, Answer::Status(&s), 9, false);
        assert_eq!(f.running, 1);
        assert!(f.report.is_some());
    }
}

/// A tehas from 2.4 on leaves the word out where it cannot tell. An older one never has it, and
/// a factory that names no release is not asked for it.
#[test]
fn a_factory_that_should_say_whether_it_lists_all_and_does_not_is_no_idle_one() {
    for (release, whole) in [
        (json!("v2.4.0"), false),
        (json!("v2.4.0-alpha.1"), false),
        (json!("v2.10.0"), false),
        (json!("v3.0.0"), false),
        (json!("v2.3.9"), true),
        (json!("main"), true),
        (Value::Null, true),
    ] {
        let of = |said: Value| {
            status(|v| {
                v["versions"]["platform"]["release"] = release.clone();
                v["runningKnown"] = said;
            })
            .lists_every_cycle()
        };
        assert_eq!(of(Value::Null), whole, "{release}");
        assert!(of(json!(true)) && !of(json!(false)), "{release}");
    }
}

#[test]
fn a_pause_reaches_the_report() {
    // The label pause is retired at rc.1: the host flag is the pause.
    let s = status(|v| v["paused"]["local"] = json!(true));
    let r = observe("a", Priority::Normal, Answer::Status(&s), 0, false)
        .report
        .unwrap();
    assert!(r.paused);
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
    assert_eq!(Why::BudgetSpent.reason(), "industry: token budget spent");
    assert!(
        crate::asked::limit_args(&l).is_some(),
        "tehas would take it"
    );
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
    assert_eq!(l.reason.as_deref(), Some(Why::Priority.reason()));
    assert!(
        crate::asked::limit_args(&l).is_some(),
        "tehas would take it"
    );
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
        Why::Given,
        Why::WaitingLimit,
        Why::Priority,
        Why::PoolFull,
        Why::BudgetSpent,
        Why::DiskHeld(DiskHold::Full),
        Why::DiskHeld(DiskHold::Silent),
        Why::DiskHeld(DiskHold::Unread),
    ] {
        let mut a = allowance(1, true);
        a.why = why;
        assert!(
            crate::asked::limit_args(&limit_to_send(&a, None, 0).unwrap()).is_some(),
            "{why:?}"
        );
    }
}

#[test]
fn a_disk_hold_is_sent_as_a_limit_of_0_that_expires() {
    let mut a = allowance(0, false);
    a.why = Why::DiskHeld(DiskHold::Full);
    let args = crate::asked::limit_args(&limit_to_send(&a, None, 0).unwrap()).unwrap();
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

fn limit_of(v: &serde_json::Value) -> factory_api::Limit {
    serde_json::from_value(v.clone()).unwrap()
}

/// What stands against the loop, for a limit the factory shows itself and
/// for the copy in its status, which holds no reason.
#[test]
fn a_limit_stands_unless_it_is_the_loop_s_or_over() {
    const NOW: i64 = 1_800_000_000;
    let until = |secs: i64| wire::stamp(NOW + secs);
    let timed = |secs: i64| json!({"state": "ok", "cycles": 1, "plan": true, "until": until(secs)});
    let said = |secs: i64, reason: &str| {
        let mut v = timed(secs);
        v["reason"] = json!(reason);
        v
    };
    let ends = |secs: i64| Some(Stands::Until(limit_of(&timed(secs)).until.unwrap()));
    let own = Why::Given.reason();
    let cases = [
        (json!({"state": "none"}), None, None),
        (json!({"state": "expired", "reason": "demo"}), None, None),
        (
            json!({"state": "ok", "cycles": 0}),
            Some(Stands::Cleared),
            Some(Stands::Cleared),
        ),
        // Until cleared it stands with industry's words too: the loop sends
        // none without an end.
        (
            json!({"state": "ok", "cycles": 0, "reason": own}),
            Some(Stands::Cleared),
            Some(Stands::Cleared),
        ),
        (
            json!({"state": "unreadable"}),
            Some(Stands::Unreadable),
            Some(Stands::Unreadable),
        ),
        (
            json!({"state": "frozen", "reason": own}),
            Some(Stands::Unknown),
            Some(Stands::Unknown),
        ),
        (said(90, own), None, None),
        (said(3600, own), None, None),
        (said(30, "demo"), ends(30), ends(30)),
        (said(30, "industry: demo"), ends(30), ends(30)),
        (timed(30), ends(30), None),
        (timed(120), ends(120), None),
        (timed(121), ends(121), ends(121)),
    ];
    for (v, shown, copy) in cases {
        let l = limit_of(&v);
        assert_eq!(stands(&l, ReadFrom::Factory, NOW), shown, "{v}");
        assert_eq!(stands(&l, ReadFrom::Copy, NOW), copy, "copy: {v}");
    }
}

/// What a factory may start under such a limit: what the limit, its own caps
/// and its line leave, whichever is least.
#[test]
fn what_a_limit_industry_did_not_set_lets_start_is_what_the_factory_can_use() {
    let starts = |cycles: u32, change: fn(&mut serde_json::Value)| {
        let s = status(|v| {
            v["running"] = json!([{"issue": 1, "since": "2026-10-17T11:20:00Z", "step": "review"}]);
            v["demand"]["waiting"] = json!(5);
            v["room"] = json!({"cycles": 4, "maxAwaiting": 9, "slice": 9});
            v["limit"] = json!({"state": "ok", "cycles": cycles, "plan": false,
                "until": "2030-01-01T00:00:00Z"});
            change(v);
        });
        let t = theirs(&s, 0);
        assert!(!t.plan);
        t.starts
    };
    assert_eq!(starts(3, |_| {}), 2);
    assert_eq!(starts(0, |_| {}), 0, "what runs goes on");
    assert_eq!(starts(9999, |_| {}), 4, "its own caps");
    assert_eq!(starts(9999, |v| v["demand"]["waiting"] = json!(2)), 2);
    assert_eq!(starts(3, |v| v["paused"]["local"] = json!(true)), 0);
    // A stale line and pause say nothing of now.
    assert_eq!(
        starts(3, |v| {
            v["stale"] = json!(true);
            v["demand"]["waiting"] = json!(0);
            v["paused"]["local"] = json!(true);
        }),
        2
    );
}
