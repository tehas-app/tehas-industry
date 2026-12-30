//! Whatever bytes come, a reader gets a value or an error that is safe to
//! print.

use factory_read::{Body, Refusal, Unread};
use serde_json::{Value, json};

use crate::samples::{MOST, answer, candidates};

/// Reads `bytes` as every answer there is, and gives the errors' texts.
fn read_all(bytes: &[u8]) -> Vec<String> {
    let refusal = Refusal::read(503, bytes, MOST).to_string();
    let body = match Body::new(bytes, MOST) {
        Ok(body) => body,
        Err(e) => return vec![refusal, e.to_string()],
    };
    // What a caller asks of a good answer has errors of its own.
    let mut inner = Vec::new();
    let status = body.status().map(|s| {
        let _ = (s.building(), s.nothing_stops_a_start());
        if let Some(a) = s.answer() {
            inner.extend([a.status().err(), a.lines().err()]);
            let _ = (a.repo(), a.cycle_issues(), a.overview(), a.to_string());
            let _ = a.issue_lines(7).count();
        }
    });
    let lines = body.run_lines().map(|page| {
        let ended = |run| factory_api::mcp::session_ended(run).err();
        inner.extend(page.runs.sessions.iter().map(ended));
    });
    let errors = [
        status.err(),
        body.events().map(|e| drop(e.events.cursor())).err(),
        body.decisions().map(|d| drop(d.newest())).err(),
        body.runs().err(),
        lines.err(),
        body.run().err(),
        body.log().err(),
        body.line().err(),
        body.cert_show().err(),
        body.cert_made().err(),
        body.cert_switched().err(),
        body.key_made().err(),
        body.key_list().err(),
        body.keys_removed().err(),
    ];
    let errors = errors.into_iter().flatten().map(|e| e.to_string());
    errors
        .chain(inner.into_iter().flatten())
        .chain([refusal])
        .collect()
}

fn holds(bytes: &[u8]) {
    for text in read_all(bytes) {
        assert!(
            text.len() < 400 && text.bytes().all(|b| matches!(b, b' '..=b'~')),
            "{text:?}"
        );
    }
}

#[test]
fn an_answer_is_an_object_of_api_1_within_the_bound() {
    let good = br#" {"api": 1, "text": "x"}"#;
    assert!(Body::new(good, good.len()).is_ok());
    assert_eq!(
        Body::new(good, good.len() - 1).err(),
        Some(Unread::TooLarge {
            bytes: good.len(),
            most: good.len() - 1
        })
    );
    for bad in [
        "",
        "null",
        "1",
        "[1]",
        "{}",
        r#"{"api": 2}"#,
        r#"{"api": 0}"#,
        r#"{"api": "1"}"#,
        r#"{"api": 1.0}"#,
        r#"{"api": null}"#,
        r#"{"api": 1, "api": 1}"#,
        r#"{"api": 1} {"api": 1}"#,
        r#"{"api": 1"#,
        "<html></html>",
    ] {
        let read = Body::new(bad.as_bytes(), MOST).err();
        assert_eq!(read, Some(Unread::NotOurs), "{bad}");
    }
}

#[test]
fn deep_answers_and_huge_numbers_do_not_end_the_reader() {
    for field in [
        "cycles", "events", "runs", "run", "text", "current", "later",
    ] {
        for (open, close) in [("[", "]"), (r#"{"a":"#, "}")] {
            for depth in [100, 127, 128, 200_000] {
                let deep = format!("{}1{}", open.repeat(depth), close.repeat(depth));
                holds(format!(r#"{{"api":1,"{field}":{deep}}}"#).as_bytes());
                holds(format!(r#"{{"api":1,"{field}":{}"#, open.repeat(depth)).as_bytes());
            }
        }
        for number in ["1e400", "-1", "18446744073709551616", "1e19", "0.1", "-0"] {
            holds(format!(r#"{{"api":1,"{field}":{number}}}"#).as_bytes());
        }
    }
}

/// Every field of every sample, given a value of each wrong kind.
#[test]
fn a_wrong_kind_in_any_field_is_a_value_or_an_error() {
    let wrong = [
        json!(null),
        json!(true),
        json!(-1),
        json!(u64::MAX),
        json!(1e300),
        json!("\u{1b}[2J\u{0}\u{9b}\u{202e}\né"),
        json!("x".repeat(5000)),
        json!([]),
        json!([[1]]),
        json!({}),
        json!({"issue": "7"}),
    ];
    for sample in candidates().into_values() {
        let mut places = Vec::new();
        pointers(&sample["answer"], String::new(), &mut places);
        for place in places {
            for bad in &wrong {
                let mut answer = sample["answer"].clone();
                *answer.pointer_mut(&place).unwrap() = bad.clone();
                holds(answer.to_string().as_bytes());
            }
        }
    }
}

fn pointers(value: &Value, at: String, places: &mut Vec<String>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                pointers(value, format!("{at}/{name}"), places);
            }
        }
        Value::Array(items) => {
            for (i, value) in items.iter().enumerate() {
                pointers(value, format!("{at}/{i}"), places);
            }
        }
        _ => {}
    }
    if !at.is_empty() {
        places.push(at);
    }
}

/// Samples with bytes changed, cut and doubled, by a fixed row of numbers.
#[test]
fn a_damaged_answer_is_a_value_or_an_error() {
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut below = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state % n as u64).unwrap()
    };
    let signs = b"{}[]\",:0919eE+-.\\u\x00\x1b\xff\xc3 ntf";
    for sample in candidates().into_values() {
        let whole = sample["answer"].to_string().into_bytes();
        for _ in 0..200 {
            let mut bytes = whole.clone();
            for _ in 0..=below(3) {
                let at = below(bytes.len());
                match below(3) {
                    0 => bytes[at] = signs[below(signs.len())],
                    1 => bytes.insert(at, signs[below(signs.len())]),
                    _ => bytes.truncate(at.max(1)),
                }
            }
            holds(&bytes);
        }
    }
}

/// A text's control signs are the printer's to take out: they are kept, so
/// a reader sees what the factory gave.
#[test]
fn a_texts_control_signs_come_as_given() {
    let text = "a\u{1b}[2J\u{202e}b\u{0}";
    let part = json!({"api": 1, "id": "work-1-2", "file": "console", "size": text.len(),
                      "offset": 0, "text": text});
    let bytes = part.to_string().into_bytes();
    let log = Body::new(&bytes, MOST).unwrap().log().unwrap();
    assert_eq!(log.part.text.as_deref(), Some(text));
}

/// Whether an answer reads as `route`'s.
fn reads(route: &str, answer: &Value) -> bool {
    let bytes = answer.to_string().into_bytes();
    let body = Body::new(&bytes, MOST).unwrap();
    match route {
        "status" => body.status().is_ok(),
        "events" => body.events().is_ok(),
        "decisions" => body.decisions().is_ok(),
        "runs" => {
            let read = body.runs().is_ok();
            assert_eq!(read, body.run_lines().is_ok(), "{answer}");
            read
        }
        "run" => body.run().is_ok(),
        "log" => body.log().is_ok(),
        "read-cert-show" => body.cert_show().is_ok(),
        "read-key-list" => body.key_list().is_ok(),
        "read-key-remove" => body.keys_removed().is_ok(),
        _ => panic!("{route}"),
    }
}

/// The sample of `route` that has the most fields.
fn full(route: &str) -> String {
    match route {
        "read-cert-show" | "read-key-list" => format!("{route}.sample"),
        "read-key-remove" => "read-key-remove.unreadable".to_owned(),
        _ => format!("{route}.full"),
    }
}

/// The field at `place` of a sample's answer, taken out or put to `bad`.
fn with(sample: &str, place: &str, bad: Option<&Value>) -> Value {
    let mut answer: Value = serde_json::from_slice(&answer(sample)).unwrap();
    let (parent, field) = place.rsplit_once('/').unwrap();
    let parent = answer.pointer_mut(parent).unwrap();
    match (parent, bad) {
        (Value::Array(items), Some(bad)) => items[field.parse::<usize>().unwrap()] = bad.clone(),
        (Value::Object(fields), Some(bad)) => {
            fields.insert(field.to_owned(), bad.clone());
        }
        (Value::Object(fields), None) => {
            assert!(fields.remove(field).is_some(), "{sample} has no {place}");
        }
        _ => panic!("{sample} has no {place}"),
    }
    answer
}

/// Each field a decision rests on. An answer that lacks one does not read,
/// nor does one with another kind in its place: a list for an object, an
/// object for a list, a null for nothing.
#[test]
fn a_field_that_is_needed_is_there_and_of_its_kind() {
    let kinds = [
        json!(null),
        json!(true),
        json!(-1),
        json!(1.5),
        json!(1),
        json!(""),
        json!("x"),
        json!([]),
        json!([1, "hand"]),
        json!({}),
        json!({"0": 1}),
    ];
    let of = |kind: &str, v: &Value| match kind {
        "text" => v.as_str().is_some_and(|t| !t.is_empty()),
        "flag" => v.is_boolean(),
        "count" => v.is_u64(),
        "list" => *v == json!([]),
        // No time and no object with fields of its own is among the kinds.
        "time" | "object" => false,
        _ => panic!("{kind}"),
    };
    for (route, needed) in [
        (
            "status",
            "/stale flag /queue/inLine count /queue/building count /cycles/0/issue count \
             /cycles/0/running flag",
        ),
        (
            "events",
            "/events list /events/0/kind text /next text /more flag",
        ),
        (
            "decisions",
            "/decisions list /decisions/0/time time /decisions/0/decision text \
             /decisions/0/issue count /whole flag",
        ),
        (
            "runs",
            "/runs list /runs/0/id text /runs/0/kind text /runs/0/issue count /stale flag",
        ),
        (
            "run",
            "/run object /run/id text /run/logs list /run/logs/0/file text /stale flag",
        ),
        ("read-cert-show", "/now time /state object"),
        ("read-key-list", "/keys list"),
        ("read-key-remove", "/removed list"),
    ] {
        let sample = full(route);
        let words: Vec<&str> = needed.split_whitespace().collect();
        for pair in words.chunks(2) {
            let (place, kind) = (pair[0], pair[1]);
            let lacks = with(&sample, place, None);
            assert!(!reads(route, &lacks), "{route} without {place} was read");
            for v in &kinds {
                let read = reads(route, &with(&sample, place, Some(v)));
                assert_eq!(read, of(kind, v), "{route} {place} {v}");
            }
        }
    }
}

/// Each field that may be left out: a null is no way to leave it out, and a
/// damaged one is not read as none.
#[test]
fn a_field_that_may_be_left_out_reads_when_it_is_there() {
    for (route, place, bad) in [
        ("status", "/status", json!("")),
        ("status", "/time", json!("soon")),
        ("status", "/paused", json!("no")),
        ("status", "/limit", json!([])),
        ("status", "/limit/state", json!(true)),
        ("status", "/repo", json!(7)),
        ("status", "/planning", json!([7])),
        ("status", "/cycles", json!({})),
        ("status", "/queue", json!([1, 2])),
        ("status", "/demand", json!([2])),
        ("status", "/demand/waiting", json!("2")),
        ("events", "/gaps", json!("refresh")),
        ("runs", "/next", json!(5)),
        ("runs", "/leftOut", json!("1")),
        ("runs", "/runs/0/ended", json!("soon")),
        ("runs", "/runs/0/outcome", json!([])),
        ("run", "/run/outcome", json!([])),
        ("run", "/run/failedStep", json!(1)),
        ("run", "/run/steps", json!("x")),
        ("run", "/run/roles", json!({})),
        ("read-cert-show", "/state/written", json!("soon")),
        ("read-cert-show", "/current", json!([])),
        ("read-cert-show", "/next", json!({})),
        ("read-key-remove", "/unreadable", json!("yes")),
    ] {
        let sample = full(route);
        assert!(reads(route, &with(&sample, place, None)), "without {place}");
        for bad in [bad, json!(null)] {
            let read = reads(route, &with(&sample, place, Some(&bad)));
            assert!(!read, "{route} {place} {bad} was read");
        }
    }
}

/// An item of a list is an object. A list would read by its places, and any
/// other kind as an item with nothing in it.
#[test]
fn an_item_or_an_object_given_as_a_list_does_not_read() {
    let good: Value = serde_json::from_slice(&answer("read-cert-show.sample")).unwrap();
    let cert = &good["current"];
    let by_place = json!([cert["pin"], cert["made"], cert["ends"], cert["certificate"]]);
    for (route, place, list) in [
        ("status", "/limit", json!(["none"])),
        ("status", "/queue", json!([2, 1])),
        ("status", "/cycles/0", json!([7, true])),
        ("events", "/events/0", json!(["skip"])),
        (
            "decisions",
            "/decisions/0",
            json!(["2026-10-20T10:10:00Z", "drop", 110]),
        ),
        ("runs", "/runs/0", json!(["work-1-1792485967", "work", 1])),
        ("run", "/run", json!(["work-1-1792485967"])),
        ("run", "/run/logs/0", json!(["console"])),
        ("run", "/run/steps/0", json!(["s"])),
        ("read-cert-show", "/state", json!(["good"])),
        ("read-cert-show", "/current", by_place),
        ("read-key-list", "/keys/0", json!(["good"])),
        ("read-key-remove", "/removed/0", json!([])),
    ] {
        for bad in [list, json!(null), json!("x")] {
            let read = reads(route, &with(&full(route), place, Some(&bad)));
            assert!(!read, "{route} {place} {bad} was read");
        }
    }
    // A word is a text, not an object with the word as its key.
    for (route, place) in [
        ("read-cert-show", "/state/word"),
        ("read-key-list", "/keys/0/state"),
    ] {
        let bad = json!({"good": null});
        let read = reads(route, &with(&full(route), place, Some(&bad)));
        assert!(!read, "{route} {place} {bad} was read");
    }
}

/// A part of a log is within its size, its next part ahead of it, and the
/// last part ends the log.
#[test]
fn a_part_of_a_log_says_where_the_log_goes_on() {
    let part = |size: u64, offset: u64, next: Option<u64>, text: &str| {
        let mut answer = json!({"api": 1, "id": "work-1-2", "file": "console", "size": size,
                                "offset": offset, "text": text});
        if let Some(next) = next {
            answer["next"] = json!(next);
        }
        reads("log", &answer)
    };
    for (size, offset, next, text) in [
        (9, 0, None, "123456789"),
        (9, 0, Some(3), "123"),
        (9, 6, None, "789"),
        (9, 9, None, ""),
        (0, 0, None, ""),
        // The size alone, as `bytes=0` gives it.
        (9, 0, None, ""),
        // The size, the offset and the next part count the bytes of the text
        // as it is sent, a sign that did not read among them.
        (11, 6, None, "\u{fffd}89"),
        (11, 6, Some(10), "\u{fffd}8"),
    ] {
        assert!(part(size, offset, next, text), "{size} {offset} {next:?}");
    }
    for (size, offset, next, text) in [
        (9, 0, None, "12345678"),
        (9, 6, None, "78"),
        (9, 0, Some(0), "123"),
        (9, 6, Some(3), "789"),
        (9, 0, Some(10), "123"),
        (9, 10, None, ""),
        // 37 bytes would be lost, or the end read twice.
        (100, 0, Some(40), "abc"),
        (100, 0, Some(2), "abc"),
        (11, 6, Some(8), "\u{fffd}8"),
        (9, 6, None, "7890"),
        (u64::MAX, 1, None, "1"),
    ] {
        assert!(!part(size, offset, next, text), "{size} {offset} {next:?}");
    }
    for field in ["id", "file", "size", "offset", "text"] {
        let lacks = with("log.part", &format!("/{field}"), None);
        assert!(!reads("log", &lacks), "without {field}");
        let null = with("log.part", &format!("/{field}"), Some(&json!(null)));
        assert!(!reads("log", &null), "{field} null");
    }
    for bad in [json!(null), json!("40"), json!(-1)] {
        assert!(!reads("log", &with("log.part", "/next", Some(&bad))));
    }
}

#[test]
fn a_field_of_a_later_release_is_ignored() {
    for (name, sample) in candidates() {
        let mut later = sample["answer"].clone();
        later["ofALaterRelease"] = json!({"a": [1, null]});
        // The same is read, and the same is missing, but for its place.
        let read = |answer: &Value| -> Vec<String> {
            let texts = read_all(answer.to_string().as_bytes()).into_iter();
            let short = |t: String| t.split(" at line ").next().unwrap().to_owned();
            texts.map(short).collect()
        };
        assert_eq!(read(&sample["answer"]), read(&later), "{name}");
    }
}

/// A factory writes a read key, or a token of the code host, where another type
/// belongs, and the error quotes what stands there. It is hidden in it wherever it
/// stands, at the cut of the text too: a token that was cut first is known no more.
#[test]
fn a_key_in_a_damaged_answer_is_in_no_error() {
    let read_key = "tehasr_0a1b2c3d_Zk3vQ9sLx1TfYb7RrWm2HdUe8KcNq5JpAo4GiVtBzXy";
    let token = redact::secret_samples().swap_remove(0).value;
    for (key, shows) in [(read_key, "Zk3v"), (token.as_str(), &token[..6])] {
        let mut quoted = 0;
        for before in 0..130 {
            let text = format!("{}{key} end", "a ".repeat(before));
            for field in ["cycles", "queue", "paused"] {
                let mut fields = json!({"api": 1});
                fields[field] = json!(text);
                for error in read_all(fields.to_string().as_bytes()) {
                    assert!(!error.contains(shows), "{field}: {error}");
                    quoted += usize::from(error.contains("[hidden]"));
                }
            }
        }
        assert!(quoted > 100, "{quoted}: no error quotes the factory's text");
    }
}
