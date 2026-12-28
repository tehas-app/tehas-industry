//! A request as it moves on, and the comments that tell it.

use messages::{Asked, State, Step, Stop, UNCLEAR, Unclear, Write};
use messages_store::{Errand, Error, Notice, Store};
use rusqlite::Connection;

use crate::support::{
    File, START, comment, filed, go, landed, lock, make, open, project, the_request, us, writing,
};

fn errands(s: &Store) -> Vec<Errand> {
    let all = s.writes().unwrap().read;
    all.into_iter().map(|w| w.errand).collect()
}

#[test]
fn a_step_and_its_comment_are_one() {
    let file = File::new();
    let mut s = file.open();
    let one = filed(&mut s, 1, 5);
    // The comment cannot be kept, so the step is not either.
    let db = Connection::open(file.path()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_comment BEFORE INSERT ON message_writes
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;",
    )
    .unwrap();
    let read = landed(&one, 100);
    let step = messages::step(&one, &read).unwrap();
    assert!(s.moved(&one, &step, &read).is_err());
    assert_eq!(the_request(&s, one.id), one);
    assert_eq!(errands(&s), []);
    db.execute_batch("DROP TRIGGER no_comment").unwrap();
    let (_, done) = go(&mut s, &one, &read);
    assert_eq!(the_request(&s, one.id), done);
    assert_eq!(errands(&s), [Errand::Came(done.state)]);
}

#[test]
fn a_request_done_again_has_a_new_comment() {
    let file = File::new();
    let mut s = file.open();
    let one = filed(&mut s, 1, 5);
    let (_, done) = go(&mut s, &one, &landed(&one, 100));
    let first = writing(&s, one.id, &Errand::Came(done.state.clone()));
    make(&mut s, &first, comment(1));
    let (_, again) = go(&mut s, &done, &open(&done, 200));
    assert_eq!(again.state, State::Sent);
    let (_, twice) = go(&mut s, &again, &landed(&again, 200));
    assert_eq!(twice.state, done.state);
    let second = writing(&s, one.id, &Errand::Came(twice.state));
    assert_ne!((second.no, second.token), (first.no, first.token));
}

#[test]
fn a_step_from_an_old_reading_changes_nothing() {
    let file = File::new();
    let (mut a, mut b) = (file.open(), file.open());
    let one = filed(&mut a, 1, 5);
    let read = landed(&one, 100);
    let step = messages::step(&one, &read).unwrap();
    a.moved(&one, &step, &read).unwrap();
    let got = b.moved(&one, &step, &read);
    assert!(matches!(got, Err(Error::Changed)));
    assert_eq!(errands(&b).len(), 1);
}

#[test]
fn each_step_has_the_comment_that_tells_it_or_none() {
    let file = File::new();
    let mut s = file.open();
    let one = filed(&mut s, 1, 5);
    let mut read = open(&one, 100);
    if let Some(Asked::Issue(issue)) = &mut read.asked {
        issue.running = Some(true);
    }
    let (step, building) = go(&mut s, &one, &read);
    assert_eq!(step, Step::To(State::Building));
    assert_eq!(errands(&s), []);
    // The asking ticket closed: that is told on the filed issue.
    read.waits = Some(false);
    let (_, over) = go(&mut s, &building, &read);
    assert_eq!(over.state, State::Withdrawn);
    assert_eq!(errands(&s), [Errand::NotNeeded]);
}

#[test]
fn a_hold_that_was_not_sent_ends_with_the_request() {
    let file = File::new();
    let mut s = file.open();
    let one = filed(&mut s, 1, 5);
    assert!(s.hold(one.id).unwrap());
    assert!(!s.hold(one.id).unwrap());
    assert_eq!(errands(&s), [Errand::Hold]);
    let (_, done) = go(&mut s, &one, &landed(&one, 100));
    assert_eq!(errands(&s), [Errand::Came(done.state)]);
    assert!(!s.hold(one.id).unwrap());
}

/// A request that nobody can decide: counted over restarts, and told once.
#[test]
fn what_a_person_is_to_be_told_is_kept_with_the_step() {
    let file = File::new();
    let mut one = filed(&mut file.open(), 1, 5);
    let mut read = open(&one, 100);
    read.asked = None;
    read.unclear = Some(Unclear::IssueNotShown);
    for n in 1..=UNCLEAR {
        let mut s = file.open();
        assert_eq!(s.notices().unwrap().read, [], "{n}");
        (_, one) = go(&mut s, &one, &read);
    }
    let s = file.open();
    let told = s.notices().unwrap().read;
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].what, Notice::Unclear(Unclear::IssueNotShown));
    assert_eq!(messages::step(&the_request(&s, one.id), &read), None);
    assert_eq!(errands(&s), []);
}

/// The site took no hold on that ticket, or its answers were lost and it may
/// stand. A person was told, and may have released it: no second one comes,
/// at this step or at the next.
#[test]
fn a_hold_that_stopped_is_not_asked_for_again() {
    for why in [Stop::Refused, Stop::NeedsPerson, Stop::NotSent] {
        let file = File::new();
        let mut s = file.open();
        let one = filed(&mut s, 1, 5);
        assert!(s.hold(one.id).unwrap());
        let w = writing(&s, one.id, &Errand::Hold);
        {
            let held = lock(&s);
            let begun = s
                .begin(&held, &w, START, &us(), &project("acme/port"))
                .unwrap();
            s.save(&held, &begun, &Write::Stopped(why), false, 60)
                .unwrap();
        }
        assert!(!s.hold(one.id).unwrap(), "{why:?}");
        let mut read = open(&one, 100);
        if let Some(Asked::Issue(issue)) = &mut read.asked {
            issue.running = Some(true);
        }
        go(&mut s, &one, &read);
        assert!(!s.hold(one.id).unwrap(), "{why:?}");
        assert_eq!(errands(&s), []);
    }
}
