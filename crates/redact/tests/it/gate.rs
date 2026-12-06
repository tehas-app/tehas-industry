//! `holds_secret`, the gate an exit that refuses asks: a token's prefix
//! inside a word refused as millwright's filing refused it, what that
//! filing let through still let through, what the gate refuses beside the
//! shapes, and a person's prose not refused though the mask would hide a
//! word of it. The corpus's per-sample and per-line checks live once in
//! `shapes.rs`, which owns them; this file keeps only what the gate asks.

use redact::{
    GITHUB_PREFIXES, HIDDEN, Shape, find, holds_secret, inside_words, mask, secret_samples,
};

#[test]
fn a_prefix_inside_a_word_with_twenty_after_it_is_refused() {
    let tail = "abcdefghijklmnopqrst";
    for p in GITHUB_PREFIXES.iter().take(5) {
        assert_eq!(
            holds_secret(&format!("x{p}{tail} y")),
            Some(Shape::GithubToken),
            "{p}"
        );
    }
    assert_eq!(
        holds_secret(&format!("x{}{tail}_x", GITHUB_PREFIXES[5])),
        Some(Shape::GithubFineGrained)
    );
    for text in [format!("sk-{tail}"), format!("task-{tail}")] {
        assert_eq!(holds_secret(&text), Some(Shape::ModelKey), "{text}");
    }
    let short = &tail[..19];
    for text in [
        format!("x{}{short}", GITHUB_PREFIXES[0]),
        format!("task-{short}"),
    ] {
        assert_eq!(holds_secret(&text), None, "{text}");
    }
}

#[test]
fn inside_words_gives_the_span_from_the_prefix_to_the_word_s_end() {
    let tail = "abcdefghijklmnopqrst";
    let p = GITHUB_PREFIXES[0];
    let text = format!("NOTE=abc_{p}{tail}u y");
    let start = text.find(p).unwrap();
    let end = text.find(' ').unwrap();
    assert_eq!(inside_words(&text), [(Shape::GithubToken, start..end)]);
    assert_eq!(&text[start..end], format!("{p}{tail}u"));
    assert_eq!(
        inside_words(&format!("x-sk-{tail}")),
        [(Shape::ModelKey, 2..5 + tail.len())]
    );
    assert!(inside_words(&format!("abc_{p}{}", &tail[..19])).is_empty());
    assert!(find(&text).is_empty(), "the mask leaves a prefix in a word");
}

#[test]
fn the_gate_refuses_each_sample_joined_to_a_word_where_inside_words_finds_it() {
    for s in secret_samples() {
        for word in ["abc_", "x-", "Note9"] {
            let text = format!("{word}{}", s.value);
            if let Some((shape, r)) = inside_words(&text).into_iter().next() {
                assert_eq!(holds_secret(&text), Some(shape), "{text}");
                assert!(text[r].starts_with(&s.value[..3]), "{text}");
            }
        }
    }
}

#[test]
fn what_millwright_s_filing_refused_is_refused() {
    // Its tests' cases, so nothing it refused passes now.
    let long = "abcdefghijklmnopqrst";
    for text in [
        format!("{}{long}", GITHUB_PREFIXES[0]),
        format!("x {}{long}u y", GITHUB_PREFIXES[1]),
        format!("{}{long}", GITHUB_PREFIXES[3]),
        format!("{}{long}_x", GITHUB_PREFIXES[5]),
        format!("sk-{long}"),
        format!("sk-ant-{long}"),
        "-----BEGIN RSA PRIVATE KEY-----".to_owned(),
        "-----BEGIN OPENSSH PRIVATE KEY-----".to_owned(),
        "-----BEGIN PRIVATE KEY-----".to_owned(),
    ] {
        assert!(holds_secret(&text).is_some(), "{text}");
    }
}

#[test]
fn what_millwright_s_filing_let_through_is_not_refused() {
    // Its tests' negative cases: the gate refuses no more of these than it did.
    let long = "abcdefghijklmnopqrst";
    for text in [
        format!("{}short", GITHUB_PREFIXES[0]),
        format!("ghx_{long}"),
        format!("sk_{long}"),
        "-----BEGIN PUBLIC KEY-----".to_owned(),
        "-----BEGIN RSA\nPRIVATE KEY".to_owned(),
        "a finding about tokens".to_owned(),
    ] {
        assert_eq!(holds_secret(&text), None, "{text}");
    }
}

#[test]
fn a_token_as_a_lowercase_name_s_value_is_refused() {
    let token = format!("{}{}", GITHUB_PREFIXES[0], "x".repeat(20));
    assert_eq!(
        holds_secret(&format!("token: {token}")),
        Some(Shape::GithubToken)
    );
}

#[test]
fn a_name_written_as_code_is_refused_whatever_its_value() {
    for text in [
        "PASSWORD=hunter",
        "export API_KEY='made up value'",
        r#"{"password": "hunter"}"#,
        r#"{\"token\":\"t0k\"}"#,
        "--password hunter --verbose",
        "--password=hunter",
    ] {
        assert_eq!(holds_secret(text), Some(Shape::NamedValue), "{text}");
    }
}

#[test]
fn a_value_that_looks_like_a_credential_is_refused() {
    for (text, shape) in [
        ("password: hunter2", Shape::NamedValue),
        ("apiKey=xyz123abc", Shape::NamedValue),
        ("sent bearer q1w2e3r4t5 on", Shape::Bearer),
        ("authorization: Basic bWFkZTp1cA==", Shape::Authorization),
        ("Authorization: token madeup", Shape::Authorization),
    ] {
        assert_eq!(holds_secret(text), Some(shape), "{text}");
    }
}

#[test]
fn prose_is_not_refused() {
    let prose = [
        "the primary key: id",
        "a password: something you choose",
        "the token: one per factory, from the App",
        "set the key=value pair",
        "uses Bearer authentication for the API",
        "Authorization: needed for every write",
        "the secret: keep it out of the log",
        "key: v2",
    ];
    for line in prose {
        assert_eq!(holds_secret(line), None, "{line}");
    }
    // The mask hides a word of each: the gate asks for more.
    assert!(prose.iter().take(6).all(|l| !find(l).is_empty()));
}

/// A value with a digit and a letter is a credential from five; a
/// digit-only value keeps the old six. `v2` and `4096` in prose stay out:
/// the mixed reading asks for a letter too, and the old floor was six.
#[test]
fn a_mixed_value_of_five_and_a_digit_value_of_six_are_refused() {
    for text in ["password: abc12", "password: 123456", "apiKey=ab12c"] {
        assert_eq!(holds_secret(text), Some(Shape::NamedValue), "{text}");
    }
    for text in ["password: abcde", "password: 12345", "key: v2x"] {
        assert_eq!(holds_secret(text), None, "{text}");
    }
}

/// A dotted name hides nothing from the capitals test: the last word of the
/// name decides, split on the characters a name holds. A `TODO: FIX` line
/// never reaches the reading at all: the gate asks it of a name that names
/// a secret only, and TODO names none.
#[test]
fn a_dotted_name_whose_last_word_is_capitals_is_code() {
    assert_eq!(holds_secret("config.API_KEY=abc"), Some(Shape::NamedValue));
    assert_eq!(holds_secret("TODO: FIX"), None);
}

/// A quoted value under a name that names a secret is code assigning it,
/// whatever the value holds.
#[test]
fn a_quoted_value_under_a_secret_name_is_code_form() {
    assert_eq!(
        holds_secret(r#"api_key="AbCdEfGhIjKlMnOpQrStUv""#),
        Some(Shape::NamedValue)
    );
}

/// The ruled limits, each pinned: a lowercase unquoted name with a
/// digit-less value (`token: hunter`, `apiKey=xyz`), a `Bearer` word with
/// no digit, and an `Authorization` value with no scheme and no digit
/// cannot be told from the prose the list above and the corpus guard, so
/// the gate lets them through. `holds_secret` names them in its comment.
#[test]
fn the_ruled_limits_stay_through() {
    for text in [
        "token: hunter",
        "apiKey=xyz",
        "sent Bearer abcdefghijklmnopqrstuvwx",
        "Authorization: abcdefghijklmnopqrst",
    ] {
        assert_eq!(holds_secret(text), None, "{text}");
    }
}

/// The boundary of a GitHub token: sixteen after the prefix is one,
/// fifteen is not, and the bare fifteen-long word is not a token for the
/// gate either.
#[test]
fn each_github_prefix_needs_sixteen_after_it() {
    for p in redact::GITHUB_PREFIXES {
        let short = format!("made up {p}Ab1Ab1Ab1Ab1Ab1 here");
        assert_eq!(find(&short), [], "{p}");
        assert_eq!(mask(&short), short, "{p}");
        assert_eq!(holds_secret(&format!("{p}Ab1Ab1Ab1Ab1Ab1")), None, "{p}");
        let token = format!("{p}Ab1Ab1Ab1Ab1Ab12");
        assert_eq!(
            mask(&format!("made up {token} here")),
            format!("made up {HIDDEN} here"),
            "{p}"
        );
    }
}
