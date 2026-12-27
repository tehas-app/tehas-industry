//! What a receiver checks of a decision.

use managers::{
    Action, By, Did, Holds, Now, REASON_MAX, Reason, Record, Subject, holds, same_order,
    ticket_sums,
};

use crate::support::{
    no, on_change, on_order, on_ticket, order, person, project, record, subjects, view,
};

fn accepted(on: Subject) -> Record {
    let did = Did::Action(Action::AcceptRequest);
    record(7, By::Manager(project("web")), did, on)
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
    for on in subjects() {
        let now = as_it_was(&on);
        assert_eq!(holds(&accepted(on), &[], &now), Holds::Yes, "{now:?}");
    }
}

#[test]
fn a_new_commit_ends_it() {
    let r = accepted(on_change("abcdef1"));
    let now = Now::Read(on_change("abcdef2"));
    assert_eq!(holds(&r, &[], &now), Holds::Moved);
}

#[test]
fn a_changed_title_ends_it() {
    let r = accepted(on_ticket("A title", "Words."));
    let now = Now::Read(on_ticket("A Title", "Words."));
    assert_eq!(holds(&r, &[], &now), Holds::Moved);
}

#[test]
fn a_changed_body_ends_it() {
    let r = accepted(on_ticket("A title", "Words."));
    let now = Now::Read(on_ticket("A title", "Words. And more."));
    assert_eq!(holds(&r, &[], &now), Holds::Moved);
    // A carriage return is no change.
    let r = accepted(on_ticket("A title", "a\nb"));
    let now = Now::Read(on_ticket("A title", "a\r\nb"));
    assert_eq!(holds(&r, &[], &now), Holds::Yes);
}

#[test]
fn a_move_since_ends_an_order() {
    let r = accepted(on_order());
    let now = |o: [u64; 3]| Now::Order(order(&[], &[], &o), view(&[], &[1, 2, 3]));
    assert_eq!(holds(&r, &[], &now([3, 1, 2])), Holds::Yes);
    assert_eq!(holds(&r, &[], &now([1, 3, 2])), Holds::Moved);
    // The order as it was before is a move too: somebody put it back.
    assert_eq!(holds(&r, &[], &now([1, 2, 3])), Holds::Moved);
}

#[test]
fn another_subject_never_counts() {
    for (i, on) in subjects().into_iter().enumerate() {
        for (j, other) in subjects().into_iter().enumerate() {
            let got = holds(&accepted(on.clone()), &[], &as_it_was(&other));
            assert_eq!(got == Holds::Yes, i == j, "{on:?} {other:?}");
        }
    }
    // The subject itself, handed back, is no reading of the order.
    let r = accepted(on_order());
    assert_eq!(holds(&r, &[], &Now::Read(on_order())), Holds::NotRead);
}

#[test]
fn a_subject_not_read_does_not_count() {
    for on in subjects() {
        let r = accepted(on);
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
        let r = accepted(on.clone());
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
    let on = on_change("abcdef1");
    let other = record(9, person("alice"), Did::Undo(no(6)), on.clone());
    let now = Now::Read(on.clone());
    assert_eq!(holds(&accepted(on), &[other], &now), Holds::Yes);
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
