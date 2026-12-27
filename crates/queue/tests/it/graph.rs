//! The queue's graph core against a plain walk over the edges (#1408).

use std::collections::BTreeSet;

use proptest::collection::vec;
use proptest::prelude::*;
use queue::{Core, Graph, would_cycle};

use crate::support::fixed;

/// Places enough for two cycles with a way between them.
const N: usize = 8;

/// An edge: the first waits on the second.
type Edge = (usize, usize);

fn core<const N: usize>(edges: &[Edge]) -> Core<N> {
    let mut table = [[false; N]; N];
    for &(from, on) in edges {
        table[from][on] = true;
    }
    Core::new(table)
}

/// All that `from` waits on, through others too: `from` itself only when a
/// way leads back to it.
fn walk(edges: &[Edge], from: usize) -> BTreeSet<usize> {
    let mut found = BTreeSet::new();
    let mut next = vec![from];
    while let Some(at) = next.pop() {
        for &(_, on) in edges.iter().filter(|e| e.0 == at) {
            if found.insert(on) {
                next.push(on);
            }
        }
    }
    found
}

/// From no edge to about two for each place: some places are on a cycle and
/// some are not.
fn any_edges() -> impl Strategy<Value = Vec<Edge>> {
    vec((0..N, 0..N), 0..=2 * N)
}

#[test]
fn a_chain_reaches_one_way_only() {
    let c = core::<4>(&[(0, 1), (1, 2)]);
    assert!(c.reaches(0, 1));
    assert!(c.reaches(0, 2), "through 1");
    assert!(!c.reaches(2, 0));
    assert!(!c.reaches(0, 3), "3 has no edge");
    assert!((0..4).all(|at| !c.on_cycle(at)));
    assert!(!c.same_cycle(0, 1));
    assert!(!c.same_cycle(3, 3), "3 is on no cycle");
}

#[test]
fn two_cycles_with_a_way_between_them_stay_two() {
    // 0 and 1 wait on each other, as 2 and 3 do; 1 waits on 2; 4 on itself.
    let c = core::<6>(&[(0, 1), (1, 0), (2, 3), (3, 2), (1, 2), (4, 4), (5, 0)]);
    assert!((0..5).all(|at| c.on_cycle(at)));
    assert!(!c.on_cycle(5), "5 only waits on a cycle");
    assert!(c.same_cycle(0, 1) && c.same_cycle(3, 2) && c.same_cycle(4, 4));
    assert!(c.reaches(0, 3) && !c.same_cycle(0, 3));
}

/// The size the queue is to use, with the longest way there can be.
#[test]
fn a_chain_of_256_is_followed_to_its_end() {
    let edges: Vec<Edge> = (1..256).map(|on| (on - 1, on)).collect();
    let c = core::<256>(&edges);
    assert!(c.reaches(0, 255) && !c.reaches(255, 0));
    assert!((0..256).all(|at| !c.on_cycle(at)));
}

#[test]
fn a_blocker_inherits_the_best_rank_through_others() {
    // 0 waits on 1, which waits on 2; 3 waits on 2 too; 4 has no edge.
    let c = core::<5>(&[(0, 1), (1, 2), (3, 2)]);
    let ranks = [Some(1), None, Some(9), Some(4), Some(7)];
    let want = [Some(1), Some(1), Some(1), Some(4), Some(7)];
    assert_eq!(c.inherited(&ranks), want);
    let none = [None, None, None, Some(4), None];
    let want = [None, None, Some(4), Some(4), None];
    assert_eq!(c.inherited(&none), want, "no rank is no rank to inherit");
}

#[test]
fn a_cycle_shares_its_best_rank() {
    let c = core::<3>(&[(0, 1), (1, 0), (1, 2)]);
    let ranks = [Some(5), Some(3), Some(8)];
    assert_eq!(c.inherited(&ranks), [Some(3); 3]);
}

proptest! {
    #![proptest_config(fixed())]

    /// Who reaches whom, and with it each cycle, is what a walk finds.
    #[test]
    fn the_core_agrees_with_a_walk(edges in any_edges()) {
        let c = core::<N>(&edges);
        let found: Vec<BTreeSet<usize>> = (0..N).map(|from| walk(&edges, from)).collect();
        for a in 0..N {
            prop_assert_eq!(c.on_cycle(a), found[a].contains(&a), "{} on a cycle", a);
            for b in 0..N {
                prop_assert_eq!(c.reaches(a, b), found[a].contains(&b), "{} to {}", a, b);
                let both = found[a].contains(&b) && found[b].contains(&a);
                prop_assert_eq!(c.same_cycle(a, b), both, "{} with {}", a, b);
            }
        }
    }

    /// I5: a blocker's rank is the best among its own and those of all that
    /// wait on it, as a walk finds them.
    #[test]
    fn a_blocker_ranks_as_what_waits_on_it(
        edges in any_edges(),
        ranks in proptest::array::uniform::<_, N>(proptest::option::of(0..20u32)),
    ) {
        let inherited = core::<N>(&edges).inherited(&ranks);
        let found: Vec<BTreeSet<usize>> = (0..N).map(|from| walk(&edges, from)).collect();
        for (on, got) in inherited.into_iter().enumerate() {
            let waiting = (0..N).filter(|&from| found[from].contains(&on));
            let best = waiting.chain([on]).filter_map(|at| ranks[at]).min();
            prop_assert_eq!(got, best, "{}", on);
        }
    }

    /// I6a: `would_cycle` refuses an edge exactly when a walk finds the way
    /// back, and the cycle it names is one: each step an edge that stands,
    /// but the first, which is the one asked about.
    #[test]
    fn would_cycle_finds_each_way_back(edges in any_edges(), from in 0..N, on in 0..N) {
        let mut g = Graph::default();
        for &(a, b) in &edges {
            g.add(a as u64, b as u64);
        }
        let named = would_cycle(&g, from as u64, on as u64);
        let back = from == on || walk(&edges, on).contains(&from);
        prop_assert_eq!(named.is_some(), back);
        if let Some(cycle) = named {
            prop_assert_eq!(&cycle[..2], &[from as u64, on as u64]);
            prop_assert_eq!(cycle.last(), Some(&(from as u64)));
            for step in cycle[1..].windows(2) {
                prop_assert!(g.has(step[0], step[1]), "{:?} in {:?}", step, cycle);
            }
        }
    }
}
