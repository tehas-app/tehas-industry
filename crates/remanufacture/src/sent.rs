//! What was sent (issue #658, part 2): the modules a work order went out
//! for, so a module is not sent again until it changes.
//!
//! Pure, like the ranking: the caller reads the record and the trees, and
//! passes them in. A module's identity is the git tree id of its directory
//! at the commit read, so any change under it counts as a change.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Ranked, Seconds};

/// One factory's record of what was sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// The factory the record is for: a record found under another
    /// factory's name is refused.
    pub factory: String,
    /// Per module path, the last time it was sent.
    pub modules: BTreeMap<String, Sent>,
}

/// One module sent as a work order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sent {
    /// The tree id of the module's directory at the commit read.
    pub tree: String,
    /// The commit read.
    pub commit: String,
    /// What the commit was read as: `tag v1.2.3` or `branch main`.
    pub at: String,
    /// The backlog issue it was sent as.
    pub backlog: u64,
    /// When it was recorded.
    pub time: Seconds,
}

/// The entry for `module` while its tree is still `tree`: it was sent, and
/// has not changed since. None when it was never sent or has changed, so it
/// may be sent.
pub fn unchanged<'a>(record: &'a Record, module: &str, tree: &str) -> Option<&'a Sent> {
    record.modules.get(module).filter(|s| s.tree == tree)
}

/// Mark each module of `ranked` that was sent and is unchanged in `trees`
/// (module path to its tree id now) with its backlog issue. A module with
/// no tree in `trees` is not marked: it is never called sent on a guess.
pub fn mark(ranked: &mut [Ranked], record: &Record, trees: &BTreeMap<String, String>) {
    for r in ranked {
        r.sent = trees
            .get(&r.module.path)
            .and_then(|t| unchanged(record, &r.module.path, t))
            .map(|s| s.backlog);
    }
}

/// A backlog issue number: a positive integer in plain digits.
pub fn backlog_number(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|&n| n > 0)
}

/// Whether `path` reads as a module path: [`crate::ROOT`], or a relative
/// directory with no empty, `.` or `..` part. It says nothing of whether
/// the module exists.
pub fn is_module_path(path: &str) -> bool {
    path == crate::ROOT
        || (!path.is_empty()
            && path
                .split('/')
                .all(|p| !p.is_empty() && p != "." && p != ".." && !p.contains('\0')))
}
