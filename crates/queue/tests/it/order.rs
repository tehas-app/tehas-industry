use queue::{
    Move, Order, Pin, State, View, apply, describe, held_back, keep, put_back, reconcile, settle,
};

use super::support::view;

fn order(priority: Vec<Pin>, epics: Vec<u64>, loose: Vec<u64>) -> Order {
    Order {
        priority,
        epics,
        loose,
    }
}

use State::{CanStart, Held, InReview, NeedsApproval, Planning, Running, Waits};

/// Epics 1 (parts 2, 3) and 4 (part 5), loose 7, 8 and 9.
fn sample() -> View {
    view(
        vec![
            (1, vec![(2, CanStart), (3, CanStart)]),
            (4, vec![(5, CanStart)]),
        ],
        vec![(7, CanStart), (8, CanStart), (9, CanStart)],
    )
}

fn sample_order() -> Order {
    order(vec![], vec![1, 4], vec![7, 8, 9])
}

#[test]
fn pin_issue_inserts_at_place() {
    let o = order(vec![Pin::Epic(4), Pin::Issue(8)], vec![1, 4], vec![7, 8, 9]);
    let m = Move::Pin {
        pin: Pin::Issue(9),
        at: 1,
    };
    let got = apply(&o, &sample(), &m).unwrap();
    assert_eq!(
        got.priority,
        vec![Pin::Epic(4), Pin::Issue(9), Pin::Issue(8)]
    );
    assert_eq!(got.epics, o.epics);
    assert_eq!(got.loose, o.loose);
}

#[test]
fn pin_a_part_of_an_epic() {
    let m = Move::Pin {
        pin: Pin::Issue(3),
        at: 0,
    };
    let got = apply(&sample_order(), &sample(), &m).unwrap();
    assert_eq!(got.priority, vec![Pin::Issue(3)]);
}

#[test]
fn pin_twice_moves_it() {
    let o = order(
        vec![Pin::Issue(7), Pin::Issue(8), Pin::Issue(9)],
        vec![1, 4],
        vec![7, 8, 9],
    );
    let m = Move::Pin {
        pin: Pin::Issue(9),
        at: 0,
    };
    let got = apply(&o, &sample(), &m).unwrap();
    assert_eq!(
        got.priority,
        vec![Pin::Issue(9), Pin::Issue(7), Pin::Issue(8)]
    );

    let m = Move::Pin {
        pin: Pin::Issue(7),
        at: 2,
    };
    let got = apply(&o, &sample(), &m).unwrap();
    assert_eq!(
        got.priority,
        vec![Pin::Issue(8), Pin::Issue(9), Pin::Issue(7)]
    );
}

#[test]
fn unpin_removes() {
    let o = order(vec![Pin::Epic(1), Pin::Issue(8)], vec![1, 4], vec![7, 8, 9]);
    let m = Move::Unpin { pin: Pin::Epic(1) };
    let got = apply(&o, &sample(), &m).unwrap();
    assert_eq!(got.priority, vec![Pin::Issue(8)]);
    // Unpinning what is not pinned changes nothing: a drag and a chat change
    // may race.
    assert_eq!(apply(&got, &sample(), &m).unwrap(), got);
}

#[test]
fn epic_move_reorders() {
    let m = Move::Epic { epic: 4, at: 0 };
    let got = apply(&sample_order(), &sample(), &m).unwrap();
    assert_eq!(got.epics, vec![4, 1]);
    assert_eq!(got.loose, vec![7, 8, 9]);
}

#[test]
fn loose_move_reorders() {
    let m = Move::Loose { issue: 7, at: 2 };
    let got = apply(&sample_order(), &sample(), &m).unwrap();
    assert_eq!(got.loose, vec![8, 9, 7]);
    let m = Move::Loose { issue: 9, at: 0 };
    let got = apply(&sample_order(), &sample(), &m).unwrap();
    assert_eq!(got.loose, vec![9, 7, 8]);
}

#[test]
fn at_past_end_goes_last() {
    let got = apply(
        &sample_order(),
        &sample(),
        &Move::Loose { issue: 7, at: 99 },
    )
    .unwrap();
    assert_eq!(got.loose, vec![8, 9, 7]);
    let got = apply(&sample_order(), &sample(), &Move::Epic { epic: 1, at: 99 }).unwrap();
    assert_eq!(got.epics, vec![4, 1]);
    let o = order(vec![Pin::Issue(8)], vec![1, 4], vec![7, 8, 9]);
    let m = Move::Pin {
        pin: Pin::Epic(1),
        at: 99,
    };
    let got = apply(&o, &sample(), &m).unwrap();
    assert_eq!(got.priority, vec![Pin::Issue(8), Pin::Epic(1)]);
}

#[test]
fn epic_into_loose_is_refused() {
    let err = apply(&sample_order(), &sample(), &Move::Loose { issue: 1, at: 0 }).unwrap_err();
    assert!(err.contains("is an epic"), "{err}");
}

#[test]
fn part_of_epic_cannot_move_inside_it() {
    let err = apply(&sample_order(), &sample(), &Move::Loose { issue: 3, at: 0 }).unwrap_err();
    assert!(err.contains("keeps its chain order"), "{err}");
    assert!(err.contains("#1"), "{err}");
}

#[test]
fn issue_moved_as_an_epic_is_refused() {
    let err = apply(&sample_order(), &sample(), &Move::Epic { epic: 7, at: 0 }).unwrap_err();
    assert!(err.contains("not an epic"), "{err}");
    let m = Move::Pin {
        pin: Pin::Epic(7),
        at: 0,
    };
    let err = apply(&sample_order(), &sample(), &m).unwrap_err();
    assert!(err.contains("not an epic"), "{err}");
}

#[test]
fn a_running_issue_moves_and_pins() {
    let v = view(
        vec![(1, vec![(2, Running), (3, CanStart)])],
        vec![(7, Running), (8, CanStart)],
    );
    let o = order(vec![], vec![1], vec![8, 7]);
    let got = apply(&o, &v, &Move::Loose { issue: 7, at: 0 }).unwrap();
    assert_eq!(got.loose, vec![7, 8]);
    let got = apply(
        &o,
        &v,
        &Move::Pin {
            pin: Pin::Issue(7),
            at: 0,
        },
    )
    .unwrap();
    assert_eq!(got.priority, vec![Pin::Issue(7)]);
    let got = apply(
        &o,
        &v,
        &Move::Pin {
            pin: Pin::Issue(2),
            at: 0,
        },
    )
    .unwrap();
    assert_eq!(got.priority, vec![Pin::Issue(2)]);
    // A running part still keeps its epic's chain order.
    let err = apply(&o, &v, &Move::Loose { issue: 2, at: 0 }).unwrap_err();
    assert!(err.contains("keeps its chain order"), "{err}");
}

#[test]
fn an_epic_with_a_part_under_way_moves_and_pins() {
    let mut v = view(
        vec![
            (1, vec![(2, Running), (3, CanStart)]),
            (4, vec![(5, CanStart), (6, Planning)]),
            (7, vec![(8, Held), (9, CanStart)]),
            (10, vec![(11, InReview)]),
        ],
        vec![],
    );
    // A refresh, and a cycle on a pull request, count as under way too.
    v.refreshing.insert(8, 20);
    v.working.insert(11);
    let o = order(vec![], vec![1, 4, 7, 10], vec![]);
    for epic in [1, 4, 7, 10] {
        let got = apply(&o, &v, &Move::Epic { epic, at: 99 }).unwrap();
        assert_eq!(got.epics.last(), Some(&epic), "#{epic}");
        let pin = Move::Pin {
            pin: Pin::Epic(epic),
            at: 0,
        };
        let got = apply(&o, &v, &pin).unwrap();
        assert_eq!(got.priority, vec![Pin::Epic(epic)], "#{epic}");
    }
}

#[test]
fn an_epic_whose_parts_wait_or_are_held_still_moves() {
    let v = view(
        vec![(1, vec![(2, Held), (3, Waits(vec![2])), (4, NeedsApproval)])],
        vec![],
    );
    let o = order(vec![], vec![1], vec![]);
    assert!(apply(&o, &v, &Move::Epic { epic: 1, at: 0 }).is_ok());
}

#[test]
fn planned_issue_moves_and_leaves_priority() {
    let v = view(vec![], vec![(7, Planning), (8, CanStart)]);
    let o = order(vec![Pin::Issue(7)], vec![], vec![7, 8]);
    let got = apply(&o, &v, &Move::Loose { issue: 7, at: 1 }).unwrap();
    assert_eq!(got.loose, vec![8, 7]);
    assert_eq!(settle(&o, &v).priority, Vec::<Pin>::new());
}

#[test]
fn unknown_issue_is_refused() {
    let moves = [
        Move::Pin {
            pin: Pin::Issue(42),
            at: 0,
        },
        Move::Pin {
            pin: Pin::Epic(42),
            at: 0,
        },
        Move::Epic { epic: 42, at: 0 },
        Move::Loose { issue: 42, at: 0 },
    ];
    for m in &moves {
        let err = apply(&sample_order(), &sample(), m).unwrap_err();
        assert!(err.contains("#42"), "{m:?}: {err}");
        assert!(err.contains("not open"), "{m:?}: {err}");
    }
}

#[test]
fn moves_read_as_tagged_json() {
    let m: Move = serde_json::from_str(r#"{"kind":"pin","pin":{"issue":9},"at":0}"#).unwrap();
    assert_eq!(
        m,
        Move::Pin {
            pin: Pin::Issue(9),
            at: 0
        }
    );
    let m: Move = serde_json::from_str(r#"{"kind":"unpin","pin":{"epic":1}}"#).unwrap();
    assert_eq!(m, Move::Unpin { pin: Pin::Epic(1) });
    let m: Move = serde_json::from_str(r#"{"kind":"epic","epic":4,"at":1}"#).unwrap();
    assert_eq!(m, Move::Epic { epic: 4, at: 1 });
    let m: Move = serde_json::from_str(r#"{"kind":"loose","issue":7,"at":2}"#).unwrap();
    assert_eq!(m, Move::Loose { issue: 7, at: 2 });
    assert_eq!(
        serde_json::to_string(&Move::Pin {
            pin: Pin::Issue(9),
            at: 0
        })
        .unwrap(),
        r#"{"kind":"pin","pin":{"issue":9},"at":0}"#
    );
}

#[test]
fn reconcile_drops_closed_and_appends_new() {
    let v = view(
        vec![(1, vec![(2, CanStart)]), (9, vec![(10, CanStart)])],
        vec![],
    );
    let got = reconcile(&order(vec![], vec![4, 1], vec![]), &v);
    assert_eq!(got.epics, vec![1, 9]);
}

#[test]
fn reconcile_keeps_order_and_appends_in_ascending_number() {
    let v = view(
        vec![(1, vec![(2, CanStart)])],
        vec![(12, CanStart), (7, CanStart), (11, CanStart), (8, CanStart)],
    );
    let o = order(
        vec![Pin::Issue(6), Pin::Issue(2), Pin::Epic(4), Pin::Epic(1)],
        vec![1],
        vec![8, 6, 7, 8],
    );
    let got = reconcile(&o, &v);
    assert_eq!(got.priority, vec![Pin::Issue(2), Pin::Epic(1)]);
    assert_eq!(got.epics, vec![1]);
    assert_eq!(got.loose, vec![8, 7, 11, 12]);
}

#[test]
fn settle_unpins_a_started_issue() {
    let v = view(
        vec![(1, vec![(2, Running), (3, CanStart)])],
        vec![(7, Running), (8, CanStart)],
    );
    let o = order(
        vec![
            Pin::Issue(7),
            Pin::Issue(2),
            Pin::Issue(8),
            Pin::Issue(3),
            Pin::Issue(42),
        ],
        vec![1],
        vec![7, 8],
    );
    let got = settle(&o, &v);
    assert_eq!(got.priority, vec![Pin::Issue(8), Pin::Issue(3)]);
    assert_eq!(got.epics, o.epics);
    assert_eq!(got.loose, o.loose);
}

#[test]
fn settle_keeps_epic_while_parts_wait() {
    for state in [CanStart, Waits(vec![2]), NeedsApproval] {
        let v = view(vec![(1, vec![(2, Running), (3, state.clone())])], vec![]);
        let o = order(vec![Pin::Epic(1)], vec![1], vec![]);
        assert_eq!(settle(&o, &v).priority, vec![Pin::Epic(1)], "{state:?}");
    }
}

#[test]
fn settle_unpins_finished_epic() {
    let v = view(
        vec![(1, vec![(2, Running), (3, State::InReview)]), (4, vec![])],
        vec![],
    );
    let o = order(
        vec![Pin::Epic(1), Pin::Epic(4), Pin::Epic(42)],
        vec![1, 4],
        vec![],
    );
    assert_eq!(settle(&o, &v).priority, vec![]);
}

/// The note for `m` made on `o`, read from the order `apply` gives.
fn note(o: &Order, v: &View, m: &Move) -> String {
    describe(m, &apply(o, v, m).unwrap(), v)
}

#[test]
fn describe_names_place_from_one() {
    let v = sample();
    let o = order(vec![Pin::Epic(4), Pin::Issue(8)], vec![1, 4], vec![7, 8, 9]);
    let m = Move::Pin {
        pin: Pin::Issue(9),
        at: 0,
    };
    assert_eq!(note(&o, &v, &m), "Moved #9 to Priority: it goes next");
    let m = Move::Pin {
        pin: Pin::Issue(9),
        at: 2,
    };
    assert_eq!(note(&o, &v, &m), "Moved #9 to place 3 in Priority");
    let m = Move::Pin {
        pin: Pin::Epic(1),
        at: 0,
    };
    assert_eq!(
        note(&o, &v, &m),
        "Moved epic #1 to Priority: its parts go next"
    );
    assert_eq!(
        note(&o, &v, &Move::Unpin { pin: Pin::Issue(9) }),
        "Took #9 out of Priority"
    );
    assert_eq!(
        note(&o, &v, &Move::Unpin { pin: Pin::Epic(1) }),
        "Took epic #1 out of Priority"
    );
    assert_eq!(
        note(&o, &v, &Move::Epic { epic: 4, at: 0 }),
        "Moved epic #4 to place 1 in Epics"
    );
    assert_eq!(
        note(&o, &v, &Move::Loose { issue: 8, at: 1 }),
        "Moved #8 to place 2 in Bugs and chores"
    );
    // Past the end is the last place, as apply puts it.
    assert_eq!(
        note(&o, &v, &Move::Loose { issue: 8, at: 99 }),
        "Moved #8 to place 3 in Bugs and chores"
    );
    assert_eq!(
        note(&o, &v, &Move::Epic { epic: 1, at: 99 }),
        "Moved epic #1 to place 2 in Epics"
    );
    let m = Move::Pin {
        pin: Pin::Issue(9),
        at: 99,
    };
    assert_eq!(note(&o, &v, &m), "Moved #9 to place 3 in Priority");
    // Moving a pin already there to past the end does not count it twice.
    let m = Move::Pin {
        pin: Pin::Epic(4),
        at: 99,
    };
    assert_eq!(note(&o, &v, &m), "Moved epic #4 to place 2 in Priority");
}

#[test]
fn describe_says_why_a_pin_does_not_go_next() {
    let v = view(
        vec![
            (1, vec![(2, State::Held), (3, Waits(vec![2]))]),
            (4, vec![(5, CanStart)]),
        ],
        vec![
            (7, State::Held),
            (8, Waits(vec![5, 7])),
            (9, NeedsApproval),
            (10, Running),
            (11, State::Stuck(12)),
        ],
    );
    let o = order(vec![], vec![1, 4], vec![7, 8, 9, 10, 11]);
    let pin = |pin: Pin, at: usize| Move::Pin { pin, at };
    assert_eq!(
        note(&o, &v, &pin(Pin::Issue(11), 0)),
        "Moved #11 to place 1 in Priority: its pull request #12 is stuck"
    );
    assert_eq!(
        note(&o, &v, &pin(Pin::Issue(7), 0)),
        "Moved #7 to place 1 in Priority: it is held, so it does not start"
    );
    assert_eq!(
        note(&o, &v, &pin(Pin::Issue(8), 0)),
        "Moved #8 to place 1 in Priority: it waits on #5 and #7"
    );
    assert_eq!(
        note(&o, &v, &pin(Pin::Issue(9), 0)),
        "Moved #9 to place 1 in Priority: it needs approval"
    );
    assert_eq!(
        note(&o, &v, &pin(Pin::Epic(1), 0)),
        "Moved epic #1 to place 1 in Priority: none of its parts can start yet"
    );
    // Further down the strip the reason is given too.
    let o = order(vec![Pin::Epic(4)], vec![1, 4], vec![7, 8, 9, 10]);
    assert_eq!(
        note(&o, &v, &pin(Pin::Issue(7), 1)),
        "Moved #7 to place 2 in Priority: it is held, so it does not start"
    );
}

#[test]
fn epic_pinned_as_an_issue_is_refused() {
    let m = Move::Pin {
        pin: Pin::Issue(1),
        at: 0,
    };
    let err = apply(&sample_order(), &sample(), &m).unwrap_err();
    assert_eq!(err, "#1 is an epic: pin it as an epic.");
}

#[test]
fn a_held_ticket_and_one_in_review_say_which_they_are() {
    let v = view(vec![], vec![(7, Held), (8, InReview)]);
    assert_eq!(
        held_back(&Pin::Issue(7), &v).as_deref(),
        Some("it is held, so it does not start")
    );
    assert_eq!(
        held_back(&Pin::Issue(8), &v).as_deref(),
        Some("it is in review, so it does not start")
    );
}

#[test]
fn an_issue_in_a_plugins_phase_is_kept_and_named_by_its_label() {
    let phase = || State::Phase("tehas:p-audit-review".into());
    let v = view(vec![(1, vec![(2, phase())])], vec![(7, phase())]);
    assert_eq!(
        held_back(&Pin::Issue(7), &v).as_deref(),
        Some("it is in tehas:p-audit-review, which the factory moves on")
    );
    let o = Order {
        priority: vec![Pin::Issue(7)],
        epics: vec![1],
        loose: vec![7],
    };
    assert_eq!(settle(&o, &v).priority, vec![Pin::Issue(7)]);
    assert_eq!(queue::line::counts(&v).running, 2);
}

/// [`sample`] in which #8 and #3, a part of epic 1, did not read.
fn some_unread() -> View {
    let mut v = sample();
    v.loose.remove(&8);
    v.epics.get_mut(&1).unwrap().parts.pop();
    v.unread = [(8, None), (3, Some(1))].into();
    v
}

/// A place counts what a person sees, so a move lands beside the same
/// ticket whether or not one that did not read stands between.
#[test]
fn a_move_counts_only_what_is_shown() {
    let v = some_unread();
    let o = keep(&order(vec![], vec![1, 4], vec![8, 7, 9]), &v);
    assert_eq!(o.loose, [8, 7, 9]);
    assert_eq!(reconcile(&o, &v).loose, [7, 9]);
    for (issue, at, loose, says) in [
        (9, 0, [9, 8, 7], 1),
        (7, 0, [7, 8, 9], 1),
        (7, 1, [8, 9, 7], 2),
        (9, 5, [8, 7, 9], 2),
    ] {
        let m = Move::Loose { issue, at };
        let after = apply(&o, &v, &m).unwrap();
        assert_eq!(after.loose, loose, "{m:?}");
        assert_eq!(
            describe(&m, &after, &v),
            format!("Moved #{issue} to place {says} in Bugs and chores")
        );
    }
}

/// A part of an epic that did read has no place among the loose issues,
/// and a pin of its own stays.
#[test]
fn a_part_that_did_not_read_is_not_kept_as_loose() {
    let v = some_unread();
    let o = order(vec![Pin::Issue(3)], vec![1, 4], vec![3, 8, 7, 9]);
    let kept = settle(&keep(&o, &v), &v);
    assert_eq!(kept, order(vec![Pin::Issue(3)], vec![1, 4], vec![8, 7, 9]));
}

/// What did not read is never in the ranking, wherever it is kept.
#[test]
fn what_did_not_read_is_not_ranked() {
    let v = some_unread();
    let pins = vec![Pin::Issue(8), Pin::Issue(3)];
    let o = keep(&order(pins, vec![1, 4], vec![8, 7, 9]), &v);
    assert_eq!(o.priority.len(), 2);
    let picked = queue::rank(&o, &v, 2, &Default::default(), &Default::default());
    assert!(!picked.ranked.contains(&8) && !picked.ranked.contains(&3));
    assert!(picked.ranked.contains(&7), "{:?}", picked.ranked);
}

#[test]
fn what_did_not_read_is_put_back_at_its_index() {
    let mut v = sample();
    v.unread = [(4, None), (8, None)].into();
    v.epics.remove(&4);
    v.loose.remove(&8);
    let kept = order(vec![Pin::Epic(4)], vec![4, 1], vec![7, 8, 9]);
    let planned = order(vec![], vec![1], vec![9, 7]);
    let want = order(vec![Pin::Epic(4)], vec![4, 1], vec![9, 8, 7]);
    assert_eq!(put_back(&kept, planned, &v, None), want);
}

/// A plan made while the ticket still read names it; it stands once.
#[test]
fn what_the_plan_still_names_is_put_back_once() {
    let mut v = sample();
    v.unread = [(8, None)].into();
    v.loose.remove(&8);
    let kept = order(vec![], vec![1, 4], vec![7, 8, 9]);
    let planned = order(vec![], vec![1, 4], vec![8, 9, 7]);
    let want = order(vec![], vec![1, 4], vec![9, 8, 7]);
    assert_eq!(put_back(&kept, planned, &v, None), want);
}

/// What a person moved to the top is first, and what did not read right
/// behind it; moved elsewhere, it moves nothing that did not read.
#[test]
fn what_is_moved_to_the_top_stands_before_what_did_not_read() {
    let mut v = sample();
    v.unread = [(7, None), (1, None)].into();
    v.loose.remove(&7);
    v.epics.remove(&1);
    let kept = order(vec![], vec![1, 4], vec![7, 8, 9]);
    let put = |epics: &[u64], loose: &[u64], top: u64| {
        let planned = order(vec![], epics.to_vec(), loose.to_vec());
        put_back(&kept, planned, &v, Some(top))
    };
    let first = put(&[4], &[9, 8], 9);
    assert_eq!(first, order(vec![], vec![1, 4], vec![9, 7, 8]));
    let epic = put(&[4], &[8, 9], 4);
    assert_eq!(epic, order(vec![], vec![4, 1], vec![7, 8, 9]));
    let second = put(&[4], &[8, 9], 9);
    assert_eq!(second, order(vec![], vec![1, 4], vec![7, 8, 9]));
}
