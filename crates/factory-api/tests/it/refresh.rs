//! `tehasbot refresh --pr N`: the arguments industry builds, and what its
//! exit statuses mean. `fixtures/refresh-usage.txt` is the command's usage
//! text at tehas v0.29.0 (console/dispatch/src/usage/refresh.txt at commit
//! 512023a9). The release carries no sample of it, so it is copied here;
//! copy it again from the tag `vendor/tehas/MANIFEST` names when that moves.

use factory_api::{
    Api, NEEDED, OPTIONAL, REFRESH_PR, REFRESH_PR_STARTS, RefreshAsk, refresh_pr_args,
};

const USAGE: &str = include_str!("../fixtures/refresh-usage.txt");

/// Industry schedules every factory's refreshes (#1041): a factory without
/// `refresh-pr` is not managed. tehas 1.0 folds `refresh-pr-starts` into it
/// and names only `refresh-pr`, so that word is not needed.
#[test]
fn refresh_pr_is_needed_and_its_starts_word_is_not() {
    assert!(NEEDED.contains(&REFRESH_PR));
    assert!(!OPTIONAL.contains(&REFRESH_PR));
    assert!(!NEEDED.contains(&REFRESH_PR_STARTS));
    assert!(!OPTIONAL.contains(&REFRESH_PR_STARTS));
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
        Err(factory_api::Error::Missing(m)) if m == REFRESH_PR
    ));
}

#[test]
fn the_arguments_ask_for_one_pull_request() {
    assert_eq!(refresh_pr_args(50).unwrap(), ["refresh", "--pr", "50"]);
    assert!(USAGE.contains("tehasbot refresh --pr N"));
    assert_eq!(refresh_pr_args(0), None);
    assert_eq!(refresh_pr_args(factory_api::ISSUE_MAX + 1), None);
    assert!(refresh_pr_args(factory_api::ISSUE_MAX).is_some());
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
    assert_eq!(RefreshAsk::from_exit(0, ""), RefreshAsk::Written);
    assert_eq!(RefreshAsk::from_exit(1, "x"), RefreshAsk::Retry);
    assert_eq!(RefreshAsk::from_exit(64, "x"), RefreshAsk::Broken(64));
    assert_eq!(RefreshAsk::from_exit(78, "x"), RefreshAsk::Broken(78));
    assert_eq!(RefreshAsk::from_exit(2, ""), RefreshAsk::Broken(2));
}

/// tehas writes `tehasbot refresh: pull request #N is not refreshed: <why>`
/// (console/dispatch/src/refresh.rs at v0.29.0).
#[test]
fn a_decline_keeps_why() {
    assert_eq!(
        RefreshAsk::from_exit(
            3,
            "tehasbot refresh: pull request #51 is not refreshed: it does not conflict"
        ),
        RefreshAsk::Declined("it does not conflict".to_owned())
    );
    assert_eq!(
        RefreshAsk::from_exit(3, "something else"),
        RefreshAsk::Declined("something else".to_owned())
    );
}
