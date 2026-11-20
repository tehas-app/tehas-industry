//! The hard edges between a factory's issues: "this issue waits on that
//! one's merged code", as a blocked marker or a "blocked by" link says it
//! (spec `docs/specs/2026-11-05-ticket-state.md`, "Relationships"). An
//! epic's order, a priority pin or a file overlap is soft: it only ranks and
//! is never an edge here.
//!
//! Hard edges must form a graph with no cycles: a cycle holds every issue on
//! it for good. This module starts with the one check the field writer needs
//! (#1409), [`would_cycle`]; the rest of the graph core is #1408.
//!
//! Pure (AGENTS.md rule 4).

use std::collections::{BTreeMap, BTreeSet};

/// Hard edges by the issue that waits: `from` waits on each of its set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Graph {
    on: BTreeMap<u64, BTreeSet<u64>>,
}

impl Graph {
    /// `from` waits on `on`.
    pub fn add(&mut self, from: u64, on: u64) {
        self.on.entry(from).or_default().insert(on);
    }

    /// `from` no longer waits on `on`.
    pub fn remove(&mut self, from: u64, on: u64) {
        if let Some(set) = self.on.get_mut(&from) {
            set.remove(&on);
        }
    }

    /// Whether `from` waits on `on` directly.
    pub fn has(&self, from: u64, on: u64) -> bool {
        self.on.get(&from).is_some_and(|s| s.contains(&on))
    }

    fn waits_on(&self, from: u64) -> impl Iterator<Item = u64> + '_ {
        self.on.get(&from).into_iter().flatten().copied()
    }
}

/// Whether the edge "`from` waits on `on`" would close a cycle in `g`: when
/// `on` already waits on `from`, directly or through others. Gives the
/// cycle the edge would close, from `from` back to it (`[from, on, ..,
/// from]`), so a person can see which edge to cut; None when it closes none.
/// An edge from an issue to itself is a cycle of one.
pub fn would_cycle(g: &Graph, from: u64, on: u64) -> Option<Vec<u64>> {
    if from == on {
        return Some(vec![from, from]);
    }
    // A depth-first walk from `on`, keeping the way back to it.
    let mut came_from: BTreeMap<u64, u64> = BTreeMap::new();
    let mut seen = BTreeSet::from([on]);
    let mut stack = vec![on];
    while let Some(at) = stack.pop() {
        for next in g.waits_on(at) {
            if next == from {
                let mut back = vec![from, at];
                let mut i = at;
                while let Some(&p) = came_from.get(&i) {
                    back.push(p);
                    i = p;
                }
                // `back` runs from `from` to `on` backwards: turn it round.
                let mut path = vec![from];
                path.extend(back[1..].iter().rev());
                path.push(from);
                return Some(path);
            }
            if seen.insert(next) {
                came_from.insert(next, at);
                stack.push(next);
            }
        }
    }
    None
}
