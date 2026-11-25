//! A person's hold on an issue, as the ticket shows it (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "Holds"): a comment that carries
//! the project marker [`queue::ticket::HOLD`] (`queue::ticket::is_hold`),
//! live until `tehas:ready` is added after it. One whose rest does not read
//! holds too. The millwright reads it here, not in industry's store, so a hold
//! stands without industry too.
//!
//! The rule is `queue::ticket::hold_live`, the one the workshop reads holds
//! with; this only gives it the comments and the approvals of a
//! `WorkItem`, whose markers the adapter's reader took out of each text
//! (1.0's hold comments too, as `industry:hold`).

use queue::ticket::{self, Hold, Said};
use tehas_ports::{Happened, WorkItem};

use crate::facts::{self, APPROVE};

/// The issue's live hold, or `None`.
pub fn live(item: &WorkItem) -> Option<Hold> {
    let read: Vec<(u64, String, &[tehas_ports::Marker], &str)> = facts::comments(item)
        .iter()
        // A hold edited by someone else is not the person's word any more,
        // as the workshop reads it.
        .filter(|c| {
            c.editor
                .as_ref()
                .is_none_or(|e| Some(e) == c.author.as_ref())
        })
        .filter(|c| ticket::is_hold(&c.markers))
        .map(|c| {
            (
                secs(c.created.secs()),
                facts::login(c.author.as_ref()),
                c.markers.as_slice(),
                c.body.as_str(),
            )
        })
        .collect();
    let comments: Vec<Said<'_>> = read
        .iter()
        .map(|(at, author, markers, body)| Said {
            at: *at,
            author,
            markers,
            body,
        })
        .collect();
    // A ready with no time releases nothing: fewer releases only hold more.
    let ready_at = item
        .ticket
        .history
        .items
        .iter()
        .filter(|e| e.what == Happened::Marked(APPROVE))
        .filter_map(|e| e.at.map(|t| secs(t.secs())))
        .max();
    ticket::hold_live(&comments, ready_at)
}

/// One line for the report: `held #<n> by=<login> <reason>`.
pub fn line(number: u64, hold: &Hold) -> String {
    format!("held #{number} by={} {}", hold.by, hold.reason)
}

/// A time before the epoch is the epoch.
fn secs(t: i64) -> u64 {
    u64::try_from(t).unwrap_or(0)
}
