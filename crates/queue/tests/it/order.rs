use std::collections::BTreeMap;

use queue::{
    Epic, Item, Move, Order, Pin, State, View, apply, describe, held_back, reconcile, settle,
};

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
fn running_issue_is_not_moved() {
    let v = view(
        vec![(1, vec![(2, Running), (3, CanStart)])],
        vec![(7, Running), (8, CanStart)],
    );
    let o = order(vec![], vec![1], vec![7, 8]);
    let moves = [
        Move::Pin {
            pin: Pin::Issue(2),
            at: 0,
        },
        Move::Pin {
            pin: Pin::Issue(7),
            at: 0,
        },
        Move::Loose { issue: 7, at: 1 },
    ];
    for m in &moves {
        let err = apply(&o, &v, m).unwrap_err();
        assert!(err.contains("is running"), "{m:?}: {err}");
    }
    // The rest of the queue still moves around it.
    assert!(apply(&o, &v, &Move::Loose { issue: 8, at: 0 }).is_ok());
}

#[test]
fn an_epic_with_a_running_part_is_neither_moved_nor_pinned() {
    let v = view(vec![(1, vec![(2, Running), (3, CanStart)])], vec![]);
    let o = order(vec![], vec![1], vec![]);
    let moves = [
        Move::Epic { epic: 1, at: 0 },
        Move::Pin {
            pin: Pin::Epic(1),
            at: 0,
        },
    ];
    for m in &moves {
        let err = apply(&o, &v, m).unwrap_err();
        assert_eq!(
            err, "#2, a part of epic #1, is running: the epic stays where it is until it finishes.",
            "{m:?}"
        );
    }
}

#[test]
fn an_epic_whose_part_is_refreshed_is_neither_moved_nor_pinned() {
    let mut v = view(
        vec![
            (1, vec![(2, Held), (3, CanStart)]),
            (4, vec![(5, InReview)]),
        ],
        vec![],
    );
    v.refreshing.insert(2, 20);
    v.working.insert(5);
    let o = order(vec![], vec![1, 4], vec![]);
    for (epic, part) in [(1, 2), (4, 5)] {
        let moves = [
            Move::Epic { epic, at: 1 },
            Move::Pin {
                pin: Pin::Epic(epic),
                at: 0,
            },
        ];
        for m in &moves {
            let err = apply(&o, &v, m).unwrap_err();
            assert_eq!(
                err,
                format!(
                    "#{part}, a part of epic #{epic}, is being worked on: the epic stays where it is until it finishes."
                ),
                "{m:?}"
            );
        }
    }
    // Taking it out of Priority is never refused.
    assert!(apply(&o, &v, &Move::Unpin { pin: Pin::Epic(1) }).is_ok());
}

#[test]
fn an_epic_with_a_part_being_planned_is_neither_moved_nor_pinned() {
    let v = view(
        vec![
            (1, vec![(2, CanStart), (3, Planning)]),
            (4, vec![(5, CanStart)]),
        ],
        vec![],
    );
    let o = order(vec![], vec![1, 4], vec![]);
    let moves = [
        Move::Epic { epic: 1, at: 1 },
        Move::Pin {
            pin: Pin::Epic(1),
            at: 0,
        },
    ];
    for m in &moves {
        let err = apply(&o, &v, m).unwrap_err();
        assert!(
            err.contains("#3, a part of epic #1, is being planned"),
            "{m:?}: {err}"
        );
    }
    // Moving the other epic past it is still a move of that epic alone.
    let got = apply(&o, &v, &Move::Epic { epic: 4, at: 0 }).unwrap();
    assert_eq!(got.epics, vec![4, 1]);
    // Taking it out of Priority is never refused.
    let pinned = order(vec![Pin::Epic(1)], vec![1, 4], vec![]);
    let m = Move::Unpin { pin: Pin::Epic(1) };
    assert_eq!(apply(&pinned, &v, &m).unwrap().priority, Vec::<Pin>::new());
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
fn planned_issue_is_not_moved_and_leaves_priority() {
    let v = view(vec![], vec![(7, Planning), (8, CanStart)]);
    let o = order(vec![Pin::Issue(7)], vec![], vec![7, 8]);
    let err = apply(&o, &v, &Move::Loose { issue: 7, at: 1 }).unwrap_err();
    assert!(err.contains("is being planned"), "{err}");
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
