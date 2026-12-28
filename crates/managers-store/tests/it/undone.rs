//! Undoing, the step back and the restore.

use std::sync::Barrier;

use managers::{
    Action, By, Did, Doubt, Grounds, Manager, MatterState, Now, RecordNo, Refusal, Rights, Subject,
    UndoWay, stepped_back,
};
use managers_store::{Error, Opened, Store};
use rusqlite::Connection;

use crate::support::{
    File, at, decided, in_order, lets, lets_both, login, on_order, on_ticket, order, press,
    proposed, read_record, rights, ticket, web, why, wish,
};

fn refused<T: std::fmt::Debug>(got: Result<T, Error>) -> Refusal {
    match got {
        Err(Error::Refused(why)) => why,
        other => panic!("{other:?}"),
    }
}

fn ordered(s: &mut Store, secs: i64) -> RecordNo {
    decided(decides(s, secs).unwrap())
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
    let now = in_order(&[3, 1, 2]);
    let read = read_record(&s, r, "alice");
    let got = s.undo(r, (&alice(), &none), read, &now, &why(), at(2));
    assert_eq!(refused(got), Refusal::MayNotUndo);
    let own = (&manager, &none);
    let (no, way) = s.undo(r, own, None, &now, &why(), at(2)).unwrap();
    assert_eq!(way, UndoWay::SetOrder(order(&[1, 2, 3])));
    // A person moved the ticket to the top again: that move stays.
    for who in [&manager, &alice()] {
        let read = read_record(&s, r, "alice");
        let again = s.undo(r, (who, &rights()), read, &now, &why(), at(3));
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
            let who = By::Manager(web());
            let none = Rights::default();
            let now = in_order(&[1, 3, 2]);
            s.undo(r, (&who, &none), None, &now, &why(), at(n))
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
    let read = read_record(&s, no, "alice");
    let got = s.undo(no, (&alice(), &rights()), read, &Now::Gone, &why(), at(30));
    assert_eq!(refused(got), Refusal::NothingToUndo);
}

/// The program manager told a ticket of `port` something. Alice answers the
/// program manager. It says the same of that record, of one that was undone
/// and of one that was never made, until she may read `port`.
#[test]
fn a_record_that_may_not_be_read_is_not_there() {
    let file = File::new();
    let mut s = file.open();
    let c = lets_both(&[("ask-details", "decide")], &[]);
    let mut told = |n| {
        let mut on = on_ticket(n, "Words.");
        if let Subject::Ticket { ticket: of, .. } = &mut on {
            *of = ticket("port", n);
        }
        let mut m = wish(Action::AskDetails, on.clone());
        m.manager = Manager::Program;
        let r = decided(s.decide(m, &c, &Now::Read(on), at(1)).unwrap());
        (r, ticket("port", n))
    };
    let ((stands, of), (over, _)) = (told(1), told(2));
    let answers = Rights {
        industry: Some(true),
        ..Rights::default()
    };
    let none = Rights::default();
    let (alice, now) = (alice(), Now::Gone);
    let own = (&By::Manager(Manager::Program), &none);
    s.undo(over, own, None, &now, &why(), at(2)).unwrap();
    let before = s.records().unwrap();
    let never = RecordNo::new(99).unwrap();
    for r in [stands, over, never] {
        for rights in [&answers, &none] {
            // Nothing was read, or for another person, or another record.
            let another = if r == stands { over } else { stands };
            let reads = [
                None,
                read_record(&s, r, "bob"),
                read_record(&s, another, "alice"),
            ];
            for read in reads {
                let got = s.undo(r, (&alice, rights), read, &now, &why(), at(3));
                assert!(matches!(got, Err(Error::Unknown("record"))), "{got:?}");
            }
        }
    }
    assert_eq!(s.records().unwrap(), before);
    // Who may read it hears why not, and one who may undo it gets its ticket.
    for (r, rights, want) in [
        (stands, &none, Refusal::MayNotUndo),
        (over, &answers, Refusal::UndoneBefore),
    ] {
        let read = read_record(&s, r, "alice");
        let got = s.undo(r, (&alice, rights), read, &now, &why(), at(3));
        assert_eq!(refused(got), want);
    }
    let read = read_record(&s, stands, "alice");
    let (_, way) = s
        .undo(stands, (&alice, &answers), read, &now, &why(), at(3))
        .unwrap();
    assert_eq!(way, UndoWay::Note(of));
}

/// Alice undoes a decision made at `secs`.
fn reversed(s: &mut Store, secs: i64) {
    let r = ordered(s, secs);
    let now = in_order(&[3, 1, 2]);
    let read = read_record(s, r, "alice");
    s.undo(r, (&alice(), &rights()), read, &now, &why(), at(secs))
        .unwrap();
}

fn decides(s: &mut Store, secs: i64) -> Result<Opened, Error> {
    // The settings say decide all the time.
    let c = lets(&[("order-factory", "decide")]);
    let m = wish(Action::OrderFactory, on_order());
    s.decide(m, &c, &in_order(&[1, 2, 3]), at(secs))
}

/// Nobody has to call anything after the second one: the program may be
/// killed there, or another connection come first.
#[test]
fn the_second_reversal_steps_back_at_once() {
    let file = File::new();
    let mut s = file.open();
    let mut other = file.open();
    reversed(&mut s, 1);
    assert!(stepped_back(&s.records().unwrap()).is_empty());
    reversed(&mut s, 2);
    drop(s);
    let got = decides(&mut other, 3);
    assert!(matches!(got, Err(Error::NotAllowed(_))), "{got:?}");
    let got = decides(&mut file.open(), 3);
    assert!(matches!(got, Err(Error::NotAllowed(_))), "{got:?}");
    let records = other.records().unwrap();
    let back = records.last().unwrap();
    assert_eq!((&back.by, back.did), (&By::Industry, Did::StepBack));
    assert_eq!(back.grounds, Grounds::Rule);
    assert_eq!(records.len(), 5);
}

#[test]
fn an_undoing_and_its_step_back_come_together() {
    let file = File::new();
    let mut s = file.open();
    reversed(&mut s, 1);
    let r = ordered(&mut s, 2);
    let db = Connection::open(file.path()).unwrap();
    let fault = "CREATE TRIGGER fault BEFORE INSERT ON manager_records
                 WHEN NEW.did LIKE '%step-back%'
                 BEGIN SELECT RAISE(ABORT, 'a fault'); END";
    db.execute_batch(fault).unwrap();
    let now = in_order(&[3, 1, 2]);
    let read = read_record(&s, r, "alice");
    let got = s.undo(r, (&alice(), &rights()), read, &now, &why(), at(2));
    assert!(matches!(got, Err(Error::Sql(_))), "{got:?}");
    assert_eq!(s.records().unwrap().len(), 3);
}

#[test]
fn a_step_back_holds_until_a_person_restores() {
    let file = File::new();
    let mut s = file.open();
    let (who, action) = (web(), Action::OrderFactory);
    reversed(&mut s, 1);
    reversed(&mut s, 2);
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
    // The count starts again.
    reversed(&mut s, 7);
    assert!(decides(&mut s, 8).is_ok());
}
