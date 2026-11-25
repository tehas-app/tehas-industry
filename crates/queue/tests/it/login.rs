//! Two GitHub logins are one account when they differ only in case or in the
//! App's `[bot]`. Every crate that compares logins asks these functions.

use queue::login::{is_login, is_repo, login_fold, login_slug, same_login};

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
    for good in ["a", "tehas", "tehas-app", "Tehas1", &"a".repeat(39)] {
        assert!(is_login(good), "{good}");
    }
    for bad in [
        "",
        "-a",
        "a-",
        "a--b",
        "a_b",
        "a.b",
        "a b",
        "tehas[bot]",
        &"a".repeat(40),
    ] {
        assert!(!is_login(bad), "{bad}");
    }
}

#[test]
fn repos() {
    for good in ["janit/tehas", "a/b", "o_x/n.y-z", "a/.b", "A1/b..c"] {
        assert!(is_repo(good), "{good}");
    }
    for bad in [
        "", "a", "/a", "a/", "a/b/c", "./a", "a/..", "a b/c", "a/b c", "a:b/c",
    ] {
        assert!(!is_repo(bad), "{bad}");
    }
}
