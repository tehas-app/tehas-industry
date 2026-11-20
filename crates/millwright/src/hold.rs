//! A person's hold on an issue, as GitHub shows it (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "Holds"): a comment that begins
//! with [`queue::ticket::HOLD_MARKER`] (`queue::ticket::is_hold_comment`),
//! live until `tehas:ready` is added after it. One whose rest does not read
//! holds too. The millwright reads it here, not in industry's store, so a hold
//! stands without industry too.
//!
//! The rule is `queue::ticket::hold_live`, the one the workshop reads holds with;
//! this only turns millwright's [`Issue`] into its inputs.

use chrono::DateTime;
use queue::ticket::{self, Hold};

use crate::facts::{EventKind, Issue, READY};

/// The issue's live hold, or `None`. An `Err` when a time on a hold comment
/// does not read: the caller treats that as held (rule 2), since a hold whose
/// time is unknown cannot be shown to be released.
pub fn live(issue: &Issue) -> Result<Option<Hold>, String> {
    let mut comments = Vec::new();
    for c in &issue.comments {
        // A hold edited by someone else is not the person's word any more,
        // as the workshop reads it.
        if c.editor.as_ref().is_some_and(|e| *e != c.author) {
            continue;
        }
        if !ticket::is_hold_comment(&c.body) {
            continue;
        }
        let at = seconds(&c.at).ok_or_else(|| {
            format!(
                "#{}: the time of hold comment {} does not read: {:?}",
                issue.number, c.id, c.at
            )
        })?;
        comments.push((at, c.author.as_str(), c.body.as_str()));
    }
    // A ready whose time does not read releases nothing: fewer releases only
    // hold more.
    let ready_at = issue
        .events
        .iter()
        .filter(|e| e.kind == EventKind::Labeled(READY.into()))
        .filter_map(|e| seconds(&e.at))
        .max();
    Ok(ticket::hold_live(&comments, ready_at))
}

/// One line for the report: `held #<n> by=<login> <reason>`.
pub fn line(number: u64, hold: &Hold) -> String {
    format!("held #{number} by={} {}", hold.by, hold.reason)
}

fn seconds(at: &str) -> Option<u64> {
    let t = DateTime::parse_from_rfc3339(at).ok()?.timestamp();
    u64::try_from(t).ok()
}
