//! The state behind the achievements panel: what one factory's two reads keep
//! when the other fails, when each read was made, and what the gate's answer
//! means. Drawing the cards is the Achievements epic's own work; this is what
//! those readers bring back and hold.

use foreman::achievements::{self, Closed, Kept, Lines};
use serde_json::{Value, json};

fn history_fixture() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/history.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn issue(n: u64) -> Value {
    json!({"number": n, "stateReason": "COMPLETED"})
}

/// The gate printed the lines of the window, oldest first, and foreman keeps
/// them as it printed them.
#[test]
fn the_gate_answer_of_a_factory_with_history_is_its_lines() {
    let answer = history_fixture();
    let kept = achievements::gate_history(&answer).expect("an answer");
    assert_eq!(kept.lines.len(), 5);
    assert!(!kept.none, "a factory with history is not one without");
    assert_eq!(kept.failed, None);
    assert_eq!(kept.lines[0]["issue"], 21);
    assert_eq!(kept.lines[3]["kind"], "plan");
}

/// A factory whose tehas has no `history` feature, or whose history did not
/// answer, prints `lines: null`: the panel says it has no history, never 0
/// hours. An empty list is different: that is a factory with nothing finished.
#[test]
fn no_history_is_an_answer_of_its_own() {
    let none = achievements::gate_history(&json!({"api": 1, "lines": null})).unwrap();
    assert!(none.none);
    assert!(none.lines.is_empty());

    let empty = achievements::gate_history(&json!({"api": 1, "lines": []})).unwrap();
    assert!(
        !empty.none,
        "an empty window is not a factory with no history"
    );
    assert!(empty.lines.is_empty());
}

/// An answer that is not the gate's answer is a failed read, not a factory
/// with no history: the difference is what the panel says either way. The
/// gate's own API version is part of an answer - as it is for the answer
/// `industry/src/history.rs` reads from the factory - because a wrapper, an
/// older gate or a host fault that prints `lines: null` on exit 1 would
/// otherwise be read as a factory that finished nothing.
#[test]
fn an_answer_that_is_not_the_gate_s_is_no_answer() {
    for not_an_answer in [
        json!({"api": 1}),                  // no `lines` at all
        json!({}),                          // not the gate at all
        json!({"api": 1, "lines": "yes"}),  // not a list
        json!({"api": 1, "lines": 0}),      // not a list
        Value::Array(Vec::new()),           // not an object
        json!({"api": 2, "lines": null}),   // a gate foreman does not speak
        json!({"api": 2, "lines": []}),     // ditto, with lines
        json!({"lines": null}),             // no version at all
        json!({"api": "1", "lines": null}), // a version that is not a number
    ] {
        assert_eq!(
            achievements::gate_history(&not_an_answer),
            None,
            "{not_an_answer} is not an answer"
        );
    }
}

/// The version the gate's answer must name, which is the one `industry`
/// prints and this module's own copy of it. The check is the read's, not a
/// convention: were the copy to drift, every answer would be a failed read and
/// the panel would keep the last lines forever, so the test says what drift
/// costs.
#[test]
fn the_gate_s_answer_names_the_version_foreman_reads() {
    // The number is a copy of `factory_api::API`, read from the crate foreman
    // does not link: were it to drift, every read would be a failed one and the
    // panel would keep its last lines forever. Reading the source is how this
    // test knows without a dependency for one constant.
    let api = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../factory-api/src/lib.rs"
    ))
    .expect("factory-api is there to read");
    let named = api
        .lines()
        .find_map(|l| l.strip_prefix("pub const API: u64 = "))
        .and_then(|v| v.trim_end_matches(';').trim().parse::<u64>().ok())
        .expect("factory-api names the version it speaks");
    assert_eq!(
        achievements::GATE_HISTORY_API,
        named,
        "foreman reads the version factory-api names"
    );
    let kept = achievements::gate_history(&json!({"api": 1, "lines": []})).unwrap();
    assert_eq!(kept.failed, None);
    assert!(
        !kept.none,
        "the version is checked apart from what the lines mean"
    );
}

#[test]
fn the_window_reaches_the_day_the_cards_do_not() {
    // The cards cover 7 days; the read reaches a day further so a pull or a
    // history line beside the edge is in hand.
    assert_eq!(achievements::since(1_000_000), 1_000_000 - 8 * 86_400);
    // A clock before the epoch reaches back as far as a signed second goes;
    // GitHub's window then holds every issue it has, which is the truth.
    assert_eq!(achievements::since(0), -8 * 86_400);
    assert_eq!(achievements::KEEP_DAYS, 8);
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
        Lines::read(vec![json!({"issue": 1})], false),
        1005,
    );
    let f = kept.factories["acme-web"].clone();
    assert_eq!(f.closed.as_ref().unwrap().issues.len(), 2);
    assert_eq!(f.closed.as_ref().unwrap().since, 500);
    assert_eq!(f.closed.as_ref().unwrap().failed, None);
    assert_eq!(f.history.as_ref().unwrap().lines.len(), 1);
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
    assert_eq!(closed.issues.len(), 1, "the last issues are kept");
    assert_eq!(closed.issues[0]["number"], 7);
    assert_eq!(closed.since, 500, "and so is the window they were read for");
    assert_eq!(closed.failed, Some(("GitHub did not answer".into(), 1600)));

    // A second failure keeps the same cards and says when the newest one was.
    kept.closed_failed("acme-web", "again".into(), 2200);
    let closed = kept.factories["acme-web"].closed.clone().unwrap();
    assert_eq!(closed.issues.len(), 1);
    assert_eq!(closed.failed.unwrap().1, 2200);

    // A good read replaces both.
    kept.set_closed("acme-web", Closed::read(vec![issue(8)], 600), 2800);
    let closed = kept.factories["acme-web"].closed.clone().unwrap();
    assert_eq!(closed.issues[0]["number"], 8);
    assert_eq!(closed.failed, None);
}

/// The two reads fail apart: a factory whose GitHub read failed still shows
/// the hours its history gave, and the other way round.
#[test]
fn the_two_reads_fail_apart() {
    let mut kept = Kept::default();
    kept.set_closed("acme-web", Closed::read(vec![issue(1)], 500), 1000);
    kept.set_history(
        "acme-web",
        Lines::read(vec![json!({"issue": 1})], false),
        1000,
    );

    kept.closed_failed("acme-web", "github is down".into(), 2000);
    let f = kept.factories["acme-web"].clone();
    assert!(f.closed.as_ref().unwrap().failed.is_some());
    assert_eq!(
        f.history.as_ref().unwrap().failed,
        None,
        "history still reads"
    );
    assert_eq!(f.history.as_ref().unwrap().lines.len(), 1);

    kept.set_closed("acme-web", Closed::read(Vec::new(), 500), 2000);
    kept.history_failed("acme-web", "the gate is down".into(), 2100);
    let f = kept.factories["acme-web"].clone();
    assert_eq!(f.closed.as_ref().unwrap().failed, None);
    assert!(f.history.as_ref().unwrap().failed.is_some());
    assert!(f.closed.as_ref().unwrap().issues.is_empty());
}

/// A failure before any good read has no cards: `has` says so, so the panel
/// says nothing rather than a factory that finished nothing.
#[test]
fn a_failure_of_a_factory_never_read_has_nothing_to_show() {
    let mut kept = Kept::default();
    kept.closed_failed("acme-web", "github is down".into(), 2000);
    kept.history_failed("acme-web", "the gate is down".into(), 2000);
    let f = kept.factories["acme-web"].clone();
    assert!(f.closed.as_ref().unwrap().issues.is_empty());
    assert!(f.history.as_ref().unwrap().lines.is_empty());
    assert!(!f.closed.as_ref().unwrap().has());
    assert!(!f.history.as_ref().unwrap().has());
    assert!(!kept.known("acme-web"));

    // A factory whose history said it has none, though, is known: the panel
    // says so in place of hours.
    kept.set_history("acme-web", Lines::read(Vec::new(), true), 2100);
    assert!(kept.known("acme-web"));
    assert!(kept.factories["acme-web"].history.as_ref().unwrap().has());
}

/// The panel's "read N ago" is the older of the two reads: neither number is
/// newer than the page's claim.
#[test]
fn the_age_shown_is_the_older_of_the_two_reads() {
    let mut kept = Kept::default();
    assert_eq!(kept.age_of("acme-web"), None, "never read");
    kept.set_closed("acme-web", Closed::read(vec![issue(1)], 500), 1000);
    assert_eq!(kept.age_of("acme-web"), Some(1000));
    kept.set_history("acme-web", Lines::read(vec![json!({})], false), 900);
    assert_eq!(kept.age_of("acme-web"), Some(900), "the older read");
    kept.set_history("acme-web", Lines::read(vec![json!({})], false), 1100);
    assert_eq!(
        kept.age_of("acme-web"),
        Some(1000),
        "the closed issues are older"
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
        Lines::read(vec![json!({"issue": 2})], false),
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
            .issues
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
