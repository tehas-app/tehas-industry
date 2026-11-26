//! The browser runner: a page that passes passes, one that fails fails the
//! test with its report, and every `*.test.html` of the workspace is run by
//! some test. Without a browser the first three are skipped, as the pages
//! are.

use std::process::Command;
use testing::browser::{find_browser, open_page, run_page, workspace_root};

#[test]
fn a_passing_page_passes_at_its_window_width() {
    let Some(v) = run_page("crates/testing/tests/fixtures/pass.test.html", 390, 700) else {
        return;
    };
    assert_eq!(v.title, "PASS");
    assert_eq!(v.report, "ok    a_frame_ran at 390px");
}

#[test]
fn a_failing_page_gives_its_report() {
    let Some(v) = open_page("crates/testing/tests/fixtures/fail.test.html", 800, 600) else {
        return;
    };
    assert!(!v.passed());
    assert_eq!(v.title, "FAIL");
    assert_eq!(v.report, "FAIL  a_check_that_fails: 1 is not 2");
}

#[test]
fn a_failing_page_fails_the_test() {
    if find_browser().is_none() {
        return;
    }
    let failed = std::panic::catch_unwind(|| {
        run_page("crates/testing/tests/fixtures/fail.test.html", 800, 600);
    })
    .expect_err("a failing page passed");
    let message = failed.downcast_ref::<String>().expect("a message");
    assert!(
        message.contains("a_check_that_fails: 1 is not 2"),
        "{message}"
    );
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
    assert!(pages.len() >= 3, "too few test pages: {pages:?}");
    let tests: String = listed("crates/*/tests/**/*.rs")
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

/// CI names the browser it installs, so the pages run there or the gate
/// fails: a browser that will not start is not a warning and a skip.
#[test]
fn ci_names_the_browser_it_installs() {
    let workflow =
        std::fs::read_to_string(workspace_root().join(".github/workflows/verify.yml")).unwrap();
    let step = workflow
        .split("- name: ")
        .find(|s| s.starts_with("the headless browser"))
        .expect("verify.yml installs a browser");
    let lines: Vec<&str> = step.lines().map(str::trim).collect();
    let named = lines
        .iter()
        .position(|l| *l == r#"echo "INDUSTRY_TEST_BROWSER=$bin" >> "$GITHUB_ENV""#)
        .expect("and names it in INDUSTRY_TEST_BROWSER");
    assert_eq!(
        lines[named - 1],
        r#""$bin" --version"#,
        "after a start that fails the step"
    );
    assert!(
        !step.contains("::warning"),
        "a browser that will not start fails the run, it does not warn"
    );
    // Nothing lets the step go on past a start that failed, or skip it.
    for line in &lines {
        assert!(
            !line.starts_with("continue-on-error:") && !line.starts_with("if:"),
            "the browser step runs on every run and its failure fails the job: {line}"
        );
        assert!(
            !line.contains("set +e") && !line.contains("set +o errexit"),
            "the browser step stops at the first command that fails: {line}"
        );
    }
    // And no later step unsets or renames it before the gate reads it.
    let code: String = workflow
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        code.matches("INDUSTRY_TEST_BROWSER").count(),
        1,
        "only the browser step names INDUSTRY_TEST_BROWSER"
    );
    let gate = workflow
        .split("- name: ")
        .find(|s| s.starts_with("scripts/verify.sh"))
        .expect("verify.yml runs scripts/verify.sh");
    for line in gate.lines().map(str::trim) {
        assert!(
            !line.starts_with("continue-on-error:") && !line.starts_with("if:"),
            "the gate runs on every run and its failure fails the job: {line}"
        );
    }
}

/// A failing page's panic ends with its failed checks, so the gate's tail
/// of a test's output names them however long the report is.
#[test]
fn a_verdict_names_its_failed_checks_last() {
    let mut lines: Vec<String> = (0..60).map(|i| format!("ok    check_{i}")).collect();
    lines.insert(3, "FAIL  the_first: it broke".to_owned());
    lines.push("FAIL  the_last: so did this".to_owned());
    lines.push("2 failed at 390px".to_owned());
    let v = testing::browser::Verdict {
        title: "FAIL".to_owned(),
        report: lines.join("\n"),
    };
    assert_eq!(
        v.failed(),
        "failed:\nFAIL  the_first: it broke\nFAIL  the_last: so did this"
    );
    let none = testing::browser::Verdict {
        title: "FAIL".to_owned(),
        report: "ok    one\n1 failed at 390px".to_owned(),
    };
    assert_eq!(none.failed(), "no check said FAIL");
}
