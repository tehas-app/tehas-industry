//! What the queue's report says of a queue that stands still (#1410).

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use queue::{
    By, Hard, Limit, MOST, Pair, Report, State, TooMany, Unnamed, Verdict, View, Why,
    held_without_edge, plan, report, started, text,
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

/// The report of a queue read at noon, with each issue read.
fn of(edges: &[Hard], held: &BTreeMap<u64, Why>) -> Report {
    with_unread(edges, held, &[])
}

fn with_unread(edges: &[Hard], held: &BTreeMap<u64, Why>, unread: &[u64]) -> Report {
    let plan = plan(edges, held, &BTreeSet::new()).map_err(|e| e.to_string());
    report("shop", TWELVE, &unread.iter().copied().collect(), plan)
}

#[test]
fn an_approval_is_a_dead_end_only_with_an_issue_behind_it() {
    let view = view(vec![], vec![(5, State::NeedsApproval)]);
    let held = held_without_edge(&view, &BTreeSet::new());

    let alone = of(&[], &held);
    assert_eq!((alone.verdict, alone.roots.len()), (Verdict::NoDeadEnds, 0));
    assert_eq!(text(&alone), "shop, read at 12:00 UTC: no dead ends\n");

    // A pause is said beside the verdict, and changes none.
    let line = "- The factory is paused: it starts nothing until a person resumes it\n";
    let mut paused = alone.clone();
    paused.paused = Some(true);
    assert_eq!(queue::code(&paused), 0);
    assert_eq!(text(&paused), text(&alone) + line);
    for not in [None, Some(false)] {
        paused.paused = not;
        assert_eq!(text(&paused), text(&alone));
    }

    // So is what the factory says holds its starts, and a pause is said once.
    let mut drained = alone.clone();
    let mut hold = queue::Hold {
        why: "limit".to_owned(),
        text: "\"holding: the limit allows 0 cycles at once\"".to_owned(),
    };
    drained.hold = Some(hold.clone());
    assert_eq!(queue::code(&drained), 0);
    let said = "- The factory started nothing then, whatever waits. It says \"holding: the limit \
                allows 0 cycles at once\"\n";
    assert_eq!(text(&drained), text(&alone) + said);
    hold.why = "pause".to_owned();
    (drained.hold, drained.paused) = (Some(hold), Some(true));
    assert_eq!(text(&drained), text(&alone) + line);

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
    assert_eq!(r.verdict, Verdict::NoDeadEnds);
    assert_eq!(r.take_back, [Pair { from: 1, on: 3 }]);
    assert_eq!(
        text(&r),
        "shop, read at 12:00 UTC: no dead ends\n\
         - A later sync takes back the link that says #1 waits on #3\n"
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
         - In a cycle of its own, #6 waits on itself, said by a person's link\n"
    );
}

#[test]
fn what_was_not_read_is_never_moving() {
    let chain: Vec<(u64, u64)> = (0..MOST as u64).map(|n| (n, n + 1)).collect();
    let refused = plan(&by(By::Marker, &chain), &BTreeMap::new(), &BTreeSet::new())
        .map_err(|e| e.to_string());
    let failed = Err("the read timed out".to_owned());
    let why = "257 issues have an edge, more than the 256 that are taken";
    for (plan, why) in [(refused, why), (failed, "the read timed out")] {
        let r = report("shop", TWELVE, &BTreeSet::new(), plan);
        assert_eq!(r.verdict, Verdict::NotRead);
        assert_eq!(r.not_read.as_deref(), Some(why));
        assert_eq!(text(&r), format!("shop, at 12:00 UTC: not read: {why}\n"));
    }
}

/// Nobody knows whether an issue that did not read can start, nor what else
/// it holds.
#[test]
fn a_queue_with_an_unread_issue_is_never_moving() {
    let edges = by(By::Marker, &[(6, 5)]);
    let r = with_unread(&edges, &BTreeMap::new(), &[5]);
    assert_eq!((r.verdict, r.roots.len()), (Verdict::NotRead, 0));
    assert_eq!(
        text(&r),
        "shop, read at 12:00 UTC: not read in full\n\
         - 1 open issue did not read: #5\n"
    );
    let all = with_unread(&edges, &BTreeMap::new(), &[]);
    assert_eq!(all.verdict, Verdict::NoDeadEnds);
}

#[test]
fn a_dead_end_stays_one_beside_unread_issues() {
    let edges = by(By::Marker, &[(6, 5), (8, 7)]);
    let r = with_unread(&edges, &[(7, Why::Approval)].into(), &[9, 5]);
    assert_eq!(r.verdict, Verdict::DeadEnds);
    assert_eq!(
        text(&r),
        "shop, read at 12:00 UTC: dead ends\n\
         - #7 needs approval. 1 issue waits on it: #8\n\
         - 2 open issues did not read: #5, #9\n"
    );
}

/// 5 is on a longer way round and not in the cycle that the line names, so
/// it is named with those that wait.
#[test]
fn a_cycle_names_what_waits_on_it() {
    let two = [(2, 3), (3, 2), (4, 3)];
    let line = "shop, read at 12:00 UTC: dead ends\n\
                - These wait on each other: #2 on #3 on #2. To cut: #2 waits on #3, \
                said by a blocked marker.";
    let said = |pairs: &[(u64, u64)]| text(&of(&by(By::Marker, pairs), &BTreeMap::new()));
    assert_eq!(said(&two), format!("{line} 1 issue waits on it: #4\n"));
    let longer = [&two[..], &[(3, 5), (5, 2)]].concat();
    assert_eq!(
        said(&longer),
        format!("{line} 2 issues wait on it: #4, #5\n")
    );
    let itself = said(&[(6, 6), (7, 6)]);
    let want = "- In a cycle of its own, #6 waits on itself, said by a blocked marker. 1 issue waits on it: #7\n";
    assert!(itself.ends_with(want), "{itself}");
}

#[test]
fn a_reason_stays_on_its_line() {
    let why = "it failed:\r\n- #1 is free\u{1b}[2J\u{2028}  now\n".to_owned();
    let r = report("shop", TWELVE, &BTreeSet::new(), Err(why));
    let want = "shop, at 12:00 UTC: not read: it failed: - #1 is free [2J now\n";
    assert_eq!(text(&r), want);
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

/// The report of `view`, read at noon, with the edges that the caller read.
fn of_view(view: &View, edges: &[Hard]) -> Report {
    let held = held_without_edge(view, &BTreeSet::new());
    let plan = plan(edges, &held, &started(view)).map_err(|e| e.to_string());
    report("shop", TWELVE, &BTreeSet::new(), plan)
}

/// A part that needs approval holds what waits on its epic, and nobody when
/// nothing does: an epic itself is not held up.
#[test]
fn an_approval_under_an_epic_holds_what_waits_on_the_epic() {
    let part = (10, vec![(11, State::NeedsApproval), (12, State::CanStart)]);
    let queue = view(vec![part], vec![(5, State::Waits(vec![10]))]);
    let r = of_view(&queue, &queue.follow_epics(by(By::Marker, &[(5, 10)])));
    assert_eq!(r.verdict, Verdict::DeadEnds);
    let roots: Vec<(u64, &[u64])> = r.roots.iter().map(|r| (r.issue, &r.holds[..])).collect();
    assert_eq!(roots, [(11, &[5][..])]);

    let alone = of_view(&queue, &by(By::Part, &[(10, 11), (10, 12)]));
    assert_eq!(alone.verdict, Verdict::NoDeadEnds);
}

#[test]
fn a_cycle_through_an_epic_names_no_epic_behind_it() {
    let edges = [
        by(By::Part, &[(10, 11), (20, 11)]),
        by(By::PersonLink, &[(11, 10), (5, 20)]),
    ];
    let r = of(&edges.concat(), &BTreeMap::new());
    assert_eq!(r.cycles[0].holds, [5]);
}

/// Every state in which an issue has started.
fn at_work() -> Vec<State> {
    vec![
        State::Running,
        State::Planning,
        State::Phase("tehas:p-audit-check".into()),
        State::InReview,
        State::Stuck(70),
    ]
}

#[test]
fn an_issue_at_work_waits_on_no_approval() {
    let link = by(By::PersonLink, &[(5, 6)]);
    for state in at_work() {
        let queue = view(vec![], vec![(5, state), (6, State::NeedsApproval)]);
        let r = of_view(&queue, &link);
        assert_eq!(
            r.verdict,
            Verdict::NoDeadEnds,
            "{:?}",
            queue.loose[&5].state
        );
    }
    // The same of an issue in two epics, whichever says it.
    for two in [
        [State::InReview, State::Held],
        [State::Held, State::InReview],
    ] {
        let [a, b] = two.map(|s| vec![(5, s)]);
        let queue = view(vec![(1, a), (2, b)], vec![(6, State::NeedsApproval)]);
        assert_eq!(of_view(&queue, &link).verdict, Verdict::NoDeadEnds);
    }
}

/// What the other copy waits on is no edge once the issue has started, so
/// the hold is the one thing that says why it stands.
#[test]
fn a_stuck_issue_is_held_whatever_its_other_copy_waits_on() {
    let edges = by(By::Marker, &[(5, 7), (6, 5)]);
    let waits = State::Waits(vec![7]);
    for two in [[State::Stuck(70), waits.clone()], [waits, State::Stuck(70)]] {
        let [a, b] = two.map(|s| vec![(5, s)]);
        let loose = vec![(6, State::Waits(vec![5])), (7, State::CanStart)];
        let r = of_view(&view(vec![(1, a), (2, b)], loose), &edges);
        let roots: Vec<(u64, Why)> = r.roots.iter().map(|r| (r.issue, r.why)).collect();
        assert_eq!(roots, [(5, Why::Stopped)]);
    }
}

#[test]
fn a_circle_through_an_issue_at_work_is_no_question() {
    let mut edges = by(By::PersonLink, &[(5, 6)]);
    edges.extend(by(By::Marker, &[(6, 5)]));
    let waits = (6, State::Waits(vec![5]));
    let queue = view(vec![], vec![(5, State::InReview), waits.clone()]);
    let r = of_view(&queue, &edges);
    assert_eq!((r.verdict, r.cycles), (Verdict::NoDeadEnds, vec![]));
    // Neither has started: it is one.
    let queue = view(vec![], vec![(5, State::Waits(vec![6])), waits]);
    assert_eq!(of_view(&queue, &edges).cycles.len(), 1);
}

#[test]
fn an_old_link_of_an_issue_at_work_is_taken_back() {
    let queue = view(vec![], vec![(5, State::InReview), (6, State::CanStart)]);
    let r = of_view(&queue, &by(By::AppLink, &[(5, 6)]));
    assert_eq!(r.take_back, [Pair { from: 5, on: 6 }]);
    assert_eq!(r.verdict, Verdict::NoDeadEnds);
}

/// A refused link and an order without inheritance are said whatever the
/// verdict is, and change none.
#[test]
fn what_the_caller_adds_is_said() {
    let many = |found| Some(TooMany { found, most: MOST });
    let add = |mut r: Report| {
        r.stays = vec![Pair { from: 3, on: 2 }];
        r.limit.places = many(300);
        text(&r)
    };
    let lines = "- The code host refused to take back industry's link that says #3 waits on #2. \
                 A person removes it on #3\n\
                 - 300 issues have an edge, more than the 256 that are taken: \
                 what others wait on keeps its own place in the order\n";
    let moving = add(of(&[], &BTreeMap::new()));
    assert_eq!(
        moving,
        format!("shop, read at 12:00 UTC: no dead ends\n{lines}")
    );
    let mut refused = report("shop", TWELVE, &BTreeSet::new(), Err("no plan".into()));
    refused.limit.plan = many(301);
    let want = format!("shop, at 12:00 UTC: not read: no plan\n{lines}");
    assert_eq!(add(refused), want, "the first line has the plan's reason");
}

/// The harm: most of a line waits behind one issue for the files they name, no link says
/// so, and the report calls the queue one without dead ends and names nobody.
#[test]
fn the_issues_that_wait_for_a_path_are_named_behind_the_one_they_wait_for() {
    let o = |with, busy, shared: &[&str]| queue::Overlap {
        with,
        busy,
        shared: shared.iter().map(|&p| p.to_owned()).collect(),
        refresh: None,
        unread: false,
    };
    let mut held: BTreeMap<u64, queue::Overlap> = (20..37)
        .map(|n| (n, o(7, false, &["src/", "src/a.rs"])))
        .collect();
    held.insert(40, o(7, false, &["docs/x.md", "src/b.rs"]));
    held.insert(41, o(9, true, &["lib/q.rs"]));
    let refresh = queue::Overlap {
        refresh: Some(104),
        ..o(9, true, &["lib/r.rs"])
    };
    held.insert(42, refresh);
    let unread = queue::Overlap {
        unread: true,
        ..o(3, false, &["lib/z\n- #1 is free"])
    };
    held.insert(43, unread);

    let mut r = of(&[], &BTreeMap::new());
    r.behind = queue::behind(&held);
    assert_eq!((r.verdict, queue::code(&r)), (Verdict::NoDeadEnds, 0));
    let all: BTreeSet<u64> = r.behind.iter().flat_map(|b| b.holds.clone()).collect();
    assert_eq!(all, held.keys().copied().collect());
    assert_eq!(
        text(&r),
        "shop, read at 12:00 UTC: no dead ends\n\
         - #3 did not read, so it may change any file. 1 issue waits behind it for what both may \
         change, lib/z - #1 is free: #43\n\
         - #7 goes first and has not started. 18 issues wait behind it for what both may change, \
         docs/x.md, src/, src/a.rs and 1 more: #20, #21, #22, #23, #24, #25, #26, #27, #28, #29 \
         and 8 more\n\
         - #9 is in progress. 1 issue waits behind it for what both may change, lib/q.rs: #41\n\
         - The pull request of #9 is being refreshed. 1 issue waits behind it for what both may \
         change, lib/r.rs: #42\n"
    );
}

/// The report goes into a file and to another program, which can be of
/// another version: its words are held here.
#[test]
fn a_report_is_the_same_in_json() {
    let mut edges = by(By::Marker, &[(2, 1), (3, 3)]);
    edges.extend(by(By::AppLink, &[(4, 2)]));
    let mut r = with_unread(&edges, &[(1, Why::Approval)].into(), &[9]);
    r.stays = vec![Pair { from: 3, on: 2 }];
    r.paused = Some(true);
    r.hold = Some(queue::Hold {
        why: "disk".to_owned(),
        text: "\"the disk is full\"".to_owned(),
    });
    r.behind = vec![queue::Behind {
        issue: 7,
        at: queue::At::First,
        holds: vec![8],
        paths: vec!["src/".to_owned()],
    }];
    r.limit.plan = Some(TooMany {
        found: 300,
        most: MOST,
    });
    let want = serde_json::json!({
        "factory": "shop",
        "read_at": 43200,
        "verdict": "dead_ends",
        "roots": [{"issue": 1, "why": "approval", "holds": [2]}],
        "cycles": [{
            "ask": {"cycle": [3, 3], "cut": {"from": 3, "on": 3}, "by": ["marker"]},
            "holds": [],
        }],
        "take_back": [{"from": 4, "on": 2}],
        "unread": [9],
        "not_read": null,
        "stays": [{"from": 3, "on": 2}],
        "paused": true,
        "hold": {"why": "disk", "text": "\"the disk is full\""},
        "behind": [{"issue": 7, "at": "first", "holds": [8], "paths": ["src/"]}],
        "limit": {"plan": {"found": 300, "most": 256}, "places": null},
    });
    assert_eq!(serde_json::to_value(&r).unwrap(), want);
    assert_eq!(serde_json::from_value::<Report>(want.clone()).unwrap(), r);
    // One written before the caller's fields were there.
    let mut older = want;
    let fields = older.as_object_mut().unwrap();
    fields.remove("stays");
    fields.remove("paused");
    fields.remove("hold");
    fields.remove("behind");
    fields.remove("limit");
    let r = Report {
        stays: vec![],
        paused: None,
        hold: None,
        behind: vec![],
        limit: Limit::default(),
        ..r
    };
    assert_eq!(serde_json::from_value::<Report>(older).unwrap(), r);
    let word = |by: By| serde_json::to_value(by).unwrap();
    assert_eq!(word(By::AppLinkStays), "app_link_stays");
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
        let all = plan(&edges, &held, &BTreeSet::new()).unwrap();
        for root in &all.roots {
            let start = format!("- #{} ", root.issue);
            let lines = said.lines().filter(|l| l.starts_with(&start)).count();
            prop_assert_eq!(lines, usize::from(!root.holds.is_empty()), "{}", said);
        }
        let stands = !all.asks.is_empty() || all.roots.iter().any(|r| !r.holds.is_empty());
        prop_assert_eq!(r.verdict == Verdict::DeadEnds, stands);
        prop_assert_eq!(r.verdict == Verdict::NoDeadEnds, !stands);
    }
}
