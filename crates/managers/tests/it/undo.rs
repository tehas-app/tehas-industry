//! Who may undo a decision, and how.

use managers::{Action, By, Did, Manager, Now, Record, Refusal, Subject, UndoWay, may_undo, undo};
use queue::{Order, View};

use crate::support::{
    no, on_order, on_ticket, order, person, project, record, subjects, ticket, view,
};

fn everyone() -> Vec<By> {
    vec![
        By::Manager(project("web")),
        By::Manager(project("port")),
        By::Manager(Manager::Program),
        person("alice"),
        person("bob"),
        By::Industry,
    ]
}

#[test]
fn who_may_undo_what() {
    let did = Did::Action(Action::AnswerFact);
    for by in everyone() {
        let r = record(7, by.clone(), did, on_ticket("A title", "Words."));
        for who in everyone() {
            let want = match &who {
                By::Person(_) => Ok(()),
                By::Manager(_) if who == by => Ok(()),
                By::Manager(_) | By::Industry => Err(Refusal::NotItsOwn),
            };
            assert_eq!(may_undo(&who, &r), want, "{who:?} {by:?}");
        }
    }
}

#[test]
fn a_manager_does_not_undo_what_a_person_agreed_to() {
    let did = Did::Action(Action::AcceptRequest);
    let mut r = record(7, person("alice"), did, on_ticket("A title", "Words."));
    r.proposed_by = Some(project("web"));
    let manager = By::Manager(project("web"));
    assert_eq!(may_undo(&manager, &r), Err(Refusal::NotItsOwn));
}

#[test]
fn only_an_action_is_undone() {
    let refuse = Did::Refuse(Action::AcceptRequest);
    for did in [
        refuse,
        Did::Answer(0),
        Did::Undo(no(1)),
        Did::StepBack,
        Did::Restore,
    ] {
        for on in subjects() {
            let r = record(7, person("alice"), did, on);
            assert_eq!(
                may_undo(&person("alice"), &r),
                Err(Refusal::NothingToUndo),
                "{did:?}"
            );
            assert!(matches!(undo(&r, &Now::Gone), UndoWay::AskPerson(_)));
        }
    }
}

fn ordered() -> Record {
    let did = Did::Action(Action::OrderFactory);
    record(7, By::Manager(project("web")), did, on_order())
}

fn back(now: Order, view: View) -> UndoWay {
    undo(&ordered(), &Now::Order(now, view))
}

#[test]
fn an_order_goes_back_to_the_one_before() {
    let way = back(order(&[], &[], &[3, 1, 2]), view(&[], &[1, 2, 3]));
    assert_eq!(way, UndoWay::SetOrder(order(&[], &[], &[1, 2, 3])));
}

#[test]
fn a_later_move_asks_a_person() {
    let open = view(&[], &[1, 2, 3]);
    for moved in [
        order(&[], &[], &[1, 3, 2]),
        order(&[], &[], &[1, 2, 3]),
        order(&[2], &[], &[3, 1, 2]),
    ] {
        let way = back(moved.clone(), open.clone());
        assert!(matches!(way, UndoWay::AskPerson(_)), "{moved:?}");
    }
}

#[test]
fn a_new_ticket_is_no_move() {
    let way = back(order(&[], &[5], &[3, 1, 2, 4]), view(&[5], &[1, 2, 3, 4]));
    assert_eq!(way, UndoWay::SetOrder(order(&[], &[5], &[1, 2, 3, 4])));
}

#[test]
fn a_closed_ticket_is_no_move() {
    let way = back(order(&[], &[], &[3, 2]), view(&[], &[2, 3]));
    assert_eq!(way, UndoWay::SetOrder(order(&[], &[], &[2, 3])));
}

#[test]
fn an_order_not_read_asks_a_person() {
    for now in [Now::NotRead, Now::Gone, Now::Read(on_order())] {
        let way = undo(&ordered(), &now);
        assert!(matches!(way, UndoWay::AskPerson(_)), "{now:?}");
    }
}

#[test]
fn a_ticket_is_opened_again_or_gets_a_note() {
    let web = ticket("web", 1);
    for (action, want) in [
        (Action::DeclineRequest, UndoWay::Reopen(web.clone())),
        (Action::AcceptRequest, UndoWay::Note(web.clone())),
        (Action::ReturnRequest, UndoWay::Note(web.clone())),
        (Action::AskDetails, UndoWay::Note(web.clone())),
        (Action::AnswerFact, UndoWay::Note(web.clone())),
    ] {
        let on = on_ticket("A title", "Words.");
        let r = record(7, person("alice"), Did::Action(action), on);
        // The declined one is closed, and its text may have changed.
        for now in [
            Now::Gone,
            Now::NotRead,
            Now::Read(on_ticket("Another", "Words.")),
        ] {
            assert_eq!(undo(&r, &now), want, "{action:?} {now:?}");
        }
    }
}

/// A record holds the sum of a plan and not the plan before it.
#[test]
fn a_plan_and_all_else_asks_a_person() {
    for on in subjects() {
        if matches!(on, Subject::Ticket { .. } | Subject::Order { .. }) {
            continue;
        }
        let did = Did::Action(Action::PlanMachine);
        let r = record(7, By::Manager(Manager::Program), did, on.clone());
        let way = undo(&r, &Now::Read(on));
        assert!(matches!(way, UndoWay::AskPerson(why) if !why.is_empty()));
    }
}
