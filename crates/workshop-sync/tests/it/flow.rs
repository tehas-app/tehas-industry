//! The debug route's answer masks every text of every event, nested ones
//! too, given redact's whole corpus. Every sample is hidden and every plain
//! line stays, so a shape added to the corpus is tested here with no new
//! test.

use redact::{HIDDEN, plain_lines, secret_samples};
use serde_json::{Value, json};
use workshop_sync::flow::{ANSWER_MAX, Event, answer};

fn event(text: &str) -> Event {
    let Value::Object(fields) = json!({
        "kind": "comment",
        "body": text,
        "plan_line": {"input": text},
    }) else {
        unreachable!("an object")
    };
    Event {
        at: 0,
        who: None,
        fields,
    }
}

/// The two texts of the answer's one event: its body and the nested input.
fn texts(v: &Value) -> [String; 2] {
    let e = &v["events"][0];
    [&e["body"], &e["plan_line"]["input"]].map(|t| t.as_str().unwrap_or_default().to_owned())
}

#[test]
fn the_answer_hides_every_sample() {
    for s in secret_samples() {
        let v = answer(1, &[event(&s.text)], ANSWER_MAX);
        for text in texts(&v) {
            assert!(!text.contains(&s.value), "{:?}: {text}", s.shape);
            assert!(text.contains(HIDDEN), "{:?}: {text}", s.shape);
        }
        assert!(!v.to_string().contains(&s.value), "{:?}: {v}", s.shape);
        assert_eq!(v["capped"], false);
    }
}

#[test]
fn the_answer_keeps_every_plain_line() {
    for line in plain_lines() {
        let v = answer(1, &[event(&line)], ANSWER_MAX);
        assert_eq!(texts(&v), [line.clone(), line]);
    }
}
