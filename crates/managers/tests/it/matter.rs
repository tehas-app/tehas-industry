//! What becomes of what a manager wants to do.

use std::collections::BTreeSet;

use managers::{
    Action, By, Did, Event, Matter, MatterNo, MatterState, Mode, Now, Opening, QuestionNo, Record,
    Subject, charter, known, open, step,
};
use queue::Order;

use crate::support::{
    matter, no, on_change, on_order, on_plan, on_ticket, order, person, project, raw, record,
    subjects, ticket, view,
};

fn in_state(state: MatterState) -> Matter {
    let mut m = matter(Action::AcceptRequest, on_ticket("A title", "Words."));
    m.state = state;
    m
}

/// The record 9, on the subject of [`in_state`]'s matter.
fn by_alice(did: Did) -> Record {
    record(9, person("alice"), did, on_ticket("A title", "Words."))
}

fn opens(line: (&str, &str), action: Action, on: &Subject) -> Opening {
    let c = charter(&raw(&[], &[line])).unwrap();
    open(&c, &BTreeSet::new(), &project("web"), action, on)
}

#[test]
fn a_mode_opens_a_matter_its_own_way() {
    let on = on_ticket("A title", "Words.");
    for (mode, want) in [
        ("off", Opening::Refuse),
        ("propose", Opening::Ask),
        ("decide", Opening::Decide),
    ] {
        let line = ("answer-fact", mode);
        assert_eq!(opens(line, Action::AnswerFact, &on), want);
    }
    let c = charter(&raw(&[], &[("answer-fact", "decide")])).unwrap();
    let back = BTreeSet::from([(project("web"), Action::AnswerFact)]);
    let opening = open(&c, &back, &project("web"), Action::AnswerFact, &on);
    assert_eq!(opening, Opening::Ask);
    let port = open(
        &c,
        &BTreeSet::new(),
        &project("port"),
        Action::AnswerFact,
        &on,
    );
    assert_eq!(port, Opening::Refuse);
}

/// The settings give the mode, and the subject is another factory's or none
/// that the action is on.
#[test]
fn what_does_not_fit_is_refused_in_every_mode() {
    let mut port = on_ticket("A title", "Words.");
    if let Subject::Ticket { ticket: t, .. } = &mut port {
        *t = ticket("port", 1);
    }
    for mode in ["off", "propose", "decide"] {
        let line = ("answer-fact", mode);
        for on in [port.clone(), on_order(), on_plan()] {
            assert_eq!(opens(line, Action::AnswerFact, &on), Opening::Refuse);
        }
    }
}

/// A charter that no settings can give still does not let it decide a no.
#[test]
fn a_no_to_a_request_is_always_asked() {
    let mut c = charter(&raw(&[], &[])).unwrap();
    let web = c.seats.get_mut(&project("web")).unwrap();
    web.modes.insert(Action::DeclineRequest, Mode::Decide);
    let on = on_ticket("A title", "Words.");
    let got = open(
        &c,
        &BTreeSet::new(),
        &project("web"),
        Action::DeclineRequest,
        &on,
    );
    assert_eq!(got, Opening::Ask);
}

#[test]
fn each_state_and_event() {
    use MatterState::{Decided, Proposed, Refused, Stale, Undone, Withdrawn};
    let same = || Event::Read(Now::Read(on_ticket("A title", "Words.")));
    let other = || Event::Read(Now::Read(on_ticket("A title", "Other words.")));
    let gone = || Event::Read(Now::Gone);
    let unread = || Event::Read(Now::NotRead);
    let nine = no(9);
    // One row for each state, one place for each event.
    let events = [
        same(),
        other(),
        gone(),
        unread(),
        Event::Recorded(by_alice(Did::Action(Action::AcceptRequest))),
        Event::Recorded(by_alice(Did::Refuse(Action::AcceptRequest))),
        Event::TakenBack,
        Event::Recorded(by_alice(Did::Undo(no(7)))),
    ];
    let none = [None; 8];
    let table = [
        (
            Proposed,
            [
                None,
                Some(Stale),
                Some(Withdrawn),
                None,
                Some(Decided(nine)),
                Some(Refused(nine)),
                Some(Withdrawn),
                None,
            ],
        ),
        (
            Decided(no(7)),
            [None, None, None, None, None, None, None, Some(Undone(nine))],
        ),
        (Refused(no(7)), none),
        (Stale, none),
        (Withdrawn, none),
        (Undone(no(8)), none),
    ];
    for (state, row) in table {
        for (event, want) in events.iter().zip(row) {
            assert_eq!(
                step(&in_state(state), event, &[]),
                want,
                "{state:?} {event:?}"
            );
        }
    }
}

#[test]
fn a_proposed_order_waits_on_the_one_before_its_move() {
    let m = matter(Action::OrderFactory, on_order());
    let read = |o: Order| step(&m, &Event::Read(Now::Order(o, view(&[], &[1, 2, 3]))), &[]);
    assert_eq!(read(order(&[], &[], &[1, 2, 3])), None);
    let stale = Some(MatterState::Stale);
    assert_eq!(read(order(&[], &[], &[2, 1, 3])), stale);
    // Somebody made the move already.
    assert_eq!(read(order(&[], &[], &[3, 1, 2])), stale);
    // A new ticket is no move.
    let now = Now::Order(order(&[], &[], &[1, 2, 3, 4]), view(&[], &[1, 2, 3, 4]));
    assert_eq!(step(&m, &Event::Read(now), &[]), None);
}

#[test]
fn a_reading_of_another_sort_changes_nothing() {
    let order = Now::Order(order(&[], &[], &[1]), view(&[], &[1]));
    for on in subjects() {
        let m = matter(Action::AnswerFact, on.clone());
        let now = match on {
            Subject::Order { .. } => Now::Read(on_ticket("A title", "Words.")),
            _ => order.clone(),
        };
        assert_eq!(step(&m, &Event::Read(now), &[]), None);
    }
}

/// A record of another matter, or of one who may not answer, moves nothing.
#[test]
fn another_record_changes_nothing() {
    let proposed = in_state(MatterState::Proposed);
    let decided = in_state(MatterState::Decided(no(7)));
    let still = |m: &Matter, r: Record| {
        assert_eq!(step(m, &Event::Recorded(r.clone()), &[]), None, "{r:?}");
    };
    for did in [Did::Action, Did::Refuse] {
        still(&proposed, by_alice(did(Action::ReturnRequest)));
        let good = by_alice(did(Action::AcceptRequest));
        assert!(step(&proposed, &Event::Recorded(good.clone()), &[]).is_some());
        let mut r = good.clone();
        r.on = on_ticket("A title", "Other words.");
        still(&proposed, r);
        let mut r = good.clone();
        r.proposed_by = Some(project("port"));
        still(&proposed, r);
        for by in [
            person("helper[bot]"),
            By::Manager(project("web")),
            By::Industry,
        ] {
            let on = good.on.clone();
            let mut r = record(9, by, good.did, on);
            r.proposed_by = Some(project("web"));
            still(&proposed, r);
        }
    }
    let undo = |by, n| {
        let on = on_ticket("A title", "Words.");
        record(9, by, Did::Undo(no(n)), on)
    };
    still(&decided, undo(person("alice"), 6));
    still(&decided, undo(person("helper[bot]"), 7));
    still(&decided, undo(By::Manager(project("port")), 7));
    still(&decided, undo(By::Industry, 7));
    // What a person agreed to is not the manager's own to undo.
    let own = undo(By::Manager(project("web")), 7);
    still(&decided, own.clone());
    let mut alone = decided;
    alone.question = None;
    let undone = Some(MatterState::Undone(no(9)));
    assert_eq!(step(&alone, &Event::Recorded(own), &[]), undone);
}

/// The same is proposed again on the same text, after a yes that was undone.
#[test]
fn an_old_yes_does_not_answer_a_new_matter() {
    let mut again = in_state(MatterState::Proposed);
    again.no = MatterNo::new(2).unwrap();
    again.question = QuestionNo::new(2);
    for did in [Did::Action, Did::Refuse] {
        let old = Event::Recorded(by_alice(did(Action::AcceptRequest)));
        assert_eq!(step(&again, &old, &[]), None);
        again.question = None;
        assert_eq!(step(&again, &old, &[]), None);
        again.question = QuestionNo::new(2);
    }
    // Nor does an undone one its own matter.
    let first = in_state(MatterState::Proposed);
    let yes = Event::Recorded(by_alice(Did::Action(Action::AcceptRequest)));
    let undone = record(10, person("bob"), Did::Undo(no(9)), first.on.clone());
    assert_eq!(step(&first, &yes, &[undone]), None);
}

#[test]
fn a_new_commit_ends_it() {
    let m = matter(Action::AnswerFact, on_change("abcdef1"));
    let read = |commit| step(&m, &Event::Read(Now::Read(on_change(commit))), &[]);
    assert_eq!(read("abcdef1"), None);
    assert_eq!(read("abcdef2"), Some(MatterState::Stale));
}

#[test]
fn a_matter_is_known_while_it_is_open_or_holds() {
    let on = on_ticket("A title", "Words.");
    let other = on_ticket("A title", "Others.");
    let yes = by_alice(Did::Action(Action::AcceptRequest));
    let undone = record(10, person("alice"), Did::Undo(no(9)), on.clone());
    let wish = (&project("web"), Action::AcceptRequest, &on);
    let read = Now::Read(on.clone());
    let there = |state, records: &[Record], wish, now: &Now| {
        known(&[in_state(state)], records, wish, now).is_some()
    };
    let done = MatterState::Decided(no(9));
    let records = [yes.clone()];
    for (state, now, want) in [
        (MatterState::Proposed, &read, true),
        (MatterState::Proposed, &Now::Gone, true),
        (done, &read, true),
        (done, &Now::NotRead, true),
        (done, &Now::Read(other.clone()), false),
        (done, &Now::Gone, false),
        (MatterState::Refused(no(9)), &read, false),
        (MatterState::Stale, &read, false),
        (MatterState::Withdrawn, &read, false),
        (MatterState::Undone(no(9)), &read, false),
    ] {
        assert_eq!(there(state, &records, wish, now), want, "{state:?} {now:?}");
    }
    assert!(!there(done, &[yes, undone], wish, &read));
    // Another manager, action or subject is another matter.
    for wish in [
        (&project("port"), Action::AcceptRequest, &on),
        (&project("web"), Action::AnswerFact, &on),
        (&project("web"), Action::AcceptRequest, &other),
    ] {
        assert!(!there(MatterState::Proposed, &records, wish, &read));
    }
}
