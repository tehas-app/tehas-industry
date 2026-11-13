//! A tool's result cut to the room left in a turn.

use model_client::chat::{READ_MIN_BYTES, fit};
use serde_json::json;

#[test]
fn a_result_that_fits_is_left_alone() {
    let v = json!({"body": "words", "source": "test", "untrusted": true});
    assert_eq!(fit(&v, v.to_string().len()), Some(v));
}

#[test]
fn a_cut_result_fits_ends_in_the_mark_and_says_so() {
    for wide in ["x", "\u{4e2d}", "\u{1f600}", "\"", "\\"] {
        let v = json!({
            "title": "short",
            "body": wide.repeat(4_000),
            "comments": [{"text": wide.repeat(1_000)}],
            "open": true,
            "n": 12,
            "source": "test",
            "untrusted": true,
        });
        for room in [1_000, 1_001, 2_500, 3_000] {
            let got = fit(&v, room).unwrap();
            assert!(got.to_string().len() <= room, "{wide} {room}");
            assert!(got["cut"].is_string());
            assert_eq!(got["title"], "short", "the long texts go first");
            assert_eq!(got["open"], true);
            assert_eq!(got["n"], 12);
            assert_eq!(got["source"], "test");
            assert_eq!(got["untrusted"], true);
            assert!(got["body"].as_str().unwrap().ends_with('\u{2026}'));
            let comment = got["comments"][0]["text"].as_str().unwrap();
            assert!(comment.chars().count() > 50, "the last comments stay");
        }
    }
}

#[test]
fn the_room_is_used_about_fully() {
    let v = json!({"body": "x".repeat(50_000), "source": "test", "untrusted": true});
    let got = fit(&v, 12_000).unwrap();
    assert!(got.to_string().len() > 11_990);
}

#[test]
fn a_result_with_too_little_room_is_not_cut() {
    let v = json!({"body": "x".repeat(50_000), "source": "test", "untrusted": true});
    assert_eq!(fit(&v, READ_MIN_BYTES - 1), None);
    assert_eq!(fit(&v, 0), None);
}

#[test]
fn a_small_result_fits_in_a_small_room() {
    let v = json!({"state": "open"});
    assert_eq!(fit(&v, 20), Some(v));
}

#[test]
fn what_cannot_be_cut_small_enough_does_not_fit() {
    let many: Vec<u32> = (0..2_000).collect();
    let v = json!({"numbers": many});
    assert_eq!(fit(&v, READ_MIN_BYTES), None);
    assert_eq!(fit(&json!("x".repeat(5_000)), READ_MIN_BYTES), None);
}
