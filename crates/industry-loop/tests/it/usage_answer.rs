//! The pure half of the gate's `usage --json`: what a record adds to, what is
//! kept, and the answer built from rows. The clock is an argument everywhere.
//! The JSON tests pin the shapes of `docs/specs/2026-11-01-token-dashboard.md`,
//! which the chat is built from on its own.

use chrono::{DateTime, TimeZone, Utc};
use gateway::records::{Key, Record, Span, Tokens, Total, Unread};
use gateway::usage::Usage;
use industry_loop::usage::{self, Group, Live, Stored};
use serde_json::json;

fn at(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .unwrap()
        .with_timezone(&Utc)
}

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 1, 12, 0, 7).unwrap()
}

/// The factory an answer is asked for, which the rows of these tests are the
/// work of.
const FACTORY: &str = "acme-web";

fn counted(input: u64, output: u64, cached: Option<u64>) -> Tokens {
    Tokens::Counted(Usage {
        input,
        output,
        cached,
    })
}

fn record(time: &str, ended: Option<&str>, model: Option<&str>, tokens: Tokens) -> Record {
    Record {
        time: at(time),
        caller: "acme-web".to_owned(),
        project: None,
        issue: None,
        pool: "main".to_owned(),
        model: model.map(str::to_owned),
        status: 200,
        stream: true,
        tokens,
        ended: ended.map(at),
    }
}

fn line(r: &Record) -> String {
    format!("{}\n", serde_json::to_string(r).unwrap())
}

fn group(stamp: &str, model: &str, requests: u64, input: u64) -> Group {
    Group {
        at: stamp.to_owned(),
        factory: "acme-web".to_owned(),
        person: "-".to_owned(),
        issue: None,
        pool: "main".to_owned(),
        model: model.to_owned(),
        requests,
        unknown: 0,
        input,
        output: 1,
        cached: 0,
        timed: 0,
        rate_sum: 0,
    }
}

/// A day row of one factory's own work on `issue`, with `input` and `output`
/// tokens and nothing else.
fn issue_row(factory: &str, day: &str, issue: u64, input: u64, output: u64) -> Group {
    Group {
        at: day.to_owned(),
        factory: factory.to_owned(),
        person: "-".to_owned(),
        issue: Some(issue),
        pool: "main".to_owned(),
        model: "m".to_owned(),
        requests: 1,
        unknown: 0,
        input,
        output,
        cached: 0,
        timed: 0,
        rate_sum: 0,
    }
}

// --- What a record adds to ----------------------------------------------------

#[test]
fn a_record_adds_to_its_minute_hour_and_day() {
    let r = record(
        "2026-11-01T11:58:00Z",
        Some("2026-11-01T12:05:30Z"),
        Some("m"),
        counted(10, 2, Some(4)),
    );
    let rows = usage::rows_of(&r);
    let spans: Vec<(&str, &str)> = rows
        .iter()
        .map(|(span, key, _, _, _)| (usage::span_name(*span), key.at.as_str()))
        .collect();
    assert_eq!(
        spans,
        [
            ("minute", "2026-11-01T12:05"),
            ("hour", "2026-11-01T12"),
            ("day", "2026-11-01"),
        ],
        "on when the answer ended, not when it started"
    );
    for (_, key, person, _, total) in rows {
        assert_eq!(person, "-", "a factory's own");
        assert_eq!(
            key,
            Key {
                at: key.at.clone(),
                caller: "acme-web".to_owned(),
                pool: "main".to_owned(),
                model: "m".to_owned(),
            }
        );
        assert_eq!(
            total,
            Total {
                requests: 1,
                unknown: 0,
                input: 10,
                output: 2,
                cached: 4,
                // 2 tokens in the 450 s from headers to end, in thousandths.
                timed: 1,
                rate_sum: 4,
            }
        );
    }
}

#[test]
fn the_issue_is_kept_in_the_rows_a_record_adds_to() {
    let with = Record {
        issue: Some(378),
        ..record("2026-11-01T11:58:00Z", None, Some("m"), Tokens::None)
    };
    let rows = usage::rows_of(&with);
    assert!(
        rows.iter().all(|(_, _, _, issue, _)| *issue == Some(378)),
        "every span of the record: {rows:?}"
    );
    let none = record("2026-11-01T11:58:00Z", None, Some("m"), Tokens::None);
    assert!(
        usage::rows_of(&none)
            .iter()
            .all(|(_, _, _, issue, _)| issue.is_none()),
        "a record that names no issue"
    );
}

#[test]
fn a_stream_past_the_event_bound_leaves_the_spend_not_trusted() {
    // The record the gateway writes when a stream passed EVENT_READ_MAX:
    // unknown with a reason, never a counted zero.
    let r = record(
        "2026-11-01T11:58:00Z",
        None,
        Some("m"),
        Tokens::unknown(Unread::TooBig),
    );
    for (_, _, _, _, total) in &usage::rows_of(&r) {
        assert_eq!((total.requests, total.unknown), (1, 1), "not trusted");
        assert_eq!(
            (total.input, total.output, total.cached),
            (0, 0, 0),
            "no counted zero to trust instead"
        );
    }
}

#[test]
fn a_line_without_ended_falls_back_to_its_time() {
    let r = record("2026-11-01T11:58:00Z", None, Some("m"), Tokens::None);
    let rows = usage::rows_of(&r);
    assert_eq!(rows[0].1.at, "2026-11-01T11:58");
    assert_eq!(rows[1].1.at, "2026-11-01T11");
}

#[test]
fn a_record_with_no_model_is_a_dash_and_unknown_is_not_zero() {
    let r = record(
        "2026-11-01T11:58:00Z",
        None,
        None,
        Tokens::Unknown { reason: None },
    );
    let (_, key, _, _, total) = &usage::rows_of(&r)[0];
    assert_eq!(key.model, "-");
    assert_eq!((total.requests, total.unknown), (1, 1));

    let empty = record("2026-11-01T11:58:00Z", None, Some(""), Tokens::None);
    let (_, key, _, _, total) = &usage::rows_of(&empty)[0];
    assert_eq!(key.model, "-");
    assert_eq!((total.requests, total.unknown), (1, 0));
}

#[test]
fn a_persons_record_goes_under_their_project() {
    let r = Record {
        caller: "alice".to_owned(),
        project: Some("acme-web".to_owned()),
        ..record(
            "2026-11-01T11:58:00Z",
            None,
            Some("m"),
            counted(10, 2, None),
        )
    };
    for (_, key, person, _, total) in usage::rows_of(&r) {
        assert_eq!(
            (key.caller.as_str(), person.as_str()),
            ("acme-web", "alice")
        );
        assert_eq!(total.input, 10);
    }
}

#[test]
fn a_persons_record_and_the_factorys_are_kept_apart() {
    let own = record(
        "2026-11-01T11:58:00Z",
        None,
        Some("m"),
        counted(10, 2, None),
    );
    let theirs = Record {
        caller: "alice".to_owned(),
        project: Some("acme-web".to_owned()),
        ..own.clone()
    };
    let t = usage::tally(format!("{}{}", line(&own), line(&theirs)).as_bytes(), 0);
    assert_eq!(t.rows.len(), 6, "two rows in each span");
    let people: std::collections::BTreeSet<&str> =
        t.rows.keys().map(|(_, _, p, _)| p.as_str()).collect();
    assert_eq!(people, ["-", "alice"].into());
    assert!(t.rows.keys().all(|(_, k, _, _)| k.caller == "acme-web"));
}

// --- Whole lines --------------------------------------------------------------

#[test]
fn a_tally_adds_up_and_counts_what_did_not_read() {
    let r = record("2026-11-01T11:58:00Z", None, Some("m"), counted(1, 2, None));
    let good = line(&r);
    let text = format!("{good}\n   \nnot json\n{good}{{\"time\":\"never\"}}\n");
    let t = usage::tally(text.as_bytes(), 1000);
    assert_eq!(t.rows.len(), 3, "one row in each span");
    let total = t.rows.values().next().unwrap();
    assert_eq!((total.requests, total.input), (2, 2));
    assert_eq!(t.unreadable, 2, "blank lines are not unreadable");
    let e = t.first_error.unwrap();
    assert!(
        e.starts_with(&format!("byte {}:", 1000 + good.len() + 1 + 4)),
        "{e}"
    );
}

#[test]
fn a_tally_keeps_what_did_not_read_short_and_takes_any_bytes() {
    let long = format!("{}\n", "x".repeat(100_000));
    let t = usage::tally(long.as_bytes(), 0);
    assert_eq!(t.unreadable, 1);
    assert!(t.first_error.unwrap().chars().count() < 300);

    let t = usage::tally(b"\xff\xfe\n", 0);
    assert_eq!(t.unreadable, 1);
}

#[test]
fn a_tally_saturates_rather_than_wrapping() {
    let r = record(
        "2026-11-01T11:58:00Z",
        None,
        Some("m"),
        counted(u64::MAX, 0, None),
    );
    let text = format!("{}{}", line(&r), line(&r));
    let t = usage::tally(text.as_bytes(), 0);
    assert_eq!(t.rows.values().next().unwrap().input, u64::MAX);
}

// --- What is kept -------------------------------------------------------------

#[test]
fn minutes_are_kept_for_a_day_and_hours_for_400_days() {
    let kept = usage::kept_from(now());
    assert_eq!(kept.minute, "2026-10-31T12:00");
    assert_eq!(kept.hour, "2025-09-27T12");
}

// --- The answer ---------------------------------------------------------------

const NO_ROWS: Stored = Stored {
    minutes: Vec::new(),
    hours: Vec::new(),
    days: Vec::new(),
};

fn no_live() -> Live {
    usage::read_live(None, now())
}

#[test]
fn a_persons_request_in_flight_is_under_their_project() {
    let live = usage::read_live(
        Some(
            r#"{"at":"2026-11-01T12:00:05Z","in_flight":[{"caller":"alice","project":"acme-web","pool":"main","model":"m","requests":2}]}"#,
        ),
        now(),
    );
    let f = &live.in_flight.unwrap()[0];
    assert_eq!(
        (f.factory.as_str(), f.person.as_str(), f.requests),
        ("acme-web", "alice", 2)
    );
}

#[test]
fn the_answer_is_the_shape_the_design_gives() {
    let live = usage::read_live(
        Some(
            r#"{"at":"2026-11-01T12:00:05Z","in_flight":[{"caller":"acme-web","pool":"main","model":"m","requests":3}]}"#,
        ),
        now(),
    );
    let filled = |stamp: &str| {
        let mut g = group(stamp, "m", 9, 1200);
        g.output = 300;
        g.cached = 800;
        g.timed = 8;
        g.rate_sum = 360_000;
        g
    };
    let stored = Stored {
        minutes: vec![filled("2026-11-01T11:59"), filled("2026-11-01T12:00")],
        hours: vec![filled("2026-11-01T11")],
        days: vec![filled("2026-11-01")],
    };
    let a = usage::answer(now(), live, 0, &stored, 0, None, FACTORY);
    let row = r#""requests":9,"unknown":0,"input":1200,"output":300,"cached":800,"timed":8,"rate_sum":360000"#;
    let row2 = r#""requests":18,"unknown":0,"input":2400,"output":600,"cached":1600,"timed":16,"rate_sum":720000"#;
    // `Group` carries the issue and prints it between the person and the
    // pool; `Flight` and `Flow` are totals of whole requests, which no panel
    // reads by ticket, so they do not.
    let who = r####""factory":"acme-web","person":"-""####;
    let group = r####""issue":null,"pool":"main","model":"m""####;
    // The same names in `Flight` and `Flow` order, which has no issue: those
    // are totals of whole requests, which no panel reads by ticket.
    let names = r####""pool":"main","model":"m""####;
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        format!(
            concat!(
                r#"{{"at":"2026-11-01T12:00:07Z","live_at":"2026-11-01T12:00:05Z","#,
                r#""behind_bytes":0,"in_flight":[{{{who},{names},"requests":3}}],"#,
                r#""last_5m":[{{{who},{names},{row2}}}],"#,
                r#""last_60m":[{{{who},{names},{row}}}],"#,
                r#""minutes":[{{"at":"2026-11-01T11:59",{who},{group},{row}}},{{"at":"2026-11-01T12:00",{who},{group},{row}}}],"#,
                r#""hours":[{{"at":"2026-11-01T11",{who},{group},{row}}}],"#,
                r#""days":[{{"at":"2026-11-01",{who},{group},{row}}}],"#,
                r#""by_issue":{{}},"#,
                r#""unreadable":0,"first_error":null}}"#,
            ),
            who = who,
            names = names,
            group = group,
            row = row,
            row2 = row2,
        )
    );
}

#[test]
fn the_empty_answer_has_every_field() {
    let a = usage::answer(now(), no_live(), 0, &NO_ROWS, 0, None, FACTORY);
    assert_eq!(
        serde_json::to_value(&a).unwrap(),
        json!({
            "at": "2026-11-01T12:00:07Z",
            "live_at": null,
            "behind_bytes": 0,
            "in_flight": null,
            "last_5m": [],
            "last_60m": [],
            "minutes": [],
            "hours": [],
            "days": [],
            "by_issue": {},
            "unreadable": 0,
            "first_error": null,
        })
    );
}

#[test]
fn last_5m_is_five_whole_minutes_and_the_one_in_progress_added_up() {
    let stored = Stored {
        minutes: vec![
            group("2026-11-01T11:54", "m", 100, 100),
            group("2026-11-01T11:55", "m", 1, 10),
            group("2026-11-01T11:57", "m", 2, 20),
            group("2026-11-01T11:57", "n", 7, 70),
            group("2026-11-01T12:00", "m", 3, 30),
            group("2026-11-01T12:01", "m", 100, 100),
        ],
        ..NO_ROWS
    };
    let a = usage::answer(now(), no_live(), 0, &stored, 0, None, FACTORY);
    let got: Vec<(&str, u64, u64)> = a
        .last_5m
        .iter()
        .map(|f| (f.model.as_str(), f.requests, f.input))
        .collect();
    assert_eq!(got, [("m", 6, 60), ("n", 7, 70)]);

    // The same minutes, one by one: the window is the same, the rows apart.
    let minutes: Vec<(&str, &str)> = a
        .minutes
        .iter()
        .map(|g| (g.at.as_str(), g.model.as_str()))
        .collect();
    assert_eq!(
        minutes,
        [
            ("2026-11-01T11:55", "m"),
            ("2026-11-01T11:57", "m"),
            ("2026-11-01T11:57", "n"),
            ("2026-11-01T12:00", "m"),
        ]
    );
}

#[test]
fn by_issue_adds_up_the_last_eight_days_of_one_factory_by_issue() {
    let stored = Stored {
        days: vec![
            issue_row("acme-web", "2026-11-01", 101, 1200, 300),
            // The same issue again: added up, not a second row.
            issue_row("acme-web", "2026-10-31", 101, 3, 4),
            issue_row("acme-web", "2026-10-25", 202, 7, 8),
            // Nine days back: outside the eight the answer shows.
            issue_row("acme-web", "2026-10-24", 303, 9, 10),
            // A day ahead of the clock counts nowhere.
            issue_row("acme-web", "2026-11-02", 404, 11, 12),
        ],
        ..NO_ROWS
    };
    let a = usage::answer(now(), no_live(), 0, &stored, 0, None, FACTORY);
    // The wire shape of the key, spelled here rather than derived from the
    // type: the answer is keyed by the one factory the request named, and the
    // rows under it are what `workshop`'s `read_tokens` reads.
    assert_eq!(
        serde_json::to_value(&a.by_issue).unwrap(),
        json!({"acme-web": {"101": {"input": 1203, "output": 304},
                            "202": {"input": 7, "output": 8}}}),
        "{:?}",
        a.by_issue
    );
}

#[test]
fn by_issue_names_the_factory_it_was_asked_for_and_no_other() {
    // The records of a mesh hold every caller that used the gateway, so rows
    // of another factory can reach `answer`. They are no key, and none of
    // their tokens are added to the factory that was asked for: a card must
    // not be drawn from another factory's work.
    let stored = Stored {
        days: vec![
            issue_row("acme-web", "2026-11-01", 101, 1200, 300),
            issue_row("acme-api", "2026-11-01", 101, 5, 6),
            issue_row("acme-api", "2026-11-01", 202, 7, 8),
        ],
        ..NO_ROWS
    };
    let a = usage::answer(now(), no_live(), 0, &stored, 0, None, FACTORY);
    assert_eq!(
        serde_json::to_value(&a.by_issue).unwrap(),
        json!({"acme-web": {"101": {"input": 1200, "output": 300}}}),
        "{:?}",
        a.by_issue
    );
    // Asked for the other one, its own rows are the answer under its own name.
    let a = usage::answer(now(), no_live(), 0, &stored, 0, None, "acme-api");
    assert_eq!(
        serde_json::to_value(&a.by_issue).unwrap(),
        json!({"acme-api": {"101": {"input": 5, "output": 6},
                            "202": {"input": 7, "output": 8}}}),
        "{:?}",
        a.by_issue
    );
}

#[test]
fn by_issue_leaves_out_a_rows_person_and_names_no_issue_for_it() {
    // A person's work counts toward their project and no ticket, so a row of
    // one is not a row of any issue.
    let stored = Stored {
        days: vec![Group {
            person: "alice".to_owned(),
            ..issue_row("acme-web", "2026-11-01", 101, 10, 2)
        }],
        ..NO_ROWS
    };
    let a = usage::answer(now(), no_live(), 0, &stored, 0, None, FACTORY);
    assert!(a.by_issue.is_empty(), "{:?}", a.by_issue);
}

#[test]
fn by_issue_is_no_key_when_nothing_was_recorded() {
    let stored = Stored {
        days: vec![group("2026-11-01", "m", 3, 30)],
        ..NO_ROWS
    };
    let a = usage::answer(now(), no_live(), 0, &stored, 0, None, FACTORY);
    assert!(a.by_issue.is_empty(), "{:?}", a.by_issue);
    assert_eq!(
        serde_json::to_value(&a).unwrap()["by_issue"],
        json!({}),
        "the answer always has the key"
    );
}

#[test]
fn hours_are_the_last_24_and_days_the_last_30() {
    let stored = Stored {
        hours: vec![
            group("2026-10-31T12", "m", 1, 1),
            group("2026-10-31T13", "m", 1, 1),
            group("2026-11-01T12", "m", 1, 1),
            group("2026-11-01T13", "m", 1, 1),
        ],
        days: vec![
            group("2026-10-02", "m", 1, 1),
            group("2026-10-03", "m", 1, 1),
            group("2026-11-01", "m", 1, 1),
            group("2026-11-02", "m", 1, 1),
        ],
        ..NO_ROWS
    };
    let a = usage::answer(now(), no_live(), 0, &stored, 0, None, FACTORY);
    let ats = |rows: &[Group]| rows.iter().map(|g| g.at.clone()).collect::<Vec<_>>();
    assert_eq!(ats(&a.hours), ["2026-10-31T13", "2026-11-01T12"]);
    assert_eq!(ats(&a.days), ["2026-10-03", "2026-11-01"]);
}

#[test]
fn the_answer_carries_how_far_behind_and_what_did_not_read() {
    let a = usage::answer(
        now(),
        no_live(),
        512,
        &NO_ROWS,
        3,
        Some("byte 9: bad".to_owned()),
        FACTORY,
    );
    assert_eq!(a.behind_bytes, 512);
    assert_eq!(a.unreadable, 3);
    assert_eq!(a.first_error.as_deref(), Some("byte 9: bad"));
}

// --- In flight ----------------------------------------------------------------

fn live_at(stamp: &str) -> String {
    format!(
        r#"{{"at":"{stamp}","in_flight":[{{"caller":"millwright","pool":"main","model":"m","requests":2}}]}}"#
    )
}

#[test]
fn no_live_file_is_not_known_and_never_empty() {
    let live = no_live();
    assert_eq!((live.at, live.in_flight), (None, None));
    let a = usage::answer(now(), no_live(), 0, &NO_ROWS, 0, None, FACTORY);
    let v = serde_json::to_value(&a).unwrap();
    assert!(v["in_flight"].is_null(), "{v}");
}

#[test]
fn a_live_file_that_does_not_read_is_not_known() {
    for text in [
        "",
        "{",
        "half a fi",
        r#"{"at":"2026-11-01T12:00:05Z"}"#,
        r#"{"at":"never","in_flight":[]}"#,
        r#"{"at":"2026-11-01T12:00:05Z","in_flight":[{"caller":"a","pool":"p","model":"m","requests":-1}]}"#,
    ] {
        let live = usage::read_live(Some(text), now());
        assert_eq!((live.at.clone(), live.in_flight), (None, None), "{text}");
    }
}

#[test]
fn a_live_file_older_than_30_seconds_is_not_known() {
    let fresh = usage::read_live(Some(&live_at("2026-11-01T11:59:37Z")), now());
    let rows = fresh.in_flight.expect("exactly 30 seconds is known");
    assert_eq!(rows[0].factory, "millwright");
    assert_eq!(rows[0].requests, 2);

    let stale = usage::read_live(Some(&live_at("2026-11-01T11:59:36Z")), now());
    assert_eq!(stale.in_flight, None);
    assert_eq!(
        stale.at.as_deref(),
        Some("2026-11-01T11:59:36Z"),
        "the moment is still said"
    );
}

#[test]
fn a_live_file_from_the_future_is_not_fresh() {
    let far = usage::read_live(Some(&live_at("2026-11-01T12:10:00Z")), now());
    assert_eq!(far.in_flight, None);
    let near = usage::read_live(Some(&live_at("2026-11-01T12:00:09Z")), now());
    assert!(near.in_flight.is_some());
}

#[test]
fn nothing_in_flight_is_an_empty_list_when_it_is_known() {
    let text = r#"{"at":"2026-11-01T12:00:05Z","in_flight":[]}"#;
    let live = usage::read_live(Some(text), now());
    assert_eq!(live.in_flight, Some(Vec::new()));
}

#[test]
fn a_live_row_with_no_model_is_a_dash() {
    let text = r#"{"at":"2026-11-01T12:00:05Z","in_flight":[{"caller":"a","pool":"p","requests":1},{"caller":"a","pool":"p","model":null,"requests":1}]}"#;
    let rows = usage::read_live(Some(text), now()).in_flight.unwrap();
    assert!(rows.iter().all(|r| r.model == "-"), "{rows:?}");
}

#[test]
fn a_stamp_with_fractions_is_said_in_whole_seconds() {
    let live = usage::read_live(Some(&live_at("2026-11-01T12:00:05.123456Z")), now());
    assert_eq!(live.at.as_deref(), Some("2026-11-01T12:00:05Z"));
}

#[test]
fn span_names_are_the_tables() {
    assert_eq!(usage::span_name(Span::Minute), "minute");
    assert_eq!(usage::span_name(Span::Hour), "hour");
    assert_eq!(usage::span_name(Span::Day), "day");
}

// --- Where the records are ----------------------------------------------------

#[test]
fn the_records_path_comes_from_the_setting_first() {
    use std::path::Path;
    let set = Path::new("/srv/gw/records.jsonl");
    assert_eq!(
        usage::records_path(Some(set), Some(Path::new("/x/state/loop"))),
        Ok(set.to_path_buf())
    );
    assert_eq!(usage::records_path(Some(set), None), Ok(set.to_path_buf()));
}

#[test]
fn without_the_setting_the_records_are_beside_the_loops_state() {
    use std::path::Path;
    assert_eq!(
        usage::records_path(None, Some(Path::new("/var/lib/industry/state/loop"))),
        Ok(Path::new("/var/lib/industry/state/gateway/records.jsonl").to_path_buf())
    );
    for state in [None, Some(Path::new("/")), Some(Path::new("loop"))] {
        assert!(usage::records_path(None, state).is_err(), "{state:?}");
    }
}

#[test]
fn only_a_streamed_answer_with_output_and_time_has_a_speed() {
    let speed = |r: &Record| usage::rows_of(r)[0].4.timed;
    let ended = Some("2026-11-01T12:00:02Z");
    let timed = record(
        "2026-11-01T12:00:00Z",
        ended,
        Some("m"),
        counted(10, 2, None),
    );
    assert_eq!(speed(&timed), 1);
    let mut whole = timed.clone();
    whole.stream = false;
    assert_eq!(
        speed(&whole),
        0,
        "a whole answer's headers come with its end"
    );
    let no_end = record(
        "2026-11-01T12:00:00Z",
        None,
        Some("m"),
        counted(10, 2, None),
    );
    assert_eq!(speed(&no_end), 0);
    let no_output = record(
        "2026-11-01T12:00:00Z",
        ended,
        Some("m"),
        counted(10, 0, None),
    );
    assert_eq!(speed(&no_output), 0);
    let unknown = record(
        "2026-11-01T12:00:00Z",
        ended,
        Some("m"),
        Tokens::Unknown { reason: None },
    );
    assert_eq!(speed(&unknown), 0);
}

// --- `live --json` ----------------------------------------------------------------

/// A `live.json` at `stamp` with one row of 300 seconds, the last `last`.
fn live_with_seconds(stamp: &str, caller: &str, project: Option<&str>, last: u64) -> String {
    let mut tokens = vec![0u64; usage::LIVE_SECONDS];
    tokens[usage::LIVE_SECONDS - 1] = last;
    let project = project.map_or_else(String::new, |p| format!(r#""project":"{p}","#));
    format!(
        r#"{{"at":"{stamp}","in_flight":[],"seconds":{{"end":"2026-11-01T12:00:04Z","rows":[{{"caller":"{caller}",{project}"pool":"main","model":"m","tokens":{}}}]}}}}"#,
        serde_json::to_string(&tokens).unwrap()
    )
}

#[test]
fn a_live_line_is_the_shape_the_design_gives() {
    let text = live_with_seconds("2026-11-01T12:00:05Z", "acme-web", None, 812);
    let line = usage::live_line(Some(&text), now());
    let v = serde_json::to_value(&line).unwrap();
    assert_eq!(v["at"], "2026-11-01T12:00:07Z");
    assert_eq!(v["live_at"], "2026-11-01T12:00:05Z");
    assert_eq!(v["seconds"]["end"], "2026-11-01T12:00:04Z");
    let row = &v["seconds"]["rows"][0];
    assert_eq!(
        (&row["factory"], &row["person"], &row["pool"], &row["model"]),
        (&json!("acme-web"), &json!("-"), &json!("main"), &json!("m"))
    );
    assert_eq!(row["tokens"].as_array().unwrap().len(), 300);
    assert_eq!(row["tokens"][299], 812);
}

#[test]
fn a_persons_seconds_are_under_their_project() {
    let text = live_with_seconds("2026-11-01T12:00:05Z", "alice", Some("acme-web"), 1);
    let s = usage::live_line(Some(&text), now()).seconds.unwrap();
    assert_eq!(
        (s.rows[0].factory.as_str(), s.rows[0].person.as_str()),
        ("acme-web", "alice")
    );
}

#[test]
fn seconds_are_not_known_when_live_json_cannot_say() {
    let old = r#"{"at":"2026-11-01T12:00:05Z","in_flight":[]}"#;
    let stale = live_with_seconds("2026-11-01T11:59:30Z", "a", None, 1);
    let ahead = live_with_seconds("2026-11-01T12:00:40Z", "a", None, 1);
    let short = live_with_seconds("2026-11-01T12:00:05Z", "a", None, 1).replace("[0,", "[");
    for (why, text) in [
        ("no file", None),
        ("not JSON", Some("{")),
        ("an older gateway", Some(old)),
        ("too old", Some(stale.as_str())),
        ("ahead of the clock", Some(ahead.as_str())),
        ("a row of the wrong length", Some(short.as_str())),
    ] {
        assert_eq!(usage::live_line(text, now()).seconds, None, "{why}");
    }
    // An older gateway's file still says when it was written.
    assert_eq!(
        usage::live_line(Some(old), now()).live_at.as_deref(),
        Some("2026-11-01T12:00:05Z")
    );
}

/// How a `live.json` that is not as the gateway writes it reads, by each
/// reader. One with a part that does not read is not known at all: no
/// stamp, no rows, and a doubt that holds the budgets, never an empty file.
/// A part an older gateway left out, or a field nobody knows, is no doubt.
#[test]
fn a_live_json_with_a_part_that_does_not_read_is_not_known_at_all() {
    let good = live_with_seconds("2026-11-01T12:00:05Z", "a", None, 1).replace(
        r#""in_flight":[]"#,
        r#""in_flight":[{"caller":"a","pool":"main","model":"m","requests":2}]"#,
    );
    let trusted = |text: &str| {
        let path = std::path::Path::new("/state/gateway/live.json");
        let month = now() - chrono::TimeDelta::days(1);
        usage::records_trusted(Some(text), path, Some(&[]), &mut Vec::new(), month, now())
    };
    let changed = |from: &str, to: &str| {
        assert!(good.contains(from), "{from}");
        good.replacen(from, to, 1)
    };
    for text in [
        String::new(),
        "null".to_owned(),
        good[..good.len() - 1].to_owned(),
        changed(r#""at":"2026-11-01T12:00:05Z","#, ""),
        changed("2026-11-01T12:00:05Z", "yesterday"),
        changed("2026-11-01T12:00:04Z", "yesterday"),
        changed(r#""end":"2026-11-01T12:00:04Z","#, ""),
        changed(r#""in_flight""#, r#""flights""#),
        changed(r#""requests":2"#, r#""requests":-2"#),
        changed(r#""requests":2"#, r#""requests":"2""#),
        changed(r#","requests":2"#, ""),
        changed(r#""caller":"a","#, ""),
        changed(r#""pool":"main","#, ""),
        changed(r#""tokens":[0"#, r#""tokens":[-1"#),
        changed(r#""model":"m""#, r#""model":5"#),
        changed(r#""in_flight""#, r#""records":{"lost":"none"},"in_flight""#),
    ] {
        let live = usage::read_live(Some(&text), now());
        assert_eq!((live.at, live.in_flight), (None, None), "{text}");
        let line = usage::live_line(Some(&text), now());
        assert_eq!((line.live_at, line.in_flight), (None, None), "{text}");
        assert_eq!(line.seconds, None, "{text}");
        let why = trusted(&text).unwrap_err();
        assert!(why.starts_with("/state/gateway/live.json: "), "{why}");
    }
    for text in [
        good.clone(),
        changed(r#""in_flight""#, r#""new":[1],"in_flight""#),
        changed(r#""in_flight""#, r#""records":null,"in_flight""#),
        changed(r#""caller":"a""#, r#""caller":"a","project":null"#),
        changed(r#""requests":2"#, r#""requests":2,"new":1"#),
    ] {
        let line = usage::live_line(Some(&text), now());
        assert_eq!(line.in_flight.unwrap()[0].requests, 2, "{text}");
        assert!(line.seconds.is_some(), "{text}");
        assert_eq!(trusted(&text), Ok(()), "{text}");
    }
    // A model left out, null or empty is said as none.
    for model in ["", r#""model":null,"#, r#""model":"","#] {
        let text = good.replace(r#""model":"m","#, model);
        let line = usage::live_line(Some(&text), now());
        assert_eq!(line.in_flight.unwrap()[0].model, "-", "{text}");
        assert_eq!(line.seconds.unwrap().rows[0].model, "-", "{text}");
    }
    // A stamp of another zone or with fractions is said in whole UTC seconds.
    let text = changed("2026-11-01T12:00:04Z", "2026-11-01T14:00:04.25+02:00");
    let line = usage::live_line(Some(&text), now());
    assert_eq!(line.seconds.unwrap().end, "2026-11-01T12:00:04Z");
}

#[test]
fn the_last_hour_is_the_last_60_whole_minutes() {
    // At 12:00:07: 11:00 to 11:59 count; 10:59 is too old and 12:00 is in
    // progress, so the total moves once a minute.
    let stored = Stored {
        minutes: vec![
            group("2026-11-01T10:59", "m", 1, 1000),
            group("2026-11-01T11:00", "m", 1, 100),
            group("2026-11-01T11:59", "m", 1, 10),
            group("2026-11-01T12:00", "m", 1, 5000),
        ],
        ..NO_ROWS
    };
    let a = usage::answer(now(), no_live(), 0, &stored, 0, None, FACTORY);
    assert_eq!(a.last_60m.len(), 1);
    assert_eq!((a.last_60m[0].requests, a.last_60m[0].input), (2, 110));
}

#[test]
fn a_live_line_says_what_is_in_flight_or_null() {
    let text = live_with_seconds("2026-11-01T12:00:05Z", "acme-web", None, 1)
        .replace(
            r#""in_flight":[]"#,
            r#""in_flight":[{"caller":"alice","project":"acme-web","pool":"main","model":"m","requests":2}]"#,
        );
    let v = serde_json::to_value(usage::live_line(Some(&text), now())).unwrap();
    assert_eq!(
        v["in_flight"],
        json!([{"factory": "acme-web", "person": "alice", "pool": "main", "model": "m",
                "requests": 2}])
    );
    let stale = live_with_seconds("2026-11-01T11:59:30Z", "a", None, 1);
    let v = serde_json::to_value(usage::live_line(Some(&stale), now())).unwrap();
    assert!(v["in_flight"].is_null(), "{v}");
}
