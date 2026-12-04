//! `tehas refresh --pr N --json`: the arguments industry builds, what its
//! object and its exit statuses mean. The object is read against the
//! vendored samples and schema. `tests/fixtures/refresh-usage.txt` is the
//! command's usage text at tehas v0.29.0 (console/dispatch/src/usage/refresh.txt
//! at commit 512023a9), when it was `tehasbot refresh`, its 1.x alias: the
//! release carries no usage text, so the exit statuses are read there. The
//! text's clause "not the control issue" came out at the rc.1 re-vendor:
//! tehas 2.0.0-rc.1 has no control issue, so the clause said nothing for
//! every release industry manages. Its live source is tehas's
//! `console/dispatch/src/usage/refresh.txt`.

use crate::{Api, DECLINE_MAX, NEEDED, OPTIONAL, REFRESH_PR, Refresh, RefreshAsk, refresh_pr_args};

const USAGE: &str = include_str!("../../tests/fixtures/refresh-usage.txt");
const ASKED: &str = include_str!("../../../../vendor/tehas/api/refresh.asked.json");
const DECLINED: &str = include_str!("../../../../vendor/tehas/api/refresh.declined.json");
const FAILED: &str = include_str!("../../../../vendor/tehas/api/refresh.failed.json");
const SCHEMA: &str = include_str!("../../../../vendor/tehas/api/refresh.schema.json");

/// Industry schedules every factory's refreshes (#1041): a factory without
/// `refresh-pr` is not managed. tehas 1.0 folds `refresh-pr-starts` into it
/// and names only `refresh-pr`, so that word is not needed.
#[test]
fn refresh_pr_is_needed_and_its_starts_word_is_not() {
    assert!(NEEDED.contains(&REFRESH_PR));
    assert!(!OPTIONAL.contains(&REFRESH_PR));
    assert!(!NEEDED.contains(&"refresh-pr-starts"));
    assert!(!OPTIONAL.contains(&"refresh-pr-starts"));
    let rest: Vec<&str> = NEEDED
        .iter()
        .copied()
        .filter(|g| *g != REFRESH_PR)
        .collect();
    let api = Api::parse(
        &serde_json::json!({"api": 1, "repo": "acme/web", "features": rest}).to_string(),
    )
    .unwrap();
    assert!(matches!(
        api.check_manageable(),
        Err(crate::Error::Missing(m)) if m == REFRESH_PR
    ));
}

#[test]
fn the_arguments_ask_for_one_pull_request() {
    assert_eq!(
        refresh_pr_args(50).unwrap(),
        ["refresh", "--pr", "50", "--json"]
    );
    assert_eq!(refresh_pr_args(0), None);
    assert_eq!(refresh_pr_args(crate::ISSUE_MAX + 1), None);
    assert!(refresh_pr_args(crate::ISSUE_MAX).is_some());
}

/// The exit statuses the usage text names, each with what it means.
#[test]
fn each_exit_the_usage_names_reads() {
    let exit = USAGE.split("Exit:").nth(1).unwrap();
    let words: String = exit.split_whitespace().collect::<Vec<_>>().join(" ");
    for (code, says) in [
        (0, "0 the run ended"),
        (3, "3 --pr N is not a pull request the factory refreshes"),
        (64, "64 an argument this command does not know"),
        (78, "78 instance settings are missing or malformed"),
        (1, "1 a call to GitHub failed"),
    ] {
        assert!(words.contains(says), "{code}: {says}");
    }
    assert_eq!(RefreshAsk::from_exit(0, "", ""), RefreshAsk::Written);
    assert_eq!(RefreshAsk::from_exit(1, "", "x"), RefreshAsk::Retry);
    assert_eq!(RefreshAsk::from_exit(64, "", "x"), RefreshAsk::Broken(64));
    assert_eq!(RefreshAsk::from_exit(78, "", "x"), RefreshAsk::Broken(78));
    assert_eq!(RefreshAsk::from_exit(2, "", ""), RefreshAsk::Broken(2));
}

/// With no object, the reason is read from standard error, where tehas
/// writes `<name>: pull request #N is not refreshed: <why>`
/// (console/dispatch/src/refresh.rs at v0.29.0).
#[test]
fn a_decline_keeps_why() {
    assert_eq!(
        RefreshAsk::from_exit(
            3,
            "",
            "tehas refresh: pull request #51 is not refreshed: it does not conflict"
        ),
        RefreshAsk::Declined("it does not conflict".to_owned())
    );
    assert_eq!(
        RefreshAsk::from_exit(3, "", "something else"),
        RefreshAsk::Declined("something else".to_owned())
    );
}

/// Each sample reads, and says what its exit status says.
#[test]
fn the_samples_read() {
    let asked = Refresh::parse(ASKED).unwrap();
    assert!(asked.asked);
    assert_eq!(asked.why, None);
    let declined = Refresh::parse(DECLINED).unwrap();
    assert!(!declined.asked);
    assert_eq!(
        declined.why.as_deref(),
        Some("it does not conflict: GitHub says MERGEABLE")
    );
    assert!(!Refresh::parse(FAILED).unwrap().asked);
    assert!(Refresh::parse(&ASKED.replace("\"api\": 1", "\"api\": 2")).is_err());

    // Industry reads every field it keeps, and the schema requires each.
    let schema: serde_json::Value = serde_json::from_str(SCHEMA).unwrap();
    let required = schema["required"].as_array().unwrap();
    for field in ["api", "asked", "why"] {
        assert!(required.iter().any(|r| r == field), "{field}");
    }
}

/// The object gives the reason of a decline. One that says the other way
/// from the exit status is not counted on.
#[test]
fn the_object_decides_with_the_exit() {
    assert_eq!(RefreshAsk::from_exit(0, ASKED, ""), RefreshAsk::Written);
    assert_eq!(
        RefreshAsk::from_exit(3, DECLINED, "tehas refresh: #50 is not refreshed: other"),
        RefreshAsk::Declined("it does not conflict: GitHub says MERGEABLE".to_owned())
    );
    assert_eq!(RefreshAsk::from_exit(1, FAILED, "x"), RefreshAsk::Retry);
    assert_eq!(
        RefreshAsk::from_exit(0, DECLINED, ""),
        RefreshAsk::Broken(0)
    );
    assert_eq!(RefreshAsk::from_exit(3, ASKED, ""), RefreshAsk::Broken(3));
    // An object that does not read leaves the exit status and standard
    // error to say it.
    assert_eq!(RefreshAsk::from_exit(0, "{", ""), RefreshAsk::Written);
    // The object's reason is held to one line of DECLINE_MAX characters,
    // as standard error is.
    let long = format!("\n  {}  \nsecond line", "x".repeat(DECLINE_MAX + 50));
    let object = serde_json::json!({"api": 1, "asked": false, "why": long}).to_string();
    assert_eq!(
        RefreshAsk::from_exit(3, &object, ""),
        RefreshAsk::Declined("x".repeat(DECLINE_MAX))
    );
    // A reason of blanks alone gives way to standard error's.
    let blank = serde_json::json!({"api": 1, "asked": false, "why": " \n "}).to_string();
    assert_eq!(
        RefreshAsk::from_exit(
            3,
            &blank,
            "tehas refresh: #50 is not refreshed: closed\nmore"
        ),
        RefreshAsk::Declined("closed".to_owned())
    );
}

/// The bytes the command printed read the same as the text: for a caller
/// that holds only the bytes and never decodes them itself.
#[test]
fn bytes_answer_as_text_does() {
    assert_eq!(
        RefreshAsk::read(0, ASKED.as_bytes(), ""),
        RefreshAsk::from_exit(0, ASKED, "")
    );
    let usage = "tehasbot refresh: is not refreshed: not a pull request";
    assert_eq!(
        RefreshAsk::read(3, DECLINED.as_bytes(), usage),
        RefreshAsk::from_exit(3, DECLINED, usage)
    );
    assert_eq!(RefreshAsk::read(1, b"", ""), RefreshAsk::Retry);
}
