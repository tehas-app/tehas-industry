//! What a manager wants, and a person's one answer to it.

use std::sync::Barrier;

use managers::{Action, By, Did, Event, Holds, Matter, MatterState, Now, Press, Refusal, holds};
use managers_store::{Error, Opened, Store};
use rusqlite::Connection;

use crate::support::{
    File, at, in_order, lets, login, on_order, on_ticket, press, proposal, proposed, read,
    read_record, rights, ticket, why, wish,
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
        let read = read(&s, q, who);
        assert_eq!(refused(s.answer(q, read, &press, at(20))), want);
    }
    assert_eq!(state(&s, m), MatterState::Proposed);
    assert!(!ended(&s, q) && s.records().unwrap().is_empty());
}

/// It says the same of a question that waits, of one that ended and of one
/// that was never asked.
#[test]
fn a_question_that_may_not_be_read_is_not_there() {
    let file = File::new();
    let mut s = file.open();
    let (m, waits) = proposed(&mut s, 1);
    let (_, over) = proposed(&mut s, 2);
    let r = press(&mut s, over, 2, 1).unwrap();
    let never = QuestionNo::new(99).unwrap();
    let now = Now::Read(on_ticket(1, "Words."));
    let (rights, none) = (rights(), Default::default());
    for q in [waits, over, never] {
        // Nothing was read, or it was another question, or another person.
        for of in [None, Some((waits, "bob")), Some((over, "bob"))] {
            for (rights, choice) in [(&rights, 1), (&none, 1), (&rights, 9)] {
                let press = Press {
                    who: &login("alice"),
                    rights,
                    choice,
                    now: &now,
                };
                let read = of.and_then(|(q, who)| read(&s, q, who));
                assert_eq!(read.is_some(), of.is_some());
                let got = s.answer(q, read, &press, at(20));
                assert!(matches!(got, Err(Error::Unknown("question"))), "{got:?}");
            }
        }
    }
    // What was read of the one says nothing of the other.
    let press = Press {
        who: &login("alice"),
        rights: &rights,
        choice: 1,
        now: &now,
    };
    let of_other = read(&s, over, "alice");
    let got = s.answer(waits, of_other, &press, at(20));
    assert!(matches!(got, Err(Error::Unknown("question"))), "{got:?}");
    assert_eq!(state(&s, m), MatterState::Proposed);
    assert!(!ended(&s, waits));
    assert_eq!(s.records().unwrap().last().map(|r| r.no), Some(r));
    // Who may read it hears that it ended.
    let own = read(&s, over, "alice");
    assert_eq!(refused(s.answer(over, own, &press, at(20))), Refusal::Ended);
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
    let (m, _) = proposed(&mut s, 2);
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
    let on = |n| on_ticket(n, "Words.");
    for (mode, on, decides, proposes) in [
        ("off", on(1), false, false),
        ("propose", on(1), false, true),
        ("decide", on(2), true, true),
        ("decide", elsewhere, false, false),
        ("decide", on_order(), false, false),
    ] {
        let c = lets(&[("answer-fact", mode)]);
        let now = Now::Read(on.clone());
        let m = wish(Action::AnswerFact, on);
        let allowed = |ok: bool, no: Option<Error>| match no {
            None => assert!(ok),
            Some(Error::NotAllowed(line)) => {
                assert!(!ok);
                assert_eq!(line, "factories.web.manager.answer-fact");
            }
            Some(other) => panic!("{other}"),
        };
        allowed(decides, s.decide(m.clone(), &c, &now, at(1)).err());
        allowed(proposes, s.propose(m, proposal(), &c, &now, at(1)).err());
    }
    let [r] = &s.records().unwrap()[..] else {
        panic!("one decision");
    };
    assert_eq!(holds(r, &[], &Now::Read(on(2))), Holds::Yes);
}

#[test]
fn a_bad_question_leaves_no_matter() {
    let file = File::new();
    let mut s = file.open();
    let mut bad = proposal();
    bad.agrees = 3;
    let m = wish(Action::AcceptRequest, on_ticket(1, "Words."));
    let got = s.propose(m, bad, &lets(&[]), &Now::NotRead, at(1));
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

/// What is there for a wish about a ticket, asked for both ways.
fn both(s: &mut Store, on: &Subject, now: &Now) -> [Opened; 2] {
    let c = lets(&[("answer-fact", "decide")]);
    let m = wish(Action::AnswerFact, on.clone());
    let before = (s.records().unwrap().len(), s.questions().unwrap().len());
    let got = [
        s.propose(m.clone(), proposal(), &c, now, at(40)).unwrap(),
        s.decide(m, &c, now, at(40)).unwrap(),
    ];
    let after = (s.records().unwrap().len(), s.questions().unwrap().len());
    assert_eq!(before, after, "it writes nothing");
    got
}

#[test]
fn the_same_matter_is_opened_once() {
    let file = File::new();
    let mut s = file.open();
    let c = lets(&[("answer-fact", "decide")]);
    let on = on_ticket(1, "Words.");
    let now = Now::Read(on.clone());
    let m = wish(Action::AnswerFact, on.clone());
    // One that is open.
    let first = s.propose(m.clone(), proposal(), &c, &now, at(1)).unwrap();
    assert!(first.new);
    let there = Opened {
        new: false,
        ..first
    };
    assert_eq!(both(&mut s, &on, &now), [there; 2]);
    // Then the yes, which holds, also after a restart.
    let q = s.matter(first.matter).unwrap().unwrap().question.unwrap();
    let yes = press(&mut s, q, 1, 1).unwrap();
    let there = Opened {
        state: MatterState::Decided(yes),
        ..there
    };
    drop(s);
    let mut s = file.open();
    assert_eq!(both(&mut s, &on, &now), [there; 2]);
    // One that could not be read is no reason to do it again.
    assert_eq!(both(&mut s, &on, &Now::NotRead), [there; 2]);
    // Another ticket, other words and another action are not the same.
    for m in [
        wish(Action::AnswerFact, on_ticket(2, "Words.")),
        wish(Action::AnswerFact, on_ticket(1, "Others.")),
        wish(Action::AcceptRequest, on),
    ] {
        let now = Now::Read(m.on.clone());
        assert!(s.propose(m, proposal(), &c, &now, at(50)).unwrap().new);
    }
}

#[test]
fn what_ended_may_be_opened_again() {
    let file = File::new();
    let mut s = file.open();
    // Refused.
    let (_, q) = proposed(&mut s, 1);
    press(&mut s, q, 1, 0).unwrap();
    let (m, _) = proposed(&mut s, 1);
    // Stale, then taken back.
    let other = Event::Read(Now::Read(on_ticket(1, "Others.")));
    s.end(m, &other, at(30)).unwrap();
    let (m, _) = proposed(&mut s, 1);
    s.end(m, &Event::TakenBack, at(31)).unwrap();
    // Undone.
    let (_, q) = proposed(&mut s, 1);
    let yes = press(&mut s, q, 1, 1).unwrap();
    let alice = By::Person(login("alice"));
    let now = Now::Read(on_ticket(1, "Words."));
    let read = read_record(&s, yes, "alice");
    s.undo(yes, (&alice, &rights()), read, &now, &why(), at(32))
        .unwrap();
    proposed(&mut s, 1);
}

/// A move that somebody took back by hand holds no more.
#[test]
fn a_decision_that_holds_no_more_may_be_made_again() {
    let file = File::new();
    let mut s = file.open();
    let c = lets(&[("order-factory", "decide")]);
    let mut decide = |loose: &[u64]| {
        let m = wish(Action::OrderFactory, on_order());
        s.decide(m, &c, &in_order(loose), at(1)).unwrap().new
    };
    assert!(decide(&[1, 2, 3]));
    assert!(!decide(&[3, 1, 2]));
    assert!(decide(&[1, 2, 3]));
}

#[test]
fn two_wishes_at_once_open_one_matter() {
    let file = File::new();
    let s = file.open();
    let c = lets(&[("answer-fact", "decide")]);
    for n in 1..=10 {
        let start = Barrier::new(2);
        let one = || {
            let mut s = file.open();
            let on = on_ticket(n, "Words.");
            let now = Now::Read(on.clone());
            start.wait();
            s.decide(wish(Action::AnswerFact, on), &c, &now, at(1))
                .unwrap()
        };
        let (a, b) = std::thread::scope(|t| {
            let (a, b) = (t.spawn(one), t.spawn(one));
            (a.join().unwrap(), b.join().unwrap())
        });
        assert_eq!((a.matter, a.state), (b.matter, b.state));
        assert!(a.new != b.new);
        assert_eq!(s.records().unwrap().len(), n as usize);
    }
}
