//! The queue's graph core against a plain walk over the edges (#1408).

use std::collections::BTreeSet;

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use queue::{
    By, Core, Fields, FieldsLink, Graph, Hard, Holds, MOST, Place, State, TooMany, View, hard,
    would_cycle,
};

use crate::support::{fixed, view};

/// Places enough for two cycles with a way between them.
pub const N: usize = 8;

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
pub fn walk<T: Copy + Ord>(edges: &[(T, T)], from: T) -> BTreeSet<T> {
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

/// Edges between issues, by a marker each.
fn marked(edges: &[(u64, u64)]) -> Vec<Hard> {
    edges
        .iter()
        .map(|&(from, on)| Hard {
            from,
            on,
            by: By::Marker,
        })
        .collect()
}

fn link(number: u64, open: bool, by_app: bool) -> FieldsLink {
    FieldsLink {
        number,
        open,
        by_app,
    }
}

/// `n`'s edges when it waits on `waits_on`, its markers name `named` and it
/// has these links. No marker that counts is told.
fn edges_of(
    n: u64,
    waits_on: &[u64],
    named: Option<&[u64]>,
    links: &[FieldsLink],
) -> Vec<(u64, By)> {
    with_counted(n, waits_on, named, links, &[])
}

fn with_counted(
    n: u64,
    waits_on: &[u64],
    named: Option<&[u64]>,
    links: &[FieldsLink],
    counted: &[u64],
) -> Vec<(u64, By)> {
    let place = Place {
        waits_on: waits_on.to_vec(),
        named: named.map(<[u64]>::to_vec),
        ..Place::default()
    };
    let now = Fields {
        blocked_by: links.to_vec(),
        ..Fields::default()
    };
    let edges = hard(n, &place, &now, counted);
    assert!(edges.iter().all(|e| e.from == n));
    edges.into_iter().map(|e| (e.on, e.by)).collect()
}

#[test]
fn a_link_to_a_closed_issue_is_no_edge() {
    let closed = link(4, false, false);
    assert_eq!(edges_of(9, &[], Some(&[4]), &[closed]), []);
    let open = link(5, true, false);
    let got = edges_of(9, &[5], Some(&[4]), &[closed, open]);
    assert_eq!(got, [(5, By::UnknownLink)], "only the open one");
}

#[test]
fn a_link_is_the_apps_only_when_every_marker_was_read() {
    let ours = [link(4, true, true)];
    assert_eq!(edges_of(9, &[4], Some(&[]), &ours), [(4, By::AppLink)]);
    assert_eq!(edges_of(9, &[4], None, &ours), [(4, By::UnknownLink)]);
    let both = [(4, By::AppLink), (4, By::Marker)];
    assert_eq!(edges_of(9, &[4], Some(&[4]), &ours), both);
}

/// Another marker of the issue does not read, so the read does not say all
/// that its markers name. The one that counts reads, and holds beside a link.
#[test]
fn the_marker_that_counts_is_an_edge_beside_a_link() {
    let links = [
        link(4, true, true),
        link(5, true, false),
        link(6, false, false),
    ];
    let got = with_counted(9, &[4, 5], None, &links, &[4, 6]);
    let want = [(4, By::UnknownLink), (4, By::Marker), (5, By::UnknownLink)];
    assert_eq!(got, want, "a closed blocker holds nothing");
    // Every marker was read: they say it, the one that counts among them.
    let got = with_counted(9, &[4], Some(&[]), &links[..1], &[4]);
    assert_eq!(got, [(4, By::AppLink)]);
}

#[test]
fn a_marker_holds_without_a_link() {
    assert_eq!(edges_of(9, &[4], Some(&[4]), &[]), [(4, By::Marker)]);
    // The marker that counts reads, and another on the issue does not.
    assert_eq!(edges_of(9, &[4], None, &[]), [(4, By::Marker)]);
}

/// An issue that no view lists, as one whose read failed, holds what waits
/// on it: it is never taken for closed.
#[test]
fn an_issue_outside_the_view_holds_what_waits_on_it() {
    let v = view(vec![], vec![(2, State::Waits(vec![7]))]);
    assert_eq!(v.state(7), None);
    let holds = Holds::build(&waits(&v)).unwrap();
    assert!(holds.reaches(2, 7));
    assert!(!holds.reaches(7, 2) && !holds.reaches(2, 8));
}

/// The edges of every item of a view, each copy of an issue read.
fn waits(v: &View) -> Vec<Hard> {
    let items = v.epics.values().flat_map(|e| &e.parts);
    let edges: Vec<(u64, u64)> = items
        .chain(v.loose.values())
        .flat_map(|i| match &i.state {
            State::Waits(on) => on.iter().map(|&on| (i.issue, on)).collect(),
            _ => Vec::new(),
        })
        .collect();
    marked(&edges)
}

/// A view that lists an issue twice, waiting in one epic and free in the
/// other: it has one place, and it waits, whichever epic comes first.
#[test]
fn an_issue_in_two_epics_waits_when_either_says_so() {
    for (first, second) in [
        (State::Waits(vec![3]), State::CanStart),
        (State::CanStart, State::Waits(vec![3])),
    ] {
        let v = view(
            vec![(21, vec![(7, first)]), (22, vec![(7, second)])],
            vec![(3, State::CanStart), (8, State::Waits(vec![7]))],
        );
        let holds = Holds::build(&waits(&v)).unwrap();
        assert!(holds.reaches(7, 3));
        assert!(holds.reaches(8, 3), "what waits on it waits too");
    }
}

#[test]
fn more_issues_with_an_edge_than_the_limit_give_no_answer() {
    let chain = |issues: u64| marked(&(1..issues).map(|n| (n, n + 1)).collect::<Vec<_>>());
    let most = MOST as u64;
    let holds = Holds::build(&chain(most)).unwrap();
    assert!(holds.reaches(1, most));
    let found = MOST + 1;
    let refused = Holds::build(&chain(most + 1));
    assert_eq!(refused, Err(TooMany { found, most: MOST }));
    // The limit is of issues, not of edges.
    let twice = [chain(most), chain(most)].concat();
    assert_eq!(Holds::build(&twice), Ok(holds));
}

/// The number of a place: far apart, and not in the order of the places.
pub fn number(place: usize) -> u64 {
    [40, 7, 1300, 12, 11, 999, 3, 500][place]
}

fn any_by() -> impl Strategy<Value = By> {
    select(vec![
        By::Marker,
        By::PersonLink,
        By::AppLink,
        By::UnknownLink,
        By::Part,
        By::AppLinkStays,
    ])
}

pub fn any_hard() -> impl Strategy<Value = Vec<Hard>> {
    let edge = (0..N, 0..N, any_by()).prop_map(|(from, on, by)| Hard {
        from: number(from),
        on: number(on),
        by,
    });
    vec(edge, 0..=2 * N)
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

    /// The adapter agrees with a walk over the issue numbers, in any order
    /// of the edges. An issue without an edge reaches nothing.
    #[test]
    fn holds_agree_with_a_walk(edges in any_hard()) {
        let holds = Holds::build(&edges).unwrap();
        let pairs: Vec<(u64, u64)> = edges.iter().map(|e| (e.from, e.on)).collect();
        for a in (0..N).map(number).chain([1]) {
            let found = walk(&pairs, a);
            prop_assert_eq!(holds.on_cycle(a), found.contains(&a), "#{}", a);
            for b in (0..N).map(number).chain([1]) {
                prop_assert_eq!(holds.reaches(a, b), found.contains(&b), "#{} to #{}", a, b);
                let both = found.contains(&b) && walk(&pairs, b).contains(&a);
                prop_assert_eq!(holds.same_cycle(a, b), both, "#{} with #{}", a, b);
            }
        }
        let turned: Vec<Hard> = edges.iter().rev().copied().collect();
        prop_assert_eq!(Holds::build(&turned), Ok(holds));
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
