//! What a factory's pull request carries as its state: the label of its
//! linked issue's state, by the same name (tehas-industry#1004). Pure, so the
//! millwright, which writes the labels, and the chat's queue read one rule.
//! The `WIP: ` / `HALT: ` title prefixes this replaces only come off.

use std::collections::BTreeSet;

use crate::ticket::label::{AWAITING_MERGE, NEEDS_PERSON, REFRESHING, RUNNING};

/// The prefixes titles carried before the labels; they come off and are
/// never written.
const OLD_PREFIXES: [&str; 3] = ["WIP: ", "HALT: ", "STUCK: "];
const CYCLE_BRANCH: &str = "feature/issue-";

/// The labels a pull request's state is said with. Only these are added or
/// taken off; any other label on it is left.
pub const STATE_LABELS: [&str; 3] = [RUNNING, NEEDS_PERSON, AWAITING_MERGE];

/// A pull request's state, from its labels and its linked issue's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A cycle works on it.
    Wip,
    /// No cycle runs, and it needs someone.
    Halt,
    /// Neither.
    Clear,
}

/// The mark, from the labels of the linked issue and of the pull request.
pub fn mark(issue: &BTreeSet<&str>, pull: &BTreeSet<&str>) -> Mark {
    if issue.contains(RUNNING) || pull.contains(REFRESHING) {
        Mark::Wip
    } else if issue.contains(NEEDS_PERSON) {
        Mark::Halt
    } else {
        Mark::Clear
    }
}

/// The one state label the pull request should carry, or None. A refresh
/// alone shows as `tehas:refreshing`, which is on the pull request already.
pub fn wanted(issue: &BTreeSet<&str>, pull: &BTreeSet<&str>) -> Option<&'static str> {
    match mark(issue, pull) {
        Mark::Wip => issue.contains(RUNNING).then_some(RUNNING),
        Mark::Halt => Some(NEEDS_PERSON),
        Mark::Clear => issue.contains(AWAITING_MERGE).then_some(AWAITING_MERGE),
    }
}

/// `title` without the old prefixes at its start.
pub fn bare(title: &str) -> &str {
    let mut bare = title;
    while let Some(rest) = OLD_PREFIXES.iter().find_map(|p| bare.strip_prefix(p)) {
        bare = rest;
    }
    bare
}

/// The issue a cycle's branch names: `feature/issue-<n>` or
/// `feature/issue-<n>-<words>`.
pub fn issue_of(head: &str) -> Option<u64> {
    let rest = head.strip_prefix(CYCLE_BRANCH)?;
    let digits = rest.split('-').next()?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}
