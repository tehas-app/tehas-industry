//! What `rank` holds for any view, order, paths and stalls (#1408): I1, I3a
//! and I4 of the queue's graph logic. The examples are in `pick`.

use std::collections::{BTreeMap, BTreeSet};

use proptest::collection::{btree_map, btree_set, vec};
use proptest::prelude::*;
use proptest::sample::select;
use queue::milestone::Version;
use queue::{Order, Picked, Pin, State, Unnamed, View, meets, rank};

use crate::rank_before;
use crate::support::{fixed, v, view};

/// The issues of a made-up factory, and one number it does not have.
const ISSUES: std::ops::RangeInclusive<u64> = 1..=8;
const UNKNOWN: u64 = 9;
const EPICS: std::ops::RangeInclusive<u64> = 21..=23;

/// All that `rank` is asked.
#[derive(Clone, Debug)]
struct Asked {
    order: Order,
    view: View,
    lanes: u32,
    paths: BTreeMap<u64, Vec<String>>,
    stalled: BTreeMap<u64, String>,
}

impl Asked {
    fn rank(&self) -> Picked {
        rank(
            &self.order,
            &self.view,
            self.lanes,
            &self.paths,
            &self.stalled,
        )
    }

    /// The same, ranked as it was before a blocker took another's place.
    fn rank_before(&self) -> Picked {
        rank_before::rank(
            &self.order,
            &self.view,
            self.lanes,
            &self.paths,
            &self.stalled,
        )
    }

    /// The same with `state` for the state of each issue, by what it was.
    fn with_states(mut self, state: impl Fn(&State) -> State) -> Self {
        let parts = self.view.epics.values_mut().flat_map(|e| &mut e.parts);
        for i in parts.chain(self.view.loose.values_mut()) {
            i.state = state(&i.state);
        }
        self
    }

    /// The running work, said apart from `rank`: by state, by a cycle's
    /// label, or by a refresh.
    fn busy(&self) -> BTreeSet<u64> {
        let runs = |n: &u64| {
            matches!(self.view.state(*n), Some(State::Running | State::Planning))
                || self.view.working.contains(n)
                || self.view.refreshing.contains_key(n)
        };
        (1..=UNKNOWN).filter(runs).collect()
    }

    /// Whether the order reaches `issue`: by itself or by an epic it is a
    /// part of.
    fn orders(&self, issue: u64) -> bool {
        let part_of = |e: &u64| {
            self.view
                .epics
                .get(e)
                .is_some_and(|e| e.parts.iter().any(|p| p.issue == issue))
        };
        self.order.epics.iter().any(part_of)
            || (self.order.loose.contains(&issue) && self.view.loose.contains_key(&issue))
            || self.order.priority.iter().any(|p| match p {
                Pin::Issue(n) => *n == issue,
                Pin::Epic(e) => part_of(e),
            })
    }

    fn meet(&self, a: u64, b: u64) -> bool {
        let named = |n| self.paths.get(&n).into_iter().flatten();
        named(a).any(|p| named(b).any(|q| meets(p, q)))
    }
}

fn state() -> impl Strategy<Value = State> {
    prop_oneof![
        6 => Just(State::CanStart),
        2 => vec(ISSUES, 1..3).prop_map(State::Waits),
        1 => Just(State::Running),
        1 => select(vec![
            State::Planning,
            State::Phase("tehas:p-guard-check".into()),
            State::Unnamed(Unnamed::NoMarker),
            State::Unreadable,
            State::NeedsApproval,
            State::Held,
            State::InReview,
            State::Stuck(90),
        ]),
    ]
}

/// Each issue with one state, loose or a part of one or two epics.
fn any_view() -> impl Strategy<Value = View> {
    let place = prop_oneof![Just(Vec::new()), vec(EPICS, 1..3),];
    (
        btree_map(ISSUES, (state(), place), 1..=12),
        btree_map(
            prop_oneof![ISSUES, EPICS],
            select(vec![v("1.2.0"), v("1.3.0"), v("2.0.0")]),
            0..4,
        ),
        btree_set(1..=UNKNOWN, 0..2),
        btree_map(1..=UNKNOWN, 80..90u64, 0..2),
    )
        .prop_map(|(issues, releases, working, refreshing)| {
            let part = |e: u64| {
                let parts = issues.iter().filter(move |(_, (_, at))| at.contains(&e));
                (e, parts.map(|(&n, (s, _))| (n, s.clone())).collect())
            };
            let loose = issues.iter().filter(|(_, (_, at))| at.is_empty());
            let releases: BTreeMap<u64, Version> = releases;
            View {
                releases,
                working,
                refreshing,
                ..view(
                    EPICS.map(part).collect(),
                    loose.map(|(&n, (s, _))| (n, s.clone())).collect(),
                )
            }
        })
}

/// An order in step with the view, or as a stale store may give it: ids
/// missing, unknown or twice.
fn any_order() -> impl Strategy<Value = Order> {
    let pin = prop_oneof![
        (1..=UNKNOWN).prop_map(Pin::Issue),
        EPICS.prop_map(Pin::Epic),
    ];
    let all = |ids: std::ops::RangeInclusive<u64>| Just(ids.collect::<Vec<u64>>()).prop_shuffle();
    (
        vec(pin, 0..4),
        prop_oneof![all(EPICS), vec(EPICS, 0..5)],
        prop_oneof![all(ISSUES), vec(1..=UNKNOWN, 0..10)],
    )
        .prop_map(|(priority, epics, loose)| Order {
            priority,
            epics,
            loose,
        })
}

/// What an issue names: mostly one path. `src/` meets both files under it,
/// which do not meet each other: so an issue can meet one that is held and
/// none that is ranked, which I4 needs.
fn any_paths() -> impl Strategy<Value = Vec<String>> {
    let path = select(vec!["src/", "src/a.rs", "src/b.rs", "docs/c.md"]);
    prop_oneof![
        1 => Just(Vec::new()),
        4 => vec(path.prop_map(str::to_owned), 1..3),
    ]
}

fn asked() -> impl Strategy<Value = Asked> {
    (
        any_order(),
        any_view(),
        0..4u32,
        btree_map(1..=UNKNOWN, any_paths(), 0..=12),
        btree_map(ISSUES, Just("skipped".to_owned()), 0..4),
    )
        .prop_map(|(order, view, lanes, paths, stalled)| Asked {
            order,
            view,
            lanes,
            paths,
            stalled,
        })
}

proptest! {
    #![proptest_config(fixed())]

    /// I1: no issue in the ranking waits on an open issue.
    #[test]
    fn every_ranked_issue_can_start(a in asked()) {
        for n in a.rank().ranked {
            prop_assert_eq!(a.view.state(n), Some(&State::CanStart), "#{}", n);
        }
    }

    /// I3a: when an issue of the order can start, is not stalled and meets
    /// no running work, the ranking is not empty.
    #[test]
    fn something_starts_when_something_can(a in asked()) {
        let busy = a.busy();
        let free = ISSUES.into_iter().find(|&n| {
            a.view.state(n) == Some(&State::CanStart)
                && !a.stalled.contains_key(&n)
                && a.orders(n)
                && !busy.iter().any(|&m| m != n && a.meet(n, m))
        });
        if let Some(n) = free {
            prop_assert!(!a.rank().ranked.is_empty(), "#{} can start", n);
        }
    }

    /// I4: an overlap hold names running work or a ranked issue, never one
    /// that was left out.
    #[test]
    fn a_hold_names_what_runs_or_is_ranked(a in asked()) {
        let busy = a.busy();
        let picked = a.rank();
        for (n, o) in &picked.held {
            let there = if o.busy {
                busy.contains(&o.with)
            } else {
                picked.ranked.contains(&o.with)
            };
            prop_assert!(there, "#{} is held by #{}", n, o.with);
        }
    }

    /// Where nothing waits, the ranking is what it was, to the last hold.
    #[test]
    fn an_order_in_which_nothing_waits_is_ranked_as_before(a in asked()) {
        let a = a.with_states(|s| match s {
            State::Waits(_) => State::NeedsApproval,
            s => s.clone(),
        });
        prop_assert_eq!(a.rank(), a.rank_before());
    }
}
