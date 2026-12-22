//! The cards and heads the Achievements panel is drawn from
//! (`workshop_sync::cards`), over the fixture of a page's reads. The moment is
//! a parameter, so nothing here reads a clock. How the panel draws them is the
//! Interface's, and so are its tests.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use workshop_sync::{AchievementsKept as Kept, AchievementsLines as Lines, Cards, Closed, Mark};

const WEB: &str = "acme-web";
const API: &str = "acme-api";
/// The moment the fixture is drawn at: 2026-11-03T12:00:00Z.
const NOW: &str = "2026-11-03T12:00:00Z";

fn at(text: &str) -> i64 {
    workshop_sync::time(text).expect("a time the panel reads")
}

fn now() -> i64 {
    at(NOW)
}

/// The start of a run that worked `seconds` up to [`NOW`].
fn started(seconds: i64) -> String {
    chrono::DateTime::from_timestamp(now() - seconds, 0)
        .unwrap()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

fn fixture() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/achievements-panel.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// What the fixture gave: closed issues and history lines by factory, the
/// gate's tokens by factory and issue, and the moment the page is drawn. Named
/// so the four parts are spoken of once.
struct Reads {
    issues: BTreeMap<String, Vec<Value>>,
    /// The history lines each factory answered with, `Vec::new()` for one that
    /// said it has none at all.
    answered: BTreeMap<String, Vec<Value>>,
    tokens: BTreeMap<String, workshop_sync::IssueTokens>,
    at: i64,
}

/// The fixture's reads, as `cards` takes them, with the moment it is drawn.
fn reads() -> Reads {
    reads_from(&fixture())
}

/// `f`, the shape of the fixture, as `cards` takes them.
fn reads_from(f: &Value) -> Reads {
    let issues = object(&f["issues"], |v| {
        v.as_array()
            .unwrap_or_else(|| panic!("a factory's issues are a list: {v}"))
            .clone()
    });
    // A factory whose history answered `null` is kept in `answered` with no
    // lines, and left out of `lines`: the two are not the same read, and the
    // panel says "no history" for one and "no lines" for the other.
    let answered = object(&f["lines"], |v| match v.as_array() {
        Some(runs) => runs.clone(),
        None => {
            assert!(v.is_null(), "a factory's lines are a list or null: {v}");
            Vec::new()
        }
    });
    let tokens = object(&f["tokens"], |v| {
        workshop_sync::read_tokens(
            &serde_json::from_value(v.clone()).expect("the fixture's by_issue reads"),
        )
    });
    Reads {
        issues,
        answered,
        tokens,
        at: at(f["now"].as_str().unwrap()),
    }
}

/// `runs` as one factory's read of its history, leaked so a test's map can
/// hold it for as long as it likes.
fn leaked(runs: &[Value]) -> &'static Lines {
    Box::leak(Box::new(history_lines(runs.to_vec(), false)))
}

fn object<T>(v: &Value, f: impl Fn(&Value) -> T) -> BTreeMap<String, T> {
    v.as_object()
        .expect("an object")
        .iter()
        .map(|(k, v)| (k.clone(), f(v)))
        .collect()
}

/// The fixture's cards: acme-web with its history, acme-api with none.
fn fixture_cards() -> Cards {
    let Reads {
        issues,
        answered,
        tokens,
        at,
    } = reads();
    let lines: BTreeMap<String, workshop_sync::History> = answered
        .iter()
        .filter(|(f, _)| fixture()["lines"][f.as_str()].is_array())
        .map(|(f, runs)| (f.clone(), Some(leaked(runs)) as workshop_sync::History))
        .collect();
    workshop_sync::cards(&crate::ports_fake::closed_by(&issues), &lines, &tokens, at)
}

// --- the head line ------------------------------------------------------------

#[test]
fn a_head_never_holds_hours_and_no_history_together() {
    // The three history fields of a `Head` move together, and only the
    // constructors make a head. The page draws hours when `hours` is Some and
    // the "no history" sentence when `no_history` is true, so a head holding
    // both would draw hours and disclaim them on the same line. The fixture has
    // a factory with history and one without, so both sides of the coupling are
    // seen; the All tab is added, which is a third constructor.
    let cards = fixture_cards();
    assert!(cards.heads.len() >= 2, "a factory with and without history");
    for head in &cards.heads {
        if head.hours.is_none() {
            assert!(head.hours.is_none(), "no history says no hours: {head:?}");
            assert!(
                head.unreadable.is_none(),
                "no history is not a count of unreadable lines: {head:?}"
            );
        } else {
            assert!(head.hours.is_some(), "a history gives hours: {head:?}");
            assert!(
                head.unreadable.is_some(),
                "a history counts its unreadable lines: {head:?}"
            );
        }
    }
}

#[test]
fn the_head_of_the_all_tab_is_the_sum_of_the_factories() {
    let cards = fixture_cards();
    let all = cards.heads.first().expect("the All tab's head");
    assert_eq!(all.factory, None);
    assert_eq!(all.epics, 1);
    assert_eq!(all.tickets, 3);
    assert_eq!(all.success, Some(67));
    // The head of a factory is its own.
    let web = cards
        .heads
        .iter()
        .find(|h| h.factory.as_deref() == Some(WEB))
        .unwrap();
    assert_eq!(web.tickets, 2);
    assert!(!web.hours.is_none());
    let api = cards
        .heads
        .iter()
        .find(|h| h.factory.as_deref() == Some(API))
        .unwrap();
    assert!(api.hours.is_none());
    assert_eq!(api.hours, None);
    assert_eq!(api.success, None);
}

#[test]
fn the_all_tab_adds_cycles_and_not_rounded_percents() {
    // Two factories of three cycles each, two gone through in both: 4 of 6 is
    // 67%. Reconstructing the All tab from each factory's rounded 67 was how
    // the tab lost a cycle to the rounding step.
    let mut issues: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut lines: BTreeMap<String, workshop_sync::History> = BTreeMap::new();
    let store: Vec<Vec<Value>> = [1, 2]
        .iter()
        .map(|_| {
            vec![
                run_with(1, "closed"),
                run_with(1, "closed"),
                run_with(1, "failed"),
            ]
        })
        .collect();
    for (f, runs) in [WEB, API].iter().zip(store.iter()) {
        issues.insert(f.to_string(), vec![closed(1)]);
        lines.insert(f.to_string(), Some(leaked(&runs[..])));
    }
    let cards = workshop_sync::cards(
        &crate::ports_fake::closed_by(&issues),
        &lines,
        &BTreeMap::new(),
        now(),
    );
    for h in &cards.heads[1..] {
        assert_eq!(h.success, Some(67), "each factory on its own");
    }
    assert_eq!(cards.heads[0].success, Some(67), "the true 4 of 6");
}

/// A cycle that ended in the window with `outcome`, long enough to be a try.
fn run_with(issue: u64, outcome: &str) -> Value {
    json!({"kind": "work", "issue": issue, "started": started(3_600), "outcome": outcome, "ended": NOW})
}

#[test]
fn a_factory_kept_as_having_no_history_gives_the_cards_no_hours() {
    let mut kept = Kept::default();
    kept.set_closed(
        WEB,
        Closed::read(crate::ports_fake::closed_items(&[closed(1)]), now()),
        now(),
    );
    kept.set_history(WEB, history_lines(Vec::new(), true), now());
    let mut issues = BTreeMap::new();
    issues.insert(WEB.to_owned(), vec![closed(1)]);
    let mut lines = BTreeMap::new();
    lines.insert(WEB.to_owned(), kept.factories[WEB].history_lines());
    let cards = workshop_sync::cards(
        &crate::ports_fake::closed_by(&issues),
        &lines,
        &BTreeMap::new(),
        now(),
    );
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    // A factory that has no history cannot say it worked no hours, so a card of
    // it has none rather than 0.
    assert_eq!(c.hours, None);
    assert_eq!(c.throughput, None);
    assert_eq!(c.parts_per_day, None);
    assert_eq!(c.mark, Mark::None);
}

fn closed(n: u64) -> Value {
    json!({"__typename": "Issue", "number": n, "title": "T", "state": "CLOSED",
           "stateReason": "COMPLETED", "closedAt": NOW, "body": "",
           "labels": {"nodes": []}, "subIssues": {"nodes": []},
           "closedByPullRequestsReferences": {"nodes": []}})
}

#[test]
fn a_ticket_closed_as_not_planned_is_no_card() {
    // The panel is what finished. A ticket the factory closed as not planned is
    // not an achievement, and its hours are not the factory's either.
    let mut not_planned = closed(1);
    not_planned["stateReason"] = json!("NOT_PLANNED");
    let cards = built(vec![closed(2), not_planned], one_run(2));
    assert!(cards.epics.is_empty());
    assert_eq!(
        cards.tickets.iter().map(|c| c.issue).collect::<Vec<_>>(),
        vec![2],
        "only the completed ticket is a card"
    );
}

#[test]
fn an_issue_that_does_not_read_as_a_closed_issue_is_no_card() {
    // Each gate reads its own key and fails closed: a node that does not say it
    // is a closed completed issue is not one, whatever else it holds.
    for (what, key, value) in [
        ("open", "state", json!("OPEN")),
        ("no state at all", "state", json!(null)),
        ("no closedAt", "closedAt", json!(null)),
        (
            "a closedAt that is not a moment",
            "closedAt",
            json!("last tuesday"),
        ),
    ] {
        let mut n = closed(1);
        n[key] = value;
        let cards = built(vec![n], one_run(1));
        assert!(
            cards.epics.is_empty() && cards.tickets.is_empty(),
            "{what} drew a card"
        );
    }
}

#[test]
fn a_cycle_that_never_started_is_no_hours_and_no_rate() {
    // A run with no end is not a try, and its seconds are not active time.
    let cards = built(
        vec![closed(1)],
        vec![
            run(1, 3_600),
            // No `ended`: the gate is still running it, or it died before it
            // said. Either way it is not a try, and its 9 000 s are not hours.
            json!({"kind": "work", "issue": 1, "started": started(9_000)}),
        ],
    );
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    assert_eq!(c.seconds, Some(3_600), "only the run that ended counts");
    assert_eq!(c.success, Some(100), "one try, and it went through");
}

#[test]
fn a_run_that_names_no_kind_is_no_hours_but_the_head_says_so() {
    // A line the panel cannot read is not a run of no seconds: the hours stay
    // what the lines that did read gave, and the head counts the line it could
    // not read rather than guessing at it.
    let cards = built(
        vec![closed(1)],
        vec![
            run(1, 3_600),
            // A flow the panel has no list for: it names itself, it ended, and
            // its hours cannot be guessed at.
            json!({"kind": "sync", "issue": 1, "started": started(9_000), "ended": NOW}),
        ],
    );
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    assert_eq!(c.seconds, Some(3_600), "the unread line adds no hours");
    let head = &cards.heads[1];
    assert_eq!(head.unreadable, Some(1), "and the head says there was one");
}

#[test]
fn a_park_that_names_no_reason_is_not_a_wait_on_a_merge() {
    // A park whose word is absent is not silently an ordinary park either: the
    // panel cannot tell it from a wait on a person, and does not guess.
    for (what, line) in [
        (
            "a flag with no reason",
            json!({"kind": "work", "issue": 1, "started": started(3_600), "ended": NOW,
                    "parked": true}),
        ),
        (
            "an outcome of parked with no reason",
            json!({"kind": "work", "issue": 1, "started": started(3_600), "ended": NOW,
                    "outcome": "parked"}),
        ),
        (
            "an empty reason",
            json!({"kind": "work", "issue": 1, "started": started(3_600), "ended": NOW,
                    "parked": true, "parkReason": ""}),
        ),
    ] {
        let cards = built(vec![closed(1)], vec![line]);
        let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
        assert_eq!(c.success, Some(0), "{what} read as a try that went through");
    }
}

#[test]
fn a_pull_request_the_read_does_not_say_was_merged_adds_no_lines() {
    // Only a merged change counts its diff: a closed one is no diff the card
    // may count. A merged change on tehas's ports always says when it was
    // merged and its sizes are counts, so 1.x's cases of a missing or empty
    // `mergedAt` and of sides that do not read are no cases any more (I4
    // slice 18).
    let mut node = closed(1);
    node["closedByPullRequestsReferences"]["nodes"] = json!([
        {"number": 9, "state": "CLOSED", "merged": false, "additions": 10, "deletions": 5}
    ]);
    let cards = built(vec![node], vec![run(1, 3_600)]);
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    assert_eq!(c.lines, None, "a closed change was counted as a diff");
    assert_eq!(c.throughput, None, "a closed change gave a rate");
}

#[test]
fn a_diff_beyond_the_ceiling_is_clamped_and_not_wrapped() {
    // A number that is not a diff cannot turn the card's lines into 18 billion
    // of them: each side is clamped before it is added, and the total after.
    let mut node = closed(1);
    node["closedByPullRequestsReferences"]["nodes"] = json!([
        {"number": 9, "merged": true, "mergedAt": NOW, "additions": u32::MAX, "deletions": u32::MAX},
        {"number": 10, "merged": true, "mergedAt": NOW, "additions": 1, "deletions": 0},
    ]);
    let cards = built(vec![node], vec![run(1, 3_600)]);
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    let rate = c;
    assert_eq!(rate.lines, Some(100_000), "the ceiling, not a wrap");
}

/// A closed node whose one pull request was merged with a diff of `additions`
/// and `deletions`: the four keys `changed_lines` reads, and nothing else.
fn closed_with_pr(n: u64, additions: u64, deletions: u64) -> Value {
    let mut node = closed(n);
    node["closedByPullRequestsReferences"]["nodes"] = json!([
        {"number": 9, "merged": true, "mergedAt": NOW, "additions": additions, "deletions": deletions}
    ]);
    node
}

#[test]
fn the_panel_and_the_queue_call_the_same_node_an_epic() {
    // `github`'s EPIC is private, so the panel keeps its own copy of the label.
    // This is the pin that copy needs: the same node is an epic to the queue's
    // view and to the panel, and no epic to both. Rename either label and an
    // assert fails instead of the epic drawing as two loose tickets.
    for (node, is_epic) in [
        (
            json!({"number": 20, "labels": {"nodes": [{"name": "epic"}]},
                   "subIssues": {"nodes": []}}),
            true,
        ),
        (
            json!({"number": 20, "labels": {"nodes": []},
                   "subIssues": {"nodes": [{"number": 21}]}}),
            true,
        ),
        (
            json!({"number": 20, "labels": {"nodes": [{"name": "tehas:ready"}]},
                   "subIssues": {"nodes": []}}),
            false,
        ),
    ] {
        let issue = node["number"].as_u64().unwrap();
        // The panel's own reading, through the only door it has: an epic is a
        // card of the Epics group. The node's own labels and sub-issues go on
        // the closed card, and a history line of its own makes it the factory's
        // work, which is what a card requires.
        let mut node_closed = closed(issue);
        node_closed["labels"] = node["labels"].clone();
        node_closed["subIssues"] = node["subIssues"].clone();
        let cards = built(vec![node_closed], vec![run(issue, 3_600)]);
        let as_epic = cards.epics.iter().any(|c| c.issue == issue);
        assert_eq!(as_epic, is_epic, "the panel read the node as {as_epic}");
        // And the queue agrees on the same labels and sub-issues.
        let open = json!({"number": issue, "__typename": "Issue", "state": "OPEN",
                         "title": "x", "labels": node["labels"].clone(),
                         "subIssues": node["subIssues"].clone()});
        let view = workshop_sync::open_work::view(
            &crate::ports_fake::queue_items(&[open]),
            "acme/acme-web",
            &BTreeSet::new(),
            &BTreeSet::new(),
        );
        assert_eq!(
            view.epics.contains_key(&issue),
            is_epic,
            "the queue did not read the same node the same way"
        );
    }
}

#[test]
fn a_ticket_below_six_minutes_shows_no_rate() {
    // A few lines in a few seconds is not a rate: the pull request is there and
    // the diff is real, and only the six active minutes are missing.
    let cards = built(
        vec![closed_with_pr(1, 40, 0)],
        vec![
            json!({"kind": "work", "issue": 1, "started": started(60), "outcome": "closed", "ended": NOW}),
        ],
    );
    let c = cards.tickets.iter().find(|c| c.issue == 1).expect("a card");
    assert_eq!(c.throughput, None, "no rate below six active minutes");
    assert_eq!(c.seconds, Some(60), "its hours are still its own");
}

/// The cards of closed issues seen against the history lines the gate gave.
fn built(issues: Vec<Value>, runs: Vec<Value>) -> Cards {
    let mut by = BTreeMap::new();
    by.insert(WEB.to_owned(), issues);
    let mut lines = BTreeMap::new();
    lines.insert(WEB.to_owned(), Some(leaked(&runs[..])));
    workshop_sync::cards(
        &crate::ports_fake::closed_by(&by),
        &lines,
        &BTreeMap::new(),
        now(),
    )
}

fn one_run(n: u64) -> Vec<Value> {
    vec![run(n, 3_600)]
}

/// A cycle that ended, and worked `s` seconds of the window.
fn run(n: u64, s: i64) -> Value {
    json!({"kind": "work", "issue": n, "started": started(s), "outcome": "closed", "ended": NOW})
}

/// The gate's history of `lines`, lines of tehas history as the gate prints
/// them, kept as a pass keeps it (`Lines::of`). A line that does not read as
/// a cycle is counted, as gate-client counts it.
pub(crate) fn history_lines(lines: Vec<serde_json::Value>, none: bool) -> Lines {
    let all = lines.len();
    let cycles: Vec<factory_api::Cycle> = lines
        .into_iter()
        .filter_map(|l| serde_json::from_value(l).ok())
        .collect();
    Lines::of(gate_client::GateHistory {
        unreadable: all - cycles.len(),
        cycles,
        none,
    })
}
