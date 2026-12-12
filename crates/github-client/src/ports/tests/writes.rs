//! The tickets and blueprints ports' writes over played answers: the
//! exact requests each sends (method, path, JSON body), each failure as
//! its outcome with the right `Sent`, the read before a write, no write
//! sent twice, who may write, and the markers a caller's text may not
//! carry. A played site answers only the next request its recording
//! holds, so `all_played` pins every request and their count.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use tehas_ports::{
    Act, Actor, At, BlueprintNo, BlueprintWrites, CloseReason, Colour, CommentId, Covers,
    LastAttemptMarker, Mark, MarkName, MarkSpec, Marker, MarkerKey, MarkerKind, MillwrightAction,
    MillwrightMarker, NewTicket, Outcome, Passing, PersonKey, Pool, PortName, Priority, Refusal,
    Scope, Secret, Sent, Sha256, SiteId, Step as Press, StepPart, TicketKey, TicketWrites, Token,
    Unread,
};

use super::super::issue_reads::{Items, of_item};
use super::super::marker_text::{ASKED, ASKED_FIELD, HOLD, OM, OM_FINGERPRINT, OM_WORD};
use super::super::replay::{Exchange, Heard, Player, Step};
use super::super::site::GitHub;
use super::super::ticket_writes::{LABEL, LABELS_FIELDS, STATE_FIELDS};
use super::super::wire::Fault;
use super::super::words::{mark_name, marker_row_of};
use super::issues::*;
use super::{C, REPO_PATH};
use tehas_ports::Site as _;

fn key(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

fn no(n: u64) -> BlueprintNo {
    BlueprintNo::new(n).unwrap()
}

fn approve() -> Mark {
    Mark::Act(Act::Approve)
}

fn project_mark(name: &str) -> Mark {
    Mark::Project(MarkName::new(name).unwrap())
}

/// `played`, with a token of the factory's kept for each of `scopes`
/// beside the full one, so a narrowed handle asks no mint.
pub(super) fn played_as(steps: Vec<Step>, scopes: &[Scope]) -> (Arc<GitHub>, Arc<Player>) {
    let (site, player) = played(steps);
    for scope in scopes {
        site.shared().tokens.keep(
            &Covers::Site(SiteId::new(super::REPO)),
            *scope,
            &Token::new(
                Secret::new("ghs_keptforthereplay"),
                At::new(net::now() + 3600),
            ),
        );
    }
    (site, player)
}

/// One REST request and its answer.
pub(super) fn rest(method: &str, path: String, body: Option<String>, answer: Heard) -> Step {
    Step::Asked(Exchange {
        method: method.to_owned(),
        path,
        body,
        tag: None,
        bearer: None,
        answer,
    })
}

pub(super) fn issue_path(n: u64) -> String {
    format!("{REPO_PATH}/issues/{n}")
}

/// The read before a mark, an unmark, a close or a reopen, and its answer.
pub(super) fn state_step(n: u64, answer: Heard) -> Step {
    step(
        body(&of_item("", STATE_FIELDS), &vars(Some(n), None)),
        answer,
    )
}

/// The read before a mark or an unmark, and its answer.
fn labels_step(n: u64, answer: Heard) -> Step {
    step(
        body(&of_item("", LABELS_FIELDS), &vars(Some(n), None)),
        answer,
    )
}

/// GitHub's answer to a label write: the labels the issue carries now.
fn labels_answer(labels: &[String]) -> Heard {
    let all: Vec<_> = labels.iter().map(|l| json!({ "name": l })).collect();
    status(200, &json!(all).to_string())
}

/// GitHub's answer to an issue's state set.
fn state_answer(state: &str) -> Heard {
    status(200, &json!({ "number": 7, "state": state }).to_string())
}

/// The read before a comment, and its answer.
fn there_step(n: u64, answer: Heard) -> Step {
    step(body(&of_item("", ""), &vars(Some(n), None)), answer)
}

/// Issue `n`, open, carrying `labels`.
fn open_with(n: u64, labels: &[String]) -> Heard {
    let mut i = Issue::new(n);
    i.labels = labels
        .iter()
        .enumerate()
        .map(|(at, l)| (format!("LA_{at}"), l.clone()))
        .collect();
    ok(one(i.json()))
}

fn open(n: u64) -> Heard {
    open_with(n, &[])
}

pub(super) fn closed(n: u64) -> Heard {
    ok(one(Issue::new(n).closed("COMPLETED", Vec::new()).json()))
}

/// GitHub's answer to a comment made on issue `n`.
fn made(id: u64, n: u64) -> Heard {
    status(
        201,
        &json!({ "id": id, "html_url": format!("{WEB}/issues/{n}#issuecomment-{id}"), "body": "x" })
            .to_string(),
    )
}

fn comment_body(text: &str) -> Option<String> {
    Some(json!({ "body": text }).to_string())
}

/// The write handle of both ports, as `by`, with a pass of twenty seconds.
pub(super) fn writer_as(site: &GitHub, by: &Actor) -> Result<Items, Outcome> {
    let deadline = Instant::now() + Duration::from_secs(20);
    site.port(by, C, PortName::Tickets, true, deadline)
        .map(Items::new)
}

pub(super) fn writer(site: &GitHub) -> Items {
    writer_as(site, &Actor::Ours(Scope::Full)).expect("a write handle")
}

/// How many requests the site counted on the writes' pool.
pub(super) fn writes(site: &GitHub) -> u32 {
    site.meter()
        .iter()
        .filter(|r| r.pool == Pool::Writes)
        .map(|r| r.calls)
        .sum()
}

fn server_maybe() -> Outcome {
    Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    }
}

fn timeout(sent: Sent) -> Outcome {
    Outcome::Unavailable {
        why: Passing::Timeout,
        sent,
    }
}

fn the_millwright(issue: u64) -> Marker {
    Marker::Millwright(MillwrightMarker::new(no(issue), MillwrightAction::Retry))
}

/// The comment's opening, as the table writes it.
fn open_words() -> &'static str {
    let row = marker_row_of(&MarkerKind::HoldCleared).unwrap();
    &row.open[..row.open.find(row.word).unwrap()]
}

// The happy paths: the exact requests.

#[test]
fn a_note_reads_the_issue_then_posts_one_comment_with_its_marker_first() {
    let text = "Started again.";
    let marker = the_millwright(7);
    let line = super::super::words::marker_text(&marker);
    let sent = format!("{line}\n{text}");
    let (site, player) = played(vec![
        there_step(7, open(7)),
        rest(
            "POST",
            format!("{}/comments", issue_path(7)),
            comment_body(&sent),
            made(901, 7),
        ),
    ]);
    let posted = writer(&site)
        .note(&key(7), text, std::slice::from_ref(&marker))
        .expect("the note");
    all_played(&player);
    assert_eq!(posted.id, CommentId::new("901"));
    assert_eq!(
        posted.link.as_str(),
        format!("{WEB}/issues/7#issuecomment-901")
    );
    assert_eq!(writes(&site), 1);
}

#[test]
fn a_note_without_markers_posts_its_text_as_it_is() {
    let text = "Plain words, `code` and > a quote.\n\n";
    let (site, player) = played(vec![
        there_step(7, open(7)),
        rest(
            "POST",
            format!("{}/comments", issue_path(7)),
            comment_body(text),
            made(5, 7),
        ),
    ]);
    writer(&site).note(&key(7), text, &[]).expect("the note");
    all_played(&player);
}

#[test]
fn a_comment_on_a_blueprint_posts_one_comment() {
    let (site, player) = played(vec![
        there_step(4, open(4)),
        rest(
            "POST",
            format!("{}/comments", issue_path(4)),
            comment_body("Looks right."),
            made(77, 4),
        ),
    ]);
    let posted = writer(&site)
        .comment(no(4), "Looks right.", &[])
        .expect("the comment");
    all_played(&player);
    assert_eq!(posted.id, CommentId::new("77"));
}

#[test]
fn a_mark_puts_its_label_on_with_one_post() {
    let label = mark_name(&approve());
    let (site, player) = played(vec![
        labels_step(7, open(7)),
        rest(
            "POST",
            format!("{}/labels", issue_path(7)),
            Some(json!({ "labels": [label] }).to_string()),
            labels_answer(&[mark_name(&approve())]),
        ),
    ]);
    writer(&site).mark(&key(7), &approve()).expect("the mark");
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

#[test]
fn a_mark_already_on_is_done_with_nothing_sent() {
    let label = mark_name(&approve());
    let (site, player) = played(vec![labels_step(7, open_with(7, &[label]))]);
    writer(&site).mark(&key(7), &approve()).expect("done");
    all_played(&player);
    assert_eq!(writes(&site), 0);
}

#[test]
fn an_unmark_takes_its_label_off_with_one_delete_its_name_encoded() {
    let label = mark_name(&approve());
    let encoded = crate::encoded(&label);
    assert_ne!(encoded, label, "the label holds a character a path encodes");
    let (site, player) = played(vec![
        labels_step(7, open_with(7, std::slice::from_ref(&label))),
        rest(
            "DELETE",
            format!("{}/labels/{encoded}", issue_path(7)),
            None,
            status(200, "[]"),
        ),
    ]);
    writer(&site)
        .unmark(&key(7), &approve())
        .expect("the unmark");
    all_played(&player);
}

#[test]
fn an_unmark_of_an_absent_mark_is_done_with_nothing_sent() {
    let (site, player) = played(vec![labels_step(7, open(7))]);
    writer(&site).unmark(&key(7), &approve()).expect("done");
    all_played(&player);
    assert_eq!(writes(&site), 0);
}

#[test]
fn an_unmark_github_answers_404_is_done_as_one_zero_read_it() {
    let label = mark_name(&approve());
    let (site, player) = played(vec![
        labels_step(7, open_with(7, std::slice::from_ref(&label))),
        rest(
            "DELETE",
            format!("{}/labels/{}", issue_path(7), crate::encoded(&label)),
            None,
            status(404, r#"{"message":"Label does not exist"}"#),
        ),
    ]);
    writer(&site).unmark(&key(7), &approve()).expect("done");
    all_played(&player);
}

// A repository may spell a row of the table as `Epic`, which the reads
// know as its mark. The writes must agree on case with them: the
// presence checks fold, the DELETE names the label as the ticket holds
// it, and a mark the read names held sends nothing.

#[test]
fn an_unmark_of_a_row_held_in_another_case_deletes_the_name_the_ticket_holds() {
    let (site, player) = played(vec![
        labels_step(7, open_with(7, &["Epic".to_owned()])),
        rest(
            "DELETE",
            format!("{}/labels/{}", issue_path(7), crate::encoded("Epic")),
            None,
            labels_answer(&["bug".to_owned()]),
        ),
    ]);
    assert_eq!(writer(&site).unmark(&key(7), &Mark::Epic), Ok(()));
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

#[test]
fn a_mark_of_a_row_held_in_another_case_is_done_with_nothing_sent() {
    let (site, player) = played(vec![labels_step(7, open_with(7, &["Epic".to_owned()]))]);
    assert_eq!(writer(&site).mark(&key(7), &Mark::Epic), Ok(()));
    all_played(&player);
    assert_eq!(writes(&site), 0);
}

#[test]
fn a_mark_of_a_row_answered_in_the_repositories_own_case_is_applied() {
    let label = mark_name(&Mark::Epic);
    let (site, player) = played(vec![
        labels_step(7, open(7)),
        rest(
            "POST",
            format!("{}/labels", issue_path(7)),
            Some(json!({ "labels": [label] }).to_string()),
            labels_answer(&["Epic".to_owned()]),
        ),
    ]);
    assert_eq!(writer(&site).mark(&key(7), &Mark::Epic), Ok(()));
    all_played(&player);
}

#[test]
fn an_unmark_whose_answer_still_holds_the_row_in_another_case_is_not_applied() {
    let (site, player) = played(vec![
        labels_step(7, open_with(7, &["Epic".to_owned()])),
        rest(
            "DELETE",
            format!("{}/labels/{}", issue_path(7), crate::encoded("Epic")),
            None,
            labels_answer(&["EPIC".to_owned()]),
        ),
    ]);
    assert_eq!(
        writer(&site).unmark(&key(7), &Mark::Epic),
        Err(Outcome::Forbidden)
    );
    all_played(&player);
}

fn close_body(word: &str) -> Option<String> {
    Some(json!({ "state": "closed", "state_reason": word }).to_string())
}

#[test]
fn a_close_patches_the_state_and_its_reason() {
    for (reason, word) in [
        (CloseReason::Done, "completed"),
        (CloseReason::NotPlanned, "not_planned"),
        (CloseReason::Duplicate(key(3)), "duplicate"),
    ] {
        let (site, player) = played(vec![
            state_step(7, open(7)),
            rest(
                "PATCH",
                issue_path(7),
                close_body(word),
                state_answer("closed"),
            ),
        ]);
        TicketWrites::close(&mut writer(&site), &key(7), &reason).expect("the close");
        all_played(&player);
        assert_eq!(writes(&site), 1);
    }
}

#[test]
fn a_close_of_a_closed_issue_is_done_with_nothing_sent() {
    let (site, player) = played(vec![state_step(7, closed(7))]);
    TicketWrites::close(&mut writer(&site), &key(7), &CloseReason::Done).expect("done");
    all_played(&player);
}

#[test]
fn a_duplicate_github_refuses_with_422_closes_as_not_planned() {
    let refused = status(422, r#"{"message":"Validation Failed"}"#);
    let (site, player) = played(vec![
        state_step(7, open(7)),
        rest("PATCH", issue_path(7), close_body("duplicate"), refused),
        rest(
            "PATCH",
            issue_path(7),
            close_body("not_planned"),
            state_answer("closed"),
        ),
    ]);
    TicketWrites::close(&mut writer(&site), &key(7), &CloseReason::Duplicate(key(3)))
        .expect("closed as not planned");
    all_played(&player);
    assert_eq!(writes(&site), 2);
}

#[test]
fn a_duplicate_whose_fallback_fails_answers_the_fallbacks_outcome() {
    let refused = status(422, r#"{"message":"Validation Failed"}"#);
    let (site, player) = played(vec![
        state_step(7, open(7)),
        rest("PATCH", issue_path(7), close_body("duplicate"), refused),
        rest(
            "PATCH",
            issue_path(7),
            close_body("not_planned"),
            fault(Fault::Late),
        ),
    ]);
    let got = TicketWrites::close(&mut writer(&site), &key(7), &CloseReason::Duplicate(key(3)));
    all_played(&player);
    assert_eq!(got, Err(timeout(Sent::Maybe)));
}

#[test]
fn a_422_to_any_other_close_is_refused_with_no_second_request() {
    for (reason, word) in [
        (CloseReason::Done, "completed"),
        (CloseReason::NotPlanned, "not_planned"),
    ] {
        let (site, player) = played(vec![
            state_step(7, open(7)),
            rest(
                "PATCH",
                issue_path(7),
                close_body(word),
                status(422, r#"{"message":"Validation Failed"}"#),
            ),
        ]);
        let got = TicketWrites::close(&mut writer(&site), &key(7), &reason);
        all_played(&player);
        assert_eq!(got, Err(Outcome::Refused(Refusal::Invalid)));
    }
}

#[test]
fn a_duplicate_that_times_out_is_maybe_sent_and_never_falls_back() {
    let (site, player) = played(vec![
        state_step(7, open(7)),
        rest(
            "PATCH",
            issue_path(7),
            close_body("duplicate"),
            fault(Fault::Late),
        ),
    ]);
    let got = TicketWrites::close(&mut writer(&site), &key(7), &CloseReason::Duplicate(key(3)));
    all_played(&player);
    assert_eq!(got, Err(timeout(Sent::Maybe)));
}

#[test]
fn a_reopen_patches_the_state_open_and_an_open_issue_is_done() {
    let (site, player) = played(vec![
        state_step(7, closed(7)),
        rest(
            "PATCH",
            issue_path(7),
            Some(json!({ "state": "open" }).to_string()),
            state_answer("open"),
        ),
        state_step(7, open(7)),
    ]);
    let mut h = writer(&site);
    h.reopen(&key(7)).expect("reopened");
    h.reopen(&key(7)).expect("done");
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

#[test]
fn a_blueprint_closes_as_completed_or_not_planned() {
    for (done, word) in [(true, "completed"), (false, "not_planned")] {
        let (site, player) = played(vec![
            state_step(4, open(4)),
            rest(
                "PATCH",
                issue_path(4),
                close_body(word),
                state_answer("closed"),
            ),
        ]);
        BlueprintWrites::close(&mut writer(&site), no(4), done).expect("closed");
        all_played(&player);
    }
}

fn spec(name: &str, colour: Option<&str>, about: Option<&str>) -> MarkSpec {
    MarkSpec {
        name: MarkName::new(name).unwrap(),
        colour: colour.map(|c| Colour::new(c).unwrap()),
        about: about.map(str::to_owned),
    }
}

fn label_step(name: &str, answer: Heard) -> Step {
    let mut v = vars(None, None);
    v.push((
        "label",
        super::super::issue_reads::Var::Text(name.to_owned()),
    ));
    step(body(LABEL, &v), answer)
}

fn label_answer(found: Option<(&str, &str)>) -> Heard {
    let label = found.map_or(
        serde_json::Value::Null,
        |(color, about)| json!({ "name": "area-docs", "color": color, "description": about }),
    );
    ok(json!({ "data": { "repository": { "label": label } } }).to_string())
}

#[test]
fn ensure_mark_makes_an_absent_label_with_its_colour_and_text() {
    let (site, player) = played(vec![
        label_step("area-docs", label_answer(None)),
        rest(
            "POST",
            format!("{REPO_PATH}/labels"),
            Some(r#"{"name":"area-docs","color":"0e8a16","description":"Docs work"}"#.to_owned()),
            status(201, "{}"),
        ),
    ]);
    writer(&site)
        .ensure_mark(&spec("area-docs", Some("0E8A16"), Some("Docs work")))
        .expect("made");
    all_played(&player);
}

#[test]
fn ensure_mark_of_a_label_as_the_spec_says_is_done_with_nothing_sent() {
    let (site, player) = played(vec![label_step(
        "area-docs",
        label_answer(Some(("0e8a16", "Docs work"))),
    )]);
    writer(&site)
        .ensure_mark(&spec("area-docs", Some("0E8A16"), Some("Docs work")))
        .expect("done");
    all_played(&player);
    assert_eq!(writes(&site), 0);
}

#[test]
fn ensure_mark_recolours_with_one_patch_of_what_differs() {
    let (site, player) = played(vec![
        label_step("area-docs", label_answer(Some(("ededed", "Docs work")))),
        rest(
            "PATCH",
            format!("{REPO_PATH}/labels/area-docs"),
            Some(json!({ "color": "0e8a16" }).to_string()),
            status(200, "{}"),
        ),
    ]);
    writer(&site)
        .ensure_mark(&spec("area-docs", Some("0e8a16"), Some("Docs work")))
        .expect("recoloured");
    all_played(&player);
}

#[test]
fn ensure_mark_of_one_of_tehass_labels_is_refused_with_no_request() {
    let (site, player) = played(vec![]);
    let got = writer(&site).ensure_mark(&spec(&mark_name(&approve()), None, None));
    all_played(&player);
    assert_eq!(got, Err(Outcome::Refused(Refusal::Invalid)));
}

// Every failure, on the read before the write and on the write.

/// A write under test: the steps its read before the write takes (none
/// when it reads nothing), its write's method, path and body, and how it
/// is called.
struct Op {
    name: &'static str,
    before: fn() -> Step,
    write: (&'static str, String, Option<String>),
    /// Its write's answer read as done (`unmark` reads a 404 as done).
    run: fn(&mut Items) -> Result<(), Outcome>,
    reads_answer: bool,
}

fn ops() -> Vec<Op> {
    let label = mark_name(&approve());
    vec![
        Op {
            name: "note",
            before: || there_step(7, open(7)),
            write: (
                "POST",
                format!("{}/comments", issue_path(7)),
                comment_body("Hello."),
            ),
            run: |h| h.note(&key(7), "Hello.", &[]).map(|_| ()),
            reads_answer: true,
        },
        Op {
            name: "comment",
            before: || there_step(7, open(7)),
            write: (
                "POST",
                format!("{}/comments", issue_path(7)),
                comment_body("Hello."),
            ),
            run: |h| h.comment(no(7), "Hello.", &[]).map(|_| ()),
            reads_answer: true,
        },
        Op {
            name: "mark",
            before: || labels_step(7, open(7)),
            write: (
                "POST",
                format!("{}/labels", issue_path(7)),
                Some(json!({ "labels": [label.clone()] }).to_string()),
            ),
            run: |h| h.mark(&key(7), &approve()),
            reads_answer: false,
        },
        Op {
            name: "unmark",
            before: || labels_step(7, open_with(7, &[mark_name(&approve())])),
            write: (
                "DELETE",
                format!("{}/labels/{}", issue_path(7), crate::encoded(&label)),
                None,
            ),
            run: |h| h.unmark(&key(7), &approve()),
            reads_answer: false,
        },
        Op {
            name: "close",
            before: || state_step(7, open(7)),
            write: ("PATCH", issue_path(7), close_body("completed")),
            run: |h| TicketWrites::close(h, &key(7), &CloseReason::Done),
            reads_answer: false,
        },
        Op {
            name: "reopen",
            before: || state_step(7, closed(7)),
            write: (
                "PATCH",
                issue_path(7),
                Some(json!({ "state": "open" }).to_string()),
            ),
            run: |h| h.reopen(&key(7)),
            reads_answer: false,
        },
        Op {
            name: "blueprint close",
            before: || state_step(7, open(7)),
            write: ("PATCH", issue_path(7), close_body("not_planned")),
            run: |h| BlueprintWrites::close(h, no(7), false),
            reads_answer: false,
        },
        Op {
            name: "ensure_mark",
            before: || label_step("area-docs", label_answer(None)),
            write: (
                "POST",
                format!("{REPO_PATH}/labels"),
                Some(json!({ "name": "area-docs" }).to_string()),
            ),
            run: |h| h.ensure_mark(&spec("area-docs", None, None)),
            reads_answer: false,
        },
    ]
}

fn spent_headers() -> Vec<(&'static str, String)> {
    vec![
        ("x-ratelimit-remaining", "0".to_owned()),
        ("x-ratelimit-reset", (net::now() + 900).to_string()),
    ]
}

const SECONDARY: &str = r#"{"message":"You have exceeded a secondary rate limit. Please wait a few minutes before you try again."}"#;

/// A failing answer: its name, the answer, and whether an outcome is the
/// one it names.
pub(super) type Failure = (&'static str, Heard, fn(&Outcome) -> bool);

/// What a failing answer of the read before a write answers: never a write
/// that may have gone out.
pub(super) fn read_failures() -> Vec<Failure> {
    vec![
        ("401", status(401, "{}"), |o| *o == Outcome::SignedOut),
        ("403", status(403, "{}"), |o| *o == Outcome::Forbidden),
        (
            "403 rate limit",
            with_headers(403, "{}", &spent_headers()),
            |o| {
                matches!(
                    o,
                    Outcome::Spent {
                        pool: Pool::Priced,
                        ..
                    }
                )
            },
        ),
        ("429", status(429, ""), |o| {
            matches!(
                o,
                Outcome::Spent {
                    pool: Pool::Priced,
                    ..
                }
            )
        }),
        ("404", status(404, "{}"), |o| *o == Outcome::NotFound),
        ("410", status(410, "{}"), |o| *o == Outcome::NotFound),
        ("422", status(422, "{}"), |o| {
            *o == Outcome::Refused(Refusal::Invalid)
        }),
        ("500", status(500, ""), |o| {
            *o == Outcome::Unavailable {
                why: Passing::Server,
                sent: Sent::No,
            }
        }),
        ("time limit", fault(Fault::Late), |o| {
            *o == timeout(Sent::No)
        }),
        ("connection lost", fault(Fault::Lost), |o| {
            *o == Outcome::Unavailable {
                why: Passing::Unreachable,
                sent: Sent::No,
            }
        }),
        ("malformed JSON", ok("{not json".to_owned()), |o| {
            *o == Outcome::Unread(Unread::Malformed)
        }),
        (
            "GraphQL error",
            ok(r#"{"data":null,"errors":[{"type":"FORBIDDEN","message":"no"}]}"#.to_owned()),
            |o| *o == Outcome::Forbidden,
        ),
        (
            "GraphQL not found",
            ok(
                r#"{"data":{"repository":null},"errors":[{"type":"NOT_FOUND","message":"no"}]}"#
                    .to_owned(),
            ),
            |o| *o == Outcome::NotFound,
        ),
    ]
}

/// The read's request with another answer.
pub(super) fn answered(s: Step, answer: Heard) -> Step {
    match s {
        Step::Asked(mut ex) => {
            ex.answer = answer;
            Step::Asked(ex)
        }
        hook => hook,
    }
}

#[test]
fn every_failure_of_the_read_before_a_write_is_named_and_sends_no_write() {
    for op in ops() {
        for (what, answer, want) in read_failures() {
            let (site, player) = played(vec![answered((op.before)(), answer)]);
            let got = (op.run)(&mut writer(&site));
            all_played(&player);
            let o = got.expect_err(op.name);
            assert!(want(&o), "{} at {what}: {o:?}", op.name);
            assert_eq!(writes(&site), 0, "{} at {what}", op.name);
        }
    }
}

/// What a failing answer of the write answers.
pub(super) fn write_failures(reads_answer: bool) -> Vec<Failure> {
    let mut out: Vec<Failure> = vec![
        ("401", status(401, "{}"), |o| *o == Outcome::SignedOut),
        (
            "403 permission",
            status(
                403,
                r#"{"message":"Resource not accessible by integration"}"#,
            ),
            |o| *o == Outcome::Forbidden,
        ),
        (
            "403 rate limit",
            with_headers(403, "{}", &spent_headers()),
            |o| {
                matches!(
                    o,
                    Outcome::Spent {
                        pool: Pool::Calls,
                        ..
                    }
                )
            },
        ),
        (
            "403 secondary limit",
            with_headers(403, SECONDARY, &[("retry-after", "60".to_owned())]),
            |o| {
                matches!(
                    o,
                    Outcome::Spent {
                        pool: Pool::Writes,
                        ..
                    }
                )
            },
        ),
        ("429", status(429, ""), |o| {
            matches!(
                o,
                Outcome::Spent {
                    pool: Pool::Calls,
                    ..
                }
            )
        }),
        ("410", status(410, "{}"), |o| *o == Outcome::NotFound),
        (
            "422",
            status(422, r#"{"message":"Validation Failed"}"#),
            |o| *o == Outcome::Refused(Refusal::Invalid),
        ),
        ("500", status(500, ""), |o| *o == server_maybe()),
        ("502", status(502, ""), |o| *o == server_maybe()),
        ("time limit", fault(Fault::Late), |o| {
            *o == timeout(Sent::Maybe)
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
    ];
    if reads_answer {
        out.push((
            "malformed JSON after a 2xx",
            status(201, "{not json"),
            |o| *o == Outcome::Unread(Unread::Malformed),
        ));
        out.push(("a comment of another issue", made(5, 8), |o| {
            *o == Outcome::Unread(Unread::Inconsistent)
        }));
    }
    out
}

#[test]
fn every_failure_of_the_write_is_named_with_its_sent_and_is_sent_once() {
    for op in ops() {
        let mut failures = write_failures(op.reads_answer);
        // A 404 that does not say the label is not there is not found,
        // for `unmark` too.
        failures.push(("404", status(404, "{}"), |o| *o == Outcome::NotFound));
        for (what, answer, want) in failures {
            let (method, path, body) = op.write.clone();
            let (site, player) = played(vec![(op.before)(), rest(method, path, body, answer)]);
            let got = (op.run)(&mut writer(&site));
            all_played(&player);
            let o = got.expect_err(op.name);
            assert!(want(&o), "{} at {what}: {o:?}", op.name);
            assert!(
                writes(&site) <= 1,
                "{} at {what}: sent {} times",
                op.name,
                writes(&site)
            );
        }
    }
}

#[test]
fn a_write_the_site_holds_spent_is_not_sent() {
    // The first write's secondary limit holds the holder's writes, so the
    // second is answered with no request; the recording holds no second
    // write, and the player would answer a miss.
    let label = mark_name(&approve());
    let (site, player) = played(vec![
        labels_step(7, open(7)),
        rest(
            "POST",
            format!("{}/labels", issue_path(7)),
            Some(json!({ "labels": [label] }).to_string()),
            with_headers(403, SECONDARY, &[("retry-after", "60".to_owned())]),
        ),
        labels_step(7, open(7)),
    ]);
    let mut h = writer(&site);
    let first = h.mark(&key(7), &approve());
    let second = h.mark(&key(7), &approve());
    all_played(&player);
    assert!(matches!(
        first,
        Err(Outcome::Spent {
            pool: Pool::Writes,
            ..
        })
    ));
    assert!(matches!(
        second,
        Err(Outcome::Spent {
            pool: Pool::Writes,
            ..
        })
    ));
    assert_eq!(writes(&site), 1);
}

#[test]
fn past_the_deadline_no_write_and_no_read_is_sent() {
    for op in ops() {
        let (site, player) = played(vec![]);
        let h = site
            .port(
                &Actor::Ours(Scope::Full),
                C,
                PortName::Tickets,
                true,
                Instant::now(),
            )
            .unwrap();
        let got = (op.run)(&mut Items::new(h));
        all_played(&player);
        assert_eq!(got, Err(timeout(Sent::No)), "{}", op.name);
    }
}

#[test]
fn a_pull_requests_number_is_not_found_with_no_write() {
    let (site, player) = played(vec![
        there_step(9, ok(one(pull(9)))),
        labels_step(9, ok(one(pull(9)))),
    ]);
    let mut h = writer(&site);
    assert_eq!(h.note(&key(9), "x", &[]), Err(Outcome::NotFound));
    assert_eq!(h.mark(&key(9), &approve()), Err(Outcome::NotFound));
    all_played(&player);
}

#[test]
fn a_ticket_of_another_tracker_is_not_found_with_no_request() {
    let other = TicketKey::Key(tehas_ports::KeyText::new("ABC-1").unwrap());
    let (site, player) = played(vec![]);
    let mut h = writer(&site);
    assert_eq!(h.note(&other, "x", &[]), Err(Outcome::NotFound));
    assert_eq!(
        TicketWrites::close(&mut h, &other, &CloseReason::Done),
        Err(Outcome::NotFound)
    );
    all_played(&player);
}

#[test]
fn more_labels_than_a_page_is_cut_with_no_write() {
    let mut i = Issue::new(7);
    i.labels = (0..100)
        .map(|n| (format!("L{n}"), format!("l{n}")))
        .collect();
    let json = i
        .json()
        .replace(r#""totalCount":100"#, r#""totalCount":101"#);
    let (site, player) = played(vec![labels_step(7, ok(one(json)))]);
    let got = writer(&site).unmark(&key(7), &approve());
    all_played(&player);
    assert_eq!(got, Err(Outcome::Unread(Unread::Cut)));
}

// Who may write.

#[test]
fn a_reader_a_planner_and_a_files_token_write_nothing() {
    for scope in [Scope::Read, Scope::Session, Scope::Files] {
        let (site, player) = played(vec![]);
        let mut h = writer_as(&site, &Actor::Ours(scope)).expect("a handle");
        for op in ops() {
            assert_eq!(
                (op.run)(&mut h),
                Err(Outcome::Forbidden),
                "{scope:?} {}",
                op.name
            );
        }
        all_played(&player);
    }
}

#[test]
fn an_anonymous_caller_gets_no_write_handle() {
    let (site, player) = played(vec![]);
    assert!(matches!(
        writer_as(&site, &Actor::Anonymous),
        Err(Outcome::Forbidden)
    ));
    all_played(&player);
}

#[test]
fn a_cycle_writes_a_note_with_text_alone_and_nothing_of_the_factorys() {
    for scope in [Scope::Cycle, Scope::CycleMerge] {
        let (site, player) = played_as(
            vec![
                there_step(7, open(7)),
                rest(
                    "POST",
                    format!("{}/comments", issue_path(7)),
                    comment_body("Hello."),
                    made(3, 7),
                ),
                rest(
                    "POST",
                    format!("{REPO_PATH}/issues"),
                    Some(json!({ "title": "t", "body": "x" }).to_string()),
                    status(
                        201,
                        &json!({ "number": 12, "html_url": format!("{WEB}/issues/12"), "title": "t", "labels": [] })
                            .to_string(),
                    ),
                ),
            ],
            &[scope],
        );
        let mut h = writer_as(&site, &Actor::Ours(scope)).unwrap();
        h.note(&key(7), "Hello.", &[])
            .expect("a note with text alone");
        let forbidden = Err(Outcome::Forbidden);
        assert_eq!(
            h.note(&key(7), "Hello.", &[the_millwright(7)]).map(|_| ()),
            forbidden
        );
        assert_eq!(h.mark(&key(7), &approve()), forbidden);
        assert_eq!(h.unmark(&key(7), &approve()), forbidden);
        assert_eq!(
            TicketWrites::close(&mut h, &key(7), &CloseReason::Done),
            forbidden
        );
        assert_eq!(BlueprintWrites::close(&mut h, no(7), true), forbidden);
        let mut marked = NewTicket {
            title: "t".to_owned(),
            text: tehas_ports::Body::Text("x".to_owned()),
            markers: Vec::new(),
            marks: vec![approve()],
            kind: None,
            priority: Priority::Normal,
            target: None,
            parent: None,
        };
        assert_eq!(h.file(&marked).map(|_| ()), forbidden);
        marked.marks.clear();
        let filed = h.file(&marked).expect("a filing with text alone");
        assert_eq!(filed.id, key(12));
        all_played(&player);
    }
}

#[test]
fn a_signed_out_person_gets_no_write_handle() {
    let (site, player) = played(vec![]);
    assert!(matches!(
        writer_as(&site, &Actor::Person(PersonKey::new("nobody"))),
        Err(Outcome::SignedOut)
    ));
    all_played(&player);
}

// apply.

#[test]
fn apply_runs_note_unmarks_marks_and_close_in_order() {
    let running = Mark::State(tehas_ports::State::Running);
    let run_label = mark_name(&running);
    let approve_label = mark_name(&approve());
    let press = Press {
        note: Some("Done here.".to_owned()),
        markers: Vec::new(),
        unmark: vec![running.clone()],
        mark: vec![approve()],
        close: Some(CloseReason::Done),
    };
    let (site, player) = played(vec![
        there_step(7, open(7)),
        rest(
            "POST",
            format!("{}/comments", issue_path(7)),
            comment_body("Done here."),
            made(11, 7),
        ),
        labels_step(7, open_with(7, std::slice::from_ref(&run_label))),
        rest(
            "DELETE",
            format!("{}/labels/{}", issue_path(7), crate::encoded(&run_label)),
            None,
            status(200, "[]"),
        ),
        labels_step(7, open(7)),
        rest(
            "POST",
            format!("{}/labels", issue_path(7)),
            Some(json!({ "labels": [approve_label] }).to_string()),
            labels_answer(&[mark_name(&approve())]),
        ),
        state_step(7, open(7)),
        rest(
            "PATCH",
            issue_path(7),
            close_body("completed"),
            state_answer("closed"),
        ),
    ]);
    let (applied, posted) = writer(&site).apply(&key(7), &press);
    all_played(&player);
    assert_eq!(
        applied.done,
        vec![
            StepPart::Note,
            StepPart::Unmark(running),
            StepPart::Mark(approve()),
            StepPart::Close
        ]
    );
    assert_eq!(applied.stopped, None);
    assert_eq!(posted.map(|p| p.id), Some(CommentId::new("11")));
}

#[test]
fn apply_stops_at_the_first_part_that_fails_and_names_how_far_it_got() {
    let approve_label = mark_name(&approve());
    let press = Press {
        note: Some("Hold on.".to_owned()),
        markers: Vec::new(),
        unmark: Vec::new(),
        mark: vec![approve(), project_mark("area-docs")],
        close: Some(CloseReason::Done),
    };
    let (site, player) = played(vec![
        there_step(7, open(7)),
        rest(
            "POST",
            format!("{}/comments", issue_path(7)),
            comment_body("Hold on."),
            made(12, 7),
        ),
        labels_step(7, open(7)),
        rest(
            "POST",
            format!("{}/labels", issue_path(7)),
            Some(json!({ "labels": [approve_label] }).to_string()),
            fault(Fault::Late),
        ),
    ]);
    let (applied, posted) = writer(&site).apply(&key(7), &press);
    all_played(&player);
    assert_eq!(applied.done, vec![StepPart::Note]);
    assert_eq!(
        applied.stopped,
        Some((StepPart::Mark(approve()), timeout(Sent::Maybe)))
    );
    assert!(posted.is_some(), "the note's answer comes back");
}

#[test]
fn apply_whose_note_may_have_landed_stops_there_with_no_answer() {
    let press = Press {
        note: Some("Hold on.".to_owned()),
        mark: vec![approve()],
        ..Press::default()
    };
    let (site, player) = played(vec![
        there_step(7, open(7)),
        rest(
            "POST",
            format!("{}/comments", issue_path(7)),
            comment_body("Hold on."),
            fault(Fault::Late),
        ),
    ]);
    let (applied, posted) = writer(&site).apply(&key(7), &press);
    all_played(&player);
    assert!(applied.done.is_empty());
    assert_eq!(
        applied.stopped,
        Some((StepPart::Note, timeout(Sent::Maybe)))
    );
    assert!(posted.is_none());
    assert_eq!(writes(&site), 1);
}

#[test]
fn apply_with_markers_and_no_text_writes_the_note() {
    let marker = the_millwright(7);
    let line = super::super::words::marker_text(&marker);
    let press = Press {
        markers: vec![marker],
        ..Press::default()
    };
    let (site, player) = played(vec![
        there_step(7, open(7)),
        rest(
            "POST",
            format!("{}/comments", issue_path(7)),
            comment_body(&line),
            made(13, 7),
        ),
    ]);
    let (applied, _) = writer(&site).apply(&key(7), &press);
    all_played(&player);
    assert_eq!(applied.done, vec![StepPart::Note]);
}

#[test]
fn apply_of_nothing_sends_nothing() {
    let (site, player) = played(vec![]);
    let (applied, posted) = writer(&site).apply(&key(7), &Press::default());
    all_played(&player);
    assert!(applied.done.is_empty() && applied.stopped.is_none() && posted.is_none());
}

#[test]
fn apply_whose_note_is_refused_sends_nothing() {
    let o = open_words();
    let press = Press {
        note: Some(format!(
            "{o}{} -->",
            marker_row_of(&MarkerKind::HoldCleared).unwrap().word
        )),
        mark: vec![approve()],
        ..Press::default()
    };
    let (site, player) = played(vec![]);
    let (applied, _) = writer(&site).apply(&key(7), &press);
    all_played(&player);
    assert_eq!(
        applied.stopped,
        Some((StepPart::Note, Outcome::Refused(Refusal::Invalid)))
    );
}

// Not built: the actor's check, then Unsupported, with no request.

#[test]
fn what_is_not_built_is_unsupported_with_no_request() {
    let (site, player) = played(vec![]);
    let mut h = writer(&site);
    let unsupported = Err(Outcome::Refused(Refusal::Unsupported));
    assert_eq!(h.set_priority(&key(7), Priority::Normal), unsupported);
    assert_eq!(
        h.assign(&key(7), &tehas_ports::AccountId::new("1")),
        unsupported
    );
    let new = tehas_ports::NewBlueprint {
        title: "t".to_owned(),
        body: tehas_ports::Body::Text("b".to_owned()),
        markers: Vec::new(),
    };
    assert_eq!(h.open(&new).map(|_| ()), unsupported);
    all_played(&player);
}

// Marker safety: a caller's text never carries a marker it did not pass
// typed. Each refusal sends nothing.

/// Texts that hold a marker of ours, or words a reader takes for one, in
/// every place a reader of 1.0 or 1.x finds one.
fn foreign_texts() -> Vec<String> {
    let o = open_words();
    let cleared = marker_row_of(&MarkerKind::HoldCleared).unwrap();
    let blocked = marker_row_of(&MarkerKind::Blocked).unwrap();
    let last = marker_row_of(&MarkerKind::LastAttempt).unwrap();
    let close = last.close.unwrap();
    let wrapped = cleared.open.to_owned();
    vec![
        wrapped.clone(),
        format!("Before.\n\n{wrapped}"),
        format!("> {wrapped}"),
        format!("> quoted\nlazily {wrapped}"),
        format!("```\n{wrapped}\n```"),
        format!("~~~\n{wrapped}\n~~~"),
        format!("    {wrapped}"),
        format!("We wrote `{wrapped}` once."),
        format!("We wrote ``{wrapped}`` once."),
        // A block's close words alone end 1.x's block early.
        close.to_owned(),
        format!("note\n{close}"),
        // A block's open words.
        last.open.replace("{base}", &"a".repeat(64)),
        // Bare words of a row, in code too, as 1.0's blocked reader finds them.
        format!("{} by=12", blocked.word),
        format!("`{} by=12`", blocked.word),
        format!("```\n{} by=12\n```", blocked.word),
        // In another case, and with no space after the opening.
        wrapped.to_ascii_uppercase(),
        wrapped.replace("<!-- ", "<!--"),
        wrapped.replace("<!-- ", "<!--\n"),
        // Industry's own 1.0 markers, in a quote and in code too.
        format!("{o}{HOLD} by=alice -->\nHeld by alice: x"),
        format!("> {o}{HOLD} by=alice -->"),
        format!("`{o}{OM_WORD} {OM_FINGERPRINT}=0123456789abcdef -->`"),
        format!(
            "```\n{o}{} {ASKED_FIELD}=no-park -->\n```",
            marker_row_of(&MarkerKind::Millwright).unwrap().word
        ),
        format!("{o}{} -->", OM.to_ascii_uppercase()),
    ]
}

#[test]
fn a_text_holding_a_marker_in_any_form_is_refused_and_nothing_is_sent() {
    for text in foreign_texts() {
        let (site, player) = played(vec![]);
        let mut h = writer(&site);
        assert_eq!(
            h.note(&key(7), &text, &[]).map(|_| ()),
            Err(Outcome::Refused(Refusal::Invalid)),
            "note {text:?}"
        );
        assert_eq!(
            h.comment(no(7), &text, &[the_millwright(7)]).map(|_| ()),
            Err(Outcome::Refused(Refusal::Invalid)),
            "comment {text:?}"
        );
        all_played(&player);
    }
}

#[test]
fn another_projects_comment_line_is_no_marker_of_ours_and_passes() {
    let line = format!("<!-- {}:handoff issue=7 cap=budget -->", "pi-rukas");
    let text = format!("{line}\nHanded over.");
    let marker = the_millwright(7);
    let sent = format!("{}\n{text}", super::super::words::marker_text(&marker));
    let (site, player) = played(vec![
        there_step(7, open(7)),
        rest(
            "POST",
            format!("{}/comments", issue_path(7)),
            comment_body(&sent),
            made(14, 7),
        ),
    ]);
    writer(&site)
        .note(&key(7), &text, &[marker])
        .expect("another project's line passes");
    all_played(&player);
}

#[test]
fn a_marker_that_would_not_read_back_is_refused_and_nothing_is_sent() {
    let mut last = LastAttemptMarker::new(Sha256::new("c".repeat(64)).unwrap());
    last.note = format!(
        "learned\n{}",
        marker_row_of(&MarkerKind::HoldCleared).unwrap().open
    );
    let held = |fields: &[(&str, &str)]| Marker::Project {
        name: MarkName::new(HOLD).unwrap(),
        key: None,
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    };
    let cases: Vec<(&str, String, Vec<Marker>, Outcome)> = vec![
        (
            "a last attempt's note with a marker",
            "x".to_owned(),
            vec![Marker::LastAttempt(last)],
            Outcome::Refused(Refusal::Invalid),
        ),
        (
            "a hold field with the comment's close",
            "x".to_owned(),
            vec![held(&[("by", "a-->b")])],
            Outcome::Refused(Refusal::Invalid),
        ),
        (
            "a hold field with white space",
            "x".to_owned(),
            vec![held(&[("by", "a b")])],
            Outcome::Refused(Refusal::Invalid),
        ),
        (
            "a hold with a key the reader does not give it",
            "x".to_owned(),
            vec![Marker::Project {
                name: MarkName::new(HOLD).unwrap(),
                key: Some(MarkerKey::new("by=alice").unwrap()),
                fields: vec![("by".to_owned(), "alice".to_owned())],
            }],
            Outcome::Refused(Refusal::Invalid),
        ),
        (
            "an unreadable marker",
            "x".to_owned(),
            vec![Marker::Unreadable {
                kind: MarkerKind::Park,
            }],
            Outcome::Refused(Refusal::Invalid),
        ),
        (
            "another item's marker",
            "x".to_owned(),
            vec![the_millwright(8)],
            Outcome::Refused(Refusal::Invalid),
        ),
        (
            "a text with white space at its end beside a marker",
            "x\n\n".to_owned(),
            vec![the_millwright(7)],
            Outcome::Refused(Refusal::Invalid),
        ),
        (
            "a fence the text leaves open",
            "```\nopen".to_owned(),
            vec![Marker::HoldCleared],
            Outcome::Refused(Refusal::Invalid),
        ),
        (
            "two markers that would each be the first line",
            "x".to_owned(),
            vec![the_millwright(7), held(&[("by", "alice")])],
            Outcome::Refused(Refusal::Unsupported),
        ),
        (
            "a project marker 1.0 wrote no form of",
            "x".to_owned(),
            vec![Marker::Project {
                name: MarkName::new("other:thing").unwrap(),
                key: None,
                fields: Vec::new(),
            }],
            Outcome::Refused(Refusal::Unsupported),
        ),
        (
            "an empty comment",
            String::new(),
            Vec::new(),
            Outcome::Refused(Refusal::Invalid),
        ),
    ];
    for (what, text, markers, want) in cases {
        let (site, player) = played(vec![]);
        let got = writer(&site).note(&key(7), &text, &markers).map(|_| ());
        all_played(&player);
        assert_eq!(got, Err(want), "{what}");
    }
}

#[test]
fn industrys_own_markers_are_written_in_their_one_zero_forms_and_sent() {
    let asked = Marker::Project {
        name: MarkName::new(ASKED).unwrap(),
        key: Some(MarkerKey::new(format!("{ASKED_FIELD}=no-park")).unwrap()),
        fields: vec![(ASKED_FIELD.to_owned(), "no-park".to_owned())],
    };
    let word = marker_row_of(&MarkerKind::Millwright).unwrap().word;
    let text = "Which way?";
    // millwright/src/comment.rs lines 108 to 111: the text, then the line.
    let sent = format!("{text}\n<!-- {word} {ASKED_FIELD}=no-park -->");
    let (site, player) = played(vec![
        there_step(7, open(7)),
        rest(
            "POST",
            format!("{}/comments", issue_path(7)),
            comment_body(&sent),
            made(15, 7),
        ),
    ]);
    writer(&site)
        .note(&key(7), text, &[asked])
        .expect("the question");
    all_played(&player);
}

// After the first read: a 404 that is not the label's, a write GitHub
// accepted and did not apply, a cycle's unbuilt write with markers, a
// close of an issue with many labels, and whose credential a write sends.

#[test]
fn an_unmark_404_that_is_not_the_labels_is_not_found_in_one_request() {
    let label = mark_name(&approve());
    for body in [
        r#"{"message":"Not Found"}"#,
        r#"{"message":"This issue was moved"}"#,
        "",
    ] {
        let (site, player) = played(vec![
            labels_step(7, open_with(7, std::slice::from_ref(&label))),
            rest(
                "DELETE",
                format!("{}/labels/{}", issue_path(7), crate::encoded(&label)),
                None,
                status(404, body),
            ),
        ]);
        let got = writer(&site).unmark(&key(7), &approve());
        all_played(&player);
        assert_eq!(got, Err(Outcome::NotFound), "{body:?}");
        assert_eq!(writes(&site), 1);
    }
}

#[test]
fn a_write_github_accepts_and_does_not_apply_is_forbidden() {
    let label = mark_name(&approve());
    let mark_path = format!("{}/labels", issue_path(7));
    let mark_body = Some(json!({ "labels": [label] }).to_string());
    let del_path = format!("{}/labels/{}", issue_path(7), crate::encoded(&label));
    type Run = fn(&mut Items) -> Result<(), Outcome>;
    let cases: Vec<(&str, Vec<Step>, Run)> = vec![
        (
            "a mark the answer does not hold",
            vec![
                labels_step(7, open(7)),
                rest(
                    "POST",
                    mark_path.clone(),
                    mark_body.clone(),
                    labels_answer(&[]),
                ),
            ],
            |h| h.mark(&key(7), &approve()),
        ),
        (
            "an unmark the answer still holds",
            vec![
                labels_step(7, open_with(7, std::slice::from_ref(&label))),
                rest(
                    "DELETE",
                    del_path.clone(),
                    None,
                    labels_answer(std::slice::from_ref(&label)),
                ),
            ],
            |h| h.unmark(&key(7), &approve()),
        ),
        (
            "a close the answer says is open",
            vec![
                state_step(7, open(7)),
                rest(
                    "PATCH",
                    issue_path(7),
                    close_body("completed"),
                    state_answer("open"),
                ),
            ],
            |h| TicketWrites::close(h, &key(7), &CloseReason::Done),
        ),
        (
            "a reopen the answer says is closed",
            vec![
                state_step(7, closed(7)),
                rest(
                    "PATCH",
                    issue_path(7),
                    Some(json!({ "state": "open" }).to_string()),
                    state_answer("closed"),
                ),
            ],
            |h| h.reopen(&key(7)),
        ),
    ];
    for (what, steps, run) in cases {
        let (site, player) = played(steps);
        let got = run(&mut writer(&site));
        all_played(&player);
        assert_eq!(got, Err(Outcome::Forbidden), "{what}");
    }
}

#[test]
fn a_2xx_to_a_label_or_state_write_that_does_not_read_is_malformed() {
    let label = mark_name(&approve());
    let (site, player) = played(vec![
        labels_step(7, open(7)),
        rest(
            "POST",
            format!("{}/labels", issue_path(7)),
            Some(json!({ "labels": [label] }).to_string()),
            status(200, "{not json"),
        ),
        state_step(7, open(7)),
        rest(
            "PATCH",
            issue_path(7),
            close_body("completed"),
            status(200, "{}"),
        ),
    ]);
    let mut h = writer(&site);
    assert_eq!(
        h.mark(&key(7), &approve()),
        Err(Outcome::Unread(Unread::Malformed))
    );
    assert_eq!(
        TicketWrites::close(&mut h, &key(7), &CloseReason::Done),
        Err(Outcome::Unread(Unread::Malformed))
    );
    all_played(&player);
}

#[test]
fn a_cycles_write_with_markers_or_of_the_factorys_is_forbidden_with_no_request() {
    let (site, player) = played_as(vec![], &[Scope::Cycle]);
    let mut h = writer_as(&site, &Actor::Ours(Scope::Cycle)).unwrap();
    let since = tehas_ports::Revision::new("r");
    let mut marked = tehas_ports::MarkerEdit::default();
    marked.set.push(Marker::HoldCleared);
    let bare = tehas_ports::MarkerEdit::default();
    let forbidden = Err(Outcome::Forbidden);
    let unsupported = Err(Outcome::Refused(Refusal::Unsupported));
    assert_eq!(
        TicketWrites::edit(&mut h, &key(7), None, Some("x"), &marked, &since).map(|_| ()),
        forbidden
    );
    assert_eq!(
        BlueprintWrites::edit(&mut h, no(7), None, Some("x"), &marked, &since).map(|_| ()),
        forbidden
    );
    let mut new = tehas_ports::NewBlueprint {
        title: "t".to_owned(),
        body: tehas_ports::Body::Text("b".to_owned()),
        markers: vec![Marker::HoldCleared],
    };
    assert_eq!(h.open(&new).map(|_| ()), forbidden);
    new.markers.clear();
    assert_eq!(h.open(&new).map(|_| ()), unsupported);
    // A comment's edit is no cycle's write, with markers or without.
    assert_eq!(
        h.edit_comment(&CommentId::new("1"), "x", &marked, &since)
            .map(|_| ()),
        forbidden
    );
    assert_eq!(
        h.edit_comment(&CommentId::new("1"), "x", &bare, &since)
            .map(|_| ()),
        forbidden
    );
    // Nor are the factory's own writes of slice 8b.
    assert_eq!(h.prepare().map_err(|u| u.why), forbidden);
    assert_eq!(h.set_kind(&key(7), None), forbidden);
    let on = tehas_ports::Item::Ticket(key(3));
    assert_eq!(h.wait_on(&key(7), &on), forbidden);
    assert_eq!(h.stop_waiting(&key(7), &on), forbidden);
    assert_eq!(h.add_part(&key(7), &key(8)), forbidden);
    assert_eq!(h.remove_part(&key(7), &key(8)), forbidden);
    assert_eq!(h.new_target("v2", None).map(|_| ()), forbidden);
    assert_eq!(
        h.edit_target(
            &tehas_ports::TargetId::new("3"),
            &tehas_ports::TargetEdit::Close
        ),
        forbidden
    );
    all_played(&player);
}

#[test]
fn a_close_and_a_reopen_read_no_labels_so_many_labels_do_not_stop_them() {
    let mut i = Issue::new(7);
    i.labels = (0..101)
        .map(|n| (format!("L{n}"), format!("l{n}")))
        .collect();
    let many = ok(one(i.json()));
    let (site, player) = played(vec![
        state_step(7, many),
        rest(
            "PATCH",
            issue_path(7),
            close_body("completed"),
            state_answer("closed"),
        ),
    ]);
    TicketWrites::close(&mut writer(&site), &key(7), &CloseReason::Done).expect("closed");
    all_played(&player);
}

/// Each actor's write goes out with its own credential, in the
/// authorization header alone: a person's, a given token's and the
/// operator's are theirs, never the factory's, and the factory's is the
/// token minted for it. No credential is in a path or query (rule 5).
#[tokio::test]
async fn each_actors_writes_carry_their_own_credential_in_the_header_alone() {
    let r = super::rig(|o| o.operator = Some(Secret::new("gho_theoperators")));
    r.keyring.person(
        PersonKey::new("pressing"),
        "a-person",
        Secret::new("gho_thepersonsown"),
    );
    r.keyring.give(
        PersonKey::new("handed"),
        Token::new(Secret::new("ghs_handedin"), At::new(net::now() + 3600)),
        Scope::Agent,
    );
    let site = Arc::clone(&r.site);
    let sent = tokio::task::spawn_blocking(move || {
        let _pass = super::super::wire::InPass::enter();
        let path = format!("{}/comments", issue_path(7));
        for by in [
            Actor::Person(PersonKey::new("pressing")),
            Actor::Given(PersonKey::new("handed")),
            Actor::Operator,
            Actor::Ours(Scope::Full),
        ] {
            let mut h = writer_as(&site, &by).expect("a write handle");
            let body = json!({ "body": "x" });
            let _ = h.send_write(crate::Method::POST, path.clone(), Some(&body));
        }
    })
    .await;
    assert!(sent.is_ok());
    let calls = r.fake.calls();
    let auth: Vec<&str> = calls
        .iter()
        .filter(|c| c.1.ends_with("/issues/7/comments"))
        .map(|c| c.2.as_str())
        .collect();
    let ours = format!("Bearer {}", crate::fake::TOKEN);
    assert_eq!(
        auth,
        [
            "Bearer gho_thepersonsown",
            "Bearer ghs_handedin",
            "Bearer gho_theoperators",
            ours.as_str(),
        ]
    );
    assert_eq!(r.fake.mints(), 1, "the factory's token alone is minted");
    for (method, path, auth, _) in &calls {
        assert!(auth.starts_with("Bearer "), "{method} {path}: {auth:?}");
        for secret in [
            crate::fake::TOKEN,
            "gho_thepersonsown",
            "ghs_handedin",
            "gho_theoperators",
            "eyJ",
            "Bearer",
        ] {
            assert!(!path.contains(secret), "{secret} in {method} {path}");
        }
    }
}

/// A person's token GitHub no longer takes, met on any port, is dropped
/// at once (slice 17): the handle that met it answers `SignedOut`, and the
/// next handle made for that person answers it too, with no request.
#[test]
fn a_persons_refused_token_is_dropped_and_the_next_handle_sends_nothing() {
    use tehas_ports::Keyring as _;
    let person = PersonKey::new("workshop:jules");
    let (site, player) = played(vec![there_step(
        7,
        super::reads::answer(401, r#"{"message":"Bad credentials"}"#),
    )]);
    site.shared()
        .keyring
        .person(person.clone(), "jules", Secret::new("gho_jules"));
    let by = Actor::Person(person.clone());
    let got = writer_as(&site, &by)
        .expect("a handle while the token is held")
        .note(&key(7), "words", &[]);
    assert_eq!(got.map(|p| p.id), Err(Outcome::SignedOut));
    assert!(site.shared().keyring.secret(&person).is_none());
    assert_eq!(writer_as(&site, &by).err(), Some(Outcome::SignedOut));
    all_played(&player);
}

/// Only the token that met the 401 is dropped: one a sign-in held under
/// the same key since the handle was made stays.
#[test]
fn a_401_on_an_old_token_keeps_the_token_signed_in_since() {
    use tehas_ports::Keyring as _;
    let person = PersonKey::new("workshop:jules");
    let (site, player) = played(vec![there_step(
        7,
        super::reads::answer(401, r#"{"message":"Bad credentials"}"#),
    )]);
    let ring = &site.shared().keyring;
    ring.person(person.clone(), "jules", Secret::new("gho_old"));
    let mut h = writer_as(&site, &Actor::Person(person.clone())).expect("a handle");
    ring.person(person.clone(), "jules", Secret::new("gho_new"));
    assert_eq!(
        h.note(&key(7), "words", &[]).map(|p| p.id),
        Err(Outcome::SignedOut)
    );
    assert_eq!(
        ring.secret(&person).map(|s| s.expose().to_owned()),
        Some("gho_new".into())
    );
    all_played(&player);
}

/// A person held in `People` whose first write GitHub answers 401: a new
/// session with that old token sends nothing, and one with a new token
/// sends (slice 17).
#[test]
fn a_refused_token_held_again_sends_nothing_and_a_new_one_sends() {
    let person = PersonKey::new("workshop:jules");
    let (site, player) = played(vec![
        there_step(
            7,
            super::reads::answer(401, r#"{"message":"Bad credentials"}"#),
        ),
        there_step(7, open(7)),
        rest(
            "POST",
            format!("{}/comments", issue_path(7)),
            comment_body("words"),
            made(902, 7),
        ),
    ]);
    let people = super::super::site::People::of(Arc::clone(&site.shared().keyring));
    let by = Actor::Person(person.clone());
    people.hold(&person, "jules", "gho_old");
    let first = writer_as(&site, &by)
        .expect("a handle")
        .note(&key(7), "words", &[]);
    assert_eq!(first.map(|p| p.id), Err(Outcome::SignedOut));
    // A new session that still holds the old token.
    people.hold(&person, "jules", "gho_old");
    assert_eq!(writer_as(&site, &by).err(), Some(Outcome::SignedOut));
    // A sign-in with a new token.
    people.hold(&person, "jules", "gho_new");
    let posted = writer_as(&site, &by)
        .expect("a handle")
        .note(&key(7), "words", &[])
        .expect("the note");
    assert_eq!(posted.id, CommentId::new("902"));
    all_played(&player);
}
