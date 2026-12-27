//! One write to the code host, and who may make it.

use messages::{Asker, Came, Made, Start, State, Stop, Write};
use messages_store::{Errand, Error, Notice};
use tehas_ports::{AccountId, StableId};

use crate::support::{
    File, START, asker, comment, filed, go, landed, lock, number, open, placed, project, request,
    the_request, us, writing,
};

fn later() -> Start {
    Start {
        at: 5_000,
        site: Some(80_000),
    }
}

/// Both read the row, and then both try to send: the first time, and again
/// after an answer was lost.
#[test]
fn two_passes_begin_one_write() {
    let file = File::new();
    let (mut a, mut b) = (file.open(), file.open());
    let id = placed(&mut a, &request(1), 1);
    // The lock lets one alone get here. This holds without it too.
    let held = lock(&a);
    for start in [START, later()] {
        let read_a = writing(&a, id, &Errand::Issue);
        let read_b = writing(&b, id, &Errand::Issue);
        let begun = a
            .begin(&held, &read_a, start, &us(), &project("acme/port"))
            .unwrap();
        assert!(matches!(
            b.begin(&held, &read_b, start, &us(), &project("acme/port")),
            Err(Error::Changed)
        ));
        assert_eq!(writing(&b, id, &Errand::Issue), begun);
    }
    let w = writing(&a, id, &Errand::Issue).write;
    let want = Write::Begun {
        first: START,
        tries: 2,
        lost: 1,
        since: None,
    };
    assert_eq!(w, want);
}

#[test]
fn an_answer_is_kept_for_its_own_call_alone() {
    let file = File::new();
    let mut s = file.open();
    let id = placed(&mut s, &request(1), 1);
    let held = lock(&s);
    let w = writing(&s, id, &Errand::Issue);
    let first = s
        .begin(&held, &w, START, &us(), &project("acme/port"))
        .unwrap();
    let second = s
        .begin(&held, &first, later(), &us(), &project("acme/port"))
        .unwrap();
    let not_sent = first.write.after(1, &Came::NotSent, 60).unwrap();
    let got = s.save(&held, &first, &not_sent, false, 60);
    assert!(matches!(got, Err(Error::Changed)));
    assert_eq!(writing(&s, id, &Errand::Issue), second);
}

#[test]
fn an_issue_that_was_made_opens_the_request() {
    let file = File::new();
    let mut s = file.open();
    let id = placed(&mut s, &request(1), 1);
    let held = lock(&s);
    let w = writing(&s, id, &Errand::Issue);
    let begun = s
        .begin(&held, &w, START, &us(), &project("acme/port"))
        .unwrap();
    let made = Write::Made(Made::Issue(number(5)));
    s.save(&held, &begun, &made, true, 60).unwrap();
    let r = the_request(&s, id);
    assert_eq!((r.issue, r.state, r.since), (number(5), State::Sent, 60));
    // By the site's clock, as every opening after it.
    assert_eq!(r.opened, 70_000);
    assert_eq!(s.writes().unwrap().read, []);
    assert_eq!(s.undecided().unwrap().read, []);
    let told: Vec<_> = s.notices().unwrap().read;
    assert_eq!(told.len(), 1);
    assert_eq!((told[0].message, told[0].what), (id, Notice::Twice(w.no)));
    // It is made once.
    assert!(s.save(&held, &begun, &made, false, 61).is_err());
}

#[test]
fn a_write_that_stopped_is_told_once() {
    let file = File::new();
    let mut s = file.open();
    let id = placed(&mut s, &request(1), 1);
    let held = lock(&s);
    let w = writing(&s, id, &Errand::Issue);
    let begun = s
        .begin(&held, &w, START, &us(), &project("acme/port"))
        .unwrap();
    let stopped = Write::Stopped(Stop::NeedsPerson);
    s.save(&held, &begun, &stopped, false, 60).unwrap();
    assert_eq!(s.writes().unwrap().read, []);
    // Also when the program was killed before it told anybody.
    drop(s);
    let mut s = file.open();
    let told = s.notices().unwrap().read;
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].what, Notice::Stopped(w.no, Stop::NeedsPerson));
    s.told(told[0].no, 70).unwrap();
    assert_eq!(s.notices().unwrap().read, []);
    // The request is still open.
    let again = s
        .put(
            &request(1),
            &crate::support::sides(),
            &Ok(()),
            &crate::support::LIMITS,
            80,
        )
        .unwrap();
    assert!(matches!(again, messages_store::Placed::Refused { .. }));
}

#[test]
fn a_lost_write_goes_on_as_the_account_that_began_it() {
    let file = File::new();
    let mut s = file.open();
    let id = placed(&mut s, &request(1), 1);
    let held = lock(&s);
    let other = AccountId::new("42");
    let w = writing(&s, id, &Errand::Issue);
    let begun = s
        .begin(&held, &w, START, &us(), &project("acme/port"))
        .unwrap();
    let got = s.begin(&held, &begun, later(), &other, &project("acme/port"));
    assert!(matches!(got, Err(Error::OtherAccount)));
    // Nothing was lost, so there is nothing to look for as the first one.
    let waits = begun.write.after(1, &Came::NotSent, 60).unwrap();
    s.save(&held, &begun, &waits, false, 60).unwrap();
    let w = writing(&s, id, &Errand::Issue);
    let begun = s
        .begin(&held, &w, later(), &other, &project("acme/port"))
        .unwrap();
    assert_eq!(begun.account, Some(other));
    assert_eq!(writing(&s, id, &Errand::Issue), begun);
}

#[test]
fn a_comment_opens_no_request() {
    let file = File::new();
    let mut s = file.open();
    let one = crate::support::filed(&mut s, 1, 5);
    assert!(s.hold(one.id).unwrap());
    let w = writing(&s, one.id, &Errand::Hold);
    crate::support::make(&mut s, &w, comment(1));
    assert_eq!(s.requests().unwrap().read, [one]);
}

/// Where a lost write went it is looked for, and nowhere else.
#[test]
fn a_lost_write_goes_on_in_its_own_project() {
    let file = File::new();
    let mut s = file.open();
    let id = placed(&mut s, &request(1), 1);
    let held = lock(&s);
    let (port, pier) = (project("acme/port"), project("acme/pier"));
    let w = writing(&s, id, &Errand::Issue);
    let begun = s.begin(&held, &w, START, &us(), &port).unwrap();
    assert_eq!(writing(&s, id, &Errand::Issue).project, Some(port.clone()));
    let got = s.begin(&held, &begun, later(), &us(), &pier);
    assert!(matches!(got, Err(Error::OtherProject)));
    // Nothing was lost: it can go anywhere, and its request is of there.
    let waits = begun.write.after(1, &Came::NotSent, 60).unwrap();
    s.save(&held, &begun, &waits, false, 60).unwrap();
    let w = writing(&s, id, &Errand::Issue);
    let begun = s.begin(&held, &w, later(), &us(), &pier).unwrap();
    let made = Write::Made(Made::Issue(number(5)));
    s.save(&held, &begun, &made, false, 61).unwrap();
    let r = the_request(&s, id);
    assert_eq!((r.item, r.asker), (pier, asker()));
}

/// The ticket that asked is the one that was read first.
#[test]
fn who_asked_is_kept_once() {
    let file = File::new();
    let mut s = file.open();
    let id = placed(&mut s, &request(1), 1);
    let other = Asker {
        item: project("acme/web"),
        seen: 99,
    };
    s.asked_by(id, &other).unwrap();
    assert_eq!(s.message(id).unwrap().unwrap().asker, Some(asker()));
}

/// Its own id is learnt from its first reading, and is no step.
#[test]
fn the_issues_own_id_is_kept() {
    let file = File::new();
    let mut s = file.open();
    let r = filed(&mut s, 1, 5);
    let id = StableId::new("i5").unwrap();
    let new = s.found(&r, &id).unwrap();
    assert_eq!(new.item.id, Some(id.clone()));
    assert_eq!(the_request(&s, r.id), new);
    assert!(matches!(s.found(&r, &id), Err(Error::Changed)));
}

/// What a comment says was overtaken: it ends, and nobody is told.
#[test]
fn a_write_that_is_past_is_over_and_not_told() {
    let file = File::new();
    let mut s = file.open();
    let r = filed(&mut s, 1, 5);
    assert!(s.hold(r.id).unwrap());
    let w = writing(&s, r.id, &Errand::Hold);
    s.save(&lock(&s), &w, &w.write.past().unwrap(), false, 70)
        .unwrap();
    assert_eq!(s.writes().unwrap().read, []);
    assert_eq!(s.notices().unwrap().read, []);
    // It was asked for once.
    assert!(!s.hold(r.id).unwrap());
}

/// Of two comments of one request only the later one may still be so.
#[test]
fn a_later_comment_overtakes_the_one_before() {
    let file = File::new();
    let mut s = file.open();
    let r = filed(&mut s, 1, 5);
    let (_, done) = go(&mut s, &r, &landed(&r, 70_000));
    let first = writing(&s, r.id, &Errand::Came(done.state.clone()));
    assert!(first.last);
    let (_, again) = go(&mut s, &done, &open(&done, 80_000));
    assert_eq!(again.state, State::Sent);
    let all = s.writes().unwrap().read;
    let last: Vec<bool> = all.iter().map(|w| w.last).collect();
    assert_eq!(last, [false, true]);
}
