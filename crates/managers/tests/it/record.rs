//! What a receiver checks of a decision.

use managers::{
    Action, By, Did, Grounds, Holds, Manager, Now, QuestionNo, REASON_MAX, Reason, Record, Subject,
    holds, same_order, ticket_sums,
};

use messages::Login;

use crate::support::{
    action_on, manager_of, no, on_change, on_order, on_ticket, order, person, project, record,
    subjects, view,
};

/// A decision on `on` by the manager it belongs to.
fn decided(on: Subject) -> Record {
    let action = action_on(&on).unwrap_or(Action::AcceptRequest);
    let by = By::Manager(manager_of(action));
    record(7, by, Did::Action(action), on)
}

/// The subjects an action can be on.
fn acted_on() -> Vec<Subject> {
    let all = subjects().into_iter();
    all.filter(|on| action_on(on).is_some()).collect()
}

/// What a reading finds that still is the subject.
fn as_it_was(on: &Subject) -> Now {
    match on {
        Subject::Order { after, .. } => Now::Order(after.clone(), view(&[], &[1, 2, 3])),
        other => Now::Read(other.clone()),
    }
}

/// Every did but an action.
fn no_actions() -> Vec<Did> {
    let mut all = vec![Did::Undo(no(1)), Did::StepBack, Did::Restore];
    all.extend((0..4).map(Did::Answer));
    all.extend(Action::ALL.map(Did::Refuse));
    all
}

#[test]
fn a_decision_holds_while_its_subject_is_the_same() {
    for on in acted_on() {
        let now = as_it_was(&on);
        assert_eq!(holds(&decided(on), &[], &now), Holds::Yes, "{now:?}");
    }
}

/// No action of the first version is on a change, so nothing decided on one
/// counts, whatever its commit is.
#[test]
fn no_decision_on_a_change_counts() {
    let on = on_change("abcdef1");
    for action in Action::ALL {
        for by in [By::Manager(manager_of(action)), person("alice")] {
            let r = record(7, by, Did::Action(action), on.clone());
            assert_eq!(holds(&r, &[], &Now::Read(on.clone())), Holds::Unfounded);
        }
    }
}

#[test]
fn a_changed_title_ends_it() {
    let r = decided(on_ticket("A title", "Words."));
    let now = Now::Read(on_ticket("A Title", "Words."));
    assert_eq!(holds(&r, &[], &now), Holds::Moved);
}

#[test]
fn a_changed_body_ends_it() {
    let r = decided(on_ticket("A title", "Words."));
    let now = Now::Read(on_ticket("A title", "Words. And more."));
    assert_eq!(holds(&r, &[], &now), Holds::Moved);
    // A carriage return is no change.
    let r = decided(on_ticket("A title", "a\nb"));
    let now = Now::Read(on_ticket("A title", "a\r\nb"));
    assert_eq!(holds(&r, &[], &now), Holds::Yes);
}

#[test]
fn a_move_since_ends_an_order() {
    let r = decided(on_order());
    let now = |o: [u64; 3]| Now::Order(order(&[], &[], &o), view(&[], &[1, 2, 3]));
    assert_eq!(holds(&r, &[], &now([3, 1, 2])), Holds::Yes);
    assert_eq!(holds(&r, &[], &now([1, 3, 2])), Holds::Moved);
    // The order as it was before is a move too: somebody put it back.
    assert_eq!(holds(&r, &[], &now([1, 2, 3])), Holds::Moved);
}

#[test]
fn another_subject_never_counts() {
    for (i, on) in acted_on().into_iter().enumerate() {
        for (j, other) in acted_on().into_iter().enumerate() {
            let got = holds(&decided(on.clone()), &[], &as_it_was(&other));
            assert_eq!(got == Holds::Yes, i == j, "{on:?} {other:?}");
        }
    }
    // The subject itself, handed back, is no reading of the order.
    let r = decided(on_order());
    assert_eq!(holds(&r, &[], &Now::Read(on_order())), Holds::NotRead);
}

#[test]
fn a_subject_not_read_does_not_count() {
    for on in acted_on() {
        let r = decided(on);
        assert_eq!(holds(&r, &[], &Now::NotRead), Holds::NotRead);
        assert_eq!(holds(&r, &[], &Now::Gone), Holds::Gone);
    }
}

/// Whoever undid it, whatever is read, and whatever records come beside it
/// in any order.
#[test]
fn after_an_undo_nothing_makes_it_hold() {
    let undoers = [person("alice"), By::Manager(project("web")), By::Industry];
    for on in subjects() {
        let r = decided(on.clone());
        let mut nows = vec![Now::NotRead, Now::Gone, as_it_was(&on)];
        nows.extend(subjects().iter().map(as_it_was));
        for by in &undoers {
            let undone = record(9, by.clone(), Did::Undo(r.no), on.clone());
            let besides = no_actions().into_iter().chain([r.did, Did::Undo(no(9))]);
            for did in besides.filter(|d| *d != Did::Undo(r.no)) {
                let more = record(10, person("alice"), did, on.clone());
                for now in &nows {
                    let first = [undone.clone(), more.clone()];
                    let last = [more.clone(), undone.clone()];
                    for later in [&first, &last] {
                        assert_eq!(holds(&r, later, now), Holds::Undone(no(9)), "{did:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn an_undo_of_another_record_changes_nothing() {
    let on = on_ticket("A title", "Words.");
    let other = record(9, person("alice"), Did::Undo(no(6)), on.clone());
    let now = Now::Read(on.clone());
    assert_eq!(holds(&decided(on), &[other], &now), Holds::Yes);
}

#[test]
fn a_refusal_never_holds() {
    for on in subjects() {
        for did in no_actions() {
            let r = record(7, person("alice"), did, on.clone());
            let want = match did {
                Did::Refuse(_) => Holds::Refused,
                _ => Holds::NotAnAction,
            };
            assert_eq!(holds(&r, &[], &as_it_was(&on)), want, "{did:?}");
        }
    }
}

/// Who made a decision must be one who could, on grounds that fit.
#[test]
fn a_record_without_its_grounds_never_holds() {
    let on = on_ticket("A title", "Words.");
    let check = |edit: fn(&mut Record), by: By| {
        let mut r = record(7, by, Did::Action(Action::AcceptRequest), on.clone());
        edit(&mut r);
        holds(&r, &[], &Now::Read(r.on.clone()))
    };
    let web = || By::Manager(project("web"));
    let alice = || person("alice");
    assert_eq!(check(|_| (), web()), Holds::Yes);
    assert_eq!(check(|_| (), alice()), Holds::Yes);
    let no = Holds::Unfounded;
    for by in [
        By::Industry,
        By::Manager(Manager::Program),
        By::Manager(project("port")),
        person("alice[bot]"),
    ] {
        assert_eq!(check(|_| (), by.clone()), no, "{by:?}");
    }
    for by in [web(), alice()] {
        assert_eq!(check(|r| r.grounds = Grounds::Rule, by.clone()), no);
        // Another action than the subject takes, and one of another manager.
        for action in [Action::OrderFactory, Action::OrderBetween] {
            let mut r = record(7, by.clone(), Did::Action(action), on.clone());
            r.proposed_by = r.proposed_by.map(|_| project("web"));
            assert_eq!(holds(&r, &[], &Now::Read(on.clone())), no);
        }
    }
    // A no to a request is never the manager's own to give.
    let decline = Did::Action(Action::DeclineRequest);
    for (by, want) in [(web(), no), (alice(), Holds::Yes)] {
        let r = record(7, by, decline, on.clone());
        assert_eq!(holds(&r, &[], &Now::Read(on.clone())), want);
    }
    // The person who pressed is the one who made it, and answered a manager.
    let other = |r: &mut Record| {
        let login = Login::new("bob").unwrap();
        let question = QuestionNo::new(1);
        r.grounds = Grounds::Press { login, question };
    };
    assert_eq!(check(other, alice()), no);
    assert_eq!(check(|r| r.proposed_by = None, alice()), no);
    assert_eq!(
        check(|r| r.proposed_by = Some(project("port")), alice()),
        no
    );
}

/// The samples of the factory's own test, and the sums `sha256sum` gives.
#[test]
fn sums_match_the_factorys_samples() {
    let sums = |title: &str, body: &str| {
        let (title, body) = ticket_sums(title, body);
        [title.as_str().to_owned(), body.as_str().to_owned()]
    };
    let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    let words = "44dcebcdcc564a642123c985ea211a70d843bbb02df908a1a46172c4ca15c11f";
    assert_eq!(sums("", ""), [empty, empty]);
    assert_eq!(sums("Words.", "Words."), [words, words]);
    // printf 'ab', and printf 'a\nb'
    let title = "fb8e20fc2e4c3f248c60c39bd652f3c1347298bb977b8b4d5903b85055620603";
    let body = "7e18f737311b2dc3b2f269dd78396b0351f14fb66efa879f768cb23181883c78";
    assert_eq!(sums("a\r\nb", "a\r\nb"), [title, body]);
    assert_eq!(sums("a\nb", "a\nb"), [title, body]);
}

#[test]
fn a_ticket_that_comes_or_goes_moves_nothing() {
    let (a, b) = (order(&[], &[], &[3, 1, 2]), order(&[], &[], &[3, 2, 4]));
    assert!(same_order(&a, &b, &view(&[], &[2, 3, 4])));
    assert!(!same_order(&a, &b, &view(&[], &[1, 2, 3, 4])));
    // A pin of a ticket that is gone holds nothing back any more.
    let pinned = order(&[9], &[], &[3, 1, 2]);
    assert!(same_order(&a, &pinned, &view(&[], &[1, 2, 3])));
    let pinned = order(&[1], &[], &[3, 1, 2]);
    assert!(!same_order(&a, &pinned, &view(&[], &[1, 2, 3])));
}

#[test]
fn a_reason_says_something_and_is_short() {
    for good in ["a", &"\u{e4}".repeat(REASON_MAX)] {
        assert_eq!(Reason::new(good).unwrap().as_str(), good);
    }
    for bad in ["", " \n", &"a".repeat(REASON_MAX + 1)] {
        assert!(Reason::new(bad).is_err(), "{bad:?}");
    }
}
