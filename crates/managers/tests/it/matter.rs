//! What becomes of what a manager wants to do.

use managers::{
    Action, By, Did, Event, Matter, MatterState, Mode, Now, Opening, Record, Subject, open, step,
};
use queue::Order;

use crate::support::{
    matter, no, on_order, on_ticket, order, person, project, record, subjects, view,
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

#[test]
fn a_mode_opens_a_matter_its_own_way() {
    assert_eq!(open(Mode::Off), Opening::Refuse);
    assert_eq!(open(Mode::Propose), Opening::Ask);
    assert_eq!(open(Mode::Decide), Opening::Decide);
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
            assert_eq!(step(&in_state(state), event), want, "{state:?} {event:?}");
        }
    }
}

#[test]
fn a_proposed_order_waits_on_the_one_before_its_move() {
    let m = matter(Action::OrderFactory, on_order());
    let read = |o: Order| step(&m, &Event::Read(Now::Order(o, view(&[], &[1, 2, 3]))));
    assert_eq!(read(order(&[], &[], &[1, 2, 3])), None);
    let stale = Some(MatterState::Stale);
    assert_eq!(read(order(&[], &[], &[2, 1, 3])), stale);
    // Somebody made the move already.
    assert_eq!(read(order(&[], &[], &[3, 1, 2])), stale);
    // A new ticket is no move.
    let now = Now::Order(order(&[], &[], &[1, 2, 3, 4]), view(&[], &[1, 2, 3, 4]));
    assert_eq!(step(&m, &Event::Read(now)), None);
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
        assert_eq!(step(&m, &Event::Read(now)), None);
    }
}

/// A record of another matter, or of one who may not answer, moves nothing.
#[test]
fn another_record_changes_nothing() {
    let proposed = in_state(MatterState::Proposed);
    let decided = in_state(MatterState::Decided(no(7)));
    let still = |m: &Matter, r: Record| {
        assert_eq!(step(m, &Event::Recorded(r.clone())), None, "{r:?}");
    };
    for did in [Did::Action, Did::Refuse] {
        still(&proposed, by_alice(did(Action::ReturnRequest)));
        let good = by_alice(did(Action::AcceptRequest));
        assert!(step(&proposed, &Event::Recorded(good.clone())).is_some());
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
    let own = Event::Recorded(undo(By::Manager(project("web")), 7));
    assert_eq!(step(&decided, &own), Some(MatterState::Undone(no(9))));
}
