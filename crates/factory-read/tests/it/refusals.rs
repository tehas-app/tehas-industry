//! A refusal is known by its status and its kind, and its text by us.

use factory_read::{Kind, Refusal};
use serde_json::json;

use crate::samples::{MOST, answer};

fn read(status: u16, name: &str) -> Refusal {
    Refusal::read(status, &answer(&format!("read-problem.{name}")), MOST)
}

#[test]
fn a_refusal_gives_what_its_reader_goes_on_by() {
    assert_eq!(read(400, "past-end").size, Some(1 << 20));
    assert_eq!(read(400, "old-marker").days, Some(30));
    assert_eq!(read(400, "bad-parameter").parameter, Some("limit"));
    assert_eq!(read(403, "no-right").right, Some("logs"));
    assert_eq!(read(404, "no-log").logs, ["transcript", "err"]);
    assert_eq!(read(503, "no-source").source, Some("live"));
    assert_eq!(
        read(401, "key-ended").to_string(),
        "the factory refused the read: the key has passed its end date \
         (2026-12-01T00:00:00Z) [401 key-ended]"
    );
    assert_eq!(
        read(403, "no-right").to_string(),
        "the factory refused the read: the key has not the right to read this (logs) \
         [403 no-right]"
    );
}

#[test]
fn what_is_not_known_reads_as_unknown() {
    let body = |of_type: &str, status: u16| {
        json!({"type": of_type, "title": "t", "status": status}).to_string()
    };
    for (why, status, text) in [
        ("a later kind", 409, body("urn:tehas:factory:asleep", 409)),
        (
            "the word itself",
            400,
            body("urn:tehas:factory:unknown", 400),
        ),
        ("another space", 503, body("urn:other:busy", 503)),
        ("no space", 503, body("busy", 503)),
        (
            "a kind of another status",
            404,
            body("urn:tehas:factory:busy", 404),
        ),
        ("two statuses", 503, body("urn:tehas:factory:busy", 429)),
        (
            "no status",
            503,
            r#"{"type": "urn:tehas:factory:busy"}"#.to_owned(),
        ),
        (
            "a list",
            503,
            r#"["urn:tehas:factory:busy", 503]"#.to_owned(),
        ),
        ("a page", 502, "<html>Bad gateway</html>".to_owned()),
        ("nothing", 401, String::new()),
    ] {
        let refusal = Refusal::read(status, text.as_bytes(), MOST);
        assert_eq!(refusal.kind, Kind::Unknown, "{why}");
        assert_eq!(refusal.status, status, "{why}");
    }
    let busy = answer("read-problem.busy");
    assert_eq!(Refusal::read(503, &busy, busy.len()).kind, Kind::Busy);
    assert_eq!(
        Refusal::read(503, &busy, busy.len() - 1).kind,
        Kind::Unknown,
        "a body over the caller's bound"
    );
}

/// Whoever stands in the factory's place chooses every text of a refusal.
/// None of it is printed.
#[test]
fn no_text_of_a_refusal_is_handed_on() {
    let bad = "PLANTED\u{1b}[2J\u{202e}\u{9b}";
    for word in ["busy", bad] {
        let body = json!({
            "type": format!("urn:tehas:factory:{word}"), "title": bad, "detail": bad,
            "status": 503, "parameter": bad, "right": bad, "source": bad,
            "ended": bad, "logs": [bad, "console"], "days": bad, "size": -1,
        });
        let refusal = Refusal::read(503, body.to_string().as_bytes(), MOST);
        for text in [refusal.to_string(), format!("{refusal:?}")] {
            assert!(!text.contains("PLANTED"), "{text:?}");
            assert!(!text.contains(char::is_control), "{text:?}");
        }
        assert_eq!(refusal.logs, ["console"]);
        assert_eq!((refusal.days, refusal.size), (None, None));
    }
}
