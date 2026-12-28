//! Questions of no matter.

use managers::{About, Did, Press, Question, Refusal, Subject};
use managers_store::{Asked, Error, Store};

use crate::support::{
    File, at, login, on_ticket, overdue, press, proposed, read, read_record, rights, ticket, why,
};
use managers::{By, Now, RecordNo};

fn answered(s: &mut Store, q: managers::QuestionNo, choice: usize) -> RecordNo {
    let press = Press {
        who: &login("alice"),
        rights: &rights(),
        choice,
        now: &Now::NotRead,
    };
    let read = read(s, q, "alice");
    s.answer(q, read, &press, at(20)).unwrap()
}

#[test]
fn an_overdue_request_is_asked_once() {
    let file = File::new();
    let mut s = file.open();
    let Asked::New(q) = s.ask(overdue(7), at(10)).unwrap() else {
        panic!("it was not asked before");
    };
    let mut again = overdue(7);
    again.ask = "In other words?".into();
    assert_eq!(s.ask(again.clone(), at(11)).unwrap(), Asked::Known(q));
    let r = answered(&mut s, q, 1);
    let r = s.record(r).unwrap().unwrap();
    assert_eq!(r.did, Did::Answer(1));
    assert_eq!(r.why.as_str(), "No");
    assert_eq!(r.on, Subject::About(overdue(7).about));
    // Also after the answer, and after a restart.
    assert_eq!(s.ask(again.clone(), at(12)).unwrap(), Asked::Known(q));
    drop(s);
    let mut s = file.open();
    assert_eq!(s.ask(again, at(13)).unwrap(), Asked::Known(q));
    assert_eq!(s.questions().unwrap().len(), 1);
    assert!(matches!(s.ask(overdue(8), at(14)).unwrap(), Asked::New(_)));
}

#[test]
fn the_first_time_it_is_shown_stays() {
    let file = File::new();
    let mut s = file.open();
    let (_, q) = proposed(&mut s, 1);
    let shown = |s: &Store| -> Question { s.question(q).unwrap().unwrap() };
    assert_eq!(shown(&s).shown, None);
    s.show(q, at(12)).unwrap();
    s.show(q, at(13)).unwrap();
    assert_eq!(shown(&s).shown, Some(at(12)));
}

#[test]
fn a_dispute_needs_a_record_that_stands() {
    let file = File::new();
    let mut s = file.open();
    let about = |n| About::Refused {
        by: ticket("web", 1),
        record: RecordNo::new(n).unwrap(),
    };
    let ask = |about| {
        let mut q = overdue(1);
        q.about = about;
        q
    };
    let (m, q) = proposed(&mut s, 1);
    assert!(matches!(
        s.ask(ask(about(1)), at(1)),
        Err(Error::Unknown("record"))
    ));
    let r = press(&mut s, q, 1, 1).unwrap();
    assert!(matches!(s.ask(ask(about(1)), at(1)), Ok(Asked::New(_))));
    let undone = (&By::Person(login("alice")), &rights());
    let now = Now::Read(on_ticket(1, "Words."));
    let read = read_record(&s, r, "alice");
    s.undo(r, undone, read, &now, &why(), at(30)).unwrap();
    // Another ticket's cycle comes too late.
    let late = About::Refused {
        by: ticket("web", 2),
        record: r,
    };
    let no = |got| match got {
        Err(Error::Refused(why)) => why,
        other => panic!("{other:?}"),
    };
    assert_eq!(no(s.ask(ask(late), at(31))), Refusal::UndoneBefore);
    // A matter's question comes with the matter.
    let again = ask(About::Matter(managers::MatterNo::new(m.get() + 1).unwrap()));
    assert_eq!(no(s.ask(again, at(31))), Refusal::NotItsMatter);
}
