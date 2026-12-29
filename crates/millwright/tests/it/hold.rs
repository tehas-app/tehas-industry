//! A person's hold on GitHub keeps the millwright's hands off an issue: no
//! retry, no first ready, no ready as an epic's part, until a `tehas:ready`
//! comes after the hold.

use std::collections::BTreeSet;

use millwright::facts::{self, Factory, Read, Skip};
use millwright::marker::Action;
use millwright::{hold_line, live};
use tehas_ports::{BlueprintNo, MarkName, Marker, MarkerKind, MarkerWord, ParkMarker, Sha256};

use super::item::{self, Comment, Event, EventKind, Issue};

fn factory() -> Factory {
    Factory {
        project: "tehas".into(),
        repo: "tehas-app/tehas-factory".into(),
        bot: "tehas-bot".into(),
        me: "tehas-millwright".into(),
        allowed: vec!["alice".into()],
        bot_id: Some(tehas_ports::AccountId::new("id-tehas-bot")),
        needs_spec: false,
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
    event(
        EventKind::Labeled(item::word(&facts::APPROVE)),
        actor,
        minute,
    )
}

fn unready(actor: &str, minute: u32) -> Event {
    event(
        EventKind::Unlabeled(item::word(&facts::APPROVE)),
        actor,
        minute,
    )
}

/// The word the site names the parked state with: the label a fixture
/// gives when it means a stop waiting for a person.
fn parked_word() -> String {
    item::word(&facts::NEEDS_PERSON)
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
    let mut p = ParkMarker::new(
        BlueprintNo::new(issue).expect("a blueprint number"),
        Sha256::new(&sig).expect("a park signature"),
    );
    p.step = MarkerWord::new("gate").expect("a word");
    p.kind = MarkerWord::new("test").expect("a word");
    let text = format!(
        "The cycle stopped.\n<!-- tehas:park issue={issue} step=gate kind=test provider=0 sig={sig} -->"
    );
    item::marked(&text, &[Marker::Park(p)]);
    text
}

fn issue(labels: &[String], events: Vec<Event>, comments: Vec<Comment>) -> Issue {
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
        &[parked_word()],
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
    facts::read(&item::item(i, &factory()), &factory(), &BTreeSet::new())
}

#[test]
fn a_held_issue_is_never_readied_by_the_millwright() {
    // Retry: a parked issue a person approved, held since its park.
    let retry = parked_and_held();
    assert!(matches!(read(&retry), Read::Skip(Skip::Held)));
    let h = live(&item::item(&retry, &factory())).expect("held");
    assert_eq!(h.by, "alice");
    assert_eq!(h.reason, "wait for the design");
    assert_eq!(hold_line(7, &h), "held #7 by=alice wait for the design");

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
    assert!(live(&item::item(&feed, &factory())).is_some());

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
    let h = live(&item::item(&part, &factory())).expect("held");
    assert_eq!(h.waited_on, vec![6]);
}

#[test]
fn a_released_issue_is_readied_again_as_before() {
    // alice released it at :30 with a ready; the cycle parked again at :40.
    let mut i = parked_and_held();
    i.events.push(ready("alice", 30));
    // Another way than the first park, so the millwright may retry it.
    i.comments.push(said(103, "tehas-bot", 40, &park(7, 'b')));
    assert_eq!(live(&item::item(&i, &factory())), None);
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
    assert!(live(&item::item(&i, &factory())).is_some());
}

/// A program's `tehas:ready` is no person's word, so the hold stands.
#[test]
fn a_ready_of_an_app_does_not_release_a_hold() {
    let mut i = parked_and_held();
    i.events.push(ready("tehas-bot", 30));
    assert!(live(&item::item(&i, &factory())).is_some());
}

/// Anyone who may comment may hold in their own name, so a hold in another's
/// name holds as its author's, and says so (#1269).
#[test]
fn a_hold_in_another_s_name_holds_as_its_author_s() {
    let i = issue(
        &[parked_word()],
        vec![ready("alice", 1)],
        vec![
            said(100, "tehas-bot", 10, &park(7, 'a')),
            said(101, "mallory", 20, &hold_comment("alice", "x", &[])),
        ],
    );
    let h = live(&item::item(&i, &factory())).expect("held");
    assert_eq!(h.by, "mallory");
    assert!(h.reason.contains("names alice"), "{}", h.reason);
    assert!(matches!(read(&i), Read::Skip(Skip::Held)));
}

/// A hold whose rest does not read holds, as a hold whose time does not
/// read does: one polarity (#1269). The marker object says what does not
/// read; no marker text is read anywhere.
#[test]
fn a_hold_that_does_not_read_holds() {
    let rest = queue::ticket::hold_marker("alice", &[]);
    let mut time = queue::ticket::hold_marker("alice", &[]);
    if let Marker::Project { fields, .. } = &mut time {
        fields.push((
            queue::ticket::HOLD_WAITED_ON.to_owned(),
            "not a number".to_owned(),
        ));
    }
    let no_name = queue::ticket::hold_marker("", &[]);
    let unreadable = Marker::Unreadable {
        kind: MarkerKind::Project(MarkName::new(queue::ticket::HOLD).expect("a mark name")),
    };
    for (body, marker) in [
        ("The person's words, in another shape.", rest),
        ("Held by alice: x, but its time does not read.", time),
        ("Held by alice: x, but its marker names nobody.", no_name),
        (
            "Held by alice: x, but its wrapper does not read.",
            unreadable,
        ),
    ] {
        item::marked(body, &[marker]);
        let i = issue(
            &[parked_word()],
            vec![ready("alice", 1)],
            vec![
                said(100, "tehas-bot", 10, &park(7, 'a')),
                said(101, "alice", 20, body),
            ],
        );
        let h = live(&item::item(&i, &factory())).expect(body);
        assert!(hold_line(7, &h).contains("does not read"), "{body:?}");
        assert!(matches!(read(&i), Read::Skip(Skip::Held)), "{body:?}");
    }
}

#[test]
fn a_hold_edited_by_someone_else_is_not_a_hold() {
    let mut i = parked_and_held();
    i.comments[1].editor = Some("mallory".into());
    i.comments[1].edited_at = Some(t(25));
    assert_eq!(live(&item::item(&i, &factory())), None);
    i.comments[1].editor = Some("alice".into());
    assert!(live(&item::item(&i, &factory())).is_some());
}

#[test]
fn a_comment_that_only_mentions_the_marker_is_not_a_hold() {
    let i = issue(
        &[parked_word()],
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
    assert_eq!(live(&item::item(&i, &factory())), None);
}

/// A hold comment as the workshop posts it: queue's words, and its hold
/// marker given as a site's read gives it, through [`item::marked`].
fn hold_comment(by: &str, reason: &str, waited_on: &[u64]) -> String {
    let (text, marker) = queue::ticket::hold(by, reason, waited_on);
    item::marked(&text, &[marker]);
    text
}
