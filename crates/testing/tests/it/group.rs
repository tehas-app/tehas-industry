//! Which group a test may give a file to, and where having none is a failure.

use testing::group_beside;

#[test]
fn a_second_group_is_taken_everywhere() {
    for on_github in [false, true] {
        assert_eq!(group_beside(1000, " 1000 4 27 ", on_github), Some(4));
        assert_eq!(group_beside(1000, "4 1000", on_github), Some(4));
    }
}

#[test]
fn on_github_a_user_in_one_group_skips_the_test() {
    assert_eq!(group_beside(1000, "1000", true), None);
    assert_eq!(group_beside(1000, "", true), None);
}

#[test]
#[should_panic(expected = "has to be in a second group")]
fn anywhere_else_a_user_in_one_group_fails_the_test() {
    group_beside(1000, "1000", false);
}
