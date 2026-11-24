//! tehas-ports' laws of the writes, run against the adapter's handle over
//! played answers: each recording holds exactly the requests the law makes
//! the adapter send, in order, so a write sent twice, or a request where
//! none should go, fails the recording.

use std::num::NonZeroU64;
use std::time::{Duration, Instant};

use serde_json::json;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::laws;
use tehas_ports::{
    Act, Actor, Body, Colour, Filter, Mark, MarkName, MarkSpec, NewTicket, NoBlobs, PortName,
    Priority, Scope, Site as _, TicketKey, Write, Writer,
};

use super::super::issue_reads::{Items, Var, of_item};
use super::super::replay::{Exchange, Heard, Step};
use super::super::site::GitHub;
use super::super::ticket_writes::{LABEL, LABELS_FIELDS};
use super::super::tickets::{list_question, narrow, ticket_question};
use super::super::words::mark_name;
use super::issues::*;
use super::{C, REPO_PATH};

fn key(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

fn handle(site: &GitHub, scope: Scope) -> Items {
    let deadline = Instant::now() + Duration::from_secs(20);
    let h = site
        .port(&Actor::Ours(scope), C, PortName::Tickets, true, deadline)
        .expect("a handle");
    Items::new(h)
}

fn label_step(answer: Heard) -> Step {
    let mut v = vars(None, None);
    v.push(("label", Var::Text("area-docs".to_owned())));
    step(body(LABEL, &v), answer)
}

fn label_answer(color: Option<&str>) -> Heard {
    let label = color.map_or(
        serde_json::Value::Null,
        |c| json!({ "name": "area-docs", "color": c, "description": "Docs work" }),
    );
    ok(json!({ "data": { "repository": { "label": label } } }).to_string())
}

/// `EnsureMark` sent twice through `Writes` answers the same receipt and
/// leaves the label as one send did: the second finds it as the spec says
/// and sends nothing. `Prepare`, the law's other ticket write, is held
/// to the same by `writes_more`'s prepare tests: a project as the table
/// says reads once and sends nothing.
#[test]
fn ensure_mark_is_idempotent_by_its_inputs() {
    let made = Step::Asked(Exchange {
        method: "POST".to_owned(),
        path: format!("{REPO_PATH}/labels"),
        body: Some(r#"{"name":"area-docs","color":"0e8a16","description":"Docs work"}"#.to_owned()),
        tag: None,
        bearer: None,
        answer: status(201, "{}"),
    });
    let (site, player) = played(vec![
        label_step(label_answer(None)),
        made,
        label_step(label_answer(Some("0e8a16"))),
        label_step(label_answer(Some("0e8a16"))),
        label_step(label_answer(Some("0e8a16"))),
    ]);
    let world = World::new();
    let fake = FakeSite::new(&world);
    let mut writer = Writer {
        tickets: Box::new(handle(&site, Scope::Full)),
        blueprints: Box::new(handle(&site, Scope::Full)),
        code_host: fake
            .code_host_writes(&Actor::Ours(Scope::Full), C)
            .expect("the fake's code host"),
    };
    let spec = MarkSpec {
        name: MarkName::new("area-docs").unwrap(),
        colour: Some(Colour::new("0e8a16").unwrap()),
        about: Some("Docs work".to_owned()),
    };
    let mut look = handle(&site, Scope::Full);
    let law = laws::writes::a_write_is_idempotent_by_its_inputs(
        &mut writer,
        &Write::EnsureMark(spec),
        &NoBlobs,
        || {
            let mut v = project_vars_of();
            v.push(("label", Var::Text("area-docs".to_owned())));
            look.query::<serde_json::Value, _>(LABEL, &v)
        },
    );
    assert_eq!(law, Ok(()));
    all_played(&player);
}

fn project_vars_of() -> Vec<(&'static str, Var)> {
    vars(None, None)
}

/// Taking off a mark the ticket does not carry is done, with the issue
/// read and nothing sent.
#[test]
fn removing_an_absent_mark_is_done() {
    let ticket = body(&ticket_question(None), &vars(Some(7), None));
    let seven = ok(one(Issue::new(7).json()));
    let (site, player) = played(vec![
        step(ticket.clone(), seven.clone()),
        step(
            body(&of_item("", LABELS_FIELDS), &vars(Some(7), None)),
            seven.clone(),
        ),
        step(ticket, seven),
    ]);
    let mut h = handle(&site, Scope::Full);
    let law =
        laws::tickets::removing_an_absent_mark_is_done(&mut h, &key(7), &Mark::Act(Act::Approve));
    assert_eq!(law, Ok(()));
    all_played(&player);
}

/// A cycle's token marks, unmarks and closes no ticket and files no marked
/// one: each `Forbidden` with no request, the ticket and the list as they
/// were.
#[test]
fn a_cycle_marks_and_closes_no_ticket() {
    let mut seven = Issue::new(7);
    seven.labels = vec![("LA_1".to_owned(), mark_name(&Mark::Act(Act::Approve)))];
    let ticket = body(&ticket_question(None), &vars(Some(7), None));
    let answer = ok(one(seven.json()));
    let list = || {
        let narrow = narrow(&Filter::default()).unwrap();
        let mut v = vars(None, Some(None));
        v.extend(narrow.vars());
        let page = data(format!(
            r#"{{"issues":{{"totalCount":1,"pageInfo":{},"nodes":[{}]}}}}"#,
            info(None, None),
            seven.json()
        ));
        step(body(&list_question(&narrow), &v), ok(page))
    };
    let (site, player) = super::writes::played_as(
        vec![
            step(ticket.clone(), answer.clone()),
            list(),
            step(ticket, answer),
            list(),
        ],
        &[Scope::Cycle],
    );
    {
        let mut h = handle(&site, Scope::Cycle);
        let marked = NewTicket {
            title: "A report".to_owned(),
            text: Body::Text("What broke.".to_owned()),
            markers: Vec::new(),
            marks: vec![Mark::Project(MarkName::new("area-docs").unwrap())],
            kind: None,
            priority: Priority::Normal,
            target: None,
            parent: None,
        };
        let law = laws::scopes::a_cycle_marks_and_closes_no_ticket(
            &mut h,
            &key(7),
            &Mark::Act(Act::Approve),
            &Mark::Project(MarkName::new("area-docs").unwrap()),
            &marked,
        );
        assert_eq!(law, Ok(()));
    }
    all_played(&player);
}
