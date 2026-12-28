//! The same message again, and a second request.

use messages::{Again, DoneWhen, Id, Key, Put, Refusal, Seen, Sender, State, again};
use tehas_ports::CommitId;

use crate::support::{answer, factory, keyed, note, person, request, senders, ticket};

fn seen(id: u64, put: &Put, state: Option<State>) -> Seen {
    Seen {
        id: Id(id),
        put: put.clone(),
        state,
    }
}

/// A state of each sort that is still open, and None for one not filed yet.
fn open() -> Vec<Option<State>> {
    vec![
        None,
        Some(State::Sent),
        Some(State::WaitingApproval),
        Some(State::Building),
        Some(State::InReview),
        Some(State::Merged(CommitId::new("abcdef1").unwrap())),
        Some(State::Unreachable),
    ]
}

#[test]
fn the_same_key_gives_the_first_id() {
    let first = keyed(note(Sender::Operator, "web", "the disk is at 99%"), "k1");
    assert_eq!(again(&first, &[seen(7, &first, None)]), Again::Same(Id(7)));
    // A request too, open or not: it is the same one, and no second.
    let asks = keyed(request(person(), &ticket("web", 1), "port"), "k1");
    for state in open().into_iter().chain([Some(State::Declined)]) {
        assert_eq!(again(&asks, &[seen(8, &asks, state)]), Again::Same(Id(8)));
    }
}

#[test]
fn another_text_under_a_key_is_refused() {
    let first = keyed(note(Sender::Operator, "web", "the disk is at 99%"), "k1");
    let before = [seen(7, &first, None)];
    for other in [
        keyed(note(Sender::Operator, "web", "the disk is at 98%"), "k1"),
        keyed(note(Sender::Operator, "port", "the disk is at 99%"), "k1"),
        keyed(answer(Sender::Operator, &ticket("web", 1)), "k1"),
    ] {
        assert_eq!(again(&other, &before), Again::Refused(Refusal::KeyTaken));
    }
}

#[test]
fn a_key_is_its_senders_own() {
    let first = keyed(note(Sender::Operator, "web", "the disk is at 99%"), "k1");
    let before = [seen(7, &first, None)];
    let other = keyed(note(Sender::Industry, "web", "another text"), "k1");
    assert_eq!(again(&other, &before), Again::New);
    let unkeyed = note(Sender::Operator, "web", "the disk is at 99%");
    assert_eq!(again(&unkeyed, &before), Again::New);
    assert_eq!(again(&first, &[seen(7, &unkeyed, None)]), Again::New);
}

#[test]
fn a_key_is_short_and_plain() {
    for good in ["a", "4f1c-2.b:_", &"k".repeat(128)] {
        assert_eq!(Key::new(good).unwrap().as_str(), good);
    }
    for bad in ["", "a b", "a/b", "\u{e4}", "a\n", &"k".repeat(129)] {
        assert!(Key::new(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn a_second_open_request_is_refused() {
    let asking = ticket("web", 1);
    for by in senders() {
        for state in open() {
            let first = request(Sender::Millwright(factory("web")), &asking, "port");
            let new = request(by.clone(), &asking, "port");
            assert_eq!(
                again(&new, &[seen(7, &first, state.clone())]),
                Again::Refused(Refusal::StillOpen(Id(7))),
                "{by:?} {state:?}"
            );
        }
    }
}

#[test]
fn a_request_to_another_factory_or_of_another_ticket_is_new() {
    let mw = Sender::Millwright(factory("web"));
    let first = request(mw.clone(), &ticket("web", 1), "port");
    let before = [seen(7, &first, Some(State::Building))];
    for new in [
        request(mw.clone(), &ticket("web", 1), "kit"),
        request(mw.clone(), &ticket("web", 2), "port"),
        note(mw.clone(), "port", "a flag for the port"),
    ] {
        assert_eq!(again(&new, &before), Again::New);
    }
    // A note about the ticket is no request of it.
    let mut about = note(mw.clone(), "port", "see this");
    about.about = Some(ticket("web", 1));
    assert_eq!(again(&first, &[seen(7, &about, None)]), Again::New);
}

#[test]
fn after_a_no_only_a_person_asks_again() {
    let asking = ticket("web", 1);
    let first = request(Sender::Millwright(factory("web")), &asking, "port");
    let before = [seen(7, &first, Some(State::Declined))];
    for by in senders() {
        let want = if by == person() {
            Again::New
        } else {
            Again::Refused(Refusal::SaidNo(Id(7)))
        };
        assert_eq!(
            again(&request(by.clone(), &asking, "port"), &before),
            want,
            "{by:?}"
        );
    }
}

#[test]
fn a_no_that_a_person_got_past_is_over() {
    let asking = ticket("web", 1);
    let mw = Sender::Millwright(factory("web"));
    let no = seen(
        7,
        &request(mw.clone(), &asking, "port"),
        Some(State::Declined),
    );
    let later = seen(
        8,
        &request(person(), &asking, "port"),
        Some(State::Answered { room: None }),
    );
    let new = request(mw, &asking, "port");
    assert_eq!(again(&new, &[no.clone(), later.clone()]), Again::New);
    assert_eq!(
        again(&new, &[later, no]),
        Again::Refused(Refusal::SaidNo(Id(7)))
    );
}

#[test]
fn a_request_with_no_ticket_is_refused() {
    let mut new = request(person(), &ticket("web", 1), "port");
    new.about = None;
    assert_eq!(again(&new, &[]), Again::Refused(Refusal::NoTicket));
}

#[test]
fn done_when_is_part_of_what_a_request_says() {
    let first = keyed(request(person(), &ticket("web", 1), "port"), "k1");
    let mut other = first.clone();
    if let messages::Body::Request { done, .. } = &mut other.body {
        *done = DoneWhen::Merged;
    }
    assert_eq!(
        again(&other, &[seen(7, &first, None)]),
        Again::Refused(Refusal::KeyTaken)
    );
}
