//! Two GitHub logins are one account when they differ only in case or in the
//! App's `[bot]`. Every crate that compares logins asks these functions.

use queue::login::{
    is_app_slug, is_login, is_login_or_bot, is_repo, login_fold, login_slug, same_login,
};

#[test]
fn same_login_is_one_account() {
    let cases = [
        ("tehas", "tehas", true),
        ("tehas", "tehas[bot]", true),
        ("tehas[bot]", "tehas", true),
        ("tehas[bot]", "tehas[bot]", true),
        ("Tehas", "tehas", true),
        ("TEHAS[bot]", "tehas", true),
        ("tehas", "Tehas[bot]", true),
        ("tehas", "other", false),
        ("tehas[bot]", "other[bot]", false),
        ("tehas", "tehas-app", false),
        ("tehas[bot]", "tehas[bot][bot]", false),
        ("", "[bot]", true),
        ("tehas", "", false),
    ];
    for (a, b, same) in cases {
        assert_eq!(same_login(a, b), same, "{a:?} vs {b:?}");
        assert_eq!(login_fold(a) == login_fold(b), same, "fold {a:?} vs {b:?}");
    }
}

#[test]
fn login_slug_takes_off_only_the_apps_suffix() {
    assert_eq!(login_slug("tehas[bot]"), "tehas");
    assert_eq!(login_slug("tehas"), "tehas");
    assert_eq!(login_slug("Tehas[bot]"), "Tehas");
    assert_eq!(login_slug("tehas[bot][bot]"), "tehas[bot]");
}

#[test]
fn login_fold_is_lower_case_without_the_suffix() {
    assert_eq!(login_fold("Tehas[bot]"), "tehas");
    assert_eq!(login_fold("TEHAS"), "tehas");
}

#[test]
fn logins() {
    let long = "a".repeat(39);
    for good in ["a", "1", "tehas", "tehas-app", "Tehas1", &long] {
        assert!(is_login(good) && is_app_slug(good), "{good}");
    }
    // A managed user, the first of an enterprise, and an old account.
    let managed = format!("{}_acme", "a".repeat(34));
    for good in ["person-1_acme", "acme_admin", "a_b", "a-", "a--b", &managed] {
        assert!(is_login(good) && is_login_or_bot(good), "{good}");
        assert!(!is_app_slug(good), "{good}");
        assert!(!is_login_or_bot(&format!("{good}[bot]")), "{good}");
    }
    assert!(is_login_or_bot("tehas-app[bot]") && !is_login_or_bot("tehas[bot][bot]"));
    for bad in [
        "",
        "-a",
        "_a",
        "a.b",
        "..",
        "a b",
        "a/b",
        "a\\b",
        "a\n",
        "a\u{1b}[2J",
        "a\0",
        "å",
        "tehas[bot]",
        &"a".repeat(40),
        &format!("{}_acme", "a".repeat(35)),
    ] {
        assert!(!is_login(bad) && !is_app_slug(bad), "{bad:?}");
    }
}

#[test]
fn repos() {
    for good in ["acme/tehas", "a/b", "o_x/n.y-z", "a/.b", "A1/b..c"] {
        assert!(is_repo(good), "{good}");
    }
    for bad in [
        "", "a", "/a", "a/", "a/b/c", "./a", "a/..", "a b/c", "a/b c", "a:b/c",
    ] {
        assert!(!is_repo(bad), "{bad}");
    }
}
