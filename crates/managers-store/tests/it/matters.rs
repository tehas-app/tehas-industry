//! What a manager wants, and a person's one answer to it.

use std::sync::Barrier;

use managers::{Action, By, Did, Event, Holds, Matter, MatterState, Now, Press, Refusal, holds};
use managers_store::{Error, Store};
use rusqlite::Connection;

use crate::support::{
    File, at, lets, login, on_order, on_ticket, press, proposal, proposed, rights, ticket, wish,
};
use managers::{MatterNo, QuestionNo, RecordNo, Subject};

fn state(s: &Store, m: MatterNo) -> MatterState {
    let m: Matter = s.matter(m).unwrap().unwrap();
    m.state
}

fn ended(s: &Store, q: QuestionNo) -> bool {
    s.question(q).unwrap().unwrap().ended.is_some()
}

fn refused<T: std::fmt::Debug>(got: Result<T, Error>) -> Refusal {
    match got {
        Err(Error::Refused(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn each_choice_ends_the_matter_its_way() {
    let file = File::new();
    let mut s = file.open();
    for choice in 0..3 {
        let n = choice as u64 + 1;
        let (m, q) = proposed(&mut s, n);
        let no = press(&mut s, q, n, choice).unwrap();
        let r = s.record(no).unwrap().unwrap();
        let yes = holds(&r, &[], &Now::Read(on_ticket(n, "Words."))) == Holds::Yes;
        assert_eq!(yes, choice == 1);
        let want = if yes {
            MatterState::Decided(no)
        } else {
            MatterState::Refused(no)
        };
        assert_eq!(state(&s, m), want);
        assert!(ended(&s, q));
    }
    assert_eq!(s.records().unwrap().len(), 3);
}

/// What refuses in the rules leaves nothing in the file.
#[test]
fn a_press_that_does_not_count_writes_nothing() {
    let file = File::new();
    let mut s = file.open();
    let (m, q) = proposed(&mut s, 1);
    let (same, other) = (on_ticket(1, "Words."), on_ticket(1, "Others."));
    for (who, rights, now, want) in [
        ("alice", rights(), Now::Read(other), Refusal::Changed),
        ("alice", rights(), Now::NotRead, Refusal::Changed),
        (
            "alice",
            Default::default(),
            Now::Read(same.clone()),
            Refusal::MayNotAnswer,
        ),
        (
            "helper[bot]",
            rights(),
            Now::Read(same),
            Refusal::MayNotAnswer,
        ),
    ] {
        let press = Press {
            who: &login(who),
            rights: &rights,
            choice: 1,
            now: &now,
        };
        assert_eq!(refused(s.answer(q, &press, at(20))), want);
    }
    assert_eq!(state(&s, m), MatterState::Proposed);
    assert!(!ended(&s, q) && s.records().unwrap().is_empty());
}

#[test]
fn a_matter_that_ended_takes_no_answer() {
    let file = File::new();
    let mut s = file.open();
    let other = Event::Read(Now::Read(on_ticket(1, "Others.")));
    for (event, want) in [
        (other, MatterState::Stale),
        (Event::Read(Now::Gone), MatterState::Withdrawn),
        (Event::TakenBack, MatterState::Withdrawn),
    ] {
        let (m, q) = proposed(&mut s, 1);
        let unread = Event::Read(Now::NotRead);
        assert_eq!(s.end(m, &unread, at(15)).unwrap(), MatterState::Proposed);
        assert!(!ended(&s, q));
        assert_eq!(s.end(m, &event, at(15)).unwrap(), want);
        assert!(ended(&s, q));
        assert_eq!(refused(press(&mut s, q, 1, 1)), Refusal::Ended);
        // Nothing leads on from there.
        assert_eq!(s.end(m, &Event::TakenBack, at(16)).unwrap(), want);
    }
    assert!(s.records().unwrap().is_empty());
}

/// An answer comes with a press and no other way.
#[test]
fn a_record_does_not_end_a_matter_by_itself() {
    let file = File::new();
    let mut s = file.open();
    let (_, q) = proposed(&mut s, 1);
    let yes = press(&mut s, q, 1, 1).unwrap();
    let yes = s.record(yes).unwrap().unwrap();
    let (m, _) = proposed(&mut s, 1);
    let got = s.end(m, &Event::Recorded(yes), at(30));
    assert_eq!(refused(got), Refusal::NotItsMatter);
    assert_eq!(state(&s, m), MatterState::Proposed);
}

#[test]
fn a_manager_decides_only_what_the_charter_lets_it() {
    let file = File::new();
    let mut s = file.open();
    let mut elsewhere = on_ticket(1, "Words.");
    if let Subject::Ticket { ticket: t, .. } = &mut elsewhere {
        *t = ticket("port", 1);
    }
    let on = || on_ticket(1, "Words.");
    for (mode, on, decides, proposes) in [
        ("off", on(), false, false),
        ("propose", on(), false, true),
        ("decide", on(), true, true),
        ("decide", elsewhere, false, false),
        ("decide", on_order(), false, false),
    ] {
        let c = lets(&[("answer-fact", mode)]);
        let m = wish(Action::AnswerFact, on);
        let allowed = |ok: bool, no: Option<Error>| match no {
            None => assert!(ok),
            Some(Error::NotAllowed(line)) => {
                assert!(!ok);
                assert_eq!(line, "factories.web.manager.answer-fact");
            }
            Some(other) => panic!("{other}"),
        };
        allowed(decides, s.decide(m.clone(), &c, at(1)).err());
        allowed(proposes, s.propose(m, proposal(), &c, at(1)).err());
    }
    let [r] = &s.records().unwrap()[..] else {
        panic!("one decision");
    };
    assert_eq!(holds(r, &[], &Now::Read(on())), Holds::Yes);
}

#[test]
fn a_bad_question_leaves_no_matter() {
    let file = File::new();
    let mut s = file.open();
    let mut bad = proposal();
    bad.agrees = 3;
    let m = wish(Action::AcceptRequest, on_ticket(1, "Words."));
    let got = s.propose(m, bad, &lets(&[]), at(1));
    assert_eq!(refused(got), Refusal::BadAgreement);
    assert_eq!(s.matter(MatterNo::new(1).unwrap()).unwrap(), None);
}

/// Two people, each with a connection of their own, at the same moment.
#[test]
fn two_presses_make_one_record() {
    let file = File::new();
    let mut s = file.open();
    for n in 1..=10 {
        let (m, q) = proposed(&mut s, n);
        let start = Barrier::new(2);
        let one = |choice| {
            let mut s = file.open();
            start.wait();
            press(&mut s, q, n, choice)
        };
        let (yes, not) = std::thread::scope(|t| {
            let (a, b) = (t.spawn(|| one(1)), t.spawn(|| one(0)));
            (a.join().unwrap(), b.join().unwrap())
        });
        let (won, lost): (RecordNo, _) = match (yes, not) {
            (Ok(no), lost) | (lost, Ok(no)) => (no, lost),
            both => panic!("{both:?}"),
        };
        assert_eq!(refused(lost), Refusal::Ended);
        let records = s.records().unwrap();
        assert_eq!(records.len(), n as usize);
        let want = match records.last().unwrap().did {
            Did::Action(_) => MatterState::Decided(won),
            _ => MatterState::Refused(won),
        };
        assert_eq!(state(&s, m), want);
        assert_eq!(records.last().unwrap().by, By::Person(login("alice")));
    }
}

/// The last of an answer's writes fails: its record goes too.
#[test]
fn a_failure_leaves_all_or_nothing() {
    let file = File::new();
    let mut s = file.open();
    let (m, q) = proposed(&mut s, 1);
    let db = Connection::open(file.path()).unwrap();
    let fault = "CREATE TRIGGER fault BEFORE UPDATE OF ended ON manager_questions
                 BEGIN SELECT RAISE(ABORT, 'a fault'); END";
    db.execute_batch(fault).unwrap();
    assert!(matches!(press(&mut s, q, 1, 1), Err(Error::Sql(_))));
    assert!(s.records().unwrap().is_empty());
    assert_eq!(state(&s, m), MatterState::Proposed);
    db.execute_batch("DROP TRIGGER fault").unwrap();
    assert!(press(&mut s, q, 1, 1).is_ok());
}
