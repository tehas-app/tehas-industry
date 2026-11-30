//! The session takes known secrets out of pi's JSON records with
//! `redact::Known`, which has no JSON writer of its own. These show it finds
//! each value as serde_json writes it; redact's own tests hold the rest.

use redact::{Known, REMOVED};

#[test]
fn a_value_is_found_as_json_writes_it() {
    let s = Known::default();
    let key = "abc\"def\\ghi/0123456789abcdef0123456789";
    s.add(key);
    let record = serde_json::json!({ "output": format!("x {key} y") }).to_string();
    assert!(!record.contains(key), "the test needs the escaped form");
    let clean = s.clean(&record);
    assert!(clean.contains(REMOVED), "{clean}");
    assert!(!clean.contains("0123456789abcdef"), "{clean}");
}

#[test]
fn every_line_of_a_private_key_is_found_as_json_writes_it() {
    let pem = "-----BEGIN PRIVATE KEY-----\n\
               QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVowMTIz\n\
               NDU2Nzg5YWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4\n\
               -----END PRIVATE KEY-----\n";
    let s = Known::default();
    s.add(pem);
    let whole = serde_json::json!({ "output": pem }).to_string();
    let clean = s.clean(&whole);
    assert!(!clean.contains("QUJDREVG"), "{clean}");
    assert!(!clean.contains("NDU2Nzg5"), "{clean}");
}

#[test]
fn every_character_is_found_as_serde_json_writes_it() {
    let chars = (1u32..0x80)
        .chain([0x85, 0xa0, 0xe9, 0x2028, 0x1f600])
        .filter_map(char::from_u32)
        // A line break splits a secret into lines, which another test holds.
        .filter(|c| !matches!(c, '\n' | '\r'));
    for c in chars {
        let key = format!("made{c}up-0123456789abcdef");
        let s = Known::default();
        s.add(&key);
        let record = serde_json::json!({ "output": format!("x {key} y") }).to_string();
        let clean = s.clean(&record);
        assert!(clean.contains(REMOVED), "{:?}: {clean}", c);
        assert!(!clean.contains("0123456789abcdef"), "{:?}: {clean}", c);
    }
}
