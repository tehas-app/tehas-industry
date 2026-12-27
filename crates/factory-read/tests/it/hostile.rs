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
    let status = body.status().map(|s| {
        let _ = (s.status(), s.lines(), s.repo(), s.cycle_issues());
        let _ = (s.overview(), s.to_string(), s.issue_lines(7).count());
    });
    let errors = [
        status.err(),
        body.events().map(|e| drop(e.cursor())).err(),
        body.decisions().map(|d| drop(d.newest())).err(),
        body.runs().err(),
        body.run_lines().err(),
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
    errors.chain([refusal]).collect()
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
    let part = json!({"api": 1, "size": 9, "offset": 0, "text": text}).to_string();
    let log = Body::new(part.as_bytes(), MOST).unwrap().log().unwrap();
    assert_eq!(log.text.as_deref(), Some(text));
}

#[test]
fn what_a_reader_goes_on_by_is_there_or_the_answer_does_not_read() {
    let with = |name: &str, field: &str, value: Value| {
        let mut answer: Value = serde_json::from_slice(&answer(name)).unwrap();
        answer[field] = value;
        answer.to_string().into_bytes()
    };
    // Read as 0, a damaged count would show a busy factory as idle.
    for bad in [json!("1"), json!(-1), json!(1.5), json!(true)] {
        let bytes = with("status.full", "queue", json!({"building": bad}));
        let status = Body::new(&bytes, MOST).unwrap().status().unwrap();
        assert!(status.status().is_err(), "building {bad} was read");
    }
    for (name, field, bad) in [
        ("log.part", "size", json!(null)),
        ("log.part", "size", json!("133")),
        ("log.part", "offset", json!(-1)),
        ("log.part", "next", json!("40")),
        ("log.part", "next", json!(0)),
        ("log.part", "text", json!(null)),
    ] {
        let bytes = with(name, field, bad.clone());
        let read = Body::new(&bytes, MOST).unwrap().log();
        assert!(read.is_err(), "{field} {bad} was read");
    }
    for (field, bad) in [
        ("runs", json!(null)),
        ("runs", json!({})),
        ("runs", json!([{"id": "work-1-1792485967"}, 5])),
        ("next", json!(5)),
    ] {
        let bytes = with("runs.full", field, bad.clone());
        let body = Body::new(&bytes, MOST).unwrap();
        assert!(body.runs().is_err(), "{field} {bad} was read");
    }
    let none = Body::new(br#"{"api": 1, "stale": false}"#, MOST).unwrap();
    assert!(none.runs().is_err(), "a page without its list was read");
    let bytes = with("runs.full", "runs", json!([{"issue": "7"}]));
    assert!(Body::new(&bytes, MOST).unwrap().runs().is_err());
    let bytes = with("run.full", "run", json!(null));
    assert!(Body::new(&bytes, MOST).unwrap().run().is_err());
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
