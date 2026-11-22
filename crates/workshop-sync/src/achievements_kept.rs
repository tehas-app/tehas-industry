//! What the factories finished, for the landing page: the issues GitHub says
//! were closed in the window and the factory's history lines, as the workshop's
//! readers bring them back.
//!
//! A read is one factory's closed issues and one factory's history lines, kept
//! with the moment it was made. A read that fails keeps the last good cards
//! and records the failure and its time, so the panel says the read failed and
//! when rather than showing nothing. Cards themselves are drawn by the
//! Achievements epic; this module holds what those readers keep.
//!
//! The types here hold what a read gave, and only that: their fields are
//! private, [`Closed::read`] and [`Lines::read`] build a read that worked, and
//! the two `failed` constructors are the readers' own, reached through
//! [`Kept::closed_failed`] and [`Kept::history_failed`] - so a value the panel
//! holds passed [`gate_history`], and a failure never replaces the cards of
//! the last read that worked.
//!
//! No token appears in a URL, a log line or an error (rule 5): the reasons
//! here name a verb or a status, never a request that could carry one.

use std::collections::BTreeMap;

use serde_json::Value;

/// How often both reads run for each of the workshop's factories. Closed issues
/// change slowly, and each read is a GraphQL query and a gate call a factory.
pub const ACHIEVEMENTS_EVERY: std::time::Duration = std::time::Duration::from_secs(600);
/// The window the spec's cards cover, in days: one less than the window the
/// reads reach, which is the pair named here rather than in prose a reader has
/// to agree with on its own.
pub const CARDS_DAYS: i64 = super::DAYS;
/// How far back the reads reach, in days: the cards' window and the day
/// behind it, so a card's pulls and history lines are in hand before the
/// window's edge. [`factory_api::ACHIEVEMENTS_DAYS`] is where the number
/// lives, which `industry`'s `history::KEEP` names too: the gate prints lines
/// of one window and the workshop asks GitHub for another, so a card would claim a
/// day neither read.
pub const KEEP_DAYS: i64 = super::READ_DAYS;

/// The closed issues of one factory, with the read that failed last when the
/// read did fail. `Vec` rather than `Option` so a failed read cannot be read
/// as a factory with nothing closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closed {
    /// The issues closed since `since` (seconds since the epoch), each as
    /// GitHub gave it: number, title, body, labels, sub-issues, `closedAt`,
    /// `stateReason`, and the merged pull requests that closed it.
    issues: Vec<Value>,
    /// The moment the window started, as the read asked for it. None for a
    /// failed read of a factory whose issues were never read: there is no
    /// window to name, and the panel draws no window rather than one from 1970.
    since: Option<i64>,
    /// Why the last read failed and when, once it has. The issues above are
    /// then those of the last read that worked.
    failed: Option<(String, i64)>,
}

/// One factory's history lines, with the read that failed last when the read
/// did fail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lines {
    /// The lines the gate printed that read as tehas history, oldest first.
    /// Empty when the factory has nothing finished in the window.
    lines: Vec<factory_api::Cycle>,
    /// How many lines the gate printed did not read: a kind that is neither
    /// a cycle nor a planning turn, or not a line of tehas history at all.
    unreadable: usize,
    /// The gate said the factory has no history at all (no `history` feature,
    /// or its history did not answer). The panel says so in place of hours and
    /// success, never 0 hours.
    none: bool,
    /// Why the last read failed and when, once it has. The lines above are
    /// then those of the last read that worked.
    failed: Option<(String, i64)>,
}

/// The last good read of a failed one, or none before the first read ever
/// worked. Both reads keep the last of themselves this way, so the shape -
/// keep what there was, default when there was none - is written once, and a
/// change to it is made in one place. `of` copies the payload and drops the
/// failure of the read it came from, which is never part of what is kept.
fn kept<T: Clone>(last: Option<&T>, of: impl FnOnce(&T) -> T) -> Option<T> {
    last.map(of)
}

impl Closed {
    /// The issues of a read that worked, asked for at `since`. The only way to
    /// hold closed issues that are not the last good read of a failed one.
    pub fn read(issues: Vec<Value>, since: i64) -> Closed {
        Closed {
            issues,
            since: Some(since),
            failed: None,
        }
    }

    /// A read that failed, keeping `last` (the last good read, or None before
    /// the first). The issues are moved rather than copied, so a failure does
    /// not duplicate the biggest structure the panel holds. The readers' own:
    /// `Kept::closed_failed` is what the page keeps, and a value whose
    /// `failed` is set is one of those.
    pub(crate) fn failed(why: String, at: i64, last: Option<Closed>) -> Closed {
        // The fields of the last good read, kept apart from its failure: what
        // a failed read keeps is the payload, never the failure before it.
        let last = kept(last.as_ref(), |l| Closed {
            issues: l.issues.clone(),
            since: l.since,
            failed: None,
        });
        Closed {
            issues: last.as_ref().map(|l| l.issues.clone()).unwrap_or_default(),
            since: last.and_then(|l| l.since),
            failed: Some((why, at)),
        }
    }

    /// The moment the window of this read started, as the read asked for it.
    pub fn since(&self) -> Option<i64> {
        self.since
    }

    /// Why this read failed and when, once it has. The issues it holds are
    /// then those of the last read that worked.
    pub fn failure(&self) -> Option<&(String, i64)> {
        self.failed.as_ref()
    }

    /// The issues of the last read that worked, as GitHub gave them.
    pub fn issues(&self) -> &[Value] {
        &self.issues
    }

    /// Whether the page has anything of this read to draw: a read that worked
    /// always has, even when GitHub named no close, because the panel says
    /// "nothing closed" then; only a failed read of a factory whose issues
    /// were never read has nothing.
    fn drawables(&self) -> bool {
        self.failed.is_none() || !self.issues.is_empty()
    }
}

impl Lines {
    /// The lines of a read that worked, as the gate printed them, each read
    /// as a `factory_api::Cycle`: a line that does not read, or of a kind
    /// that is neither a cycle nor a planning turn, is counted, not kept.
    /// `none` says the factory has no history at all, which the panel draws
    /// in place of hours.
    pub fn read(lines: Vec<Value>, none: bool) -> Lines {
        use factory_api::CycleKind;
        let all = lines.len();
        let lines: Vec<factory_api::Cycle> = lines
            .into_iter()
            .filter_map(|l| serde_json::from_value::<factory_api::Cycle>(l).ok())
            .filter(|c| matches!(c.kind, CycleKind::Work | CycleKind::Plan))
            .collect();
        Lines {
            unreadable: all - lines.len(),
            lines,
            none,
            failed: None,
        }
    }

    /// A read that failed, keeping `last` (the last good read, or None before
    /// the first). The lines are moved rather than copied, so a failure does
    /// not duplicate what the gate printed. The readers' own, as
    /// [`Closed::failed`] is: `Kept::history_failed` is what the page keeps.
    pub(crate) fn failed(why: String, at: i64, last: Option<Lines>) -> Lines {
        // As `Closed::failed`: the lines and the `none` of the last good read,
        // never its failure.
        let last = kept(last.as_ref(), |l| Lines {
            lines: l.lines.clone(),
            unreadable: l.unreadable,
            none: l.none,
            failed: None,
        });
        Lines {
            lines: last.as_ref().map(|l| l.lines.clone()).unwrap_or_default(),
            unreadable: last.as_ref().map_or(0, |l| l.unreadable),
            none: last.is_some_and(|l| l.none),
            failed: Some((why, at)),
        }
    }

    /// Whether the gate said this factory has no history at all. False for a
    /// read that failed: a broken read is not a factory that did nothing.
    pub fn none(&self) -> bool {
        self.none
    }

    /// Why this read failed and when, once it has. The lines it holds are then
    /// those of the last read that worked.
    pub fn failure(&self) -> Option<&(String, i64)> {
        self.failed.as_ref()
    }

    /// The lines of the last read that worked that read as tehas history.
    pub fn lines(&self) -> &[factory_api::Cycle] {
        &self.lines
    }

    /// How many lines of the last read that worked did not read.
    pub fn unreadable(&self) -> usize {
        self.unreadable
    }

    /// Whether the page has anything of this read to draw: see
    /// [`Closed::drawables`] - the same rule, for lines.
    fn drawables(&self) -> bool {
        self.none || self.failed.is_none() || !self.lines.is_empty()
    }
}

/// What the page keeps of one factory: the last good read of each kind, each
/// with its own failure, so a factory whose GitHub read failed still shows the
/// hours its history gave, and the other way round. `None` is the state before
/// the factory's first pass, when the page has nothing to say about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub factories: BTreeMap<String, Factory>,
    /// The history reads are off because industry.toml has no `[archive]`:
    /// the gate's `factory history <p>` refuses without one, so the workshop
    /// never asks, and the panel says history is not set up rather than that
    /// a read failed.
    pub history_off: bool,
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

impl Factory {
    /// The history the cards are built from: `None` for a factory the gate
    /// says has none, which is not an empty list, and `None` before the first
    /// read.
    pub fn history_lines(&self) -> super::History<'_> {
        self.history.as_ref().filter(|l| !l.none())
    }

    /// The closed issues the cards are built from: those of the last read that
    /// worked, or none before the first.
    pub fn closed_issues(&self) -> &[Value] {
        self.closed.as_ref().map_or(&[], |c| c.issues())
    }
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
        let last = f.closed.take();
        f.closed = Some(Closed::failed(why, at, last));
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
        let last = f.history.take();
        f.history = Some(Lines::failed(why, at, last));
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

    /// Whether the page has anything of `factory` to draw: either read of it
    /// has. A factory whose only reads both failed has nothing, and one whose
    /// history said it has none is known - the panel says so in place of hours.
    pub fn known(&self, factory: &str) -> bool {
        self.factories.get(factory).is_some_and(|f| {
            f.closed.as_ref().is_some_and(Closed::drawables)
                || f.history.as_ref().is_some_and(Lines::drawables)
        })
    }
}

/// The API version the gate's `factory history <p>` names on its answer:
/// [`factory_api::API`], which is what `industry`'s `gate_history` prints. Read
/// and never trusted: the only answer [`gate_history`] keeps is one that says
/// this number, so a wrapper, an older gate or a host fault that prints
/// `lines: null` on exit 1 reads as a failed read and not as a factory that
/// finished nothing.
pub const GATE_HISTORY_API: u64 = factory_api::API;

/// The gate's `factory history <p>` answer, as the workshop reads it. The gate
/// prints these two keys and nothing else, so the shape is asked for by name:
/// a body whose `api` is not this crate's version, or whose `lines` is
/// neither a list nor absent, is not this answer.
#[derive(serde::Deserialize)]
pub struct GateAnswer {
    api: u64,
    /// The key itself is checked, so a `Value` cannot answer `Null` for a key
    /// the gate never printed: `Option` would read `{}` as a factory with no
    /// history, which is the claim the panel must never make on a fault's
    /// behalf.
    lines: Value,
}

/// What the gate's `factory history <p>` printed: its lines, or the fact that
/// the factory has no history. Anything else it printed is not this answer,
/// and the caller keeps the last read rather than guessing. A missing `lines`
/// is the third case, not the second: the key must be there to mean a factory
/// with no history, since a `Value` answers `Null` for a key it has not got.
///
/// This is the one place that says what an answer must be, and every reader
/// of the gate's history body goes through it: the exit code is not the
/// answer, so the body is asked for the gate's API version before any of it is
/// believed. A wrapper, an older gate or a host fault that prints `lines:
/// null` on exit 1 for a reason that is not "this factory has no history" must
/// read as a failed read: the alternative is a panel that says a factory
/// finished nothing when the read in fact gave nothing readable.
pub fn gate_history(answer: GateAnswer) -> Option<Lines> {
    if answer.api != GATE_HISTORY_API {
        return None;
    }
    match answer.lines {
        Value::Null => Some(Lines::read(Vec::new(), true)),
        Value::Array(lines) => Some(Lines::read(lines, false)),
        _ => None,
    }
}

/// The seconds since the epoch of `at` minus the window: the moment from
/// which GitHub's closed issues are read, so the cards' days always have their
/// extra day behind them. `at` is read by the caller, as the spec's pure
/// `cards(.., now)` has it: no clock in this module.
pub fn since(now: i64) -> i64 {
    now.saturating_sub(KEEP_DAYS * 86_400)
}
