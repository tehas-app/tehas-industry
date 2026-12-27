//! How many messages one sender may put.

use crate::{Kind, Put, Refusal, Sender};

/// Seconds since the epoch.
pub type Seconds = i64;

/// Notes one sender may put to one receiver in an hour.
pub const NOTES_AN_HOUR: usize = 10;
/// Notes that may wait for one receiver.
pub const NOTES_WAITING: usize = 50;

const HOUR: Seconds = 60 * 60;
const DAY: Seconds = 24 * HOUR;

/// How many requests a factory may make. The caller says, as no number is
/// decided yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestLimits {
    /// Open at once, from one factory to one other.
    pub open: usize,
    /// New in a day, from one factory.
    pub a_day: usize,
}

/// What was put before, as the caller counted it. A person's press is in
/// none of these.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// When this sender put each of its notes to this receiver.
    pub notes: Vec<Seconds>,
    /// Notes from anyone that wait for this receiver.
    pub waiting: usize,
    /// Open requests from the asking factory to this receiver.
    pub open: usize,
    /// When the asking factory put each of its requests, to anyone.
    pub requests: Vec<Seconds>,
}

/// Which limit a message met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    NotesAnHour,
    NotesWaiting,
    RequestsOpen,
    RequestsADay,
}

/// Whether `m`, put at `now`, stays within the limits. A person's press
/// always does, and so does an answer: an open request waits for it.
pub fn within(
    counts: &Counts,
    limits: &RequestLimits,
    m: &Put,
    now: Seconds,
) -> Result<(), Refusal> {
    if matches!(m.by, Sender::Person { .. }) {
        return Ok(());
    }
    match m.kind() {
        Kind::Note => {
            at_once(counts.waiting, NOTES_WAITING, Limit::NotesWaiting)?;
            in_time(&counts.notes, HOUR, NOTES_AN_HOUR, Limit::NotesAnHour, now)
        }
        Kind::Request => {
            at_once(counts.open, limits.open, Limit::RequestsOpen)?;
            in_time(
                &counts.requests,
                DAY,
                limits.a_day,
                Limit::RequestsADay,
                now,
            )
        }
        Kind::Answer => Ok(()),
    }
}

/// Whether one more fits beside the `there` that stand at once.
fn at_once(there: usize, most: usize, limit: Limit) -> Result<(), Refusal> {
    if there < most {
        Ok(())
    } else {
        Err(Refusal::TooMany { limit, again: None })
    }
}

/// Whether one more fits beside those of `times` in the last `window`.
fn in_time(
    times: &[Seconds],
    window: Seconds,
    most: usize,
    limit: Limit,
    now: Seconds,
) -> Result<(), Refusal> {
    // A time after now, of a clock set back, counts too.
    let since = now.saturating_sub(window);
    let mut recent: Vec<Seconds> = times.iter().copied().filter(|&t| t > since).collect();
    if recent.len() < most {
        return Ok(());
    }
    recent.sort_unstable();
    // There is room again when all but `most` - 1 have left the window.
    let leaves = recent.get(recent.len() - most);
    Err(Refusal::TooMany {
        limit,
        again: leaves.map(|t| t.saturating_add(window)),
    })
}
