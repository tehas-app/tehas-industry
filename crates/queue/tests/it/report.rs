//! What the queue's report says of a queue that stands still (#1410).

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use queue::{
    By, Hard, MOST, Pair, Report, State, Unnamed, Verdict, Why, held_without_edge, plan, report,
    text,
};

use crate::graph::any_hard;
use crate::plan::{any_held, by};
use crate::support::{fixed, view};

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

const TWELVE: i64 = 12 * 3600;

/// The report of a queue read at noon.
fn of(edges: &[Hard], held: &BTreeMap<u64, Why>) -> Report {
    let plan = plan(edges, held).map_err(|e| e.to_string());
    report("shop", TWELVE, plan)
}

#[test]
fn an_approval_is_a_dead_end_only_with_an_issue_behind_it() {
    let view = view(vec![], vec![(5, State::NeedsApproval)]);
    let held = held_without_edge(&view, &BTreeSet::new());

    let alone = of(&[], &held);
    assert_eq!((alone.verdict, alone.roots.len()), (Verdict::Moving, 0));
    assert_eq!(text(&alone), "shop, read at 12:00 UTC: no dead ends\n");

    let behind = of(&by(By::Marker, &[(6, 5)]), &held);
    assert_eq!(behind.verdict, Verdict::DeadEnds);
    assert_eq!(
        text(&behind),
        "shop, read at 12:00 UTC: dead ends\n\
         - #5 needs approval. 1 issue waits on it: #6\n"
    );
}

#[test]
fn a_cycle_that_the_next_sync_opens_is_no_dead_end() {
    let mut edges = by(By::Marker, &[(2, 1), (3, 2)]);
    edges.extend(by(By::AppLink, &[(1, 3)]));
    let r = of(&edges, &BTreeMap::new());
    assert_eq!(r.verdict, Verdict::Moving);
    assert_eq!(r.take_back, [Pair { from: 1, on: 3 }]);
    assert_eq!(
        text(&r),
        "shop, read at 12:00 UTC: no dead ends\n\
         - The next sync takes back the link that says #1 waits on #3\n"
    );
}

#[test]
fn a_cycle_of_people_is_a_dead_end_with_the_edge_to_cut() {
    let mut edges = by(By::Marker, &[(9, 4), (4, 2)]);
    edges.extend(by(By::UnknownLink, &[(2, 9)]));
    edges.extend(by(By::PersonLink, &[(2, 9)]));
    let r = of(&edges, &BTreeMap::new());
    assert_eq!(r.verdict, Verdict::DeadEnds);
    assert_eq!(
        text(&r),
        "shop, read at 12:00 UTC: dead ends\n\
         - These wait on each other: #2 on #9 on #4 on #2. To cut: #2 waits on #9, \
         said by a person's link and a link of an unknown author\n"
    );
}

#[test]
fn an_issue_that_waits_on_itself_reads_so() {
    let r = of(&by(By::PersonLink, &[(6, 6)]), &BTreeMap::new());
    assert_eq!(
        text(&r),
        "shop, read at 12:00 UTC: dead ends\n\
         - #6 waits on itself, said by a person's link\n"
    );
}

#[test]
fn what_was_not_read_is_never_moving() {
    let chain: Vec<(u64, u64)> = (0..MOST as u64).map(|n| (n, n + 1)).collect();
    let refused = plan(&by(By::Marker, &chain), &BTreeMap::new()).map_err(|e| e.to_string());
    let failed = Err("the read timed out".to_owned());
    let why = "257 issues have an edge, more than the 256 that are taken";
    for (plan, why) in [(refused, why), (failed, "the read timed out")] {
        let r = report("shop", TWELVE, plan);
        assert_eq!(r.verdict, Verdict::NotRead);
        assert_eq!(r.not_read.as_deref(), Some(why));
        assert_eq!(text(&r), format!("shop, at 12:00 UTC: not read: {why}\n"));
    }
}

#[test]
fn a_root_names_the_first_ten_that_wait_on_it() {
    let behind = |last: u64| {
        let chain: Vec<(u64, u64)> = (2..=last).map(|n| (n, n - 1)).collect();
        text(&of(&by(By::Marker, &chain), &[(1, Why::Question)].into()))
    };
    let ten = "#2, #3, #4, #5, #6, #7, #8, #9, #10, #11";
    let root = "shop, read at 12:00 UTC: dead ends\n- #1 asks a question that nobody has answered.";
    let want = format!("{root} 17 issues wait on it: {ten} and 7 more\n");
    assert_eq!(behind(18), want);
    let want = format!("{root} 10 issues wait on it: {ten}\n");
    assert_eq!(behind(11), want);
}

#[test]
fn each_hold_has_its_words() {
    let words = [
        (Why::Question, "asks a question that nobody has answered"),
        (Why::Person, "is held by a person"),
        (
            Why::Elsewhere,
            "waits on a link to an issue in another repository, or on one that did not read",
        ),
        (
            Why::Unreadable,
            "is held, and no marker that reads says on what",
        ),
        (Why::Approval, "needs approval"),
        (
            Why::Stopped,
            "has a stopped pull request that needs a person",
        ),
    ];
    for (why, want) in words {
        let said = text(&of(&by(By::Marker, &[(6, 5)]), &[(5, why)].into()));
        assert!(said.contains(&format!("- #5 {want}. 1 issue")), "{said}");
    }
}

proptest! {
    #![proptest_config(fixed())]

    /// The order of the edges decides no word, and each root that holds
    /// another issue has one line.
    #[test]
    fn the_same_queue_gives_the_same_text(
        (edges, mixed) in any_hard().prop_flat_map(|e| (Just(e.clone()), Just(e).prop_shuffle())),
        held in any_held(),
    ) {
        let r = of(&edges, &held);
        let said = text(&r);
        prop_assert_eq!(&said, &text(&of(&mixed, &held)));
        let all = plan(&edges, &held).unwrap();
        for root in &all.roots {
            let start = format!("- #{} ", root.issue);
            let lines = said
                .lines()
                .filter(|l| l.starts_with(&start) && l.contains(" on it: "))
                .count();
            prop_assert_eq!(lines, usize::from(!root.holds.is_empty()), "{}", said);
        }
        let stands = !all.asks.is_empty() || all.roots.iter().any(|r| !r.holds.is_empty());
        prop_assert_eq!(r.verdict == Verdict::DeadEnds, stands);
        prop_assert_eq!(r.verdict == Verdict::Moving, !stands);
    }
}
