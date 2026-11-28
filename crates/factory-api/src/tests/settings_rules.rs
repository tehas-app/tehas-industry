//! The console's check of the instance settings (tehas#1879, v0.29.0): its
//! rules answer and the `settings valid` stream. The release's own
//! `api/settings-rules.json`, vendored by the pull step, is the sample of the
//! rules; the shapes written here add what the sample cannot show, such as a
//! field a later release adds.

use crate::settings_rules::{
    CONSOLE, Rules, When, rules_args, valid_answers, valid_args, valid_input,
};
use crate::{NEEDED, OPTIONAL, SETTINGS_RULES};
use std::collections::BTreeMap;

const SAMPLE: &str = include_str!("../../../../vendor/tehas/api/settings-rules.json");

const RULES: &str = r#"{
  "api": 1,
  "required": ["TEHAS_REPO", "TEHAS_CONTROL_ISSUE"],
  "roles": ["DEVELOPER", "OPS"],
  "settings": [
    {"name": "TEHAS_INDEXING", "rule": "one-of", "when": "always", "default": "0", "words": ["0", "1"], "reason": "expected 0 or 1"},
    {"name": "TEHAS_REPO", "rule": "repo", "when": "required", "default": null, "reason": "expected owner/name"},
    {"name": "TEHAS_DOMAIN", "rule": "domain", "when": "given", "default": null, "reason": "expected a domain"},
    {"name": "TEHAS_LOW_GATE", "rule": "low-gate", "when": "named", "reason": "expected a command", "later": true}
  ],
  "later": "a field a later release adds"
}"#;

fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn the_feature_is_needed() {
    assert_eq!(SETTINGS_RULES, "settings-rules");
    assert!(NEEDED.contains(&SETTINGS_RULES));
    assert!(!OPTIONAL.contains(&SETTINGS_RULES));
}

#[test]
fn the_console_is_asked_in_the_words_tehas_documents() {
    assert_eq!(CONSOLE, "libexec/console");
    assert_eq!(rules_args(), ["settings", "rules", "--json"]);
    assert_eq!(valid_args(), ["settings", "valid"]);
}

#[test]
fn the_rules_read_with_fields_they_do_not_know() {
    let r = Rules::parse(RULES).unwrap();
    assert_eq!(r.required, ["TEHAS_REPO", "TEHAS_CONTROL_ISSUE"]);
    assert_eq!(r.roles, ["DEVELOPER", "OPS"]);
    assert_eq!(r.settings.len(), 4);
    assert_eq!(r.settings[0].when, When::Always);
    assert_eq!(r.settings[0].default.as_deref(), Some("0"));
    assert_eq!(
        r.settings[0].words.as_deref(),
        Some(&["0".to_owned(), "1".to_owned()][..])
    );
    assert_eq!(r.settings[1].default, None);
    assert_eq!(r.settings[1].reason, "expected owner/name");
    assert_eq!(r.settings[3].when, When::Named);
}

/// `create` runs the release's console and holds only the bytes it printed.
#[test]
fn the_console_rules_read_from_the_bytes_the_console_printed() {
    let printed = format!("{RULES}\n");
    assert_eq!(Rules::read(printed.as_bytes()).unwrap().settings.len(), 4);
    // Bytes that are no text are refused, not panicked on.
    assert!(Rules::read(&[0xff]).is_err());
}

#[test]
fn the_vendored_rules_parse() {
    let r = Rules::parse(SAMPLE).unwrap();
    assert!(r.required.iter().any(|n| n == "TEHAS_REPO"));
    assert!(r.roles.iter().any(|n| n == "DEVELOPER"));
    // Every required name has a row that says so.
    for name in &r.required {
        let row = r.settings.iter().find(|s| &s.name == name);
        assert_eq!(row.map(|s| s.when), Some(When::Required), "{name}");
    }
    // A one-of row carries its words, and no other row does.
    for s in &r.settings {
        assert_eq!(s.rule == "one-of", s.words.is_some(), "{}", s.name);
        assert!(!s.reason.is_empty(), "{}", s.name);
    }
    let indexing = r.settings.iter().find(|s| s.name == "TEHAS_SITE_INDEXING");
    assert_eq!(indexing.and_then(|s| s.default.as_deref()), Some("0"));
    let given: Vec<(&str, &str)> = r.required.iter().map(|n| (n.as_str(), "x")).collect();
    assert!(r.unset_required(&values(&given)).is_empty());
    assert_eq!(r.unset_required(&values(&[])).len(), r.required.len());
}

#[test]
fn rules_of_another_shape_are_refused() {
    for bad in [
        RULES.replace(r#""api": 1"#, r#""api": 2"#),
        RULES.replace(r#""reason": "expected a domain""#, r#""why": "x""#),
        r#"{"api":1,"required":[],"roles":[],"settings":[]}"#.to_owned(),
        r#"{"api":1,"roles":[],"settings":[]}"#.to_owned(),
        String::new(),
    ] {
        assert!(Rules::parse(&bad).is_err(), "{bad}");
    }
}

#[test]
fn what_a_load_checks_is_sent_and_an_empty_value_only_when_named() {
    let r = Rules::parse(RULES).unwrap();
    let v = values(&[
        ("TEHAS_REPO", "acme/web"),
        ("TEHAS_DOMAIN", ""),
        ("TEHAS_LOW_GATE", ""),
        ("PI_ENSEMBLE_MODEL_DEVELOPER", "coder"),
        ("SOMETHING_ELSE", "x"),
        ("SOMETHING_EMPTY", ""),
    ]);
    assert_eq!(
        r.to_check(&v),
        [
            ("PI_ENSEMBLE_MODEL_DEVELOPER", "coder"),
            ("SOMETHING_ELSE", "x"),
            ("TEHAS_LOW_GATE", ""),
            ("TEHAS_REPO", "acme/web"),
        ]
    );
}

#[test]
fn a_required_setting_left_out_or_empty_is_named() {
    let r = Rules::parse(RULES).unwrap();
    assert_eq!(
        r.unset_required(&values(&[("TEHAS_REPO", "acme/web")])),
        ["TEHAS_CONTROL_ISSUE"]
    );
    assert_eq!(
        r.unset_required(&values(&[("TEHAS_REPO", ""), ("TEHAS_CONTROL_ISSUE", "3")])),
        ["TEHAS_REPO"]
    );
    assert!(
        r.unset_required(&values(&[
            ("TEHAS_REPO", "a/b"),
            ("TEHAS_CONTROL_ISSUE", "3")
        ]))
        .is_empty()
    );
}

#[test]
fn the_pairs_go_on_standard_input_each_word_ended_by_a_nul() {
    assert_eq!(
        valid_input(&[("TEHAS_REPO", "acme/web"), ("TEHAS_LOW_GATE", "")]).unwrap(),
        b"TEHAS_REPO\0acme/web\0TEHAS_LOW_GATE\0\0"
    );
    assert_eq!(valid_input(&[]).unwrap(), b"");
    assert!(valid_input(&[("TEHAS_REPO", "a\0b")]).is_none());
    assert!(valid_input(&[("TEHAS\0REPO", "a/b")]).is_none());
}

#[test]
fn each_answer_is_taken_or_the_consoles_reason() {
    assert_eq!(
        valid_answers(b"0\0\x001\0expected owner/name\0", 2).unwrap(),
        [None, Some("expected owner/name".to_owned())]
    );
    assert!(valid_answers(b"", 0).unwrap().is_empty());
}

#[test]
fn an_answer_that_is_not_one_per_value_is_refused() {
    for (bad, asked) in [
        (&b""[..], 1),
        (b"0\0\0", 2),
        (b"0\0\x000\0\0", 1),
        (b"0\0", 1),
        (b"0\0\0trailing", 1),
        (b"1\0\0", 1),
        (b"0\0why\0", 1),
        (b"2\0why\0", 1),
        (b"0\0\0", 0),
    ] {
        assert!(valid_answers(bad, asked).is_err(), "{bad:?} to {asked}");
    }
}
