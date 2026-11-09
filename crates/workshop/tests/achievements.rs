//! The achievements cards: the rules of the design's "What counts" and "The
//! card", on the two reads of `tests/fixtures/achievements.json` and on
//! history built here. Pure: the moment the panel is drawn is a parameter,
//! and nothing here reads a file, a clock or the network.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use workshop::achievements::{self, Cards, History, IssueTokens, Mark, Tokens};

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

/// The fixture's three reads, as `cards` takes them. The history of a
/// factory is owned by the caller, borrowed for the call: what #376 will
/// hand the pure function, and what the tests do here without leaking.
/// The fixture's three reads and the moment the panel is drawn: the nodes of
/// each factory's closed-issues query, the lines each factory's history
/// answered with, and the rows of `by_issue`.
type Reads = (
    BTreeMap<String, Vec<Value>>,
    BTreeMap<String, Vec<Value>>,
    IssueTokensByFactory,
    i64,
);

fn fixture_reads() -> Reads {
    let f = fixture();
    let issues: BTreeMap<String, Vec<Value>> = object(&f["issues"], |v| {
        v.as_array()
            .unwrap_or_else(|| panic!("issues are lists of nodes: {v}"))
            .clone()
    });
    // A factory whose history did not answer is absent from this map: `cards`
    // takes `None` for it, which the gate's null lines and its non-zero exit
    // both fold to. `lines_of` gives the map the fixture's answers.
    let lines: BTreeMap<String, Vec<Value>> = object(&f["lines"], |v| match v.as_array() {
        Some(runs) => runs.clone(),
        None => {
            assert!(v.is_null(), "a factory's lines are a list or null");
            Vec::new()
        }
    });
    let tokens: IssueTokensByFactory = object(&f["tokens"], |v| {
        achievements::read_tokens(v).expect("the fixture's by_issue reads")
    });
    (issues, lines, tokens, at(f["now"].as_str().unwrap()))
}

/// The fixture's lines as `cards` takes them: a factory that answered with
/// no lines at all has an empty list, and one whose history did not answer
/// is missing, which is not the same read.
fn lines_of<'a>(
    fix: &Value,
    answered: &'a BTreeMap<String, Vec<Value>>,
) -> BTreeMap<String, History<'a>> {
    object_value(&fix["lines"])
        .iter()
        .filter(|(_, v)| !v.is_null())
        .map(|(factory, _)| {
            (
                factory.clone(),
                Some(answered[factory].as_slice()) as History,
            )
        })
        .collect()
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
    let (issues, answered, tokens, now) = fixture_reads();
    let f = fixture();
    let lines = lines_of(&f, &answered);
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
        "mark": found.mark.word(),
        // The wire shape of a row of `by_issue`, spelled here rather than
        // derived from `Tokens`: the module has no serialization to give it.
        "tokens": found.tokens.map(|t| json!({"input": t.input, "output": t.output})),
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

/// One factory named `web` with these lines, as a card's history. The lines
/// are leaked so the map can hold them for `'static`, which a test may do:
/// `cards` itself borrows the caller's lines at any lifetime, as
/// `cards_takes_history_the_caller_owns` shows.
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

/// A head as the tests read it: tab, counts, hours, success, tokens, and
/// the lines of the window the panel could not read (`None` with no history,
/// so a failed read is not a count of 0).
type HeadRow = (
    Option<String>,
    usize,
    usize,
    Option<f64>,
    Option<u8>,
    Option<Tokens>,
    Option<usize>,
);

/// A head without its tokens, for the tests that say nothing about them.
type HeadRowNoTokens = (
    Option<String>,
    usize,
    usize,
    Option<f64>,
    Option<u8>,
    Option<usize>,
);

#[test]
fn the_fixture_draws_its_epics_tickets_and_heads() {
    let cards = draw();
    assert_eq!(
        numbers(&cards),
        (vec![100], vec![102, 101, 200, 103]),
        "#104 was not planned, #105 closed before the window, #106 is open, \
         #107 was closed by hand with no factory time, and the epic #109 and \
         its part #110 have a planning turn and no work time"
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
                h.unreadable,
            )
        })
        .collect();
    // The window's runs: 1800 + 10800 + 10800 + 5400 + 60 + 3600 + 3600 s of
    // a cycle or a planning turn, 36000 s = 10.0 h; the `walk` line names no
    // flow the panel can read and counts nothing but is told, and the run on
    // #901 ended before the window. Of its 5 cycles, 4 went through: 80.
    assert_eq!(
        heads[0],
        (
            None,
            1,
            4,
            Some(10.0),
            Some(80),
            Some(Tokens {
                input: 2340,
                output: 610
            }),
            Some(1)
        ),
        "the All tab: {heads:?}"
    );
    assert_eq!(
        heads[1],
        (Some("tehas-api".to_owned()), 0, 1, None, None, None, None),
        "a factory whose history did not answer has no hours and no success, never 0"
    );
    assert_eq!(
        heads[2],
        (
            Some("tehas-web".to_owned()),
            1,
            3,
            Some(10.0),
            Some(80),
            Some(Tokens {
                input: 2340,
                output: 610
            }),
            Some(1)
        )
    );
    let left: Vec<Option<usize>> = cards.heads.iter().map(|h| h.uncredited).collect();
    assert_eq!(
        left,
        vec![Some(3), None, Some(3)],
        "#107, #109 and #110 are left out for no work time, and counted; a \
         factory whose history did not answer cannot say"
    );
}

#[test]
fn an_issue_closed_by_hand_with_no_factory_time_is_no_card() {
    let cards = draw();
    let (_, tickets) = numbers(&cards);
    assert!(!tickets.contains(&107), "#107 has no run: {tickets:?}");
}

#[test]
fn a_parent_the_read_gives_sub_issues_is_an_epic_here_as_it_is_in_the_queue() {
    // The queue will not move an unlabelled parent with sub-issues as a loose
    // item, so the panel must not draw it as two unrelated tickets either:
    // one epic rule, `github::is_epic`, behind both.
    let parent = closed(
        1,
        json!({"labels": {"nodes": []}, "subIssues": {"nodes": [{"number": 2}]}}),
    );
    let cards = achievements::cards(
        &one_issue(vec![parent, closed(2, json!({}))]),
        // A run on each: the epic's own planning turn and the part's cycle,
        // so both are the factory's work and drawn.
        &history(vec![
            run(
                "plan",
                1,
                "2026-11-01T06:00:00Z",
                "2026-11-01T07:00:00Z",
                json!({"outcome": "finished"}),
            ),
            hour(2, json!({})),
        ]),
        &no_tokens(),
        now(),
    );
    let (epics, tickets) = numbers(&cards);
    assert_eq!(epics, vec![1], "the parent is drawn as an epic");
    assert_eq!(tickets, vec![2], "and its part as a ticket of its own");
    assert_eq!(of(&cards, 1)["parts"], json!([2]));
    assert_eq!(of(&cards, 1)["partsDone"], json!(1), "the part is closed");
    assert_eq!(
        cards.heads[0].epics, 1,
        "and the head counts one epic, not two tickets"
    );
    assert_eq!(cards.heads[0].tickets, 1);
}

/// A planning turn of an hour on 1 November.
fn planned(issue: u64) -> Value {
    run(
        "plan",
        issue,
        "2026-11-01T06:00:00Z",
        "2026-11-01T07:00:00Z",
        json!({"outcome": "finished"}),
    )
}

#[test]
fn a_ticket_with_work_time_is_a_card_and_one_without_is_left_out_and_counted() {
    let cards = achievements::cards(
        &one_issue(vec![
            closed(1, json!({})),
            closed(2, json!({})),
            closed(3, json!({})),
        ]),
        // #1 has a cycle; #2 only a planning turn; #3 was built on the side,
        // with no line at all.
        &history(vec![hour(1, json!({})), planned(2)]),
        &no_tokens(),
        now(),
    );
    assert_eq!(numbers(&cards), (vec![], vec![1]));
    let head = &cards.heads[1];
    assert_eq!((head.epics, head.tickets), (0, 1), "only #1 is credited");
    assert_eq!(head.uncredited, Some(2), "#2 and #3 are told, not silent");
    assert_eq!(
        cards.heads[0].uncredited,
        Some(2),
        "and the All tab adds it"
    );
    // The head's hours stay the factory's whole window: the planning turn on
    // #2 is the factory's time even though #2 is no card.
    assert_eq!(head.hours, Some(2.0));
}

#[test]
fn a_factory_without_history_credits_every_closed_issue_and_counts_none_left_out() {
    let cards = achievements::cards(
        &one_issue(vec![closed(1, json!({})), closed(2, json!({}))]),
        &none_history(),
        &no_tokens(),
        now(),
    );
    assert_eq!(
        numbers(&cards),
        (vec![], vec![2, 1]),
        "a read that did not answer drops no card"
    );
    assert_eq!(cards.heads[1].uncredited, None, "unknown, not 0");
}

#[test]
fn an_epic_counts_only_its_parts_with_work_time() {
    let tokens = tokens_of([
        (
            2,
            Tokens {
                input: 300,
                output: 100,
            },
        ),
        (
            3,
            Tokens {
                input: 900,
                output: 900,
            },
        ),
    ]);
    let cards = achievements::cards(
        &one_issue(vec![
            epic(1, &[2, 3]),
            closed(2, json!({})),
            closed(3, json!({})),
        ]),
        // The epic's planning turn, a cycle on #2, and #3 built on the side
        // with a planning turn and no cycle.
        &history(vec![planned(1), hour(2, json!({})), planned(3)]),
        &tokens,
        now(),
    );
    assert_eq!(numbers(&cards), (vec![1], vec![2]));
    let c = of(&cards, 1);
    assert_eq!(c["parts"], json!([2, 3]), "the epic's parts, all of them");
    assert_eq!(c["partsDone"], json!(1), "only #2 is the factory's");
    // Its own planning turn and #2's cycle; #3's turn is not counted.
    assert_eq!(c["hours"], json!(2.0));
    assert_eq!(c["partsPerDay"], json!(12.0), "1 part in 2 active hours");
    assert_eq!(
        c["tokens"],
        json!({"input": 300, "output": 100}),
        "the parts it counts, not #3's"
    );
    assert_eq!(
        of(&cards, 2)["hours"],
        json!(1.0),
        "a part is a card of its own, with its own hours only"
    );
    let head = &cards.heads[1];
    assert_eq!((head.epics, head.tickets), (1, 1));
    assert_eq!(head.uncredited, Some(1), "#3 is left out and counted");
}

#[test]
fn an_epic_with_no_part_with_work_time_is_no_card() {
    let cards = achievements::cards(
        &one_issue(vec![epic(1, &[2]), closed(2, json!({}))]),
        // Planned, and its part planned, but no cycle on either.
        &history(vec![planned(1), planned(2)]),
        &no_tokens(),
        now(),
    );
    assert_eq!(numbers(&cards), (vec![], vec![]));
    let head = &cards.heads[1];
    assert_eq!((head.epics, head.tickets), (0, 0));
    assert_eq!(head.uncredited, Some(2));
}

#[test]
fn an_epic_sums_its_parts_hours_rate_and_tokens() {
    let c = of(&draw(), 100);
    assert_eq!(c["parts"], json!([101, 102]));
    assert_eq!(c["partsDone"], json!(2), "both parts closed as completed");
    // Its own planning turn (1800 s) over both parts' cycles (27000 s); the
    // `walk` line on the epic is a flow the panel cannot name and counts
    // nothing.
    assert_eq!(c["hours"], json!(8.0));
    assert_eq!(c["seconds"], json!(28800));
    // Its own merged pull requests: 700 + 300, the unmerged one left out.
    assert_eq!(c["throughput"], json!(125.0));
    assert_eq!(c["lines"], json!(1000));
    // The design divides an epic's parts by its active hours: 2 parts in 8
    // active hours is 6 parts to a day.
    assert_eq!(c["partsPerDay"], json!(6.0));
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
    assert_eq!(c["hours"], json!(6.0));
    assert_eq!(c["throughput"], json!(50.0), "300 lines in 6 active hours");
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
    assert_eq!(c["hours"], json!(0.1));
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
        json!(1000.0),
        "the number the drawing writes whole at 10 or more"
    );

    let ten = json!({"closedByPullRequestsReferences": {"nodes": [
        {"merged": true, "mergedAt": "2026-11-02T08:00:00Z", "additions": 10, "deletions": 0}
    ]}});
    let issues = one_issue(vec![closed(1, ten)]);
    let cards = achievements::cards(&issues, &lines, &no_tokens(), now());
    assert_eq!(of(&cards, 1)["throughput"], json!(10.0));

    let few = json!({"closedByPullRequestsReferences": {"nodes": [
        {"merged": true, "mergedAt": "2026-11-02T08:00:00Z", "additions": 4, "deletions": 1}
    ]}});
    let issues = one_issue(vec![closed(1, few)]);
    let cards = achievements::cards(&issues, &lines, &no_tokens(), now());
    assert_eq!(
        of(&cards, 1)["throughput"],
        json!(5.0),
        "the number the drawing writes with one decimal below 10"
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

/// The seconds and the mark of one card drawn from these lines: what the
/// panel would read, which is how the rules of hours and of the mark are
/// tested, through `cards` rather than a loose predicate that a caller could
/// reach without the run filter.
fn card_of(runs: Vec<Value>) -> Value {
    card_or_none(runs).expect("a card for #1")
}

/// The card of #1 drawn from these lines, `None` when it has no work time
/// and so no card.
fn card_or_none(runs: Vec<Value>) -> Option<Value> {
    let issues = one_issue(vec![closed(1, json!({}))]);
    let cards = achievements::cards(&issues, &history(runs), &no_tokens(), now());
    (!cards.tickets.is_empty()).then(|| of(&cards, 1))
}

#[test]
fn hours_come_from_seconds_when_given_and_from_the_times_otherwise() {
    let (started, ended) = ("2026-11-02T06:00:00Z", "2026-11-02T07:30:00Z");
    // `null` is no card: a cycle of no time is no work time.
    let hours = |extra: Value| {
        card_or_none(vec![run("work", 1, started, ended, extra)])
            .map_or(json!(null), |c| c["hours"].clone())
    };
    assert_eq!(
        hours(json!({"seconds": 60})),
        json!(0.0),
        "a run's own seconds are believed"
    );
    assert_eq!(hours(json!({})), json!(1.5), "else ended minus started");
    assert_eq!(
        hours(json!({"started": "not a time"})),
        json!(null),
        "a time that does not read worked no time, so no card"
    );
    assert_eq!(
        hours(json!({"started": ended, "ended": started})),
        json!(null),
        "never negative: no time, so no card"
    );
    assert_eq!(
        hours(json!({"seconds": i64::MAX})),
        json!(192.0),
        "a run cannot claim more than the 8 days the read keeps"
    );
    // Two runs that each claim a century of work: each is clamped to the 8
    // days the read keeps, so the card reads 384 hours and not 200 years.
    let day = 24 * 60 * 60;
    let c = card_of(vec![
        run(
            "work",
            1,
            "2026-11-02T06:00:00Z",
            "2026-11-02T07:00:00Z",
            json!({"seconds": day * 100}),
        ),
        run(
            "work",
            1,
            "2026-11-02T08:00:00Z",
            "2026-11-02T09:00:00Z",
            json!({"seconds": day * 100}),
        ),
    ]);
    assert_eq!(c["hours"], json!(384.0));
    assert_eq!(
        card_or_none(vec![run(
            "work",
            1,
            "0001-01-01T00:00:00Z",
            "2026-11-02T07:30:00Z",
            json!({})
        )]),
        None,
        "a span longer than the window is not a cycle, not 4000 years of work"
    );
}

#[test]
fn a_time_that_does_not_read_gives_no_hours_to_either_card_or_head() {
    // The head's hours and the card's are the same runs through the same
    // filter, so one broken time cannot leave the card reading "0.0 h, Gold"
    // while the head says nothing. A line whose times do not read gives no
    // span at all, and a `seconds` that is no number falls back to the span,
    // as the design's card says.
    let read = |runs: Vec<Value>| {
        let cards = achievements::cards(
            &one_issue(vec![closed(1, json!({}))]),
            &history(runs),
            &no_tokens(),
            now(),
        );
        let card = (!cards.tickets.is_empty()).then(|| of(&cards, 1));
        (
            cards.heads[1].hours,
            card.as_ref().map_or(json!(null), |c| c["seconds"].clone()),
            card.as_ref().map_or(json!(null), |c| c["hours"].clone()),
        )
    };
    assert_eq!(
        read(vec![run(
            "work",
            1,
            "not a time",
            "2026-11-02T09:00:00Z",
            json!({"outcome": "closed"}),
        )]),
        (Some(0.0), json!(null), json!(null)),
        "a time that does not read worked no time, in both: no hours and no card"
    );
    assert_eq!(
        read(vec![run(
            "work",
            1,
            "2026-11-02T06:00:00Z",
            "2026-11-02T07:00:00Z",
            json!({"seconds": "3600", "outcome": "closed"}),
        )]),
        (Some(1.0), json!(3600), json!(1.0)),
        "a `seconds` that is no number falls back to the span the design names"
    );
}

#[test]
fn a_run_the_panel_cannot_read_is_no_card_and_is_told() {
    let started = "2026-11-02T06:00:00Z";
    let ended = "2026-11-02T07:00:00Z";
    // A `kind` outside both lists is a flow the panel cannot name: no card,
    // no hours, and the head says how many lines it could not read rather
    // than reading as a factory that did no work.
    let cards = achievements::cards(
        &one_issue(vec![closed(1, json!({}))]),
        &history(vec![run(
            "walk",
            1,
            started,
            ended,
            json!({"seconds": 7200}),
        )]),
        &no_tokens(),
        now(),
    );
    assert!(
        cards.epics.is_empty() && cards.tickets.is_empty(),
        "a run of a flow the panel cannot name is no card"
    );
    assert_eq!(
        cards.heads[1].unreadable,
        Some(1),
        "the line is counted, not folded into 0 hours"
    );
    assert_eq!(cards.heads[1].hours, Some(0.0));
    // A line with no `kind` at all does not name a flow either: it says
    // nothing about itself, and the panel cannot tell it from a rename.
    let cards = achievements::cards(
        &one_issue(vec![closed(1, json!({}))]),
        &history(vec![run(
            "walk",
            1,
            started,
            ended,
            json!({"seconds": 7200}),
        )]),
        &no_tokens(),
        now(),
    );
    assert!(cards.tickets.is_empty(), "and so is no card");
    // A run that has not ended counts no time: `mcp::verbs::ended` is the
    // one predicate the card and the head share. The history lists only
    // those, so the panel never sees one; if it did, the issue would have no
    // work time and so no card.
    let cards = achievements::cards(
        &one_issue(vec![closed(1, json!({}))]),
        &history(vec![run("work", 1, started, "", json!({}))]),
        &no_tokens(),
        now(),
    );
    let head = &cards.heads[1];
    assert_eq!(head.hours, Some(0.0), "an unended run gives no hours");
    assert_eq!(head.success, None, "and no try");
    assert_eq!(
        card_or_none(vec![run("work", 1, started, "", json!({}))]),
        None,
        "the card agrees with the head: one run filter for both"
    );
}

#[test]
fn a_second_of_two_huge_second_counts_cannot_wrap_a_card() {
    // Two runs that each claim more than an i64 holds together: added
    // saturating, the card reads the window's span, never a negative number
    // with a Gold mark on it.
    let half = i64::MAX / 2 + 1;
    let c = card_of(vec![
        run(
            "work",
            1,
            "2026-11-02T06:00:00Z",
            "2026-11-02T07:00:00Z",
            json!({"seconds": half, "outcome": "closed"}),
        ),
        run(
            "work",
            1,
            "2026-11-02T08:00:00Z",
            "2026-11-02T09:00:00Z",
            json!({"seconds": half, "outcome": "closed"}),
        ),
    ]);
    assert!(c["seconds"].as_i64().unwrap() > 0, "{c}");
    assert_eq!(
        c["hours"],
        json!(384.0),
        "each run clamped to the 8 days the read keeps, then added: never a
         wrapped total with a Gold mark on it"
    );
}

// --- success and the marks --------------------------------------------

/// The percent and the mark of one card drawn from these lines.
fn tried(runs: Vec<Value>) -> Value {
    card_of(runs)
}

#[test]
fn a_cycle_goes_through_when_it_failed_nothing_and_parked_only_on_a_merge() {
    // (the line's keys, its percent): a run that went through is the only one
    // that makes 100; the mark of one such cycle is Gold.
    for (extra, want) in [
        (json!({"outcome": "closed"}), 100),
        (json!({"parked": true, "parkReason": "merge"}), 100),
        (json!({"outcome": "merged"}), 100),
        (json!({"outcome": "finished"}), 100),
        (json!({"outcome": "parked", "parkReason": "merge"}), 100),
        (json!({"outcome": "interrupted"}), 0),
        (json!({"outcome": "failed"}), 0),
        (json!({"outcome": "interrupted", "parkReason": "merge"}), 0),
        (json!({"parked": "merge"}), 100),
        (json!({"parked": "false"}), 100),
        (json!({"parked": null}), 100),
        (json!({"failureKind": ""}), 100),
        (json!({"parked": true, "parkReason": "review"}), 0),
        (json!({"parked": true}), 0),
        (json!({"parked": "waiting"}), 0),
        (
            json!({"failureKind": "review", "parked": true, "parkReason": "merge"}),
            0,
        ),
        // A word the panel cannot name is a try it cannot vouch for: the
        // percent and the medal are not raised by a word missing from a list
        // of failures.
        (json!({"outcome": "cancelled"}), 0),
        (json!({"outcome": "CLOSED"}), 0),
        (json!({"outcome": " merged"}), 0),
    ] {
        let line = run(
            "work",
            1,
            "2026-11-02T06:00:00Z",
            "2026-11-02T07:00:00Z",
            extra,
        );
        let c = tried(vec![line.clone()]);
        assert_eq!(c["success"], json!(want), "{line}");
        assert_eq!(
            c["mark"],
            if want == 100 {
                json!("Gold")
            } else {
                json!(null)
            },
            "{line}"
        );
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
        let cards = achievements::cards(
            &one_issue(vec![closed(1, json!({}))]),
            &history(lines),
            &no_tokens(),
            now(),
        );
        cards.tickets[0].mark
    };
    assert_eq!(mark(1, 1), Mark::Gold, "done on the first try");
    assert_eq!(mark(2, 2), Mark::Gold);
    assert_eq!(mark(2, 3), Mark::Silver);
    assert_eq!(mark(3, 4), Mark::Silver);
    assert_eq!(mark(1, 2), Mark::Bronze);
    assert_eq!(mark(1, 3), Mark::Bronze);
    assert_eq!(mark(0, 3), Mark::None);
    // No cycle at all is no mark, and the percent shows alone: a card of a
    // factory whose history did not answer. A planning turn alone is no work
    // time, so it gives no card to mark at all.
    assert_eq!(
        card_or_none(vec![run(
            "plan",
            1,
            "2026-11-02T06:00:00Z",
            "2026-11-02T07:00:00Z",
            json!({"outcome": "finished"}),
        )]),
        None,
        "a planning turn alone is no work time, so no card"
    );
    let cards = achievements::cards(
        &one_issue(vec![closed(1, json!({}))]),
        &none_history(),
        &no_tokens(),
        now(),
    );
    assert_eq!(
        cards.tickets[0].mark,
        Mark::None,
        "a factory with no history has no mark, only the percent alone"
    );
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
        json!(3.0),
        "the turn's hour and the cycle's two"
    );
    assert_eq!(epic["success"], json!(0), "a refine is no try");
    assert_eq!(epic["mark"], json!(null), "and the percent alone");
    assert_eq!(epic["partsPerDay"], json!(8.0), "1 part in 3 active hours");
}

#[test]
fn cards_takes_history_the_caller_owns() {
    // The read of #376 owns the lines it parsed, so `cards` must be callable
    // with a list borrowed for a local lifetime: no `'static` and no leak.
    let runs = vec![hour(1, json!({"outcome": "closed"}))];
    let lines: BTreeMap<String, History> = [("web".to_owned(), Some(runs.as_slice()))]
        .into_iter()
        .collect();
    let cards = achievements::cards(
        &one_issue(vec![closed(1, json!({}))]),
        &lines,
        &no_tokens(),
        now(),
    );
    assert_eq!(of(&cards, 1)["hours"], json!(1.0));
    assert_eq!(cards.heads[0].hours, Some(1.0));
}

// --- what the panel could not read ------------------------------------

/// A value that did not read is "not recorded", never a 0 the panel prints
/// as a fact. Each case is the design's one counter-rule, and each is drawn
/// through `cards` so a caller cannot reach a rule without the run filter.
#[test]
fn a_merged_pull_request_whose_numbers_do_not_read_shows_no_lines() {
    let prs = |nodes: Vec<Value>| {
        let prs = json!({"closedByPullRequestsReferences": {"nodes": nodes}});
        let cards = achievements::cards(
            &one_issue(vec![closed(1, prs)]),
            &history(vec![hour(1, json!({}))]),
            &no_tokens(),
            now(),
        );
        of(&cards, 1)
    };
    // `additions` as a word, or as a clock, is no count: that side of the
    // diff counts nothing, so a card cannot read 400 lines the query never
    // gave as numbers. A PR that says nothing readable is no lines at all.
    let c = prs(vec![json!({"number": 1, "merged": true,
                            "mergedAt": "2026-11-02T08:00:00Z",
                            "additions": "400", "deletions": "100"})]);
    assert_eq!(c["lines"], json!(null), "no count of lines");
    assert_eq!(c["throughput"], json!(null), "and no rate beside it");
    let c = prs(vec![json!({"number": 1, "merged": true,
                            "mergedAt": {"$date": 1},
                            "additions": 400, "deletions": 100})]);
    assert_eq!(
        c["lines"],
        json!(null),
        "a mergedAt that is no moment says the read did not answer"
    );
    // A number that is not a diff is clamped, not wrapped: four of them
    // cannot make a card of 18 billion lines.
    let huge = u64::MAX / 2;
    let c = prs((0..4)
        .map(|n| {
            json!({"number": n, "merged": true,
                       "mergedAt": "2026-11-02T08:00:00Z",
                       "additions": huge, "deletions": huge})
        })
        .collect());
    assert!(
        c["lines"].as_u64().unwrap() <= 100_000,
        "{} lines is not a diff",
        c["lines"]
    );
}

#[test]
fn an_epic_with_no_part_closed_shows_no_parts_per_day() {
    // The same positive-value gate as `lines`: a card shows what finished,
    // never `0.0 parts/day` beside `0 of 2 parts`.
    let issues = one_issue(vec![epic(1, &[2, 3])]);
    let cards = achievements::cards(
        &issues,
        &history(vec![hour(1, json!({}))]),
        &no_tokens(),
        now(),
    );
    let c = of(&cards, 1);
    assert_eq!(c["partsDone"], json!(0));
    assert_eq!(c["partsPerDay"], json!(null), "no part done is no rate");
}

#[test]
fn a_head_counts_the_lines_it_could_not_read_apart_from_no_hours() {
    // A factory whose history did not answer says so in place of hours; a
    // factory whose history named a flow the panel cannot read says that
    // instead. The two are not the same line on the tab.
    let issues = one_issue(vec![closed(1, json!({}))]);
    let cards = achievements::cards(&issues, &none_history(), &no_tokens(), now());
    assert_eq!(cards.heads[1].hours, None, "no history is no hours");
    assert_eq!(
        cards.heads[1].unreadable, None,
        "and no count of lines: nothing was read at all"
    );
    let cards = achievements::cards(
        &issues,
        &history(vec![run(
            "walk",
            1,
            "2026-11-02T06:00:00Z",
            "2026-11-02T08:00:00Z",
            json!({"seconds": 7200}),
        )]),
        &no_tokens(),
        now(),
    );
    assert_eq!(cards.heads[1].hours, Some(0.0), "a read that answered 0 h");
    assert_eq!(
        cards.heads[1].unreadable,
        Some(1),
        "and one line it could not read: the panel says so in words"
    );
}

#[test]
fn the_all_tab_adds_the_tabs_and_sums_the_lines_it_could_not_read() {
    let issues: BTreeMap<String, Vec<Value>> = [
        ("api".to_owned(), vec![closed(2, json!({}))]),
        ("web".to_owned(), vec![closed(1, json!({}))]),
    ]
    .into_iter()
    .collect();
    let api = vec![run(
        "work",
        2,
        "2026-11-02T06:00:00Z",
        "2026-11-02T07:00:00Z",
        json!({"outcome": "closed"}),
    )];
    let web = vec![run(
        "walk",
        1,
        "2026-11-02T06:00:00Z",
        "2026-11-02T08:00:00Z",
        json!({"seconds": 7200}),
    )];
    let lines: BTreeMap<String, History> = [
        ("api".to_owned(), Some(api.as_slice())),
        ("web".to_owned(), Some(web.as_slice())),
    ]
    .into_iter()
    .collect();
    let cards = achievements::cards(&issues, &lines, &no_tokens(), now());
    assert_eq!(cards.heads[0].unreadable, Some(1), "1 line across the tabs");
    assert_eq!(
        cards.heads[0].hours,
        Some(1.0),
        "the api's hour, the web's none"
    );
    assert_eq!(cards.heads[1].unreadable, Some(0), "api read every line");
    assert_eq!(cards.heads[2].unreadable, Some(1), "web could not read one");
}

#[test]
fn a_ticket_of_the_same_number_in_two_factories_is_two_cards_and_two_tickets() {
    // The head's counts and the cards are the same rule over the same read:
    // one closed issue per factory counts once in each tab and twice in All.
    let issues: BTreeMap<String, Vec<Value>> = [
        ("api".to_owned(), vec![closed(7, json!({}))]),
        ("web".to_owned(), vec![closed(7, json!({}))]),
    ]
    .into_iter()
    .collect();
    let runs: Vec<Value> = vec![hour(7, json!({}))];
    let lines: BTreeMap<String, History> = [
        ("api".to_owned(), Some(runs.as_slice())),
        ("web".to_owned(), Some(runs.as_slice())),
    ]
    .into_iter()
    .collect();
    let cards = achievements::cards(&issues, &lines, &no_tokens(), now());
    assert_eq!(cards.tickets.len(), 2, "one card per factory");
    assert_eq!(cards.heads[0].tickets, 2, "and All counts both");
    assert_eq!(cards.heads[1].tickets, 1, "each tab its own");
    assert_eq!(cards.heads[2].tickets, 1);
}

#[test]
fn tokens_that_would_wrap_are_saturated_not_wrapped_or_lost() {
    // Two rows near `u64::MAX`: the head's total saturates, and does not land
    // on 0 so that the panel reports no spend for a week that had some.
    let issues = one_issue(vec![closed(1, json!({})), closed(2, json!({}))]);
    let given = tokens_of([
        (
            1,
            Tokens {
                input: u64::MAX,
                output: 0,
            },
        ),
        (
            2,
            Tokens {
                input: 1,
                output: 0,
            },
        ),
    ]);
    let cards = achievements::cards(
        &issues,
        &history(vec![hour(1, json!({})), hour(2, json!({}))]),
        &given,
        now(),
    );
    assert_eq!(
        cards.heads[0].tokens,
        Some(Tokens {
            input: u64::MAX,
            output: 0
        }),
        "saturated, never wrapped to nothing"
    );
}

#[test]
fn read_tokens_refuses_a_row_that_half_reads() {
    let good = json!({"101": {"input": 1200, "output": 300}});
    assert_eq!(
        achievements::read_tokens(&good).unwrap()[&101],
        Tokens {
            input: 1200,
            output: 300
        }
    );
    assert!(
        achievements::read_tokens(&json!([])).is_err(),
        "not an object"
    );
    assert!(
        achievements::read_tokens(&json!({"x": {"input": 1, "output": 1}})).is_err(),
        "a key that is no issue number"
    );
    assert!(
        achievements::read_tokens(&json!({"1": {"input": "1", "output": 1}})).is_err(),
        "a count that is no number"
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

/// A card's description is the rule tested here, through `cards`: the body
/// of one closed issue, drawn as the panel would.
fn described(body: &str) -> String {
    let issue = closed(1, json!({"body": body}));
    let cards = achievements::cards(
        &one_issue(vec![issue]),
        &history(vec![hour(1, json!({}))]),
        &no_tokens(),
        now(),
    );
    of(&cards, 1)["description"]
        .as_str()
        .expect("a card's description")
        .to_owned()
}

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
        assert_eq!(described(body), want, "{body:?}");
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
        assert_eq!(described(body), want, "{body:?}");
    }
}

/// A body is the factory host's word, and the card's text goes to a title
/// attribute and a plain-text line: control codes and bidi overrides would
/// survive the page's escaping and act, or hide what they say.
#[test]
fn a_description_holds_printable_characters_only() {
    let body = "the card \u{1b}[31mRED \u{202e}dlrow ollehs text \u{2066}x\u{2069} \u{200f} end";
    let got = described(body);
    assert_eq!(got, "the card [31mRED dlrow ollehs text x end", "{got:?}");
    assert!(
        got.chars().all(|c| !c.is_control()),
        "no terminal control code: {got:?}"
    );
}

#[test]
fn a_long_description_is_cut_at_a_word() {
    let got = described(&"word ".repeat(200));
    assert_eq!(got.chars().count(), 139, "{got}");
    assert!(got.ends_with("word"), "cut on a word, never mid-word");
    assert_eq!(
        described(&"a".repeat(200)),
        "",
        "one word longer than the line is no description"
    );
    let exactly = "x".repeat(140);
    assert_eq!(described(&exactly), exactly, "140 exactly fits");
    let one_over = format!("{} y", "x".repeat(139));
    assert_eq!(
        described(&one_over),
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
    // The runs are owned here and borrowed for the call: the shape #376
    // hands the pure function, with no `'static` and no leak.
    let api = vec![hour(2, json!({"failureKind": "review"}))];
    let web = vec![hour(1, json!({}))];
    let lines: BTreeMap<String, History> = [
        ("api".to_owned(), Some(api.as_slice())),
        ("web".to_owned(), Some(web.as_slice())),
    ]
    .into_iter()
    .collect();
    let cards = achievements::cards(&issues, &lines, &no_tokens(), now());
    let got: Vec<HeadRowNoTokens> = cards
        .heads
        .iter()
        .map(|h| {
            (
                h.factory.clone(),
                h.epics,
                h.tickets,
                h.hours,
                h.success,
                h.unreadable,
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (None, 0, 2, Some(2.0), Some(50), Some(0)),
            (Some("api".to_owned()), 0, 1, Some(1.0), Some(0), Some(0)),
            (Some("web".to_owned()), 0, 1, Some(1.0), Some(100), Some(0)),
        ],
        "each factory's head is its own read, and All adds them"
    );
}
