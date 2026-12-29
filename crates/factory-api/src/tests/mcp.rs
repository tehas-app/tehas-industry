//! The answers of a factory's MCP server, in the shapes tehas
//! `host/docs/mcp-server.md` gives them.

use crate::mcp::{
    self, Event, Events, HEALTH_STALE_SECONDS, OVERVIEW, Planning, Session, SessionLines, Sessions,
    Status, StatusLines, count, overview, status_of_health, status_repo,
};
use serde_json::{Value, json};

#[test]
fn count_reads_a_number_or_a_list_and_refuses_the_rest() {
    assert_eq!(count(&json!(null), "f"), Ok(None));
    assert_eq!(count(&json!(3), "f"), Ok(Some(3)));
    assert_eq!(count(&json!([1, 2]), "f"), Ok(Some(2)));
    for bad in [json!(2.5), json!(-1), json!("x"), json!(true), json!({})] {
        let err = count(&bad, "queue.building").unwrap_err();
        assert!(err.contains("queue.building"), "{bad}: {err}");
    }
}

/// The error of a damaged count is printed, so it holds none of the value.
#[test]
fn a_damaged_counts_error_names_the_kind_and_quotes_nothing() {
    let raw = format!("RAW\u{9b}31m\u{202e}\u{7f}{}", "x".repeat(100_000));
    for (bad, says) in [
        (json!(raw), "is a text, not a number or a list"),
        (
            json!({ raw.as_str(): raw }),
            "is an object, not a number or a list",
        ),
        (json!(true), "is true or false, not a number or a list"),
        (json!(-7.5), "is not a whole number"),
    ] {
        for field in ["queue.inLine", "queue.building", "demand.waiting"] {
            let (of, count) = field.split_once('.').unwrap();
            let answer = json!({"status": "pass", of: {count: bad}});
            let read = Status::read(&answer).unwrap_err();
            assert_eq!(read, format!("factory_status: \"{field} {says}\""));
        }
    }
}

#[test]
fn a_status_reads_its_fields() {
    let s = Status::read(&json!({
        "status": "pass", "output": "ok", "stale": false, "paused": true,
        "repo": "acme/tehas", "limit": {"state": "lasts"},
        "queue": {"inLine": [3, 4], "building": 1, "review": 0},
        "cycles": [{"issue": 7, "running": true, "status": "running", "step": "build",
                    "startedAt": "2026-11-08T10:00:00Z", "time": "2026-11-08T10:05:00Z"}],
        "demand": {"waiting": 2, "oldest": "2026-11-08T09:00:00Z"},
        "platform": {"commit": "abc"},
    }))
    .unwrap();
    assert_eq!(s.health(), Ok("pass"));
    assert!(s.is_paused() && !s.is_stale());
    assert!(!s.limit.stops());
    assert_eq!(s.queue.in_line, Some(2));
    assert_eq!(s.queue.building, Some(1));
    assert_eq!(s.demand.waiting, Some(2));
    assert_eq!(s.cycles.len(), 1);
    assert_eq!(s.cycles[0].issue, Some(7));
    assert_eq!(
        s.cycles[0].started_at.as_deref(),
        Some("2026-11-08T10:00:00Z")
    );
    assert_eq!(s.running(), 1);
    assert!(s.building());
}

/// A cycle that is not an object, or cycles that are not a list, make the
/// whole answer unreadable rather than a shorter one. Cycles left out are
/// none, as before.
#[test]
fn a_status_whose_cycles_do_not_read_is_unreadable() {
    let cycle = json!({"issue": 7, "running": true});
    for cycles in [
        json!([cycle.clone(), 5]),
        json!(null),
        json!(cycle.clone()),
        json!("x"),
        // What the answer is read by must read when it is there: a cycle
        // of issue "7", or one whose running is not a bool, would pass for
        // a cycle that does not run.
        json!([cycle.clone(), {"issue": "7"}]),
        json!([cycle.clone(), {"running": "yes"}]),
        json!([cycle, {"issue": 7, "running": 1}]),
    ] {
        let answer = json!({"status": "pass", "cycles": cycles});
        let err = Status::read(&answer).unwrap_err();
        assert!(err.starts_with("factory_status: "), "{answer}: {err}");
        let lines = StatusLines::read(&answer).unwrap_err();
        assert!(lines.starts_with("factory_status: "), "{answer}: {lines}");
    }
    let s = Status::read(&json!({"status": "pass"})).unwrap();
    assert!(s.cycles.is_empty());
    // A field tehas gives as null says it has no value, as left out.
    let s = Status::read(&json!({"status": "pass", "cycles": [{"issue": null, "running": null}]}))
        .unwrap();
    assert_eq!((s.cycles[0].issue, s.cycles[0].running), (None, None));
    assert_eq!(s.running(), 0);
}

/// The planning turns of [`StatusLines`] read as [`crate::Status`]'s do:
/// left out is no turn, a whole list is the list, and one that is there and
/// does not read whole is not read while the rest of the answer reads.
#[test]
fn status_lines_planning_is_the_list_none_or_not_read() {
    let left_out = StatusLines::read(&json!({"status": "pass"})).unwrap();
    assert_eq!(left_out.planning, Some(Vec::new()));
    let whole = StatusLines::read(&json!({"status": "pass", "planning": [{"issue": 8}]})).unwrap();
    assert_eq!(
        whole.planning,
        Some(vec![Planning {
            issue: Some(8),
            turn: None
        }])
    );
    for planning in [json!(null), json!({"issue": 8}), json!(3)] {
        let answer = json!({"status": "pass", "planning": planning});
        let s = StatusLines::read(&answer).unwrap();
        assert_eq!(s.planning, None, "{answer}");
        assert_eq!(s.health(), Ok("pass"), "{answer}");
    }
}

#[test]
fn a_status_without_a_health_reads_but_says_nothing() {
    for answer in [json!({}), json!({"status": ""}), json!({"status": 3})] {
        let s = Status::read(&answer).unwrap();
        let err = s.health().unwrap_err();
        assert!(err.contains("no status"), "{answer}: {err}");
    }
}

#[test]
fn a_status_reads_what_a_lookup_would_find_nothing_in_as_left_out() {
    let s = Status::read(&json!({
        "status": "warn", "stale": "yes", "paused": null, "limit": "expired",
        "queue": 3, "demand": null,
    }))
    .unwrap();
    assert!(!s.is_stale() && !s.is_paused());
    assert!(!s.limit.stops());
    assert_eq!(s.queue, mcp::Queue::default());
    assert!(s.cycles.is_empty());
    assert!(!s.building());
}

#[test]
fn a_damaged_count_does_not_read() {
    for (answer, field) in [
        (json!({"queue": {"building": "x"}}), "queue.building"),
        (json!({"queue": {"inLine": 2.5}}), "queue.inLine"),
        (json!({"demand": {"waiting": -1}}), "demand.waiting"),
    ] {
        let err = Status::read(&answer).unwrap_err();
        assert!(err.contains(field), "{answer}: {err}");
        assert!(err.starts_with("factory_status: "), "{err}");
    }
}

#[test]
fn a_limit_that_cannot_be_used_stops_every_start() {
    for (state, stops) in [
        ("expired", true),
        ("unreadable", true),
        ("lasts", false),
        ("none", false),
    ] {
        let s = Status::read(&json!({"limit": {"state": state}})).unwrap();
        assert_eq!(s.limit.stops(), stops, "{state}");
    }
}

fn session(v: serde_json::Value) -> Session {
    serde_json::from_value(v).unwrap()
}

#[test]
fn a_refused_start_is_one_with_no_failed_step() {
    let refused = json!({"issue": 4, "outcome": "refused"});
    assert!(session(refused.clone()).refused_start(4));
    assert!(!session(refused).refused_start(5), "another issue");
    assert!(session(json!({"issue": 4, "outcome": "refused", "failedStep": ""})).refused_start(4));
    assert!(
        !session(json!({"issue": 4, "outcome": "refused", "failedStep": "build"})).refused_start(4)
    );
    assert!(!session(json!({"issue": 4, "outcome": "failed"})).refused_start(4));
}

#[test]
fn a_session_says_its_kind_and_whether_it_ended() {
    assert!(session(json!({})).is_work());
    assert!(session(json!({"kind": "work"})).is_work());
    assert!(!session(json!({"kind": "plan"})).is_work());
    assert!(session(json!({"ended": "2026-11-08T10:00:00Z"})).has_ended());
    assert!(!session(json!({"ended": ""})).has_ended());
    assert!(!session(json!({"ended": null})).has_ended());
    assert!(mcp::session_ended(&json!({"ended": "2026-11-08T10:00:00Z"})).unwrap());
    assert!(!mcp::session_ended(&json!({"id": "work-1-1"})).unwrap());
}

#[test]
fn a_page_of_sessions_reads_its_runs_and_its_cursor() {
    let page =
        Sessions::read(&json!({"sessions": [{"id": "work-5-2", "issue": 5}], "next": "work-5-2"}))
            .unwrap();
    let runs = page.sessions.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].id.as_deref(), Some("work-5-2"));
    assert_eq!(page.next.as_deref(), Some("work-5-2"));
    assert_eq!(Sessions::read(&json!({})).unwrap().sessions, None);
    // A list that is there must be a list, null among them: none of these
    // reads as a page with no runs.
    for bad in [
        json!({"sessions": "x"}),
        json!({"sessions": null}),
        json!({"sessions": 5}),
    ] {
        let err = Sessions::read(&bad).unwrap_err();
        assert!(err.starts_with("factory_sessions: "), "{bad}: {err}");
    }
}

/// A run that does not read makes the page unreadable: a run left out of the
/// page would be a run the factory never made, and the workshop's runs page
/// and `industry-mcp refused` answer from these runs.
#[test]
fn a_page_with_a_run_that_does_not_read_is_unreadable() {
    for bad in [json!(3), json!("x"), json!(null)] {
        let answer = json!({"sessions": [{"id": "work-5-2", "issue": 5}, bad], "next": "work-5-2"});
        let err = Sessions::read(&answer).unwrap_err();
        assert!(err.starts_with("factory_sessions: "), "{answer}: {err}");
    }
}

/// The fields a reader decides by must read when they are there: a run
/// of issue "5", a kind that is not a word (a plan run would pass for a
/// work one), a failed step that is not a word (a refusal would pass for
/// a start refused before any step) or an ended that does not read (the
/// run would pass for one still running, or be dropped from the stops)
/// makes the page unreadable. Left out, or null as tehas gives a field
/// with no value, they are none, as before.
#[test]
fn a_session_row_whose_deciding_field_does_not_read_makes_the_page_unreadable() {
    let good = json!({"id": "work-5-2", "kind": "work", "issue": 5,
                      "outcome": "pr", "ended": "2026-11-08T10:00:00Z"});
    for bad in [
        json!({"id": 5}),
        json!({"id": "work-5-3", "kind": 3}),
        json!({"id": "work-5-3", "issue": "5"}),
        json!({"id": "work-5-3", "outcome": true}),
        json!({"id": "work-5-3", "failedStep": ["build"]}),
        json!({"id": "work-5-3", "ended": "soon"}),
        json!({"id": "work-5-3", "ended": 17}),
    ] {
        let answer = json!({"sessions": [good.clone(), bad]});
        let err = Sessions::read(&answer).unwrap_err();
        assert!(err.starts_with("factory_sessions: "), "{answer}: {err}");
    }
    let page = Sessions::read(&json!({"sessions": [
        json!({"id": "work-5-2", "kind": null, "issue": null, "outcome": null,
               "failedStep": null, "ended": null}),
        json!({"id": "work-5-3", "ended": ""}),
    ]}))
    .unwrap();
    let runs = page.sessions.unwrap();
    assert!(runs[0].is_work(), "a kind with no value says no other kind");
    assert!(!runs[1].has_ended(), "empty while it runs, as tehas says");
}

#[test]
fn session_lines_keep_each_run_as_given() {
    let run = json!({"id": "work-5-2", "extra": {"x": 1}});
    let page = SessionLines::read(&json!({"sessions": [run.clone()], "next": null})).unwrap();
    assert_eq!(page.sessions, [run]);
    assert_eq!(page.next, None);
    // The list is read whole, as in a page of Sessions: left out, null or
    // not a list, the answer does not read as a page with no runs.
    for answer in [
        json!({"next": null}),
        json!({"sessions": null}),
        json!({"sessions": 5}),
    ] {
        let err = SessionLines::read(&answer).unwrap_err();
        assert!(err.starts_with("factory_sessions: "), "{answer}: {err}");
    }
}

/// A run that does not read as a `Session` says nothing about ending:
/// `industry-mcp history` filters the kept runs by `session_ended`, and a
/// bad one must fail the read, not pass as still running. The page keeps
/// each run as the server gave it, so a reader that only passes runs on is
/// unharmed.
#[test]
fn a_session_line_that_does_not_read_says_neither_ended_nor_not() {
    let bad = json!({"id": "work-5-9", "ended": "soon"});
    let answer = json!({
        "sessions": [json!({"id": "work-5-2", "ended": ""}), bad.clone()],
        "next": null,
    });
    let page = SessionLines::read(&answer).unwrap();
    assert_eq!(
        page.sessions[1], bad,
        "the run is kept as the server gave it"
    );
    for run in [
        json!(3),
        json!("x"),
        json!(null),
        bad,
        json!({"id": "work-5-9", "issue": "five", "ended": ""}),
        json!({"id": "work-5-9", "outcome": 7, "ended": ""}),
    ] {
        let err = mcp::session_ended(&run).unwrap_err();
        assert!(err.starts_with("factory_sessions: "), "{run}: {err}");
    }
}

#[test]
fn a_history_line_takes_the_keys_of_tehas_history() {
    let run =
        json!({"id": "work-5-2", "prUrl": "https://example.org/pull/1", "failedStep": "build"});
    let line = mcp::history_line(&run, Some(5));
    assert_eq!(
        line,
        json!({"id": "work-5-2", "pr": "https://example.org/pull/1", "step": "build", "issue": 5})
    );
    let own = mcp::history_line(&json!({"issue": 6}), Some(5));
    assert_eq!(own["issue"], json!(6), "a run's own number stays");
}

#[test]
fn status_lines_keep_the_objects_and_name_the_rest() {
    let s = StatusLines::read(&json!({
        "api": 1, "time": "2026-11-08T10:00:00Z", "status": "pass", "paused": "x",
        "limit": {"state": "lasts", "until": "2026-11-09"},
        "queue": [1, 2],
        "platform": {"behind": false},
        "planning": [7, {"number": 8, "turn": 2}, {"issue": 9}, "x"],
        "generatedAt": "2026-11-08T10:01:00Z",
        "prototypes": [], "zeta": 1,
    }))
    .unwrap();
    assert_eq!(s.health().unwrap(), "pass");
    assert_eq!(s.paused, None);
    assert_eq!(s.limit.len(), 2);
    assert!(s.queue.is_empty());
    assert_eq!(s.platform["behind"], json!(false));
    let p = |issue, turn| Planning { issue, turn };
    assert_eq!(
        s.planning,
        Some(vec![
            p(Some(7), None),
            p(Some(8), Some(2)),
            p(Some(9), None),
            p(None, None)
        ])
    );
    assert_eq!(s.generated_at.as_deref(), Some("2026-11-08T10:01:00Z"));
    assert_eq!(s.more(), ["prototypes", "zeta"]);
}

#[test]
fn status_lines_without_a_health_say_nothing() {
    let s = StatusLines::read(&json!({"status": ""})).unwrap();
    assert!(s.health().unwrap_err().contains("no status"));
}

/// The page names in `checks.unknown` what it could not read. A list of cycles that is not whole
/// is stale, as the factory's MCP server says of it, so no reader takes an issue for idle by it.
#[test]
fn a_health_page_that_could_not_read_its_cycles_is_stale() {
    let now = 1_790_000_000;
    let page = |unknown: Option<Value>| {
        let mut page = json!({
            "status": "warn",
            "time": chrono::DateTime::from_timestamp(now, 0).unwrap().to_rfc3339(),
            "checks": {"cycles": [{"issue": 7, "running": true}]},
        });
        if let Some(unknown) = unknown {
            page["checks"]["unknown"] = unknown;
        }
        page
    };
    for (unknown, stale) in [
        (None, false),
        (Some(json!([])), false),
        (Some(json!(["demand"])), false),
        (Some(json!(["queue", "cycles"])), true),
        // Not the list that the factory writes: what it could not read is not known.
        (Some(json!("cycles")), true),
        (Some(Value::Null), true),
    ] {
        let s = status_of_health(&page(unknown.clone()), now).unwrap();
        assert_eq!(s["stale"], json!(stale), "{unknown:?}");
        assert_eq!(s["cycles"][0]["issue"], json!(7));
    }
}

#[test]
fn the_health_page_reads_as_a_status() {
    let now = 1_800_000_000;
    let time = |ago: i64| {
        chrono::DateTime::from_timestamp(now - ago, 0)
            .unwrap()
            .to_rfc3339()
    };
    let page = |checks: serde_json::Value, ago: i64| json!({"status": "pass", "output": "Working.", "time": time(ago), "checks": checks});
    let s = status_of_health(
        &page(
            json!({"queue": {"inLine": 2}, "demand": {"waiting": 3}, "limit": {"state": "lasts"},
                   "cycles": [{"issue": 7, "running": true}]}),
            10,
        ),
        now,
    )
    .unwrap();
    let read = Status::read(&s).unwrap();
    assert_eq!(read.health().unwrap(), "pass");
    assert_eq!(read.output.as_deref(), Some("Working."));
    assert!(!read.is_stale() && !read.is_paused());
    assert_eq!(read.queue.in_line, Some(2));
    assert_eq!(read.demand.waiting, Some(3));
    assert_eq!(read.running(), 1);

    let old = status_of_health(&page(json!({}), HEALTH_STALE_SECONDS + 1), now).unwrap();
    assert_eq!(old["stale"], json!(true));
    let untimed = status_of_health(&json!({"status": "pass"}), now).unwrap();
    assert_eq!(untimed["stale"], json!(true));
    for left_out in [&old, &untimed] {
        assert!(left_out.get("cycles").is_none(), "{left_out}");
        assert!(Status::read(left_out).unwrap().cycles.is_empty());
    }
    let damaged = status_of_health(&page(json!({"cycles": [{"issue": 7}, 5]}), 0), now).unwrap();
    assert!(Status::read(&damaged).is_err(), "{damaged}");

    for pause in [
        json!({"queue": {"paused": true}}),
        json!({"pause": {"flag": "2026-11-08"}}),
        json!({"pause": {"label": true}}),
        json!({"pause": {"lifted": true}}),
    ] {
        let s = status_of_health(&page(pause.clone(), 0), now).unwrap();
        assert_eq!(s["paused"], json!(true), "{pause}");
    }
    let err = status_of_health(&json!({"checks": {}}), now).unwrap_err();
    assert!(err.contains("no status"), "{err}");
}

#[test]
fn events_keep_each_event_and_say_where_to_read_next() {
    let page = Events::read(&json!({"api": 1, "events": [
        {"cursor": "c-2", "kind": "start", "issue": 12},
        {"cursor": "c-3", "kind": "done", "text": "#12 merged"},
    ], "next": "c-4"}))
    .unwrap();
    assert_eq!(page.events.len(), 2);
    assert_eq!(page.events[0]["issue"], json!(12));
    assert_eq!(page.cursor().as_deref(), Some("c-4"));

    let page = Events::read(&json!({"events": [{"cursor": "c-2"}, {"cursor": "c-3"}]})).unwrap();
    assert_eq!(page.cursor().as_deref(), Some("c-3"));
    let page = Events::read(&json!({"events": "x"})).unwrap();
    assert!(page.events.is_empty());
    assert_eq!(page.cursor(), None);
    assert!(Events::read(&json!("x")).is_err());
}

#[test]
fn an_event_reads_what_it_can() {
    let e = Event::of(&json!({"cursor": "c-3", "kind": "done", "text": "#12 merged"}));
    assert!(e.is_done());
    assert_eq!(e.text.as_deref(), Some("#12 merged"));
    let e = Event::of(&json!({"kind": 3, "text": "skip"}));
    assert_eq!(e.kind, None);
    assert!(!e.is_done());
    assert_eq!(Event::of(&json!("x")), Event::default());
}

// Copied from tehas, console/mcp/src/tools.rs: keys `status()` gives for
// `factory_status`. Only these go on to a visitor; a key tehas adds stays out
// until someone decides on it here.
#[test]
fn overview_keys_are_the_ones_chosen() {
    assert_eq!(
        OVERVIEW,
        ["paused", "planning", "queue", "stale", "hold", "repo"]
    );
}
#[test]
fn status_repo_reads_alone_and_is_none_when_it_does_not_read() {
    let damaged = json!({"repo": "acme/web", "queue": {"building": "x"}});
    assert!(Status::read(&damaged).is_err());
    assert_eq!(status_repo(&damaged).as_deref(), Some("acme/web"));
    for bad in [
        json!({}),
        json!({"repo": 3}),
        json!("acme/web"),
        json!(null),
    ] {
        assert_eq!(status_repo(&bad), None, "{bad}");
    }
}

#[test]
fn overview_keeps_only_the_chosen_keys_as_given() {
    let status = json!({
        "paused": true,
        "queue": {"building": 1},
        "repo": "acme/web",
        "limit": {"state": "stop"},
        "secret_new_field": 1,
    });
    let picked = overview(&status);
    assert_eq!(
        serde_json::Value::Object(picked),
        json!({"paused": true, "queue": {"building": 1}, "repo": "acme/web"})
    );
    assert!(overview(&json!([1, 2])).is_empty());
}

#[test]
fn decisions_read_in_the_servers_shape_newest_last() {
    use mcp::{DecisionKind, Decisions};
    let d = Decisions::read(&json!({
        "decisions": [
            {"time": "2026-11-09T06:38:00Z", "decision": "start", "issue": 1702, "reason": "by alice"},
            {"time": "2026-11-09T06:38:54Z", "decision": "hold", "issue": 1702,
             "reason": "its last cycle parked on unknown and the body has not changed since"},
            {"time": "2026-11-09T06:39:00Z", "decision": "skip", "issue": 1703, "reason": "x"},
            {"time": "2026-11-09T06:39:30Z", "decision": "pause", "issue": 1704, "reason": "new word"},
            {"decision": "skip", "issue": 1705},
            {"time": "2026-11-09T06:40:00Z", "decision": 3, "issue": 1706},
        ],
        "whole": false,
        "more": "a field read by nobody",
    }))
    .unwrap();
    assert_eq!(d.whole, Some(false));
    assert_eq!(d.decisions.len(), 6);
    let newest = d.newest();
    assert_eq!(newest[&1702].decision, DecisionKind::Hold);
    assert_eq!(newest[&1702].at(), Some(1_794_206_334));
    assert_eq!(newest[&1703].decision, DecisionKind::Skip);
    assert_eq!(newest[&1704].decision, DecisionKind::Unknown);
    assert_eq!(newest[&1706].decision, DecisionKind::Unknown);
    assert!(
        !newest.contains_key(&1705),
        "a decision with no time says nothing"
    );
}

/// The stall rule decides from the newest decision of each issue, so one
/// that does not read makes the answer unreadable: left out, an older
/// decision would pass for the newest.
#[test]
fn decisions_without_their_list_or_with_one_that_does_not_read_do_not_read() {
    let good = json!({"time": "2026-11-09T06:38:00Z", "decision": "start", "issue": 1702});
    for bad in [
        json!({}),
        json!({"decisions": "x"}),
        json!({"decisions": null}),
        json!([1]),
        json!({"decisions": [good.clone(), 7]}),
        json!({"decisions": [good.clone(), "start"]}),
        // The fields the rule reads by must read when they are there: a
        // decision of issue "12", or a bad time, would otherwise read and
        // be skipped by `newest`, leaving an older one to stand for it.
        json!({"decisions": [good.clone(), {"issue": "12", "decision": "start"}]}),
        json!({"decisions": [good.clone(), {"issue": 12, "decision": "start", "time": "soon"}]}),
        json!({"decisions": [good.clone(), {"issue": 12, "decision": "start", "time": 7}]}),
    ] {
        let err = mcp::Decisions::read(&bad).unwrap_err();
        assert!(err.starts_with("factory_decisions: "), "{bad}: {err}");
    }
    // The fields left out, or null as tehas gives a field with no value,
    // are still none: the answer reads and `newest` passes them by.
    let d = mcp::Decisions::read(&json!({
        "decisions": [
            {"decision": "start", "issue": null, "time": null},
            {"decision": "hold", "time": "2026-11-09T06:38:00Z"},
        ],
    }))
    .unwrap();
    assert!(d.newest().is_empty());
}

/// The list runs old to new, so the last one naming an issue is its newest.
/// A newest one with no time leaves the issue unknown: an older timed
/// decision does not stand for it, as the rule that reads by it would
/// decide on a stale word.
#[test]
fn an_issue_whose_newest_decision_has_no_time_is_unknown() {
    let d = mcp::Decisions::read(&json!({
        "decisions": [
            {"time": "2026-11-09T06:38:00Z", "decision": "start", "issue": 12},
            {"decision": "hold", "issue": 12, "time": null},
        ],
    }))
    .unwrap();
    assert!(
        !d.newest().contains_key(&12),
        "an older decision does not stand for a newest one with no time",
    );
    // The newest one reading puts the issue back, timed.
    let d = mcp::Decisions::read(&json!({
        "decisions": [
            {"decision": "hold", "issue": 12, "time": null},
            {"time": "2026-11-09T06:38:00Z", "decision": "start", "issue": 12},
        ],
    }))
    .unwrap();
    assert_eq!(
        d.newest()[&12].decision,
        mcp::DecisionKind::Start,
        "a timed newest one still answers",
    );
}

#[test]
fn cycle_issues_are_none_when_any_cycle_cannot_say() {
    let fresh = |cycles: serde_json::Value| json!({"stale": false, "cycles": cycles});
    assert_eq!(
        mcp::cycle_issues(&fresh(json!([{"issue": 6, "running": true}, {"issue": 9}]))),
        Some([6, 9].into())
    );
    assert_eq!(mcp::cycle_issues(&fresh(json!([]))), Some([].into()));
    for bad in [
        fresh(json!([{"issue": 6}, {"running": true}])),
        fresh(json!([{"issue": "6"}])),
        fresh(json!([{"issue": 6}, 5])),
        fresh(json!("x")),
        json!({"stale": false}),
        json!({"stale": true, "cycles": [{"issue": 6}]}),
        json!({"cycles": [{"issue": 6}]}),
    ] {
        assert_eq!(mcp::cycle_issues(&bad), None, "{bad}");
    }
}
