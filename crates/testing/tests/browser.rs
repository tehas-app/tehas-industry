//! The browser runner: a page that passes passes, one that fails fails the
//! test with its report, and every `*.test.html` of the workspace is run by
//! some test.

use std::process::Command;
use testing::browser::{open_page, run_page, workspace_root};

#[test]
fn a_passing_page_passes_at_its_window_width() {
    let v = run_page("crates/testing/tests/fixtures/pass.test.html", 390, 700);
    assert_eq!(v.title, "PASS");
    assert_eq!(v.report, "ok    a_frame_ran at 390px");
}

#[test]
fn a_failing_page_gives_its_report() {
    let v = open_page("crates/testing/tests/fixtures/fail.test.html", 800, 600);
    assert!(!v.passed());
    assert_eq!(v.title, "FAIL");
    assert_eq!(v.report, "FAIL  a_check_that_fails: 1 is not 2");
}

#[test]
#[should_panic(expected = "a_check_that_fails: 1 is not 2")]
fn a_failing_page_fails_the_test() {
    run_page("crates/testing/tests/fixtures/fail.test.html", 800, 600);
}

/// A new page that no test opens would be another page the gate never runs.
#[test]
fn every_test_page_is_run_by_a_test() {
    let root = workspace_root();
    let listed = |pattern: &str| -> Vec<String> {
        let out = Command::new("git")
            .args([
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                pattern,
            ])
            .current_dir(&root)
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git ls-files failed");
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect()
    };
    let pages: Vec<String> = listed("*.test.html")
        .into_iter()
        .filter(|p| !p.starts_with("crates/testing/tests/fixtures/"))
        .collect();
    assert!(pages.len() >= 4, "too few test pages: {pages:?}");
    let tests: String = listed("crates/*/tests/*.rs")
        .iter()
        .filter_map(|f| std::fs::read_to_string(root.join(f)).ok())
        .collect();
    for page in pages {
        assert!(
            tests.contains(&format!("\"{page}")),
            "{page} is opened by no test under crates/*/tests"
        );
    }
}
