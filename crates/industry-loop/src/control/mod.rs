//! The loop's pure parts (spec, "The loop"): what a factory's
//! `tehas status --json` means for the decision, and which
//! `tehas limit set` an allowance becomes and when it is sent. No network,
//! clock or files: the loop passes them in.
//!
//! `refresh` decides which pull requests the loop asks a factory to refresh.
//! It is crate-private: what a reader names from it is named here, and its
//! `Answer`, which this module's own `Answer` would shadow, is spelled
//! `RefreshAnswer`, as the loop's turn has long called it.
//!
//! `sandbox` holds a sandbox's one rule for life and the rescue branches
//! kept for a person's next login (#1849); its names are named here.

#[cfg(kani)]
mod proofs;

pub(crate) mod refresh;
mod sandbox;

pub use refresh::{
    Answer as RefreshAnswer, Ask, Busy, By, Closing, HOLD_WARN_AFTER, Held, Line, Open, Outcome,
    RECHECK, RETRIES, RETRY_AFTER, Record, Records, decide, hold, settle,
};

pub use sandbox::{Life, Rescue, Rescues, Use, life};

use chrono::{DateTime, Utc};
use decision::{Allowance, Factory, Priority, Report, Seconds, Theirs, Why};
use factory_api::{Limit, LimitSet, LimitState, Status};

/// How often the loop runs.
pub const PERIOD: Seconds = 30;
/// A limit lasts three loop periods, so a loop that stops lets it expire.
pub const LIMIT_FOR: u32 = 3 * PERIOD as u32;
/// Every factory's limit is refreshed at least this often.
pub const REFRESH: Seconds = 60;

/// What the loop got when it asked a factory for its status.
pub enum Answer<'a> {
    Status(&'a Status),
    /// No answer, or one that did not parse.
    None,
}

/// A factory as the decision sees it. `known_running` is the running count
/// from the last answer, used when this one has none: a factory that does
/// not answer still counts its cycles against the ceiling.
///
/// The factory is down (no report) when it did not answer or answered
/// stale, or could not read which cycles run. A down factory keeps what runs
/// and starts nothing. Of one that lists some of its cycles only, the last
/// count known stands where it is the higher.
pub fn observe(
    name: &str,
    priority: Priority,
    answer: Answer<'_>,
    known_running: u32,
    budget_spent: bool,
) -> Factory {
    let Answer::Status(s) = answer else {
        return Factory {
            name: name.to_owned(),
            priority,
            running: known_running,
            report: None,
            budget_spent,
            disk_held: None,
            wip: None,
            waiting_review: None,
            // The loop sets the last count known: as for the cycles, a
            // factory that does not answer still counts its sandboxes.
            sandboxes: 0,
            theirs: None,
        };
    };
    let running = running(s, known_running);
    let report = s.lists_every_cycle().then(|| Report {
        // A limit that lasts until cleared starts nothing more, as a
        // pause does, and the loop does not replace it. Nor one in a
        // state industry does not know, which may hold the factory, nor
        // one the factory cannot read, which holds every start.
        paused: s.is_paused()
            || s.limit.lasts()
            || s.limit.state == LimitState::Unreadable
            || !limit_known(&s.limit),
        // The queue unread is nothing known to be waiting.
        waiting: s.demand.as_ref().map_or(0, |d| d.waiting),
        // tehas says only how many wait, not which of them it could
        // start, so every issue in line counts as startable. A factory
        // whose line all waits on a person then reads as stuck rather
        // than busy, which is the report a person can act on.
        startable: s.demand.as_ref().map_or(0, |d| d.waiting),
        room: s.room.and_then(|r| r.least()),
        last_start: s.last_start().map(|t| t.timestamp()),
    });
    Factory {
        name: name.to_owned(),
        priority,
        running,
        report,
        budget_spent,
        disk_held: None,
        wip: None,
        waiting_review: None,
        // Unread, the loop sets the last count known, as for a silent
        // factory.
        sandboxes: s
            .sessions
            .as_ref()
            .map_or(0, |l| u32::try_from(l.len()).unwrap_or(u32::MAX)),
        // The loop sets it, from the limit the factory itself showed.
        theirs: None,
    }
}

/// The last limit sent to a factory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sent {
    pub cycles: u32,
    pub plan: bool,
    pub at: Seconds,
}

/// Whether industry knows the state of `limit`. A state it does not know
/// may hold the factory: such a factory is left alone, as one held until
/// cleared, starts nothing in the decision, and gets no limit. The known
/// states are named once, in `factory_api::KnownLimitState`: a state
/// `LimitState` names later stays unknown until that list takes it too.
pub fn limit_known(limit: &Limit) -> bool {
    factory_api::KnownLimitState::try_from(limit.state).is_ok()
}

/// Where a limit was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadFrom {
    /// `tehas limit --json`: the limit the factory obeys, with its reason.
    Factory,
    /// The copy in its status, without the reason.
    Copy,
}

/// Why the loop leaves a factory's limit as it is and sends none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// It stands until cleared: a drain, or a person's.
    Cleared,
    /// It ends then, and industry did not set it. The loop takes over in its
    /// first turn after that.
    Until(DateTime<Utc>),
    /// The factory cannot read its limit file, so it starts nothing until a
    /// person clears the limit or sets it again.
    Unreadable,
    /// It is in a state industry does not know.
    Unknown,
}

/// Whether `limit`, read at `now`, stands against the loop. None is a limit
/// the loop set itself, an expired one, or none at all.
///
/// The loop knows its own limits by their reason ([`Why::wrote`]), which
/// only `tehas limit --json` shows: there a limit with no reason, or
/// another, is not industry's. The copy in the status holds no reason, so a
/// limit read from there is not industry's only when it ends later than any
/// the loop sends; the one period more is for a clock a little off.
pub fn stands(limit: &Limit, from: ReadFrom, now: Seconds) -> Option<Stands> {
    if !limit_known(limit) {
        return Some(Stands::Unknown);
    }
    match (limit.state, limit.until) {
        (LimitState::Unreadable, _) => Some(Stands::Unreadable),
        (LimitState::Ok, None) => Some(Stands::Cleared),
        (LimitState::Ok, Some(until)) => {
            let ours = match (&limit.reason, from) {
                (Some(reason), _) => Why::wrote(reason),
                (None, ReadFrom::Factory) => false,
                (None, ReadFrom::Copy) => {
                    until.timestamp() - now <= Seconds::from(LIMIT_FOR) + PERIOD
                }
            };
            (!ours).then_some(Stands::Until(until))
        }
        _ => None,
    }
}

/// How many cycles of the factory count as running: those it lists, and where
/// the list is not whole the last count `known`, when that is the higher.
fn running(status: &Status, known: u32) -> u32 {
    let listed = u32::try_from(status.running.len()).unwrap_or(u32::MAX);
    if status.lists_every_cycle() {
        listed
    } else {
        listed.max(known)
    }
}

/// What the factory of `status` may start under the limit it holds, which
/// industry did not set: the limit's cycles less those running, no more than
/// the factory's own caps leave room for and, while its status is fresh, no
/// more than the issues in line, and none while it is paused. So a limit far
/// above what the factory can use takes no more of the pool than it can use.
/// A queue that did not read bounds nothing. `known_running` is the last count
/// known, as for [`observe`].
pub fn theirs(status: &Status, known_running: u32) -> Theirs {
    let running = running(status, known_running);
    let mut starts = status
        .limit
        .cycles
        .unwrap_or(u32::MAX)
        .saturating_sub(running)
        .min(status.room.and_then(|r| r.least()).unwrap_or(u32::MAX));
    if !status.stale {
        starts = starts.min(status.demand.as_ref().map_or(u32::MAX, |d| d.waiting));
        if status.is_paused() {
            starts = 0;
        }
    }
    Theirs {
        starts,
        plan: status.limit.plan.unwrap_or(true),
    }
}

/// The limit to send now, or none when the factory holds the same one and
/// it was sent less than `REFRESH` ago.
pub fn limit_to_send(allowance: &Allowance, last: Option<Sent>, now: Seconds) -> Option<LimitSet> {
    let fresh = last.is_some_and(|l| {
        l.cycles == allowance.cycles
            && l.plan == allowance.plan
            && now - l.at < REFRESH
            && now >= l.at
    });
    (!fresh).then(|| LimitSet {
        cycles: allowance.cycles,
        plan: allowance.plan,
        for_seconds: LIMIT_FOR,
        reason: Some(allowance.why.reason().to_owned()),
    })
}
