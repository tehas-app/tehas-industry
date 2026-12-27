//! Undoing, the step back and the restore.

use std::sync::Barrier;

use managers::{
    Action, By, Did, Doubt, MatterState, Now, RecordNo, Refusal, Rights, UndoWay, stepped_back,
};
use managers_store::{Error, Store};
use queue::{Item, State, View};

use crate::support::{
    File, at, lets, login, on_order, order, press, proposed, rights, web, why, wish,
};

/// The tickets 1, 2 and 3 are open, in this order.
fn now(loose: &[u64]) -> Now {
    let item = |issue| Item {
        issue,
        title: String::new(),
        state: State::CanStart,
    };
    let view = View {
        loose: (1..=3).map(|n| (n, item(n))).collect(),
        ..View::default()
    };
    Now::Order(order(loose), view)
}

fn refused<T: std::fmt::Debug>(got: Result<T, Error>) -> Refusal {
    match got {
        Err(Error::Refused(why)) => why,
        other => panic!("{other:?}"),
    }
}

fn ordered(s: &mut Store, secs: i64) -> RecordNo {
    let c = lets(&[("order-factory", "decide")]);
    s.decide(wish(Action::OrderFactory, on_order()), &c, at(secs))
        .unwrap()
}

fn alice() -> By {
    By::Person(login("alice"))
}

#[test]
fn a_decision_is_undone_once_and_its_way_is_kept() {
    let file = File::new();
    let mut s = file.open();
    let r = ordered(&mut s, 1);
    let manager = By::Manager(web());
    let none = Rights::default();
    let now = now(&[3, 1, 2]);
    let got = s.undo(r, (&alice(), &none), &now, &why(), at(2));
    assert_eq!(refused(got), Refusal::MayNotUndo);
    let (no, way) = s.undo(r, (&manager, &none), &now, &why(), at(2)).unwrap();
    assert_eq!(way, UndoWay::SetOrder(order(&[1, 2, 3])));
    // A person moved the ticket to the top again: that move stays.
    for who in [&manager, &alice()] {
        let again = s.undo(r, (who, &rights()), &now, &why(), at(3));
        assert_eq!(refused(again), Refusal::UndoneBefore);
    }
    drop(s);
    let s = file.open();
    assert_eq!(s.way(no).unwrap(), Some(way));
    assert_eq!(s.way(r).unwrap(), None);
    assert_eq!(s.records().unwrap().len(), 2);
    let m = s.matter(managers::MatterNo::new(1).unwrap()).unwrap();
    assert_eq!(m.unwrap().state, MatterState::Undone(no));
}

#[test]
fn two_undoings_at_once_make_one() {
    let file = File::new();
    let mut s = file.open();
    for n in 1..=10 {
        let r = ordered(&mut s, n);
        let start = Barrier::new(2);
        let one = || {
            let mut s = file.open();
            start.wait();
            s.undo(r, (&alice(), &rights()), &now(&[1, 3, 2]), &why(), at(n))
        };
        let both = std::thread::scope(|t| {
            let (a, b) = (t.spawn(one), t.spawn(one));
            [a.join().unwrap(), b.join().unwrap()]
        });
        let (done, lost): (Vec<_>, Vec<_>) = both.into_iter().partition(Result::is_ok);
        assert_eq!((done.len(), lost.len()), (1, 1));
        let (_, way) = done.into_iter().next().unwrap().unwrap();
        assert_eq!(way, UndoWay::AskPerson(Doubt::Moved));
        let lost = lost.into_iter().next().unwrap();
        assert_eq!(refused(lost), Refusal::UndoneBefore);
    }
    assert_eq!(s.records().unwrap().len(), 20);
}

#[test]
fn a_refusal_is_not_undone() {
    let file = File::new();
    let mut s = file.open();
    let (_, q) = proposed(&mut s, 1);
    let no = press(&mut s, q, 1, 0).unwrap();
    let got = s.undo(no, (&alice(), &rights()), &Now::Gone, &why(), at(30));
    assert_eq!(refused(got), Refusal::NothingToUndo);
}

#[test]
fn a_step_back_holds_until_a_person_restores() {
    let file = File::new();
    let mut s = file.open();
    let (who, action) = (web(), Action::OrderFactory);
    let reversed = |s: &mut Store, secs| {
        let r = ordered(s, secs);
        let by = alice();
        s.undo(r, (&by, &rights()), &now(&[3, 1, 2]), &why(), at(secs))
            .unwrap();
    };
    reversed(&mut s, 1);
    assert!(matches!(
        s.step_back(&who, action, at(2)),
        Err(Error::NotDue)
    ));
    reversed(&mut s, 2);
    s.step_back(&who, action, at(3)).unwrap();
    assert!(matches!(
        s.step_back(&who, action, at(3)),
        Err(Error::NotDue)
    ));
    // The settings still say decide.
    let c = lets(&[("order-factory", "decide")]);
    let got = s.decide(wish(action, on_order()), &c, at(4));
    assert!(matches!(got, Err(Error::NotAllowed(_))));

    let person = login("alice");
    let none = Rights::default();
    let got = s.restore(&who, action, (&person, &none), &why(), at(5));
    assert_eq!(refused(got), Refusal::MayNotUndo);
    let by = (&person, &rights());
    let no = s.restore(&who, action, by, &why(), at(5)).unwrap();
    assert_eq!(s.record(no).unwrap().unwrap().did, Did::Restore);
    assert!(stepped_back(&s.records().unwrap()).is_empty());
    let got = s.restore(&who, action, by, &why(), at(6));
    assert_eq!(refused(got), Refusal::NothingToRestore);
    ordered(&mut s, 7);
}
