use std::collections::BTreeSet;

use queue::ticket::{
    Action, HOLD_MARKER, Hold, REASON_MAX, Ticket, act, hold_comment, hold_live, is_hold_comment,
    locked, read, resolution, says, words,
};

fn labels<'a>(l: &[&'a str]) -> BTreeSet<&'a str> {
    l.iter().copied().collect()
}

fn hold(waited_on: &[u64]) -> Hold {
    Hold {
        by: "janit".into(),
        reason: "waits for the spec (#423)".into(),
        waited_on: waited_on.to_vec(),
    }
}

// --- read, as github::state reads the same labels ---------------------------

#[test]
fn read_follows_the_labels_as_the_queue_does() {
    assert_eq!(
        read(&labels(&["tehas:running", "tehas:ready"]), &[], false, None),
        Ticket::Running
    );
    assert_eq!(
        read(&labels(&["tehas:planning"]), &[], false, None),
        Ticket::Planning
    );
    assert_eq!(
        read(&labels(&["tehas:refreshing"]), &[], false, None),
        Ticket::Refreshing
    );
    assert_eq!(
        read(&labels(&["tehas:ready"]), &[], false, None),
        Ticket::Queued
    );
    assert_eq!(read(&labels(&[]), &[], false, None), Ticket::NotReady);
    assert_eq!(
        read(
            &labels(&["tehas:ready", "tehas:blocked"]),
            &[7],
            false,
            None
        ),
        Ticket::Waits(vec![7])
    );
    assert_eq!(
        read(&labels(&["tehas:question"]), &[], false, None),
        Ticket::Question
    );
    assert_eq!(
        read(&labels(&["needs-human-attention"]), &[], false, None),
        Ticket::NeedsPerson
    );
    assert_eq!(
        read(&labels(&["tehas:awaiting-merge"]), &[], false, None),
        Ticket::InReview
    );
    assert_eq!(
        read(&labels(&["tehas:shipped"]), &[], false, None),
        Ticket::Done
    );
}

#[test]
fn a_lone_blocked_ticket_whose_blockers_closed_is_queued() {
    // tehas starts it once its blockers close, as if it carried tehas:ready.
    assert_eq!(
        read(&labels(&["tehas:blocked"]), &[], false, None),
        Ticket::Queued
    );
    assert_eq!(
        read(&labels(&["tehas:blocked", "tehas:plan"]), &[], false, None),
        Ticket::NotReady
    );
}

#[test]
fn a_ticket_held_on_an_unnamed_blocker_is_blocked() {
    // A link to another repository, or a marker or link list that does not
    // read: the factory holds it, ready or not.
    for l in [&["tehas:ready"][..], &[], &["tehas:blocked"]] {
        assert_eq!(read(&labels(l), &[], true, None), Ticket::Blocked);
    }
    // What can be named comes first.
    assert_eq!(
        read(&labels(&["tehas:ready"]), &[7], true, None),
        Ticket::Waits(vec![7])
    );
    for a in [Action::Start, Action::Retry, Action::Plan, Action::Refine] {
        assert_eq!(
            act(&Ticket::Blocked, &a, "janit").unwrap_err(),
            queue::ticket::BLOCKED_WHY
        );
    }
    let hold = act(
        &Ticket::Blocked,
        &Action::Hold {
            reason: "later".into(),
        },
        "janit",
    )
    .unwrap();
    assert_eq!(hold.remove, vec!["tehas:ready"]);
}

#[test]
fn a_hold_counts_only_while_ready_is_off() {
    let h = hold(&[]);
    assert_eq!(
        read(&labels(&[]), &[], false, Some(&h)),
        Ticket::Held(h.clone())
    );
    // Someone put tehas:ready back: tehas starts it whatever the comment says.
    assert_eq!(
        read(&labels(&["tehas:ready"]), &[], false, Some(&h)),
        Ticket::Queued
    );
    // Work that runs is never shown held.
    assert_eq!(
        read(&labels(&["tehas:running"]), &[], false, Some(&h)),
        Ticket::Running
    );
}

#[test]
fn a_persons_label_is_never_undone() {
    // A person took tehas:ready off on GitHub: the state follows it, and no
    // state read from labels alone puts the label back.
    let now = read(&labels(&[]), &[], false, None);
    assert_eq!(now, Ticket::NotReady);
    let start = act(&now, &Action::Start, "janit").unwrap();
    assert_eq!(start.add, vec!["tehas:ready"], "only a press puts it back");
}

// --- the working lock -----------------------------------------------------

#[test]
fn a_locked_ticket_takes_no_action() {
    let every = [
        Action::Start,
        Action::Hold { reason: "x".into() },
        Action::Release,
        Action::Top,
        Action::Retry,
        Action::Plan,
        Action::Refine,
        Action::Answer { choice: "a".into() },
        Action::Log {
            text: "a note".into(),
        },
    ];
    for now in [Ticket::Running, Ticket::Planning, Ticket::Refreshing] {
        assert!(locked(&now).is_some());
        for a in &every {
            let why = act(&now, a, "janit").unwrap_err();
            assert!(
                why.contains("Nothing can be added to the logbook until it stops"),
                "{why}"
            );
        }
    }
    assert_eq!(
        locked(&Ticket::Question),
        None,
        "between planning turns it is open"
    );
}

#[test]
fn a_running_ticket_cannot_be_held() {
    assert!(
        act(
            &Ticket::Running,
            &Action::Hold { reason: "x".into() },
            "janit"
        )
        .is_err()
    );
}

/// An answer goes to the factory's `tehas answer`, never to the tracker:
/// no state writes one.
#[test]
fn no_answer_is_written_on_the_tracker() {
    for now in [Ticket::Question, Ticket::NeedsPerson, Ticket::NotReady] {
        let why = act(
            &now,
            &Action::Answer {
                choice: "update".into(),
            },
            "janit",
        )
        .unwrap_err();
        assert_eq!(why, queue::ticket::ANSWER_UNWRITTEN, "{now:?}");
    }
}

#[test]
fn a_reply_to_the_planner_is_the_persons_words_while_its_question_waits() {
    let reply = |text: &str| Action::Reply { text: text.into() };
    let s = act(&Ticket::Question, &reply("  A look by eye.\n"), "janit").unwrap();
    assert!(s.add.is_empty() && s.remove.is_empty());
    assert_eq!(s.comment, "A look by eye.");
    assert_eq!(
        act(&Ticket::Question, &reply(" "), "janit").unwrap_err(),
        "There is nothing to reply."
    );
    let long = "a".repeat(queue::ticket::REPLY_MAX + 1);
    assert_eq!(
        act(&Ticket::Question, &reply(&long), "janit").unwrap_err(),
        "A reply is at most 4000 characters."
    );
    assert!(act(&Ticket::Question, &reply(&long[1..]), "janit").is_ok());
    for now in [Ticket::NotReady, Ticket::NeedsPerson, Ticket::Queued] {
        assert_eq!(
            act(&now, &reply("words"), "janit").unwrap_err(),
            "No question of the planner waits for a reply."
        );
    }
}

// --- epic order and dependencies ------------------------------------------

#[test]
fn nothing_starts_a_ticket_that_waits() {
    let now = Ticket::Waits(vec![423, 424]);
    for a in [Action::Start, Action::Retry, Action::Plan, Action::Refine] {
        let why = act(&now, &a, "janit").unwrap_err();
        assert_eq!(
            why,
            "It waits on #423 and #424. It can be assigned to be worked on once they close."
        );
    }
}

#[test]
fn a_waiting_ticket_keeps_its_logbook_open() {
    let now = Ticket::Waits(vec![423]);
    assert!(
        act(
            &now,
            &Action::Log {
                text: "a note".into()
            },
            "janit"
        )
        .is_ok()
    );
    assert!(act(&now, &Action::Top, "janit").is_ok());
    assert!(
        act(
            &now,
            &Action::Hold {
                reason: "later".into()
            },
            "janit"
        )
        .is_ok()
    );
}

// --- holds ----------------------------------------------------------------

#[test]
fn holding_takes_ready_off_and_says_why() {
    let s = act(
        &Ticket::Queued,
        &Action::Hold {
            reason: "waits for the spec (#423)".into(),
        },
        "janit",
    )
    .unwrap();
    assert_eq!(s.remove, vec!["tehas:ready"]);
    assert!(s.comment.starts_with(HOLD_MARKER));
    assert!(
        s.comment
            .contains("Held by janit: waits for the spec (#423)")
    );
    assert!(s.comment.contains("Add `tehas:ready` again to release it."));
}

#[test]
fn holding_a_blocked_ticket_removes_blocked_and_keeps_its_blockers() {
    let s = act(
        &Ticket::Waits(vec![423, 424]),
        &Action::Hold {
            reason: "later".into(),
        },
        "janit",
    )
    .unwrap();
    assert_eq!(s.remove, vec!["tehas:ready", "tehas:blocked"]);
    let h = hold_live(&[(10, "janit", &s.comment)], None).unwrap();
    assert_eq!(h.waited_on, vec![423, 424]);
    assert_eq!(h.reason, "later");
}

#[test]
fn release_puts_ready_and_blocked_back() {
    let s = act(&Ticket::Held(hold(&[423])), &Action::Release, "janit").unwrap();
    assert_eq!(s.add, vec!["tehas:ready", "tehas:blocked"]);
    let s = act(&Ticket::Held(hold(&[])), &Action::Release, "janit").unwrap();
    assert_eq!(s.add, vec!["tehas:ready"]);
    assert!(act(&Ticket::Queued, &Action::Release, "janit").is_err());
}

#[test]
fn a_hold_takes_one_short_line() {
    assert!(
        act(
            &Ticket::Queued,
            &Action::Hold {
                reason: "  ".into()
            },
            "janit"
        )
        .is_err()
    );
    assert!(
        act(
            &Ticket::Queued,
            &Action::Hold {
                reason: "a\nb".into()
            },
            "janit"
        )
        .is_err()
    );
    let long = "x".repeat(REASON_MAX + 1);
    assert!(act(&Ticket::Queued, &Action::Hold { reason: long }, "janit").is_err());
    let fits = "ä".repeat(REASON_MAX);
    assert!(act(&Ticket::Queued, &Action::Hold { reason: fits }, "janit").is_ok());
}

#[test]
fn a_hold_is_live_until_ready_comes_after_it() {
    let c = hold_comment("janit", "later", &[]);
    assert!(hold_live(&[(10, "janit", &c)], None).is_some());
    assert!(hold_live(&[(10, "janit", &c)], Some(9)).is_some());
    assert!(hold_live(&[(10, "janit", &c)], Some(11)).is_none());
}

#[test]
fn the_latest_hold_is_the_one_that_counts() {
    let a = hold_comment("janit", "first", &[]);
    let b = hold_comment("alice", "second", &[5]);
    let h = hold_live(&[(20, "alice", &b), (10, "janit", &a)], Some(15)).unwrap();
    assert_eq!(h.reason, "second");
    assert_eq!(h.by, "alice");
}

#[test]
fn a_hold_comment_naming_another_account_holds_as_its_authors() {
    let c = hold_comment("janit", "later", &[]);
    let h = hold_live(&[(10, "mallory", &c)], None).expect("held");
    assert_eq!(h.by, "mallory");
    assert!(
        h.reason.contains("it names janit, but mallory wrote it"),
        "{}",
        h.reason
    );
    assert!(hold_live(&[(10, "mallory", &c)], Some(11)).is_none());
}

/// One polarity (#1269): every comment that begins with the marker holds,
/// whether its rest reads or not, and one that does not read says so.
#[test]
fn every_hold_comment_holds_whether_or_not_it_reads() {
    let canonical = hold_comment("janit", "later", &[]);
    let h = hold_live(&[(1, "janit", &canonical)], None).unwrap();
    assert_eq!((h.by.as_str(), h.reason.as_str()), ("janit", "later"));
    for (body, why) in [
        (
            "\n<!-- industry:hold by=janit -->\nHeld by janit: later",
            "first line",
        ),
        (
            "> <!-- industry:hold by=janit -->\n> Held by janit: later",
            "first line",
        ),
        ("<!-- industry:hold by=janit -->", "second line"),
        (
            "<!-- industry:hold by=janit -->\nHeld by janit:",
            "second line",
        ),
        ("<!-- industry:hold -->\nHeld by janit: later", "nobody"),
        ("<!-- industry:hold by=janit", "`-->`"),
        (
            "<!-- industry:hold by=janit waited_on=x -->\nHeld by janit: later",
            "numbers",
        ),
        (
            "<!-- industry:hold by=janit extra=1 -->\nHeld by janit: later",
            "other than",
        ),
        (
            "<!-- industry:hold by=janit -->\nHeld by alice: later",
            "second line",
        ),
    ] {
        let h = hold_live(&[(1, "janit", body)], None).unwrap_or_else(|| panic!("{body:?}"));
        assert_eq!(h.by, "janit", "{body:?}");
        assert!(
            h.reason.starts_with("a hold comment that does not read ("),
            "{body:?}: {}",
            h.reason
        );
        assert!(h.reason.contains(why), "{body:?}: {}", h.reason);
        assert!(h.waited_on.is_empty());
        // Released as any hold is.
        assert!(
            hold_live(&[(1, "janit", body)], Some(2)).is_none(),
            "{body:?}"
        );
    }
}

#[test]
fn a_comment_without_the_marker_first_is_no_hold() {
    for body in [
        "Held by janit: later",
        "",
        "We talked about `<!-- industry:hold by=janit -->` here.",
        "first\n<!-- industry:hold by=janit -->\nHeld by janit: later",
    ] {
        assert!(!is_hold_comment(body), "{body:?}");
        assert!(hold_live(&[(1, "janit", body)], None).is_none(), "{body:?}");
    }
}

/// A hold that does not read is the latest hold like any other: a later
/// good one replaces it, and it replaces an earlier good one.
#[test]
fn a_hold_that_does_not_read_is_ordered_by_its_time() {
    let good = hold_comment("alice", "later", &[]);
    let bad = "<!-- industry:hold by=janit -->";
    assert_eq!(
        hold_live(&[(1, "janit", bad), (2, "alice", &good)], None)
            .unwrap()
            .by,
        "alice"
    );
    assert_eq!(
        hold_live(&[(2, "janit", bad), (1, "alice", &good)], None)
            .unwrap()
            .by,
        "janit"
    );
}

// --- other actions ----------------------------------------------------------

#[test]
fn start_retry_plan_and_refine_write_their_one_label() {
    assert_eq!(
        act(&Ticket::NotReady, &Action::Start, "janit").unwrap().add,
        vec!["tehas:ready"]
    );
    assert_eq!(
        act(&Ticket::NeedsPerson, &Action::Retry, "janit")
            .unwrap()
            .add,
        vec!["tehas:ready"]
    );
    assert_eq!(
        act(&Ticket::NotReady, &Action::Plan, "janit").unwrap().add,
        vec!["tehas:plan"]
    );
    assert_eq!(
        act(&Ticket::Queued, &Action::Refine, "janit").unwrap().add,
        vec!["tehas:refine"]
    );
    assert!(act(&Ticket::Queued, &Action::Start, "janit").is_err());
    assert!(act(&Ticket::Queued, &Action::Retry, "janit").is_err());
    assert!(act(&Ticket::Held(hold(&[])), &Action::Start, "janit").is_err());
}

#[test]
fn every_press_posts_one_comment_as_the_person() {
    let s = act(&Ticket::NotReady, &Action::Start, "janit").unwrap();
    assert_eq!(s.comment, "janit assigned this to be worked on.");
    let s = act(&Ticket::Queued, &Action::Top, "alice").unwrap();
    assert_eq!(s.comment, "alice moved this to the top of the queue.");
    let s = act(
        &Ticket::Queued,
        &Action::Log {
            text: "  decided: keep it  ".into(),
        },
        "alice",
    )
    .unwrap();
    assert_eq!(s.comment, "decided: keep it");
    assert!(act(&Ticket::Queued, &Action::Log { text: " ".into() }, "alice").is_err());
}

#[test]
fn a_done_ticket_takes_only_a_note() {
    assert!(act(&Ticket::Done, &Action::Start, "janit").is_err());
    assert!(act(&Ticket::Done, &Action::Top, "janit").is_err());
    assert!(act(&Ticket::Done, &Action::Hold { reason: "x".into() }, "janit").is_err());
    assert!(
        act(
            &Ticket::Done,
            &Action::Log {
                text: "shipped fine".into()
            },
            "janit"
        )
        .is_ok()
    );
}

// --- plain words --------------------------------------------------------------

#[test]
fn words_never_name_a_label() {
    let all = [
        "tehas:ready",
        "tehas:plan",
        "tehas:refine",
        "tehas:urgent",
        "tehas:next",
        "tehas:blocked",
        "tehas:lean",
        "tehas:running",
        "tehas:planning",
        "tehas:refreshing",
        "tehas:question",
        "needs-human-attention",
        "tehas:awaiting-merge",
        "tehas:shipped",
        "tehas:made-up",
    ];
    for l in all {
        for added in [true, false] {
            for by in [Some("janit"), None] {
                let w = words(l, added, by);
                assert!(
                    !w.contains("tehas:") && !w.contains("needs-human"),
                    "{l}: {w}"
                );
            }
        }
    }
    assert_eq!(
        words("tehas:ready", true, Some("janit")),
        "janit assigned this to be worked on"
    );
    assert_eq!(
        words("tehas:running", true, None),
        "the factory started work"
    );
}

#[test]
fn says_never_names_a_label() {
    for t in [
        Ticket::Queued,
        Ticket::Running,
        Ticket::Planning,
        Ticket::Refreshing,
        Ticket::Held(hold(&[1])),
        Ticket::Waits(vec![1, 2, 3]),
        Ticket::Question,
        Ticket::NeedsPerson,
        Ticket::InReview,
        Ticket::Done,
        Ticket::NotReady,
    ] {
        assert!(!says(&t).contains("tehas:"), "{t:?}");
    }
    assert_eq!(
        says(&Ticket::Waits(vec![1, 2, 3])),
        "Waits on #1, #2 and #3"
    );
}

#[test]
fn only_the_hold_comment_names_ready() {
    // Someone reading GitHub without industry needs it to release a hold.
    let s = act(
        &Ticket::Queued,
        &Action::Hold { reason: "x".into() },
        "janit",
    )
    .unwrap();
    assert!(s.comment.contains("`tehas:ready`"));
    for (now, a) in [
        (Ticket::NotReady, Action::Start),
        (Ticket::Held(hold(&[])), Action::Release),
        (Ticket::NeedsPerson, Action::Retry),
        (Ticket::Queued, Action::Plan),
    ] {
        assert!(!act(&now, &a, "janit").unwrap().comment.contains("tehas:"));
    }
}

// --- who changed a label ------------------------------------------------------

#[test]
fn a_label_s_source_is_the_app_the_factory_or_a_person() {
    use queue::ticket::{Source, source_of};
    let app = "acme-workshop[bot]";
    assert_eq!(
        source_of("tehas:ready", Some("acme-workshop"), app),
        Source::App
    );
    assert_eq!(
        source_of("tehas:ready", Some("acme-workshop[bot]"), app),
        Source::App
    );
    assert_eq!(
        source_of("tehas:running", Some("acme-factory"), app),
        Source::Factory
    );
    assert_eq!(
        source_of("tehas:ready", Some("acme-owner"), app),
        Source::Person("acme-owner".into())
    );
    assert_eq!(source_of("tehas:ready", None, app), Source::Factory);
}

#[test]
fn how_a_ticket_ended_is_the_index_s_words() {
    for (pull, state, reason, merged, labels, want) in [
        (true, "open", None, true, "[]", "merged"),
        (true, "closed", None, false, "[]", "closed without merging"),
        (
            false,
            "closed",
            None,
            false,
            r#"["tehas:shipped"]"#,
            "shipped: a merged pull request closed it",
        ),
        (
            false,
            "closed",
            Some("not_planned"),
            false,
            "[]",
            "closed as not planned",
        ),
        (false, "closed", None, false, "[]", "closed"),
        (
            false,
            "open",
            None,
            false,
            r#"["needs-human-attention"]"#,
            "open, parked",
        ),
        (
            true,
            "open",
            None,
            false,
            r#"["tehas:awaiting-merge"]"#,
            "open, awaiting merge",
        ),
        (false, "open", None, false, "[]", "open"),
    ] {
        assert_eq!(
            resolution(pull, state, reason, merged, labels),
            want,
            "{pull} {state} {labels}"
        );
    }
    // A list of labels that does not parse names no label.
    assert_eq!(resolution(false, "open", None, false, "{"), "open");
}

// --- close --------------------------------------------------------------------

use queue::ticket::{CLOSE_REMOVES, Closing, NOTE_MAX, Reason, close};

fn closing(number: u64) -> Closing {
    Closing {
        number,
        open: true,
        underway: false,
        open_parts: 0,
        pull: None,
        of_found: true,
    }
}

#[test]
fn a_close_posts_one_line_closes_and_takes_the_line_s_labels_off() {
    let c = close(
        &Ticket::Queued,
        &closing(432),
        Reason::Completed,
        None,
        None,
        "janit",
    )
    .unwrap();
    assert_eq!(c.step.comment, "janit closed this as completed.");
    assert_eq!(c.step.close, Some(Reason::Completed));
    assert_eq!(c.step.remove, CLOSE_REMOVES.to_vec());
    assert!(c.step.add.is_empty());
    assert_eq!(c.said, "#432 is closed as completed.");
}

#[test]
fn a_note_goes_before_the_line_and_a_duplicate_names_its_ticket_first() {
    let c = close(
        &Ticket::NotReady,
        &closing(432),
        Reason::NotPlanned,
        None,
        Some("  Not this year.  "),
        "janit",
    )
    .unwrap();
    assert_eq!(
        c.step.comment,
        "Not this year.\n\njanit closed this as not planned."
    );
    assert_eq!(c.said, "#432 is closed as not planned.");
    let c = close(
        &Ticket::NotReady,
        &closing(432),
        Reason::Duplicate,
        Some(431),
        Some("Same bug."),
        "janit",
    )
    .unwrap();
    assert_eq!(
        c.step.comment,
        "Duplicate of #431.\n\nSame bug.\n\njanit closed this as a duplicate of #431."
    );
    assert_eq!(c.step.close, Some(Reason::Duplicate));
    // A blank note is no note.
    let c = close(
        &Ticket::NotReady,
        &closing(432),
        Reason::Completed,
        None,
        Some("   "),
        "janit",
    )
    .unwrap();
    assert_eq!(c.step.comment, "janit closed this as completed.");
}

#[test]
fn work_in_progress_is_never_closed() {
    for now in [Ticket::Running, Ticket::Planning, Ticket::Refreshing] {
        let e = close(&now, &closing(406), Reason::Completed, None, None, "janit").unwrap_err();
        assert_eq!(
            e,
            "#406 is being worked on. It can be closed once that ends."
        );
    }
    // In review, a cycle refreshing its pull request.
    let c = Closing {
        underway: true,
        ..closing(433)
    };
    let e = close(&Ticket::InReview, &c, Reason::Completed, None, None, "j").unwrap_err();
    assert_eq!(
        e,
        "#433 is being worked on. It can be closed once that ends."
    );
}

#[test]
fn an_epic_closes_after_its_parts() {
    let c = Closing {
        open_parts: 3,
        ..closing(405)
    };
    let e = close(&Ticket::NotReady, &c, Reason::Completed, None, None, "j").unwrap_err();
    assert_eq!(e, "Epic #405 has 3 open tickets. Close them first.");
    let c = Closing {
        open_parts: 1,
        ..closing(405)
    };
    let e = close(&Ticket::NotReady, &c, Reason::Completed, None, None, "j").unwrap_err();
    assert_eq!(e, "Epic #405 has 1 open ticket. Close them first.");
}

#[test]
fn a_closed_ticket_is_closed_already() {
    let c = Closing {
        open: false,
        ..closing(432)
    };
    let e = close(&Ticket::Done, &c, Reason::Completed, None, None, "j").unwrap_err();
    assert_eq!(e, "It is closed already.");
    let e = act(
        &Ticket::Done,
        &Action::Close {
            reason: Reason::Completed,
            of: None,
            note: None,
        },
        "j",
    )
    .unwrap_err();
    assert_eq!(e, "It is closed already.");
}

#[test]
fn a_held_ticket_or_one_in_review_may_be_closed() {
    let held = Ticket::Held(hold(&[]));
    assert!(close(&held, &closing(432), Reason::NotPlanned, None, None, "j").is_ok());
    let c = Closing {
        pull: Some(77),
        ..closing(433)
    };
    let done = close(&Ticket::InReview, &c, Reason::Completed, None, None, "j").unwrap();
    assert_eq!(
        done.said,
        "#433 is closed as completed. Its pull request #77 stays open."
    );
    // The pull request is not written to: only the issue closes.
    assert!(done.step.add.is_empty());
}

#[test]
fn a_duplicate_names_another_ticket_here_and_only_a_duplicate_does() {
    let q = Ticket::Queued;
    let e = close(&q, &closing(432), Reason::Duplicate, None, None, "j").unwrap_err();
    assert_eq!(e, "Name the ticket it duplicates.");
    let e = close(&q, &closing(432), Reason::Duplicate, Some(432), None, "j").unwrap_err();
    assert_eq!(e, "#432 cannot duplicate itself.");
    let c = Closing {
        of_found: false,
        ..closing(432)
    };
    let e = close(&q, &c, Reason::Duplicate, Some(999), None, "j").unwrap_err();
    assert_eq!(e, "There is no ticket #999 here.");
    let e = close(&q, &closing(432), Reason::Completed, Some(431), None, "j").unwrap_err();
    assert_eq!(e, "Only a duplicate names another ticket.");
}

#[test]
fn a_note_is_at_most_its_length() {
    let long = "a".repeat(NOTE_MAX + 1);
    let e = close(
        &Ticket::Queued,
        &closing(432),
        Reason::Completed,
        None,
        Some(&long),
        "j",
    )
    .unwrap_err();
    assert_eq!(e, "A note is at most 2000 characters.");
    let just = "a".repeat(NOTE_MAX);
    assert!(
        close(
            &Ticket::Queued,
            &closing(432),
            Reason::Completed,
            None,
            Some(&just),
            "j"
        )
        .is_ok()
    );
}

#[test]
fn a_close_reads_as_the_page_sends_it() {
    let a: Action = serde_json::from_value(serde_json::json!(
        {"kind": "close", "reason": "duplicate", "of": 431, "note": "Same."}
    ))
    .unwrap();
    assert_eq!(
        a,
        Action::Close {
            reason: Reason::Duplicate,
            of: Some(431),
            note: Some("Same.".into())
        }
    );
    let a: Action =
        serde_json::from_value(serde_json::json!({"kind": "close", "reason": "not_planned"}))
            .unwrap();
    assert!(matches!(
        a,
        Action::Close {
            reason: Reason::NotPlanned,
            of: None,
            note: None
        }
    ));
    assert!(
        serde_json::from_value::<Action>(serde_json::json!({"kind": "close", "reason": "spam"}))
            .is_err()
    );
    assert_eq!(
        Reason::ALL.map(Reason::word),
        ["completed", "not_planned", "duplicate"]
    );
}

// --- a plugin's phase, which industry does not know -------------------------

#[test]
fn a_plugins_phase_is_kept_and_said_by_its_labels_name() {
    let phase = "tehas:p-audit-review";
    for l in [&[phase][..], &[phase, "tehas:ready"], &[phase, "bug"]] {
        assert_eq!(
            read(&labels(l), &[], false, None),
            Ticket::Phase(phase.into()),
            "{l:?}"
        );
    }
    // What the factory runs, or a person is needed for, says more.
    assert_eq!(
        read(&labels(&[phase, "tehas:running"]), &[], false, None),
        Ticket::Running
    );
    assert_eq!(
        read(&labels(&[phase, "needs-human-attention"]), &[], false, None),
        Ticket::NeedsPerson
    );
    let now = Ticket::Phase(phase.into());
    assert_eq!(says(&now), "In tehas:p-audit-review");
    assert_eq!(locked(&now), None);
    assert_eq!(
        words(phase, true, None),
        "the factory moved this to tehas:p-audit-review"
    );
    assert_eq!(words(phase, false, None), "this left tehas:p-audit-review");
}

#[test]
fn a_ticket_in_a_plugins_phase_is_not_started_held_or_planned() {
    let now = Ticket::Phase("tehas:p-audit-review".into());
    let why = "It is in tehas:p-audit-review, which the factory moves on.";
    for a in [
        Action::Start,
        Action::Plan,
        Action::Refine,
        Action::Hold {
            reason: "wait".into(),
        },
    ] {
        assert_eq!(act(&now, &a, "janit").unwrap_err(), why, "{a:?}");
    }
    assert!(act(&now, &Action::Top, "janit").is_ok());
}

#[test]
fn a_label_that_says_more_wins_over_a_plugins_phase() {
    let phase = "tehas:p-audit-review";
    assert_eq!(
        read(&labels(&[phase, "tehas:awaiting-merge"]), &[], false, None),
        Ticket::InReview
    );
    assert_eq!(
        read(&labels(&[phase, "tehas:question"]), &[], false, None),
        Ticket::Question
    );
    assert_eq!(
        read(&labels(&[phase]), &[], false, Some(&hold(&[]))),
        Ticket::Held(hold(&[]))
    );
}

/// An App's label change is never a person's act: a plugin acts as the
/// factory's bot (tehas 2.1), so its change is the factory's.
#[test]
fn an_app_s_label_change_is_never_a_person_s() {
    use queue::ticket::{Source, source_of};
    let app = "acme-workshop";
    for label in ["tehas:ready", "tehas:plan", "bug"] {
        assert_eq!(
            source_of(label, Some("acme-bot[bot]"), app),
            Source::Factory,
            "{label}"
        );
    }
    assert_eq!(
        source_of("tehas:ready", Some("alice"), app),
        Source::Person("alice".into())
    );
}
