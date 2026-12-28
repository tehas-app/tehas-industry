use queue::ticket::{
    Action, HOLD, Hold, REASON_MAX, Reason, Said, Ticket, act, hold_live, is_hold, is_press,
    locked, read, resolution, says, words,
};
use tehas_ports::{Act, Mark, MarkName, Marker, MarkerKind, State};

// The marks the rules read, built as the adapter reads them from labels.
const READY: Mark = Mark::Act(Act::Approve);
const BLOCKED: Mark = Mark::Act(Act::Block);
const PLAN: Mark = Mark::Act(Act::Plan);
const RUNNING: Mark = Mark::State(State::Running);
const PLANNING: Mark = Mark::State(State::Planning);
const REFRESHING: Mark = Mark::State(State::Refreshing);
const QUESTION: Mark = Mark::State(State::Question);
const NEEDS_PERSON: Mark = Mark::State(State::NeedsPerson);
const AWAITING_MERGE: Mark = Mark::State(State::AwaitingMerge);
const SHIPPED: Mark = Mark::State(State::Shipped);

/// A project's own mark, by its name.
fn own(name: &str) -> Mark {
    Mark::Project(MarkName::new(name).unwrap())
}

fn hold(waited_on: &[u64]) -> Hold {
    Hold {
        by: "jules".into(),
        reason: "waits for the spec (#423)".into(),
        waited_on: waited_on.to_vec(),
    }
}

// --- read, as github::state reads the same labels ---------------------------

#[test]
fn read_follows_the_labels_as_the_queue_does() {
    assert_eq!(read(&[RUNNING, READY], &[], false, None), Ticket::Running);
    assert_eq!(read(&[PLANNING], &[], false, None), Ticket::Planning);
    assert_eq!(read(&[REFRESHING], &[], false, None), Ticket::Refreshing);
    assert_eq!(read(&[READY], &[], false, None), Ticket::Queued);
    assert_eq!(read(&[], &[], false, None), Ticket::NotReady);
    assert_eq!(
        read(&[READY, BLOCKED], &[7], false, None),
        Ticket::Waits(vec![7])
    );
    assert_eq!(read(&[QUESTION], &[], false, None), Ticket::Question);
    assert_eq!(read(&[NEEDS_PERSON], &[], false, None), Ticket::NeedsPerson);
    assert_eq!(read(&[AWAITING_MERGE], &[], false, None), Ticket::InReview);
    assert_eq!(read(&[SHIPPED], &[], false, None), Ticket::Done);
}

#[test]
fn a_lone_blocked_ticket_whose_blockers_closed_is_queued() {
    // tehas starts it once its blockers close, as if it carried tehas:ready.
    assert_eq!(read(&[BLOCKED], &[], false, None), Ticket::Queued);
    assert_eq!(read(&[BLOCKED, PLAN], &[], false, None), Ticket::NotReady);
}

#[test]
fn a_ticket_held_on_an_unnamed_blocker_is_blocked() {
    // A link to another repository, or a marker or link list that does not
    // read: the factory holds it, ready or not.
    for l in [&[READY][..], &[], &[BLOCKED]] {
        assert_eq!(read(l, &[], true, None), Ticket::Blocked);
    }
    // What can be named comes first.
    assert_eq!(read(&[READY], &[7], true, None), Ticket::Waits(vec![7]));
    for a in [Action::Start, Action::Retry, Action::Plan] {
        assert_eq!(
            act(&Ticket::Blocked, &a, "jules").unwrap_err(),
            queue::ticket::BLOCKED_WHY
        );
    }
    let hold = act(
        &Ticket::Blocked,
        &Action::Hold {
            reason: "later".into(),
        },
        "jules",
    )
    .unwrap();
    assert_eq!(hold.remove, vec!["tehas:ready"]);
}

#[test]
fn a_hold_counts_only_while_ready_is_off() {
    let h = hold(&[]);
    assert_eq!(read(&[], &[], false, Some(&h)), Ticket::Held(h.clone()));
    // Someone put tehas:ready back: tehas starts it whatever the comment says.
    assert_eq!(read(&[READY], &[], false, Some(&h)), Ticket::Queued);
    // Work that runs is never shown held.
    assert_eq!(read(&[RUNNING], &[], false, Some(&h)), Ticket::Running);
}

#[test]
fn a_persons_label_is_never_undone() {
    // A person took tehas:ready off on GitHub: the state follows it, and no
    // state read from labels alone puts the label back.
    let now = read(&[], &[], false, None);
    assert_eq!(now, Ticket::NotReady);
    let start = act(&now, &Action::Start, "jules").unwrap();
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
        Action::Answer { choice: "a".into() },
        Action::Log {
            text: "a note".into(),
        },
    ];
    for now in [Ticket::Running, Ticket::Planning, Ticket::Refreshing] {
        assert!(locked(&now).is_some());
        for a in &every {
            let why = act(&now, a, "jules").unwrap_err();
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
            "jules"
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
            "jules",
        )
        .unwrap_err();
        assert_eq!(why, queue::ticket::ANSWER_UNWRITTEN, "{now:?}");
    }
}

#[test]
fn a_reply_to_the_planner_is_the_persons_words_while_its_question_waits() {
    let reply = |text: &str| Action::Reply { text: text.into() };
    let s = act(&Ticket::Question, &reply("  A look by eye.\n"), "jules").unwrap();
    assert!(s.add.is_empty() && s.remove.is_empty());
    assert_eq!(s.comment, "A look by eye.");
    assert_eq!(
        act(&Ticket::Question, &reply(" "), "jules").unwrap_err(),
        "There is nothing to reply."
    );
    let long = "a".repeat(queue::ticket::REPLY_MAX + 1);
    assert_eq!(
        act(&Ticket::Question, &reply(&long), "jules").unwrap_err(),
        "A reply is at most 4000 characters."
    );
    assert!(act(&Ticket::Question, &reply(&long[1..]), "jules").is_ok());
    for now in [Ticket::NotReady, Ticket::NeedsPerson, Ticket::Queued] {
        assert_eq!(
            act(&now, &reply("words"), "jules").unwrap_err(),
            "No question of the planner waits for a reply."
        );
    }
}

// --- epic order and dependencies ------------------------------------------

#[test]
fn nothing_starts_a_ticket_that_waits() {
    let now = Ticket::Waits(vec![423, 424]);
    for a in [Action::Start, Action::Retry, Action::Plan] {
        let why = act(&now, &a, "jules").unwrap_err();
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
            "jules"
        )
        .is_ok()
    );
    assert!(act(&now, &Action::Top, "jules").is_ok());
    assert!(
        act(
            &now,
            &Action::Hold {
                reason: "later".into()
            },
            "jules"
        )
        .is_ok()
    );
}

// --- holds ----------------------------------------------------------------

/// A comment as the adapter reads it, for [`hold_live`].
fn said<'a>(at: u64, author: &'a str, markers: &'a [Marker], body: &'a str) -> Said<'a> {
    Said {
        at,
        author,
        markers,
        body,
    }
}

/// A hold comment as `act` writes it: its markers and its text.
fn written(by: &str, reason: &str, waited_on: &[u64]) -> (Vec<Marker>, String) {
    let (text, marker) = queue::ticket::hold(by, reason, waited_on);
    (vec![marker], text)
}

fn hold_name() -> MarkName {
    MarkName::new(HOLD).unwrap()
}

fn project(fields: &[(&str, &str)]) -> Marker {
    Marker::Project {
        name: hold_name(),
        key: None,
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    }
}

#[test]
fn holding_takes_ready_off_and_says_why() {
    let s = act(
        &Ticket::Queued,
        &Action::Hold {
            reason: "waits for the spec (#423)".into(),
        },
        "jules",
    )
    .unwrap();
    assert_eq!(s.remove, vec!["tehas:ready"]);
    assert_eq!(s.markers, [project(&[("by", "jules")])]);
    assert!(is_hold(&s.markers));
    assert!(
        s.comment
            .starts_with("Held by jules: waits for the spec (#423)")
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
        "jules",
    )
    .unwrap();
    assert_eq!(s.remove, vec!["tehas:ready", "tehas:blocked"]);
    assert_eq!(
        s.markers,
        [project(&[("by", "jules"), ("waited_on", "423,424")])]
    );
    let h = hold_live(&[said(10, "jules", &s.markers, &s.comment)], None).unwrap();
    assert_eq!(h.waited_on, vec![423, 424]);
    assert_eq!(h.reason, "later");
}

#[test]
fn release_puts_ready_and_blocked_back() {
    let s = act(&Ticket::Held(hold(&[423])), &Action::Release, "jules").unwrap();
    assert_eq!(s.add, vec!["tehas:ready", "tehas:blocked"]);
    assert!(s.markers.is_empty());
    let s = act(&Ticket::Held(hold(&[])), &Action::Release, "jules").unwrap();
    assert_eq!(s.add, vec!["tehas:ready"]);
    assert!(act(&Ticket::Queued, &Action::Release, "jules").is_err());
}

#[test]
fn a_hold_takes_one_short_line() {
    assert!(
        act(
            &Ticket::Queued,
            &Action::Hold {
                reason: "  ".into()
            },
            "jules"
        )
        .is_err()
    );
    assert!(
        act(
            &Ticket::Queued,
            &Action::Hold {
                reason: "a\nb".into()
            },
            "jules"
        )
        .is_err()
    );
    let long = "x".repeat(REASON_MAX + 1);
    assert!(act(&Ticket::Queued, &Action::Hold { reason: long }, "jules").is_err());
    let fits = "ä".repeat(REASON_MAX);
    assert!(act(&Ticket::Queued, &Action::Hold { reason: fits }, "jules").is_ok());
}

#[test]
fn a_hold_is_live_until_ready_comes_after_it() {
    let (m, c) = written("jules", "later", &[]);
    assert!(hold_live(&[said(10, "jules", &m, &c)], None).is_some());
    assert!(hold_live(&[said(10, "jules", &m, &c)], Some(9)).is_some());
    assert!(hold_live(&[said(10, "jules", &m, &c)], Some(11)).is_none());
}

#[test]
fn the_latest_hold_is_the_one_that_counts() {
    let (am, a) = written("jules", "first", &[]);
    let (bm, b) = written("alice", "second", &[5]);
    let h = hold_live(
        &[said(20, "alice", &bm, &b), said(10, "jules", &am, &a)],
        Some(15),
    )
    .unwrap();
    assert_eq!(h.reason, "second");
    assert_eq!(h.by, "alice");
    assert_eq!(h.waited_on, [5]);
}

/// A press writes the hold with the person's login as the identity port
/// gives it, folded to lower case, while GitHub names the comment's author
/// in their own spelling. The hold is theirs, and keeps what it waited on,
/// so its release puts the blocked mark back.
#[test]
fn a_hold_by_a_mixed_case_person_reads_back_as_theirs_with_its_blockers() {
    let s = act(
        &Ticket::Waits(vec![423]),
        &Action::Hold {
            reason: "later".into(),
        },
        "jules",
    )
    .unwrap();
    let h = hold_live(&[said(10, "JuleS", &s.markers, &s.comment)], None).unwrap();
    assert_eq!(h.waited_on, [423]);
    assert_eq!(h.reason, "later");
    assert_eq!(h.by, "jules");
}

#[test]
fn a_hold_comment_naming_another_account_holds_as_its_authors() {
    let (m, c) = written("jules", "later", &[]);
    let h = hold_live(&[said(10, "mallory", &m, &c)], None).expect("held");
    assert_eq!(h.by, "mallory");
    assert!(
        h.reason.contains("it names jules, but mallory wrote it"),
        "{}",
        h.reason
    );
    assert!(hold_live(&[said(10, "mallory", &m, &c)], Some(11)).is_none());
}

/// One polarity (#1269): every comment with the hold marker holds, whether
/// its marker and its text read or not, and one that does not read says so.
/// The ports' law `markers::an_unreadable_marker_is_kept`, as the queue
/// takes it: an unreadable hold marker holds.
#[test]
fn every_hold_comment_holds_whether_or_not_it_reads() {
    let (m, c) = written("jules", "later", &[]);
    let h = hold_live(&[said(1, "jules", &m, &c)], None).unwrap();
    assert_eq!((h.by.as_str(), h.reason.as_str()), ("jules", "later"));
    let unreadable = Marker::Unreadable {
        kind: MarkerKind::Project(hold_name()),
    };
    let by = project(&[("by", "jules")]);
    for (marker, body, why) in [
        (unreadable, "Held by jules: later", "marker line"),
        (by.clone(), "", "second line"),
        (by.clone(), "Held by jules:", "second line"),
        (by.clone(), "Held by alice: later", "second line"),
        (project(&[]), "Held by jules: later", "nobody"),
        (project(&[("by", "")]), "Held by : later", "nobody"),
        (
            project(&[("by", "jules"), ("waited_on", "x")]),
            "Held by jules: later",
            "numbers",
        ),
        (
            project(&[("by", "jules"), ("extra", "1")]),
            "Held by jules: later",
            "other than",
        ),
    ] {
        let m = [marker];
        let h = hold_live(&[said(1, "jules", &m, body)], None)
            .unwrap_or_else(|| panic!("{m:?} {body:?}"));
        assert_eq!(h.by, "jules", "{m:?}");
        assert!(
            h.reason.starts_with("a hold comment that does not read ("),
            "{m:?}: {}",
            h.reason
        );
        assert!(h.reason.contains(why), "{m:?}: {}", h.reason);
        assert!(h.waited_on.is_empty());
        // Released as any hold is.
        assert!(
            hold_live(&[said(1, "jules", &m, body)], Some(2)).is_none(),
            "{m:?}"
        );
    }
}

#[test]
fn a_comment_without_the_hold_marker_is_no_hold() {
    let other = Marker::Project {
        name: MarkName::new("industry:other").unwrap(),
        key: None,
        fields: vec![("by".into(), "jules".into())],
    };
    let unreadable_other = Marker::Unreadable {
        kind: MarkerKind::Blocked,
    };
    for markers in [
        vec![],
        vec![other],
        vec![unreadable_other],
        vec![Marker::Unknown],
    ] {
        assert!(!is_hold(&markers), "{markers:?}");
        assert!(
            hold_live(&[said(1, "jules", &markers, "Held by jules: later")], None).is_none(),
            "{markers:?}"
        );
    }
}

/// A hold that does not read is the latest hold like any other: a later
/// good one replaces it, and it replaces an earlier good one.
#[test]
fn a_hold_that_does_not_read_is_ordered_by_its_time() {
    let (gm, good) = written("alice", "later", &[]);
    let bad = [project(&[("by", "jules")])];
    assert_eq!(
        hold_live(
            &[said(1, "jules", &bad, ""), said(2, "alice", &gm, &good)],
            None
        )
        .unwrap()
        .by,
        "alice"
    );
    assert_eq!(
        hold_live(
            &[said(2, "jules", &bad, ""), said(1, "alice", &gm, &good)],
            None
        )
        .unwrap()
        .by,
        "jules"
    );
}

// --- other actions ----------------------------------------------------------

#[test]
fn start_retry_and_plan_write_their_one_label() {
    assert_eq!(
        act(&Ticket::NotReady, &Action::Start, "jules").unwrap().add,
        vec!["tehas:ready"]
    );
    assert_eq!(
        act(&Ticket::NeedsPerson, &Action::Retry, "jules")
            .unwrap()
            .add,
        vec!["tehas:ready"]
    );
    assert_eq!(
        act(&Ticket::NotReady, &Action::Plan, "jules").unwrap().add,
        vec!["tehas:plan"]
    );
    assert!(act(&Ticket::Queued, &Action::Start, "jules").is_err());
    assert!(act(&Ticket::Queued, &Action::Retry, "jules").is_err());
    assert!(act(&Ticket::Held(hold(&[])), &Action::Start, "jules").is_err());
}

/// The action after `a`, so that a walk from `Start` meets every one; a new
/// action does not compile until it has its place here.
fn next(a: &Action) -> Option<Action> {
    let text = || "words".to_owned();
    Some(match a {
        Action::Start => Action::Release,
        Action::Release => Action::Top,
        Action::Top => Action::Retry,
        Action::Retry => Action::Plan,
        Action::Plan => Action::Hold { reason: text() },
        Action::Hold { .. } => Action::Reply { text: text() },
        Action::Reply { .. } => Action::Log { text: text() },
        Action::Log { .. } => Action::Answer { choice: text() },
        Action::Answer { .. } => Action::Close {
            reason: Reason::Completed,
            of: None,
            note: Some(text()),
        },
        Action::Close { .. } => return None,
    })
}

/// Every comment a press writes is known for a press, by its marker or by its
/// sentence, but for the person's own words.
#[test]
fn what_a_press_writes_is_known_for_a_press() {
    let states = [
        Ticket::NotReady,
        Ticket::Queued,
        Ticket::NeedsPerson,
        Ticket::Question,
        Ticket::Held(hold(&[])),
    ];
    let mut known = 0;
    for a in std::iter::successors(Some(Action::Start), next) {
        let theirs = matches!(
            a,
            Action::Reply { .. } | Action::Log { .. } | Action::Close { .. }
        );
        let written: Vec<_> = states
            .iter()
            .filter_map(|s| act(s, &a, "Jules").ok())
            .collect();
        // An answer's press is written nowhere.
        assert_eq!(
            written.is_empty(),
            matches!(a, Action::Answer { .. }),
            "{a:?}"
        );
        for s in written {
            let press = is_hold(&s.markers) || is_press("jules", &s.comment);
            assert_eq!(press, !theirs, "{a:?}: {}", s.comment);
            known += usize::from(press);
        }
    }
    assert!(known >= 7, "{known}");
}

/// No press puts `tehas:refine` on a ticket, whatever its state.
#[test]
fn no_press_writes_a_refine() {
    let states = [
        Ticket::NotReady,
        Ticket::Queued,
        Ticket::NeedsPerson,
        Ticket::Question,
        Ticket::Held(hold(&[])),
        Ticket::Held(hold(&[7])),
        Ticket::Waits(vec![7]),
        Ticket::Blocked,
        Ticket::InReview,
        Ticket::Done,
    ];
    for a in std::iter::successors(Some(Action::Start), next) {
        for s in &states {
            if let Ok(step) = act(s, &a, "jules") {
                assert!(!step.add.contains(&"tehas:refine"), "{s:?} {a:?}");
            }
        }
    }
    let asked = serde_json::json!({"kind": "refine"});
    assert!(serde_json::from_value::<Action>(asked).is_err());
}

#[test]
fn a_press_is_the_whole_sentence_with_the_authors_own_login() {
    assert!(is_press("jules", " Jules released the hold.\n"));
    // A press that is no more left its sentence on tickets.
    assert!(is_press("jules", "jules asked to refine this."));
    for words in [
        "alice released the hold.",
        "jules released the hold",
        "jules Released the hold.",
        "jules released the hold. Start it.",
        "I saw that jules released the hold.",
        "released the hold.",
        "",
    ] {
        assert!(!is_press("jules", words), "{words:?}");
    }
}

#[test]
fn every_press_posts_one_comment_as_the_person() {
    let s = act(&Ticket::NotReady, &Action::Start, "jules").unwrap();
    assert_eq!(s.comment, "jules assigned this to be worked on.");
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
    assert!(act(&Ticket::Done, &Action::Start, "jules").is_err());
    assert!(act(&Ticket::Done, &Action::Top, "jules").is_err());
    assert!(act(&Ticket::Done, &Action::Hold { reason: "x".into() }, "jules").is_err());
    assert!(
        act(
            &Ticket::Done,
            &Action::Log {
                text: "shipped fine".into()
            },
            "jules"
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
            for by in [Some("jules"), None] {
                let w = words(l, added, by);
                assert!(
                    !w.contains("tehas:") && !w.contains("needs-human"),
                    "{l}: {w}"
                );
            }
        }
    }
    assert_eq!(
        words("tehas:ready", true, Some("jules")),
        "jules assigned this to be worked on"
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
        "jules",
    )
    .unwrap();
    assert!(s.comment.contains("`tehas:ready`"));
    for (now, a) in [
        (Ticket::NotReady, Action::Start),
        (Ticket::Held(hold(&[])), Action::Release),
        (Ticket::NeedsPerson, Action::Retry),
        (Ticket::Queued, Action::Plan),
    ] {
        assert!(!act(&now, &a, "jules").unwrap().comment.contains("tehas:"));
    }
}

// --- who changed a label ------------------------------------------------------

/// An account as a site names it, of `kind`.
fn account(login: &str, kind: tehas_ports::AccountKind) -> tehas_ports::Account {
    tehas_ports::Account::new(
        tehas_ports::Realm::Tickets,
        tehas_ports::Login::new(login),
        kind,
    )
}

#[test]
fn a_label_s_source_is_the_app_the_factory_a_bot_or_a_person() {
    use queue::ticket::{Source, source_of};
    use tehas_ports::AccountKind::{Bot, Ours, Person, Unknown};
    let ours = account("acme-workshop[bot]", Ours);
    assert_eq!(source_of(&READY, Some(&ours)), Source::App);
    assert_eq!(
        source_of(&RUNNING, Some(&account("acme-factory", Person))),
        Source::Factory
    );
    assert_eq!(
        source_of(&READY, Some(&account("acme-owner", Person))),
        Source::Person("acme-owner".into())
    );
    assert_eq!(
        source_of(&READY, Some(&account("acme-owner", Unknown))),
        Source::Person("acme-owner".into())
    );
    assert_eq!(
        source_of(&READY, Some(&account("acme-bot[bot]", Bot))),
        Source::Bot("acme-bot[bot]".into())
    );
    assert_eq!(source_of(&READY, None), Source::Factory);
}

/// The login decides nothing: a bot under the App's own login that the
/// site does not name as the factory's account is another program's.
#[test]
fn a_bot_with_the_app_s_login_but_not_ours_is_another_program() {
    use queue::ticket::{Source, source_of};
    let other = account("acme-workshop[bot]", tehas_ports::AccountKind::Bot);
    assert_eq!(
        source_of(&READY, Some(&other)),
        Source::Bot("acme-workshop[bot]".into())
    );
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

use queue::ticket::{CLOSE_REMOVES, Closing, NOTE_MAX, close};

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
        "jules",
    )
    .unwrap();
    assert_eq!(c.step.comment, "jules closed this as completed.");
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
        "jules",
    )
    .unwrap();
    assert_eq!(
        c.step.comment,
        "Not this year.\n\njules closed this as not planned."
    );
    assert_eq!(c.said, "#432 is closed as not planned.");
    let c = close(
        &Ticket::NotReady,
        &closing(432),
        Reason::Duplicate,
        Some(431),
        Some("Same bug."),
        "jules",
    )
    .unwrap();
    assert_eq!(
        c.step.comment,
        "Duplicate of #431.\n\nSame bug.\n\njules closed this as a duplicate of #431."
    );
    assert_eq!(c.step.close, Some(Reason::Duplicate));
    // A blank note is no note.
    let c = close(
        &Ticket::NotReady,
        &closing(432),
        Reason::Completed,
        None,
        Some("   "),
        "jules",
    )
    .unwrap();
    assert_eq!(c.step.comment, "jules closed this as completed.");
}

#[test]
fn work_in_progress_is_never_closed() {
    for now in [Ticket::Running, Ticket::Planning, Ticket::Refreshing] {
        let e = close(&now, &closing(406), Reason::Completed, None, None, "jules").unwrap_err();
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
    for l in [
        &[own(phase)][..],
        &[own(phase), READY],
        &[own(phase), own("bug")],
    ] {
        assert_eq!(
            read(l, &[], false, None),
            Ticket::Phase(phase.into()),
            "{l:?}"
        );
    }
    // What the factory runs, or a person is needed for, says more.
    assert_eq!(
        read(&[own(phase), RUNNING], &[], false, None),
        Ticket::Running
    );
    assert_eq!(
        read(&[own(phase), NEEDS_PERSON], &[], false, None),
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
        Action::Hold {
            reason: "wait".into(),
        },
    ] {
        assert_eq!(act(&now, &a, "jules").unwrap_err(), why, "{a:?}");
    }
    assert!(act(&now, &Action::Top, "jules").is_ok());
}

#[test]
fn a_label_that_says_more_wins_over_a_plugins_phase() {
    let phase = "tehas:p-audit-review";
    assert_eq!(
        read(&[own(phase), AWAITING_MERGE], &[], false, None),
        Ticket::InReview
    );
    assert_eq!(
        read(&[own(phase), QUESTION], &[], false, None),
        Ticket::Question
    );
    assert_eq!(
        read(&[own(phase)], &[], false, Some(&hold(&[]))),
        Ticket::Held(hold(&[]))
    );
}

/// An App's label change is never a person's act, nor the factory's: it is
/// another program's (I4 slice 18; 1.x read GraphQL's bare slug as a
/// person). A mark only the factory writes stays the factory's.
#[test]
fn an_app_s_label_change_is_never_a_person_s() {
    use queue::ticket::{Source, source_of};
    let bot = account("acme-bot[bot]", tehas_ports::AccountKind::Bot);
    for label in [READY, PLAN, own("bug")] {
        assert_eq!(
            source_of(&label, Some(&bot)),
            Source::Bot("acme-bot[bot]".into()),
            "{label:?}"
        );
    }
    assert_eq!(source_of(&RUNNING, Some(&bot)), Source::Factory);
    assert_eq!(
        source_of(
            &READY,
            Some(&account("alice", tehas_ports::AccountKind::Person))
        ),
        Source::Person("alice".into())
    );
}
