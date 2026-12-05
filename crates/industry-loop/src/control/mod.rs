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

pub(crate) mod refresh;
mod sandbox;

pub use refresh::{
    Answer as RefreshAnswer, Ask, Busy, By, Closing, HOLD_WARN_AFTER, Held, Line, Open, Outcome,
    RECHECK, RETRIES, RETRY_AFTER, Record, Records, decide, hold, settle,
};

pub use sandbox::{Life, Rescue, Rescues, Use, life};

use decision::{Allowance, Factory, Priority, Report, Seconds, Why};
use factory_api::{LimitSet, Status};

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
/// stale. A down factory keeps what runs and starts nothing.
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
            disk_held: false,
            wip: None,
            waiting_review: None,
            // The loop sets the last count known: as for the cycles, a
            // factory that does not answer still counts its sandboxes.
            sandboxes: 0,
        };
    };
    let running = u32::try_from(s.running.len()).unwrap_or(u32::MAX);
    let report = (!s.stale).then(|| Report {
        // A limit that lasts until cleared starts nothing more, as a
        // pause does, and the loop does not replace it. Nor one in a
        // state industry does not know, which may hold the factory.
        paused: s.is_paused() || s.limit.lasts() || !limit_known(&s.limit),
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
        disk_held: false,
        wip: None,
        waiting_review: None,
        // Unread, the loop sets the last count known, as for a silent
        // factory.
        sandboxes: s
            .sessions
            .as_ref()
            .map_or(0, |l| u32::try_from(l.len()).unwrap_or(u32::MAX)),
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
pub fn limit_known(limit: &factory_api::Limit) -> bool {
    factory_api::KnownLimitState::try_from(limit.state).is_ok()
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
        reason: Some(reason(allowance.why).to_owned()),
    })
}

/// The hold reason the factory shows, from the industry's side.
pub fn reason(why: Why) -> &'static str {
    match why {
        Why::Down => "industry: no fresh status from this factory",
        Why::Paused => "industry: paused",
        Why::NothingWaiting => "industry: nothing waiting",
        Why::AtOwnLimit => "industry: at its own limits",
        Why::WipFull => "industry: cycles and pull requests awaiting review fill its wip",
        Why::Given => "industry: room given",
        Why::WaitingLimit => "industry: room given after the waiting limit",
        Why::Priority => "industry: held for a higher-priority project",
        Why::PoolFull => "industry: the pool is full",
        Why::BudgetSpent => "industry: token budget spent",
        Why::DiskHeld => "industry: the host's disk is over its hold line",
    }
}
