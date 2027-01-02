//! What a factory's pull request carries as its state: the label of its
//! linked issue's state, by the same name (tehas-industry#1004). Pure, so the
//! millwright, which writes the labels, and the chat's queue read one rule.
//! The `WIP: ` / `HALT: ` title prefixes this replaces only come off.

use std::collections::BTreeSet;

use crate::ticket::{AWAITING_MERGE, NEEDS_PERSON, REFRESHING, RUNNING};

/// The prefixes titles carried before the labels; they come off and are
/// never written.
const OLD_PREFIXES: [&str; 3] = ["WIP: ", "HALT: ", "STUCK: "];
/// What a branch of the factory's own is called before its issue's number and nothing after it:
/// a lean cycle's, by the driver, and the draft of what a stopped cycle left (`tehas finish`).
const OWN_BRANCHES: [&str; 2] = ["lean/issue-", "finish/issue-"];
/// The branch of a cycle before tehas 2.4, which may have words after the number.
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

/// The marks a pull request's state is said with, tehas-ports' words for
/// [`STATE_LABELS`], in the same order. Only these go on or come off.
pub const STATE_MARKS: [tehas_ports::Mark; 3] = [
    tehas_ports::Mark::State(tehas_ports::State::Running),
    tehas_ports::Mark::State(tehas_ports::State::NeedsPerson),
    tehas_ports::Mark::State(tehas_ports::State::AwaitingMerge),
];

/// [`mark`], on the marks the ports read (I4 slice 16): the one rule, for
/// a caller that holds marks, not labels.
pub fn mark_of(issue: &[tehas_ports::Mark], pull: &[tehas_ports::Mark]) -> Mark {
    use tehas_ports::{Mark as M, State};
    let has = |marks: &[M], s: State| marks.contains(&M::State(s));
    if has(issue, State::Running) || has(pull, State::Refreshing) {
        Mark::Wip
    } else if has(issue, State::NeedsPerson) {
        Mark::Halt
    } else {
        Mark::Clear
    }
}

/// [`wanted`], on the marks the ports read: one of [`STATE_MARKS`], or
/// None.
pub fn wanted_of(
    issue: &[tehas_ports::Mark],
    pull: &[tehas_ports::Mark],
) -> Option<tehas_ports::Mark> {
    let [running, needs, awaiting] = STATE_MARKS;
    match mark_of(issue, pull) {
        Mark::Wip => issue.contains(&running).then_some(running),
        Mark::Halt => Some(needs),
        Mark::Clear => issue.contains(&awaiting).then_some(awaiting),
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

/// The issue that a branch of the factory's own names: `lean/issue-<n>` and `finish/issue-<n>`,
/// which take no words, or `feature/issue-<n>` and `feature/issue-<n>-<words>`, the names before
/// tehas 2.4. A number as the factory writes one, so none that begins with a zero.
pub fn issue_of(head: &str) -> Option<u64> {
    let own = OWN_BRANCHES.iter().find_map(|b| head.strip_prefix(b));
    let digits = match own {
        Some(rest) => rest,
        None => head.strip_prefix(CYCLE_BRANCH)?.split('-').next()?,
    };
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}
