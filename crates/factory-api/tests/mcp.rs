//! The answers of a factory's MCP server, in the shapes tehas
//! `host/docs/mcp-server.md` gives them.

use factory_api::mcp::{self, Session, SessionLines, Sessions, Status, Stopped, count};
use serde_json::json;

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

#[test]
fn a_status_reads_its_fields() {
    let s = Status::read(&json!({
        "status": "pass", "output": "ok", "stale": false, "paused": true,
        "repo": "acme/tehas", "limit": {"state": "lasts"},
        "queue": {"inLine": [3, 4], "building": 1, "review": 0},
        "cycles": [{"issue": 7, "running": true, "status": "running", "step": "build",
                    "startedAt": "2026-11-08T10:00:00Z", "time": "2026-11-08T10:05:00Z"}, 5],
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
    assert_eq!(
        s.cycles.len(),
        1,
        "a cycle that is not an object is left out"
    );
    assert_eq!(s.cycles[0].issue, Some(7));
    assert_eq!(
        s.cycles[0].started_at.as_deref(),
        Some("2026-11-08T10:00:00Z")
    );
    assert_eq!(s.running(), 1);
    assert!(s.building());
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
        "queue": 3, "cycles": {}, "demand": null,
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

#[test]
fn stopped_issues_without_a_number_are_left_out() {
    let s = Stopped::read(&json!({"stopped": [
        {"number": 4, "title": "t", "url": "u", "updatedAt": "2026-11-08T10:00:00Z"},
        {"title": "no number"},
        {"number": 5},
    ]}))
    .unwrap();
    assert_eq!(s.numbers(), [4, 5]);
    assert_eq!(
        s.stopped[0].updated_at.as_deref(),
        Some("2026-11-08T10:00:00Z")
    );
    assert_eq!(s.stopped[1].updated_at, None);
    assert!(Stopped::read(&json!({})).unwrap().stopped.is_empty());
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
    assert!(mcp::session_ended(
        &json!({"ended": "2026-11-08T10:00:00Z"})
    ));
    assert!(!mcp::session_ended(&json!({"id": "work-1-1"})));
}

#[test]
fn a_page_of_sessions_reads_its_runs_and_its_cursor() {
    let page = Sessions::read(
        &json!({"sessions": [{"id": "work-5-2", "issue": 5}, 3], "next": "work-5-2"}),
    )
    .unwrap();
    let runs = page.sessions.unwrap();
    assert_eq!(runs.len(), 1, "a run that is not an object is left out");
    assert_eq!(runs[0].id.as_deref(), Some("work-5-2"));
    assert_eq!(page.next.as_deref(), Some("work-5-2"));
    assert_eq!(Sessions::read(&json!({})).unwrap().sessions, None);
    assert_eq!(
        Sessions::read(&json!({"sessions": "x"})).unwrap().sessions,
        None
    );
}

#[test]
fn session_lines_keep_each_run_as_given() {
    let run = json!({"id": "work-5-2", "extra": {"x": 1}});
    let page = SessionLines::read(&json!({"sessions": [run.clone()], "next": null})).unwrap();
    assert_eq!(page.sessions, [run]);
    assert_eq!(page.next, None);
    assert!(
        SessionLines::read(&json!({"sessions": 5}))
            .unwrap()
            .sessions
            .is_empty()
    );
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
