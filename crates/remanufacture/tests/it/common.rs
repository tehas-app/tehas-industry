//! Fixtures shared by the modules of this test binary.

use remanufacture::Module;

pub(crate) const DAY: i64 = 86_400;
pub(crate) const NOW: i64 = 1_800_000_000;

/// A module of `lines` lines in one file, last committed `idle_days` ago
/// and referenced by `referenced_by` others.
pub(crate) fn module(path: &str, lines: u64, idle_days: i64, referenced_by: u32) -> Module {
    Module {
        path: path.into(),
        files: 1,
        lines,
        last_commit: Some(NOW - idle_days * DAY),
        recent_commits: 0,
        referenced_by,
    }
}
