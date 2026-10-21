//! `industry status --records`: the gateway's records read and totalled for
//! the day and the hour, with the requests whose usage could not be read
//! kept apart from those that used no tokens.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use chrono::{DateTime, TimeZone, Utc};
use industry::usage;
use serde_json::Value;

/// A moment in the hour the records below are stamped in.
fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 10, 17, 13, 30, 0).unwrap()
}

/// The tokens of a record whose usage the gateway could not read, or had
/// nothing to count.
const UNKNOWN: &str = r#""usage":"unknown""#;
const NONE: &str = r#""usage":"none""#;

/// One line of the gateway's records file, as the gateway writes it.
fn line(
    time: &str,
    caller: &str,
    pool: &str,
    model: Option<&str>,
    status: u16,
    tokens: &str,
) -> String {
    let model = match model {
        Some(m) => format!("\"model\":\"{m}\","),
        None => String::new(),
    };
    let mut line = format!(
        "{{\"time\":\"{time}\",\"caller\":\"{caller}\",\"pool\":\"{pool}\",{model}\"status\":{status},\"stream\":false,{tokens}"
    );
    line.push('}');
    line
}

/// Counted, unknown (an answer that should have said and did not) and none
/// (a busy answer), for two factories in two pools, in the hour of `now()`
/// and in an earlier one of the same day.
fn records() -> String {
    let counted = |time: &str, caller: &str, pool: &str, model: &str, i: u64, o: u64| {
        let cached = if i == 100 { ",\"cached\":40" } else { "" };
        line(
            time,
            caller,
            pool,
            Some(model),
            200,
            &format!("\"usage\":\"counted\",\"input\":{i},\"output\":{o}{cached}"),
        )
    };
    let mut lines = vec![
        counted("2026-10-17T13:05:00Z", "alpha", "main", "gpt", 100, 20),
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
        counted("2026-10-17T13:08:00Z", "beta", "slow", "", 7, 3),
        // The same day, an hour before: counts for the day, not the hour.
        counted("2026-10-17T09:00:00Z", "alpha", "main", "gpt", 1, 1),
        // Another day: counts for neither span.
        counted("2026-10-16T13:00:00Z", "beta", "slow", "gpt", 9, 9),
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

    // The gateway appends one line at a time, so the file can end without a
    // newline and a cut-off write leaves a line that does not parse.
    let text = format!("{}\nxxx", records());
    assert_eq!(usage::totals(&text, now()).unreadable, 2);
}

#[test]
fn a_day_with_no_records_says_so_rather_than_nothing() {
    let text = line(
        "2026-10-16T23:00:00Z",
        "alpha",
        "main",
        Some("gpt"),
        200,
        r#""usage":"counted","input":1,"output":1"#,
    );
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
         1 record line did not read"
    );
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
    let name = d.file_name().unwrap().to_str().unwrap().to_owned();
    let not_a_file = usage::read(&d, now()).unwrap_err();
    assert!(not_a_file.contains(&name), "{not_a_file}");
    assert!(not_a_file.contains("directory"), "{not_a_file}");
    let _ = std::fs::remove_dir_all(&d);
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
        pool: pool.to_owned(),
        model: model.to_owned(),
        requests,
        unknown,
        input,
        output,
        cached,
    }
}

fn dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "industry-usage-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
