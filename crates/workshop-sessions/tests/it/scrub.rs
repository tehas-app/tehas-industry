//! The second layer: known secrets are taken out of what is written down.

use workshop_sessions::scrub::{REMOVED, Scrub};

const KEY: &str = "mcp-key-0123456789abcdef0123456789abcdef";

#[test]
fn a_known_value_is_taken_out_wherever_it_stands() {
    let s = Scrub::default();
    s.add(KEY);
    let line = format!("{{\"text\":\"TOKEN={KEY} and again {KEY}\"}}");
    let clean = s.clean(&line);
    assert!(!clean.contains(KEY), "{clean}");
    assert_eq!(clean.matches(REMOVED).count(), 2, "{clean}");
    assert_eq!(s.clean("nothing here"), "nothing here");
}

#[test]
fn a_value_is_found_as_json_writes_it() {
    let s = Scrub::default();
    let key = "abc\"def\\ghi/0123456789abcdef0123456789";
    s.add(key);
    let record = serde_json::json!({ "output": format!("x {key} y") }).to_string();
    assert!(!record.contains(key), "the test needs the escaped form");
    let clean = s.clean(&record);
    assert!(clean.contains(REMOVED), "{clean}");
    assert!(!clean.contains("0123456789abcdef"), "{clean}");
}

#[test]
fn every_line_of_a_private_key_is_taken_out_alone() {
    let pem = "-----BEGIN PRIVATE KEY-----\n\
               QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVowMTIz\n\
               NDU2Nzg5YWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4\n\
               -----END PRIVATE KEY-----\n";
    let s = Scrub::default();
    s.add(pem);
    let whole = serde_json::json!({ "output": pem }).to_string();
    let clean = s.clean(&whole);
    assert!(!clean.contains("QUJDREVG"), "{clean}");
    assert!(!clean.contains("NDU2Nzg5"), "{clean}");
    // A tool that cut the output in the middle still shows whole lines.
    let cut = s.clean("NDU2Nzg5YWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4");
    assert_eq!(cut, REMOVED);
}

#[test]
fn a_longer_value_goes_before_one_inside_it() {
    let s = Scrub::default();
    s.add("0123456789abcdef");
    s.add("0123456789abcdef-and-more-of-it");
    assert_eq!(s.clean("0123456789abcdef-and-more-of-it"), REMOVED);
}

#[test]
fn nothing_empty_is_a_secret() {
    let s = Scrub::default();
    s.add("");
    s.add("\n\n");
    assert_eq!(s.clean("abc"), "abc");
}

#[test]
fn a_new_token_joins_and_old_ones_leave_in_time() {
    let s = Scrub::default();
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
fn every_character_is_found_as_serde_json_writes_it() {
    // Scrub is redact's Known, which escapes as serde_json does with no JSON
    // crate of its own; this shows each character is found as serde_json
    // writes it.
    let chars = (1u32..0x80)
        .chain([0x85, 0xa0, 0xe9, 0x2028, 0x1f600])
        .filter_map(char::from_u32)
        // A line break splits a secret into lines, which another test holds.
        .filter(|c| !matches!(c, '\n' | '\r'));
    for c in chars {
        let key = format!("made{c}up-0123456789abcdef");
        let s = Scrub::default();
        s.add(&key);
        let record = serde_json::json!({ "output": format!("x {key} y") }).to_string();
        let clean = s.clean(&record);
        assert!(clean.contains(REMOVED), "{:?}: {clean}", c);
        assert!(!clean.contains("0123456789abcdef"), "{:?}: {clean}", c);
    }
}

#[test]
fn redact_mask_is_mask_secrets_with_private_keys_and_jwts() {
    use redact::Shape;
    use workshop_sessions::scrub::mask_secrets;
    let mut same: Vec<String> = redact::plain_lines();
    let mut more = Vec::new();
    for s in redact::secret_samples() {
        if matches!(s.shape, Shape::PrivateKey | Shape::Jwt) {
            more.push(s);
        } else {
            same.push(s.text);
        }
    }
    same.extend(
        [
            "GITHUB_TOKEN=abc123",
            "export API_KEY='a b c'",
            r#"{"password": "hunter2", "user": "j"}"#,
            "apiKey=xyz&page=2",
            "--password=abc",
            r#"{\"token\":\"t0k\"}"#,
            "Authorization: Bearer abc.def",
            "sent Bearer abc.def.ghi ok",
            "TOKEN=a TOKEN=b\nkey: c --secret d\n\nhttps://u:p@h/x",
        ]
        .map(str::to_owned),
    );
    for text in same {
        assert_eq!(redact::mask(&text), mask_secrets(&text), "{text}");
    }
    for s in more {
        assert!(!redact::mask(&s.text).contains(&s.value), "{:?}", s.shape);
        assert!(mask_secrets(&s.text).contains(&s.value), "{:?}", s.shape);
    }
}
