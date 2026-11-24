//! The cases the first read of slice 5 found: batch errors mapped to their
//! keys, mentions paged, attachments of the marker-free text and of one
//! path segment, a list or a snapshot read again once when it moved, an
//! unknown close reason failing closed, and marks bounded on the marks.

use std::num::NonZeroU64;

use tehas_ports::laws;
use tehas_ports::{
    ALL_MAX, BlueprintNo, Bound, Depth, Filter, LastAttemptMarker, Marker, Outcome, Sha256,
    TicketKey, Tickets, Unread,
};

use super::super::blueprints::{Take, attachments_of, blueprint_question, body_question};
use super::super::marker_text::typed;
use super::super::replay::Step;
use super::super::tickets::{
    MARKS, list_question, mentions_question, narrow, recent_question, several_question,
    ticket_question,
};
use super::issues::*;

fn key(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

const INCONSISTENT: Outcome = Outcome::Unread(Unread::Inconsistent);

#[test]
fn a_null_no_error_names_is_malformed_and_one_named_not_found() {
    // Probe A: only key 8's NOT_FOUND is named; key 7's null is unexplained.
    let answer = r#"{"data":{"repository":{"k0":null,"k1":null}},"errors":[{"type":"NOT_FOUND","path":["repository","k1"],"message":"no"}]}"#;
    let (site, player) = played(vec![step(
        body(&several_question(2, false), &numbers(&[7, 8])),
        ok(answer.to_owned()),
    )]);
    let got = Tickets::several(&mut items(&site), &[key(7), key(8)]);
    all_played(&player);
    assert_eq!(
        got[0].1.clone().map(|_| ()),
        Err(Outcome::Unread(Unread::Malformed))
    );
    assert_eq!(got[1].1.clone().map(|_| ()), Err(Outcome::NotFound));
}

#[test]
fn a_batch_with_any_other_error_takes_its_outcome_not_not_found() {
    // Probe B: a NOT_FOUND first, then a FORBIDDEN: the batch is Forbidden.
    let answer = r#"{"data":{"repository":{"k0":null,"k1":null}},"errors":[{"type":"NOT_FOUND","path":["repository","k1"],"message":"no"},{"type":"FORBIDDEN","path":["repository","k0"],"message":"no"}]}"#;
    let (site, _) = played(vec![step(
        body(&several_question(2, false), &numbers(&[7, 8])),
        ok(answer.to_owned()),
    )]);
    let got = Tickets::several(&mut items(&site), &[key(7), key(8)]);
    for (_, answer) in got {
        assert_eq!(answer.map(|_| ()), Err(Outcome::Forbidden));
    }
}

/// A page of issue 7's mentions past the first.
fn mentions_page(from: u64, count: u64, next: Option<&str>) -> String {
    let nodes: Vec<String> = (from..from + count)
        .map(|n| {
            format!(
                r#"{{"__typename":"CrossReferencedEvent","source":{}}}"#,
                pull(n)
            )
        })
        .collect();
    one(format!(
        r#"{{"__typename":"Issue","number":7,"repository":{{"nameWithOwner":"{}"}},"mentions":{{"pageInfo":{},"nodes":[{}]}}}}"#,
        super::REPO,
        info(next, None),
        nodes.join(",")
    ))
}

fn mentions_step(cursor: &str, answer: String) -> Step {
    step(
        body(&mentions_question(), &vars(Some(7), Some(Some(cursor)))),
        ok(answer),
    )
}

#[test]
fn mentions_past_one_page_are_paged_on() {
    let mut i = Issue::new(7);
    i.mentions = (1000..1100).collect();
    i.mentions_next = Some("m1");
    let (site, player) = played(vec![
        step(
            body(&ticket_question(None), &vars(Some(7), None)),
            ok(one(i.json())),
        ),
        mentions_step("m1", mentions_page(2000, 1, None)),
    ]);
    let t = items(&site)
        .ticket(&key(7), Depth::Cut { notes: 0 }, None)
        .unwrap();
    all_played(&player);
    assert_eq!(t.mentioned_by.len(), 101);
}

#[test]
fn mentions_past_the_bound_are_cut() {
    let mut i = Issue::new(7);
    i.mentions = (1000..1100).collect();
    i.mentions_next = Some("m1");
    let mut steps = vec![step(
        body(&ticket_question(None), &vars(Some(7), None)),
        ok(one(i.json())),
    )];
    for p in 1..=10u64 {
        let next = format!("m{}", p + 1);
        steps.push(mentions_step(
            &format!("m{p}"),
            mentions_page(1000 + p * 100, 100, Some(&next)),
        ));
    }
    let (site, player) = played(steps);
    let t = items(&site).ticket(&key(7), Depth::Cut { notes: 0 }, None);
    assert_eq!(t.map(|_| ()), Err(Outcome::Unread(Unread::Cut)));
    all_played(&player);
}

#[test]
fn attachments_are_of_the_text_without_this_items_markers() {
    let mut last = LastAttemptMarker::new(Sha256::new("b".repeat(64)).unwrap());
    last.note = "see https://github.com/user-attachments/files/5/inside.log".to_owned();
    let block = typed(&Marker::LastAttempt(last)).unwrap();
    let mut i = Issue::new(7);
    i.body = format!("[a](https://github.com/user-attachments/files/9/a.txt)\n{block}");
    let no = BlueprintNo::new(7).unwrap();
    let (site, player) = played(vec![
        step(
            body(
                &blueprint_question(Take::All { bound: 1000 }),
                &vars(Some(7), None),
            ),
            ok(one(i.json())),
        ),
        step(
            body(&body_question(), &vars(Some(7), None)),
            ok(one(i.json())),
        ),
    ]);
    let mut h = items(&site);
    let law = laws::blueprints::attachments_in_a_text_are_the_blueprints(&mut h, no);
    assert_eq!(law, Ok(()));
    all_played(&player);
}

#[test]
fn an_attachment_name_is_one_path_segment() {
    for bad in [
        "https://github.com/user-attachments/files/1/../../x",
        "https://github.com/user-attachments/files/1/..",
        "https://github.com/user-attachments/files/1/.",
        "https://github.com/user-attachments/files/1/a%2Fb",
        "https://github.com/user-attachments/files/1/a%2fb",
        "https://github.com/user-attachments/files/1/",
        "https://github.com/user-attachments/files//x",
        "https://github.com/user-attachments/assets/..",
    ] {
        assert!(attachments_of(bad).is_empty(), "{bad}");
    }
    let good = attachments_of("https://github.com/user-attachments/files/1/run.log");
    assert_eq!(good[0].name.as_deref(), Some("run.log"));
}

fn issues_answer(issues: &[Issue], next: Option<&str>, total: usize) -> String {
    let nodes: Vec<String> = issues.iter().map(Issue::json).collect();
    data(format!(
        r#"{{"issues":{{"totalCount":{total},"pageInfo":{},"nodes":[{}]}}}}"#,
        info(next, None),
        nodes.join(",")
    ))
}

fn issues_step(question: &str, cursor: Option<&str>, answer: String) -> Step {
    step(body(question, &vars(None, Some(cursor))), ok(answer))
}

#[test]
fn a_list_that_moved_between_pages_is_read_again_once() {
    let q = list_question(&narrow(&Filter::default()).unwrap());
    let two = [Issue::new(1), Issue::new(2)];
    // Issue 2 went between the pages: the count moved.
    let moved = || {
        vec![
            issues_step(&q, None, issues_answer(&two, Some("c1"), 3)),
            issues_step(&q, Some("c1"), issues_answer(&[Issue::new(3)], None, 2)),
        ]
    };
    let (site, player) = played([moved(), moved()].concat());
    let got = items(&site).list(&Filter::default(), ALL_MAX);
    assert_eq!(got.map(|_| ()), Err(INCONSISTENT));
    all_played(&player);
    let mut steps = moved();
    steps.push(issues_step(&q, None, issues_answer(&two, Some("c1"), 3)));
    steps.push(issues_step(
        &q,
        Some("c1"),
        issues_answer(&[Issue::new(3)], None, 3),
    ));
    let (site, player) = played(steps);
    let got = items(&site).list(&Filter::default(), ALL_MAX).unwrap();
    all_played(&player);
    assert_eq!(got.items().len(), 3);
}

#[test]
fn a_list_that_shifted_an_issue_twice_is_inconsistent() {
    let q = list_question(&narrow(&Filter::default()).unwrap());
    let shifted = || {
        vec![
            issues_step(
                &q,
                None,
                issues_answer(&[Issue::new(1), Issue::new(2)], Some("c1"), 3),
            ),
            issues_step(&q, Some("c1"), issues_answer(&[Issue::new(2)], None, 3)),
        ]
    };
    let (site, _) = played([shifted(), shifted()].concat());
    let got = items(&site).list(&Filter::default(), ALL_MAX);
    assert_eq!(got.map(|_| ()), Err(INCONSISTENT));
}

#[test]
fn a_snapshot_whose_first_page_moved_is_read_again_once() {
    let q = recent_question(&narrow(&Filter::default()).unwrap());
    let (a, b, c) = (Issue::new(3), Issue::new(2), Issue::new(1));
    let mut moved_up = Issue::new(1);
    moved_up.updated = T2;
    let pages = |again: &Issue| {
        vec![
            issues_step(
                &q,
                None,
                issues_answer(std::slice::from_ref(&a), Some("c1"), 3),
            ),
            issues_step(
                &q,
                Some("c1"),
                issues_answer(std::slice::from_ref(&b), Some("c2"), 3),
            ),
            issues_step(
                &q,
                None,
                issues_answer(std::slice::from_ref(again), Some("c1"), 3),
            ),
        ]
    };
    // Issue 1 was updated while the pages were read: it leads the first
    // page read again, and the snapshot is read again once.
    let mut steps = pages(&moved_up);
    steps.extend(pages(&a));
    let (site, player) = played(steps);
    let got = items(&site)
        .recent(&Filter::default(), std::num::NonZeroU32::new(1).unwrap())
        .unwrap();
    all_played(&player);
    assert_eq!(got.items.len(), 1);
    assert!(got.more);
    let _ = c;
}

#[test]
fn a_close_reason_this_copy_does_not_know_fails_closed() {
    let mut i = Issue::new(7);
    i.state = "CLOSED";
    i.closed_at = Some(T2);
    let json = i
        .json()
        .replace(r#""stateReason":null"#, r#""stateReason":"SOMETHING_NEW""#);
    let (site, _) = played(vec![step(
        body(&ticket_question(None), &vars(Some(7), None)),
        ok(one(json)),
    )]);
    let t = items(&site).ticket(&key(7), Depth::Cut { notes: 0 }, None);
    assert_eq!(t.map(|_| ()), Err(Outcome::Unread(Unread::Malformed)));
}

fn labels_page(names: &[(&str, &str)], next: Option<&str>, total: usize) -> String {
    let nodes: Vec<String> = names
        .iter()
        .map(|(id, name)| serde_json::json!({ "id": id, "name": name }).to_string())
        .collect();
    data(format!(
        r#"{{"labels":{{"totalCount":{total},"pageInfo":{},"nodes":[{}]}}}}"#,
        info(next, None),
        nodes.join(",")
    ))
}

#[test]
fn marks_are_cut_on_the_marks_past_the_bound_not_the_labels() {
    // Three labels, one no mark: two marks fit a bound of two.
    let page = labels_page(&[("L1", "bug"), ("L2", "a#b"), ("L3", "docs")], None, 3);
    let (site, _) = played(vec![step(
        body(MARKS, &vars(None, Some(None))),
        ok(page.clone()),
    )]);
    let got = items(&site).marks(Bound::new(2).unwrap()).unwrap();
    assert_eq!(got.items().len(), 2);
    let (site, _) = played(vec![step(body(MARKS, &vars(None, Some(None))), ok(page))]);
    let got = items(&site).marks(Bound::new(1).unwrap());
    assert_eq!(got.map(|_| ()), Err(Outcome::Unread(Unread::Cut)));
}

#[test]
fn marks_are_cut_when_the_labels_outlast_the_ceiling() {
    let mut steps = Vec::new();
    for p in 0..10 {
        let cursor = (p > 0).then(|| format!("p{p}"));
        let next = format!("p{}", p + 1);
        steps.push(step(
            body(MARKS, &vars(None, Some(cursor.as_deref()))),
            ok(labels_page(&[("Lx", "a#b")], Some(&next), 11)),
        ));
    }
    let (site, player) = played(steps);
    let got = items(&site).marks(ALL_MAX);
    assert_eq!(got.map(|_| ()), Err(Outcome::Unread(Unread::Cut)));
    all_played(&player);
}

/// What the millwright's chain asks of another repository to tell a
/// repository the token cannot see from a number it does not hold (slice
/// 16): its first mark. GitHub's answer for a repository it shows no one
/// is `NotFound`; one with labels past the bound is `Unread(Cut)`, a
/// repository seen.
#[test]
fn the_first_mark_of_an_unseen_repository_is_not_found_and_of_a_labelled_one_cut() {
    let unseen = r#"{"data":{"repository":null},"errors":[{"type":"NOT_FOUND","path":["repository"],"message":"Could not resolve to a Repository with the name 'acme/web'."}]}"#;
    let (site, player) = played(vec![step(
        body(MARKS, &vars(None, Some(None))),
        ok(unseen.to_owned()),
    )]);
    assert_eq!(
        items(&site).marks(Bound::new(1).unwrap()).map(|_| ()),
        Err(Outcome::NotFound)
    );
    all_played(&player);
    let labelled = labels_page(&[("L1", "bug"), ("L2", "docs")], None, 2);
    let (site, player) = played(vec![step(
        body(MARKS, &vars(None, Some(None))),
        ok(labelled),
    )]);
    assert_eq!(
        items(&site).marks(Bound::new(1).unwrap()).map(|_| ()),
        Err(Outcome::Unread(Unread::Cut))
    );
    all_played(&player);
}
