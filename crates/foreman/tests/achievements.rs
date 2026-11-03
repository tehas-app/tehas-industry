//! The achievements cards: the rules of the design's "What counts" and "The
//! card", on the two reads of `tests/fixtures/achievements.json` and on
//! history built here. Pure: the moment the panel is drawn is a parameter,
//! and nothing here reads a file, a clock or the network.

use std::collections::BTreeMap;

use foreman::achievements::{self, Cards, History, IssueTokens, Mark, Tokens};
use serde_json::{Value, json};

/// The fixture's window: 2026-11-03T12:00:00Z.
fn at(text: &str) -> i64 {
    achievements::time(text).unwrap()
}

fn now() -> i64 {
    at("2026-11-03T12:00:00Z")
}

fn fixture() -> Value {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/achievements.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The fixture's three reads, as `cards` takes them. The lines are leaked
/// so they can be borrowed by the map, which is what a test may do.
fn fixture_reads() -> (
    BTreeMap<String, Vec<Value>>,
    BTreeMap<String, History<'static>>,
    IssueTokensByFactory,
    i64,
) {
    let f = fixture();
    let issues: BTreeMap<String, Vec<Value>> = object(&f["issues"], |v| {
        v.as_array()
            .unwrap_or_else(|| panic!("issues are lists of nodes: {v}"))
            .clone()
    });
    let mut lines: BTreeMap<String, History> = BTreeMap::new();
    for (factory, v) in object_value(&f["lines"]) {
        let history = match v.as_array() {
            Some(runs) => {
                Some(Box::leak(runs.clone().into_boxed_slice()) as &'static [Value]) as History
            }
            None => {
                assert!(
                    v.is_null(),
                    "{factory}: a factory's lines are a list or null"
                );
                None
            }
        };
        lines.insert(factory.clone(), history);
    }
    let tokens: IssueTokensByFactory = object(&f["tokens"], |v| {
        object_value(v)
            .iter()
            .map(|(n, t)| {
                (
                    n.parse().unwrap(),
                    Tokens {
                        input: t["input"].as_u64().unwrap(),
                        output: t["output"].as_u64().unwrap(),
                    },
                )
            })
            .collect()
    });
    (issues, lines, tokens, at(f["now"].as_str().unwrap()))
}

type IssueTokensByFactory = BTreeMap<String, IssueTokens>;

fn object<T>(v: &Value, f: impl Fn(&Value) -> T) -> BTreeMap<String, T> {
    object_value(v)
        .iter()
        .map(|(k, v)| (k.clone(), f(v)))
        .collect()
}

fn object_value(v: &Value) -> &serde_json::Map<String, Value> {
    v.as_object().expect("an object")
}

fn draw() -> Cards {
    let (issues, lines, tokens, now) = fixture_reads();
    achievements::cards(&issues, &lines, &tokens, now)
}

/// The card of `issue`, as the panel-to-be would read it.
fn card(cards: &Cards, issue: u64) -> Value {
    let found = cards
        .epics
        .iter()
        .chain(&cards.tickets)
        .find(|c| c.issue == issue)
        .unwrap_or_else(|| {
            panic!(
                "no card for #{issue}: epics {:?}, tickets {:?}",
                cards.epics.iter().map(|c| c.issue).collect::<Vec<u64>>(),
                cards.tickets.iter().map(|c| c.issue).collect::<Vec<u64>>()
            )
        });
    json!({
        "factory": found.factory, "epic": found.epic, "title": found.title,
        "description": found.description, "closedAt": found.closed_at,
        "parts": found.parts, "partsDone": found.parts_done,
        "hours": found.hours, "seconds": found.seconds,
        "throughput": found.throughput, "lines": found.lines,
        "partsPerDay": found.parts_per_day, "success": found.success,
        "mark": found.mark.word(), "tokens": found.tokens,
    })
}

fn of(cards: &Cards, issue: u64) -> Value {
    card(cards, issue)
}

fn numbers(cards: &Cards) -> (Vec<u64>, Vec<u64>) {
    (
        cards.epics.iter().map(|c| c.issue).collect(),
        cards.tickets.iter().map(|c| c.issue).collect(),
    )
}

/// One history line, as `factory history` prints it. `extra` adds the keys
/// of a run that ended: `seconds`, `parked`, `parkReason`, `failureKind`.
fn run(kind: &str, issue: u64, started: &str, ended: &str, extra: Value) -> Value {
    let mut line = json!({"kind": kind, "issue": issue, "started": started, "ended": ended});
    merge(&mut line, extra);
    line
}

/// `extra`'s keys over `v`.
fn merge(v: &mut Value, extra: Value) {
    if let Some(map) = extra.as_object() {
        for (k, value) in map {
            v[k] = value.clone();
        }
    }
}

/// A run of a whole hour on 2 November, with `extra` over the defaults.
fn hour(issue: u64, extra: Value) -> Value {
    run(
        "work",
        issue,
        "2026-11-02T06:00:00Z",
        "2026-11-02T07:00:00Z",
        extra,
    )
}

/// A closed issue with `extra` over the defaults.
fn closed(n: u64, extra: Value) -> Value {
    let mut issue = json!({"__typename": "Issue", "number": n,
        "title": format!("Issue {n}"), "state": "CLOSED", "stateReason": "COMPLETED",
        "closedAt": "2026-11-02T09:00:00Z", "body": "A paragraph.\n",
        "labels": {"nodes": []}});
    merge(&mut issue, extra);
    issue
}

/// A closed epic with these parts.
fn epic(n: u64, parts: &[u64]) -> Value {
    let nodes: Vec<Value> = parts.iter().map(|p| json!({"number": p})).collect();
    closed(
        n,
        json!({"labels": {"nodes": [{"name": "epic"}]}, "subIssues": {"nodes": nodes}}),
    )
}

/// One factory named `web` with these lines, as a card's history.
fn history(runs: Vec<Value>) -> BTreeMap<String, History<'static>> {
    let kept: &'static [Value] = Box::leak(runs.into_boxed_slice());
    [("web".to_owned(), Some(kept))].into_iter().collect()
}

fn none_history() -> BTreeMap<String, History<'static>> {
    [("web".to_owned(), None)].into_iter().collect()
}

fn one_issue(nodes: Vec<Value>) -> BTreeMap<String, Vec<Value>> {
    [("web".to_owned(), nodes)].into_iter().collect()
}

fn no_tokens() -> IssueTokensByFactory {
    BTreeMap::new()
}

/// The tokens `by_issue` records for one factory, as `cards` takes them:
/// only the issues named here have a tokens line.
fn tokens_of(rows: impl IntoIterator<Item = (u64, Tokens)>) -> IssueTokensByFactory {
    [("web".to_owned(), rows.into_iter().collect())]
        .into_iter()
        .collect()
}

// --- what counts -------------------------------------------------------

/// A head as the tests read it: tab, counts, hours, success, tokens.
type HeadRow = (
    Option<String>,
    usize,
    usize,
    Option<f64>,
    Option<u8>,
    Option<Tokens>,
);

/// A head without its tokens, for the tests that say nothing about them.
type HeadRowNoTokens = (Option<String>, usize, usize, Option<f64>, Option<u8>);

#[test]
fn the_fixture_draws_its_epics_tickets_and_heads() {
    let cards = draw();
    assert_eq!(
        numbers(&cards),
        (vec![100, 109], vec![103, 200, 101, 110, 102]),
        "#104 was not planned, #105 closed before the window, #106 is open, \
         and #107 was closed by hand with no factory time"
    );
    let heads: Vec<HeadRow> = cards
        .heads
        .iter()
        .map(|h| {
            (
                h.factory.clone(),
                h.epics,
                h.tickets,
                h.hours,
                h.success,
                h.tokens,
            )
        })
        .collect();
    // The window's runs: 1800 + 10800 + 10800 + 5400 + 60 + 3600 + 3600 s of
    // a cycle or a planning turn, 36000 s = 10.0 h; the `walk` line names no
    // flow the panel can read and counts nothing, and the run on #901 ended
    // before the window. Of its 5 cycles, 4 went through.
    assert_eq!(
        heads[0],
        (
            None,
            2,
            6,
            Some(10.0),
            Some(80),
            Some(Tokens {
                input: 2340,
                output: 610
            })
        ),
        "the All tab: {heads:?}"
    );
    assert_eq!(
        heads[1],
        (Some("tehas-api".to_owned()), 0, 1, None, None, None),
        "a factory whose history did not answer has no hours and no success, never 0"
    );
    assert_eq!(
        heads[2],
        (
            Some("tehas-web".to_owned()),
            2,
            5,
            Some(10.0),
            Some(80),
            Some(Tokens {
                input: 2340,
                output: 610
            })
        )
    );
}

#[test]
fn an_issue_closed_by_hand_with_no_factory_time_is_no_card() {
    let cards = draw();
    let (_, tickets) = numbers(&cards);
    assert!(!tickets.contains(&107), "#107 has no run: {tickets:?}");
}

#[test]
fn a_part_planned_by_its_epic_is_the_factorys_work_too() {
    let cards = draw();
    let c = of(&cards, 110);
    // A ticket is made of its own cycles and planning turns only: the epic's
    // turn is the epic's hour, and the epic's card sums its parts on top of
    // it. A part is a card because its epic was planned, not for its hours.
    assert_eq!(c["hours"], json!("0.0 h"), "no run of its own");
    assert_eq!(c["throughput"], json!(null), "no active time is no rate");
    // `by_issue` keys tokens by issue, and the only row here is 101's: the
    // plan turn it carries names 109, but the tokens belong to 101.
    assert_eq!(
        c["tokens"],
        json!({"input": 300, "output": 100}),
        "its own row of by_issue"
    );
    assert_eq!(c["success"], json!(null), "a planning turn is no try");
    assert_eq!(
        c["mark"],
        json!(null),
        "and so no mark, only the percent alone"
    );
}

#[test]
fn a_ticket_is_not_read_as_its_epics_sum_but_an_epic_reads_his_parts() {
    let c = of(&draw(), 109);
    assert_eq!(c["epic"], json!(true));
    assert_eq!(c["parts"], json!([110]));
    assert_eq!(c["partsDone"], json!(1));
    assert_eq!(c["hours"], json!("1.0 h"), "its own planning turn");
    // The design divides an epic's parts by its active hours: 1 part in 1
    // active hour is 24 parts to a day.
    assert_eq!(c["partsPerDay"], json!("24 parts/day"));
    assert_eq!(
        c["tokens"],
        json!({"input": 300, "output": 100}),
        "the sum over its parts, the only ones with tokens"
    );
}

#[test]
fn an_epic_sums_its_parts_hours_rate_and_tokens() {
    let c = of(&draw(), 100);
    assert_eq!(c["parts"], json!([101, 102]));
    assert_eq!(c["partsDone"], json!(2), "both parts closed as completed");
    // Its own planning turn (1800 s) over both parts' cycles (27000 s); the
    // `walk` line on the epic is a flow the panel cannot name and counts
    // nothing.
    assert_eq!(c["hours"], json!("8.0 h"));
    assert_eq!(c["seconds"], json!(28800));
    // Its own merged pull requests: 700 + 300, the unmerged one left out.
    assert_eq!(c["throughput"], json!("125 lines/h"));
    assert_eq!(c["lines"], json!(1000));
    // The design divides an epic's parts by its active hours: 2 parts in 8
    // active hours is 6 parts to a day.
    assert_eq!(c["partsPerDay"], json!("6.0 parts/day"));
    // Its part #101 ran twice, one park on a review, and #102 once, and the
    // epic ran no cycle of its own: 2 of 3 went through.
    assert_eq!(c["success"], json!(67), "2 of its 3 cycles");
    assert_eq!(c["mark"], json!("Silver"));
    assert_eq!(
        c["tokens"],
        json!({"input": 2000, "output": 500}),
        "the sum over the parts, all of which have tokens"
    );
}

#[test]
fn a_ticket_shows_its_own_hours_and_rate() {
    let c = of(&draw(), 101);
    assert_eq!(c["epic"], json!(false));
    // Its own two cycles: the design gives a ticket the sum of its own
    // cycles and planning turns, and an epic's planning turn belongs to the
    // epic, which sums its parts on top of it.
    assert_eq!(c["hours"], json!("6.0 h"));
    assert_eq!(
        c["throughput"],
        json!("50 lines/h"),
        "300 lines in 6 active hours"
    );
    assert_eq!(c["lines"], json!(300));
    assert_eq!(
        c["partsPerDay"],
        json!(null),
        "only an epic has a parts rate"
    );
    assert_eq!(c["success"], json!(50), "one of its two cycles");
    assert_eq!(c["mark"], json!("Bronze"));
    // Its two cycles are one ticket: the tokens of #101 once, not once a
    // cycle.
    assert_eq!(c["tokens"], json!({"input": 1200, "output": 300}));
}

#[test]
fn an_unnamed_kind_counts_no_hours_and_no_cycles() {
    let (issues, tokens) = (one_issue(vec![closed(1, json!({}))]), no_tokens());
    let lines = history(vec![run(
        "walk",
        1,
        "2026-11-02T06:00:00Z",
        "2026-11-02T08:00:00Z",
        json!({"seconds": 7200}),
    )]);
    let cards = achievements::cards(&issues, &lines, &tokens, now());
    assert_eq!(
        numbers(&cards),
        (vec![], vec![]),
        "a run the panel cannot name is no factory time either"
    );
    let head = cards.heads.iter().find(|h| h.factory.is_some()).unwrap();
    assert_eq!(head.hours, Some(0.0));
    assert_eq!(head.success, None);
}

#[test]
fn a_run_outside_the_window_is_left_out_of_the_head() {
    let (issues, tokens) = (one_issue(vec![closed(1, json!({}))]), no_tokens());
    let lines = history(vec![
        run(
            "work",
            1,
            "2026-10-01T06:00:00Z",
            "2026-10-01T09:00:00Z",
            json!({}),
        ),
        hour(1, json!({})),
    ]);
    let cards = achievements::cards(&issues, &lines, &tokens, now());
    let head = cards.heads.iter().find(|h| h.factory.is_some()).unwrap();
    assert_eq!(
        head.hours,
        Some(1.0),
        "only the run that ended in the window"
    );
    assert_eq!(head.success, Some(100), "and only its cycle");
}

#[test]
fn the_window_is_seven_days_of_closed_at_inclusive_of_its_first_second() {
    let (issues, tokens) = (
        one_issue(vec![
            closed(1, json!({"closedAt": "2026-10-27T12:00:00Z"})),
            closed(2, json!({"closedAt": "2026-10-27T11:59:59Z"})),
        ]),
        no_tokens(),
    );
    let lines = history(vec![hour(1, json!({})), hour(2, json!({}))]);
    let cards = achievements::cards(&issues, &lines, &tokens, now());
    assert_eq!(
        numbers(&cards),
        (vec![], vec![1]),
        "the 7 days begin at the first second of {}",
        now() - achievements::DAYS * 86_400
    );
}

#[test]
fn a_card_of_a_factory_without_history_has_no_hours_and_no_rate() {
    let (issues, tokens) = (one_issue(vec![closed(1, json!({}))]), no_tokens());
    let cards = achievements::cards(&issues, &none_history(), &tokens, now());
    let c = of(&cards, 1);
    assert_eq!(
        (
            c["hours"].clone(),
            c["seconds"].clone(),
            c["throughput"].clone(),
            c["lines"].clone(),
            c["success"].clone(),
            c["mark"].clone(),
            c["tokens"].clone()
        ),
        (
            json!(null),
            json!(null),
            json!(null),
            json!(null),
            json!(null),
            json!(null),
            json!(null)
        ),
        "the panel says it has no history; it never says 0"
    );
}

// --- the card's lines --------------------------------------------------

#[test]
fn below_six_minutes_a_card_shows_no_rate() {
    let (issues, tokens) = (one_issue(vec![closed(1, json!({}))]), no_tokens());
    let lines = history(vec![run(
        "work",
        1,
        "2026-11-02T06:00:00Z",
        "2026-11-02T06:05:59Z",
        json!({"outcome": "closed"}),
    )]);
    let cards = achievements::cards(&issues, &lines, &tokens, now());
    let c = of(&cards, 1);
    assert_eq!(c["hours"], json!("0.1 h"));
    assert_eq!(
        c["throughput"],
        json!(null),
        "a rate of five minutes is not a rate"
    );
    assert_eq!(c["lines"], json!(null), "and no lines under it");
    assert_eq!(c["success"], json!(100));
    assert_eq!(c["mark"], json!("Gold"));
}

#[test]
fn a_rate_is_whole_at_ten_and_one_decimal_below() {
    let many = json!({"closedByPullRequestsReferences": {"nodes": [
        {"merged": true, "mergedAt": "2026-11-02T08:00:00Z", "additions": 1000, "deletions": 0}
    ]}});
    let issues = one_issue(vec![closed(1, many)]);
    let lines = history(vec![hour(1, json!({}))]);
    let cards = achievements::cards(&issues, &lines, &no_tokens(), now());
    assert_eq!(
        of(&cards, 1)["throughput"],
        json!("1000 lines/h"),
        "whole at 10 or more"
    );

    let ten = json!({"closedByPullRequestsReferences": {"nodes": [
        {"merged": true, "mergedAt": "2026-11-02T08:00:00Z", "additions": 10, "deletions": 0}
    ]}});
    let issues = one_issue(vec![closed(1, ten)]);
    let cards = achievements::cards(&issues, &lines, &no_tokens(), now());
    assert_eq!(of(&cards, 1)["throughput"], json!("10 lines/h"));

    let few = json!({"closedByPullRequestsReferences": {"nodes": [
        {"merged": true, "mergedAt": "2026-11-02T08:00:00Z", "additions": 4, "deletions": 1}
    ]}});
    let issues = one_issue(vec![closed(1, few)]);
    let cards = achievements::cards(&issues, &lines, &no_tokens(), now());
    assert_eq!(
        of(&cards, 1)["throughput"],
        json!("5.0 lines/h"),
        "one decimal below 10"
    );
}

/// A pull request counts its lines only when the read says it merged. A PR
/// closed without merging reaches the query, and a response may leave the
/// null keys out altogether, so the gate is on the positive form.
#[test]
fn a_pull_request_counts_its_lines_only_when_the_read_says_it_merged() {
    let merged = |n: u64| {
        json!({"number": n, "merged": true, "mergedAt": "2026-11-02T08:00:00Z",
               "additions": 400, "deletions": 100})
    };
    let lines_of = |nodes: Vec<Value>| {
        let prs = json!({"closedByPullRequestsReferences": {"nodes": nodes}});
        let issues = one_issue(vec![closed(1, prs)]);
        let cards = achievements::cards(
            &issues,
            &history(vec![hour(1, json!({}))]),
            &no_tokens(),
            now(),
        );
        of(&cards, 1)["lines"].clone()
    };
    assert_eq!(lines_of(vec![merged(1)]), json!(500), "a merged one");
    assert_eq!(
        lines_of(vec![
            merged(1),
            json!({"number": 2, "merged": false, "mergedAt": null,
                   "additions": 10, "deletions": 10})
        ]),
        json!(500),
        "the one the read says was not merged"
    );
    assert_eq!(
        lines_of(vec![
            merged(1),
            json!({"number": 2, "additions": 10, "deletions": 10})
        ]),
        json!(500),
        "the one whose null keys the response left out"
    );
    assert_eq!(
        lines_of(vec![
            merged(1),
            json!({"number": 2, "mergedAt": null, "additions": 10, "deletions": 10})
        ]),
        json!(500),
        "mergedAt alone does not say it merged"
    );
    assert_eq!(
        lines_of(vec![json!({"number": 1, "merged": true,
                             "additions": 400, "deletions": 100})]),
        json!(null),
        "a pull request that never says when it merged counts nothing"
    );
}

#[test]
fn hours_come_from_seconds_when_given_and_from_the_times_otherwise() {
    let (started, ended) = ("2026-11-02T06:00:00Z", "2026-11-02T07:30:00Z");
    assert_eq!(
        achievements::seconds_of(&run("work", 1, started, ended, json!({"seconds": 60}))),
        60,
        "a run's own seconds are believed"
    );
    assert_eq!(
        achievements::seconds_of(&run("work", 1, started, ended, json!({}))),
        5400
    );
    assert_eq!(
        achievements::seconds_of(&run("work", 1, "not a time", ended, json!({}))),
        0,
        "a time that does not read worked no time"
    );
    assert_eq!(
        achievements::seconds_of(&run("work", 1, ended, started, json!({}))),
        0,
        "never negative"
    );
    assert_eq!(
        achievements::seconds_of(&run("work", 1, started, "", json!({}))),
        0,
        "a run that has not ended"
    );
    assert_eq!(
        achievements::seconds_of(&run("walk", 1, started, ended, json!({"seconds": 7200}))),
        0,
        "a flow the panel cannot name"
    );
}

// --- success and the marks --------------------------------------------

#[test]
fn a_cycle_goes_through_when_it_failed_nothing_and_parked_only_on_a_merge() {
    for (extra, want) in [
        (json!({"outcome": "closed"}), true),
        (json!({"parked": true, "parkReason": "merge"}), true),
        (json!({"outcome": "merged"}), true),
        (json!({"outcome": "finished"}), true),
        (json!({"outcome": "parked", "parkReason": "merge"}), true),
        (json!({"outcome": "interrupted"}), false),
        (json!({"outcome": "failed"}), false),
        (
            json!({"outcome": "interrupted", "parkReason": "merge"}),
            false,
        ),
        (json!({"parked": "merge"}), true),
        (json!({"parked": "false"}), true),
        (json!({"parked": null}), true),
        (json!({"failureKind": ""}), true),
        (json!({"parked": true, "parkReason": "review"}), false),
        (json!({"parked": true}), false),
        (json!({"parked": "waiting"}), false),
        (
            json!({"failureKind": "review", "parked": true, "parkReason": "merge"}),
            false,
        ),
    ] {
        let line = run(
            "work",
            1,
            "2026-11-02T06:00:00Z",
            "2026-11-02T07:00:00Z",
            extra,
        );
        assert_eq!(achievements::went_through(&line), want, "{line}");
    }
}

#[test]
fn the_marks_are_gold_silver_bronze_and_none() {
    let mark = |went: usize, tries: usize| {
        let lines: Vec<Value> = (0..tries)
            .map(|i| {
                let why = if i < went {
                    json!({"outcome": "closed"})
                } else {
                    json!({"failureKind": "review"})
                };
                hour(1, why)
            })
            .collect();
        let cycles: Vec<&Value> = lines.iter().collect();
        achievements::mark(&cycles)
    };
    assert_eq!(mark(1, 1), Mark::Gold, "done on the first try");
    assert_eq!(mark(2, 2), Mark::Gold);
    assert_eq!(mark(2, 3), Mark::Silver);
    assert_eq!(mark(3, 4), Mark::Silver);
    assert_eq!(mark(1, 2), Mark::Bronze);
    assert_eq!(mark(1, 3), Mark::Bronze);
    assert_eq!(mark(0, 3), Mark::None);
    assert_eq!(mark(0, 0), Mark::None);
    for (mark, word) in [
        (Mark::Gold, Some("Gold")),
        (Mark::Silver, Some("Silver")),
        (Mark::Bronze, Some("Bronze")),
        (Mark::None, None),
    ] {
        assert_eq!(mark.word(), word);
    }
}

#[test]
fn planning_turns_count_toward_hours_and_not_toward_success() {
    let parts = json!({"labels": {"nodes": [{"name": "epic"}]},
                       "subIssues": {"nodes": [{"number": 2}]}});
    let issues = one_issue(vec![closed(1, parts), closed(2, json!({}))]);
    let lines = history(vec![
        run(
            "plan",
            1,
            "2026-11-01T06:00:00Z",
            "2026-11-01T07:00:00Z",
            json!({"outcome": "finished"}),
        ),
        run(
            "work",
            2,
            "2026-11-01T07:00:00Z",
            "2026-11-01T09:00:00Z",
            json!({"failureKind": "review"}),
        ),
    ]);
    let cards = achievements::cards(&issues, &lines, &no_tokens(), now());
    let epic = of(&cards, 1);
    assert_eq!(
        epic["hours"],
        json!("3.0 h"),
        "the turn's hour and the cycle's two"
    );
    assert_eq!(epic["success"], json!(0), "a refine is no try");
    assert_eq!(epic["mark"], json!(null), "and the percent alone");
    assert_eq!(
        epic["partsPerDay"],
        json!("8.0 parts/day"),
        "1 part in 3 active hours"
    );
}

// --- tokens ------------------------------------------------------------

#[test]
fn tokens_show_only_when_recorded_and_never_as_zero() {
    let issues = one_issue(vec![closed(1, json!({})), closed(2, json!({}))]);
    let lines = history(vec![hour(1, json!({})), hour(2, json!({}))]);
    let given = tokens_of([
        (
            1,
            Tokens {
                input: 100,
                output: 50,
            },
        ),
        (
            2,
            Tokens {
                input: 0,
                output: 0,
            },
        ),
    ]);
    let cards = achievements::cards(&issues, &lines, &given, now());
    assert_eq!(of(&cards, 1)["tokens"], json!({"input": 100, "output": 50}));
    assert_eq!(of(&cards, 2)["tokens"], json!(null), "two 0s are no tokens");

    let cards = achievements::cards(&issues, &lines, &no_tokens(), now());
    assert_eq!(of(&cards, 1)["tokens"], json!(null), "nothing recorded");
}

#[test]
fn a_ticket_with_no_run_shows_no_tokens() {
    let issues = one_issue(vec![closed(1, json!({}))]);
    let lines = history(vec![hour(99, json!({}))]);
    let given = tokens_of([(
        1,
        Tokens {
            input: 100,
            output: 50,
        },
    )]);
    let cards = achievements::cards(&issues, &lines, &given, now());
    assert!(
        cards.epics.is_empty() && cards.tickets.is_empty(),
        "no run on it, so no card at all"
    );
}

#[test]
fn an_epics_tokens_need_every_part_to_have_them() {
    let issues = one_issue(vec![
        epic(1, &[2, 3]),
        closed(2, json!({})),
        closed(3, json!({})),
    ]);
    let lines = history(vec![
        hour(1, json!({})),
        hour(2, json!({})),
        hour(3, json!({})),
    ]);

    let none = achievements::cards(&issues, &lines, &no_tokens(), now());
    assert_eq!(of(&none, 1)["tokens"], json!(null), "nothing recorded");

    // A ticket's tokens are charged once: the two cycles of #2 are one
    // ticket, not two rows.
    let one_part = tokens_of([(
        2,
        Tokens {
            input: 10,
            output: 5,
        },
    )]);
    let cards = achievements::cards(&issues, &lines, &one_part, now());
    assert_eq!(
        of(&cards, 2)["tokens"],
        json!({"input": 10, "output": 5}),
        "a ticket's own runs, once"
    );
    assert_eq!(
        of(&cards, 1)["tokens"],
        json!(null),
        "a part with none makes the epic's sum a guess"
    );

    let all = tokens_of([
        (
            2,
            Tokens {
                input: 10,
                output: 5,
            },
        ),
        (
            3,
            Tokens {
                input: 1,
                output: 1,
            },
        ),
    ]);
    let cards = achievements::cards(&issues, &lines, &all, now());
    assert_eq!(
        of(&cards, 1)["tokens"],
        json!({"input": 11, "output": 6}),
        "the sum over its parts, each row charged once"
    );
}

#[test]
fn the_head_shows_the_window_tokens_and_stays_silent_without_them() {
    let issues = one_issue(vec![closed(1, json!({})), closed(2, json!({}))]);
    let lines = history(vec![hour(1, json!({}))]);
    let cards = achievements::cards(&issues, &lines, &no_tokens(), now());
    assert_eq!(cards.heads[0].tokens, None, "nothing recorded is no line");

    let given = tokens_of([
        (
            1,
            Tokens {
                input: 10,
                output: 1,
            },
        ),
        (
            2,
            Tokens {
                input: 0,
                output: 0,
            },
        ),
    ]);
    let cards = achievements::cards(&issues, &lines, &given, now());
    assert_eq!(
        cards.heads[0].tokens,
        Some(Tokens {
            input: 10,
            output: 1
        }),
        "the recorded rows, the two 0s left out"
    );
}

// --- the description ---------------------------------------------------

#[test]
fn a_description_is_the_first_paragraph_with_markdown_stripped() {
    let c = of(&draw(), 100);
    assert_eq!(
        c["description"],
        "The cart totals were wrong on promo codes, so a shopper paid the wrong amount.",
        "the heading, the list of parts, the fence and the second paragraph are not the first"
    );
    assert_eq!(
        of(&draw(), 102)["description"],
        json!(""),
        "an empty body shows nothing"
    );
    for (body, want) in [
        ("", ""),
        ("# Only a heading\n", ""),
        ("- #1 part\n- #2 part\n", ""),
        ("---\n\nprose after a rule", "prose after a rule"),
        ("```\ncode\n```\nafter the fence", "after the fence"),
        ("> quoted\n\nprose", "prose"),
        ("1. first\n2. second\n", ""),
        ("line one\nline two\n\nline three", "line one line two"),
    ] {
        assert_eq!(achievements::description(body), want, "{body:?}");
    }
}

#[test]
fn markdown_leaves_only_the_words() {
    for (body, want) in [
        (
            "**strong** and *em* and __both__ and _one_",
            "strong and em and both and one",
        ),
        ("`code` words", "code words"),
        (
            "see [the report](https://example.invalid/r) now",
            "see the report now",
        ),
        (
            "![alt text](https://example.invalid/i.png) here",
            "alt text here",
        ),
        ("a [bare] reference", "a bare reference"),
    ] {
        assert_eq!(achievements::description(body), want, "{body:?}");
    }
}

#[test]
fn a_long_description_is_cut_at_a_word() {
    let got = achievements::description(&"word ".repeat(200));
    assert_eq!(got.chars().count(), 139, "{got}");
    assert!(got.ends_with("word"), "cut on a word, never mid-word");
    assert_eq!(
        achievements::description(&"a".repeat(200)),
        "",
        "one word longer than the line is no description"
    );
    let exactly = "x".repeat(140);
    assert_eq!(
        achievements::description(&exactly),
        exactly,
        "140 exactly fits"
    );
    let one_over = format!("{} y", "x".repeat(139));
    assert_eq!(
        achievements::description(&one_over),
        "x".repeat(139),
        "and one character more is left out whole"
    );
}

// --- a head of one factory alone --------------------------------------

#[test]
fn a_factorys_head_counts_only_its_own_read() {
    let issues: BTreeMap<String, Vec<Value>> = [
        ("api".to_owned(), vec![closed(2, json!({}))]),
        ("web".to_owned(), vec![closed(1, json!({}))]),
    ]
    .into_iter()
    .collect();
    let web: &'static [Value] = Box::leak(vec![hour(1, json!({}))].into_boxed_slice());
    let api: &'static [Value] =
        Box::leak(vec![hour(2, json!({"failureKind": "review"}))].into_boxed_slice());
    let lines: BTreeMap<String, History> =
        [("api".to_owned(), Some(api)), ("web".to_owned(), Some(web))]
            .into_iter()
            .collect();
    let cards = achievements::cards(&issues, &lines, &no_tokens(), now());
    let got: Vec<HeadRowNoTokens> = cards
        .heads
        .iter()
        .map(|h| (h.factory.clone(), h.epics, h.tickets, h.hours, h.success))
        .collect();
    assert_eq!(
        got,
        vec![
            (None, 0, 2, Some(2.0), Some(50)),
            (Some("api".to_owned()), 0, 1, Some(1.0), Some(0)),
            (Some("web".to_owned()), 0, 1, Some(1.0), Some(100)),
        ],
        "each factory's head is its own read, and All adds them"
    );
}
