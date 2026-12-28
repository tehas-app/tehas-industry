//! What is told of a filed request, and where.

use messages::{Request, State, Stop, TicketRef};
use messages_pass::{OnQueue, Unread};
use messages_store::{Errand, Notice};
use rusqlite::Connection;
use tehas_ports::fake::{Fault, Op, TicketsOp, World as Site};
use tehas_ports::{CloseReason, Closer, Happened};

use crate::support::{FREE, Industry, ticket};

const NOTE: Op = Op::Tickets(TicketsOp::Note);
const DAY: i64 = 24 * 60 * 60;
const RUNS: OnQueue = OnQueue {
    running: Some(true),
    ..FREE
};

/// The comments on web's asking ticket that say `words`.
fn told(all: &Industry, words: &str) -> usize {
    let own = all.web.comments(1);
    own.iter().filter(|c| c.contains(words)).count()
}

/// The issue `n` of port is closed by the change `no` that merged now.
fn land(all: &mut Industry, n: u64, no: u64) {
    let world = all.port.world.clone().change(no, "work", |c| c.closes(n));
    world.merge_change(no, "some-one");
    let by = Closer::Change {
        no: std::num::NonZeroU64::new(no).unwrap().into(),
        merged: true,
    };
    all.port.world = world.ticket(n, |t| t.closed_by(CloseReason::Done, by));
}

#[test]
fn a_filed_request_holds_its_ticket_once() {
    let mut all = Industry::new();
    all.filed(1);
    for _ in 0..3 {
        all.later(120);
        all.pass();
    }
    let held = all.web.comments(1);
    assert_eq!(held.len(), 1, "{held:?}");
    assert!(held[0].starts_with("Held by industry: rq-") || held[0].contains("rq-"));
    assert!(!held[0].contains("port") && !held[0].contains("acme"));
    assert_eq!(all.errands(), []);
}

#[test]
fn a_running_ticket_is_held_later() {
    let mut all = Industry::new();
    all.web.queued(1, RUNS);
    all.filed(1);
    // However long it runs, nothing is said of it.
    for _ in 0..3 {
        all.later(DAY);
        all.pass();
        assert_eq!(all.web.comments(1), Vec::<String>::new());
        assert_eq!(all.errands(), [Errand::Hold]);
    }
    assert!(all.notices().is_empty());
    all.web.queued(1, OnQueue::default());
    all.pass();
    assert_eq!(all.web.comments(1), Vec::<String>::new());
    all.web.queued(1, FREE);
    all.pass();
    assert_eq!(told(&all, "Held by"), 1);
}

#[test]
fn an_open_issue_reaches_in_review() {
    let mut all = Industry::new();
    let n = all.filed(1);
    let mut on = OnQueue {
        approved: Some(false),
        ..FREE
    };
    all.port.queued(n, on);
    all.later(120);
    all.pass();
    assert_eq!(all.state(), State::WaitingApproval);
    on.approved = Some(true);
    on.in_review = Some(true);
    all.port.queued(n, on);
    all.later(120);
    all.pass();
    assert_eq!(all.state(), State::InReview);
    // What the queue does not know moves nothing.
    all.port.queued(n, OnQueue::default());
    all.later(120);
    all.pass();
    assert_eq!(all.state(), State::InReview);
    assert_eq!(all.web.comments(1).len(), 1, "the hold alone");
}

#[test]
fn a_merged_change_is_told_once_with_its_link() {
    let mut all = Industry::new();
    let n = all.filed(1);
    all.later(120);
    land(&mut all, n, 90);
    for _ in 0..3 {
        all.later(120);
        all.pass();
    }
    assert!(matches!(all.state(), State::Done(_)));
    assert_eq!(told(&all, "is merged"), 1);
    let link = all.port.ticket(&all.port.world.key(n)).digest.link;
    assert_eq!(told(&all, link.as_str()), 1);
}

/// port is private: whoever reads web's ticket learns nothing of it.
#[test]
fn a_public_ticket_hears_nothing_of_a_private_factory() {
    let mut all = Industry::new();
    let n = all.filed(1);
    all.later(120);
    land(&mut all, n, 90);
    all.port.world = all.port.world.clone().private();
    all.later(120);
    all.pass();
    assert!(matches!(all.state(), State::Done(_)));
    let all = all.web.comments(1).join(" ");
    assert!(
        all.contains("is merged") && !all.contains("acme/port"),
        "{all}"
    );
}

/// The same when it turned private after this pass had read it as public.
#[test]
fn what_turned_private_in_the_pass_is_not_named() {
    let mut all = Industry::new();
    let n = all.filed(1);
    all.later(120);
    land(&mut all, n, 90);
    let several = Op::Tickets(TicketsOp::Several);
    all.port.faulty(|f| {
        f.when(several, 1, |port| {
            let _ = port.clone().private();
        })
    });
    all.later(120);
    all.pass();
    assert_eq!(all.port.site.calls(several), 1);
    let all = all.web.comments(1).join(" ");
    assert!(
        all.contains("is merged") && !all.contains("acme/port"),
        "{all}"
    );
}

#[test]
fn a_change_before_the_reopening_is_not_landed() {
    let mut all = Industry::new();
    let n = all.filed(1);
    all.later(120);
    let world = all.port.world.clone().change(90, "work", |c| c.closes(n));
    world.merge_change(90, "some-one");
    all.later(120);
    let at = all.port.world.now();
    let by = Some("some-one");
    all.port.world = all
        .port
        .world
        .clone()
        .ticket(n, |t| t.event(Happened::Reopened, by, Some(at)));
    all.later(120);
    all.port.close(n, &CloseReason::Done);
    all.later(120);
    all.pass();
    assert_eq!(all.state(), State::Answered { room: None });
    assert_eq!(told(&all, "is merged"), 0);
}

#[test]
fn an_issue_that_was_declined_is_told() {
    let mut all = Industry::new();
    let n = all.filed(1);
    all.later(120);
    all.port.close(n, &CloseReason::NotPlanned);
    all.later(120);
    all.pass();
    assert_eq!(all.state(), State::Declined);
    assert_eq!(told(&all, "said no"), 1);
}

/// The asking ticket is closed: its issue is told, and nothing holds it.
#[test]
fn what_nobody_needs_is_told_on_the_issue() {
    let mut all = Industry::new();
    all.web.queued(1, RUNS);
    let n = all.filed(1);
    all.web.close(1, &CloseReason::NotPlanned);
    all.later(120);
    all.pass();
    all.web.queued(1, FREE);
    all.later(120);
    all.pass();
    assert_eq!(all.state(), State::Withdrawn);
    assert_eq!(all.web.comments(1), Vec::<String>::new());
    let own = all.port.comments(n);
    assert_eq!(own.len(), 1);
    assert!(own[0].contains("No longer needed"), "{own:?}");
}

#[test]
fn a_site_that_cannot_be_read_changes_nothing() {
    for fault in [Fault::Cut, Fault::Forbidden] {
        for op in [TicketsOp::SeveralWithClosers, TicketsOp::History] {
            let mut all = Industry::new();
            let n = all.filed(1);
            all.port.queued(n, FREE);
            let was = all.state();
            all.port.close(n, &CloseReason::NotPlanned);
            all.port.faulty(|f| f.on(Op::Tickets(op), fault));
            all.later(120);
            all.pass();
            assert_eq!(all.state(), was, "{op:?} {fault:?}");
        }
    }
}

#[test]
fn a_lost_comment_is_found_and_kept() {
    for fault in [
        Fault::Server { applied: true },
        Fault::TimeoutMaybe { applied: true },
    ] {
        let mut all = Industry::new();
        all.web.faulty(|f| f.on(NOTE, fault).times(1));
        all.filed(1);
        for _ in 0..3 {
            all.later(DAY / 24);
            all.pass();
        }
        assert_eq!(all.web.comments(1).len(), 1);
        assert_eq!(all.web.site.calls(NOTE), 1);
        assert_eq!(all.errands(), []);
        assert!(all.notices().is_empty());
    }
}

/// Another account copied it, with the kind that ours has.
#[test]
fn a_comment_is_ours_by_its_id() {
    let mut all = Industry::new();
    let lost = Fault::TimeoutMaybe { applied: false };
    all.web.faulty(|f| f.on(NOTE, lost).times(1));
    all.filed(1);
    all.pass();
    let line = all.writes()[0].token.line();
    all.web.world.add_comment(1, "stranger", &line);
    all.later(1);
    all.pass();
    assert_eq!(all.errands(), [Errand::Hold]);
    all.later(DAY / 24);
    all.pass();
    assert_eq!(told(&all, "Held by"), 1);
    assert_eq!(all.web.site.calls(NOTE), 2);
}

/// The hold is there, and the comment that came after it was not made.
#[test]
fn a_lost_second_comment_is_not_the_first() {
    let mut all = Industry::new();
    let n = all.filed(1);
    all.later(120);
    all.pass();
    assert_eq!(told(&all, "Held by"), 1);
    let lost = Fault::TimeoutMaybe { applied: false };
    all.web.faulty(|f| f.on(NOTE, lost).times(1));
    all.port.close(n, &CloseReason::NotPlanned);
    all.later(120);
    all.pass();
    all.pass();
    assert_eq!(all.errands(), [Errand::Came(State::Declined)]);
    all.later(DAY / 24);
    all.pass();
    assert_eq!(told(&all, "said no"), 1);
}

/// A hold that never came through is told, and is not tried without end.
#[test]
fn a_comment_that_the_site_refuses_is_told_once() {
    let mut all = Industry::new();
    all.web.faulty(|f| f.on(NOTE, Fault::Forbidden));
    all.filed(1);
    for _ in 0..3 {
        all.later(DAY);
        all.pass();
    }
    let [Notice::Stopped(_, Stop::Refused)] = all.notices()[..] else {
        panic!("{:?}", all.notices());
    };
    assert_eq!(all.web.site.calls(NOTE), 1);
}

#[test]
fn a_circle_is_told_once() {
    let mut all = Industry::new();
    let n = all.filed(1);
    let issue = ticket("port", all.port.world.key(n));
    let asking = ticket("web", all.web.world.key(1));
    assert_eq!(all.pass().circle, None);
    all.blocked = vec![(issue, asking.clone())];
    let circle: Vec<TicketRef> = all.pass().circle.expect("a circle");
    assert!(circle.contains(&asking) && circle.len() == 3);
    assert_eq!(all.pass().circle, None);
    // Broken, and there again.
    let blocked = std::mem::take(&mut all.blocked);
    assert_eq!(all.pass().circle, None);
    all.blocked = blocked;
    assert_eq!(all.pass().circle, Some(circle));
}

/// The issue of a request that does not read is not followed, and the others
/// are. Its hold is not taken for one that nobody asked for.
#[test]
fn a_request_that_does_not_read_holds_up_no_other() {
    let mut all = Industry::new();
    all.web.queued(1, RUNS);
    let one = all.filed(1);
    all.pass();
    let two = all.filed(2);
    let db = Connection::open(all.path()).unwrap();
    db.execute_batch("UPDATE message_requests SET request = '\"new-word\"' WHERE message = 1")
        .unwrap();
    // In the second it was filed in, nobody can tell when it was closed.
    all.later(1);
    for n in [one, two] {
        all.port.close(n, &CloseReason::NotPlanned);
    }
    all.web.queued(1, FREE);
    all.later(120);
    let report = all.pass();
    assert!(report.unread.contains(&Unread::Request(1)), "{report:?}");
    let hold = |u: &Unread| matches!(u, Unread::Write(_));
    assert!(report.unread.iter().any(hold), "{report:?}");
    assert_eq!(all.web.comments(1), Vec::<String>::new());
    let left: Vec<Request> = all.requests();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].state, State::Declined);
    assert_eq!(all.errands(), [Errand::Hold]);
}

/// Twenty of one factory are read in a pass, and the others in the next.
#[test]
fn the_longest_unread_come_first() {
    let mut all = Industry::of(
        |web| (3..=30).fold(web, |web: Site, n| web.ticket(n, |t| t)),
        |port| port,
    );
    all.policy.limits.open = 99;
    all.policy.limits.a_day = 99;
    let issues: Vec<u64> = (1..=25).map(|n| all.filed(n)).collect();
    all.restart();
    let close = |all: &Industry, of: &[u64]| {
        for n in of {
            all.port.close(*n, &CloseReason::NotPlanned);
        }
    };
    let declined = |all: &mut Industry| {
        all.later(120);
        all.pass();
        let own = all.requests();
        own.iter().filter(|r| r.state == State::Declined).count()
    };
    all.later(1);
    close(&all, &issues[20..]);
    // Twenty are read, and stay as they are. Then it is the others' turn.
    assert_eq!(declined(&mut all), 0);
    assert_eq!(declined(&mut all), 5);
    close(&all, &issues[..20]);
    assert_eq!(declined(&mut all), 25);
    // One that is open comes before those that are over.
    let last = all.filed(26);
    assert_eq!(declined(&mut all), 25);
    close(&all, &[last]);
    assert_eq!(declined(&mut all), 26);
}

/// The asking ticket is closed, and the other site does not answer.
#[test]
fn a_closed_ticket_is_not_held() {
    for asked_before in [false, true] {
        let mut all = Industry::new();
        all.web.queued(1, RUNS);
        all.filed(1);
        if asked_before {
            all.pass();
            assert_eq!(all.errands(), [Errand::Hold]);
        }
        all.web.close(1, &CloseReason::Done);
        all.web.queued(1, FREE);
        let closers = Op::Tickets(TicketsOp::SeveralWithClosers);
        all.port.faulty(|f| f.on(closers, Fault::Cut));
        all.later(120);
        all.pass();
        assert_eq!(all.web.comments(1), Vec::<String>::new());
        assert_eq!(all.errands().len(), usize::from(asked_before));
    }
}

/// The link was not read this time, and the comment waits for it.
#[test]
fn a_comment_waits_for_the_link_it_carries() {
    for fault in [Fault::Cut, Fault::Timeout] {
        comment_waits_for_its_link(fault);
    }
}

fn comment_waits_for_its_link(fault: Fault) {
    let mut all = Industry::new();
    let n = all.filed(1);
    all.later(120);
    all.port.close(n, &CloseReason::NotPlanned);
    let several = Op::Tickets(TicketsOp::Several);
    all.port.faulty(|f| f.on(several, fault).times(1));
    all.later(120);
    all.pass();
    assert_eq!(all.state(), State::Declined);
    assert_eq!(told(&all, "said no"), 0);
    all.pass();
    let link = all.port.ticket(&all.port.world.key(n)).digest.link;
    assert_eq!(told(&all, link.as_str()), 1);
}

/// Ours is older than the newest hundred.
#[test]
fn a_cut_list_of_comments_proves_nothing() {
    let mut all = Industry::new();
    let lost = Fault::TimeoutMaybe { applied: true };
    all.web.faulty(|f| f.on(NOTE, lost).times(1));
    all.filed(1);
    all.pass();
    all.later(120);
    for _ in 0..120 {
        all.web.world.add_comment(1, "stranger", "me too");
    }
    all.pass();
    all.later(DAY / 24);
    all.pass();
    assert_eq!(all.web.site.calls(NOTE), 1);
    assert_eq!(all.errands(), [Errand::Hold]);
    all.later(DAY);
    all.pass();
    let [Notice::Stopped(_, Stop::NeedsPerson)] = all.notices()[..] else {
        panic!("{:?}", all.notices());
    };
}

/// For two weeks. Later than that nobody waits for it any more.
#[test]
fn an_issue_that_is_opened_again_is_told() {
    for (days, again) in [(1, 1), (15, 0)] {
        let mut all = declined();
        all.later(days * DAY);
        all.port.open_again(2);
        all.later(120);
        all.pass();
        assert_eq!(told(&all, "open again"), again, "{days}");
    }
}

/// It was opened and closed between two passes: it is not open now.
#[test]
fn what_was_open_in_between_is_not_told_as_open() {
    let mut all = declined();
    all.later(DAY);
    all.port.open_again(2);
    all.later(120);
    all.port.close(2, &CloseReason::Done);
    for _ in 0..2 {
        all.later(120);
        all.pass();
        assert_eq!(told(&all, "open again"), 0);
    }
    assert_eq!(all.state(), State::Answered { room: None });
    assert_eq!(told(&all, "ended without a change"), 1);
}

/// Port said no to 25 requests, which could not be told, and then opened the
/// issues again. A pass reads twenty of them: of the others it says nothing,
/// as what is kept of them may be old.
#[test]
fn nothing_is_said_of_a_request_that_was_not_read_in_this_pass() {
    let mut all = Industry::of(
        |web| (3..=25).fold(web, |web: Site, n| web.ticket(n, |t| t)),
        |port| port,
    );
    all.policy.limits.open = 99;
    all.policy.limits.a_day = 99;
    let issues: Vec<u64> = (1..=25).map(|n| all.filed(n)).collect();
    for n in &issues {
        all.port.without_id(*n);
    }
    all.web.faulty(|f| f.on(NOTE, Fault::Timeout));
    all.later(120);
    for n in &issues {
        all.port.close(*n, &CloseReason::NotPlanned);
    }
    for _ in 0..2 {
        all.later(120);
        all.pass();
    }
    let over = |r: &Request| r.state == State::Declined;
    assert!(all.requests().iter().all(over));
    all.later(120);
    for n in &issues {
        all.port.open_again(*n);
    }
    all.web.faulty(|f| f);
    all.later(120);
    all.pass();
    let said = |n| all.web.comments(n).join(" ").contains("said no");
    assert_eq!((1..=25).filter(|n| said(*n)).count(), 0);
}

/// Web's request, filed as issue 2 of port, which said no.
fn declined() -> Industry {
    let mut all = Industry::new();
    assert_eq!(all.filed(1), 2);
    all.port.without_id(2);
    all.later(120);
    all.pass();
    all.port.close(2, &CloseReason::NotPlanned);
    all.later(120);
    all.pass();
    assert_eq!(all.state(), State::Declined);
    all
}
