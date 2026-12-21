//! `verbs::status_lines`, the library's short form of a status answer, read
//! from factory-api's type alone: no command, no server.

use factory_api::mcp::StatusLines;
use mcp::verbs::{STATUS_ITEMS_MAX, STATUS_LINE_MAX, status_lines};
use serde_json::{Value, json};

fn status(extra: Value) -> Value {
    let mut s = json!({
        "api": 1, "status": "warn", "output": "One cycle failed.", "stale": false,
        "paused": false, "limit": {"state": "ok"},
        "queue": {"inLine": 0, "building": 1, "review": 0, "stopped": 1},
        "cycles": [{"issue": 9, "running": true, "status": "running", "step": "develop"}],
        "demand": {"waiting": 1},
    });
    for (k, v) in extra.as_object().unwrap() {
        s[k] = v.clone();
    }
    s
}

/// A busy answer stays short: each list stops at STATUS_ITEMS_MAX lines, a
/// long line is cut, and keys it does not show are named, not printed.
#[test]
fn status_lines_are_bounded() {
    let cycles: Vec<Value> = (1..=25)
        .map(|n| {
            json!({"issue": n, "running": true, "status": "running", "step": "develop",
            "startedAt": "2026-11-08T10:00:00Z", "log": "x".repeat(5000)})
        })
        .collect();
    let answer = status(json!({
        "output": format!("{}\n\nsecond\n", "y".repeat(1000)),
        "cycles": cycles,
        "planning": [{"issue": 7, "turn": 2}, {"issue": 8}],
        "platform": {"behind": false, "commit": "abc", "upstream": {"big": "z".repeat(9000)}},
        "repo": "acme/tehas",
        "generatedAt": "2026-11-08T10:01:00Z",
        "prototypes": [{"issue": 1}],
        "stale": true,
    }));
    let lines = status_lines(&StatusLines::read(&answer).unwrap()).unwrap();
    let text = lines.join("\n");
    assert!(text.len() < 4000, "{} bytes:\n{text}", text.len());
    assert!(
        lines
            .iter()
            .all(|l| l.chars().count() <= STATUS_LINE_MAX + 3),
        "{text}"
    );
    assert_eq!(lines[0], "health warn stale");
    assert_eq!(
        lines[1],
        format!("output {}...", "y".repeat(STATUS_LINE_MAX - 7))
    );
    assert_eq!(lines[2], "output second");
    let shown: Vec<&String> = lines.iter().filter(|l| l.starts_with("cycle ")).collect();
    assert_eq!(shown.len(), STATUS_ITEMS_MAX + 1, "{text}");
    assert_eq!(
        shown[0],
        "cycle 1 running develop since 2026-11-08T10:00:00Z"
    );
    assert_eq!(
        shown[STATUS_ITEMS_MAX].as_str(),
        "cycle ... 15 more (status --json)"
    );
    assert!(lines.contains(&"planning 7 turn 2".to_owned()), "{text}");
    assert!(lines.contains(&"planning 8".to_owned()), "{text}");
    assert!(
        lines.contains(&"platform behind=false commit=abc".to_owned()),
        "{text}"
    );
    assert!(lines.contains(&"repo acme/tehas".to_owned()), "{text}");
    assert!(
        lines.contains(&"generated 2026-11-08T10:01:00Z".to_owned()),
        "{text}"
    );
    assert_eq!(lines.last().unwrap(), "more prototypes (status --json)");
    assert!(!text.contains("xxxx") && !text.contains("zzzz"), "{text}");
}

#[test]
fn status_lines_need_a_status() {
    let answer = StatusLines::read(&json!({"queue": {"inLine": 1}})).unwrap();
    let err = status_lines(&answer).unwrap_err();
    assert!(err.contains("no status"), "{err}");
}

/// Planning that did not read is said as not read, never as no planning;
/// planning left out prints no line, as before.
#[test]
fn status_lines_say_planning_not_read() {
    let lines = |answer| status_lines(&StatusLines::read(&answer).unwrap()).unwrap();
    let unread = lines(json!({"status": "pass", "planning": {"issue": 7}}));
    assert!(
        unread.contains(&"planning not read".to_owned()),
        "{unread:?}"
    );
    let left_out = lines(json!({"status": "pass"}));
    assert!(
        !left_out.iter().any(|l| l.starts_with("planning")),
        "{left_out:?}"
    );
}
