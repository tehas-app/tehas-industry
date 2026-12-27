//! What `rank` holds for any view, order, paths and stalls (#1408): I1, I2, I3a,
//! I4 and I5 of the queue's graph logic. The examples are in `pick`.

use std::collections::{BTreeMap, BTreeSet};

use proptest::collection::{btree_map, btree_set, vec};
use proptest::prelude::*;
use proptest::sample::select;
use queue::milestone::Version;
use queue::{MOST, Order, Picked, Pin, State, Unnamed, View, awaiting, meets, places, rank};

use crate::graph::walk;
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

    /// Every open issue in the order alone: what was ranked when all can start
    /// and nothing holds, then what the order lacks.
    fn alone(&self) -> Vec<u64> {
        let free = Asked {
            lanes: 1,
            paths: BTreeMap::new(),
            stalled: BTreeMap::new(),
            ..self.clone()
        };
        let mut all = free.with_states(|_| State::CanStart).rank_before().ranked;
        let lacks: Vec<u64> = ISSUES
            .filter(|n| self.view.state(*n).is_some() && !all.contains(n))
            .collect();
        all.extend(lacks);
        all
    }

    /// Who waits on whom.
    fn waits(&self) -> Vec<(u64, u64)> {
        let on = |n: u64| match self.view.state(n) {
            Some(State::Waits(on)) => on.clone(),
            _ => Vec::new(),
        };
        ISSUES
            .flat_map(|n| on(n).into_iter().map(move |on| (n, on)))
            .collect()
    }

    /// Whether a person pinned `issue`, or an epic it is a part of.
    fn pinned(&self, issue: u64) -> bool {
        let pins = Asked {
            order: Order {
                epics: vec![],
                loose: vec![],
                ..self.order.clone()
            },
            ..self.clone()
        };
        pins.orders(issue)
    }

    /// The loose issue a lane is kept for, when one is.
    fn kept(&self) -> Option<u64> {
        let starts = |n: &u64| {
            self.view.state(*n) == Some(&State::CanStart) && !self.stalled.contains_key(n)
        };
        let part = |n: &u64| !self.view.loose.contains_key(n);
        let pinned_part = |n: &u64| {
            self.order.priority.iter().any(|p| match p {
                Pin::Epic(e) => self.view.epics[e].parts.iter().any(|i| i.issue == *n),
                Pin::Issue(_) => false,
            })
        };
        let runs = |i: &queue::Item| i.state == State::Running;
        if self.lanes < 2
            || ISSUES.filter(starts).any(|n| pinned_part(&n))
            || self.view.loose.values().any(runs)
        {
            return None;
        }
        let order = self.view.by_release(&self.order);
        order.loose.into_iter().find(|n| starts(n) && !part(n))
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
        2 => vec(1..=UNKNOWN, 1..3).prop_map(State::Waits),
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

    /// What can start is what it was: only the order changes, and with it
    /// which of two that overlap is ranked.
    #[test]
    fn what_can_start_does_not_change(a in asked()) {
        let all = |p: &Picked| -> BTreeSet<u64> {
            p.ranked.iter().chain(p.held.keys()).copied().collect()
        };
        let (now, before) = (a.rank(), a.rank_before());
        prop_assert_eq!(all(&now), all(&before));
        prop_assert_eq!(&now.skipped, &before.skipped);
        prop_assert!(now.ranked.iter().all(|n| !a.stalled.contains_key(n)));
    }

    /// I5: a blocker is ranked as the best placed of all that wait on it,
    /// with two exceptions. It passes no issue that a person pinned, and
    /// not the loose issue a lane is kept for.
    #[test]
    fn a_blocker_is_ranked_with_the_best_that_waits_on_it(a in asked()) {
        let a = Asked { paths: BTreeMap::new(), ..a };
        let (alone, waits, kept) = (a.alone(), a.waits(), a.kept());
        let own = |n: u64| alone.iter().position(|m| *m == n).unwrap();
        let best = |n: u64| {
            let waiting = alone.iter().filter(|w| walk(&waits, **w).contains(&n));
            waiting.map(|w| own(*w)).chain([own(n)]).min()
        };
        let ranked = a.rank().ranked;
        for (i, &before) in ranked.iter().enumerate() {
            for &after in &ranked[i + 1..] {
                let right = match (a.pinned(before), a.pinned(after)) {
                    (true, true) => own(before) < own(after),
                    (true, false) => true,
                    (false, true) => false,
                    (false, false) if kept == Some(before) => true,
                    (false, false) if kept == Some(after) => false,
                    (false, false) => (best(before), own(before)) < (best(after), own(after)),
                };
                prop_assert!(right, "#{} before #{} in {:?}", before, after, ranked);
            }
        }
    }

    /// What waits for approval is listed in the order `rank` starts it once
    /// all of it is approved, when no lane is kept for a loose issue, no
    /// paths meet and nothing is stalled.
    #[test]
    fn what_awaits_approval_is_in_the_order_it_then_starts(a in asked(), odd in any::<bool>()) {
        // Half of what can start is not approved yet, so the two mix.
        let mut a = Asked {
            lanes: 1,
            paths: BTreeMap::new(),
            stalled: BTreeMap::new(),
            ..a
        };
        let parts = a.view.epics.values_mut().flat_map(|e| &mut e.parts);
        for i in parts.chain(a.view.loose.values_mut()) {
            if i.state == State::CanStart && (i.issue % 2 == 1) == odd {
                i.state = State::NeedsApproval;
            }
        }
        let listed = awaiting(&a.order, &a.view);
        let asked: BTreeSet<u64> = ISSUES
            .filter(|n| a.view.state(*n) == Some(&State::NeedsApproval))
            .collect();
        let approved = a.with_states(|s| match s {
            State::NeedsApproval => State::CanStart,
            s => s.clone(),
        });
        let mut starts = approved.rank().ranked;
        starts.retain(|n| asked.contains(n));
        prop_assert_eq!(listed, starts);
    }

    /// I2: over all open issues, a blocker stands before all that wait on it,
    /// unless a cycle holds them.
    #[test]
    fn a_blocker_stands_before_what_waits_on_it(a in asked()) {
        let (alone, waits) = (a.alone(), a.waits());
        let places = places(&a.order, &a.view);
        let mut by_own: Vec<u64> = places.keys().copied().collect();
        by_own.sort_by_key(|n| places[n].own);
        prop_assert_eq!(by_own, alone, "each open issue has its own place");
        for (n, place) in &places {
            let on = walk(&waits, *n);
            if on.iter().any(|m| walk(&waits, *m).contains(m)) {
                continue;
            }
            for blocker in on.iter().filter_map(|b| places.get(b)) {
                prop_assert!(blocker < place, "{:?} before #{} {:?}", blocker, n, place);
            }
        }
    }
}

/// Ranks loose issues in the order they are given, with these pins.
fn ranked(pins: &[u64], lanes: u32, v: &View, loose: &[u64]) -> Vec<u64> {
    let order = Order {
        priority: pins.iter().map(|n| Pin::Issue(*n)).collect(),
        epics: v.epics.keys().copied().collect(),
        loose: loose.to_vec(),
    };
    rank(&order, v, lanes, &BTreeMap::new(), &BTreeMap::new()).ranked
}

fn on(issue: u64) -> State {
    State::Waits(vec![issue])
}

#[test]
fn a_blocker_at_the_bottom_is_ranked_where_what_waits_on_it_stands() {
    use State::CanStart as Free;
    let v = view(
        vec![],
        vec![(1, Free), (2, on(5)), (3, Free), (4, Free), (5, Free)],
    );
    assert_eq!(ranked(&[], 1, &v, &[1, 2, 3, 4, 5]), [1, 5, 3, 4]);
    // Through two more, one of them an epic's part and one at the bottom.
    let v = view(
        vec![(21, vec![(6, Free), (7, on(4))])],
        vec![(1, Free), (2, on(7)), (3, Free), (4, on(5)), (5, Free)],
    );
    assert_eq!(ranked(&[2], 1, &v, &[1, 2, 3, 4, 5]), [5, 6, 1, 3]);
}

#[test]
fn a_blocker_passes_no_pin_and_takes_no_kept_lane() {
    use State::CanStart as Free;
    let v = view(
        vec![(21, vec![(6, Free), (7, Free)])],
        vec![(1, on(7)), (2, Free), (3, Free), (4, Free)],
    );
    // #1 is pinned first and waits on #7. #2 is pinned too.
    assert_eq!(ranked(&[1, 2], 1, &v, &[1, 2, 3, 4]), [2, 7, 6, 3, 4]);
    // With two lanes one is kept for #3, the first loose issue after #2.
    assert_eq!(ranked(&[1], 2, &v, &[1, 3, 2, 4]), [3, 7, 6, 2, 4]);
    // #4 is a blocker and loose, and still does not take the lane of #3.
    let v = view(vec![], vec![(1, on(4)), (3, Free), (4, Free), (5, Free)]);
    assert_eq!(ranked(&[1], 2, &v, &[1, 5, 3, 4]), [5, 4, 3]);
}

/// A stalled blocker leaves the ranking and an overlap holds behind what is
/// ranked ahead, wherever a blocker came to stand.
#[test]
fn a_blocker_that_moved_up_stalls_and_overlaps_as_any_other() {
    use State::CanStart as Free;
    let v = view(vec![], vec![(1, on(3)), (2, Free), (3, Free)]);
    let order = Order {
        priority: vec![],
        epics: vec![],
        loose: vec![1, 2, 3],
    };
    let same: BTreeMap<u64, Vec<String>> = [2, 3].map(|n| (n, vec!["src/a.rs".into()])).into();
    let got = rank(&order, &v, 1, &same, &BTreeMap::new());
    assert_eq!((got.ranked, got.held[&2].with), (vec![3], 3));
    let stalled = [(3, "why".to_owned())].into();
    let got = rank(&order, &v, 1, &same, &stalled);
    assert_eq!((got.ranked, got.skipped), (vec![2], stalled));
    assert!(got.held.is_empty());
}

/// An issue that a view lists in two epics, waiting in one and free in the
/// other, can start as before. What it waits on comes first all the same.
#[test]
fn what_an_issue_in_two_epics_waits_on_comes_before_it() {
    use State::CanStart as Free;
    for (first, second) in [(on(3), Free), (Free, on(3))] {
        let v = view(
            vec![(21, vec![(7, first)]), (22, vec![(7, second)])],
            vec![(2, Free), (3, Free)],
        );
        assert_eq!(ranked(&[], 1, &v, &[2, 3]), [3, 7, 2]);
    }
}

/// Above the limit of the graph nobody inherits, and the ranking is what it
/// was.
#[test]
fn above_the_limit_the_ranking_is_as_before() {
    let top = MOST as u64 + 1;
    let mut loose: Vec<(u64, State)> = (1..top).map(|n| (n, on(top))).collect();
    loose.extend([(top, State::CanStart), (top + 1, State::CanStart)]);
    let ids: Vec<u64> = (1..top).chain([top + 1, top]).collect();
    assert_eq!(
        ranked(&[], 1, &view(vec![], loose.clone()), &ids),
        [top + 1, top]
    );
    // One fewer waits: at the limit the blocker comes first.
    loose.remove(0);
    assert_eq!(ranked(&[], 1, &view(vec![], loose), &ids), [top, top + 1]);
}
