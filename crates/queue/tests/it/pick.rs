use std::collections::BTreeMap;

use queue::{Epic, Item, Order, Overlap, Picked, Pin, State, View, pick};

/// [`queue::rank`] with nothing stalled.
fn rank(o: &Order, v: &View, lanes: u32, paths: &BTreeMap<u64, Vec<String>>) -> Picked {
    queue::rank(o, v, lanes, paths, &BTreeMap::new())
}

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
        releases: BTreeMap::new(),
        working: Default::default(),
        refreshing: Default::default(),
    }
}

fn order(priority: Vec<Pin>, epics: Vec<u64>, loose: Vec<u64>) -> Order {
    Order {
        priority,
        epics,
        loose,
    }
}

use State::{CanStart, Held, InReview, NeedsApproval, Running, Waits};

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
fn held_is_never_picked() {
    let v = view(vec![(1, vec![(2, CanStart)])], vec![(9, Held)]);
    let o = order(vec![Pin::Issue(9)], vec![1], vec![9]);
    assert_eq!(pick(&o, &v, 1, 0), vec![2]);
}

#[test]
fn only_can_start_is_picked() {
    for state in [
        Running,
        Waits(vec![1]),
        NeedsApproval,
        Held,
        InReview,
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

// --- the overlap hold ---

fn named(list: &[(u64, &[&str])]) -> BTreeMap<u64, Vec<String>> {
    list.iter()
        .map(|(n, ps)| (*n, ps.iter().map(|p| (*p).to_owned()).collect()))
        .collect()
}

#[test]
fn an_issue_meeting_running_work_is_held_and_its_lane_goes_on() {
    let v = view(
        vec![(1, vec![(2, Running), (3, CanStart)])],
        vec![(7, CanStart), (8, CanStart)],
    );
    let o = order(vec![], vec![1], vec![7, 8]);
    let paths = named(&[(2, &["lib/"]), (3, &["lib/a.sh"]), (7, &["docs/x.md"])]);
    let got = rank(&o, &v, 3, &paths);
    assert_eq!(got.ranked, vec![7, 8]);
    assert_eq!(
        got.held.get(&3),
        Some(&Overlap {
            with: 2,
            busy: true,
            shared: vec!["lib/a.sh".into()],
            refresh: None,
            unread: false,
        })
    );
    // Without paths nothing is held: the same as pick.
    assert_eq!(pick(&o, &v, 3, 1), vec![7, 3]);
}

#[test]
fn a_planning_turn_holds_as_a_run_does() {
    let v = view(vec![], vec![(5, State::Planning), (6, CanStart)]);
    let o = order(vec![], vec![], vec![5, 6]);
    let got = rank(&o, &v, 2, &named(&[(5, &["a.rs"]), (6, &["a.rs"])]));
    assert!(got.ranked.is_empty());
    assert_eq!(got.held[&6].with, 5);
}

#[test]
fn a_refresh_of_a_pull_request_in_review_holds_as_a_run_does() {
    // #4 is in review, so it reads as InReview, and a refresh of its pull
    // request changes its paths. The factory never holds a refresh with
    // --only, so #5 waits here until the refresh ends.
    let mut v = view(vec![], vec![(4, State::InReview), (5, CanStart)]);
    let o = order(vec![], vec![], vec![4, 5]);
    let paths = named(&[(4, &["src/q.rs"]), (5, &["src/"])]);
    assert_eq!(rank(&o, &v, 2, &paths).ranked, vec![5]);
    v.working.insert(4);
    let got = rank(&o, &v, 2, &paths);
    assert!(got.ranked.is_empty(), "{:?}", got.ranked);
    assert_eq!(
        got.held[&5],
        Overlap {
            with: 4,
            busy: true,
            shared: vec!["src/q.rs".into()],
            refresh: None,
            unread: false,
        }
    );
}

#[test]
fn an_asked_refresh_holds_an_issue_and_says_so() {
    // #824: industry asked for a refresh of #40, the pull request of #4, and
    // the factory took it, so #5 waits though no label shows it yet.
    let mut v = view(
        vec![],
        vec![(4, State::InReview), (5, CanStart), (6, CanStart)],
    );
    let o = order(vec![], vec![], vec![4, 5, 6]);
    let paths = named(&[(4, &["src/q.rs"]), (5, &["src/"]), (6, &["README.md"])]);
    v.refreshing.insert(4, 40);
    let got = rank(&o, &v, 2, &paths);
    assert_eq!(got.ranked, vec![6]);
    assert_eq!(
        got.held[&5],
        Overlap {
            with: 4,
            busy: true,
            shared: vec!["src/q.rs".into()],
            refresh: Some(40),
            unread: false,
        }
    );
}

#[test]
fn a_refresh_that_meets_nothing_holds_nothing() {
    let mut v = view(vec![], vec![(4, State::InReview), (5, CanStart)]);
    let o = order(vec![], vec![], vec![4, 5]);
    let paths = named(&[(4, &["src/q.rs"]), (5, &["docs/"])]);
    v.refreshing.insert(4, 40);
    let got = rank(&o, &v, 2, &paths);
    assert_eq!(got.ranked, vec![5]);
    assert!(got.held.is_empty());
}

#[test]
fn two_issues_that_meet_are_not_picked_together() {
    let v = view(vec![], vec![(4, CanStart), (5, CanStart), (6, CanStart)]);
    let o = order(vec![Pin::Issue(5)], vec![], vec![4, 5, 6]);
    let paths = named(&[(4, &["src/q.rs"]), (5, &["src/"]), (6, &["README.md"])]);
    let got = rank(&o, &v, 3, &paths);
    // The pin goes first, and #4 waits behind it.
    assert_eq!(got.ranked, vec![5, 6]);
    assert_eq!(
        got.held[&4],
        Overlap {
            with: 5,
            busy: false,
            shared: vec!["src/q.rs".into()],
            refresh: None,
            unread: false,
        }
    );
}

#[test]
fn an_issue_naming_no_paths_is_never_held() {
    let v = view(vec![], vec![(1, Running), (2, CanStart), (3, CanStart)]);
    let o = order(vec![], vec![], vec![2, 3]);
    let got = rank(&o, &v, 3, &named(&[(1, &["lib/"])]));
    assert_eq!(got.ranked, vec![2, 3]);
    assert!(got.held.is_empty());
}

#[test]
fn a_held_issue_takes_no_lane() {
    let v = view(vec![], vec![(1, Running), (2, CanStart), (3, CanStart)]);
    let o = order(vec![], vec![], vec![2, 3]);
    let got = rank(&o, &v, 2, &named(&[(1, &["x.rs"]), (2, &["x.rs"])]));
    assert_eq!(got.ranked, vec![3]);
}

#[test]
fn the_ranking_is_every_issue_the_rule_would_start() {
    // One lane is busy and two are free, but the ranking goes on past them:
    // the factory gets the whole order, and its own lanes say how many start.
    let v = view(
        vec![(1, vec![(2, Running), (3, CanStart), (4, Waits(vec![3]))])],
        vec![
            (7, CanStart),
            (8, CanStart),
            (9, NeedsApproval),
            (10, Held),
            (11, CanStart),
        ],
    );
    let o = order(vec![Pin::Issue(11)], vec![1], vec![7, 8, 9, 10, 11]);
    let got = rank(&o, &v, 3, &named(&[(2, &["lib/"]), (8, &["lib/x.rs"])]));
    // #8 meets running #2 and is left out; #4 waits on its blocker, #9 on
    // approval, #10 is held.
    assert_eq!(got.ranked, vec![11, 7, 3]);
    assert_eq!(got.held[&8].with, 2);
    assert_eq!(got.first(3, 1), vec![11, 7]);
    assert_eq!(got.first(3, 3), Vec::<u64>::new());
    assert_eq!(pick(&o, &v, 3, 1), vec![11, 7]);
}

#[test]
fn an_issue_meeting_one_ranked_far_ahead_is_held() {
    // Past the free lanes too: #6 waits until #4, ranked ahead, has run.
    let v = view(vec![], vec![(4, CanStart), (5, CanStart), (6, CanStart)]);
    let o = order(vec![], vec![], vec![4, 5, 6]);
    let got = rank(&o, &v, 1, &named(&[(4, &["a.rs"]), (6, &["a.rs"])]));
    assert_eq!(got.ranked, vec![4, 5]);
    assert_eq!((got.held[&6].with, got.held[&6].busy), (4, false));
}

// --- Release order (spec docs/specs/2026-11-12-release-target.md) ----------

fn v(minor: u64) -> queue::milestone::Version {
    queue::milestone::Version {
        major: 0,
        minor,
        patch: 0,
    }
}

fn in_releases(mut view: View, releases: &[(u64, u64)]) -> View {
    view.releases = releases.iter().map(|&(n, m)| (n, v(m))).collect();
    view
}

#[test]
fn epics_go_in_release_order_before_epics_in_none() {
    let base = view(
        vec![
            (1, vec![(2, CanStart)]),
            (3, vec![(4, CanStart)]),
            (5, vec![(6, CanStart)]),
        ],
        vec![],
    );
    // The administrator put 1 first; 5 is in the next release, 3 in a later one.
    let v = in_releases(base, &[(5, 10), (6, 10), (3, 11), (4, 11)]);
    let o = order(vec![], vec![1, 3, 5], vec![]);
    assert_eq!(pick(&o, &v, 3, 0), vec![6, 4, 2]);
    assert_eq!(pick(&o, &v, 1, 0), vec![6]);
}

#[test]
fn priority_pins_still_come_before_the_target_release() {
    let base = view(
        vec![(1, vec![(2, CanStart)]), (3, vec![(4, CanStart)])],
        vec![],
    );
    let v = in_releases(base, &[(3, 10)]);
    let o = order(vec![Pin::Epic(1)], vec![1, 3], vec![]);
    assert_eq!(pick(&o, &v, 1, 0), vec![2]);
}

#[test]
fn work_outside_the_release_fills_lanes_it_leaves_free() {
    let base = view(
        vec![(1, vec![(2, CanStart)]), (3, vec![(4, Waits(vec![9]))])],
        vec![],
    );
    let v = in_releases(base, &[(3, 10), (4, 10)]);
    let o = order(vec![], vec![3, 1], vec![]);
    assert_eq!(
        pick(&o, &v, 2, 0),
        vec![2],
        "the target waits, a lane never idles"
    );
}

#[test]
fn within_one_release_the_administrators_order_holds() {
    let base = view(
        vec![(1, vec![(2, CanStart)]), (3, vec![(4, CanStart)])],
        vec![],
    );
    let v = in_releases(base, &[(1, 10), (3, 10)]);
    assert_eq!(pick(&order(vec![], vec![3, 1], vec![]), &v, 1, 0), vec![4]);
    assert_eq!(pick(&order(vec![], vec![1, 3], vec![]), &v, 1, 0), vec![2]);
}

#[test]
fn an_epic_in_no_milestone_takes_its_parts_earliest() {
    let base = view(
        vec![(1, vec![(2, CanStart)]), (3, vec![(4, CanStart)])],
        vec![],
    );
    let v = in_releases(base, &[(1, 12), (4, 11)]);
    assert_eq!(pick(&order(vec![], vec![1, 3], vec![]), &v, 1, 0), vec![4]);
}

#[test]
fn the_bug_lane_goes_to_the_earliest_release_bug() {
    let base = view(
        vec![(1, vec![(2, CanStart), (3, CanStart)])],
        vec![(7, CanStart), (8, CanStart)],
    );
    let v = in_releases(base, &[(8, 9)]);
    let o = order(vec![], vec![1], vec![7, 8]);
    assert_eq!(pick(&o, &v, 2, 0), vec![8, 2]);
}

#[test]
fn by_release_keeps_pins_and_moves_only_groups() {
    let base = view(
        vec![(1, vec![]), (3, vec![]), (5, vec![])],
        vec![(7, CanStart), (8, CanStart), (9, CanStart)],
    );
    let v = in_releases(base, &[(5, 10), (9, 10), (7, 11)]);
    let o = order(vec![Pin::Issue(8)], vec![1, 3, 5], vec![7, 8, 9]);
    let by = v.by_release(&o);
    assert_eq!(by.priority, vec![Pin::Issue(8)]);
    assert_eq!(by.epics, vec![5, 1, 3]);
    assert_eq!(by.loose, vec![9, 7, 8]);
}

/// A stalled issue leaves the ranking with its reason, and shadows nothing
/// behind it: no path, and no lane kept for a loose issue (#1411).
#[test]
fn a_stalled_issue_leaves_the_ranking_and_holds_nothing() {
    let v = view(
        vec![(1, vec![(2, CanStart), (3, CanStart)])],
        vec![(7, CanStart), (8, CanStart)],
    );
    let o = order(vec![Pin::Issue(7)], vec![1], vec![7, 8]);
    let paths = named(&[(7, &["src/q.rs"]), (8, &["src/q.rs"])]);
    let none = BTreeMap::new();
    let before = queue::rank(&o, &v, 3, &paths, &none);
    assert_eq!(before.ranked, vec![7, 2, 3]);
    assert_eq!(before.held[&8].with, 7);

    let stalled: BTreeMap<u64, String> = [(7, "its spec could not be fetched".to_owned())].into();
    let got = queue::rank(&o, &v, 3, &paths, &stalled);
    assert_eq!(got.ranked, vec![8, 2, 3], "#8 takes the loose lane");
    assert!(got.held.is_empty(), "{:?}", got.held);
    assert_eq!(got.skipped, stalled);

    // A stalled part of a pinned epic is left out the same way.
    let o = order(vec![Pin::Epic(1)], vec![1], vec![7, 8]);
    let stalled: BTreeMap<u64, String> = [(2, "why".to_owned())].into();
    let got = queue::rank(&o, &v, 3, &BTreeMap::new(), &stalled);
    assert!(!got.ranked.contains(&2), "{:?}", got.ranked);
    assert!(got.ranked.contains(&3), "{:?}", got.ranked);

    // An issue that could not start anyway is not called skipped.
    let v = view(vec![], vec![(7, Running), (8, CanStart)]);
    let got = queue::rank(&o, &v, 3, &BTreeMap::new(), &[(7, "x".to_owned())].into());
    assert!(got.skipped.is_empty());
}

/// A stall and the release order together: the target release's stalled
/// work steps aside, and what comes first is the next of that release, then
/// the later one's. The bug lane goes to the earliest release bug that is
/// not stalled.
#[test]
fn a_stalled_issue_in_the_target_release_gives_way_in_release_order() {
    let base = view(
        vec![
            (1, vec![(2, CanStart)]),
            (3, vec![(4, CanStart), (5, CanStart)]),
        ],
        vec![(7, CanStart), (8, CanStart)],
    );
    let v = in_releases(base, &[(3, 10), (8, 10), (1, 11)]);
    let o = order(vec![], vec![1, 3], vec![7, 8]);
    assert_eq!(
        rank(&o, &v, 2, &BTreeMap::new()).ranked,
        vec![8, 4, 5, 2, 7]
    );

    let stalled: BTreeMap<u64, String> = [(4, "why".to_owned()), (8, "why".to_owned())].into();
    let got = queue::rank(&o, &v, 2, &BTreeMap::new(), &stalled);
    assert_eq!(got.ranked, vec![7, 5, 2]);
    assert_eq!(got.skipped, stalled);
}
