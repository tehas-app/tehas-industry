//! `Tickets::find_marked` over played answers (I4 slice 21): the issues
//! carrying a mark, listed whole, each read whole as its blueprint, and
//! kept when its body or a comment holds the marker asked for.

use std::num::NonZeroU64;

use tehas_ports::{
    Filter, Mark, MarkName, Marker, MarkerKey, MarkerKind, Outcome, TicketKey, Tickets,
};

use super::super::blueprints::{Take, blueprint_question};
use super::super::marker_text::OM_WORD;
use super::super::replay::Step;
use super::super::tickets::{list_question, narrow};
use super::super::words::marker_row_of;
use super::issues::*;

const PRINT: &str = "0123456789abcdef";

fn om() -> Mark {
    Mark::Project(MarkName::new("om").unwrap())
}

/// om's marker, as `industry om` asks for it.
fn marker() -> Marker {
    Marker::Project {
        name: MarkName::new(queue::ticket::OM).unwrap(),
        key: Some(MarkerKey::new(format!("fingerprint={PRINT}")).unwrap()),
        fields: vec![("fingerprint".to_owned(), PRINT.to_owned())],
    }
}

/// A comment's opening, as tehas's table writes it.
fn open() -> &'static str {
    let row = marker_row_of(&MarkerKind::HoldCleared).unwrap();
    &row.open[..row.open.find(row.word).unwrap()]
}

/// om's marker of `print` as industry 1.0 wrote it.
fn written_of(print: &str) -> String {
    format!("{}{OM_WORD} fingerprint={print} -->", open())
}

fn written() -> String {
    written_of(PRINT)
}

fn key(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

fn labelled(n: u64, body: &str, comments: &[Note]) -> Issue {
    let mut i = Issue::new(n);
    i.body = body.to_owned();
    i.labels = vec![("LA_om".to_owned(), "om".to_owned())];
    i.comments = notes_page(comments.len() as u64, comments, info(None, None));
    i
}

#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
)]
fn filter() -> Filter {
    let mut f = Filter::default();
    f.carrying = vec![om()];
    f
}

fn list_step(issues: &[Issue]) -> Step {
    let nodes: Vec<String> = issues.iter().map(Issue::json).collect();
    let answer = data(format!(
        r#"{{"issues":{{"totalCount":{},"pageInfo":{},"nodes":[{}]}}}}"#,
        issues.len(),
        info(None, None),
        nodes.join(",")
    ));
    let narrow = narrow(&filter()).unwrap();
    let mut v = vars(None, Some(None));
    v.extend(narrow.vars());
    step(body(&list_question(&narrow), &v), ok(answer))
}

fn blueprint_step(i: &Issue) -> Step {
    step(
        body(
            &blueprint_question(Take::All { bound: 1000 }),
            &vars(Some(i.number), None),
        ),
        ok(one(i.json())),
    )
}

#[test]
fn a_marker_in_the_text_or_a_comment_finds_its_issue_and_only_those() {
    let in_text = labelled(3, &format!("Filed by om.\n\n{}\n", written()), &[]);
    let in_comment = labelled(
        4,
        "Filed by hand.",
        &[Note::new(41, 4, &format!("Raised.\n\n{}", written()))],
    );
    let quoted = labelled(5, &format!("> {}", written()), &[]);
    let other = labelled(6, &written_of("ffffffffffffffff"), &[]);
    let all = [in_text, in_comment, quoted, other];
    let mut steps = vec![list_step(&all)];
    steps.extend(all.iter().map(blueprint_step));
    let (site, player) = played(steps);
    let m = marker();
    let found = items(&site)
        .find_marked(&om(), &m.kind(), &m.key().unwrap(), None)
        .expect("found");
    all_played(&player);
    assert_eq!(found.items(), [key(3), key(4)]);
}

#[test]
fn a_failed_read_of_one_issue_is_the_answer_never_a_shorter_list() {
    let one_issue = labelled(3, "no marker", &[]);
    let (site, player) = played(vec![
        list_step(std::slice::from_ref(&one_issue)),
        step(
            body(
                &blueprint_question(Take::All { bound: 1000 }),
                &vars(Some(3), None),
            ),
            status(502, "{}"),
        ),
    ]);
    let m = marker();
    let got = items(&site).find_marked(&om(), &m.kind(), &m.key().unwrap(), None);
    all_played(&player);
    assert!(matches!(got, Err(Outcome::Unavailable { .. })), "{got:?}");
}
