//! `TicketWrites::prepare_one` over played answers (tehas's Decided 127):
//! one of tehas's labels made, or brought to `labels.tsv`'s colour and
//! text, whatever the others, and its failure its own. Each recording
//! holds exactly the requests the adapter sends, so a request too many,
//! or one missing, fails `all_played`.

use serde_json::json;
use tehas_ports::laws;
use tehas_ports::{Act, Mark, MarkName, Outcome, Passing, Refusal, Sent, State, TicketWrites};

use super::super::issue_reads::Var;
use super::super::replay::{Heard, Step};
use super::super::ticket_writes::LABEL;
use super::super::tickets::MARKS;
use super::super::words::{label_about, label_colour, mark_name};
use super::REPO_PATH;
use super::issues::*;
use super::writes::{rest, writer, writes};
use super::writes_more::{label_made, make_step};

fn approve() -> Mark {
    Mark::Act(Act::Approve)
}

fn running() -> Mark {
    Mark::State(State::Running)
}

/// The question for one label, and its answer.
fn label_step(name: &str, answer: Heard) -> Step {
    let mut v = vars(None, None);
    v.push(("label", Var::Text(name.to_owned())));
    step(body(LABEL, &v), answer)
}

/// GitHub's label `name` with `colour` and `about`, or none.
fn found(name: &str, label: Option<(&str, &str)>) -> Heard {
    let label = label.map_or(
        serde_json::Value::Null,
        |(c, d)| json!({ "name": name, "color": c, "description": d }),
    );
    ok(json!({ "data": { "repository": { "label": label } } }).to_string())
}

/// GitHub's label `name` as `labels.tsv` gives it.
fn as_table(name: &str) -> Heard {
    found(
        name,
        Some((label_colour(name).unwrap(), label_about(name).unwrap())),
    )
}

#[test]
fn a_missing_label_is_made_with_its_colour_and_text() {
    let name = mark_name(&approve());
    let (site, player) = played(vec![
        label_step(&name, found(&name, None)),
        make_step(&name, label_made(&name)),
    ]);
    writer(&site).prepare_one(&approve()).expect("made");
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

#[test]
fn a_wrong_colour_is_put_back_and_nothing_else() {
    let name = mark_name(&approve());
    let about = label_about(&name).unwrap();
    let (site, player) = played(vec![
        label_step(&name, found(&name, Some(("ededed", about)))),
        rest(
            "PATCH",
            format!("{REPO_PATH}/labels/{}", crate::encoded(&name)),
            Some(json!({ "color": label_colour(&name).unwrap() }).to_string()),
            label_made(&name),
        ),
    ]);
    writer(&site).prepare_one(&approve()).expect("put back");
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

#[test]
fn a_label_as_the_table_gives_it_sends_nothing() {
    let name = mark_name(&approve());
    let (site, player) = played(vec![label_step(&name, as_table(&name))]);
    writer(&site).prepare_one(&approve()).expect("done");
    all_played(&player);
    assert_eq!(writes(&site), 0);
}

/// A label that cannot be made refuses that mark alone: the next mark on
/// the same handle is made, and nothing reads the first again.
#[test]
fn a_failure_refuses_only_that_mark() {
    let first = mark_name(&approve());
    let second = mark_name(&running());
    let (site, player) = played(vec![
        label_step(&first, found(&first, None)),
        make_step(&first, status(422, r#"{"message":"Validation Failed"}"#)),
        label_step(&second, found(&second, None)),
        make_step(&second, label_made(&second)),
    ]);
    let mut h = writer(&site);
    assert_eq!(
        h.prepare_one(&approve()),
        Err(Outcome::Refused(Refusal::Invalid))
    );
    h.prepare_one(&running()).expect("the other is made");
    all_played(&player);
    assert_eq!(writes(&site), 2);
}

/// A failure of the site is the one mark's answer too, sent once and
/// never again.
#[test]
fn a_server_error_is_the_marks_answer_sent_once() {
    let name = mark_name(&approve());
    let (site, player) = played(vec![
        label_step(&name, found(&name, None)),
        make_step(&name, status(500, "")),
    ]);
    assert_eq!(
        writer(&site).prepare_one(&approve()),
        Err(Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe
        })
    );
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

#[test]
fn a_projects_own_mark_is_invalid_with_nothing_sent() {
    let (site, player) = played(Vec::new());
    let own = Mark::Project(MarkName::new("area-docs").unwrap());
    assert_eq!(
        writer(&site).prepare_one(&own),
        Err(Outcome::Refused(Refusal::Invalid))
    );
    all_played(&player);
}

/// tehas's law: the mark is not held, `prepare_one` makes it, `marks`
/// then names it, a second call is done with nothing sent, and a
/// project's own mark is `Refused(Invalid)` with no request.
#[test]
fn law_prepare_one_makes_the_mark_held() {
    let name = mark_name(&approve());
    let marks = |names: &[&str]| {
        let nodes: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(i, n)| json!({ "id": format!("LA_{i}"), "name": n }))
            .collect();
        let labels = format!(
            r#"{{"labels":{{"totalCount":{},"pageInfo":{},"nodes":{}}}}}"#,
            names.len(),
            info(None, None),
            serde_json::Value::Array(nodes)
        );
        step(body(MARKS, &vars(None, Some(None))), ok(data(labels)))
    };
    let (site, player) = played(vec![
        marks(&["bug"]),
        label_step(&name, found(&name, None)),
        make_step(&name, label_made(&name)),
        marks(&["bug", &name]),
        label_step(&name, as_table(&name)),
    ]);
    let law = laws::marks::prepare_one_makes_the_mark_held(&mut writer(&site), &approve());
    assert_eq!(law, Ok(()));
    all_played(&player);
    assert_eq!(writes(&site), 1);
}
