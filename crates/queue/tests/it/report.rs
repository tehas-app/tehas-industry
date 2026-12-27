//! What the queue's report says of a queue that stands still (#1410).

use std::collections::{BTreeMap, BTreeSet};

use queue::{State, Unnamed, Why, held_without_edge};

use crate::support::view;

/// Every state, with each reason for a hold that names no blocker.
fn states() -> Vec<State> {
    let unnamed = [
        Unnamed::NoMarker,
        Unnamed::Edited,
        Unnamed::InBody,
        Unnamed::Linked,
    ];
    let mut all = vec![
        State::Running,
        State::Planning,
        State::Phase("tehas:p-audit-check".into()),
        State::CanStart,
        State::Waits(vec![7]),
        State::Waits(vec![7, 8, 9]),
        State::Waits(vec![]),
        State::Unreadable,
        State::NeedsApproval,
        State::Held,
        State::InReview,
        State::Stuck(70),
    ];
    all.extend(unnamed.map(State::Unnamed));
    all
}

/// What holds an issue in `state`, `asked` when it carries the question
/// label. No arm takes the rest, so a new state has to be given its answer.
fn holds(state: &State, asked: bool) -> Option<Why> {
    match state {
        State::Held => Some(Why::Person),
        State::Stuck(_) => Some(Why::Stopped),
        State::NeedsApproval if asked => Some(Why::Question),
        State::NeedsApproval => Some(Why::Approval),
        State::Unnamed(Unnamed::Linked) => Some(Why::Elsewhere),
        State::Unnamed(Unnamed::NoMarker | Unnamed::Edited | Unnamed::InBody)
        | State::Unreadable => Some(Why::Unreadable),
        // It names no issue, so no edge says that it waits.
        State::Waits(on) if on.is_empty() => Some(Why::Unreadable),
        State::Waits(_)
        | State::Running
        | State::Planning
        | State::Phase(_)
        | State::CanStart
        | State::InReview => None,
    }
}

#[test]
fn each_state_gives_one_answer() {
    for state in states() {
        for asked in [false, true] {
            let questions: BTreeSet<u64> = asked.then_some(5).into_iter().collect();
            let want: BTreeMap<u64, Why> = holds(&state, asked)
                .map(|why| (5, why))
                .into_iter()
                .collect();
            let loose = view(vec![], vec![(5, state.clone())]);
            let got = held_without_edge(&loose, &questions);
            assert_eq!(got, want, "loose, {state:?}, asked: {asked}");
            let part = view(vec![(1, vec![(5, state.clone())])], vec![]);
            let got = held_without_edge(&part, &questions);
            assert_eq!(got, want, "a part, {state:?}, asked: {asked}");
        }
    }
}

#[test]
fn a_question_on_an_issue_that_is_not_in_the_view_is_left_out() {
    let view = view(vec![], vec![(5, State::NeedsApproval)]);
    let held = held_without_edge(&view, &[5, 6].into());
    assert_eq!(held, [(5, Why::Question)].into());
}

/// An issue can be a part of two epics, and each copy counts.
#[test]
fn an_issue_in_two_epics_is_read_in_both() {
    let two = |a: State, b: State| view(vec![(1, vec![(5, a)]), (2, vec![(5, b)])], vec![]);
    let none = BTreeSet::new();
    for held in [
        two(State::Held, State::CanStart),
        two(State::CanStart, State::Held),
    ] {
        assert_eq!(held_without_edge(&held, &none), [(5, Why::Person)].into());
    }
    let waits = State::Waits(vec![7]);
    for waiting in [
        two(waits.clone(), State::Held),
        two(State::Held, waits.clone()),
    ] {
        let held = held_without_edge(&waiting, &none);
        assert_eq!(held, BTreeMap::new(), "its edge says it");
    }
}
