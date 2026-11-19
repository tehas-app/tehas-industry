//! How many writes one pass makes to the tracker. The factories of an
//! industry share one GitHub App, and its rate limit is shared too: turning
//! a project's tickets managed would otherwise write a milestone, a type or
//! a link on every open ticket in one pass. Each pass writes the first part
//! of what it would, and the next pass, reading the tracker again, writes
//! more.
//!
//! Pure (AGENTS.md rule 4).

/// The most writes one pass of one factory makes, of each kind: the
/// milestones pass's strays (one pass in five minutes), and the issue
/// fields (one write in [`FIELDS_EVERY_SECS`], see [`may_write`]).
pub const WRITES_PER_PASS: usize = 20;

/// The shortest time between two passes that write the issue fields, in
/// seconds. A sync runs on every event and every person's move, as often as
/// every 30 seconds; the fields write at most [`WRITES_PER_PASS`] in each
/// window of this length.
pub const FIELDS_EVERY_SECS: i64 = 120;

/// Whether the issue fields may be written at `now`, given when they were
/// last written (or tried), both in seconds since the epoch. A clock that
/// went back counts as a window not yet over.
pub fn may_write(last: Option<i64>, now: i64) -> bool {
    last.is_none_or(|t| now >= t.saturating_add(FIELDS_EVERY_SECS))
}

/// The shortest time between two syncs of one factory's queue that no
/// person asked for, in seconds. The timer and the factory's events share
/// it: a batch of events read every 30 seconds would otherwise read every
/// open issue again each time, and that read is most of what the App's
/// shared GraphQL budget goes to.
pub const SYNC_FLOOR_SECS: i64 = 120;

/// What asks for a sync of a factory's queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// A person's press, or a write of industry's own the page shows: the
    /// sync runs at once.
    Press,
    /// A batch of the factory's events.
    Event,
    /// The sync's own period.
    Timer,
}

/// How many seconds from `now` a sync that `asked` asks for waits, given
/// when the last sync began (`last`), both in seconds since the epoch. A
/// press waits for nothing; an event or the timer waits until
/// [`SYNC_FLOOR_SECS`] have gone by since the last sync began. A clock that
/// went back counts as a window not yet over, and waits no longer than one.
pub fn sync_wait(last: Option<i64>, now: i64, asked: Asked) -> i64 {
    match (asked, last) {
        (Asked::Press, _) | (_, None) => 0,
        (_, Some(t)) => t
            .saturating_add(SYNC_FLOOR_SECS)
            .saturating_sub(now)
            .clamp(0, SYNC_FLOOR_SECS),
    }
}

/// The first of `writes`, in their order, whose costs add up to at most
/// `budget`. A write that alone costs more than the budget is taken when it
/// comes first, so it is never put off for good. The rest wait for the next
/// pass.
pub fn first<T>(writes: Vec<T>, cost: impl Fn(&T) -> usize, budget: usize) -> Vec<T> {
    let mut spent = 0;
    let mut out = Vec::new();
    for w in writes {
        let c = cost(&w);
        if !out.is_empty() && spent + c > budget {
            break;
        }
        spent += c;
        out.push(w);
        if spent >= budget {
            break;
        }
    }
    out
}
