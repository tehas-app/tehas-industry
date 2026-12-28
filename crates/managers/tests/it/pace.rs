//! Silence, waking, tokens, rounds and the figures.

use managers::{
    About, Action, Audience, By, Day, Did, Figures, Manager, Question, QuestionNo, REQUEST_WAIT,
    ROUNDS, Record, Round, Sign, Spent, figures, may_call, overdue, round, sign, wakes,
};
use messages::Id;
use tehas_ports::{At, Sha256};

use crate::support::{factory, no, on_ticket, person, project, record};

const DAY: i64 = 24 * 60 * 60;

fn at(secs: i64) -> At {
    At::new(secs)
}

#[test]
fn one_missed_pass_is_alive() {
    for now in [1000, 1100, 1199, 1200] {
        assert_eq!(sign(Some(at(1000)), at(0), 100, at(now)), Sign::Alive);
    }
}

#[test]
fn two_are_silent() {
    for now in [1201, 5000] {
        assert_eq!(sign(Some(at(1000)), at(0), 100, at(now)), Sign::Silent);
    }
}

#[test]
fn a_new_seat_is_not_silent_at_once() {
    assert_eq!(sign(None, at(5000), 100, at(5200)), Sign::Alive);
    assert_eq!(sign(None, at(5000), 100, at(5201)), Sign::Silent);
    // Nor one that was off for a while.
    assert_eq!(sign(Some(at(10)), at(5000), 100, at(5001)), Sign::Alive);
}

#[test]
fn a_request_is_overdue_after_its_wait() {
    let after = |secs| overdue(at(7), None, at(7 + secs));
    assert_eq!(REQUEST_WAIT, 4 * 3600);
    assert!(!after(REQUEST_WAIT - 1));
    assert!(after(REQUEST_WAIT));
    assert!(!overdue(at(7), Some(at(8)), at(DAY)));
}

/// The clock was set back: a time after now says nothing of how fresh it is.
#[test]
fn a_time_after_now_is_not_fresh() {
    let late = Some(at(1_000_000));
    assert_eq!(sign(late, at(0), 100, at(2_000)), Sign::Silent);
    assert_eq!(sign(late, at(1_900), 100, at(2_000)), Sign::Alive);
    assert_eq!(sign(late, at(3_000), 100, at(2_000)), Sign::Silent);
    assert_eq!(sign(None, at(3_000), 100, at(2_000)), Sign::Silent);
    assert_eq!(sign(Some(at(2_000)), at(0), 100, at(2_000)), Sign::Alive);
    assert!(overdue(at(1_000_000), None, at(2_000)));
    assert!(!overdue(at(2_000), None, at(2_000)));
}

#[test]
fn the_same_reading_wakes_nobody() {
    let sum = |c: &str| Sha256::new(c.repeat(64)).unwrap();
    assert!(!wakes(Some(&sum("a")), &sum("a")));
    assert!(wakes(Some(&sum("a")), &sum("b")));
    assert!(wakes(None, &sum("a")));
}

#[test]
fn unknown_spending_calls_nothing() {
    for limit in [0, 1, u64::MAX] {
        assert!(!may_call(Spent::Unknown, limit));
        assert!(!may_call(Spent::Known(limit), limit));
    }
    assert!(may_call(Spent::Known(0), 1));
    assert!(may_call(Spent::Known(99), 100));
    assert!(!may_call(Spent::Known(101), 100));
}

#[test]
fn the_fourth_round_is_a_persons() {
    assert_eq!(ROUNDS, 3);
    for had in 0..3 {
        assert_eq!(round(had), Round::Again);
    }
    for had in [3, 4, u8::MAX] {
        assert_eq!(round(had), Round::AskPerson);
    }
}

fn question(from: Option<Manager>, asked: i64, ended: Option<i64>) -> Question {
    Question {
        no: QuestionNo::new(1).unwrap(),
        about: About::Overdue(Id(1)),
        to: Audience::Factory(factory("web")),
        from,
        ask: String::new(),
        choices: Vec::new(),
        recommend: 0,
        agrees: None,
        reason: String::new(),
        blocks: Default::default(),
        asked: at(asked),
        shown: None,
        ended: ended.map(at),
    }
}

#[test]
fn the_figures_are_one_managers_of_one_day() {
    let on = || on_ticket("A title", "Words.");
    let did = |n, by| record(n, by, Did::Action(Action::AnswerFact), on());
    let undo = |n, secs, by, of| Record {
        at: at(secs),
        ..record(n, by, Did::Undo(no(of)), on())
    };
    let web = By::Manager(project("web"));
    let records = [
        did(1, web.clone()),
        did(2, person("alice")),
        did(3, web.clone()),
        did(4, web.clone()),
        did(5, By::Manager(project("port"))),
        did(6, web.clone()),
        undo(11, DAY, person("alice"), 1),
        // What a person had agreed to counts too.
        undo(12, 2 * DAY - 1, person("alice"), 2),
        // The manager's own, another day's, another manager's, and an app's.
        undo(13, DAY, web, 3),
        undo(14, 2 * DAY, person("alice"), 4),
        undo(15, DAY, person("alice"), 5),
        undo(16, DAY, person("helper[bot]"), 6),
    ];
    let of = Some(project("web"));
    let questions = [
        question(of.clone(), DAY - 50, Some(DAY + 10)),
        question(of.clone(), DAY, Some(DAY + 20)),
        question(of.clone(), DAY + 5, None),
        question(of, DAY - 900, Some(2 * DAY)),
        question(Some(project("port")), DAY, Some(DAY + 500)),
        question(None, DAY, Some(DAY + 500)),
    ];
    let day = Day::of(at(DAY + 77));
    let got = |spent| figures(&project("web"), day, &records, &questions, spent);
    let want = Figures {
        tokens: Some(12),
        asked: 2,
        reversed: 2,
        waited: Some(60),
    };
    assert_eq!(got(Spent::Known(12)), want);
    assert_eq!(got(Spent::Unknown).tokens, None);
    let none = figures(
        &Manager::Program,
        day,
        &records,
        &questions,
        Spent::Known(0),
    );
    assert_eq!((none.asked, none.reversed, none.waited), (0, 0, None));
}
