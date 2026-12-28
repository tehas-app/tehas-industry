//! Which lines of a queue's report were said, so that each dead end is said
//! once while it stands and not on every sync (#1410).
//!
//! Pure (AGENTS.md rule 4): the caller logs the lines and keeps the [`Told`]
//! of its factory. A restart forgets it, and each is said once more.

use std::collections::{BTreeMap, BTreeSet};

use crate::plan::{Pair, Why};
use crate::report::{Report, cycle_line, limit_line, root_line, stays_line};

/// What was said of one factory's queue and still stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    roots: BTreeMap<u64, Why>,
    /// Each cycle from its lowest issue on, so that it is one cycle
    /// whichever edge the report asks to cut.
    cycles: BTreeSet<Vec<u64>>,
    stays: BTreeSet<Pair>,
    /// The plan's graph is over its limit.
    plan: bool,
    /// The start order's graph is.
    places: bool,
}

impl Told {
    /// The lines to log for what `report` says and none before it did, each
    /// with the factory's name. More issues behind a dead end, or another
    /// count over the limit, is no news.
    ///
    /// What the report no longer has is said again when it comes back. A
    /// report that did not read the whole queue forgets nothing, or one failed
    /// read would make every line come again. That a sync failed is no line
    /// here: the loop says it ([`crate::Notice`]).
    pub fn lines(&mut self, report: &Report) -> Vec<String> {
        let mut lines = Vec::new();
        let mut now = Self::default();
        for r in &report.roots {
            if self.roots.get(&r.issue) != Some(&r.why) {
                lines.push(root_line(r));
            }
            now.roots.insert(r.issue, r.why);
        }
        for c in &report.cycles {
            let round = from_lowest(&c.ask.cycle);
            if !self.cycles.contains(&round) {
                lines.push(cycle_line(c));
            }
            now.cycles.insert(round);
        }
        for p in &report.stays {
            if !self.stays.contains(p) {
                lines.push(stays_line(p));
            }
            now.stays.insert(*p);
        }
        now.plan = report.limit.plan.is_some();
        now.places = report.limit.places.is_some();
        if (now.plan && !self.plan) || (now.places && !self.places) {
            lines.extend(limit_line(&report.limit));
        }
        if report.not_read.is_none() && report.unread.is_empty() {
            *self = now;
        } else {
            self.roots.extend(now.roots);
            self.cycles.extend(now.cycles);
            self.stays.extend(now.stays);
            self.plan |= now.plan;
            self.places |= now.places;
        }
        let factory = &report.factory;
        lines
            .iter()
            .map(|line| format!("{factory}: queue: {line}"))
            .collect()
    }
}

/// The issues of a cycle, each once, in its order from the lowest one.
/// `cycle` ends with its first issue again, as [`crate::Ask::cycle`] does.
fn from_lowest(cycle: &[u64]) -> Vec<u64> {
    let mut round = cycle.split_last().map_or(vec![], |(_, once)| once.to_vec());
    let lowest = (0..round.len()).min_by_key(|&at| round[at]).unwrap_or(0);
    round.rotate_left(lowest);
    round
}
