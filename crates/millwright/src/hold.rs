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

use std::collections::BTreeSet;
use std::path::Path;

use queue::login::same_login;
use queue::ticket::{self, Hold, Said};
use tehas_ports::{Happened, Identity, Login, Outcome, Standing, WorkItem};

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
        .filter(|e| e.what == Happened::Marked(APPROVE) && ticket::releases(e.by.as_ref()))
        .filter_map(|e| e.at.map(|t| secs(t.secs())))
        .max();
    ticket::hold_live(&comments, ready_at)
}

/// The most accounts one read of an issue asks about; a hold of one past
/// them counts.
const ASKED_MAX: usize = 20;

/// The accounts that hold `item` and whose hold does not count, in lower
/// case: none of `allowed`, and `who` said they may not set labels. One that
/// could not be asked about counts.
pub fn strangers(item: &WorkItem, allowed: &[String], who: &mut dyn Identity) -> BTreeSet<String> {
    let mut found = ticket::holders(item);
    found.retain(|l| !allowed.iter().any(|a| same_login(a, l)));
    let asked = found.into_iter().take(ASKED_MAX);
    asked.filter(|l| may_not_label(who, l)).collect()
}

/// Whether the site says that `login` may not set labels in the project.
fn may_not_label(who: &mut dyn Identity, login: &str) -> bool {
    let standing = match who.account_by_login(&Login::new(login)).map(|a| a.id) {
        Ok(Some(id)) => who.standing(&id),
        Ok(None) => return true,
        Err(o) => Err(o),
    };
    matches!(standing, Ok(s) if s < Standing::Triage) || standing == Err(Outcome::NotFound)
}

/// The accounts the factory of `repo` takes work from, by the `instance.env`
/// in `dir`, its folder of the settings (`MW_SETTINGS_DIR`). None when they
/// cannot be read or are another repository's: every hold counts then.
pub fn allowed(dir: Option<&Path>, repo: &str) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(dir?.join("instance.env")).ok()?;
    let is = settings::instance_in_env(&text);
    let ours = is.repo.eq_ignore_ascii_case(repo) && !is.labellers.is_empty();
    ours.then_some(is.labellers)
}

/// One line for the report: `held #<n> by=<login> <reason>`.
pub fn line(number: u64, hold: &Hold) -> String {
    format!("held #{number} by={} {}", hold.by, hold.reason)
}

/// A time before the epoch is the epoch.
fn secs(t: i64) -> u64 {
    u64::try_from(t).unwrap_or(0)
}
