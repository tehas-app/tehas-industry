//! Slice 8b's writes over played answers: `prepare`, `set_kind`, the
//! links (`wait_on`, `stop_waiting`, `add_part`, `remove_part`), the
//! targets, `file`, and the conditional edits. Each test pins the exact
//! requests (method, path, JSON body) through the player, which answers
//! only the next request its recording holds, so a request too many, or
//! one missing, fails `all_played`.

use std::num::NonZeroU64;

use serde_json::json;
use tehas_ports::{
    Act, At, BlueprintNo, BlueprintWrites, Body, CommentId, Item, Kind, Lost, Mark, MarkName,
    Marker, MarkerEdit, MarkerKind, NewTicket, Outcome, Passing, Pool, Priority, Refusal, Revision,
    Sent, TargetEdit, TargetId, TicketKey, TicketWrites, Unread,
};

use super::super::edit_writes::EDIT_FIELDS;
use super::super::issue_reads::{Items, Var, of_item, of_items, revision};
use super::super::link_writes::{
    ADD_PART, BLOCKERS_FIELDS, KIND_FIELDS, PARENT_FIELDS, PART_FIELDS, REMOVE_PART, STOP_WAITING,
    WAIT_ON, WAITS_FIELDS, github_time,
};
use super::super::marker_write;
use super::super::replay::{Heard, Step};
use super::super::ticket_writes::labels_question;
use super::super::wire::Fault;
use super::super::words::{label_about, label_colours, mark_name, marker_row_of};
use super::REPO_PATH;
use super::issues::*;
use super::writes::{answered, read_failures, rest, write_failures, writer, writes};

fn key(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

fn no(n: u64) -> BlueprintNo {
    BlueprintNo::new(n).unwrap()
}

fn issue_path(n: u64) -> String {
    format!("{REPO_PATH}/issues/{n}")
}

/// An issue node of `acme/web`, with `fields` (JSON members) beside its
/// type, number and project.
fn node(n: u64, fields: &str) -> String {
    let sep = if fields.is_empty() { "" } else { "," };
    format!(
        r#"{{"__typename":"Issue","number":{n},"repository":{{"nameWithOwner":"{OWNER}/{NAME}"}}{sep}{fields}}}"#
    )
}

/// The answer of a question of two items.
fn two(a: String, b: String) -> Heard {
    ok(data(format!(r#"{{"k0":{a},"k1":{b}}}"#)))
}

/// A page of links to issues of this project.
fn links(numbers: &[u64]) -> String {
    let nodes: Vec<String> = numbers
        .iter()
        .map(|n| format!(r#"{{"number":{n},"repository":{{"nameWithOwner":"{OWNER}/{NAME}"}}}}"#))
        .collect();
    format!(
        r#"{{"totalCount":{},"nodes":[{}]}}"#,
        numbers.len(),
        nodes.join(",")
    )
}

fn parent_of(p: Option<u64>) -> String {
    match p {
        Some(p) => format!(r#"{{"number":{p},"repository":{{"nameWithOwner":"{OWNER}/{NAME}"}}}}"#),
        None => "null".to_owned(),
    }
}

fn unsupported() -> Outcome {
    Outcome::Refused(Refusal::Unsupported)
}

fn invalid() -> Outcome {
    Outcome::Refused(Refusal::Invalid)
}

fn cycle() -> Outcome {
    Outcome::Refused(Refusal::Cycle)
}

// prepare.

pub(super) fn table() -> Vec<(&'static str, &'static str)> {
    label_colours().collect()
}

pub(super) fn labels_step(answer: Heard) -> Step {
    let t = table();
    let mut v: Vec<(String, Var)> = vars(None, None)
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
    for (i, (name, _)) in t.iter().enumerate() {
        v.push((format!("l{i}"), Var::Text((*name).to_owned())));
    }
    step(body(&labels_question(t.len()), &v), answer)
}

/// The answer to `prepare`'s question: label `i` as `have(i)` gives it.
pub(super) fn labels_found(have: impl Fn(usize, &str, &str) -> Option<(String, String)>) -> Heard {
    let all: Vec<String> = table()
        .into_iter()
        .enumerate()
        .map(|(i, (name, colour))| {
            let label = have(i, name, colour).map_or(
                json!(null),
                |(c, d)| json!({ "name": name, "color": c, "description": d }),
            );
            format!(r#""l{i}":{label}"#)
        })
        .collect();
    ok(data(format!("{{{}}}", all.join(","))))
}

pub(super) fn as_table(_: usize, name: &str, colour: &str) -> Option<(String, String)> {
    Some((colour.to_owned(), label_about(name).unwrap().to_owned()))
}

pub(super) fn label_made(name: &str) -> Heard {
    let colour = table().into_iter().find(|(n, _)| *n == name).unwrap().1;
    status(
        201,
        &json!({ "name": name, "color": colour, "description": label_about(name).unwrap() })
            .to_string(),
    )
}

pub(super) fn make_step(name: &str, answer: Heard) -> Step {
    let colour = table().into_iter().find(|(n, _)| *n == name).unwrap().1;
    rest(
        "POST",
        format!("{REPO_PATH}/labels"),
        Some(
            json!({ "name": name, "color": colour, "description": label_about(name).unwrap() })
                .to_string(),
        ),
        answer,
    )
}

#[test]
fn prepare_of_labels_as_the_table_gives_them_reads_once_and_sends_nothing() {
    let (site, player) = played(vec![labels_step(labels_found(as_table))]);
    writer(&site).prepare().expect("prepared");
    all_played(&player);
    assert_eq!(writes(&site), 0);
}

#[test]
fn prepare_makes_every_absent_label_with_its_colour_and_text_in_the_tables_order() {
    let mut steps = vec![labels_step(labels_found(|_, _, _| None))];
    for (name, _) in table() {
        steps.push(make_step(name, label_made(name)));
    }
    let (site, player) = played(steps);
    writer(&site).prepare().expect("prepared");
    all_played(&player);
    assert_eq!(writes(&site), u32::try_from(table().len()).unwrap());
}

#[test]
fn prepare_puts_back_only_what_differs_of_a_label() {
    let (first, colour) = table()[0];
    let (site, player) = played(vec![
        labels_step(labels_found(|i, name, colour| {
            let about = label_about(name).unwrap().to_owned();
            Some((
                if i == 0 {
                    "ededed".to_owned()
                } else {
                    colour.to_owned()
                },
                about,
            ))
        })),
        rest(
            "PATCH",
            format!("{REPO_PATH}/labels/{}", crate::encoded(first)),
            Some(json!({ "color": colour }).to_string()),
            label_made(first),
        ),
    ]);
    writer(&site).prepare().expect("prepared");
    all_played(&player);
}

#[test]
fn prepare_goes_on_past_a_label_that_fails_and_answers_the_first() {
    let t = table();
    let mut steps = vec![labels_step(labels_found(|i, name, colour| {
        (i > 1).then(|| as_table(i, name, colour)).flatten()
    }))];
    steps.push(make_step(
        t[0].0,
        status(422, r#"{"message":"Validation Failed"}"#),
    ));
    steps.push(make_step(t[1].0, label_made(t[1].0)));
    let (site, player) = played(steps);
    let got = writer(&site).prepare().expect_err("the first failed");
    all_played(&player);
    assert_eq!(got.mark, Some(MarkName::new(t[0].0).unwrap()));
    assert_eq!(got.why, invalid());
}

#[test]
fn prepare_stops_at_a_failure_of_the_whole_site() {
    let t = table();
    let (site, player) = played(vec![
        labels_step(labels_found(|_, _, _| None)),
        make_step(t[0].0, status(500, "")),
    ]);
    let got = writer(&site).prepare().expect_err("stopped");
    all_played(&player);
    assert_eq!(got.mark, Some(MarkName::new(t[0].0).unwrap()));
    assert_eq!(
        got.why,
        Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe
        }
    );
    assert_eq!(writes(&site), 1);
}

#[test]
fn prepare_whose_question_fails_names_no_label_and_sends_nothing() {
    for (what, answer, want) in read_failures() {
        let (site, player) = played(vec![labels_step(answer)]);
        let got = writer(&site).prepare().expect_err(what);
        all_played(&player);
        assert_eq!(got.mark, None, "{what}");
        assert!(want(&got.why), "{what}: {:?}", got.why);
        assert_eq!(writes(&site), 0, "{what}");
    }
}

#[test]
fn prepare_whose_label_github_answers_otherwise_is_not_applied() {
    let t = table();
    let mut steps = vec![labels_step(labels_found(|i, name, colour| {
        (i > 0).then(|| as_table(i, name, colour)).flatten()
    }))];
    steps.push(make_step(
        t[0].0,
        status(
            201,
            &json!({ "name": t[0].0, "color": "ededed", "description": "" }).to_string(),
        ),
    ));
    let (site, player) = played(steps);
    let got = writer(&site).prepare().expect_err("not applied");
    all_played(&player);
    assert_eq!(got.why, Outcome::Forbidden);
}

// set_kind.

pub(super) fn kind_step(n: u64, kind: Option<&str>) -> Step {
    let k = kind.map_or("null".to_owned(), |k| format!(r#"{{"name":"{k}"}}"#));
    step(
        body(&of_item("", KIND_FIELDS), &vars(Some(n), None)),
        ok(one(node(n, &format!(r#""issueType":{k}"#)))),
    )
}

pub(super) fn kind_set(n: u64, kind: Option<&str>) -> Heard {
    let k = kind.map_or(json!(null), |k| json!({ "name": k }));
    status(200, &json!({ "number": n, "type": k }).to_string())
}

#[test]
fn set_kind_reads_the_type_then_patches_it_by_name() {
    let (site, player) = played(vec![
        kind_step(7, Some("Task")),
        rest(
            "PATCH",
            issue_path(7),
            Some(json!({ "type": "Bug" }).to_string()),
            kind_set(7, Some("Bug")),
        ),
        kind_step(7, Some("Bug")),
        rest(
            "PATCH",
            issue_path(7),
            Some(json!({ "type": null }).to_string()),
            kind_set(7, None),
        ),
    ]);
    let mut h = writer(&site);
    h.set_kind(&key(7), Some(&Kind::Bug)).expect("set");
    h.set_kind(&key(7), None).expect("taken off");
    all_played(&player);
    assert_eq!(writes(&site), 2);
}

#[test]
fn set_kind_of_the_type_there_is_done_and_an_unknown_kind_is_refused() {
    let (site, player) = played(vec![kind_step(7, Some("Epic")), kind_step(7, None)]);
    let mut h = writer(&site);
    h.set_kind(&key(7), Some(&Kind::Epic)).expect("done");
    h.set_kind(&key(7), None).expect("done");
    assert_eq!(h.set_kind(&key(7), Some(&Kind::Unknown)), Err(invalid()));
    all_played(&player);
    assert_eq!(writes(&site), 0);
}

#[test]
fn set_kind_github_answers_with_another_type_is_not_applied() {
    let (site, player) = played(vec![
        kind_step(7, None),
        rest(
            "PATCH",
            issue_path(7),
            Some(json!({ "type": "Bug" }).to_string()),
            kind_set(7, None),
        ),
    ]);
    assert_eq!(
        writer(&site).set_kind(&key(7), Some(&Kind::Bug)),
        Err(Outcome::Forbidden)
    );
    all_played(&player);
}

// wait_on and stop_waiting.

pub(super) fn waits_step(a: (u64, &[u64]), b: (u64, &[u64])) -> Step {
    let field =
        |(n, on): (u64, &[u64])| node(n, &format!(r#""id":"I_{n}","blockedBy":{}"#, links(on)));
    step(
        body(&of_items(2, WAITS_FIELDS), &numbers(&[a.0, b.0])),
        two(field(a), field(b)),
    )
}

pub(super) fn wait_done(n: u64, b: u64) -> Heard {
    ok(json!({ "data": { "done": { "issue": { "number": n }, "blockingIssue": { "number": b } } } }).to_string())
}

pub(super) fn wait_mutation(query: &str, n: u64, b: u64) -> String {
    json!({ "query": query, "variables": { "issue": format!("I_{n}"), "blocking": format!("I_{b}") } })
        .to_string()
}

#[test]
fn wait_on_reads_both_issues_then_sends_one_mutation() {
    let (site, player) = played(vec![
        waits_step((7, &[]), (3, &[])),
        step(wait_mutation(WAIT_ON, 7, 3), wait_done(7, 3)),
    ]);
    writer(&site)
        .wait_on(&key(7), &Item::Ticket(key(3)))
        .expect("waits");
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

#[test]
fn wait_on_a_wait_there_is_done_with_nothing_sent() {
    let (site, player) = played(vec![waits_step((7, &[3]), (3, &[]))]);
    writer(&site)
        .wait_on(&key(7), &Item::Ticket(key(3)))
        .expect("done");
    all_played(&player);
    assert_eq!(writes(&site), 0);
}

#[test]
fn wait_on_a_change_or_on_itself_is_refused_with_no_request() {
    let (site, player) = played(vec![]);
    let mut h = writer(&site);
    let change = Item::Change(tehas_ports::ChangeNo::new(4).unwrap());
    assert_eq!(h.wait_on(&key(7), &change), Err(unsupported()));
    assert_eq!(h.wait_on(&key(7), &Item::Ticket(key(7))), Err(cycle()));
    all_played(&player);
}

#[test]
fn wait_on_that_closes_a_loop_at_any_remove_is_a_cycle_with_nothing_sent() {
    // 3 waits on 5, and 5 on 7: 7 waiting on 3 would close the loop.
    let (site, player) = played(vec![
        waits_step((7, &[]), (3, &[5])),
        step(
            body(&of_items(1, BLOCKERS_FIELDS), &numbers(&[5])),
            ok(data(format!(
                r#"{{"k0":{}}}"#,
                node(5, &format!(r#""blockedBy":{}"#, links(&[7])))
            ))),
        ),
    ]);
    let got = writer(&site).wait_on(&key(7), &Item::Ticket(key(3)));
    all_played(&player);
    assert_eq!(got, Err(cycle()));
    assert_eq!(writes(&site), 0);
}

#[test]
fn wait_on_whose_answer_is_null_is_not_applied() {
    let (site, player) = played(vec![
        waits_step((7, &[]), (3, &[])),
        step(
            wait_mutation(WAIT_ON, 7, 3),
            ok(r#"{"data":{"done":null}}"#.to_owned()),
        ),
    ]);
    let got = writer(&site).wait_on(&key(7), &Item::Ticket(key(3)));
    all_played(&player);
    assert_eq!(got, Err(Outcome::Forbidden));
}

#[test]
fn stop_waiting_sends_one_mutation_and_an_absent_wait_is_done() {
    let (site, player) = played(vec![
        waits_step((7, &[3]), (3, &[])),
        step(wait_mutation(STOP_WAITING, 7, 3), wait_done(7, 3)),
        waits_step((7, &[]), (3, &[])),
        step(
            body(&of_item("", ""), &vars(Some(7), None)),
            ok(one(node(7, ""))),
        ),
    ]);
    let mut h = writer(&site);
    h.stop_waiting(&key(7), &Item::Ticket(key(3)))
        .expect("stopped");
    h.stop_waiting(&key(7), &Item::Ticket(key(3)))
        .expect("done");
    let change = Item::Change(tehas_ports::ChangeNo::new(4).unwrap());
    h.stop_waiting(&key(7), &change)
        .expect("no issue waits on a change");
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

// add_part and remove_part.

pub(super) fn parts_step(p: (u64, Option<u64>), c: (u64, Option<u64>)) -> Step {
    let field = |(n, up): (u64, Option<u64>)| {
        node(n, &format!(r#""id":"I_{n}","parent":{}"#, parent_of(up)))
    };
    step(
        body(&of_items(2, PART_FIELDS), &numbers(&[p.0, c.0])),
        two(field(p), field(c)),
    )
}

fn part_done(p: u64, c: u64, parent: Option<u64>) -> Heard {
    let up = parent.map_or(json!(null), |n| json!({ "number": n }));
    ok(json!({ "data": { "done": { "issue": { "number": p }, "subIssue": { "number": c, "parent": up } } } }).to_string())
}

fn part_mutation(query: &str, p: u64, c: u64) -> String {
    json!({ "query": query, "variables": { "issue": format!("I_{p}"), "part": format!("I_{c}") } })
        .to_string()
}

#[test]
fn add_part_reads_both_then_sends_one_mutation_whose_answer_names_the_parent() {
    let (site, player) = played(vec![
        parts_step((7, None), (8, None)),
        step(part_mutation(ADD_PART, 7, 8), part_done(7, 8, Some(7))),
    ]);
    writer(&site).add_part(&key(7), &key(8)).expect("added");
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

#[test]
fn add_part_already_there_is_done_and_another_parents_child_is_invalid() {
    let (site, player) = played(vec![
        parts_step((7, None), (8, Some(7))),
        parts_step((7, None), (8, Some(9))),
    ]);
    let mut h = writer(&site);
    h.add_part(&key(7), &key(8)).expect("done");
    assert_eq!(
        h.add_part(&key(7), &key(8)),
        Err(Outcome::Refused(Refusal::Invalid))
    );
    assert_eq!(h.add_part(&key(7), &key(7)), Err(cycle()));
    all_played(&player);
    assert_eq!(writes(&site), 0);
}

#[test]
fn add_part_whose_child_is_above_the_parent_is_a_cycle_with_nothing_sent() {
    // 7's parent is 5, and 5's is 8: 8 cannot be a part of 7.
    let (site, player) = played(vec![
        parts_step((7, Some(5)), (8, None)),
        step(
            body(&of_item("", PARENT_FIELDS), &vars(Some(5), None)),
            ok(one(node(5, &format!(r#""parent":{}"#, parent_of(Some(8)))))),
        ),
    ]);
    assert_eq!(writer(&site).add_part(&key(7), &key(8)), Err(cycle()));
    all_played(&player);
    assert_eq!(writes(&site), 0);
}

#[test]
fn add_part_whose_answer_names_no_parent_is_not_applied() {
    let (site, player) = played(vec![
        parts_step((7, None), (8, None)),
        step(part_mutation(ADD_PART, 7, 8), part_done(7, 8, None)),
    ]);
    assert_eq!(
        writer(&site).add_part(&key(7), &key(8)),
        Err(Outcome::Forbidden)
    );
    all_played(&player);
}

#[test]
fn remove_part_sends_one_mutation_and_a_child_not_its_part_is_done() {
    let gone = step(
        body(&of_items(2, PART_FIELDS), &numbers(&[7, 9])),
        ok(r#"{"data":{"repository":{"k0":{"__typename":"Issue","number":7,"repository":{"nameWithOwner":"acme/web"},"id":"I_7","parent":null},"k1":null}},"errors":[{"type":"NOT_FOUND","path":["repository","k1"],"message":"no"}]}"#.to_owned()),
    );
    let (site, player) = played(vec![
        parts_step((7, None), (8, Some(7))),
        step(part_mutation(REMOVE_PART, 7, 8), part_done(7, 8, None)),
        parts_step((7, None), (8, Some(5))),
        gone,
    ]);
    let mut h = writer(&site);
    h.remove_part(&key(7), &key(8)).expect("removed");
    h.remove_part(&key(7), &key(8)).expect("not its part: done");
    h.remove_part(&key(7), &key(9)).expect("not there: done");
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

#[test]
fn every_failure_of_a_links_read_sends_no_write() {
    let ops: Vec<ReadOp> = vec![
        (
            "wait_on",
            || waits_step((7, &[]), (3, &[])),
            |h| h.wait_on(&key(7), &Item::Ticket(key(3))),
        ),
        (
            "stop_waiting",
            || waits_step((7, &[3]), (3, &[])),
            |h| h.stop_waiting(&key(7), &Item::Ticket(key(3))),
        ),
        (
            "add_part",
            || parts_step((7, None), (8, None)),
            |h| h.add_part(&key(7), &key(8)),
        ),
        (
            "remove_part",
            || parts_step((7, None), (8, Some(7))),
            |h| h.remove_part(&key(7), &key(8)),
        ),
        (
            "set_kind",
            || kind_step(7, None),
            |h| h.set_kind(&key(7), Some(&Kind::Bug)),
        ),
    ];
    for (name, before, run) in ops {
        for (what, answer, want) in read_failures() {
            let (site, player) = played(vec![answered(before(), answer)]);
            let got = run(&mut writer(&site));
            all_played(&player);
            let o = got.expect_err(name);
            // A question of two issues reads a missing project as an
            // answer it cannot read (slice 5's `query_each`): nothing is
            // sent either way.
            let two = name != "set_kind" && what == "GraphQL not found";
            assert!(
                want(&o) || (two && o == Outcome::Unread(Unread::Malformed)),
                "{name} at {what}: {o:?}"
            );
            assert_eq!(writes(&site), 0, "{name} at {what}");
        }
    }
}

/// What a failing answer to a mutation answers: once sent, a time limit,
/// a lost connection or a server's error may have landed.
fn mutation_failures() -> Vec<super::writes::Failure> {
    vec![
        ("401", status(401, "{}"), |o| *o == Outcome::SignedOut),
        ("403", status(403, "{}"), |o| *o == Outcome::Forbidden),
        ("500", status(500, ""), |o| {
            *o == Outcome::Unavailable {
                why: Passing::Server,
                sent: Sent::Maybe,
            }
        }),
        ("time limit", fault(Fault::Late), |o| {
            *o == Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::Maybe,
            }
        }),
        ("connection lost", fault(Fault::Lost), |o| {
            *o == Outcome::Unavailable {
                why: Passing::Unreachable,
                sent: Sent::Maybe,
            }
        }),
        ("not connected", fault(Fault::NotSent), |o| {
            *o == Outcome::Unavailable {
                why: Passing::Unreachable,
                sent: Sent::No,
            }
        }),
        (
            "refused",
            ok(r#"{"data":{"done":null},"errors":[{"type":"UNPROCESSABLE","message":"no"}]}"#.to_owned()),
            |o| *o == Outcome::Refused(Refusal::Invalid),
        ),
        (
            "spent",
            ok(r#"{"data":null,"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]}"#.to_owned()),
            |o| matches!(o, Outcome::Spent { pool: Pool::Priced, .. }),
        ),
        ("malformed", ok("{not json".to_owned()), |o| {
            *o == Outcome::Unread(Unread::Malformed)
        }),
    ]
}

#[test]
fn every_failure_of_a_links_mutation_is_named_and_sent_once() {
    let ops: Vec<WriteOp> = vec![
        (
            "wait_on",
            || {
                vec![
                    waits_step((7, &[]), (3, &[])),
                    step(wait_mutation(WAIT_ON, 7, 3), ok(String::new())),
                ]
            },
            |h| h.wait_on(&key(7), &Item::Ticket(key(3))),
        ),
        (
            "add_part",
            || {
                vec![
                    parts_step((7, None), (8, None)),
                    step(part_mutation(ADD_PART, 7, 8), ok(String::new())),
                ]
            },
            |h| h.add_part(&key(7), &key(8)),
        ),
    ];
    for (name, steps, run) in ops {
        for (what, answer, want) in mutation_failures() {
            let mut s = steps();
            let last = s.pop().unwrap();
            s.push(answered(last, answer));
            let (site, player) = played(s);
            let got = run(&mut writer(&site));
            all_played(&player);
            let o = got.expect_err(name);
            assert!(want(&o), "{name} at {what}: {o:?}");
            assert!(writes(&site) <= 1, "{name} at {what}");
        }
    }
}

/// A write under test: its name, its recording, and how it is called.
type Run = fn(&mut Items) -> Result<(), Outcome>;
type ReadOp = (&'static str, fn() -> Step, Run);
type WriteOp = (&'static str, fn() -> Vec<Step>, Run);

// Targets.

fn at(text: &str) -> At {
    At::new(i64::try_from(crate::app::epoch_of(text).unwrap()).unwrap())
}

#[test]
fn a_time_is_written_as_github_reads_it() {
    for text in [
        "1970-01-01T00:00:00Z",
        "2000-02-29T23:59:59Z",
        "2026-12-31T12:30:05Z",
        "2027-01-01T00:00:00Z",
        "2100-03-01T00:00:00Z",
    ] {
        assert_eq!(github_time(at(text)).unwrap(), text);
    }
}

pub(super) fn milestone(n: u64, title: &str, state: &str, due: Option<&str>) -> Heard {
    status(
        200,
        &json!({ "number": n, "title": title, "state": state, "due_on": due }).to_string(),
    )
}

/// The reports a handle holds: one of `Forbidden` on the tickets port,
/// counted once, and nothing else.
fn told_once_not_applied(h: &mut Items) {
    use tehas_ports::Reports as _;
    let reports = h.take_reports();
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(reports[0].port, tehas_ports::PortName::Tickets);
    assert_eq!(reports[0].outcome, Outcome::Forbidden);
    assert_eq!(reports[0].calls, 1);
}

#[test]
fn new_target_sends_noon_of_the_day_asked_and_takes_a_day_github_shifts() {
    let due = at("2027-01-01T17:45:00Z");
    let (site, player) = played(vec![rest(
        "POST",
        format!("{REPO_PATH}/milestones"),
        Some(json!({ "title": "v2.1", "due_on": "2027-01-01T12:00:00Z" }).to_string()),
        milestone(4, " v2.1 ", "open", Some("2027-01-02T07:00:00Z")),
    )]);
    let mut h = writer(&site);
    let id = h.new_target("v2.1", Some(due)).expect("made");
    all_played(&player);
    assert_eq!(id, TargetId::new("4"));
    use tehas_ports::Reports as _;
    assert!(h.take_reports().is_empty(), "held as asked");
}

#[test]
fn new_target_made_stands_whatever_else_github_answers() {
    let path = format!("{REPO_PATH}/milestones");
    let asked = Some(json!({ "title": "v2.1" }).to_string());
    let (site, player) = played(vec![
        rest(
            "POST",
            path.clone(),
            asked.clone(),
            milestone(4, "v2.1", "open", Some("2027-03-01T08:00:00Z")),
        ),
        rest(
            "POST",
            path.clone(),
            asked.clone(),
            status(201, r#"{"number":5,"title":7}"#),
        ),
        rest("POST", path, asked, status(201, r#"{"title":"v2.1"}"#)),
    ]);
    let mut h = writer(&site);
    assert_eq!(h.new_target(" ", None), Err(invalid()));
    {
        use tehas_ports::Reports as _;
        let _refused = h.take_reports();
    }
    assert_eq!(h.new_target("v2.1", None), Ok(TargetId::new("4")));
    told_once_not_applied(&mut h);
    assert_eq!(h.new_target("v2.1", None), Ok(TargetId::new("5")));
    told_once_not_applied(&mut h);
    assert_eq!(
        h.new_target("v2.1", None),
        Err(Outcome::Unread(Unread::Malformed))
    );
    all_played(&player);
}

#[test]
fn edit_target_patches_only_what_it_changes() {
    let path = format!("{REPO_PATH}/milestones/4");
    let (site, player) = played(vec![
        rest(
            "PATCH",
            path.clone(),
            Some(json!({ "title": "v2.2" }).to_string()),
            milestone(4, "v2.2", "open", None),
        ),
        rest(
            "PATCH",
            path.clone(),
            Some(json!({ "due_on": null }).to_string()),
            milestone(4, "v2.2", "open", None),
        ),
        rest(
            "PATCH",
            path.clone(),
            Some(json!({ "state": "closed" }).to_string()),
            milestone(4, "v2.2", "closed", None),
        ),
        rest(
            "PATCH",
            path,
            Some(json!({ "state": "open" }).to_string()),
            milestone(4, "v2.2", "closed", None),
        ),
    ]);
    let mut h = writer(&site);
    let id = TargetId::new("4");
    h.edit_target(&id, &TargetEdit::Retitle("v2.2".to_owned()))
        .expect("retitled");
    h.edit_target(&id, &TargetEdit::Due(None)).expect("no date");
    h.edit_target(&id, &TargetEdit::Close).expect("closed");
    assert_eq!(
        h.edit_target(&id, &TargetEdit::Reopen),
        Err(Outcome::Forbidden)
    );
    assert_eq!(
        h.edit_target(&TargetId::new("v2"), &TargetEdit::Close),
        Err(Outcome::NotFound)
    );
    all_played(&player);
}

#[test]
fn every_failure_of_a_targets_write_is_named_and_sent_once() {
    for (what, answer, want) in write_failures(false) {
        let (site, player) = played(vec![rest(
            "PATCH",
            format!("{REPO_PATH}/milestones/4"),
            Some(json!({ "state": "closed" }).to_string()),
            answer,
        )]);
        let got = writer(&site).edit_target(&TargetId::new("4"), &TargetEdit::Close);
        all_played(&player);
        let o = got.expect_err(what);
        assert!(want(&o), "{what}: {o:?}");
        assert!(writes(&site) <= 1);
    }
}

// file.

fn approve() -> Mark {
    Mark::Act(Act::Approve)
}

fn new_ticket() -> NewTicket {
    NewTicket {
        title: "A report".to_owned(),
        text: Body::Text("What broke.".to_owned()),
        markers: Vec::new(),
        marks: Vec::new(),
        kind: None,
        priority: Priority::Normal,
        target: None,
        parent: None,
    }
}

fn filed(n: u64, labels: &[String], milestone: Option<u64>, kind: Option<&str>) -> Heard {
    let labels: Vec<_> = labels.iter().map(|l| json!({ "name": l })).collect();
    status(
        201,
        &json!({
            "number": n,
            "html_url": format!("{WEB}/issues/{n}"),
            "title": "A report",
            "labels": labels,
            "milestone": milestone.map(|m| json!({ "number": m })),
            "type": kind.map(|k| json!({ "name": k })),
        })
        .to_string(),
    )
}

#[test]
fn file_posts_the_issue_with_its_markers_labels_milestone_and_type() {
    let marker = Marker::HoldCleared;
    let text = marker_write::write("What broke.", std::slice::from_ref(&marker), None).unwrap();
    let label = mark_name(&approve());
    let (site, player) = played(vec![rest(
        "POST",
        format!("{REPO_PATH}/issues"),
        Some(
            json!({ "title": "A report", "body": text, "labels": [label], "milestone": 4, "type": "Bug" })
                .to_string(),
        ),
        filed(12, std::slice::from_ref(&label), Some(4), Some("Bug")),
    )]);
    let mut new = new_ticket();
    new.markers = vec![marker];
    new.marks = vec![approve()];
    new.target = Some(TargetId::new("4"));
    new.kind = Some(Kind::Bug);
    let posted = writer(&site).file(&new).expect("filed");
    all_played(&player);
    assert_eq!(posted.id, key(12));
    assert_eq!(posted.link.as_str(), format!("{WEB}/issues/12"));
}

#[test]
fn file_refuses_what_it_cannot_write_before_any_request() {
    let (site, player) = played(vec![]);
    let mut h = writer(&site);
    let mut urgent = new_ticket();
    urgent.priority = Priority::Urgent;
    assert_eq!(h.file(&urgent).map(|_| ()), Err(unsupported()));
    let mut parted = new_ticket();
    parted.parent = Some(key(3));
    assert_eq!(h.file(&parted).map(|_| ()), Err(unsupported()));
    let mut summed = new_ticket();
    summed.text = Body::Summed(tehas_ports::Sum {
        sha256: tehas_ports::Sha256::new("a".repeat(64)).unwrap(),
        len: 1,
    });
    assert_eq!(h.file(&summed).map(|_| ()), Err(invalid()));
    let mut untitled = new_ticket();
    untitled.title = String::new();
    assert_eq!(h.file(&untitled).map(|_| ()), Err(invalid()));
    let mut foreign = new_ticket();
    foreign.text = Body::Text(
        marker_row_of(&MarkerKind::HoldCleared)
            .unwrap()
            .open
            .to_owned(),
    );
    assert_eq!(h.file(&foreign).map(|_| ()), Err(invalid()));
    let mut elsewhere = new_ticket();
    elsewhere.target = Some(TargetId::new("v2"));
    assert_eq!(h.file(&elsewhere).map(|_| ()), Err(Outcome::NotFound));
    all_played(&player);
}

/// GitHub files an issue from a person below write and drops what only a
/// writer may set, its labels among them. The ticket stands: its key is
/// the answer, and the dropped labels are told once as a report.
#[test]
fn a_filing_github_keeps_without_its_labels_answers_its_key_and_one_report() {
    let label = mark_name(&approve());
    let (site, player) = played(vec![rest(
        "POST",
        format!("{REPO_PATH}/issues"),
        Some(json!({ "title": "A report", "body": "What broke.", "labels": [label] }).to_string()),
        filed(12, &[], None, None),
    )]);
    let mut new = new_ticket();
    new.marks = vec![approve()];
    let mut h = writer(&site);
    let posted = h.file(&new).expect("filed");
    all_played(&player);
    assert_eq!(posted.id, key(12));
    told_once_not_applied(&mut h);
}

#[test]
fn a_filing_answered_with_its_number_stands_and_one_with_none_is_unread() {
    let path = format!("{REPO_PATH}/issues");
    let asked = Some(json!({ "title": "A report", "body": "What broke." }).to_string());
    let (site, player) =
        played(vec![
        rest(
            "POST",
            path.clone(),
            asked.clone(),
            status(
                201,
                &json!({ "number": 12, "html_url": format!("{WEB}/issues/12"), "labels": "odd" })
                    .to_string(),
            ),
        ),
        rest(
            "POST",
            path.clone(),
            asked.clone(),
            status(201, &json!({ "html_url": format!("{WEB}/issues/13") }).to_string()),
        ),
        rest("POST", path, asked, status(201, "{not json")),
    ]);
    let mut h = writer(&site);
    assert_eq!(h.file(&new_ticket()).expect("filed").id, key(12));
    told_once_not_applied(&mut h);
    assert_eq!(
        h.file(&new_ticket()).map(|_| ()),
        Err(Outcome::Unread(Unread::Malformed))
    );
    assert_eq!(
        h.file(&new_ticket()).map(|_| ()),
        Err(Outcome::Unread(Unread::Malformed))
    );
    all_played(&player);
}

#[test]
fn a_text_beside_markers_is_written_as_the_reader_keeps_it() {
    let hold = Marker::HoldCleared;
    let text = marker_write::write("What broke.", std::slice::from_ref(&hold), None).unwrap();
    let (site, player) = played(vec![rest(
        "POST",
        format!("{REPO_PATH}/issues"),
        Some(json!({ "title": "A report", "body": text }).to_string()),
        filed(12, &[], None, None),
    )]);
    let mut new = new_ticket();
    new.text = Body::Text("\n\nWhat broke.\n  \n".to_owned());
    new.markers = vec![hold];
    writer(&site).file(&new).expect("filed");
    all_played(&player);
}

// The conditional edits.

pub(super) fn held_step(n: u64, title: &str, body_text: &str) -> Step {
    step(
        body(&of_item("", EDIT_FIELDS), &vars(Some(n), None)),
        ok(one(node(
            n,
            &format!(
                r#""title":{},"body":{},"url":"{WEB}/issues/{n}""#,
                json!(title),
                json!(body_text)
            ),
        ))),
    )
}

pub(super) fn edited(n: u64, title: &str, body_text: &str) -> Heard {
    status(
        200,
        &json!({ "number": n, "title": title, "body": body_text, "html_url": format!("{WEB}/issues/{n}") })
            .to_string(),
    )
}

#[test]
fn an_edit_at_its_revision_rewrites_the_text_and_keeps_the_markers() {
    let hold = Marker::HoldCleared;
    let was = marker_write::write("Old words.", std::slice::from_ref(&hold), Some(no(7))).unwrap();
    let now = marker_write::write("New words.", std::slice::from_ref(&hold), Some(no(7))).unwrap();
    let since = revision(&["T", &was]);
    let (site, player) = played(vec![
        held_step(7, "T", &was),
        rest(
            "PATCH",
            issue_path(7),
            Some(json!({ "body": now }).to_string()),
            edited(7, "T", &now),
        ),
    ]);
    let link = TicketWrites::edit(
        &mut writer(&site),
        &key(7),
        None,
        Some("New words."),
        &MarkerEdit::default(),
        &since,
    )
    .expect("edited");
    all_played(&player);
    assert_eq!(link.as_str(), format!("{WEB}/issues/7"));
}

#[test]
fn an_edit_at_another_revision_is_a_conflict_with_nothing_sent() {
    let (site, player) = played(vec![held_step(7, "T", "Moved on.")]);
    let got = BlueprintWrites::edit(
        &mut writer(&site),
        no(7),
        None,
        Some("Stale."),
        &MarkerEdit::default(),
        &Revision::new("r0"),
    );
    all_played(&player);
    assert_eq!(got, Err(Outcome::Conflict(Lost::Changed)));
    assert_eq!(writes(&site), 0);
}

#[test]
fn a_title_edit_sends_no_body_and_an_edit_that_changes_nothing_sends_nothing() {
    let since = revision(&["T", "Words."]);
    let (site, player) = played(vec![
        held_step(7, "T", "Words."),
        rest(
            "PATCH",
            issue_path(7),
            Some(json!({ "title": "U" }).to_string()),
            edited(7, "U", "Words."),
        ),
        held_step(7, "T", "Words."),
    ]);
    let mut h = writer(&site);
    let none = MarkerEdit::default();
    TicketWrites::edit(&mut h, &key(7), Some("U"), None, &none, &since).expect("retitled");
    TicketWrites::edit(&mut h, &key(7), Some("T"), Some("Words."), &none, &since)
        .expect("nothing to change");
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

fn link(remove: bool) -> Marker {
    Marker::Link {
        blueprint: no(7),
        remove,
    }
}

#[test]
fn an_edit_drops_a_link_but_never_a_restraint() {
    let hold = Marker::HoldCleared;
    let was = marker_write::write("Words.", &[link(false), hold.clone()], Some(no(7))).unwrap();
    let now = marker_write::write("Words.", std::slice::from_ref(&hold), Some(no(7))).unwrap();
    let since = revision(&["T", &was]);
    let (site, player) = played(vec![
        held_step(7, "T", &was),
        held_step(7, "T", &was),
        rest(
            "PATCH",
            issue_path(7),
            Some(json!({ "body": now }).to_string()),
            edited(7, "T", &now),
        ),
    ]);
    let mut h = writer(&site);
    let drop_hold = MarkerEdit {
        set: Vec::new(),
        drop: vec![(MarkerKind::HoldCleared, None)],
    };
    assert_eq!(
        TicketWrites::edit(&mut h, &key(7), None, None, &drop_hold, &since),
        Err(invalid())
    );
    let drop_link = MarkerEdit {
        set: Vec::new(),
        drop: vec![(MarkerKind::Link, None)],
    };
    TicketWrites::edit(&mut h, &key(7), None, None, &drop_link, &since).expect("dropped");
    all_played(&player);
    let left = super::super::marker_text::read(&now, Some(no(7))).markers;
    assert_eq!(left, vec![hold]);
    assert_eq!(writes(&site), 1);
}

#[test]
fn an_edit_sets_a_marker_in_its_place_and_one_already_there_changes_nothing() {
    let hold = Marker::HoldCleared;
    let was = marker_write::write("Words.", &[link(false), hold.clone()], Some(no(7))).unwrap();
    let now = marker_write::write("Words.", &[link(true), hold.clone()], Some(no(7))).unwrap();
    let since = revision(&["T", &was]);
    let (site, player) = played(vec![
        held_step(7, "T", &was),
        rest(
            "PATCH",
            issue_path(7),
            Some(json!({ "body": now }).to_string()),
            edited(7, "T", &now),
        ),
        held_step(7, "T", &was),
    ]);
    let mut h = writer(&site);
    let set_link = MarkerEdit {
        set: vec![link(true)],
        drop: Vec::new(),
    };
    TicketWrites::edit(&mut h, &key(7), None, None, &set_link, &since).expect("set");
    assert_eq!(
        super::super::marker_text::read(&now, Some(no(7))).markers,
        vec![link(true), hold.clone()],
        "replaced where it stood"
    );
    let set_hold = MarkerEdit {
        set: vec![hold],
        drop: Vec::new(),
    };
    TicketWrites::edit(&mut h, &key(7), None, None, &set_hold, &since).expect("as it was");
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

#[test]
fn an_edits_text_beside_markers_is_written_as_the_reader_keeps_it() {
    let hold = Marker::HoldCleared;
    let was = marker_write::write("Old.", std::slice::from_ref(&hold), Some(no(7))).unwrap();
    let now = marker_write::write("New.", std::slice::from_ref(&hold), Some(no(7))).unwrap();
    let c_was = marker_write::write("Old.", std::slice::from_ref(&hold), Some(no(4))).unwrap();
    let c_now = marker_write::write("New.", std::slice::from_ref(&hold), Some(no(4))).unwrap();
    let (site, player) = played_bot(vec![
        held_step(7, " T ", &was),
        rest(
            "PATCH",
            issue_path(7),
            Some(json!({ "title": "T", "body": now }).to_string()),
            edited(7, " T", &now),
        ),
        rest(
            "GET",
            comment_path(55),
            None,
            comment(55, "issues/4", &c_was),
        ),
        rest(
            "PATCH",
            comment_path(55),
            Some(json!({ "body": c_now }).to_string()),
            comment(55, "issues/4", &c_now),
        ),
    ]);
    let mut h = writer(&site);
    TicketWrites::edit(
        &mut h,
        &key(7),
        Some("T"),
        Some("\n\nNew.\n\n"),
        &MarkerEdit::default(),
        &revision(&[" T ", &was]),
    )
    .expect("edited, its title tidied by GitHub");
    h.edit_comment(
        &CommentId::new("55"),
        "New.\n",
        &MarkerEdit::default(),
        &revision(&[&c_was]),
    )
    .expect("edited");
    all_played(&player);
}

/// A text holding a marker that does not read is edited in place: the
/// text replaced, the marker byte for byte where it stood (the ports' law
/// `markers::an_unreadable_marker_is_kept`; it was `Refused(Unsupported)`
/// until the in-place edit).
#[test]
fn an_edit_of_a_text_holding_an_unreadable_marker_keeps_it_where_it_stands() {
    let row = marker_row_of(&MarkerKind::Question).unwrap();
    let was = format!("Words.\r\n\r\n{}", row.open);
    let now = format!("Other words.\r\n\r\n{}", row.open);
    let since = revision(&["T", &was]);
    let (site, player) = played(vec![
        held_step(7, "T", &was),
        rest(
            "PATCH",
            issue_path(7),
            Some(json!({ "body": now }).to_string()),
            edited(7, "T", &now),
        ),
    ]);
    TicketWrites::edit(
        &mut writer(&site),
        &key(7),
        None,
        Some("Other words."),
        &MarkerEdit::default(),
        &since,
    )
    .expect("edited in place");
    all_played(&player);
}

/// Dropping a restraint stays `Refused(Invalid)` with nothing sent, also
/// where the text holds a marker that does not read.
#[test]
fn a_restraints_drop_beside_an_unreadable_marker_is_refused_with_nothing_sent() {
    let row = marker_row_of(&MarkerKind::Question).unwrap();
    let hold = marker_write::render(&Marker::HoldCleared).unwrap();
    let was = format!("Words.\n\n{}\n{hold}", row.open);
    let since = revision(&["T", &was]);
    let (site, player) = played(vec![held_step(7, "T", &was)]);
    let drop = MarkerEdit {
        drop: vec![(MarkerKind::HoldCleared, None)],
        ..Default::default()
    };
    let got = TicketWrites::edit(&mut writer(&site), &key(7), None, None, &drop, &since);
    all_played(&player);
    assert_eq!(got, Err(invalid()));
    assert_eq!(writes(&site), 0);
}

#[test]
fn an_edit_github_keeps_otherwise_is_not_applied() {
    let since = revision(&["T", "Words."]);
    let (site, player) = played(vec![
        held_step(7, "T", "Words."),
        rest(
            "PATCH",
            issue_path(7),
            Some(json!({ "body": "New." }).to_string()),
            edited(7, "T", "Words."),
        ),
    ]);
    let got = TicketWrites::edit(
        &mut writer(&site),
        &key(7),
        None,
        Some("New."),
        &MarkerEdit::default(),
        &since,
    );
    all_played(&player);
    assert_eq!(got, Err(Outcome::Forbidden));
}

fn comment_path(id: u64) -> String {
    format!("{REPO_PATH}/issues/comments/{id}")
}

/// The App's bot account, as GitHub's REST names it, as JSON text.
fn our_bot() -> String {
    json!({ "login": "industry-test[bot]", "id": BOT_ID, "type": "Bot" }).to_string()
}

/// Comment `id` on `on`, written by the App's bot.
fn comment(id: u64, on: &str, text: &str) -> Heard {
    comment_by(id, on, text, Some(&our_bot()))
}

/// Comment `id` on `on`, written by `user` (GitHub's REST user as JSON
/// text), or with no author.
fn comment_by(id: u64, on: &str, text: &str, user: Option<&str>) -> Heard {
    let mut c =
        json!({ "id": id, "html_url": format!("{WEB}/{on}#issuecomment-{id}"), "body": text });
    if let Some(user) = user {
        c["user"] = serde_json::from_str(user).expect("a user as JSON");
    }
    status(200, &c.to_string())
}

#[test]
fn edit_comment_reads_the_comment_then_patches_its_body() {
    let since = revision(&["Before."]);
    let (site, player) = played_bot(vec![
        rest(
            "GET",
            comment_path(55),
            None,
            comment(55, "issues/4", "Before."),
        ),
        rest(
            "PATCH",
            comment_path(55),
            Some(json!({ "body": "After." }).to_string()),
            comment(55, "issues/4", "After."),
        ),
    ]);
    let link = writer(&site)
        .edit_comment(
            &CommentId::new("55"),
            "After.",
            &MarkerEdit::default(),
            &since,
        )
        .expect("edited");
    all_played(&player);
    assert_eq!(link.as_str(), format!("{WEB}/issues/4#issuecomment-55"));
    assert_eq!(writes(&site), 1);
}

#[test]
fn edit_comment_refuses_a_stale_revision_a_pull_requests_comment_and_a_foreign_id() {
    let (site, player) = played_bot(vec![
        rest(
            "GET",
            comment_path(55),
            None,
            comment(55, "issues/4", "Moved."),
        ),
        rest(
            "GET",
            comment_path(56),
            None,
            comment(56, "pull/5", "On a change."),
        ),
    ]);
    let mut h = writer(&site);
    let none = MarkerEdit::default();
    let since = revision(&["Before."]);
    assert_eq!(
        h.edit_comment(&CommentId::new("55"), "After.", &none, &since),
        Err(Outcome::Conflict(Lost::Changed))
    );
    assert_eq!(
        h.edit_comment(&CommentId::new("56"), "After.", &none, &since),
        Err(Outcome::NotFound)
    );
    assert_eq!(
        h.edit_comment(&CommentId::new("IC_x"), "After.", &none, &since),
        Err(Outcome::NotFound)
    );
    all_played(&player);
    assert_eq!(writes(&site), 0);
}

#[test]
fn an_edit_comment_github_keeps_otherwise_is_not_applied() {
    let since = revision(&["Before."]);
    let (site, player) = played_bot(vec![
        rest(
            "GET",
            comment_path(55),
            None,
            comment(55, "issues/4", "Before."),
        ),
        rest(
            "PATCH",
            comment_path(55),
            Some(json!({ "body": "After." }).to_string()),
            comment(55, "issues/4", "Before."),
        ),
    ]);
    let got = writer(&site).edit_comment(
        &CommentId::new("55"),
        "After.",
        &MarkerEdit::default(),
        &since,
    );
    all_played(&player);
    assert_eq!(got, Err(Outcome::Forbidden));
}

/// tehas#3254: a comment the App's bot did not write is `Forbidden` after
/// its read, with nothing sent: a person's, another bot's, one of an account
/// that holds the bot's login under another id, one typed a user under the
/// bot's id, and one with no author. A site that knows no bot id edits no
/// comment, its own as well.
#[test]
fn edit_comment_edits_only_the_bots_own_comment() {
    let theirs = [
        Some(json!({ "login": "jules", "id": 7, "type": "User" }).to_string()),
        Some(json!({ "login": "other-app[bot]", "id": 9, "type": "Bot" }).to_string()),
        Some(json!({ "login": "industry-test[bot]", "id": 8, "type": "Bot" }).to_string()),
        Some(json!({ "login": "industry-test", "id": BOT_ID, "type": "User" }).to_string()),
        None,
    ];
    let since = revision(&["Theirs."]);
    for user in theirs {
        let (site, player) = played_bot(vec![rest(
            "GET",
            comment_path(55),
            None,
            comment_by(55, "issues/4", "Theirs.", user.as_deref()),
        )]);
        let got = writer(&site).edit_comment(
            &CommentId::new("55"),
            "Ours now.",
            &MarkerEdit::default(),
            &since,
        );
        all_played(&player);
        assert_eq!(got, Err(Outcome::Forbidden), "{user:?}");
        assert_eq!(writes(&site), 0, "{user:?}");
    }
    let (site, player) = played(vec![rest(
        "GET",
        comment_path(55),
        None,
        comment(55, "issues/4", "Theirs."),
    )]);
    let got = writer(&site).edit_comment(
        &CommentId::new("55"),
        "Ours now.",
        &MarkerEdit::default(),
        &since,
    );
    all_played(&player);
    assert_eq!(got, Err(Outcome::Forbidden), "no bot id is known");
    assert_eq!(writes(&site), 0, "no bot id is known");
}

/// Through a handle that is not the factory's own, the operator's, every
/// comment's edit is `Forbidden` with no request, the bot's own as well.
#[test]
fn edit_comment_through_another_handle_sends_nothing() {
    let (site, player) = played_with(Vec::new(), |o| {
        o.bot = Some(BOT_ID);
        o.operator = Some(tehas_ports::Secret::new("gho_theoperators"));
    });
    let mut h = super::writes::writer_as(&site, &tehas_ports::Actor::Operator)
        .expect("the operator's handle");
    let got = h.edit_comment(
        &CommentId::new("55"),
        "After.",
        &MarkerEdit::default(),
        &revision(&["Before."]),
    );
    all_played(&player);
    assert_eq!(got, Err(Outcome::Forbidden));
    assert_eq!(writes(&site), 0);
}

#[test]
fn every_failure_of_an_edits_write_is_named_and_sent_once() {
    let since = revision(&["T", "Words."]);
    for (what, answer, want) in write_failures(false) {
        let (site, player) = played(vec![
            held_step(7, "T", "Words."),
            rest(
                "PATCH",
                issue_path(7),
                Some(json!({ "body": "New." }).to_string()),
                answer,
            ),
        ]);
        let got = TicketWrites::edit(
            &mut writer(&site),
            &key(7),
            None,
            Some("New."),
            &MarkerEdit::default(),
            &since,
        );
        all_played(&player);
        let o = got.expect_err(what);
        assert!(want(&o), "{what}: {o:?}");
        assert!(writes(&site) <= 1);
    }
}

#[test]
fn every_failure_of_an_edits_read_sends_no_write() {
    let since = revision(&["T", "Words."]);
    for (what, answer, want) in read_failures() {
        let (site, player) = played(vec![answered(held_step(7, "T", "Words."), answer)]);
        let got = TicketWrites::edit(
            &mut writer(&site),
            &key(7),
            None,
            Some("New."),
            &MarkerEdit::default(),
            &since,
        );
        all_played(&player);
        let o = got.expect_err(what);
        assert!(want(&o), "{what}: {o:?}");
        assert_eq!(writes(&site), 0);
    }
}

// After the first read.

/// GitHub finds a label by its name in any case, and a change keeps the
/// case the project's label has. Such a label is put back, and the labels
/// after it are prepared too.
#[test]
fn prepare_puts_back_a_label_of_another_case_and_goes_on() {
    let t = table();
    let (first, colour) = t[0];
    let shouted = first.to_ascii_uppercase();
    assert_ne!(shouted, first);
    let (site, player) = played(vec![
        labels_step(labels_found(|i, name, colour| match i {
            0 => Some(("ededed".to_owned(), label_about(name).unwrap().to_owned())),
            1 => None,
            _ => as_table(i, name, colour),
        })),
        rest(
            "PATCH",
            format!("{REPO_PATH}/labels/{}", crate::encoded(first)),
            Some(json!({ "color": colour }).to_string()),
            status(
                200,
                &json!({ "name": shouted, "color": colour, "description": label_about(first).unwrap() })
                    .to_string(),
            ),
        ),
        make_step(t[1].0, label_made(t[1].0)),
    ]);
    writer(&site).prepare().expect("prepared");
    all_played(&player);
    assert_eq!(writes(&site), 2);
}

#[test]
fn set_kind_answered_in_another_case_or_with_white_space_is_applied() {
    let (site, player) = played(vec![
        kind_step(7, None),
        rest(
            "PATCH",
            issue_path(7),
            Some(json!({ "type": "Bug" }).to_string()),
            kind_set(7, Some(" bug ")),
        ),
    ]);
    writer(&site)
        .set_kind(&key(7), Some(&Kind::Bug))
        .expect("set");
    all_played(&player);
}

/// 3 waits on 5, 5 on 6, and 6 on 7: 7 waiting on 3 closes a loop three
/// removes away. The walk reads one step at a time, and nothing more.
#[test]
fn wait_on_walks_a_long_chain_one_question_a_step_and_finds_the_loop() {
    let blockers = |n: u64, on: &[u64]| {
        step(
            body(&of_items(1, BLOCKERS_FIELDS), &numbers(&[n])),
            ok(data(format!(
                r#"{{"k0":{}}}"#,
                node(n, &format!(r#""blockedBy":{}"#, links(on)))
            ))),
        )
    };
    let (site, player) = played(vec![
        waits_step((7, &[]), (3, &[5])),
        blockers(5, &[6]),
        blockers(6, &[7]),
    ]);
    let got = writer(&site).wait_on(&key(7), &Item::Ticket(key(3)));
    all_played(&player);
    assert_eq!(got, Err(cycle()));
    assert_eq!(writes(&site), 0);
    assert_eq!(player.left(), 0);
}

#[test]
fn edit_target_takes_a_due_day_github_shifts() {
    let (site, player) = played(vec![rest(
        "PATCH",
        format!("{REPO_PATH}/milestones/4"),
        Some(json!({ "due_on": "2027-03-01T12:00:00Z" }).to_string()),
        milestone(4, "v2", "open", Some("2027-02-28T23:00:00Z")),
    )]);
    writer(&site)
        .edit_target(
            &TargetId::new("4"),
            &TargetEdit::Due(Some(at("2027-03-01T00:30:00Z"))),
        )
        .expect("due");
    all_played(&player);
}

/// The comments of issue 7, one page, as `Blueprints::comments` asks them
/// at a bound of a hundred: `notes`, each `(id, body, author)` with the
/// author as GraphQL names it, the issue last updated at `updated`.
fn comments_step(notes: &[(u64, &str, String)], updated: &str) -> Step {
    use super::super::blueprints::{Take, comments_first_question};
    let page: Vec<Note> = notes
        .iter()
        .map(|(id, text, author)| {
            let mut n = Note::new(*id, 7, text);
            n.author = author.clone();
            n
        })
        .collect();
    let node = format!(
        r#"{{"__typename":"Issue","number":7,"repository":{{"nameWithOwner":"{}"}},"updatedAt":"{updated}",{}}}"#,
        super::REPO,
        notes_page(page.len() as u64, &page, info(None, None))
    );
    step(
        body(
            &comments_first_question(Take::All { bound: 100 }),
            &vars(Some(7), None),
        ),
        ok(one(node)),
    )
}

/// tehas-ports' law `blueprints::only_its_own_comment_is_edited`
/// (tehas#3254) over the adapter: through the operator's handle every
/// comment is `Forbidden` with no request; through the factory's, another
/// bot's comment and one of an account that holds the bot's login under
/// another id are `Forbidden` after their read, and the bot's own is edited.
#[test]
fn law_only_its_own_comment_is_edited() {
    let ours = bot("industry-test", BOT_ID);
    let other_bot = bot("other-app", 9);
    let same_login = user("industry-test", 8);
    let before = [
        (60, "Ours.", ours.clone()),
        (61, "Another bot's.", other_bot),
        (62, "Under our login.", same_login),
    ];
    let mut after = before.clone();
    after[0].1 = "Ours, edited.";
    let list = || comments_step(&before, T1);
    let theirs_read = |id: u64| {
        let user = match id {
            61 => json!({ "login": "other-app[bot]", "id": 9, "type": "Bot" }).to_string(),
            _ => json!({ "login": "industry-test", "id": 8, "type": "User" }).to_string(),
        };
        rest(
            "GET",
            comment_path(id),
            None,
            comment_by(id, "issues/7", "Theirs.", Some(&user)),
        )
    };
    // Ours and each of theirs found, then ours through the operator's
    // handle: read before and after.
    let mut steps = vec![list(), list(), list(), list(), list()];
    for id in [61, 62] {
        steps.extend([list(), list(), list(), theirs_read(id), list()]);
    }
    steps.extend([
        rest(
            "GET",
            comment_path(60),
            None,
            comment(60, "issues/7", "Ours."),
        ),
        rest(
            "PATCH",
            comment_path(60),
            Some(json!({ "body": "Ours, edited." }).to_string()),
            comment(60, "issues/7", "Ours, edited."),
        ),
        // The edit moved the issue's update time, as GitHub does.
        comments_step(&after, T2),
    ]);
    let (site, player) = played_with(steps, |o| {
        o.bot = Some(BOT_ID);
        o.operator = Some(tehas_ports::Secret::new("gho_theoperators"));
    });
    let mut h = writer(&site);
    let mut not_ours = super::writes::writer_as(&site, &tehas_ports::Actor::Operator)
        .expect("the operator's handle");
    let law = tehas_ports::laws::blueprints::only_its_own_comment_is_edited(
        &mut h,
        &mut not_ours,
        no(7),
        &CommentId::new("60"),
        &[CommentId::new("61"), CommentId::new("62")],
    );
    if let Err(broken) = law {
        panic!("{}: {}", broken.law, broken.what);
    }
    all_played(&player);
    assert_eq!(writes(&site), 1, "the one PATCH of our own");
}
