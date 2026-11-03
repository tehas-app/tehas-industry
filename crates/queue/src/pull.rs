//! What a factory's pull request says in its title: the rule of
//! tehas-app/tehas#1179, which belongs to tehas. Pure, so the millwright,
//! which keeps the prefixes until a factory does, and the chat's queue read
//! one rule.

use std::collections::BTreeSet;

const RUNNING: &str = "tehas:running";
const REFRESHING: &str = "tehas:refreshing";
const NEEDS_PERSON: &str = "needs-human-attention";

const WIP: &str = "WIP: ";
const HALT: &str = "HALT: ";
/// What `HALT: ` was called before; it comes off and is never written.
const OLD_HALT: &str = "STUCK: ";
const CYCLE_BRANCH: &str = "feature/issue-";

/// Which prefix a pull request's state asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A cycle works on it.
    Wip,
    /// No cycle runs, and it needs someone.
    Halt,
    /// No prefix: ok to merge.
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

/// `title` with the prefix `mark` asks for and no other.
pub fn titled(title: &str, mark: Mark) -> String {
    let mut bare = title;
    while let Some(rest) = bare
        .strip_prefix(WIP)
        .or_else(|| bare.strip_prefix(HALT))
        .or_else(|| bare.strip_prefix(OLD_HALT))
    {
        bare = rest;
    }
    match mark {
        Mark::Wip => format!("{WIP}{bare}"),
        Mark::Halt => format!("{HALT}{bare}"),
        Mark::Clear => bare.to_owned(),
    }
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
