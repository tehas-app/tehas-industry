//! The witness rules, on the factory's own samples (vendor/tehas/api): the
//! first read, once per (name, key), the store's reset, a gap in history's
//! numbers, and the limit compared, where a renewal is no event.

use factory_api::KnownLimitState;
use factory_api::{History, Limit, LimitSet};
use serde_json::{Value, json};
use wire::events::witness::{Gap, LimitSource, Witness, line_events};
use wire::events::{Envelope, Event, How, Name, rfc3339};

const HISTORY: &str = include_str!("../../../../vendor/tehas/api/history.sample.json");

/// The sample's lines whose cursor ends in one of `seqs`, as one read.
fn history(seqs: &[u64]) -> History {
    let mut v: Value = serde_json::from_str(HISTORY).unwrap();
    let runs: Vec<Value> = v["runs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| {
            let seq: u64 = r["cursor"]
                .as_str()
                .unwrap()
                .rsplit('-')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            seqs.contains(&seq)
        })
        .cloned()
        .collect();
    v["next"] = runs.last().map_or(Value::Null, |r| r["cursor"].clone());
    v["runs"] = Value::Array(runs);
    History::parse(&v.to_string()).unwrap()
}

fn at(text: &str) -> wire::events::At {
    rfc3339::parse(text).unwrap()
}

/// Each event as "name key".
fn said(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .map(|e| {
            let env = Envelope::of(e.clone()).unwrap();
            format!("{} {}", e.name().as_str(), env.key.as_str())
        })
        .collect()
}

/// A running cycle as `tehas status` prints it, with its cycle id: the
/// sample's second line, `12-2`, started at 11:20, and its first, `12-1`,
/// at 11:19.
fn running(issue: u64, since: &str) -> factory_api::Running {
    let attempt = if since.ends_with("11:19:00Z") { 1 } else { 2 };
    factory_api::Running {
        issue,
        since: at(since),
        step: None,
        step_number: None,
        step_total: None,
        round: None,
        round_limit: None,
        step_since: None,
        cycle: Some(format!("{issue}-{attempt}")),
        how: None,
        by: None,
    }
}

#[test]
fn the_first_read_sets_the_cursor_and_raises_nothing() {
    let mut w = Witness::default();
    let read = w.history(&history(&[1, 2, 3, 4, 5]));
    assert!(read.events.is_empty());
    assert_eq!(w.cursor(), Some("1760700300-7-5"));
}

#[test]
fn a_first_read_with_no_line_leaves_the_next_line_news() {
    let mut w = Witness::default();
    let read = w.history(&history(&[]));
    assert!(read.events.is_empty());
    assert_eq!(w.cursor(), None);
    // The next read is no first read: its line raises its events.
    let read = w.history(&history(&[2]));
    assert_eq!(
        said(&read.events),
        [
            "cycle.started 12-2",
            "cycle.parked 12-2",
            "cycle.ended 12-2",
        ]
    );
}

#[test]
fn new_lines_raise_in_order_of_at_then_within_a_cycle() {
    let mut w = Witness::default();
    w.history(&history(&[1]));
    let read = w.history(&history(&[1, 2, 3, 4, 5]));
    assert!(read.gaps.is_empty());
    assert_eq!(
        said(&read.events),
        [
            // The start that died without a word (tehas T11.3) has its
            // start and its end, by when it was last heard from.
            "cycle.started 5-1",
            "cycle.started 12-2",
            "cycle.ended 5-1",
            "cycle.started 9-1",
            "cycle.parked 12-2",
            "cycle.ended 12-2",
            "cycle.parked 9-1",
            "cycle.ended 9-1",
        ]
    );
    // The plan line moved the cursor and raised nothing.
    assert_eq!(w.cursor(), Some("1760700300-7-5"));
}

#[test]
fn a_fact_seen_twice_is_raised_once() {
    let mut w = Witness::default();
    w.history(&history(&[1]));
    // Seen running first: its start is raised from status.
    let s = w.running(&[running(12, "2025-10-17T11:20:00Z")]);
    assert_eq!(said(&s.events), ["cycle.started 12-2"]);
    assert!(!s.left);
    // The same status again raises nothing.
    assert!(
        w.running(&[running(12, "2025-10-17T11:20:00Z")])
            .events
            .is_empty()
    );
    // It ended: the start is not raised again from its history line.
    assert!(w.running(&[]).left);
    let read = w.history(&history(&[1, 2]));
    assert_eq!(
        said(&read.events),
        ["cycle.parked 12-2", "cycle.ended 12-2",]
    );
    // A read that overlaps the last one raises nothing more.
    assert!(w.history(&history(&[1, 2])).events.is_empty());
}

#[test]
fn another_store_empties_what_was_seen() {
    let mut w = Witness::default();
    w.store(None);
    let s = w.running(&[running(12, "2025-10-17T11:20:00Z")]);
    assert_eq!(s.events.len(), 1);
    w.history(&history(&[1]));
    // The same store keeps it all.
    w.store(None);
    assert!(
        w.running(&[running(12, "2025-10-17T11:20:00Z")])
            .events
            .is_empty()
    );
    assert_eq!(w.cursor(), Some("1760700000-12-1"));
    // Another store numbers its cycles again: the cursor goes, and what was
    // seen may be another cycle.
    w.store(Some("0123456789abcdef0123456789abcdef"));
    assert_eq!(w.cursor(), None);
    assert_eq!(
        w.running(&[running(12, "2025-10-17T11:20:00Z")])
            .events
            .len(),
        1
    );
}

#[test]
fn a_gap_in_history_s_numbers_is_reported_and_raises_nothing_for_it() {
    let mut w = Witness::default();
    w.history(&history(&[1]));
    // Line 2 was trimmed before this read.
    let read = w.history(&history(&[3]));
    assert_eq!(
        read.gaps,
        [Gap {
            after: 1,
            before: 3
        }]
    );
    assert_eq!(
        said(&read.events),
        ["cycle.started 9-1", "cycle.parked 9-1", "cycle.ended 9-1",]
    );
}

#[test]
fn a_line_s_events_carry_its_fields() {
    let h = history(&[1]);
    let events = line_events(&h.cycles[0]).unwrap();
    let data: Vec<Value> = events
        .iter()
        .map(|e| serde_json::to_value(Envelope::of(e.clone()).unwrap()).unwrap()["data"].clone())
        .collect();
    assert_eq!(
        data,
        [
            json!({"cycle": "12-1", "blueprint": 12, "started": "2025-10-17T11:19:00Z",
                   "how": "approved", "by": "alice"}),
            json!({"cycle": "12-1", "blueprint": 12, "started": "2025-10-17T11:19:00Z",
                   "at": "2025-10-17T11:20:00Z", "end": "failed", "step": "develop",
                   "cap": "step-failed:develop", "failureKind": "verify-failed",
                   "failureCause": "exit-1", "change": 9}),
            json!({"cycle": "12-1", "blueprint": 12, "started": "2025-10-17T11:19:00Z",
                   "ended": "2025-10-17T11:20:00Z", "end": "failed", "outcome": "failed",
                   "status": 10, "parked": true, "change": 9}),
        ]
    );
    // A start from status and one from history are the same fact.
    let mut w = Witness::default();
    let mut r = running(12, "2025-10-17T11:19:00Z");
    r.how = Some(factory_api::How::Approved);
    r.by = Some("alice".into());
    let from_status = w.running(&[r]).events;
    assert_eq!(from_status, [events[0].clone()]);
}

/// A factory that prints no cycle id keys a cycle by its issue and start,
/// from status and from history alike.
#[test]
fn with_no_cycle_id_a_cycle_is_keyed_by_its_issue_and_start() {
    let mut h = history(&[2]);
    h.cycles[0].cycle = None;
    let events = line_events(&h.cycles[0]).unwrap();
    assert_eq!(
        said(&events),
        [
            "cycle.started 12@2025-10-17T11:20:00Z",
            "cycle.parked 12@2025-10-17T11:20:00Z",
            "cycle.ended 12@2025-10-17T11:20:00Z",
        ]
    );
    let mut r = running(12, "2025-10-17T11:20:00Z");
    r.cycle = None;
    let mut w = Witness::default();
    let from_status = w.running(&[r]).events;
    assert_eq!(
        said(&from_status),
        ["cycle.started 12@2025-10-17T11:20:00Z"]
    );
}

#[test]
fn how_a_cycle_started_is_written_in_2_0_s_words() {
    let h = history(&[1, 2]);
    let how = |i: usize| match &line_events(&h.cycles[i]).unwrap()[0] {
        Event::CycleStarted(s) => s.how,
        e => panic!("{e:?}"),
    };
    assert_eq!(how(0), Some(How::Approved));
    assert_eq!(serde_json::to_value(how(0)).unwrap(), json!("approved"));
    assert_eq!(how(1), Some(How::Hand));
}

fn limit(state: &str, cycles: u32, reason: Option<&str>, until: &str) -> Limit {
    let mut v = json!({"api": 1, "state": state, "cycles": cycles, "plan": true, "until": until});
    if let Some(r) = reason {
        v["reason"] = json!(r);
    }
    factory_api::LimitShow::parse(&v.to_string()).unwrap().limit
}

fn set(cycles: u32, reason: &str, for_seconds: u32) -> LimitSet {
    LimitSet {
        cycles,
        plan: true,
        for_seconds,
        reason: Some(reason.to_owned()),
    }
}

#[test]
fn a_renewal_that_only_moves_until_is_no_event() {
    let mut w = Witness::default();
    let t0 = at("2026-11-23T08:00:00Z");
    // The first limit known is where the comparing starts.
    assert!(
        w.limit_read(
            &limit(
                "ok",
                2,
                Some("industry: room given"),
                "2026-11-23T08:01:30Z"
            ),
            LimitSource::Limit,
            t0
        )
        .is_none()
    );
    // Industry renews it: the same cycles, plan and reason, a later until.
    assert!(
        w.limit_set(
            &set(2, "industry: room given", 90),
            at("2026-11-23T08:01:00Z")
        )
        .is_none()
    );
    // It expires: time passing changes nothing a person wrote.
    assert!(
        w.limit_read(
            &limit(
                "expired",
                2,
                Some("industry: room given"),
                "2026-11-23T08:02:30Z"
            ),
            LimitSource::Limit,
            at("2026-11-23T08:03:00Z")
        )
        .is_none()
    );
    // status --json gives no reason, which is not compared.
    assert!(
        w.limit_read(
            &limit("ok", 2, None, "2026-11-23T08:05:00Z"),
            LimitSource::Status,
            at("2026-11-23T08:03:30Z")
        )
        .is_none()
    );
    // Another reason is another limit.
    let e = w
        .limit_set(
            &set(2, "industry: held for a higher-priority project", 90),
            at("2026-11-23T08:04:00Z"),
        )
        .unwrap();
    let env = Envelope::of(e).unwrap();
    assert_eq!(env.event.name(), Name::LimitChanged);
    assert_eq!(env.key.as_str(), "2026-11-23T08:04:00Z");
    assert_eq!(
        serde_json::to_value(&env).unwrap()["data"],
        json!({"state": "ok", "cycles": 2, "plan": true, "until": "2026-11-23T08:05:30Z",
               "reason": "industry: held for a higher-priority project"})
    );
}

#[test]
fn a_clear_and_a_drain_are_changes() {
    let mut w = Witness::default();
    w.limit_read(
        &limit(
            "ok",
            2,
            Some("industry: room given"),
            "2026-11-23T08:01:30Z",
        ),
        LimitSource::Limit,
        at("2026-11-23T08:00:00Z"),
    );
    let clear = factory_api::LimitShow::parse(r#"{"api": 1, "state": "none"}"#)
        .unwrap()
        .limit;
    let Some(Event::LimitChanged(p)) =
        w.limit_read(&clear, LimitSource::Limit, at("2026-11-23T08:00:30Z"))
    else {
        panic!("a clear is a change");
    };
    assert_eq!(p.state, KnownLimitState::None);
    assert_eq!(p.until, None);
    // A drain, held until cleared.
    let drain = factory_api::LimitShow::parse(
        r#"{"api": 1, "state": "ok", "cycles": 0, "plan": false, "reason": "draining"}"#,
    )
    .unwrap()
    .limit;
    let Some(Event::LimitChanged(p)) =
        w.limit_read(&drain, LimitSource::Limit, at("2026-11-23T08:01:00Z"))
    else {
        panic!("a drain is a change");
    };
    assert_eq!(
        (p.cycles, p.plan, p.reason.as_deref()),
        (Some(0), Some(false), Some("draining"))
    );
}
