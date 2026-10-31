use std::collections::{BTreeMap, BTreeSet};

use queue::{Changes, Epic, Item, Order, Pin, State, View, labels, pick};

fn item(issue: u64, state: State) -> Item {
    Item {
        issue,
        title: format!("issue {issue}"),
        state,
    }
}

/// A view from short tuples: epics as (epic, parts in chain order), loose
/// issues on their own.
fn view(epics: Vec<(u64, Vec<(u64, State)>)>, loose: Vec<(u64, State)>) -> View {
    View {
        epics: epics
            .into_iter()
            .map(|(epic, parts)| {
                let parts = parts.into_iter().map(|(n, s)| item(n, s)).collect();
                (
                    epic,
                    Epic {
                        epic,
                        title: format!("epic {epic}"),
                        parts,
                    },
                )
            })
            .collect::<BTreeMap<_, _>>(),
        loose: loose
            .into_iter()
            .map(|(n, s)| (n, item(n, s)))
            .collect::<BTreeMap<_, _>>(),
    }
}

fn order(priority: Vec<Pin>, epics: Vec<u64>, loose: Vec<u64>) -> Order {
    Order {
        priority,
        epics,
        loose,
    }
}

use State::{CanStart, NeedsApproval, Reserved, Running, Waits};

#[test]
fn single_priority_issue_goes_first() {
    let v = view(vec![(1, vec![(2, CanStart)])], vec![(9, CanStart)]);
    let o = order(vec![Pin::Issue(9)], vec![1], vec![9]);
    assert_eq!(pick(&o, &v, 1, 0), vec![9]);
}

#[test]
fn priority_epic_takes_every_lane() {
    let v = view(
        vec![(1, vec![(2, CanStart), (3, CanStart), (4, CanStart)])],
        vec![(7, CanStart)],
    );
    let o = order(vec![Pin::Epic(1)], vec![1], vec![7]);
    assert_eq!(pick(&o, &v, 3, 0), vec![2, 3, 4]);
}

#[test]
fn one_lane_epics_first() {
    let v = view(vec![(1, vec![(2, CanStart)])], vec![(7, CanStart)]);
    let o = order(vec![], vec![1], vec![7]);
    assert_eq!(pick(&o, &v, 1, 0), vec![2]);
}

#[test]
fn one_lane_bug_when_no_epic_part_can_start() {
    let v = view(vec![(1, vec![(2, Waits(vec![5]))])], vec![(7, CanStart)]);
    let o = order(vec![], vec![1], vec![7]);
    assert_eq!(pick(&o, &v, 1, 0), vec![7]);
}

fn two_epics(loose8: State) -> View {
    view(
        vec![
            (1, vec![(2, CanStart), (3, CanStart)]),
            (4, vec![(5, CanStart)]),
        ],
        vec![(7, CanStart), (8, loose8)],
    )
}

#[test]
fn more_lanes_keep_one_for_bugs() {
    let o = order(vec![], vec![1, 4], vec![7, 8]);
    assert_eq!(pick(&o, &two_epics(CanStart), 3, 0), vec![7, 2, 3]);
}

#[test]
fn bug_lane_counts_a_running_bug() {
    let o = order(vec![], vec![1, 4], vec![7, 8]);
    assert_eq!(pick(&o, &two_epics(Running), 3, 1), vec![2, 3]);
}

#[test]
fn bug_lane_goes_to_epics_when_no_bug_can_start() {
    let v = view(
        vec![(1, vec![(2, CanStart), (3, CanStart)])],
        vec![(7, NeedsApproval)],
    );
    let o = order(vec![], vec![1], vec![7]);
    assert_eq!(pick(&o, &v, 2, 0), vec![2, 3]);
}

#[test]
fn no_free_lane_picks_nothing() {
    let o = order(vec![], vec![1, 4], vec![7, 8]);
    assert_eq!(pick(&o, &two_epics(CanStart), 2, 2), Vec::<u64>::new());
}

#[test]
fn reserved_is_never_picked() {
    let v = view(vec![(1, vec![(2, CanStart)])], vec![(9, Reserved)]);
    let o = order(vec![Pin::Issue(9)], vec![1], vec![9]);
    assert_eq!(pick(&o, &v, 1, 0), vec![2]);
}

#[test]
fn only_can_start_is_picked() {
    for state in [
        Running,
        Waits(vec![1]),
        NeedsApproval,
        Reserved,
        State::Stuck(9),
    ] {
        let v = view(
            vec![(1, vec![(2, state.clone())])],
            vec![(3, state.clone())],
        );
        let o = order(vec![Pin::Issue(2), Pin::Issue(3)], vec![1], vec![3]);
        assert_eq!(pick(&o, &v, 4, 0), Vec::<u64>::new(), "{state:?}");
    }
}

#[test]
fn pinned_epic_listed_twice_is_picked_once() {
    let v = view(
        vec![(1, vec![(2, CanStart), (3, CanStart), (4, CanStart)])],
        vec![(7, CanStart)],
    );
    let o = order(vec![Pin::Epic(1)], vec![1], vec![7]);
    assert_eq!(pick(&o, &v, 5, 0), vec![2, 3, 4, 7]);
}

#[test]
fn pinned_loose_issue_listed_twice_is_picked_once() {
    let v = view(vec![], vec![(7, CanStart), (8, CanStart)]);
    let o = order(vec![Pin::Issue(7)], vec![], vec![7, 8]);
    assert_eq!(pick(&o, &v, 2, 0), vec![7, 8]);
}

#[test]
fn ids_missing_from_the_view_are_skipped() {
    let v = view(vec![(1, vec![(2, CanStart)])], vec![(7, CanStart)]);
    let o = order(
        vec![Pin::Issue(99), Pin::Epic(98)],
        vec![97, 1],
        vec![96, 7],
    );
    assert_eq!(pick(&o, &v, 3, 0), vec![7, 2]);
}

#[test]
fn labels_add_and_remove() {
    let marked = BTreeSet::from([3, 5]);
    assert_eq!(
        labels(&[2, 3], &marked),
        Changes {
            add: vec![2],
            remove: vec![5],
        }
    );
}

#[test]
fn labels_remove_every_unwanted_next() {
    let marked = BTreeSet::from([6, 7]);
    assert_eq!(
        labels(&[2], &marked),
        Changes {
            add: vec![2],
            remove: vec![6, 7],
        }
    );
}

#[test]
fn labels_keep_what_is_already_marked() {
    let marked = BTreeSet::from([6]);
    assert_eq!(
        labels(&[6], &marked),
        Changes {
            add: vec![],
            remove: vec![],
        }
    );
}
