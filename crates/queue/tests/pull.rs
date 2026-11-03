//! The title rule of a factory's pull request, tehas-app/tehas#1179.

use std::collections::BTreeSet;

use queue::pull::{Mark, issue_of, mark, titled};

fn labels<'a>(names: &[&'a str]) -> BTreeSet<&'a str> {
    names.iter().copied().collect()
}

const NONE: &[&str] = &[];
const RUNNING: &str = "tehas:running";
const REFRESHING: &str = "tehas:refreshing";
const NEEDS: &str = "needs-human-attention";

#[test]
fn a_running_issue_or_a_refreshing_pull_request_is_wip() {
    assert_eq!(mark(&labels(&[RUNNING]), &labels(NONE)), Mark::Wip);
    assert_eq!(mark(&labels(NONE), &labels(&[REFRESHING])), Mark::Wip);
}

#[test]
fn a_cycle_that_runs_is_never_stuck() {
    assert_eq!(mark(&labels(&[RUNNING, NEEDS]), &labels(NONE)), Mark::Wip);
    assert_eq!(mark(&labels(&[NEEDS]), &labels(&[REFRESHING])), Mark::Wip);
}

#[test]
fn needs_human_attention_with_no_cycle_is_stuck() {
    assert_eq!(mark(&labels(&[NEEDS]), &labels(NONE)), Mark::Halt);
}

#[test]
fn nothing_else_marks_a_title() {
    assert_eq!(mark(&labels(NONE), &labels(NONE)), Mark::Clear);
    assert_eq!(
        mark(
            &labels(&["tehas:awaiting-merge"]),
            &labels(&[NEEDS, RUNNING])
        ),
        Mark::Clear,
        "these labels count only where the rule reads them"
    );
}

#[test]
fn each_state_on_a_plain_title() {
    assert_eq!(titled("fix: x", Mark::Wip), "WIP: fix: x");
    assert_eq!(titled("fix: x", Mark::Halt), "HALT: fix: x");
    assert_eq!(titled("fix: x", Mark::Clear), "fix: x");
}

#[test]
fn each_state_on_a_title_with_either_prefix() {
    for old in ["WIP: fix: x", "HALT: fix: x", "STUCK: fix: x"] {
        assert_eq!(titled(old, Mark::Wip), "WIP: fix: x");
        assert_eq!(titled(old, Mark::Halt), "HALT: fix: x");
        assert_eq!(titled(old, Mark::Clear), "fix: x");
    }
}

#[test]
fn a_title_already_right_comes_back_unchanged() {
    for (title, m) in [
        ("WIP: fix: x", Mark::Wip),
        ("HALT: fix: x", Mark::Halt),
        ("fix: x", Mark::Clear),
    ] {
        assert_eq!(titled(title, m), title);
    }
}

#[test]
fn a_prefix_is_never_doubled_and_a_doubled_one_is_mended() {
    assert_eq!(titled("WIP: STUCK: HALT: x", Mark::Halt), "HALT: x");
    assert_eq!(titled("HALT: STUCK: x", Mark::Clear), "x");
}

#[test]
fn only_a_prefix_at_the_start_counts() {
    assert_eq!(titled("fix WIP: x", Mark::Clear), "fix WIP: x");
    assert_eq!(titled("WIPE: x", Mark::Wip), "WIP: WIPE: x");
}

#[test]
fn the_branch_of_a_cycle_names_its_issue() {
    assert_eq!(issue_of("feature/issue-1146-mcp-a-key"), Some(1146));
    assert_eq!(issue_of("feature/issue-7"), Some(7));
    assert_eq!(issue_of("feature/issue-x-7"), None);
    assert_eq!(issue_of("feature/issue-12x"), None);
    assert_eq!(issue_of("takeover/issue-7"), None);
    assert_eq!(issue_of("feature/issue-"), None);
}
