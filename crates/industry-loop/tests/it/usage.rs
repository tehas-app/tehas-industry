//! `industry status --records`: the gateway's records read and totalled for
//! the day and the hour, with the requests whose usage could not be read
//! kept apart from those that used no tokens.
//!
//! The fixtures are built from `gateway::records` and serialized the way the
//! gateway writes them, so a field the gateway renames is a compile error
//! here rather than a file that reads as no records.

use chrono::{DateTime, TimeZone, Utc};
use gateway::records::{Record, Tokens};
use gateway::usage::Usage;
use industry_loop::{usage, usage_db};
use serde_json::Value;
use testing::TestDir;

/// A moment in the hour the records below are stamped in.
fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 10, 17, 13, 30, 0).unwrap()
}

/// The tokens of a record whose usage the gateway could not read, or had
/// nothing to count.
const UNKNOWN: Tokens = Tokens::Unknown { reason: None };
const NONE: Tokens = Tokens::None;

/// One line of the gateway's records file, as the gateway writes it.
fn line(
    time: &str,
    caller: &str,
    pool: &str,
    model: Option<&str>,
    status: u16,
    tokens: Tokens,
) -> String {
    serde_json::to_string(&Record {
        time: DateTime::parse_from_rfc3339(time)
            .unwrap()
            .with_timezone(&Utc),
        caller: caller.to_owned(),
        project: None,
        issue: None,
        pool: pool.to_owned(),
        model: model.filter(|m| !m.is_empty()).map(str::to_owned),
        status,
        stream: false,
        tokens,
        ended: None,
    })
    .expect("a record serializes")
}

/// A request the model server answered, with the tokens it reported.
fn counted(
    time: &str,
    caller: &str,
    pool: &str,
    model: &str,
    i: u64,
    o: u64,
    cached: Option<u64>,
) -> String {
    line(
        time,
        caller,
        pool,
        Some(model),
        200,
        Tokens::Counted(Usage {
            input: i,
            output: o,
            cached,
        }),
    )
}

/// Counted, unknown (an answer that should have said and did not) and none
/// (a busy answer), for two factories in two pools, in the hour of `now()`
/// and in an earlier one of the same day.
fn records() -> String {
    let mut lines = vec![
        counted(
            "2026-10-17T13:05:00Z",
            "alpha",
            "main",
            "gpt",
            100,
            20,
            Some(40),
        ),
        line(
            "2026-10-17T13:06:00Z",
            "alpha",
            "main",
            Some("gpt"),
            200,
            UNKNOWN,
        ),
        line(
            "2026-10-17T13:07:00Z",
            "alpha",
            "main",
            Some("gpt"),
            429,
            NONE,
        ),
        counted("2026-10-17T13:08:00Z", "beta", "slow", "", 7, 3, None),
        // The same day, an hour before: counts for the day, not the hour.
        counted("2026-10-17T09:00:00Z", "alpha", "main", "gpt", 1, 1, None),
        // Another day: counts for neither span.
        counted("2026-10-16T13:00:00Z", "beta", "slow", "gpt", 9, 9, None),
        // A line the gateway did not write, or that was cut off.
        "not JSON at all".to_owned(),
        String::new(),
    ];
    lines.push(counted(
        "2026-10-17T13:09:00Z",
        "alpha",
        "main",
        "gpt",
        5,
        5,
        None,
    ));
    lines.join("\n") + "\n"
}

#[test]
fn the_day_totals_count_every_record_of_the_day() {
    let t = usage::totals(&records(), now());
    assert_eq!(t.day, "2026-10-17");
    assert_eq!(t.hour, "2026-10-17T13");

    assert_eq!(
        t.day_totals,
        vec![
            group("2026-10-17", "alpha", "main", "gpt", (5, 1, 106, 26, 40)),
            group("2026-10-17", "beta", "slow", "-", (1, 0, 7, 3, 0)),
        ],
        "{:?}",
        t.day_totals
    );
}

#[test]
fn the_hour_totals_leave_out_the_earlier_hours_of_the_day() {
    let t = usage::totals(&records(), now());
    assert_eq!(
        t.hour_totals,
        vec![
            group("2026-10-17T13", "alpha", "main", "gpt", (4, 1, 105, 25, 40)),
            group("2026-10-17T13", "beta", "slow", "-", (1, 0, 7, 3, 0)),
        ],
        "{:?}",
        t.hour_totals
    );
}

#[test]
fn unknown_usage_is_counted_and_never_folded_into_zero() {
    let t = usage::totals(&records(), now());
    let alpha = &t.hour_totals[0];
    assert_eq!((alpha.requests, alpha.unknown), (4, 1));
    assert_eq!(
        (alpha.input, alpha.output, alpha.cached),
        (105, 25, 40),
        "the unknown request added no tokens, and is not counted as zero"
    );

    // A request with nothing to count is neither unknown nor zero-tokened
    // into the unknown column.
    let text = line(
        "2026-10-17T13:00:00Z",
        "alpha",
        "main",
        Some("gpt"),
        500,
        NONE,
    );
    let t = usage::totals(&text, now());
    assert_eq!(
        t.hour_totals,
        vec![group(
            "2026-10-17T13",
            "alpha",
            "main",
            "gpt",
            (1, 0, 0, 0, 0)
        )],
        "a request is a request, whatever it used"
    );
}

#[test]
fn a_line_that_does_not_parse_is_counted_and_reported() {
    let t = usage::totals(&records(), now());
    assert_eq!(t.unreadable, 1, "one bad line; the blank line is nothing");
    let first = t
        .first_error
        .expect("the bad line is named, not just counted");
    assert!(first.starts_with("line 7:"), "{first}");

    // The gateway appends one line at a time, so the file can end without a
    // newline and a cut-off write leaves a line that does not parse.
    let text = format!("{}\nxxx", records());
    let t = usage::totals(&text, now());
    assert_eq!(t.unreadable, 2);
    assert!(
        t.first_error.unwrap().starts_with("line 7:"),
        "the first one is the one that is told"
    );
}

#[test]
fn a_day_with_no_records_says_so_rather_than_nothing() {
    let text = counted("2026-10-16T23:00:00Z", "alpha", "main", "gpt", 1, 1, None);
    let t = usage::totals(&format!("{text}\n"), now());
    assert!(t.day_totals.is_empty() && t.hour_totals.is_empty());

    let shown = usage::render(&t, 6);
    assert!(shown.contains("tokens today 2026-10-17:"), "{shown}");
    assert!(shown.contains("nothing recorded"), "{shown}");
}

#[test]
fn the_render_shows_each_factory_pool_and_model_once() {
    let t = usage::totals(&records(), now());
    let shown = usage::render(&t, 6);
    assert_eq!(
        shown,
        "tokens today 2026-10-17:\n\
         \x20 alpha   main    gpt                   5 req  in 106  out 26  cached 40  1 unknown\n\
         \x20 beta    slow    -                     1 req  in 7  out 3  cached 0\n\
         tokens this hour 2026-10-17T13:\n\
         \x20 alpha   main    gpt                   4 req  in 105  out 25  cached 40  1 unknown\n\
         \x20 beta    slow    -                     1 req  in 7  out 3  cached 0\n\
         1 record line did not read: line 7: expected ident at line 1 column 2"
    );
}

/// The records file is only what was appended to it, and `--records` names
/// it on the command line. A name with an escape or a newline in it is
/// printed as dots, so nothing in the file reaches the terminal as a
/// control sequence or a row of its own.
#[test]
fn a_name_from_the_file_cannot_put_a_control_character_on_the_terminal() {
    let esc = line(
        "2026-10-17T13:00:00Z",
        "alpha\u{1b}[2J",
        "ma\nin",
        Some("gpt\u{0}"),
        200,
        NONE,
    );
    let t = usage::totals(&format!("{esc}\n"), now());
    assert_eq!(t.hour_totals.len(), 1, "the row is still counted");

    let shown = usage::render(&t, 6);
    assert!(!shown.contains('\u{1b}'), "{shown:?}");
    assert!(shown.contains("alpha.[2J"), "{shown:?}");
    assert!(shown.contains("ma.in"), "{shown:?}");
    assert!(shown.contains("gpt."), "{shown:?}");
    // Two headings and the one row: the row is counted, and its names make
    // no row of their own, because a newline is printed as a dot.
    assert_eq!(shown.lines().count(), 4, "{shown:?}");
}

/// The row skipped before it is parsed is skipped on the `"time"` field, so
/// a name or a model that itself looks like a date cannot keep a row of the
/// span out of the totals.
#[test]
fn a_name_that_looks_like_a_date_does_not_hide_a_row_of_the_span() {
    let looks_like_a_day = counted(
        "2026-10-17T13:00:00Z",
        "2026-10-16",
        "2026-10-17T13",
        "2026-10-16T13:00:00Z",
        4,
        4,
        None,
    );
    let t = usage::totals(&format!("{looks_like_a_day}\n"), now());
    assert_eq!(t.day_totals.len(), 1, "the row of the day is counted");
    assert_eq!(t.day_totals[0].requests, 1);
    assert_eq!(
        (t.day_totals[0].input, t.day_totals[0].output),
        (4, 4),
        "and totalled"
    );

    // A line with no time at all is still what it is: one that did not read,
    // not a row of another span quietly left out.
    let no_time = r#"{"caller":"alpha","pool":"main","status":200,"stream":false,"usage":"none"}"#;
    let t = usage::totals(&format!("{no_time}\n"), now());
    assert_eq!(t.unreadable, 1, "{t:?}");
}

#[test]
fn the_totals_are_read_from_the_file_the_gateway_writes() {
    let d = dir();
    let path = d.join("records.jsonl");
    std::fs::write(&path, records()).unwrap();

    let t = usage::read(&path, now()).unwrap();
    assert_eq!(t.hour_totals.len(), 2);
    assert_eq!(t.unreadable, 1);

    let missing = usage::read(&d.join("nowhere.jsonl"), now());
    assert!(
        missing.unwrap_err().contains("nowhere.jsonl: No such file"),
        "a file that is not there is said, not read as no requests"
    );

    // A directory is not a records file: the error names the path and what
    // the system said. Its name ends the path, so the message is checked by
    // the directory's own name.
    // The directory would read as no records at all, which is the answer
    // this command never gives: the error names the path and says it is not
    // a file.
    let not_a_file = usage::read(d.path(), now()).unwrap_err();
    let name = d
        .path()
        .file_name()
        .expect("a dir has a name")
        .to_string_lossy()
        .into_owned();
    assert!(not_a_file.contains(&name), "{not_a_file}");
    assert!(not_a_file.contains("not a file"), "{not_a_file}");
}

/// A line the file cannot give as text stops the read. The lines after it
/// are unknown, so the totals of the lines before it would print as complete:
/// the read is an error naming the file and the byte, not a short count.
#[test]
fn a_read_that_fails_partway_is_an_error_not_complete_totals() {
    let d = dir();
    let path = d.join("records.jsonl");
    let first = format!(
        "{}\n",
        counted("2026-10-17T13:00:00Z", "alpha", "main", "gpt", 1, 1, None)
    );
    let mut bytes = first.clone().into_bytes();
    bytes.extend_from_slice(b"\xff\xfe\n");
    bytes.extend_from_slice(first.as_bytes());
    std::fs::write(&path, bytes).unwrap();

    let e = usage::read(&path, now()).unwrap_err();
    assert!(e.contains("records.jsonl"), "{e}");
    assert!(e.contains(&format!("byte {}", first.len())), "{e}");
    assert!(e.contains("incomplete"), "{e}");
}

/// Past the 64 MiB it once refused, the file is still read: it is read a
/// line at a time and only the day's records are kept.
#[test]
fn a_records_file_past_64_mib_is_read() {
    let d = dir();
    let path = d.join("big.jsonl");
    let one = counted("2026-10-17T13:00:00Z", "alpha", "main", "gpt", 1, 1, None);
    let lines = (65 * 1024 * 1024) / (one.len() + 1) + 1;
    std::fs::write(&path, format!("{one}\n").repeat(lines)).unwrap();
    let t = usage::read(&path, now()).unwrap();
    assert_eq!(t.hour_totals[0].requests, lines as u64);
}

/// Today's records can be in files the gateway rotated today, and in none it
/// rotated before.
#[test]
fn the_files_rotated_today_are_read_too() {
    let d = dir();
    let path = d.join("records.jsonl");
    let one =
        |caller: &str| counted("2026-10-17T13:00:00Z", caller, "main", "gpt", 1, 1, None) + "\n";
    std::fs::write(d.join("records-20261016T235959.000Z.jsonl"), one("old")).unwrap();
    std::fs::write(d.join("records-20261017T010000.000Z.jsonl"), one("alpha")).unwrap();
    std::fs::write(d.join("records-20261017T020000.000Z.jsonl"), one("alpha")).unwrap();
    std::fs::write(&path, one("alpha")).unwrap();
    let t = usage::read(&path, now()).unwrap();
    let alpha = t.day_totals.iter().find(|g| g.factory == "alpha").unwrap();
    assert_eq!(alpha.requests, 3);
    assert!(
        !t.day_totals.iter().any(|g| g.factory == "old"),
        "a file rotated yesterday is not read"
    );
}

#[test]
fn the_json_carries_the_same_totals_as_the_text() {
    let t = usage::totals(&records(), now());
    let v: Value = serde_json::to_value(&t).unwrap();
    assert_eq!(v["day"], "2026-10-17");
    assert_eq!(v["hour"], "2026-10-17T13");
    assert_eq!(v["unreadable"], 1);
    assert_eq!(v["day_totals"][0]["factory"], "alpha");
    assert_eq!(v["day_totals"][0]["model"], "gpt");
    assert_eq!(v["day_totals"][0]["unknown"], 1);
    assert_eq!(v["hour_totals"][1]["pool"], "slow");
    assert_eq!(v["hour_totals"][1]["model"], "-");
}

/// The `status --json --records` shape: the snapshot as the loop wrote it,
/// with these totals beside it as `usage`.
#[test]
fn the_json_adds_usage_beside_the_snapshot() {
    let snap = snapshot();
    let plain: Value = serde_json::to_value(&snap).unwrap();

    let t = usage::totals(&records(), now());
    let merged = t.merged_with(&snap);

    assert_eq!(
        merged["at"], plain["at"],
        "the snapshot as the loop wrote it"
    );
    assert_eq!(merged["pools"], plain["pools"]);
    assert_eq!(merged["usage"], serde_json::to_value(&t).unwrap());
    assert_eq!(
        merged["usage"]["hour_totals"][0]["requests"], 4,
        "the same totals the text shows"
    );
}

/// The block of totals sits under the pools of its own, with the name column
/// of the factories above it.
#[test]
fn the_totals_are_rendered_below_the_snapshot() {
    let snap = snapshot();
    let t = usage::totals(&records(), now());

    let without = industry_loop::status::render(
        &industry_loop::status::View::new(snap.clone(), Vec::new()),
        T + 5,
        None,
    );
    let with = industry_loop::status::render(
        &industry_loop::status::View::new(snap.clone(), Vec::new()),
        T + 5,
        Some(&t),
    );
    assert_eq!(
        with,
        format!("{without}\n\n{}", usage::render(&t, 5)),
        "the snapshot, one blank line, then the totals"
    );
}

/// The snapshot of a pool with two factories, so the name column has a width
/// to be.
const T: i64 = 1_763_000_000;

#[test]
fn a_held_factory_shows_its_note_under_its_line() {
    let mut snap = snapshot();
    snap.set_holds(|name| {
        (name == "beta").then(|| wire::hold::Hold {
            since: "2026-11-01T10:00:00Z".to_owned(),
            by: "tehas".to_owned(),
            reason: Some("down for the move".to_owned()),
            stopped: true,
        })
    });
    let shown = industry_loop::status::render(
        &industry_loop::status::View::new(snap.clone(), Vec::new()),
        T + 5,
        None,
    );
    let lines: Vec<&str> = shown.lines().collect();
    let beta = lines.iter().position(|l| l.contains("beta")).unwrap();
    assert_eq!(
        lines[beta + 1].trim(),
        "held: stopped since 2026-11-01T10:00:00Z by tehas: down for the move"
    );
    assert_eq!(shown.matches("held:").count(), 1, "{shown}");
}

#[test]
fn a_snapshot_from_before_the_note_still_reads() {
    let mut v = serde_json::to_value(snapshot()).unwrap();
    v["pools"][0]["factories"][0]
        .as_object_mut()
        .unwrap()
        .remove("hold");
    let back: industry_loop::status::Snapshot = serde_json::from_value(v).unwrap();
    assert_eq!(back.pools[0].factories[0].hold, None);
}

fn snapshot() -> industry_loop::status::Snapshot {
    industry_loop::status::Snapshot {
        at: T,
        pools: vec![industry_loop::status::Pool {
            name: "main".to_owned(),
            ceiling: 4,
            max_wait: 86400,
            factories: vec![factory("alpha"), factory("beta")],
        }],
        liveness: Vec::new(),
        alerts: Vec::new(),
        features: Vec::new(),
        lines: Vec::new(),
        disk: None,
        events: Vec::new(),
    }
}

fn factory(name: &str) -> industry_loop::status::Factory {
    industry_loop::status::Factory {
        name: name.to_owned(),
        priority: "high".to_owned(),
        tag: "v0.9.0".to_owned(),
        installed: Some("v0.9.0".to_owned()),
        running: 0,
        cycles: Some(1),
        plan: Some(true),
        why: Some("given".to_owned()),
        held: 0,
        passed_over: false,
        waiting: Some(1),
        stuck: false,
        stuck_for: 0,
        blockers: Vec::new(),
        problem: None,
        limit_at: Some(T),
        hold: None,
        analytics: None,
        versions: None,
        alerts: Vec::new(),
        refreshes: Default::default(),
    }
}

/// `records` without the line that does not read, which a budget refuses.
fn readable_records() -> String {
    records().replace("not JSON at all\n", "")
}

/// The token budgets (spec, "Limits, later"): what one factory or one pool
/// has spent, read the same way the day's totals are, over the span its
/// budget names.
#[test]
fn a_factory_s_spent_tokens_are_input_and_output_of_its_day() {
    let text = readable_records();
    // alpha: 100+20, 5+5 and 1+1 of the day, and one request whose usage
    // did not read; the cached 40 is part of input, not added again, and
    // the hour before the hour still counts for the day.
    assert_eq!(
        spent_in(&text, "alpha", "2026-10-17", false),
        132 + usage::UNKNOWN_REQUEST_TOKENS,
        "input plus output, not cached"
    );
    assert_eq!(
        spent_in(&text, "beta", "2026-10-17", false),
        10,
        "its other day is not this one's"
    );
}

#[test]
fn a_pool_s_spent_tokens_are_every_request_of_its_pool() {
    let text = readable_records();
    // Both factories are of a pool named here, so the pool's total is the
    // two of them together: a record's `pool` is what the settings name.
    assert_eq!(
        spent_in(&text, "main", "2026-10-17", true),
        132 + usage::UNKNOWN_REQUEST_TOKENS,
        "alpha's requests, all of them of pool main"
    );
    assert_eq!(
        spent_in(&text, "slow", "2026-10-17", true),
        10,
        "beta's of pool slow"
    );
}

#[test]
fn a_name_only_the_records_carry_spends_nothing() {
    let text = readable_records();
    assert_eq!(spent_in(&text, "other", "2026-10-17", false), 0);
    assert_eq!(spent_in(&text, "", "2026-10-17", true), 0);
}

/// A factory's name and a pool's name are checked by the same grammar and
/// nothing compares the two, so `factories/other/` and `[pool.other]` can
/// stand in one mesh. The kind asked for is what decides whose budget a
/// record spends.
#[test]
fn a_name_that_is_a_factory_and_a_pool_spends_only_the_budget_asked_for() {
    // One record: `other` is the caller and `other` is also its pool, the
    // shape a mesh with both names can produce.
    let one = counted(
        "2026-10-17T13:05:00Z",
        "other",
        "other",
        "gpt",
        700,
        0,
        None,
    );
    assert_eq!(
        spent_in(&one, "other", "2026-10-17", false),
        700,
        "the factory's own budget"
    );
    assert_eq!(
        spent_in(&one, "other", "2026-10-17", true),
        700,
        "and the pool's, when it really is both"
    );
    // The records of a factory that merely spends in a pool of that name do
    // not answer to the factory's budget, nor the other way about.
    let in_pool = counted("2026-10-17T13:05:00Z", "a", "other", "gpt", 700, 0, None);
    assert_eq!(
        spent_in(&in_pool, "other", "2026-10-17", false),
        0,
        "a factory named other spends nothing of a request it did not make"
    );
    let of_factory = counted("2026-10-17T13:05:00Z", "other", "main", "gpt", 700, 0, None);
    assert_eq!(
        spent_in(&of_factory, "other", "2026-10-17", true),
        0,
        "and a pool named other spends nothing of a request outside it"
    );
}

/// The gateway buckets its totals on `ended`, the moment the answer ended,
/// and so does the budget: a long answer that began before midnight is
/// charged to the day it was spent, which is the day `industry status` and
/// `usage --json` show it under.
#[test]
fn a_long_answer_is_charged_to_the_day_its_answer_ended() {
    let crossed = serde_json::to_string(&Record {
        time: DateTime::parse_from_rfc3339("2026-10-17T23:59:00Z")
            .unwrap()
            .with_timezone(&Utc),
        ended: Some(
            DateTime::parse_from_rfc3339("2026-10-18T01:00:00Z")
                .unwrap()
                .with_timezone(&Utc),
        ),
        caller: "alpha".to_owned(),
        project: None,
        issue: None,
        pool: "main".to_owned(),
        model: Some("gpt".to_owned()),
        status: 200,
        stream: true,
        tokens: Tokens::Counted(Usage {
            input: 4_000_000,
            output: 0,
            cached: None,
        }),
    })
    .unwrap();
    assert_eq!(
        spent_in(&crossed, "alpha", "2026-10-17", false),
        0,
        "not the day its headers arrived"
    );
    assert_eq!(
        spent_in(&crossed, "alpha", "2026-10-18", false),
        4_000_000,
        "the day its answer ended, as the totals name it"
    );
    // And across a month the same way: the budget the day before a month
    // end does not swallow the first hours of the next one.
    assert_eq!(spent_in(&crossed, "alpha", "2026-10", false), 4_000_000);
    let last = serde_json::to_string(&Record {
        time: DateTime::parse_from_rfc3339("2026-09-30T23:59:00Z")
            .unwrap()
            .with_timezone(&Utc),
        ended: Some(
            DateTime::parse_from_rfc3339("2026-10-01T00:30:00Z")
                .unwrap()
                .with_timezone(&Utc),
        ),
        caller: "alpha".to_owned(),
        project: None,
        issue: None,
        pool: "main".to_owned(),
        model: None,
        status: 200,
        stream: true,
        tokens: Tokens::Counted(Usage {
            input: 10,
            output: 5,
            cached: None,
        }),
    })
    .unwrap();
    assert_eq!(spent_in(&last, "alpha", "2026-09", false), 0);
    assert_eq!(
        spent_in(&last, "alpha", "2026-10", false),
        15,
        "October's, not September's"
    );
}

#[test]
fn a_model_that_looks_like_a_factory_does_not_spend_its_budget() {
    // The name is read out of the record, not searched for in the line.
    let named = counted(
        "2026-10-17T13:05:00Z",
        "someone",
        "pool",
        "alpha",
        900,
        900,
        None,
    );
    assert_eq!(
        spent_in(&named, "alpha", "2026-10-17", false),
        0,
        "the model is not the caller"
    );
    assert_eq!(
        spent_in(&named, "pool", "2026-10-17", true),
        1800,
        "the pool is"
    );
}

#[test]
fn the_month_is_a_span_too() {
    let text = readable_records();
    // The month is the day rows of the calendar month, so the record of the
    // day before the 17th counts as well, and the one of the 16th does not.
    let month = format!(
        "{}\n",
        counted("2026-10-01T09:00:00Z", "alpha", "main", "gpt", 6, 6, None)
    );
    let text = format!("{text}{month}");
    assert_eq!(
        spent_in(&text, "alpha", "2026-10", false),
        144 + usage::UNKNOWN_REQUEST_TOKENS
    );
    assert_eq!(spent_in(&text, "alpha", "2026-09", false), 0);
    assert_eq!(usage::month(&now()), "2026-10");
}

/// A request whose usage did not read is not free: it counts against a
/// budget at `UNKNOWN_REQUEST_TOKENS`, as a factory and as a pool, and the
/// read says how many there were (#1170).
#[test]
fn a_request_whose_usage_did_not_read_costs_a_budget() {
    let text = line(
        "2026-10-17T13:06:00Z",
        "alpha",
        "main",
        Some("gpt"),
        200,
        UNKNOWN,
    );
    let floor = usage::UNKNOWN_REQUEST_TOKENS;
    assert!(floor > 0);
    assert_eq!(spent_in(&text, "alpha", "2026-10-17", false), floor);
    assert_eq!(spent_in(&text, "main", "2026-10-17", true), floor);
    let counted = counted(
        "2026-10-17T13:06:00Z",
        "alpha",
        "main",
        "gpt",
        3,
        4,
        Some(9),
    );
    let both = format!("{text}\n{counted}");
    assert_eq!(spent_in(&both, "alpha", "2026-10-17", false), floor + 7);

    let d = dir();
    let records = d.join("records.jsonl");
    std::fs::write(&records, format!("{both}\n")).unwrap();
    let spent = usage_db::spending(&records, now(), &mut Vec::new()).unwrap();
    assert_eq!(spent.unknown("alpha", false, "2026-10-17"), 1);
    assert_eq!(spent.unknown("alpha", false, "2026-10-16"), 0);
}

/// Cached tokens are part of input as the server counts it, so a budget
/// counts them once, in input, and never adds them again.
#[test]
fn cached_tokens_count_once_as_part_of_input() {
    let counted = counted(
        "2026-10-17T13:06:00Z",
        "alpha",
        "main",
        "gpt",
        30,
        4,
        Some(20),
    );
    assert_eq!(spent_in(&counted, "alpha", "2026-10-17", false), 34);
}

/// `live.json` beside the records says whether they hold every request the
/// gateway answered: a writer that is failing, or a file gone stale, is
/// doubt, and the budgets hold on it (#1257).
#[test]
fn live_json_says_whether_the_records_can_be_trusted() {
    let path = std::path::Path::new("/state/gateway/live.json");
    let at = |when: DateTime<Utc>, records: &str| {
        format!(
            "{{\"at\":\"{}\",\"in_flight\":[]{records}}}",
            when.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        )
    };
    let now = now();
    let month = Utc.with_ymd_and_hms(2026, 10, 1, 0, 0, 0).unwrap();
    assert_eq!(
        usage::records_trusted(None, path, Some(&[]), &mut Vec::new(), month, now),
        Ok(())
    );
    let older = at(now, "");
    assert_eq!(
        usage::records_trusted(Some(&older), path, Some(&[]), &mut Vec::new(), month, now),
        Ok(())
    );
    let fine = at(now, r#","records":{"lost":0}"#);
    assert_eq!(
        usage::records_trusted(Some(&fine), path, Some(&[]), &mut Vec::new(), month, now),
        Ok(())
    );

    let failing = at(
        now,
        r#","records":{"failing":"cannot write x: No space left on device","since":"2026-10-17T12:00:00Z","lost":7}"#,
    );
    let e = usage::records_trusted(Some(&failing), path, Some(&[]), &mut Vec::new(), month, now)
        .unwrap_err();
    assert!(
        e.contains("since 2026-10-17T12:00:00Z") && e.contains("7 lost"),
        "{e}"
    );

    let stale = at(
        now - chrono::TimeDelta::seconds(31),
        r#","records":{"lost":0}"#,
    );
    let e = usage::records_trusted(Some(&stale), path, Some(&[]), &mut Vec::new(), month, now)
        .unwrap_err();
    assert!(e.contains("31 s old"), "{e}");
    let ahead = at(now + chrono::TimeDelta::seconds(31), "");
    assert!(
        usage::records_trusted(Some(&ahead), path, Some(&[]), &mut Vec::new(), month, now).is_err()
    );

    let e = usage::records_trusted(Some("{"), path, Some(&[]), &mut Vec::new(), month, now)
        .unwrap_err();
    assert!(e.starts_with("/state/gateway/live.json: "), "{e}");
}

/// A gap in the records, records the gateway lost and wrote again without,
/// holds the budgets while it overlaps the period asked for, named, until a
/// person reconciles it. One wholly before the period holds nothing (#2170).
#[test]
fn a_gap_in_the_records_holds_the_period_it_overlaps() {
    let path = std::path::Path::new("/state/gateway/live.json");
    let now = now();
    let month = Utc.with_ymd_and_hms(2026, 10, 1, 0, 0, 0).unwrap();
    let live = |gaps: &str| {
        format!(
            "{{\"at\":\"{}\",\"in_flight\":[],\"records\":{{\"lost\":0,\"gaps\":[{gaps}]}}}}",
            now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        )
    };
    let within = live(r#"{"from":"2026-10-17T12:00:00Z","to":"2026-10-17T12:20:00Z","lost":7}"#);
    assert_eq!(
        usage::records_trusted(Some(&within), path, Some(&[]), &mut Vec::new(), month, now),
        Err(
            "records lost from 2026-10-17T12:00:00Z to 2026-10-17T12:20:00Z (7): \
             the budget is held until the gap is reconciled"
                .to_owned()
        )
    );
    let across = live(r#"{"from":"2026-09-30T23:00:00Z","to":"2026-10-01T01:00:00Z","lost":2}"#);
    let e = usage::records_trusted(Some(&across), path, Some(&[]), &mut Vec::new(), month, now)
        .unwrap_err();
    assert!(e.contains("from 2026-09-30T23:00:00Z"), "{e}");
    let before = live(r#"{"from":"2026-09-20T10:00:00Z","to":"2026-09-20T11:00:00Z","lost":9}"#);
    assert_eq!(
        usage::records_trusted(Some(&before), path, Some(&[]), &mut Vec::new(), month, now),
        Ok(())
    );
}

/// A reconciled gap counts the tokens a person named in the spend of the
/// month it overlaps, on the day it began or the month's first, against
/// every factory and pool: a lost record names no one. A gap of an earlier
/// month counts nothing in this one (#2170).
#[test]
fn a_reconciled_gap_counts_its_tokens_in_the_spend() {
    let d = dir();
    let records = d.join("records.jsonl");
    let alpha = counted("2026-10-17T13:06:00Z", "alpha", "main", "gpt", 3, 4, None);
    std::fs::write(&records, format!("{alpha}\n")).unwrap();
    std::fs::write(
        d.join("gaps.jsonl"),
        "{\"event\":\"opened\",\"from\":\"2026-09-20T10:00:00Z\",\"lost\":1}\n\
         {\"event\":\"closed\",\"from\":\"2026-09-20T10:00:00Z\",\"to\":\"2026-09-20T11:00:00Z\",\"lost\":9}\n\
         {\"event\":\"opened\",\"from\":\"2026-10-17T12:00:00Z\",\"lost\":1}\n\
         {\"event\":\"closed\",\"from\":\"2026-10-17T12:00:00Z\",\"to\":\"2026-10-17T12:20:00Z\",\"lost\":7}\n",
    )
    .unwrap();
    // The lock file, as the gateway makes it when it starts.
    gateway::records::prepare_gaps(&records).unwrap();
    let at = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
    for (from, tokens) in [
        ("2026-09-20T10:00:00Z", 900),
        ("2026-10-17T12:00:00Z", 5_000),
    ] {
        gateway::records::reconcile(&records, at(from), tokens, "ann", now(), &[], None).unwrap();
    }
    let spent = usage_db::spending(&records, now(), &mut Vec::new()).unwrap();
    assert_eq!(spent.of("alpha", false, "2026-10"), 7 + 5_000);
    assert_eq!(spent.of("alpha", false, "2026-10-17"), 7 + 5_000);
    assert_eq!(spent.of("beta", false, "2026-10"), 5_000);
    assert_eq!(spent.of("main", true, "2026-10"), 7 + 5_000);
    assert_eq!(spent.of("alpha", false, "2026-10-16"), 0);
}

/// The loop reads the gaps waiting to be reconciled from `gaps.jsonl`
/// itself, not only from `live.json`: with no `live.json`, a gap in the
/// file still holds, and a gaps file that does not read holds as a gap
/// would. A gap closed with nothing lost, its held records all written,
/// holds nothing (#2170).
#[test]
fn the_gaps_file_holds_the_budgets_with_no_live_json() {
    let d = dir();
    let records = d.join("records.jsonl");
    let alpha = counted("2026-10-17T13:06:00Z", "alpha", "main", "gpt", 3, 4, None);
    std::fs::write(&records, format!("{alpha}\n")).unwrap();
    let gaps = d.join("gaps.jsonl");
    let spent = |text: &str| {
        std::fs::write(&gaps, text).unwrap();
        gateway::records::prepare_gaps(&records).unwrap();
        usage_db::spending(&records, now(), &mut Vec::new())
    };

    let closed = "{\"event\":\"opened\",\"from\":\"2026-10-17T12:00:00Z\",\"lost\":0}\n\
                  {\"event\":\"closed\",\"from\":\"2026-10-17T12:00:00Z\",\"to\":\"2026-10-17T12:20:00Z\",\"lost\":7}\n";
    let Err(e) = spent(closed) else {
        panic!("a closed gap holds")
    };
    assert!(
        e.contains("records lost from 2026-10-17T12:00:00Z to 2026-10-17T12:20:00Z (7)"),
        "{e}"
    );

    let open = "{\"event\":\"opened\",\"from\":\"2026-10-17T12:00:00Z\",\"lost\":0}\n";
    let Err(e) = spent(open) else {
        panic!("an open gap holds")
    };
    assert!(e.contains("records lost from 2026-10-17T12:00:00Z"), "{e}");

    let Err(e) = spent("not a line of gaps\n") else {
        panic!("a gaps file that does not read holds")
    };
    assert!(e.contains("gaps.jsonl"), "{e}");

    let written = "{\"event\":\"opened\",\"from\":\"2026-10-17T12:00:00Z\",\"lost\":0}\n\
                   {\"event\":\"closed\",\"from\":\"2026-10-17T12:00:00Z\",\"to\":\"2026-10-17T12:20:00Z\",\"lost\":0}\n";
    let s = spent(written).expect("held records written in full hold nothing");
    assert_eq!(s.of("alpha", false, "2026-10"), 7);
}

/// What `name` spent in `at`, by the day rows of a `usage.db` made from
/// `text` as the records file. Every day is read, not only this month's.
fn spent_in(text: &str, name: &str, at: &str, as_pool: bool) -> u64 {
    let d = dir();
    let records = d.join("records.jsonl");
    // The gateway ends every line; one that is not ended yet waits.
    let ended = if text.ends_with('\n') { "" } else { "\n" };
    std::fs::write(&records, format!("{text}{ended}")).unwrap();
    let mut store = usage_db::Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&records, usage_db::MAX_READ_BYTES, now())
        .unwrap();
    store.spent_since("").unwrap().of(name, as_pool, at)
}

/// A total that may be short is no total: the loop must hold what has a budget.
#[test]
fn a_line_that_does_not_parse_is_an_error_not_a_short_total() {
    let d = dir();
    let records = d.join("records.jsonl");
    std::fs::write(&records, "{\"not\": \"a record\"}\n").unwrap();
    let e = usage_db::spending(&records, now(), &mut Vec::new()).unwrap_err();
    assert!(e.starts_with("byte 0: "), "{e}");
}

/// A line with no newline yet is the gateway's append in flight, not a fault.
#[test]
fn a_torn_last_line_is_an_append_in_flight() {
    let whole = counted("2026-10-17T13:06:00Z", "alpha", "main", "gpt", 3, 4, None);
    let d = dir();
    let records = d.join("records.jsonl");
    std::fs::write(&records, format!("{whole}\n{{\"time\": \"2026-10")).unwrap();
    let spent = usage_db::spending(&records, now(), &mut Vec::new()).unwrap();
    assert_eq!(spent.of("alpha", false, "2026-10-17"), 7);
}

/// The spent read of a file on disk: this month's, from `usage.db`, and a
/// file that cannot be read is said, not a total of zero.
#[test]
fn the_spent_read_of_a_file_says_what_did_not_read() {
    let d = dir();
    let path = d.join("records.jsonl");
    std::fs::write(&path, readable_records()).unwrap();
    assert_eq!(
        usage_db::spending(&path, now(), &mut Vec::new())
            .unwrap()
            .of("alpha", false, "2026-10-17"),
        132 + usage::UNKNOWN_REQUEST_TOKENS
    );

    let missing = d.join("nope.jsonl");
    let e = usage_db::spending(&missing, now(), &mut Vec::new()).unwrap_err();
    assert!(e.contains("nope.jsonl"), "{e}");

    // A directory reads as nothing at all, which would be a budget that
    // never spends: it is said instead.
    let e = usage_db::spending(d.path(), now(), &mut Vec::new()).unwrap_err();
    assert!(e.contains("not a file"), "{e}");
}

/// Past the 64 MiB the whole file was once read under, the budgets still
/// read: the database reads in pieces and only what is new.
#[test]
fn a_records_file_past_64_mib_still_gives_the_budgets() {
    let d = dir();
    let path = d.join("records.jsonl");
    let one = counted("2026-10-17T13:06:00Z", "alpha", "main", "gpt", 3, 4, None) + "\n";
    let lines = (70 * 1024 * 1024) / one.len() + 1;
    std::fs::write(&path, one.repeat(lines)).unwrap();
    assert!(std::fs::metadata(&path).unwrap().len() > 64 * 1024 * 1024);
    let spent = usage_db::spending(&path, now(), &mut Vec::new()).unwrap();
    assert_eq!(spent.of("alpha", false, "2026-10-17"), 7 * lines as u64);
}

/// Only this month: a budget is a day or a month of the loop's clock.
#[test]
fn the_spent_read_is_this_month_s() {
    let d = dir();
    let path = d.join("records.jsonl");
    let sept = counted("2026-09-30T13:06:00Z", "alpha", "main", "gpt", 3, 4, None);
    let oct = counted("2026-10-17T13:06:00Z", "alpha", "main", "gpt", 30, 40, None);
    std::fs::write(&path, format!("{sept}\n{oct}\n")).unwrap();
    let spent = usage_db::spending(&path, now(), &mut Vec::new()).unwrap();
    assert_eq!(spent.of("alpha", false, "2026-10"), 70);
    assert_eq!(spent.of("alpha", false, "2026-09"), 0);
}

/// A row of the totals: what one factory used of one model in one pool.
fn group(
    at: &str,
    factory: &str,
    pool: &str,
    model: &str,
    used: (u64, u64, u64, u64, u64),
) -> usage::Group {
    let (requests, unknown, input, output, cached) = used;
    usage::Group {
        at: at.to_owned(),
        factory: factory.to_owned(),
        person: "-".to_owned(),
        issue: None,
        pool: pool.to_owned(),
        model: model.to_owned(),
        requests,
        unknown,
        input,
        output,
        cached,
        timed: 0,
        rate_sum: 0,
    }
}

fn dir() -> TestDir {
    TestDir::new("industry-usage")
}

/// A person's local work counts against no budget, so a laptop cannot stop
/// the factory's cycles (spec `2026-11-02-developer-callers.md`, "Budgets").
#[test]
fn a_persons_tokens_count_against_neither_the_factory_nor_the_pool() {
    let own = counted("2026-10-17T13:06:00Z", "alpha", "main", "gpt", 3, 4, None);
    let theirs = own.replacen(
        "\"caller\":\"alpha\"",
        "\"caller\":\"alice\",\"project\":\"alpha\"",
        1,
    );
    assert_ne!(own, theirs);
    let text = format!("{own}\n{theirs}\n");
    assert_eq!(spent_in(&text, "alpha", "2026-10-17", false), 7);
    assert_eq!(spent_in(&text, "main", "2026-10-17", true), 7);
    assert_eq!(spent_in(&text, "alice", "2026-10-17", false), 0);
}

/// A gap a stop left open names what is true of it: those held when the
/// gateway stopped, and the records counted lost only when there were any
/// (#2170).
#[test]
fn a_gap_a_stop_left_open_names_only_what_is_known() {
    let path = std::path::Path::new("/state/gateway/live.json");
    let month = Utc.with_ymd_and_hms(2026, 10, 1, 0, 0, 0).unwrap();
    let gap = |lost: u64| gateway::records::Gap {
        from: "2026-10-17T12:00:00Z".to_owned(),
        to: Some("2026-10-17T12:20:00Z".to_owned()),
        lost,
        stopped: true,
    };
    assert_eq!(
        usage::records_trusted(
            None,
            path,
            Some(&[(gap(0), None)]),
            &mut Vec::new(),
            month,
            now()
        ),
        Err(
            "records lost from 2026-10-17T12:00:00Z to 2026-10-17T12:20:00Z \
             (those held when the gateway stopped): \
             the budget is held until the gap is reconciled"
                .to_owned()
        )
    );
    assert_eq!(
        usage::records_trusted(
            None,
            path,
            Some(&[(gap(3), None)]),
            &mut Vec::new(),
            month,
            now()
        ),
        Err(
            "records lost from 2026-10-17T12:00:00Z to 2026-10-17T12:20:00Z \
             (3 and those held when the gateway stopped): \
             the budget is held until the gap is reconciled"
                .to_owned()
        )
    );
}

/// A gaps file whose lock another holds past the bound holds the budgets,
/// as one that does not read: the loop never waits on it without end
/// (#2170).
#[test]
fn a_gaps_file_locked_past_the_bound_holds_the_budgets() {
    let d = dir();
    let records = d.join("records.jsonl");
    let alpha = counted("2026-10-17T13:06:00Z", "alpha", "main", "gpt", 3, 4, None);
    std::fs::write(&records, format!("{alpha}\n")).unwrap();
    std::fs::write(d.join("gaps.jsonl"), "").unwrap();
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(d.join("gaps.jsonl.lock"))
        .unwrap();
    lock.lock().unwrap();
    let start = std::time::Instant::now();
    let Err(e) = usage_db::spending(&records, now(), &mut Vec::new()) else {
        panic!("a locked gaps file holds")
    };
    assert!(e.contains("lock"), "{e}");
    assert!(start.elapsed() < std::time::Duration::from_secs(10));
}
