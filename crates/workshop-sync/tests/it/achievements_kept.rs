//! The state behind the achievements panel: what one factory's two reads keep
//! when the other fails, when each read was made, and what the gate's answer
//! means. Drawing the cards is the Achievements epic's own work; this is what
//! those readers bring back and hold.

use serde_json::{Value, json};
use workshop_sync::{AchievementsKept as Kept, Closed};

fn history_fixture() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/history.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Ticket `n`, closed as done, as the achievements read gives it.
fn issue(n: u64) -> tehas_ports::WorkItem {
    crate::support::closed_items(&[json!({"__typename": "Issue", "number": n, "title": "x",
        "state": "CLOSED", "stateReason": "COMPLETED"})])
    .remove(0)
}

fn number(i: &tehas_ports::WorkItem) -> u64 {
    workshop_sync::open_work::number_of(&i.ticket.digest.key).unwrap()
}

/// The gate printed the lines of the window, oldest first, and workshop keeps
/// them in that order, each read as a line of tehas history. What the gate's
/// answer must be is gate-client's to check (`factory_history`).
#[test]
fn the_gate_answer_of_a_factory_with_history_is_its_lines() {
    let answer = history_fixture();
    let lines = answer["lines"].as_array().unwrap().clone();
    let kept = crate::support::history_lines(lines, false);
    assert_eq!(kept.lines().len(), 5);
    assert!(!kept.none(), "a factory with history is not one without");
    assert_eq!(kept.failure(), None);
    assert_eq!(kept.unreadable(), 0);
    assert_eq!(kept.lines()[0].issue, 21);
    assert_eq!(kept.lines()[3].kind, factory_api::CycleKind::Plan);
}

/// The window the reads reach back to, and the one the cards cover.
#[test]
fn the_window_reaches_the_day_the_cards_do_not() {
    // The cards cover 7 days; the read reaches a day further so a pull or a
    // history line beside the edge is in hand.
    assert_eq!(workshop_sync::since(1_000_000), 1_000_000 - 8 * 86_400);
    // A clock before the epoch names no window, and the read is refused rather
    // than widened to every issue GitHub has (see `github.rs`).
    assert!(workshop_sync::since(0) < 0);
    assert_eq!(workshop_sync::KEEP_DAYS, 8);
    assert_eq!(workshop_sync::DAYS, 7);
    assert_eq!(
        workshop_sync::KEEP_DAYS,
        workshop_sync::READ_DAYS,
        "the read reaches one day beyond the card window"
    );
}

/// The first pass of a factory, both reads good: what each gave, and when.
#[test]
fn both_reads_of_a_pass_are_kept_with_their_moment() {
    let mut kept = Kept::default();
    kept.set_closed(
        "acme-web",
        Closed::read(vec![issue(1), issue(2)], 500),
        1000,
    );
    kept.set_history(
        "acme-web",
        crate::support::history_lines(vec![json!({"kind": "work", "issue": 1})], false),
        1005,
    );
    let f = kept.factories["acme-web"].clone();
    assert_eq!(f.closed.as_ref().unwrap().issues().len(), 2);
    assert_eq!(f.closed.as_ref().unwrap().since(), Some(500));
    assert_eq!(f.closed.as_ref().unwrap().failure(), None);
    assert_eq!(f.history.as_ref().unwrap().lines().len(), 1);
    assert_eq!(f.closed_at, Some(1000));
    assert_eq!(f.history_at, Some(1005));
    assert!(kept.known("acme-web"));
    assert!(!kept.known("acme-api"), "a factory never read has nothing");
}

/// A failed read keeps the last cards and records the failure and its time:
/// the panel says the read failed and when, not that nothing was done.
#[test]
fn a_failed_read_keeps_the_last_cards_and_records_when() {
    let mut kept = Kept::default();
    kept.set_closed("acme-web", Closed::read(vec![issue(7)], 500), 1000);
    kept.closed_failed("acme-web", "GitHub did not answer".into(), 1600);

    let closed = kept.factories["acme-web"].closed.clone().unwrap();
    assert_eq!(closed.issues().len(), 1, "the last issues are kept");
    assert_eq!(number(&closed.issues()[0]), 7);
    assert_eq!(
        closed.since(),
        Some(500),
        "and so is the window they were read for"
    );
    assert_eq!(
        closed.failure().map(|(w, a)| (w.clone(), *a)),
        Some(("GitHub did not answer".to_owned(), 1600))
    );

    // A second failure keeps the same cards and says when the newest one was.
    kept.closed_failed("acme-web", "again".into(), 2200);
    let closed = kept.factories["acme-web"].closed.clone().unwrap();
    assert_eq!(closed.issues().len(), 1);
    assert_eq!(closed.failure().unwrap().1, 2200);

    // A good read replaces both.
    kept.set_closed("acme-web", Closed::read(vec![issue(8)], 600), 2800);
    let closed = kept.factories["acme-web"].closed.clone().unwrap();
    assert_eq!(number(&closed.issues()[0]), 8);
    assert_eq!(closed.failure(), None);
}

/// The two reads fail apart: a factory whose GitHub read failed still shows
/// the hours its history gave, and the other way round.
#[test]
fn the_two_reads_fail_apart() {
    let mut kept = Kept::default();
    kept.set_closed("acme-web", Closed::read(vec![issue(1)], 500), 1000);
    kept.set_history(
        "acme-web",
        crate::support::history_lines(vec![json!({"kind": "work", "issue": 1})], false),
        1000,
    );

    kept.closed_failed("acme-web", "github is down".into(), 2000);
    let f = kept.factories["acme-web"].clone();
    assert!(f.closed.as_ref().unwrap().failure().is_some());
    assert_eq!(
        f.history.as_ref().unwrap().failure(),
        None,
        "history still reads"
    );
    assert_eq!(f.history.as_ref().unwrap().lines().len(), 1);

    kept.set_closed("acme-web", Closed::read(Vec::new(), 500), 2000);
    kept.history_failed("acme-web", "the gate is down".into(), 2100);
    let f = kept.factories["acme-web"].clone();
    assert_eq!(f.closed.as_ref().unwrap().failure(), None);
    assert!(f.history.as_ref().unwrap().failure().is_some());
    assert!(f.closed.as_ref().unwrap().issues().is_empty());
}

/// A failure before any good read has no cards, and names no window: the
/// panel says nothing rather than a factory that closed nothing since 1970.
#[test]
fn a_failure_of_a_factory_never_read_has_nothing_to_show() {
    let mut kept = Kept::default();
    kept.closed_failed("acme-web", "github is down".into(), 2000);
    kept.history_failed("acme-web", "the gate is down".into(), 2000);
    let f = kept.factories["acme-web"].clone();
    assert!(f.closed.as_ref().unwrap().issues().is_empty());
    assert!(f.history.as_ref().unwrap().lines().is_empty());
    assert_eq!(
        f.closed.as_ref().unwrap().since(),
        None,
        "a read that never worked has no window to name"
    );
    assert!(!f.history.as_ref().unwrap().none());
    assert!(!kept.known("acme-web"));

    // A factory whose history said it has none, though, is known: the panel
    // says so in place of hours.
    kept.set_history(
        "acme-web",
        crate::support::history_lines(Vec::new(), true),
        2100,
    );
    assert!(kept.known("acme-web"));
}

/// A read that worked is always known, even when it gave nothing: the panel
/// has a claim to make - this factory closed nothing, its history printed
/// nothing - and that claim is not the one a broken read can make. A factory
/// whose reads both failed has nothing of its own to draw.
#[test]
fn a_successful_read_of_nothing_is_known_and_a_failed_one_is_not() {
    let mut kept = Kept::default();
    kept.set_closed("acme-web", Closed::read(Vec::new(), 500), 1000);
    kept.set_history(
        "acme-web",
        crate::support::history_lines(Vec::new(), false),
        1000,
    );
    assert!(
        kept.known("acme-web"),
        "an empty read is the truth about a quiet window"
    );

    // A factory whose only reads are failures has nothing to draw, and names
    // no window: the panel says nothing about it rather than a factory that
    // closed nothing since 1970.
    let mut broke = Kept::default();
    broke.closed_failed("acme-api", "github is down".into(), 2000);
    broke.history_failed("acme-api", "the gate is down".into(), 2000);
    assert!(
        !broke.known("acme-api"),
        "a factory never read has nothing of its own"
    );
    assert_eq!(
        broke.factories["acme-api"].closed.as_ref().unwrap().since(),
        None
    );
}

/// A failure of a read that never had a moment of its own takes the failure's
/// time, so the panel can say when the read failed and not nothing.
#[test]
fn a_first_failure_still_says_when_it_was() {
    let mut kept = Kept::default();
    kept.closed_failed("acme-web", "no token".into(), 1600);
    assert_eq!(kept.factories["acme-web"].closed_at, Some(1600));
    kept.history_failed("acme-api", "no gate".into(), 1700);
    assert_eq!(kept.factories["acme-api"].history_at, Some(1700));
    // A later failure does not move the age of a read that has one.
    kept.history_failed("acme-api", "no gate".into(), 1800);
    assert_eq!(kept.factories["acme-api"].history_at, Some(1700));
}

/// Each factory is kept on its own: one factory's read cannot answer for
/// another, and the tabs are per factory.
#[test]
fn each_factory_is_kept_on_its_own() {
    let mut kept = Kept::default();
    kept.set_closed("acme-web", Closed::read(vec![issue(1)], 500), 1000);
    kept.set_history(
        "acme-api",
        crate::support::history_lines(vec![json!({"issue": 2})], false),
        1000,
    );
    assert_eq!(kept.factories.len(), 2);
    assert!(kept.factories["acme-web"].history.is_none());
    assert!(kept.factories["acme-api"].closed.is_none());
    assert!(
        !kept.factories["acme-web"]
            .closed
            .as_ref()
            .unwrap()
            .issues()
            .is_empty()
    );
}

/// The reasons the readers record name a verb or a status, never a request
/// that could carry a token (rule 5).
#[test]
fn a_reason_holds_no_token() {
    let secret = "ghs_s3cr3tvalue";
    let mut kept = Kept::default();
    kept.closed_failed(
        "acme-web",
        "GitHub answered 401 to the closed issues query".into(),
        1,
    );
    kept.history_failed("acme-web", "the gate's factory history exited 77".into(), 1);
    let shown = format!("{:?}", kept.factories);
    assert!(!shown.contains(secret), "{shown}");
    assert!(!shown.contains("Bearer"), "{shown}");
    assert!(shown.contains("closed issues query"), "{shown}");
}
