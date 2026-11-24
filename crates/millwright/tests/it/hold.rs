//! A person's hold on GitHub keeps the millwright's hands off an issue: no
//! retry, no first ready, no ready as an epic's part, until a `tehas:ready`
//! comes after the hold.

use std::collections::BTreeSet;

use millwright::facts::{self, Comment, Event, EventKind, Factory, Issue, Read, Skip};
use millwright::hold;
use millwright::marker::Action;

fn factory() -> Factory {
    Factory {
        project: "tehas".into(),
        repo: "tehas-app/tehas-factory".into(),
        bot: "tehas-bot".into(),
        me: "tehas-millwright".into(),
        allowed: vec!["alice".into()],
        control: 1,
    }
}

fn t(minute: u32) -> String {
    format!("2026-11-05T10:{minute:02}:00Z")
}

fn event(kind: EventKind, actor: &str, minute: u32) -> Event {
    Event {
        kind,
        actor: actor.into(),
        at: t(minute),
    }
}

fn ready(actor: &str, minute: u32) -> Event {
    event(EventKind::Labeled(facts::READY.into()), actor, minute)
}

fn unready(actor: &str, minute: u32) -> Event {
    event(EventKind::Unlabeled(facts::READY.into()), actor, minute)
}

fn said(id: u64, author: &str, minute: u32, body: &str) -> Comment {
    Comment {
        id,
        author: author.into(),
        at: t(minute),
        edited_at: None,
        editor: None,
        body: body.into(),
    }
}

fn park(issue: u64, sig: char) -> String {
    let sig = sig.to_string().repeat(64);
    format!(
        "The cycle stopped.\n<!-- tehas:park issue={issue} step=gate kind=test provider=0 sig={sig} -->"
    )
}

fn issue(labels: &[&str], events: Vec<Event>, comments: Vec<Comment>) -> Issue {
    Issue {
        number: 7,
        open: true,
        title: "Add the export button".into(),
        body: "Add a button that exports the table as CSV.".into(),
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        edited_at: None,
        events,
        comments,
    }
}

/// Approved by alice at :01, parked at :10, held by alice at :20, which took
/// `tehas:ready` off.
fn parked_and_held() -> Issue {
    issue(
        &[facts::PARKED],
        vec![ready("alice", 1), unready("alice", 20)],
        vec![
            said(100, "tehas-bot", 10, &park(7, 'a')),
            said(
                101,
                "alice",
                20,
                &hold_comment("alice", "wait for the design", &[]),
            ),
        ],
    )
}

fn read(i: &Issue) -> Read {
    facts::read(i, &factory(), &BTreeSet::new())
}

#[test]
fn a_held_issue_is_never_readied_by_the_millwright() {
    // Retry: a parked issue a person approved, held since its park.
    let retry = parked_and_held();
    assert!(matches!(read(&retry), Read::Skip(Skip::Held)));
    let h = hold::live(&retry).unwrap().expect("held");
    assert_eq!(h.by, "alice");
    assert_eq!(h.reason, "wait for the design");
    assert_eq!(hold::line(7, &h), "held #7 by=alice wait for the design");

    // Feed: an issue a person wrote and held, never readied.
    let feed = issue(
        &[],
        vec![],
        vec![said(
            101,
            "alice",
            5,
            &hold_comment("alice", "not yet", &[]),
        )],
    );
    assert!(hold::live(&feed).unwrap().is_some());

    // An epic's part: queued behind an earlier part, then held, which took
    // ready and blocked off and kept what it waited on.
    let part = issue(
        &[],
        vec![
            ready("alice", 1),
            unready("alice", 30),
            event(EventKind::Unlabeled("tehas:blocked".into()), "alice", 30),
        ],
        vec![said(
            102,
            "alice",
            30,
            &hold_comment("alice", "redo the plan", &[6]),
        )],
    );
    let h = hold::live(&part).unwrap().expect("held");
    assert_eq!(h.waited_on, vec![6]);
}

#[test]
fn a_released_issue_is_readied_again_as_before() {
    // alice released it at :30 with a ready; the cycle parked again at :40.
    let mut i = parked_and_held();
    i.events.push(ready("alice", 30));
    // Another way than the first park, so the millwright may retry it.
    i.comments.push(said(103, "tehas-bot", 40, &park(7, 'b')));
    assert_eq!(hold::live(&i).unwrap(), None);
    match read(&i) {
        Read::Decide(f) => {
            assert_eq!(f.starts, 0);
            assert!(f.actions.contains(&Action::Retry));
        }
        Read::Skip(s) => panic!("skipped: {s:?}"),
    }
}

#[test]
fn a_ready_before_the_hold_does_not_release_it() {
    let mut i = parked_and_held();
    i.events.push(ready("alice", 19));
    assert!(hold::live(&i).unwrap().is_some());
}

/// Anyone who may comment may hold in their own name, so a hold in another's
/// name holds as its author's, and says so (#1269).
#[test]
fn a_hold_in_another_s_name_holds_as_its_author_s() {
    let i = issue(
        &[facts::PARKED],
        vec![ready("alice", 1)],
        vec![
            said(100, "tehas-bot", 10, &park(7, 'a')),
            said(101, "mallory", 20, &hold_comment("alice", "x", &[])),
        ],
    );
    let h = hold::live(&i).unwrap().expect("held");
    assert_eq!(h.by, "mallory");
    assert!(h.reason.contains("names alice"), "{}", h.reason);
    assert!(matches!(read(&i), Read::Skip(Skip::Held)));
}

/// A hold whose rest does not read holds, as a hold whose time does not
/// read does: one polarity (#1269).
#[test]
fn a_hold_that_does_not_read_holds() {
    for body in [
        "<!-- industry:hold by=alice -->",
        "\n<!-- industry:hold by=alice -->\nHeld by alice: x",
        "> <!-- industry:hold by=alice -->\n> Held by alice: x",
    ] {
        let i = issue(
            &[facts::PARKED],
            vec![ready("alice", 1)],
            vec![
                said(100, "tehas-bot", 10, &park(7, 'a')),
                said(101, "alice", 20, body),
            ],
        );
        let h = hold::live(&i).unwrap().expect(body);
        assert!(hold::line(7, &h).contains("does not read"), "{body:?}");
        assert!(matches!(read(&i), Read::Skip(Skip::Held)), "{body:?}");
    }
}

#[test]
fn a_hold_edited_by_someone_else_is_not_a_hold() {
    let mut i = parked_and_held();
    i.comments[1].editor = Some("mallory".into());
    i.comments[1].edited_at = Some(t(25));
    assert_eq!(hold::live(&i).unwrap(), None);
    i.comments[1].editor = Some("alice".into());
    assert!(hold::live(&i).unwrap().is_some());
}

#[test]
fn a_hold_whose_time_does_not_read_counts_as_held() {
    // Even with a ready after it: the hold cannot be shown to be older.
    let mut i = parked_and_held();
    i.comments[1].at = "yesterday".into();
    i.events.push(ready("alice", 30));
    assert!(hold::live(&i).is_err());
    assert!(matches!(read(&i), Read::Skip(Skip::Held)));
}

#[test]
fn a_comment_that_only_mentions_the_marker_is_not_a_hold() {
    let i = issue(
        &[facts::PARKED],
        vec![ready("alice", 1)],
        vec![
            said(100, "tehas-bot", 10, &park(7, 'a')),
            said(
                101,
                "alice",
                20,
                &format!("Quoting:\n{}", hold_comment("alice", "x", &[])),
            ),
        ],
    );
    assert_eq!(hold::live(&i).unwrap(), None);
}

/// A hold comment as the workshop posts it: queue's hold, written in by
/// the adapter's words, as a 1.0.x install wrote it too.
fn hold_comment(by: &str, reason: &str, waited_on: &[u64]) -> String {
    let (text, marker) = queue::ticket::hold(by, reason, waited_on);
    github_client::legacy::write(&text, &[marker]).unwrap()
}
