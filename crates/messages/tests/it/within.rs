//! The limits: at each one, and one above it.

use messages::{
    Counts, Limit, NOTES_AN_HOUR, NOTES_WAITING, Put, Refusal, RequestLimits, Seconds, Sender,
    within,
};

use crate::support::{answer, factory, note, person, request, ticket};

const NOW: Seconds = 1_800_000_000;
const HOUR: Seconds = 3_600;
const DAY: Seconds = 86_400;
/// Numbers of the test's own.
const LIMITS: RequestLimits = RequestLimits { open: 2, a_day: 4 };

fn millwright() -> Sender {
    Sender::Millwright(factory("web"))
}

fn a_note() -> Put {
    note(millwright(), "port", "the disk is at 99%")
}

fn a_request() -> Put {
    request(millwright(), &ticket("web", 1), "port")
}

fn too_many(limit: Limit, again: Option<Seconds>) -> Result<(), Refusal> {
    Err(Refusal::TooMany { limit, again })
}

/// `n` times, a second apart, the oldest first: the first is `ago` seconds
/// before now.
fn times(n: usize, ago: Seconds) -> Vec<Seconds> {
    (0..n as Seconds).map(|i| NOW - ago + i).collect()
}

#[test]
fn nothing_put_before_is_within_every_limit() {
    for m in [
        a_note(),
        a_request(),
        answer(millwright(), &ticket("web", 1)),
    ] {
        assert_eq!(within(&Counts::default(), &LIMITS, &m, NOW), Ok(()));
    }
}

#[test]
fn a_sender_puts_ten_notes_an_hour() {
    assert_eq!(NOTES_AN_HOUR, 10);
    let at = |notes| {
        let counts = Counts {
            notes,
            ..Counts::default()
        };
        within(&counts, &LIMITS, &a_note(), NOW)
    };
    assert_eq!(at(times(9, 600)), Ok(()));
    // The first of the ten leaves the hour first.
    assert_eq!(
        at(times(10, 600)),
        too_many(Limit::NotesAnHour, Some(NOW - 600 + HOUR))
    );
    // Two more than ten: the third has to leave the hour.
    assert_eq!(
        at(times(12, 600)),
        too_many(Limit::NotesAnHour, Some(NOW - 600 + 2 + HOUR))
    );
    // In any order.
    let mut turned = times(12, 600);
    turned.reverse();
    assert_eq!(at(turned), at(times(12, 600)));
    // One an hour old counts no more, and one a second younger does.
    assert_eq!(at([vec![NOW - HOUR], times(9, 600)].concat()), Ok(()));
    assert_eq!(
        at([vec![NOW - HOUR + 1], times(9, 600)].concat()),
        too_many(Limit::NotesAnHour, Some(NOW + 1))
    );
}

#[test]
fn fifty_notes_wait_for_one_receiver() {
    assert_eq!(NOTES_WAITING, 50);
    let at = |waiting, m: &Put| {
        let counts = Counts {
            waiting,
            ..Counts::default()
        };
        within(&counts, &LIMITS, m, NOW)
    };
    assert_eq!(at(49, &a_note()), Ok(()));
    assert_eq!(at(50, &a_note()), too_many(Limit::NotesWaiting, None));
    assert_eq!(at(50, &a_request()), Ok(()));
}

#[test]
fn a_factory_has_so_many_requests_open_at_another() {
    let at = |open, m: &Put| {
        let counts = Counts {
            open,
            ..Counts::default()
        };
        within(&counts, &LIMITS, m, NOW)
    };
    assert_eq!(at(1, &a_request()), Ok(()));
    assert_eq!(at(2, &a_request()), too_many(Limit::RequestsOpen, None));
    assert_eq!(at(3, &a_request()), too_many(Limit::RequestsOpen, None));
    assert_eq!(at(2, &a_note()), Ok(()));
}

#[test]
fn a_factory_puts_so_many_requests_a_day() {
    let at = |requests, m: &Put| {
        let counts = Counts {
            requests,
            ..Counts::default()
        };
        within(&counts, &LIMITS, m, NOW)
    };
    assert_eq!(at(times(3, 7_200), &a_request()), Ok(()));
    assert_eq!(
        at(times(4, 7_200), &a_request()),
        too_many(Limit::RequestsADay, Some(NOW - 7_200 + DAY))
    );
    assert_eq!(
        at([vec![NOW - DAY], times(3, 9)].concat(), &a_request()),
        Ok(())
    );
    assert_eq!(at(times(4, 7_200), &a_note()), Ok(()));
}

#[test]
fn a_limit_of_none_takes_none() {
    let none = RequestLimits { open: 1, a_day: 0 };
    assert_eq!(
        within(&Counts::default(), &none, &a_request(), NOW),
        too_many(Limit::RequestsADay, None)
    );
}

#[test]
fn a_persons_press_and_an_answer_meet_no_limit() {
    let full = Counts {
        notes: times(99, 60),
        waiting: 99,
        open: 99,
        requests: times(99, 60),
    };
    for m in [
        note(person(), "port", "the disk is at 99%"),
        request(person(), &ticket("web", 1), "port"),
        answer(millwright(), &ticket("web", 1)),
        answer(Sender::Industry, &ticket("web", 1)),
    ] {
        assert_eq!(within(&full, &LIMITS, &m, NOW), Ok(()), "{m:?}");
    }
}

#[test]
fn the_clock_at_its_end_stops_nothing() {
    let counts = Counts {
        notes: vec![Seconds::MAX; 10],
        ..Counts::default()
    };
    for now in [Seconds::MIN, 0, Seconds::MAX] {
        assert_eq!(
            within(&counts, &LIMITS, &a_note(), now),
            too_many(Limit::NotesAnHour, Some(Seconds::MAX)),
            "{now}"
        );
    }
}
