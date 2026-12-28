//! A message that is put, and what is decided on it.

use messages::{FactoryName, Limit, Put, Refusal, Sender, Side, Sides, State, Step, Verdict, Why};
use messages_store::{Errand, Error, Fate, Notice, Placed, Store};

use crate::support::{
    File, START, asker, between, filed, go, keyed, landed, lock, note, person, placed, press,
    project, request, sides, the_request, ticket, to, try_put, us, writing,
};

const HOUR: i64 = 3_600;

#[test]
fn a_request_is_to_be_filed_from_the_moment_it_is_put() {
    let file = File::new();
    let mut s = file.open();
    let id = placed(&mut s, &request(1), 10);
    let w = writing(&s, id, &Errand::Issue);
    assert_eq!((w.write, w.account), (messages::Write::NEW, None));
    let m = s.message(id).unwrap().unwrap();
    assert_eq!((m.put, m.at, m.fate), (request(1), 10, Fate::Open));
    assert_eq!(m.through, [FactoryName::new("web").unwrap()]);
    // A note is no write to the code host.
    placed(&mut s, &note("the disk is at 99%"), 11);
    assert_eq!(s.writes().unwrap().read.len(), 1);
}

#[test]
fn each_write_has_a_word_of_its_own() {
    let file = File::new();
    let mut s = file.open();
    let (one, two) = (
        placed(&mut s, &request(1), 1),
        placed(&mut s, &request(2), 1),
    );
    let token = |id| writing(&s, id, &Errand::Issue).token;
    assert_ne!(token(one), token(two));
    assert!(token(one).0 > 1_000 && token(two).0 > 1_000);
}

#[test]
fn the_same_message_is_kept_once() {
    let file = File::new();
    let mut s = file.open();
    let put = keyed(request(1), "k");
    let id = placed(&mut s, &put, 1);
    assert_eq!(
        try_put(&mut s, &put, &sides(), 2).unwrap(),
        Placed::Same(id)
    );
    let refused = |why| Placed::Refused { why, tell: true };
    let other = keyed(request(2), "k");
    let got = try_put(&mut s, &other, &sides(), 2).unwrap();
    assert_eq!(got, refused(Refusal::KeyTaken));
    let got = try_put(&mut s, &request(1), &sides(), 2).unwrap();
    assert_eq!(got, refused(Refusal::StillOpen(id)));
    // Another sender's key is another key.
    let by = Sender::ProjectManager(FactoryName::new("web").unwrap());
    placed(&mut s, &Put { by, ..other }, 3);
    assert_eq!(s.undecided().unwrap().read.len(), 2);
}

#[test]
fn a_refused_request_stands_in_nobodys_way() {
    let file = File::new();
    let mut s = file.open();
    let one = placed(&mut s, &request(1), 1);
    s.decided(one, &Verdict::Refuse(Refusal::NotTaken), 9)
        .unwrap();
    let errands = |s: &Store| -> Vec<Errand> {
        let all = s.writes().unwrap().read;
        all.into_iter().map(|w| w.errand).collect()
    };
    // Each is told once on its ticket, and its issue goes no more.
    let refused = Errand::NotFiled(Some(Refusal::NotTaken));
    assert_eq!(errands(&s), std::slice::from_ref(&refused));
    let two = placed(&mut s, &request(1), 2);
    assert!(s.dropped(two, 9).unwrap());
    assert!(s.dropped(two, 9).unwrap());
    assert_eq!(errands(&s), [refused, Errand::NotFiled(None)]);
    placed(&mut s, &request(1), 3);
}

#[test]
fn a_request_goes_through_the_factories_of_the_one_it_was_filed_for() {
    let file = File::new();
    let mut s = file.open();
    let first = filed(&mut s, 1, 5);
    assert_eq!(first.through, [FactoryName::new("web").unwrap()]);
    // port's ticket 5 is that issue, and it asks kit.
    let mut on = request(1);
    on.by = Sender::Millwright(FactoryName::new("port").unwrap());
    on.about = Some(ticket("port", 5));
    on.to = to("kit");
    let id = placed(&mut s, &on, 20);
    let through = s.message(id).unwrap().unwrap().through;
    assert_eq!(
        through,
        ["web", "port"].map(|name| FactoryName::new(name).unwrap())
    );
}

#[test]
fn a_limit_counts_what_the_store_holds_and_is_told_once_an_hour() {
    let file = File::new();
    let mut s = file.open();
    let too_many = |limit, again, tell| Placed::Refused {
        why: Refusal::TooMany { limit, again },
        tell,
    };
    for n in 0..10 {
        placed(&mut s, &note(&n.to_string()), HOUR + n);
    }
    let mut more = |at| try_put(&mut s, &note("one more"), &between(&note("")), at).unwrap();
    let again = Some(2 * HOUR);
    assert_eq!(more(HOUR + 20), too_many(Limit::NotesAnHour, again, true));
    assert_eq!(more(HOUR + 30), too_many(Limit::NotesAnHour, again, false));
    assert!(matches!(more(2 * HOUR), Placed::New(_)));

    for n in 1..=3 {
        placed(&mut s, &request(n), 10 * HOUR);
    }
    let mut ask = |n, at| try_put(&mut s, &request(n), &sides(), at).unwrap();
    let got = ask(4, 10 * HOUR);
    assert_eq!(got, too_many(Limit::RequestsOpen, None, true));
    // A person's own is in no count.
    let by = person();
    let theirs = Put { by, ..request(4) };
    placed(&mut s, &theirs, 10 * HOUR);
}

#[test]
fn a_note_waits_until_it_is_delivered_and_a_request_until_it_is_over() {
    let file = File::new();
    let mut s = file.open();
    let mut last = None;
    for n in 0..50_i64 {
        // From other senders, so that only the receiver's number counts.
        let by = Sender::Millwright(FactoryName::new(&format!("web-{n}")).unwrap());
        last = Some(placed(&mut s, &Put { by, ..note("x") }, 89_000 + n));
    }
    let full = try_put(&mut s, &note("x"), &between(&note("x")), 90_000).unwrap();
    assert!(matches!(full, Placed::Refused { .. }), "{full:?}");
    s.delivered(last.unwrap(), 91_000).unwrap();
    placed(&mut s, &note("x"), 92_000);

    let one = filed(&mut s, 1, 5);
    for n in 2..=3 {
        placed(&mut s, &request(n), 10);
    }
    let full = try_put(&mut s, &request(4), &sides(), 10).unwrap();
    assert!(matches!(full, Placed::Refused { .. }), "{full:?}");
    let (step, _) = go(&mut s, &one, &landed(&one, 100));
    assert!(matches!(step, Step::To(State::Done(_))));
    placed(&mut s, &request(4), 10);
}

#[test]
fn a_verdict_is_kept_and_a_refusal_is_final() {
    let file = File::new();
    let mut s = file.open();
    let id = placed(&mut s, &request(1), 1);
    let fate = |s: &messages_store::Store| s.message(id).unwrap().unwrap().fate;
    // A side that was not read decides nothing.
    let unread = Verdict::Refuse(Refusal::SideNotRead);
    s.decided(id, &unread, 9).unwrap();
    assert_eq!(fate(&s), Fate::Open);
    let asks = Verdict::AskPerson(Why::AgentsAsk);
    s.decided(id, &asks, 9).unwrap();
    assert_eq!(fate(&s), Fate::Asks(Why::AgentsAsk));
    assert_eq!(s.undecided().unwrap().read.len(), 1);
    s.decided(id, &Verdict::Take, 9).unwrap();
    assert_eq!(s.undecided().unwrap().read, []);
    // Not sent yet, and a side turned private since.
    s.decided(id, &asks, 9).unwrap();
    assert_eq!(fate(&s), Fate::Asks(Why::AgentsAsk));
    let no = Verdict::Refuse(Refusal::NotTaken);
    s.decided(id, &no, 9).unwrap();
    s.decided(id, &no, 9).unwrap();
    assert!(matches!(
        s.decided(id, &Verdict::Take, 9),
        Err(Error::Changed)
    ));
    assert_eq!(fate(&s), Fate::Refused(Refusal::NotTaken));
}

#[test]
fn the_last_press_counts() {
    let file = File::new();
    let mut s = file.open();
    let id = placed(&mut s, &request(1), 1);
    assert_eq!(s.pressed(id).unwrap(), None);
    for text in ["one", "two"] {
        s.press(id, &press(text), &us()).unwrap();
        assert_eq!(s.pressed(id).unwrap().unwrap().press, press(text));
    }
    let nobody = messages::Id(99);
    let got = s.press(nobody, &press("x"), &us());
    assert!(matches!(got, Err(Error::Unknown(_))));
}

/// An issue that may be made is looked for, whatever became of its ticket.
#[test]
fn a_draft_is_dropped_only_before_it_is_sent() {
    let file = File::new();
    let mut s = file.open();
    let id = placed(&mut s, &request(1), 1);
    let w = writing(&s, id, &Errand::Issue);
    let held = lock(&s);
    let begun = s
        .begin(
            &held,
            &w,
            START,
            &us(),
            &crate::support::project("acme/port"),
        )
        .unwrap();
    assert!(!s.dropped(id, 9).unwrap());
    assert_eq!(writing(&s, id, &Errand::Issue), begun);
    drop(held);
    let one = filed(&mut s, 2, 6);
    assert!(!s.dropped(one.id, 9).unwrap());
    assert_eq!(the_request(&s, one.id), one);
}

/// Where a request was put stays with it. Its ticket is in that repository, or
/// it is over: a person is told, and no comment is to be written.
#[test]
fn a_request_keeps_the_sides_it_was_put_in() {
    let file = File::new();
    let mut s = file.open();
    let unknown = Sides {
        from: Side::UNKNOWN,
        to: sides().to,
    };
    let mut put = |n, of: &Sides| match try_put(&mut s, &request(n), of, 1).unwrap() {
        Placed::New(id) => id,
        other => panic!("{other:?}"),
    };
    let (one, two, three) = (put(1, &sides()), put(2, &unknown), put(3, &sides()));
    let kept = |s: &Store, of| s.message(of).unwrap().unwrap().put_in;
    assert_eq!(kept(&s, one), sides());
    assert_eq!(kept(&s, two), unknown);

    let mut other = asker();
    other.item = project("acme/pages");
    let refused = s.asked_by(one, &other);
    assert!(matches!(refused, Err(Error::OtherProject)), "{refused:?}");
    assert_eq!(s.message(one).unwrap().unwrap().asker, None);
    s.asked_by(one, &asker()).unwrap();

    assert!(s.elsewhere(one, 5).unwrap());
    assert!(s.elsewhere(one, 6).unwrap());
    assert!(s.dropped(two, 7).unwrap());
    assert!(s.dropped(three, 8).unwrap());
    for id in [one, two, three] {
        assert_eq!(s.message(id).unwrap().unwrap().fate, Fate::Dropped);
    }
    let told = s.notices().unwrap().read;
    let told: Vec<_> = told.iter().map(|n| (n.message, n.what, n.at)).collect();
    assert_eq!(
        told,
        [(one, Notice::NoTicket, 5), (two, Notice::NoTicket, 7)]
    );
    // Only the third one's ticket is known, and is told.
    let left = s.writes().unwrap().read;
    let left: Vec<_> = left.into_iter().map(|w| (w.message, w.errand)).collect();
    assert_eq!(left, [(three, Errand::NotFiled(None))]);
}
