//! Who may undo a decision, and how.

use managers::{
    Action, By, Did, Manager, Now, Record, Refusal, Rights, Subject, UndoWay, may_undo, undo,
};
use queue::{Order, View};

use crate::support::{
    action_on, all_rights, factory, manager_of, no, on_order, on_plan, on_ticket, order, person,
    project, record, subjects, ticket, view,
};

fn everyone() -> Vec<By> {
    vec![
        By::Manager(project("web")),
        By::Manager(project("port")),
        By::Manager(Manager::Program),
        person("alice"),
        person("bob"),
        By::Industry,
        app(),
    ]
}

fn app() -> By {
    person("helper[bot]")
}

/// Everyone who can make a decision, and one decision of each.
fn decisions() -> Vec<(By, Record)> {
    let did = Did::Action(Action::AnswerFact);
    let made = everyone().into_iter().filter(|by| *by != By::Industry);
    made.filter(|by| *by != app())
        .map(|by| {
            let name = if by == By::Manager(project("port")) {
                "port"
            } else {
                "web"
            };
            let mut on = on_ticket("A title", "Words.");
            if let Subject::Ticket { ticket: t, .. } = &mut on {
                *t = ticket(name, 1);
            }
            (by.clone(), record(7, by, did, on))
        })
        .collect()
}

#[test]
fn who_may_undo_what() {
    let mut seen = 0;
    for (by, r) in decisions() {
        for who in everyone() {
            // Compared as text: a login equals the one of an app.
            let app = format!("{who:?}") == format!("{:?}", app());
            let want = match &who {
                By::Person(_) if app => Err(Refusal::MayNotUndo),
                By::Person(_) => Ok(()),
                By::Manager(_) if who == by => Ok(()),
                _ => Err(Refusal::NotItsOwn),
            };
            assert_eq!(
                may_undo(&who, &all_rights(), &r, &[]),
                want,
                "{who:?} {by:?}"
            );
            seen += 1;
        }
    }
    assert_eq!(seen, 35);
}

/// Who could have answered for the manager may undo what came of it, and
/// nobody else: also what another person agreed to.
#[test]
fn a_person_undoes_what_they_could_answer() {
    let web = Rights {
        approves: [(factory("web"), true), (factory("port"), false)].into(),
        industry: None,
    };
    let industry = Rights {
        industry: Some(true),
        ..Rights::default()
    };
    let plan = on_plan();
    let made = [
        (
            project("web"),
            Action::AcceptRequest,
            on_ticket("A title", "Words."),
        ),
        (Manager::Program, Action::PlanMachine, plan),
    ];
    for (i, (manager, action, on)) in made.into_iter().enumerate() {
        for by in [By::Manager(manager), person("bob")] {
            let r = record(7, by, Did::Action(action), on.clone());
            let may = |rights| may_undo(&person("alice"), rights, &r, &[]);
            let want = |yes| {
                if yes {
                    Ok(())
                } else {
                    Err(Refusal::MayNotUndo)
                }
            };
            assert_eq!(may(&web), want(i == 0));
            assert_eq!(may(&industry), want(i == 1));
            assert_eq!(may(&Rights::default()), want(false));
        }
    }
}

/// A person moved the same ticket again since the first undoing.
#[test]
fn a_decision_is_undone_once() {
    let now = Now::Order(order(&[], &[], &[3, 1, 2]), view(&[], &[1, 2, 3]));
    let manager = By::Manager(project("web"));
    let r = ordered();
    for who in [manager.clone(), person("alice")] {
        let first = undo(&who, &all_rights(), &r, &[], &now);
        assert!(matches!(first, Ok(UndoWay::SetOrder(_))));
        let undone = record(8, manager.clone(), Did::Undo(no(7)), r.on.clone());
        let later = [undone];
        assert_eq!(
            may_undo(&who, &all_rights(), &r, &later),
            Err(Refusal::UndoneBefore)
        );
        assert_eq!(
            undo(&who, &all_rights(), &r, &later, &now),
            Err(Refusal::UndoneBefore)
        );
        // The undoing of another record is none of this one.
        let other = record(8, manager.clone(), Did::Undo(no(6)), r.on.clone());
        assert_eq!(undo(&who, &all_rights(), &r, &[other], &now), first);
    }
    let decline = Did::Action(Action::DeclineRequest);
    let r = record(7, person("alice"), decline, on_ticket("A title", "Words."));
    let undone = record(8, person("bob"), Did::Undo(no(7)), r.on.clone());
    let again = undo(&person("alice"), &all_rights(), &r, &[undone], &Now::Gone);
    assert_eq!(again, Err(Refusal::UndoneBefore));
}

/// Another factory's order is not this manager's to set, back or forth.
#[test]
fn a_decision_nobody_could_make_is_not_undone() {
    let mut r = ordered();
    r.by = By::Manager(project("port"));
    let way = undo(&r.by, &all_rights(), &r, &[], &Now::NotRead);
    assert_eq!(way, Err(Refusal::NothingToUndo));
}

#[test]
fn a_manager_does_not_undo_what_a_person_agreed_to() {
    let did = Did::Action(Action::AcceptRequest);
    let mut r = record(7, person("alice"), did, on_ticket("A title", "Words."));
    r.proposed_by = Some(project("web"));
    let manager = By::Manager(project("web"));
    assert_eq!(
        may_undo(&manager, &all_rights(), &r, &[]),
        Err(Refusal::NotItsOwn)
    );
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
                may_undo(&person("alice"), &all_rights(), &r, &[]),
                Err(Refusal::NothingToUndo),
                "{did:?}"
            );
            let way = undo(&person("alice"), &all_rights(), &r, &[], &Now::Gone);
            assert_eq!(way, Err(Refusal::NothingToUndo));
        }
    }
}

fn ordered() -> Record {
    let did = Did::Action(Action::OrderFactory);
    record(7, By::Manager(project("web")), did, on_order())
}

fn back(now: Order, view: View) -> UndoWay {
    undo(
        &person("alice"),
        &all_rights(),
        &ordered(),
        &[],
        &Now::Order(now, view),
    )
    .unwrap()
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
        let way = undo(&person("alice"), &all_rights(), &ordered(), &[], &now).unwrap();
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
            let way = undo(&person("bob"), &all_rights(), &r, &[], &now).unwrap();
            assert_eq!(way, want, "{action:?} {now:?}");
        }
    }
}

/// A record holds the sum of a plan and not the plan before it.
#[test]
fn a_plan_and_a_change_ask_a_person() {
    for on in subjects() {
        let Some(action) = action_on(&on) else {
            continue;
        };
        if matches!(on, Subject::Ticket { .. } | Subject::Order { .. }) {
            continue;
        }
        let by = By::Manager(manager_of(action));
        let r = record(7, by.clone(), Did::Action(action), on.clone());
        let way = undo(&by, &all_rights(), &r, &[], &Now::Read(on)).unwrap();
        assert!(matches!(way, UndoWay::AskPerson(why) if !why.is_empty()));
    }
}
