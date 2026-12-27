//! What the ports answered, as a reading, and what a request makes of it.

use messages::{
    Asked, AskedReads, DoneWhen, Issue, Landed, Reading, Reads, Request, State, Step, UNCLEAR,
    Unclear, step,
};
use tehas_ports::{
    Account, AccountKind, At, Branch, ChangeDigest, ChangeNo, ChangeState, CloseReason, Closer,
    CommitId, Facts, Got, Happened, Login, Lost, Outcome, Passing, Pool, ProjectName, Realm,
    Refusal, Revision, Sent, TicketDigest, TicketEvent, TicketState, Took, Unread, WebLink,
    WithCloser,
};

use crate::support::{filed, number, ticket};

const FILED: i64 = 100;
/// When a closed one was last touched.
const CLOSED: i64 = 900;
const NOW: i64 = 1_000;

/// Every answer of the ports for one request. As it is, both tickets are
/// open, and the issue waits for approval.
#[derive(Clone)]
struct Answers {
    asking: Option<Got<WithCloser>>,
    listed: bool,
    issue: Got<WithCloser>,
    reopened: Got<Took<TicketEvent>>,
    facts: Got<Facts>,
    queue: [Option<bool>; 3],
    /// Whether these are the tickets that asked and that was filed.
    same: [Option<bool>; 2],
}

impl Answers {
    fn reading(&self) -> Reading {
        let [approved, running, in_review] = self.queue;
        Reads {
            at: NOW,
            asking: self.asking.as_ref(),
            asking_is: self.same[0],
            asked: self.listed.then_some(AskedReads {
                issue: &self.issue,
                is: self.same[1],
                reopened: &self.reopened,
                facts: &self.facts,
                approved,
                running,
                in_review,
            }),
        }
        .reading()
    }

    fn issue(&self) -> Issue {
        match self.reading().asked {
            Some(Asked::Issue(issue)) => issue,
            other => panic!("no issue: {other:?}"),
        }
    }

    /// Where the request comes to.
    fn step(&self) -> Option<Step> {
        step(&request(), &self.reading())
    }

    /// It stays where it is, whether or not that is counted.
    fn decides_nothing(&self) -> bool {
        matches!(self.step(), None | Some(Step::Count))
    }
}

fn request() -> Request {
    Request {
        done: DoneWhen::Merged,
        opened: FILED,
        since: NOW - 1,
        ..filed(1, &ticket("web", 1), &ticket("port", 5), &["web"])
    }
}

fn found(n: u64, state: TicketState) -> WithCloser {
    WithCloser::new(TicketDigest::new(
        number(n),
        state,
        At::new(FILED),
        At::new(FILED),
        Revision::new("r1"),
        link(),
    ))
}

fn link() -> WebLink {
    WebLink::new("https://example.org/port/5").unwrap()
}

fn facts() -> Facts {
    let mut facts = Facts::new(ProjectName::new("acme/port"), Branch::new("main").unwrap());
    facts.tracker_on = true;
    facts
}

fn took(items: Vec<TicketEvent>, more: bool) -> Took<TicketEvent> {
    let mut took = Took::default();
    (took.items, took.more) = (items, more);
    took
}

fn reopened(at: Option<i64>) -> TicketEvent {
    let mut event = TicketEvent::new(Happened::Reopened);
    event.at = at.map(At::new);
    event
}

fn answers() -> Answers {
    Answers {
        asking: Some(Ok(found(1, TicketState::Open))),
        listed: true,
        issue: Ok(found(5, TicketState::Open)),
        reopened: Ok(took(vec![], false)),
        facts: Ok(facts()),
        queue: [Some(false); 3],
        same: [Some(true); 2],
    }
}

/// Another repository stands behind the name: its ticket with this number is
/// neither followed nor waited for.
#[test]
fn another_ticket_is_no_answer() {
    let merged = closed(by_change(7), vec![change(7, 500, Some(commit('a')))]);
    for as_read in [answers(), merged] {
        let mut other = as_read.clone();
        other.same = [Some(true), Some(false)];
        assert_eq!(other.reading().asked, Some(Asked::Gone));
        assert_eq!(other.step(), Some(Step::To(State::Unreachable)));
        let mut other = as_read.clone();
        other.same = [Some(false), Some(true)];
        assert_eq!(other.reading().waits, Some(false));
        // Whether it is the same was not read.
        let mut unknown = as_read;
        unknown.same = [Some(true), None];
        assert_eq!((unknown.reading().asked, unknown.step()), (None, None));
        unknown.same = [None, Some(true)];
        assert_eq!(unknown.reading().waits, None);
    }
}

/// The answers for an issue that is closed as done.
fn closed(closer: Option<Closer>, merged: Vec<ChangeDigest>) -> Answers {
    let mut issue = found(5, TicketState::Closed(CloseReason::Done));
    issue.digest.updated = At::new(CLOSED);
    issue.closer = closer;
    issue.merged = merged;
    Answers {
        issue: Ok(issue),
        ..answers()
    }
}

fn commit(c: char) -> CommitId {
    CommitId::new(c.to_string().repeat(40)).unwrap()
}

fn landed(c: char) -> Option<Option<Landed>> {
    Some(Some(Landed {
        commit: commit(c),
        tag: None,
    }))
}

fn change(no: u64, at: i64, landed: Option<CommitId>) -> ChangeDigest {
    ChangeDigest::new(
        ChangeNo::new(no).unwrap(),
        ChangeState::Merged {
            at: At::new(at),
            by: None,
            commit: landed,
        },
        Branch::new("work").unwrap(),
        commit('f'),
        Branch::new("main").unwrap(),
        commit('0'),
        At::new(FILED),
        At::new(at),
        link(),
    )
}

fn by_change(no: u64) -> Option<Closer> {
    Some(Closer::Change {
        no: ChangeNo::new(no).unwrap(),
        merged: true,
    })
}

fn by_hand() -> Option<Closer> {
    Some(Closer::Account(Account::new(
        Realm::CodeHost,
        Login::new("some-one"),
        AccountKind::Person,
    )))
}

fn failures() -> [Outcome; 4] {
    [
        Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        },
        Outcome::SignedOut,
        Outcome::Forbidden,
        Outcome::NotFound,
    ]
}

#[test]
fn an_open_issue_is_read_whole() {
    let mut open = answers();
    open.queue = [Some(true), Some(false), Some(true)];
    let want = Reading {
        at: NOW,
        waits: Some(true),
        asked: Some(Asked::Issue(Issue {
            key: number(5),
            state: TicketState::Open,
            opened: Some(FILED),
            approved: Some(true),
            running: Some(false),
            in_review: Some(true),
            landed: Some(None),
        })),
        // Nothing reads rooms yet.
        room: Some(None),
        unclear: None,
    };
    assert_eq!(open.reading(), want);
    assert_eq!(
        answers().step(),
        Some(Step::To(State::WaitingApproval)),
        "an issue nobody approved"
    );
}

#[test]
fn the_newest_opening_counts() {
    let mut again = answers();
    again.reopened = Ok(took(vec![reopened(Some(300)), reopened(Some(500))], true));
    assert_eq!(again.issue().opened, Some(500));
    // One whose time is not told, or a list with none that says there are
    // more, tells nothing.
    again.reopened = Ok(took(vec![reopened(Some(300)), reopened(None)], false));
    assert_eq!(again.issue().opened, None);
    again.reopened = Ok(took(vec![], true));
    assert_eq!(again.issue().opened, None);
    let unknown = TicketEvent::new(Happened::Unknown);
    again.reopened = Ok(took(vec![reopened(Some(300)), unknown], false));
    assert_eq!(again.issue().opened, None);
}

#[test]
fn the_change_that_closed_it_landed() {
    let one = closed(by_change(7), vec![change(7, 600, Some(commit('a')))]);
    assert_eq!(one.issue().landed, landed('a'));
    let want = State::Done(Landed {
        commit: commit('a'),
        tag: None,
    });
    assert_eq!(one.step(), Some(Step::To(want)));
    // Of more, the one that closed it, and else the last one.
    let more = vec![
        change(7, 600, Some(commit('a'))),
        change(9, 800, Some(commit('c'))),
        change(8, 700, Some(commit('b'))),
    ];
    assert_eq!(
        closed(by_change(7), more.clone()).issue().landed,
        landed('a')
    );
    assert_eq!(closed(by_hand(), more).issue().landed, landed('c'));
}

#[test]
fn a_commit_that_closed_it_landed() {
    let one = closed(Some(Closer::Commit(commit('d'))), vec![]);
    assert_eq!(one.issue().landed, landed('d'));
}

#[test]
fn a_change_from_before_the_last_opening_does_not_count() {
    for (merged, counts) in [(499, false), (500, false), (501, true)] {
        let mut again = closed(by_hand(), vec![change(7, merged, Some(commit('a')))]);
        again.reopened = Ok(took(vec![reopened(Some(500))], false));
        let want = if counts { landed('a') } else { Some(None) };
        assert_eq!(again.issue().landed, want, "{merged}");
        // When the opening was not read, nobody can tell.
        again.reopened = Err(Outcome::SignedOut);
        assert_eq!(again.issue().landed, None);
    }
}

/// The issue is read, and then its history. Between the two it is opened
/// again: what was read of the issue is from before that.
#[test]
fn a_closed_issue_older_than_its_opening_is_not_read() {
    let closers = [by_change(7), Some(Closer::Commit(commit('d'))), by_hand()];
    for closer in closers {
        for (again, read) in [
            (CLOSED - 1, true),
            // In the same second nobody can tell which came first.
            (CLOSED, false),
            (CLOSED + 1, false),
        ] {
            let mut mixed = closed(closer.clone(), vec![change(7, 600, Some(commit('a')))]);
            mixed.reopened = Ok(took(vec![reopened(Some(again))], false));
            assert_eq!(mixed.reading().asked.is_some(), read, "{closer:?} {again}");
            if read {
                continue;
            }
            assert!(mixed.decides_nothing());
            // The next pass reads it open, and the request goes on.
            let mut open = answers();
            open.issue.as_mut().unwrap().digest.updated = At::new(again);
            open.reopened = mixed.reopened;
            assert_eq!(open.issue().opened, Some(again));
            assert_eq!(open.step(), Some(Step::To(State::WaitingApproval)));
        }
    }
}

#[test]
fn a_merged_change_without_its_commit_is_not_read() {
    let none = closed(by_change(7), vec![change(7, 600, None)]);
    assert_eq!(none.issue().landed, None);
    assert!(none.decides_nothing());
    // The site names a change and does not list it.
    let unlisted = closed(by_change(7), vec![]);
    assert_eq!(unlisted.issue().landed, None);
}

#[test]
fn an_issue_closed_with_no_change_is_answered_and_not_declined() {
    for closer in [None, by_hand(), Some(Closer::Unknown)] {
        let one = closed(closer, vec![]);
        assert_eq!(one.issue().landed, Some(None));
        assert_eq!(one.step(), Some(Step::To(State::Answered { room: None })));
    }
}

#[test]
fn a_failed_read_is_never_read_as_nothing() {
    for failure in failures() {
        let mut one = answers();
        one.asking = Some(Err(failure.clone()));
        assert_eq!(one.reading().waits, None, "{failure:?}");
        assert!(one.decides_nothing());

        let mut one = answers();
        one.issue = Err(failure.clone());
        assert_eq!(one.reading().asked, None, "{failure:?}");
        // Not found, and of its repository nothing is known.
        one.facts = Err(failure.clone());
        assert_eq!(one.reading().asked, None, "{failure:?}");

        let mut one = answers();
        one.reopened = Err(failure.clone());
        assert_eq!(one.issue().opened, None, "{failure:?}");
        assert!(one.decides_nothing());

        // The issue was read, and that is enough.
        let mut one = answers();
        one.facts = Err(failure);
        assert_eq!(one.reading(), answers().reading());
    }
    for part in 0..3 {
        let mut one = answers();
        one.queue[part] = None;
        let issue = one.issue();
        let read = [issue.approved, issue.running, issue.in_review];
        assert_eq!(read, one.queue);
    }
}

/// An answer that will come again is told apart from a site that could not be
/// asked, which passes.
#[test]
fn an_answer_that_decides_nothing_says_why() {
    let passing = [
        Outcome::SignedOut,
        Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::No,
        },
        Outcome::Spent {
            pool: Pool::Calls,
            until: At::new(9),
        },
    ];
    let staying = [
        Outcome::NotFound,
        Outcome::Forbidden,
        Outcome::Conflict(Lost::Elsewhere),
        Outcome::Unread(Unread::TooLarge),
        Outcome::Refused(Refusal::Unknown),
    ];
    let all = passing.map(|o| (o, false)).into_iter();
    for (failure, stays) in all.chain(staying.map(|o| (o, true))) {
        let says = |why| stays.then_some(why);
        let mut one = answers();
        one.asking = Some(Err(failure.clone()));
        let got = one.reading().unclear;
        assert_eq!(got, says(Unclear::AskingNotShown), "{failure:?}");

        let mut one = answers();
        one.reopened = Err(failure.clone());
        let got = one.reading().unclear;
        assert_eq!(got, says(Unclear::NoOpening), "{failure:?}");

        // Whatever is known of its repository, as long as it is not gone.
        for facts in [Ok(facts()), Err(Outcome::NotFound), Err(Outcome::SignedOut)] {
            let mut one = answers();
            one.issue = Err(failure.clone());
            one.facts = facts;
            let got = one.reading().unclear;
            assert_eq!(got, says(Unclear::IssueNotShown), "{failure:?}");
        }
    }
    let no_commit = Some(Unclear::NoCommit);
    let merged = closed(by_change(7), vec![change(7, 600, None)]);
    assert_eq!(merged.reading().unclear, no_commit);
    assert_eq!(closed(by_change(7), vec![]).reading().unclear, no_commit);
    let mut untimed = answers();
    untimed.reopened = Ok(took(vec![reopened(None)], false));
    assert_eq!(untimed.reading().unclear, Some(Unclear::NoOpening));
    let mut mixed = closed(by_hand(), vec![]);
    mixed.reopened = Ok(took(vec![reopened(Some(CLOSED))], false));
    assert_eq!(mixed.reading().unclear, Some(Unclear::NoOpening));

    // What is read whole says nothing, and neither does a factory that is
    // gone.
    let mut gone = answers();
    gone.issue = Err(Outcome::NotFound);
    gone.facts.as_mut().unwrap().archived = true;
    let mut unlisted = answers();
    unlisted.issue = Err(Outcome::NotFound);
    unlisted.listed = false;
    for whole in [answers(), closed(by_hand(), vec![]), gone, unlisted] {
        assert_eq!(whole.reading().unclear, None);
    }
}

/// From the site's answers to the person, for a deleted issue and for a
/// merge without its commit.
#[test]
fn a_request_nobody_can_decide_is_told_once_and_stays_open() {
    let mut deleted = answers();
    deleted.issue = Err(Outcome::NotFound);
    let no_commit = closed(by_change(7), vec![change(7, 600, None)]);
    for (stuck, why) in [
        (deleted, Unclear::IssueNotShown),
        (no_commit, Unclear::NoCommit),
    ] {
        let mut now = request();
        let mut told = Vec::new();
        for _ in 0..3 * UNCLEAR {
            let read = stuck.reading();
            if let Some(step) = step(&now, &read) {
                now = now.after(step.clone(), &read);
                told.extend(Some(step).filter(|s| *s != Step::Count));
            }
            assert_eq!((&now.state, now.opened), (&State::Sent, FILED));
        }
        assert_eq!(told, [Step::Ask(why)]);
        // A new reading decides.
        let read = closed(by_change(7), vec![change(7, 600, Some(commit('a')))]).reading();
        let done = step(&now, &read).unwrap();
        let now = now.after(done, &read);
        assert!(matches!(now.state, State::Done(_)));
        assert_eq!(now.unclear, 0);
    }
}

#[test]
fn a_ticket_that_is_closed_or_whose_factory_is_gone_waits_no_longer() {
    let mut over = answers();
    over.asking = Some(Ok(found(1, TicketState::Closed(CloseReason::Done))));
    assert_eq!(over.reading().waits, Some(false));
    over.asking = None;
    assert_eq!(over.reading().waits, Some(false));
    assert_eq!(over.step(), Some(Step::To(State::Withdrawn)));
}

#[test]
fn a_factory_is_gone_when_nothing_can_come_from_it() {
    let mut out_of_settings = answers();
    out_of_settings.listed = false;
    let mut archived = answers();
    archived.facts.as_mut().unwrap().archived = true;
    let mut no_tracker = answers();
    no_tracker.issue = Err(Outcome::NotFound);
    no_tracker.facts.as_mut().unwrap().tracker_on = false;
    let mut both = archived.clone();
    both.issue = Err(Outcome::NotFound);
    for gone in [out_of_settings, archived, no_tracker, both] {
        assert_eq!(gone.reading().asked, Some(Asked::Gone));
        assert_eq!(gone.step(), Some(Step::To(State::Unreachable)));
    }
    // What was closed before the repository was archived still counts.
    let mut done = closed(by_change(7), vec![change(7, 600, Some(commit('a')))]);
    done.facts.as_mut().unwrap().archived = true;
    assert_eq!(done.issue().landed, landed('a'));
    // It does not show the issue, and another failure is no proof.
    let mut unread = answers();
    unread.issue = Err(Outcome::SignedOut);
    unread.facts.as_mut().unwrap().tracker_on = false;
    assert_eq!(unread.reading().asked, None);
}
