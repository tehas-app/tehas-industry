//! What `plan` says of a queue's hard edges, against plain walks (#1408).

use std::collections::{BTreeMap, BTreeSet};

use proptest::collection::{btree_map, btree_set};
use proptest::prelude::*;
use proptest::sample::select;
use queue::{
    Ask, By, Fields, FieldsLink, Hard, MOST, Pair, Place, Plan, Root, TooMany, Until, Why, hard,
    retract,
};

use crate::graph::{N, any_hard, number, walk};
use crate::support::fixed;

const FREE: BTreeMap<u64, Why> = BTreeMap::new();

/// Every kind of hold without an edge.
const WHYS: [Why; 6] = [
    Why::Question,
    Why::Person,
    Why::Elsewhere,
    Why::Unreadable,
    Why::Approval,
    Why::Stopped,
];

/// The plan of a queue in which no issue has started.
fn plan(edges: &[Hard], held: &BTreeMap<u64, Why>) -> Result<Plan, TooMany> {
    queue::plan(edges, held, &BTreeSet::new())
}

pub fn by(by: By, pairs: &[(u64, u64)]) -> Vec<Hard> {
    let edge = |&(from, on)| Hard { from, on, by };
    pairs.iter().map(edge).collect()
}

fn pair(from: u64, on: u64) -> Pair {
    Pair { from, on }
}

/// The edges that `p` leaves.
fn left(edges: &[Hard], p: &Plan) -> Vec<Hard> {
    let stays = |e: &&Hard| !p.take_back.contains(&pair(e.from, e.on));
    edges.iter().filter(stays).copied().collect()
}

fn pairs(edges: &[Hard]) -> Vec<(u64, u64)> {
    edges.iter().map(|e| (e.from, e.on)).collect()
}

#[test]
fn a_cycle_that_needs_a_link_of_the_app_goes_without_a_question() {
    let mut edges = by(By::Marker, &[(2, 1), (3, 2)]);
    edges.extend(by(By::AppLink, &[(1, 3), (3, 2)]));
    let want = Plan {
        take_back: vec![pair(1, 3)],
        ..Plan::default()
    };
    assert_eq!(plan(&edges, &FREE), Ok(want), "a marker names 3 on 2 too");
}

#[test]
fn a_cycle_of_people_is_one_question_with_the_widest_way_up_to_cut() {
    // 4 waits on it, and 2 to 5 to 9 to 2 is the longer way round.
    let mut edges = by(By::Marker, &[(9, 2), (4, 9), (2, 5), (5, 9)]);
    edges.extend(by(By::UnknownLink, &[(2, 9)]));
    edges.extend(by(By::PersonLink, &[(2, 9)]));
    let p = plan(&edges, &FREE).unwrap();
    let ask = Ask {
        cycle: vec![2, 9, 2],
        cut: pair(2, 9),
        by: vec![By::PersonLink, By::UnknownLink],
    };
    assert_eq!(p.asks, [ask]);
    let until = vec![Until::Cycle(2)];
    assert_eq!(p.dead_ends, [2, 4, 5, 9].map(|n| (n, until.clone())).into());
}

#[test]
fn of_two_cycles_as_short_the_one_through_the_lowest_issue_is_asked() {
    let edges = by(By::Marker, &[(1, 2), (2, 1), (2, 3), (3, 2)]);
    let ask = Ask {
        cycle: vec![1, 2, 1],
        cut: pair(1, 2),
        by: vec![By::Marker],
    };
    assert_eq!(plan(&edges, &FREE).unwrap().asks, [ask]);
}

#[test]
fn an_issue_that_waits_on_itself_is_a_question() {
    let p = plan(&by(By::PersonLink, &[(6, 6)]), &FREE).unwrap();
    let ask = Ask {
        cycle: vec![6, 6],
        cut: pair(6, 6),
        by: vec![By::PersonLink],
    };
    assert_eq!(p.asks, [ask]);
}

#[test]
fn an_issue_held_without_an_edge_is_a_dead_end_with_what_waits_on_it() {
    let edges = by(By::Marker, &[(2, 1), (3, 2), (5, 4)]);
    for why in WHYS {
        let p = plan(&edges, &[(1, why), (8, why)].into()).unwrap();
        let root = |issue, holds| Root { issue, why, holds };
        assert_eq!(p.roots, [root(1, vec![2, 3]), root(8, vec![])]);
        let on = |n| vec![Until::Root(n)];
        let want = [(1, on(1)), (2, on(1)), (3, on(1)), (8, on(8))];
        assert_eq!(p.dead_ends, want.into(), "5 waits on open work alone");
    }
}

#[test]
fn above_the_limit_there_is_no_plan() {
    let chain: Vec<(u64, u64)> = (0..MOST as u64).map(|n| (n, n + 1)).collect();
    let refused = plan(&by(By::AppLink, &chain), &FREE).unwrap_err();
    assert_eq!((refused.found, refused.most), (MOST + 1, MOST));
}

/// Issues held for another reason: with an edge, and one without.
pub fn any_held() -> impl Strategy<Value = BTreeMap<u64, Why>> {
    let issue = (0..=N).prop_map(|at| if at == N { 1 } else { number(at) });
    btree_map(issue, select(WHYS.to_vec()), 0..3)
}

/// How many steps the shortest way from `from` back to it has.
fn round(edges: &[(u64, u64)], from: u64) -> Option<usize> {
    let mut at = BTreeSet::from([from]);
    (1..=N).find(|_| {
        let steps = edges.iter().filter(|e| at.contains(&e.0));
        at = steps.map(|e| e.1).collect();
        at.contains(&from)
    })
}

proptest! {
    #![proptest_config(fixed())]

    /// I6b and half of I7: what is taken back is each pair that only the app
    /// stands behind, so no cycle that is left needs one.
    #[test]
    fn only_links_of_the_app_alone_are_taken_back(edges in any_hard(), held in any_held()) {
        let p = plan(&edges, &held).unwrap();
        let others: BTreeSet<Pair> = edges
            .iter()
            .filter(|e| e.by != By::AppLink)
            .map(|e| pair(e.from, e.on))
            .collect();
        let all: BTreeSet<Pair> = edges.iter().map(|e| pair(e.from, e.on)).collect();
        let want: Vec<Pair> = all.difference(&others).copied().collect();
        prop_assert_eq!(&p.take_back, &want);
        let after = plan(&left(&edges, &p), &held).unwrap();
        for step in after.asks.iter().flat_map(|a| a.cycle.windows(2)) {
            prop_assert!(others.contains(&pair(step[0], step[1])), "{:?}", step);
        }
    }

    /// I7: a second plan takes back nothing, and says the same of the rest.
    #[test]
    fn a_second_plan_takes_back_nothing(edges in any_hard(), held in any_held()) {
        let first = plan(&edges, &held).unwrap();
        let second = plan(&left(&edges, &first), &held).unwrap();
        prop_assert_eq!(second, Plan { take_back: vec![], ..first });
    }

    /// I8: each group of issues that wait on each other gives one ask. It
    /// names a shortest cycle and an edge of it, with who wrote that.
    #[test]
    fn each_group_gives_one_ask(edges in any_hard(), held in any_held()) {
        let p = plan(&edges, &held).unwrap();
        let left = left(&edges, &p);
        let ways = pairs(&left);
        let mut groups: BTreeSet<BTreeSet<u64>> = BTreeSet::new();
        for a in (0..N).map(number).filter(|&a| walk(&ways, a).contains(&a)) {
            let back = |b: &u64| walk(&ways, *b).contains(&a);
            groups.insert(walk(&ways, a).into_iter().filter(back).collect());
        }
        let mut asked = BTreeSet::new();
        for a in &p.asks {
            prop_assert_eq!(&a.cycle[..2], &[a.cut.from, a.cut.on]);
            prop_assert_eq!(a.cycle.last(), Some(&a.cut.from));
            let steps: Vec<(u64, u64)> = a.cycle.windows(2).map(|s| (s[0], s[1])).collect();
            prop_assert!(steps.iter().all(|s| ways.contains(s)), "{:?}", a);
            let group = groups.iter().find(|g| g.contains(&a.cut.from)).unwrap();
            asked.insert(group.clone());
            let shortest = group.iter().filter_map(|&n| round(&ways, n)).min();
            prop_assert_eq!(Some(steps.len()), shortest, "{:?}", a);
            let widest = steps.iter().filter_map(|(from, on)| on.checked_sub(*from)).max();
            prop_assert_eq!(a.cut.on.checked_sub(a.cut.from), widest, "{:?}", a);
            let wrote: BTreeSet<By> = left
                .iter()
                .filter(|e| pair(e.from, e.on) == a.cut)
                .map(|e| e.by)
                .collect();
            prop_assert_eq!(&a.by, &wrote.into_iter().collect::<Vec<_>>());
        }
        prop_assert_eq!(p.asks.len(), groups.len());
        prop_assert_eq!(asked, groups);
    }

    /// I8: the order of the input decides nothing.
    #[test]
    fn the_order_of_the_edges_decides_nothing(
        (edges, mixed) in any_hard().prop_flat_map(|e| (Just(e.clone()), Just(e).prop_shuffle())),
        held in any_held(),
    ) {
        prop_assert_eq!(plan(&edges, &held), plan(&mixed, &held));
    }

    /// I8: a person who cuts what is asked, sync after sync, is done once
    /// each cycle is gone, and is never asked for the same edge twice.
    #[test]
    fn cutting_what_is_asked_ends_every_cycle(mut edges in any_hard()) {
        let mut cut = BTreeSet::new();
        loop {
            let p = plan(&edges, &FREE).unwrap();
            if p.asks.is_empty() {
                break;
            }
            edges = left(&edges, &p);
            for a in p.asks {
                prop_assert!(cut.insert(a.cut), "{:?} again", a);
                edges.retain(|e| pair(e.from, e.on) != a.cut);
            }
        }
        let ways = pairs(&left(&edges, &plan(&edges, &FREE).unwrap()));
        prop_assert!((0..N).map(number).all(|n| !walk(&ways, n).contains(&n)));
    }

    /// The dead ends are the held issues, those on a cycle, and all that wait
    /// on one of either; each root names all that wait on it.
    #[test]
    fn what_a_person_holds_is_never_called_free(edges in any_hard(), held in any_held()) {
        let p = plan(&edges, &held).unwrap();
        let ways = pairs(&left(&edges, &p));
        let issues = (0..N).map(number).chain([1]);
        for n in issues.clone() {
            let on = walk(&ways, n);
            let mut want: Vec<Until> = held
                .keys()
                .filter(|h| **h == n || on.contains(h))
                .map(|h| Until::Root(*h))
                .collect();
            let cycles = p.asks.iter().map(|a| a.cut.from).filter(|c| on.contains(c));
            want.extend(cycles.map(Until::Cycle));
            let round = on.iter().any(|m| walk(&ways, *m).contains(m));
            prop_assert_eq!(round, want.iter().any(|u| matches!(u, Until::Cycle(_))));
            prop_assert_eq!(p.dead_ends.get(&n), (!want.is_empty()).then_some(&want), "#{}", n);
        }
        let roots: BTreeMap<u64, Why> = p.roots.iter().map(|r| (r.issue, r.why)).collect();
        prop_assert_eq!(roots, held);
        for r in &p.roots {
            let waits = |n: &u64| *n != r.issue && walk(&ways, *n).contains(&r.issue);
            let want: BTreeSet<u64> = issues.clone().filter(waits).collect();
            prop_assert_eq!(&r.holds, &want.into_iter().collect::<Vec<_>>());
        }
    }

    /// What a started issue waits on is only read for what to take back: the
    /// rest is the plan of a queue without those edges.
    #[test]
    fn a_started_issue_waits_on_nothing(
        edges in any_hard(),
        held in any_held(),
        started in btree_set((0..N).prop_map(number), 0..4),
    ) {
        let all = plan(&edges, &held).unwrap();
        let waiting: Vec<Hard> = left(&edges, &all)
            .into_iter()
            .filter(|e| !started.contains(&e.from))
            .collect();
        let rest = plan(&waiting, &held).unwrap();
        let want = Plan { take_back: all.take_back, ..rest };
        prop_assert_eq!(queue::plan(&edges, &held, &started), Ok(want));
    }

    /// I3b: holding one more issue changes only that issue and those that
    /// wait on it.
    #[test]
    fn one_more_hold_reaches_only_what_waits_on_it(
        edges in any_hard(),
        held in any_held(),
        at in 0..N,
    ) {
        let more = number(at);
        let mut before = plan(&edges, &held).unwrap();
        prop_assume!(!held.contains_key(&more));
        let mut held = held;
        held.insert(more, Why::Person);
        let mut after = plan(&edges, &held).unwrap();
        let ways = pairs(&left(&edges, &before));
        let touched = |n: &u64| *n == more || walk(&ways, *n).contains(&more);
        after.roots.retain(|r| r.issue != more);
        before.dead_ends.retain(|n, _| !touched(n));
        after.dead_ends.retain(|n, _| !touched(n));
        prop_assert_eq!(after, before);
    }

    /// The links taken back are those `retract` takes back today, ticket by
    /// ticket.
    #[test]
    fn take_back_is_retract_over_edges(
        links in btree_map(1..9u64, (any::<bool>(), any::<bool>()), 0..6),
        marked in btree_set(1..9u64, 0..4),
        named in proptest::option::weighted(0.8, btree_set(1..9u64, 0..4)),
    ) {
        let blocked_by: Vec<FieldsLink> = links
            .into_iter()
            .map(|(number, (open, by_app))| FieldsLink { number, open, by_app })
            .collect();
        let place = Place {
            waits_on: marked.iter().copied().collect(),
            // The marker that counts is one of those on the issue.
            named: named.map(|n| n.union(&marked).copied().collect()),
            ..Place::default()
        };
        let now = Fields { blocked_by, ..Fields::default() };
        let p = plan(&hard(20, &place, &now), &FREE).unwrap();
        let back: Vec<u64> = p.take_back.iter().map(|p| p.on).collect();
        prop_assert_eq!(back, retract(&place, &now));
    }
}
