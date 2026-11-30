//! Known secrets, taken out of what is written down: the cases of
//! workshop-sessions' scrub tests, on `Known`, with the JSON forms written
//! out (this crate has no JSON writer; workshop-sessions' tests/it/known.rs
//! checks the escaping against serde_json).

use redact::{HIDDEN, Known, REMOVED};

const KEY: &str = "mcp-key-0123456789abcdef0123456789abcdef";

#[test]
fn a_known_value_is_taken_out_wherever_it_stands() {
    let s = Known::default();
    s.add(KEY);
    let line = format!("{{\"text\":\"TOKEN={KEY} and again {KEY}\"}}");
    let clean = s.clean(&line);
    assert!(!clean.contains(KEY), "{clean}");
    assert_eq!(clean.matches(REMOVED).count(), 2, "{clean}");
    assert_eq!(s.clean("nothing here"), "nothing here");
}

#[test]
fn a_value_is_found_as_json_writes_it() {
    let s = Known::default();
    let key = "abc\"def\\ghi/0123456789abcdef0123456789";
    s.add(key);
    let record = r#"{"output":"x abc\"def\\ghi/0123456789abcdef0123456789 y"}"#;
    assert!(!record.contains(key), "the test needs the escaped form");
    let clean = s.clean(record);
    assert_eq!(clean, format!(r#"{{"output":"x {REMOVED} y"}}"#));
}

#[test]
fn a_control_character_is_found_as_json_writes_it() {
    let s = Known::default();
    s.add("abc\u{1}def\u{8}ghi\u{c}jkl\u{1f}mno");
    let record = r#"x abc\u0001def\bghi\fjkl\u001fmno y"#;
    assert_eq!(s.clean(record), format!("x {REMOVED} y"));
}

#[test]
fn every_line_of_a_private_key_is_taken_out_alone() {
    let pem = "-----BEGIN PRIVATE KEY-----\n\
               QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVowMTIz\n\
               NDU2Nzg5YWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4\n\
               -----END PRIVATE KEY-----\n";
    let s = Known::default();
    s.add(pem);
    let whole = r#"{"output":"-----BEGIN PRIVATE KEY-----\nQUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVowMTIz\nNDU2Nzg5YWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4\n-----END PRIVATE KEY-----\n"}"#;
    let clean = s.clean(whole);
    assert!(!clean.contains("QUJDREVG"), "{clean}");
    assert!(!clean.contains("NDU2Nzg5"), "{clean}");
    let cut = s.clean("NDU2Nzg5YWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4");
    assert_eq!(cut, REMOVED);
}

#[test]
fn a_short_line_of_a_long_secret_is_not_matched_alone() {
    let s = Known::default();
    s.add("short\n0123456789abcdef0123");
    assert_eq!(s.clean("short"), "short");
    assert_eq!(s.clean("0123456789abcdef0123"), REMOVED);
}

#[test]
fn a_longer_value_goes_before_one_inside_it() {
    let s = Known::default();
    s.add("0123456789abcdef");
    s.add("0123456789abcdef-and-more-of-it");
    assert_eq!(s.clean("0123456789abcdef-and-more-of-it"), REMOVED);
}

#[test]
fn nothing_empty_is_a_secret() {
    let s = Known::default();
    s.add("");
    s.add("\n\n");
    assert_eq!(s.clean("abc"), "abc");
}

#[test]
fn a_new_token_joins_and_old_ones_leave_in_time() {
    let s = Known::default();
    let token = |n: usize| format!("ghs_0123456789abcdef0123456789abcdef{n:04}");
    s.rotate(&token(0));
    let other = s.clone();
    s.rotate(&token(1));
    assert_eq!(other.clean(&token(0)), REMOVED);
    assert_eq!(other.clean(&token(1)), REMOVED);
    for n in 2..100 {
        s.rotate(&token(n));
    }
    assert_eq!(s.clean(&token(99)), REMOVED);
    assert_eq!(s.clean(&token(0)), token(0), "the list does not grow");
}

#[test]
fn clean_and_mask_takes_out_the_known_then_hides_the_shapes() {
    let s = Known::default();
    s.add(KEY);
    let ghp = format!("ghp_{}", "Zz9".repeat(12));
    assert_eq!(
        s.clean_and_mask(&format!("key {KEY} and {ghp} and TOKEN=abc")),
        format!("key {REMOVED} and {HIDDEN} and TOKEN={HIDDEN}")
    );
    assert_eq!(s.clean(&ghp), ghp, "clean alone knows no shapes");
}
