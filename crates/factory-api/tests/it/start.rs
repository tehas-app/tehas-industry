//! `tehas start <issue>`: the arguments industry builds, what its answer and
//! its exit statuses mean. `fixtures/start-usage.txt` is the command's usage
//! text at tehas v0.30.2 (console/src/usage/start.txt at commit ce0bfc34).
//! The vendored release predates it, so it is copied here; copy it again
//! from the tag `vendor/tehas/MANIFEST` names when that moves past v0.30.2.

use factory_api::{Api, HOST_START, NEEDED, OPTIONAL, Start, StartAsk, start_args};

const USAGE: &str = include_str!("../fixtures/start-usage.txt");

/// The feature turns the host start on where a factory has it; a factory
/// without it is still managed, and its millwright keeps the grant.
#[test]
fn the_feature_is_optional() {
    assert_eq!(HOST_START, "host-start");
    assert!(OPTIONAL.contains(&HOST_START));
    assert!(!NEEDED.contains(&HOST_START));
    let api = Api::parse(
        &serde_json::json!({"api": 1, "repo": "acme/web", "features": NEEDED}).to_string(),
    )
    .unwrap();
    assert!(api.check_manageable().is_ok());
    assert!(!api.has(HOST_START));
}

#[test]
fn the_arguments_approve_one_issue() {
    assert_eq!(start_args(12).unwrap(), ["start", "12", "--json"]);
    assert!(USAGE.contains("tehas start <issue>"));
    assert!(USAGE.contains("tehas start ... --json"));
    assert_eq!(start_args(0), None);
    assert_eq!(start_args(factory_api::ISSUE_MAX + 1), None);
    assert!(start_args(factory_api::ISSUE_MAX).is_some());
    // Never --clear: industry takes no approval back.
    for n in [1, 12, factory_api::ISSUE_MAX] {
        assert!(!start_args(n).unwrap().iter().any(|a| a == "--clear"));
    }
}

#[test]
fn the_answer_reads() {
    let shown = USAGE
        .split("With --json, ")
        .nth(1)
        .and_then(|t| t.split("\n--clear").next())
        .unwrap();
    assert!(shown.contains(r#""by": "host""#), "{shown}");
    let answer = r#"{"api": 1, "issue": 12, "approval": {"at": "2026-10-17T14:05:00Z", "by": "host", "how": "host", "body_sha256": "ab", "title_sha256": "cd"}, "cleared": false}"#;
    let s = Start::parse(answer).unwrap();
    assert!(s.approved(12));
    assert!(!s.approved(13));

    let none =
        Start::parse(r#"{"api": 1, "issue": 12, "approval": null, "cleared": false}"#).unwrap();
    assert!(!none.approved(12));
    let cleared = answer.replace(r#""cleared": false"#, r#""cleared": true"#);
    assert!(!Start::parse(&cleared).unwrap().approved(12));
    let other = answer.replace(r#""how": "host""#, r#""how": "label""#);
    assert!(!Start::parse(&other).unwrap().approved(12));
    assert!(Start::parse(&answer.replace(r#""api": 1"#, r#""api": 2"#)).is_err());
}

/// The exit statuses the usage text names, each with what it means.
#[test]
fn each_exit_the_usage_names_reads() {
    let exit = USAGE.split("Exit:").nth(1).unwrap();
    let words: String = exit.split_whitespace().collect::<Vec<_>>().join(" ");
    for says in [
        "0 approved",
        "1 GitHub has no open issue of that number or did not answer",
        "64 a bad argument, which writes nothing",
        "78 the instance settings are missing or malformed",
    ] {
        assert!(words.contains(says), "{says}");
    }
    assert_eq!(StartAsk::from_exit(0, ""), StartAsk::Approved);
    assert_eq!(
        StartAsk::from_exit(1, " no open issue #12 \n"),
        StartAsk::Refused("no open issue #12".to_owned())
    );
    assert_eq!(StartAsk::from_exit(64, "x"), StartAsk::Broken(64));
    assert_eq!(StartAsk::from_exit(78, "x"), StartAsk::Broken(78));
    assert_eq!(StartAsk::from_exit(2, ""), StartAsk::Broken(2));
}
