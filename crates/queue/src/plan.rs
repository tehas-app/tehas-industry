//! What frees a factory's queue where its hard edges hold it for good
//! (#1408): the links industry takes back by itself, the one question for a
//! person about each cycle, and what waits on a person for another reason.
//!
//! It says what to do and does nothing. Pure (AGENTS.md rule 4).

use std::cmp::Reverse;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::graph::{By, Hard, Holds, TooMany};

/// Why an issue is held on something that is no edge between two issues of
/// the factory, so that only a person can free it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It asks a question that nobody has answered.
    Question,
    /// A person holds it.
    Person,
    /// A link holds it on an issue of another repository.
    Elsewhere,
    /// Its blocked marker does not read, or nothing names what holds it.
    Unreadable,
    /// It needs approval.
    Approval,
    /// Its pull request stopped and needs a person.
    Stopped,
}

/// "`from` waits on `on`", whoever wrote it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pair {
    pub from: u64,
    pub on: u64,
}

/// One question for a person: issues wait on each other in a circle, and an
/// edge has to go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    /// The shortest cycle among them, from the edge to cut round to its first
    /// issue again, as [`crate::would_cycle`] gives one.
    pub cycle: Vec<u64>,
    /// The edge to cut: of those in the cycle where a lower number waits on a
    /// higher one, the widest. Later issues mostly build on earlier ones, so
    /// it is most often the odd one.
    pub cut: Pair,
    /// Who wrote that edge, each once.
    pub by: Vec<By>,
}

/// An issue held for another reason than an edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    pub issue: u64,
    pub why: Why,
    /// All that wait on it, directly or through others, sorted.
    pub holds: Vec<u64>,
}

/// What a person has to end before an issue can start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Until {
    /// The hold of this issue, one of [`Plan::roots`].
    Root(u64),
    /// The cycle of the [`Ask`] whose edge to cut is from this issue.
    Cycle(u64),
}

/// What [`plan`] found. The asks, the roots and the dead ends are as they
/// stand once `take_back` is done.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// The links to take back: only industry's app stands behind them.
    pub take_back: Vec<Pair>,
    /// One for each group of issues that wait on each other. A group can hold
    /// more cycles than the one named: the next plan asks for the next.
    pub asks: Vec<Ask>,
    /// The held issues, by number.
    pub roots: Vec<Root>,
    /// Each issue that only a person can free, a held one too, and what it
    /// waits for. An issue that is not here may still wait on open work.
    pub dead_ends: BTreeMap<u64, Vec<Until>>,
}

/// What to do about `edges`, in any order, where `held` are the issues that
/// something else holds. Those have to be told: they have no edge that says
/// so. What a `started` issue waits on holds it no more, so its edges are
/// read only for what to take back. Fails when more issues have an edge than
/// [`Holds`] takes, also when fewer would once the links are taken back.
pub fn plan(
    edges: &[Hard],
    held: &BTreeMap<u64, Why>,
    started: &BTreeSet<u64>,
) -> Result<Plan, TooMany> {
    let mut stay: BTreeMap<Pair, Vec<By>> = BTreeMap::new();
    for e in Holds::build(edges)?.edges() {
        let pair = Pair {
            from: e.from,
            on: e.on,
        };
        stay.entry(pair).or_default().push(e.by);
    }
    let mut take_back = Vec::new();
    stay.retain(|&pair, by| {
        let ours = by.iter().all(|by| *by == By::AppLink);
        if ours {
            take_back.push(pair);
        }
        !ours && !started.contains(&pair.from)
    });
    let left: Vec<Hard> = stay
        .iter()
        .flat_map(|(p, by)| {
            by.iter().map(|&by| Hard {
                from: p.from,
                on: p.on,
                by,
            })
        })
        .collect();
    let holds = Holds::build(&left)?;

    let asks: Vec<Ask> = groups(&holds)
        .iter()
        .filter_map(|group| ask(group, &stay))
        .collect();
    let roots: Vec<Root> = held
        .iter()
        .map(|(&issue, &why)| Root {
            issue,
            why,
            holds: waiting_on(&holds, issue).filter(|n| *n != issue).collect(),
        })
        .collect();
    let mut dead_ends: BTreeMap<u64, Vec<Until>> = BTreeMap::new();
    for r in &roots {
        for n in r.holds.iter().chain([&r.issue]) {
            dead_ends.entry(*n).or_default().push(Until::Root(r.issue));
        }
    }
    for a in &asks {
        for n in waiting_on(&holds, a.cut.from) {
            let until = Until::Cycle(a.cut.from);
            dead_ends.entry(n).or_default().push(until);
        }
    }
    Ok(Plan {
        take_back,
        asks,
        roots,
        dead_ends,
    })
}

/// All that wait on `issue`, itself too when it is on a cycle, sorted.
fn waiting_on(holds: &Holds, issue: u64) -> impl Iterator<Item = u64> + '_ {
    let all = holds.issues().iter().copied();
    all.filter(move |&n| holds.reaches(n, issue))
}

/// The issues that wait on each other, each group sorted.
fn groups(holds: &Holds) -> Vec<Vec<u64>> {
    let mut groups: Vec<Vec<u64>> = Vec::new();
    for &n in holds.issues().iter().filter(|n| holds.on_cycle(**n)) {
        match groups.iter_mut().find(|g| holds.same_cycle(g[0], n)) {
            Some(group) => group.push(n),
            None => groups.push(vec![n]),
        }
    }
    groups
}

/// The question about `group`. Of cycles as short as each other it names the
/// one through the lowest issue, so the same edges give the same question.
fn ask(group: &[u64], edges: &BTreeMap<Pair, Vec<By>>) -> Option<Ask> {
    let mut cycle = group
        .iter()
        .filter_map(|&n| shortest(n, edges))
        .min_by_key(Vec::len)?;
    // An issue that waits on itself has that one edge, of no width.
    let (at, cut) = cycle
        .iter()
        .zip(cycle.iter().cycle().skip(1))
        .map(|(&from, &on)| Pair { from, on })
        .enumerate()
        .filter(|(_, p)| p.from <= p.on)
        .max_by_key(|(_, p)| (p.on - p.from, Reverse(p.from)))?;
    cycle.rotate_left(at);
    cycle.push(cut.from);
    Some(Ask {
        cycle,
        cut,
        by: edges.get(&cut)?.clone(),
    })
}

/// The shortest way from `issue` back to it: the issues on it, each once.
fn shortest(issue: u64, edges: &BTreeMap<Pair, Vec<By>>) -> Option<Vec<u64>> {
    let mut came_from: BTreeMap<u64, u64> = BTreeMap::new();
    let mut next = VecDeque::from([issue]);
    while let Some(at) = next.pop_front() {
        let first = Pair { from: at, on: 0 };
        let last = Pair {
            from: at,
            on: u64::MAX,
        };
        for on in edges.range(first..=last).map(|(p, _)| p.on) {
            if on == issue {
                let back = std::iter::successors(Some(at), |n| came_from.get(n).copied());
                let mut way: Vec<u64> = back.collect();
                way.reverse();
                return Some(way);
            }
            if let Entry::Vacant(new) = came_from.entry(on) {
                new.insert(at);
                next.push_back(on);
            }
        }
    }
    None
}
