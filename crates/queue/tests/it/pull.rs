//! The state label of a factory's pull request, tehas-industry#1004.

use std::collections::BTreeSet;

use queue::pull::{Mark, STATE_LABELS, bare, issue_of, mark, wanted};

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

const AWAITING: &str = "tehas:awaiting-merge";

#[test]
fn the_pull_request_carries_the_issues_state_label() {
    assert_eq!(wanted(&labels(&[RUNNING]), &labels(NONE)), Some(RUNNING));
    assert_eq!(wanted(&labels(&[NEEDS]), &labels(NONE)), Some(NEEDS));
    assert_eq!(wanted(&labels(&[AWAITING]), &labels(NONE)), Some(AWAITING));
    assert_eq!(wanted(&labels(NONE), &labels(NONE)), None);
    assert_eq!(wanted(&labels(&["tehas:ready"]), &labels(NONE)), None);
}

#[test]
fn a_running_cycle_wins_over_a_park() {
    assert_eq!(
        wanted(&labels(&[RUNNING, NEEDS]), &labels(NONE)),
        Some(RUNNING)
    );
}

#[test]
fn a_refresh_alone_adds_no_label() {
    assert_eq!(wanted(&labels(&[NEEDS]), &labels(&[REFRESHING])), None);
    assert_eq!(wanted(&labels(&[AWAITING]), &labels(&[REFRESHING])), None);
}

#[test]
fn a_park_wins_over_a_stale_awaiting_merge() {
    assert_eq!(
        wanted(&labels(&[NEEDS, AWAITING]), &labels(NONE)),
        Some(NEEDS)
    );
}

#[test]
fn labels_on_the_pull_request_itself_do_not_count() {
    assert_eq!(
        wanted(&labels(NONE), &labels(&[RUNNING, NEEDS, AWAITING])),
        None
    );
}

#[test]
fn every_wanted_label_is_a_state_label() {
    for issue in [&[RUNNING][..], &[NEEDS], &[AWAITING]] {
        let w = wanted(&labels(issue), &labels(NONE)).unwrap();
        assert!(STATE_LABELS.contains(&w), "{w}");
    }
}

#[test]
fn the_old_prefixes_come_off() {
    for old in [
        "WIP: fix: x",
        "HALT: fix: x",
        "STUCK: fix: x",
        "WIP: STUCK: HALT: fix: x",
    ] {
        assert_eq!(bare(old), "fix: x");
    }
    assert_eq!(bare("fix: x"), "fix: x");
}

#[test]
fn only_a_prefix_at_the_start_counts() {
    assert_eq!(bare("fix WIP: x"), "fix WIP: x");
    assert_eq!(bare("WIPE: x"), "WIPE: x");
    assert_eq!(bare("WIP:x"), "WIP:x");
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
