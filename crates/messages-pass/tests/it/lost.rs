//! Answers that were lost, programs that were killed, and two at once.

use messages::{CALL, Request, SETTLE, Stop, Write};
use messages_store::Notice;
use rusqlite::Connection;
use tehas_ports::fake::{Fault, Op, TicketsOp};

use crate::support::{Industry, another, request};

/// How long a write that was begun is waited for, after it was found.
const WAIT: i64 = CALL + SETTLE;
const FILE: Op = Op::Tickets(TicketsOp::File);
const FILED_BY: Op = Op::Tickets(TicketsOp::FiledBy);

fn begun(all: &Industry) -> bool {
    matches!(all.writes()[0].write, Write::Begun { .. })
}

/// The one request is of the one issue.
fn the_one(all: &Industry) -> Request {
    let filed = all.port.filed();
    assert_eq!(filed.len(), 1);
    let requests = all.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].issue, filed[0].digest.key);
    assert!(all.notices().is_empty());
    requests[0].clone()
}

#[test]
fn a_lost_answer_is_found_and_kept() {
    for fault in [
        Fault::Server { applied: true },
        Fault::TimeoutMaybe { applied: true },
    ] {
        let mut all = Industry::new();
        all.port.faulty(|f| f.on(FILE, fault).times(1));
        all.put(&request(1));
        all.pass();
        assert!(begun(&all));
        all.pass();
        the_one(&all);
        assert_eq!(all.port.site.calls(FILE), 1);
    }
}

#[test]
fn a_lost_answer_of_nothing_goes_again_after_the_wait() {
    let mut all = Industry::new();
    let lost = Fault::TimeoutMaybe { applied: false };
    all.port.faulty(|f| f.on(FILE, lost).times(1));
    all.put(&request(1));
    all.pass();
    for _ in 0..7 {
        all.later(120);
        all.pass();
        assert_eq!(all.port.site.calls(FILE), 1);
    }
    all.later(WAIT);
    all.pass();
    the_one(&all);
    assert_eq!(all.port.site.calls(FILE), 2);
}

/// The host's clock says that the wait is over, and it is not.
#[test]
fn the_hosts_clock_does_not_shorten_the_wait() {
    let mut all = Industry::new();
    let lost = Fault::TimeoutMaybe { applied: false };
    all.port.faulty(|f| f.on(FILE, lost).times(1));
    all.put(&request(1));
    all.pass();
    all.pass();
    all.set_host(2 * WAIT);
    all.pass();
    assert_eq!(all.port.site.calls(FILE), 1);
    // A program that starts anew waits anew.
    all.later(WAIT - 10);
    all.restart();
    all.pass();
    all.later(WAIT - 10);
    all.pass();
    assert_eq!(all.port.site.calls(FILE), 1);
    all.later(20);
    all.pass();
    the_one(&all);
}

/// The issue is made, and the program ends before it is kept.
#[test]
fn killed_between_send_and_save_files_once() {
    let mut all = Industry::new();
    all.put(&request(1));
    let db = Connection::open(all.path()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER killed BEFORE UPDATE ON message_writes WHEN OLD.account IS NOT NULL
         BEGIN SELECT RAISE(ABORT, 'killed'); END;",
    )
    .unwrap();
    assert!(all.try_pass().is_err());
    assert_eq!(all.port.filed().len(), 1);
    assert!(begun(&all));
    db.execute_batch("DROP TRIGGER killed").unwrap();
    all.restart();
    all.pass();
    the_one(&all);
    assert_eq!(all.port.site.calls(FILE), 1);
}

#[test]
fn a_look_that_fails_proves_nothing() {
    let mut all = Industry::new();
    let lost = Fault::TimeoutMaybe { applied: true };
    all.port
        .faulty(|f| f.on(FILE, lost).times(1).on(FILED_BY, Fault::Cut).times(3));
    all.put(&request(1));
    all.pass();
    for _ in 0..3 {
        all.later(WAIT + 1);
        all.pass();
        assert!(begun(&all));
    }
    all.pass();
    the_one(&all);
}

/// Anybody can copy the word.
#[test]
fn a_copied_token_is_not_ours() {
    let mut all = Industry::new();
    let lost = Fault::TimeoutMaybe { applied: false };
    all.port.faulty(|f| f.on(FILE, lost).times(1));
    all.put(&request(1));
    all.pass();
    let line = all.writes()[0].token.line();
    let title = "Add a flag for the port";
    all.port.world = all
        .port
        .world
        .clone()
        .ticket(9, |t| t.author("stranger").title(title).text(&line));
    all.later(1);
    all.pass();
    assert!(begun(&all));
    all.later(WAIT + 1);
    all.pass();
    let ours = all.requests()[0].issue.clone();
    assert_ne!(ours, all.port.world.key(9));
}

#[test]
fn an_edited_first_line_asks_a_person() {
    let mut all = Industry::new();
    let lost = Fault::TimeoutMaybe { applied: true };
    all.port.faulty(|f| f.on(FILE, lost).times(1));
    all.put(&request(1));
    all.pass();
    let key = all.port.filed()[0].digest.key.clone();
    all.port
        .world
        .edit_elsewhere(&key, "nothing left", "some-one");
    all.pass();
    let [Notice::Stopped(_, Stop::NeedsPerson)] = all.notices()[..] else {
        panic!("{:?}", all.notices());
    };
    assert_eq!(all.port.site.calls(FILE), 1);
}

/// The same title of a request that is known to be another one.
#[test]
fn an_issue_of_another_request_is_not_taken_for_it() {
    let mut all = Industry::new();
    all.put(&request(1));
    all.pass();
    let lost = Fault::TimeoutMaybe { applied: false };
    all.port.faulty(|f| f.on(FILE, lost).times(1));
    all.put(&request(2));
    all.pass();
    all.pass();
    assert!(all.notices().is_empty());
    all.later(WAIT + 1);
    all.pass();
    assert_eq!((all.port.filed().len(), all.requests().len()), (2, 2));
}

#[test]
fn who_has_not_the_lock_does_nothing_and_says_so_once() {
    let mut all = Industry::new();
    all.put(&request(1));
    let other = all.store();
    let held = other.lock().unwrap().unwrap();
    assert!(!all.pass().kept_out);
    all.later(24 * 60 * 60);
    assert!(all.pass().kept_out);
    assert!(!all.pass().kept_out);
    assert_eq!(all.port.site.requests() + all.web.site.requests(), 0);
    drop(held);
    all.pass();
    the_one(&all);
}

#[test]
fn a_lock_that_was_free_in_between_is_counted_anew() {
    let mut all = Industry::new();
    let other = all.store();
    for _ in 0..2 {
        let held = other.lock().unwrap().unwrap();
        assert!(!all.pass().kept_out);
        all.later(20 * 60 * 60);
        assert!(!all.pass().kept_out);
        drop(held);
        all.pass();
    }
}

/// The lock is kept while the call is under way.
#[test]
fn a_second_pass_at_the_same_time_sends_nothing() {
    let mut all = Industry::new();
    let gate = tehas_ports::fake::Gate::new();
    all.port.faulty(|f| f.on(FILE, Fault::Held(gate)).times(1));
    all.put(&request(1));
    let port = all.port.site.clone();
    std::thread::scope(|s| {
        let store = all.store();
        let first = s.spawn(|| all.pass());
        gate.arrived();
        assert!(store.lock().unwrap().is_none());
        gate.open();
        first.join().unwrap();
    });
    the_one(&all);
    assert_eq!(port.calls(FILE), 1);
}

/// port was pointed at another repository of the same name. What is not found
/// there may be where it was sent, and it is not sent again.
#[test]
fn a_lost_issue_is_not_looked_for_in_another_repository() {
    let mut all = Industry::new();
    let lost = Fault::TimeoutMaybe { applied: true };
    all.port.faulty(|f| f.on(FILE, lost).times(1));
    all.put(&request(1));
    all.pass();
    all.port.world = another("acme/port");
    all.port.faulty(|f| f);
    for _ in 0..4 {
        all.later(12 * 60 * 60);
        all.pass();
    }
    assert_eq!((all.port.site.calls(FILE), all.port.filed()), (0, vec![]));
    let [Notice::Stopped(_, Stop::NeedsPerson)] = all.notices()[..] else {
        panic!("{:?}", all.notices());
    };
}
