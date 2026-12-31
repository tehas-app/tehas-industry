//! The hard edges between a factory's issues: "this issue waits on that
//! one's merged code", as a blocked marker or a "blocked by" link says it
//! (spec `docs/specs/2026-11-05-ticket-state.md`, "Relationships"). An
//! epic's order, a priority pin or a file overlap is soft: it only ranks and
//! is never an edge here.
//!
//! Hard edges must form a graph with no cycles: a cycle holds every issue on
//! it for good. [`would_cycle`] is the check the field writer needs before
//! it writes a link (#1409). [`Core`] is the graph core (#1408): who waits on
//! whom through others, and which issues are on a cycle.
//!
//! Pure (AGENTS.md rule 4).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[cfg(kani)]
mod proofs;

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

/// Who wrote a hard edge. It decides who may take it away: industry takes
/// back only what is surely its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// A blocked marker: the one that holds the issue, or any other that
    /// names the blocker of a link that stands, since industry keeps its link
    /// for that one too ([`crate::hard`]).
    Marker,
    /// A "blocked by" link by a person.
    PersonLink,
    /// A "blocked by" link by industry's app. Only said of an issue whose
    /// markers were all read: else the link is an [`By::UnknownLink`].
    AppLink,
    /// A link whose writer was not read. It counts as a person's (AGENTS.md
    /// rule 2).
    UnknownLink,
    /// An epic's own list: `from` is an epic, which is open until its part
    /// `on` closes. It is no link, so nobody takes it away
    /// ([`crate::View::follow_epics`]).
    Part,
    /// A link by industry's app that the next sync does not take back, so it
    /// goes on holding: the caller says so.
    AppLinkStays,
}

/// A hard edge: `from` waits on `on`, an open issue. A closed one holds
/// nothing, so a link to it is no edge. The same pair may stand once for each
/// writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hard {
    pub from: u64,
    pub on: u64,
    pub by: By,
}

/// Who waits on whom among `N` places, through others too. It knows no issue
/// numbers: the caller gives each issue its place, from 0 to `N` - 1, and a
/// place past that panics.
///
/// Tables of booleans and not of bits, so that `N` is the one size, and a
/// proof over a small `N` is about the code that runs with a large one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Core<const N: usize> {
    /// `reach[a][b]`: a way of one edge or more leads from `a` to `b`.
    reach: [[bool; N]; N],
}

impl<const N: usize> Core<N> {
    /// The core over `edges`, where `edges[a][b]` says that `a` waits on `b`.
    pub fn new(edges: [[bool; N]; N]) -> Self {
        // Warshall's closure: after the turn of `via`, `reach` holds each way
        // whose places between its ends are all `via` or before it.
        let mut reach = edges;
        for via in 0..N {
            let onward = reach[via];
            for row in &mut reach {
                // An `if` and no filter: a proof has to follow where each loop
                // stands, and here that hangs on no edge.
                if row[via] {
                    for (there, further) in row.iter_mut().zip(&onward) {
                        *there |= further;
                    }
                }
            }
        }
        Self { reach }
    }

    /// Whether `from` waits on `on`, directly or through others.
    pub fn reaches(&self, from: usize, on: usize) -> bool {
        self.reach[from][on]
    }

    /// Whether `at` waits on itself: directly, or through others.
    pub fn on_cycle(&self, at: usize) -> bool {
        self.reaches(at, at)
    }

    /// Whether `a` and `b` wait on each other. A place on no cycle is not on
    /// one with itself.
    pub fn same_cycle(&self, a: usize, b: usize) -> bool {
        self.reaches(a, b) && self.reaches(b, a)
    }

    /// How many places `from` waits on, directly or through others.
    pub fn count(&self, from: usize) -> u32 {
        self.reach[from].iter().map(|&on| u32::from(on)).sum()
    }

    /// The best rank among each place and all that wait on it, directly or
    /// through others, so a blocker stands no later than what it holds. A
    /// lower number is better, and None is no rank.
    pub fn inherited(&self, ranks: &[Option<u32>; N]) -> [Option<u32>; N] {
        std::array::from_fn(|at| {
            (0..N)
                .filter(|&from| from == at || self.reaches(from, at))
                .filter_map(|from| ranks[from])
                .min()
        })
    }
}

/// The most issues with an edge that [`Holds`] takes.
pub const MOST: usize = 256;

/// More issues have an edge than [`Holds`] takes, so it says nothing of any.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TooMany {
    /// How many issues have an edge.
    pub found: usize,
    /// How many it takes: [`MOST`].
    pub most: usize,
}

impl TooMany {
    /// The issues of `edges`, sorted, or that they are more than [`MOST`].
    pub(crate) fn of(edges: &[Hard]) -> Result<Vec<u64>, Self> {
        let issues: BTreeSet<u64> = edges.iter().flat_map(|e| [e.from, e.on]).collect();
        if issues.len() > MOST {
            return Err(Self {
                found: issues.len(),
                most: MOST,
            });
        }
        Ok(issues.into_iter().collect())
    }
}

impl std::fmt::Display for TooMany {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { found, most } = self;
        write!(
            f,
            "{found} issues have an edge, more than the {most} that are taken"
        )
    }
}

/// The hard edges of a factory by issue number, over a [`Core`]. An issue
/// has one place however often the caller met it, and waits when any edge
/// says so. It is told edges alone: an issue that no view lists, because its
/// read failed, holds what waits on it as any other does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holds {
    /// The issues with an edge, sorted: where one stands is its place.
    issues: Vec<u64>,
    /// Sorted, each once.
    edges: Vec<Hard>,
    core: Box<Core<MOST>>,
}

impl Holds {
    /// The graph of `edges`, in any order. Fails above [`MOST`] issues with
    /// an edge, and then gives no part of an answer.
    pub fn build(edges: &[Hard]) -> Result<Self, TooMany> {
        let mut edges = edges.to_vec();
        edges.sort_unstable();
        edges.dedup();
        let issues = TooMany::of(&edges)?;
        let mut table = [[false; MOST]; MOST];
        for e in &edges {
            // Both are there: `issues` is made of these edges.
            if let (Ok(from), Ok(on)) = (issues.binary_search(&e.from), issues.binary_search(&e.on))
            {
                table[from][on] = true;
            }
        }
        Ok(Self {
            issues,
            edges,
            core: Box::new(Core::new(table)),
        })
    }

    /// The best of `ranks` among each issue with an edge and all that wait on
    /// it ([`Core::inherited`]). An issue without any is not in it.
    pub(crate) fn inherited(&self, ranks: &BTreeMap<u64, u32>) -> BTreeMap<u64, u32> {
        let own = std::array::from_fn(|at| ranks.get(self.issues.get(at)?).copied());
        let best = self.core.inherited(&own);
        self.issues
            .iter()
            .zip(best)
            .filter_map(|(&n, best)| Some((n, best?)))
            .collect()
    }

    /// How many issues `issue` waits on, directly or through others.
    pub(crate) fn count(&self, issue: u64) -> u32 {
        self.place(issue).map_or(0, |at| self.core.count(at))
    }

    /// The issues with an edge, sorted.
    pub(crate) fn issues(&self) -> &[u64] {
        &self.issues
    }

    /// The edges, sorted, each once.
    pub(crate) fn edges(&self) -> &[Hard] {
        &self.edges
    }

    fn place(&self, issue: u64) -> Option<usize> {
        self.issues.binary_search(&issue).ok()
    }

    /// Whether `from` waits on `on`, directly or through others. An issue
    /// without an edge waits on nothing here, and nothing on it.
    pub fn reaches(&self, from: u64, on: u64) -> bool {
        self.place(from)
            .zip(self.place(on))
            .is_some_and(|(from, on)| self.core.reaches(from, on))
    }

    /// Whether `issue` waits on itself, directly or through others.
    pub fn on_cycle(&self, issue: u64) -> bool {
        self.reaches(issue, issue)
    }

    /// Whether `a` and `b` wait on each other.
    pub fn same_cycle(&self, a: u64, b: u64) -> bool {
        self.reaches(a, b) && self.reaches(b, a)
    }
}
