use queue::{Order, Pin, State, awaiting};

use State::{CanStart, NeedsApproval, Running, Waits};

use super::support::view;

#[test]
fn priority_then_epics_then_loose_and_only_what_needs_approval() {
    let v = view(
        vec![
            (
                1,
                vec![(11, NeedsApproval), (12, CanStart), (13, NeedsApproval)],
            ),
            (2, vec![(21, NeedsApproval), (22, Running)]),
        ],
        vec![
            (30, NeedsApproval),
            (31, Waits(vec![30])),
            (32, NeedsApproval),
        ],
    );
    let o = Order {
        priority: vec![Pin::Issue(32), Pin::Epic(2)],
        epics: vec![1, 2],
        loose: vec![30, 31, 32],
    };
    assert_eq!(awaiting(&o, &v), vec![32, 21, 11, 13, 30]);
}

#[test]
fn an_issue_named_twice_is_listed_once_and_one_not_in_the_view_not_at_all() {
    let v = view(
        vec![(1, vec![(11, NeedsApproval)])],
        vec![(30, NeedsApproval)],
    );
    let o = Order {
        priority: vec![Pin::Issue(11), Pin::Issue(99), Pin::Epic(1)],
        epics: vec![1],
        loose: vec![30, 30],
    };
    assert_eq!(awaiting(&o, &v), vec![11, 30]);
}

#[test]
fn nothing_waits_when_everything_is_approved() {
    let v = view(vec![], vec![(30, CanStart), (31, Running)]);
    let o = Order {
        priority: vec![],
        epics: vec![],
        loose: vec![30, 31],
    };
    assert!(awaiting(&o, &v).is_empty());
}

#[test]
fn awaiting_follows_release_order() {
    let mut v = view(
        vec![(1, vec![(2, NeedsApproval)]), (3, vec![(4, NeedsApproval)])],
        vec![],
    );
    v.releases.insert(
        3,
        queue::milestone::Version {
            major: 0,
            minor: 4,
            patch: 0,
        },
    );
    let o = Order {
        priority: vec![],
        epics: vec![1, 3],
        loose: vec![],
    };
    assert_eq!(awaiting(&o, &v), vec![4, 2]);
}

/// #3 holds the top issue, so it is asked for before #2, which holds none:
/// once both are approved it starts first.
#[test]
fn what_others_wait_on_is_asked_for_where_they_stand() {
    let v = view(
        vec![],
        vec![(1, Waits(vec![3])), (2, NeedsApproval), (3, NeedsApproval)],
    );
    let mut o = Order {
        priority: vec![],
        epics: vec![],
        loose: vec![1, 2, 3],
    };
    assert_eq!(awaiting(&o, &v), vec![3, 2]);
    // It passes no pin, as it does not once it can start.
    o.priority = vec![Pin::Issue(2)];
    assert_eq!(awaiting(&o, &v), vec![2, 3]);
}
