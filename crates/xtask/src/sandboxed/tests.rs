//! The number of tests that need a sandbox, and how they are found.

use super::*;

/// A new test that needs a sandbox raises the number, and one that goes lowers it,
/// so that each is seen in a review.
#[test]
fn the_number_written_down_is_that_of_the_sources() {
    let found = needing(&xtask::root()).unwrap();
    let list = found.iter().map(|(p, t)| format!("  {p} {t}\n"));
    assert_eq!(
        found.len(),
        TESTS,
        "{} tests need a sandbox: write that number as TESTS in \
         crates/xtask/src/sandboxed.rs. They are\n{}",
        found.len(),
        list.collect::<String>()
    );
}

fn of(files: &[(&str, &str)]) -> Vec<String> {
    let files: Vec<_> = (files
        .iter()
        .map(|(p, t)| ((*p).to_owned(), (*t).to_owned())))
    .collect();
    asking(&files).unwrap().into_iter().collect()
}

#[test]
fn a_test_that_asks_is_found_however_far_the_question() {
    let asks = "pub fn must() -> bool { std::env::var(\"MW_REQUIRE_SANDBOX\").is_ok() }";
    let helper = ("crates/a/tests/it/helper.rs", asks);
    let serve = "
        fn none() -> bool { !crate::helper::must() }
        #[tokio::test(flavor = \"multi_thread\")]
        async fn through_two() { if none() { return; } }
        mod deep { #[test] #[cfg(unix)] fn inside() { assert!(crate::helper::must()); } }
        made! { #[test] fn in_a_macro() { none(); } }
        #[test] fn asks_nothing() { let must = 1; drop(must); }
        #[cfg(test)] fn no_test() { none(); }";
    let main = "#[test] fn itself() { let _ = std::env::var_os(\"MW_REQUIRE_SANDBOX\"); }
        #[test] fn says_it() { panic!(\"MW_REQUIRE_SANDBOX=1\"); }";
    assert_eq!(
        of(&[
            helper,
            ("crates/a/tests/it/serve/far.rs", serve),
            ("crates/a/tests/it/main.rs", main),
            ("crates/a/src/b/mod.rs", "#[test] fn unit() { must(); }"),
        ]),
        [
            "b::unit",
            "itself",
            "serve::far::deep::inside",
            "serve::far::in_a_macro",
            "serve::far::through_two",
        ]
    );
}

/// The lines are those of the pinned cargo nextest.
#[test]
fn a_test_that_did_not_pass_or_is_not_found_is_told() {
    let lines = [
        "        PASS [   0.412s] ( 1/3) a::it serve::one",
        "        LEAK [   0.412s] (2/3) a serve::two",
        "        FAIL [   0.412s] (3/3) a::it serve::three",
        "     Summary [   1.000s] 3 tests run: 2 passed (1 leaky), 1 failed, 9 skipped",
    ];
    let ran: BTreeSet<_> = lines.iter().filter_map(|l| passed(l)).collect();
    let tests = |names: &[&str]| -> BTreeSet<_> {
        let named = |n: &&str| ("a".to_owned(), format!("serve::{n}"));
        names.iter().map(named).collect()
    };
    assert_eq!(ran, tests(&["one", "two"]));
    assert!(amiss(&tests(&["one", "two"]), &ran, 2, None).is_empty());
    let left = amiss(&tests(&["one", "two", "three"]), &ran, 3, None);
    assert_eq!(left[0], "did not run and pass: a serve::three");
    assert!(
        left[1].starts_with("2 tests that need a sandbox ran"),
        "{left:?}"
    );
    // One that is found no more, and one that ran beside them.
    assert_eq!(amiss(&tests(&["one"]), &ran, 2, None).len(), 1);
    // Every test passed, and the runner failed all the same.
    let failed = Some("exit status: 100".to_owned());
    assert_eq!(
        amiss(&tests(&["one", "two"]), &ran, 2, failed),
        ["cargo nextest: exit status: 100"]
    );
}

#[test]
fn a_run_that_requires_no_sandbox_is_refused() {
    assert_eq!(required(Some("1")), Ok(()));
    for said in [None, Some(""), Some("0"), Some("true")] {
        assert!(required(said).is_err_and(|e| e.contains(MUST)), "{said:?}");
    }
}

/// No function names the variable there, so no test that reads it is found.
#[test]
fn the_name_outside_a_function_is_a_fault() {
    let read = "#[test] fn reads() { let _ = std::env::var(NAME); }";
    for loose in [
        "const NAME: &str = \"MW_REQUIRE_SANDBOX\";",
        "mod names { pub static NAME: &str = \"MW_REQUIRE_SANDBOX\"; }",
        "trait T { fn declared(); const NAME: &str = \"MW_REQUIRE_SANDBOX\"; }",
        "macro_rules! must { () => { std::env::var(\"MW_REQUIRE_SANDBOX\") } }",
    ] {
        let file = ("crates/a/src/lib.rs".to_owned(), format!("{loose} {read}"));
        let said = asking(&[file]).unwrap_err();
        assert!(said.starts_with("crates/a/src/lib.rs: "), "{loose}: {said}");
    }
    // In a function it is that function's, and in a comment it is nobody's.
    let within = "/// `MW_REQUIRE_SANDBOX=1` makes it a failure.
        #[test] fn asks() { const NAME: &str = \"MW_REQUIRE_SANDBOX\"; std::env::var(NAME); }";
    assert_eq!(of(&[("crates/a/src/lib.rs", within)]), ["asks"]);
}
