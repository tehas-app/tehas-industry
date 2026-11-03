//! What the factories finished, for the landing page: the issues GitHub says
//! were closed in the window and the factory's history lines, as foreman's
//! readers bring them back.
//!
//! A read is one factory's closed issues and one factory's history lines, kept
//! with the moment it was made. A read that fails keeps the last good cards
//! and records the failure and its time, so the panel says the read failed and
//! when rather than showing nothing. Cards themselves are drawn by the
//! Achievements epic; this module holds what those readers keep.
//!
//! No token appears in a URL, a log line or an error (rule 5): the reasons
//! here name a verb or a status, never a request that could carry one.

use std::collections::BTreeMap;

use serde_json::Value;

/// The API version the gate's `factory history <p>` names on its answer, which
/// is `factory_api::API` and what `industry`'s `gate_history` prints. Foreman
/// links neither crate, so this is a copy of a value owned elsewhere, and it is
/// read and never trusted: the only answer [`gate_history`] keeps is one that
/// says this number. `tests/achievements.rs` checks the number against what
/// `factory-api` names, so the copy cannot drift unnoticed - a drift would make
/// every read a failed one, and the panel would keep its last lines forever.
pub const GATE_HISTORY_API: u64 = 1;

/// How often both reads run for each of foreman's factories. Closed issues
/// change slowly, and each read is a GraphQL query and a gate call a factory.
pub const ACHIEVEMENTS_EVERY: std::time::Duration = std::time::Duration::from_secs(600);
/// The window the spec's cards cover, in days. The reads reach 8 days back so
/// a card's pulls and history lines are in hand a day before the window's
/// edge.
pub const KEEP_DAYS: i64 = 8;

/// The closed issues of one factory, with the read that failed last when the
/// read did fail. `Vec` rather than `Option` so a failed read cannot be read
/// as a factory with nothing closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closed {
    /// The issues closed since `since` (seconds since the epoch), each as
    /// GitHub gave it: number, title, body, labels, sub-issues, `closedAt`,
    /// `stateReason`, and the merged pull requests that closed it.
    pub issues: Vec<Value>,
    /// The moment the window started, as the read asked for it.
    pub since: i64,
    /// Why the last read failed and when, once it has. The issues above are
    /// then those of the last read that worked.
    pub failed: Option<(String, i64)>,
}

/// One factory's history lines, with the read that failed last when the read
/// did fail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lines {
    /// The lines the gate printed, oldest first, as it printed them. Empty
    /// when the factory has nothing finished in the window.
    pub lines: Vec<Value>,
    /// The gate said the factory has no history at all (no `history` feature,
    /// or its history did not answer). The panel says so in place of hours and
    /// success, never 0 hours.
    pub none: bool,
    /// Why the last read failed and when, once it has. The lines above are
    /// then those of the last read that worked.
    pub failed: Option<(String, i64)>,
}

impl Closed {
    /// The issues of a read that worked.
    pub fn read(issues: Vec<Value>, since: i64) -> Closed {
        Closed {
            issues,
            since,
            failed: None,
        }
    }

    /// A read that failed, keeping `last` (the last good read, or None before
    /// the first).
    pub fn failed(why: String, at: i64, last: Option<&Closed>) -> Closed {
        Closed {
            issues: last.map(|l| l.issues.clone()).unwrap_or_default(),
            since: last.map_or(0, |l| l.since),
            failed: Some((why, at)),
        }
    }

    /// Whether the page has any issues to draw: a failed read of a factory
    /// never read has none.
    pub fn has(&self) -> bool {
        !self.issues.is_empty() || self.failed.is_none()
    }
}

impl Lines {
    pub fn read(lines: Vec<Value>, none: bool) -> Lines {
        Lines {
            lines,
            none,
            failed: None,
        }
    }

    pub fn failed(why: String, at: i64, last: Option<&Lines>) -> Lines {
        Lines {
            lines: last.map(|l| l.lines.clone()).unwrap_or_default(),
            none: last.is_some_and(|l| l.none),
            failed: Some((why, at)),
        }
    }

    pub fn has(&self) -> bool {
        !self.lines.is_empty() || self.none || self.failed.is_none()
    }
}

/// What the page keeps of one factory: the last good read of each kind, each
/// with its own failure, so a factory whose GitHub read failed still shows the
/// hours its history gave, and the other way round. `None` is the state before
/// the factory's first pass, when the page has nothing to say about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub factories: BTreeMap<String, Factory>,
}

/// What the page keeps of one factory, and when each read was made. `None`
/// for each is the state before the factory's first pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Factory {
    pub closed: Option<Closed>,
    /// When the closed issues were read (seconds since the epoch).
    pub closed_at: Option<i64>,
    pub history: Option<Lines>,
    pub history_at: Option<i64>,
}

impl Kept {
    /// `factory`'s closed issues, read at `closed_at`, replacing the last
    /// read and its failure.
    pub fn set_closed(&mut self, factory: &str, closed: Closed, closed_at: i64) {
        let f = self.factories.entry(factory.to_owned()).or_default();
        f.closed = Some(closed);
        f.closed_at = Some(closed_at);
    }

    /// The closed-issue read of `factory` failed: the last good read stays,
    /// with why and when.
    pub fn closed_failed(&mut self, factory: &str, why: String, at: i64) {
        let f = self.factories.entry(factory.to_owned()).or_default();
        f.closed = Some(Closed::failed(why, at, f.closed.as_ref()));
        if f.closed_at.is_none() {
            f.closed_at = Some(at);
        }
    }

    /// `factory`'s history lines, as the gate printed them at `history_at`.
    pub fn set_history(&mut self, factory: &str, lines: Lines, history_at: i64) {
        let f = self.factories.entry(factory.to_owned()).or_default();
        f.history = Some(lines);
        f.history_at = Some(history_at);
    }

    /// The history read of `factory` failed: the last good read stays, with
    /// why and when.
    pub fn history_failed(&mut self, factory: &str, why: String, at: i64) {
        let f = self.factories.entry(factory.to_owned()).or_default();
        f.history = Some(Lines::failed(why, at, f.history.as_ref()));
        if f.history_at.is_none() {
            f.history_at = Some(at);
        }
    }

    /// The oldest of the two reads of `factory`, for the panel's "read N
    /// ago": neither number is newer than the page's claim. None before the
    /// factory's first pass.
    pub fn age_of(&self, factory: &str) -> Option<i64> {
        let f = self.factories.get(factory)?;
        match (f.closed_at, f.history_at) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Whether the page has anything of `factory` to draw.
    pub fn known(&self, factory: &str) -> bool {
        self.factories.get(factory).is_some_and(|f| {
            f.closed.as_ref().is_some_and(Closed::has) || f.history.as_ref().is_some_and(Lines::has)
        })
    }
}

/// What the gate's `factory history <p>` printed: its lines, or the fact that
/// the factory has no history. Anything else it printed is not this answer,
/// and the caller keeps the last read rather than guessing. A missing `lines`
/// is the third case, not the second: the key must be there to mean a factory
/// with no history, since a `Value` answers `Null` for a key it has not got.
///
/// The exit code is not the answer, so the body is asked for the gate's API
/// version before any of it is believed - as `industry/src/history.rs` does
/// for the answer it reads from the factory. A wrapper, an older gate or a
/// host fault that prints `lines: null` on exit 1 for a reason that is not
/// "this factory has no history" must read as a failed read: the alternative
/// is a panel that says a factory finished nothing when the read in fact gave
/// nothing readable.
pub fn gate_history(answer: &Value) -> Option<Lines> {
    let answer = answer.as_object()?;
    if answer.get("api").and_then(Value::as_u64) != Some(GATE_HISTORY_API) {
        return None;
    }
    let lines = answer.get("lines")?;
    match lines {
        Value::Null => Some(Lines::read(Vec::new(), true)),
        Value::Array(lines) => Some(Lines::read(lines.clone(), false)),
        _ => None,
    }
}

/// The seconds since the epoch of `at` minus the window: the moment from
/// which GitHub's closed issues are read, so the cards' 7 days always have
/// their 8th day behind them.
pub fn since(now: i64) -> i64 {
    now.saturating_sub(KEEP_DAYS * 86_400)
}
