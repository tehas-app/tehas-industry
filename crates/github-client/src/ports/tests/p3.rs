//! The reads tehas-ports' P3 adds or changes: `recent`, `count`, a
//! ticket's target as `targets` names it, a closer in another project,
//! `attachments_in`, an author's relation, `Cites::link` and the declined
//! marker; and P3's laws of them.

use std::num::{NonZeroU32, NonZeroU64};

use tehas_ports::laws;
use tehas_ports::{
    ALL_MAX, Act, BlueprintNo, Blueprints, Bound, Cite, Cites, Closer, CommentId, Depth, Filter,
    Kind, Login, Mark, Marker, MarkerKind, Outcome, Ref, Refusal, Relation, State, TicketKey,
    Tickets,
};

use super::super::blueprints::{Take, blueprint_question, body_question};
use super::super::marker_text::{read, typed};
use super::super::replay::Step;
use super::super::tickets::{
    TARGETS, count_question, list_question, narrow, recent_question, ticket_question,
};
use super::super::words::{mark_name, marker_row_of};
use super::issues::*;

fn key(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

fn first(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

fn page(
    question: &str,
    issues: &[Issue],
    next: Option<&str>,
    cursor: Option<&str>,
    total: usize,
) -> Step {
    let nodes: Vec<String> = issues.iter().map(Issue::json).collect();
    step(
        body(question, &vars(None, Some(cursor))),
        ok(data(format!(
            r#"{{"issues":{{"totalCount":{total},"pageInfo":{},"nodes":[{}]}}}}"#,
            info(next, None),
            nodes.join(",")
        ))),
    )
}

/// Three issues, each updated a day after the one before.
fn three() -> Vec<Issue> {
    let mut all = vec![Issue::new(1), Issue::new(2), Issue::new(3)];
    all[0].updated = T0;
    all[1].updated = T1;
    all[2].updated = T2;
    all
}

#[test]
fn recent_is_newest_updated_first_with_more_exact() {
    let all = three();
    let newest: Vec<Issue> = all.iter().rev().cloned().collect();
    let filter = Filter::default();
    let recent = recent_question(&narrow(&filter).unwrap());
    let (site, player) = played(vec![
        page(
            &list_question(&narrow(&filter).unwrap()),
            &all,
            None,
            None,
            3,
        ),
        page(&recent, &newest, None, None, 3),
        page(&recent, &newest, None, None, 3),
    ]);
    let mut h = items(&site);
    let law = laws::tickets::recent_is_newest_updated_first(
        &mut h,
        &filter,
        first(2),
        Bound::new(3).unwrap(),
    );
    assert_eq!(law, Ok(()));
    all_played(&player);
}

#[test]
fn recent_pages_on_until_one_more_is_taken() {
    let approve = Mark::Act(Act::Approve);
    let mut a = Issue::new(1);
    a.labels = vec![("LA_ok".to_owned(), mark_name(&approve))];
    let filter = Filter {
        carrying_any: vec![approve],
        ..Filter::default()
    };
    let recent = recent_question(&narrow(&filter).unwrap());
    let (site, player) = played(vec![
        page(&recent, &[Issue::new(3), a.clone()], Some("c1"), None, 3),
        page(&recent, &[Issue::new(2)], None, Some("c1"), 3),
        // After more than one page the first is read again.
        page(&recent, &[Issue::new(3), a.clone()], Some("c1"), None, 3),
    ]);
    let got = items(&site).recent(&filter, first(1)).unwrap();
    all_played(&player);
    assert_eq!(got.items.len(), 1);
    assert!(!got.more, "no other ticket carries the mark");
}

fn count_step(filter: &Filter, total: u64) -> Step {
    step(
        body(&count_question(&narrow(filter).unwrap()), &vars(None, None)),
        ok(data(format!(r#"{{"issues":{{"totalCount":{total}}}}}"#))),
    )
}

#[test]
fn count_is_the_lists_length_and_refuses_what_it_cannot_express() {
    let all = three();
    let open = Filter {
        open: Some(true),
        ..Filter::default()
    };
    let (site, player) = played(vec![
        page(
            &list_question(&narrow(&Filter::default()).unwrap()),
            &all,
            None,
            None,
            3,
        ),
        count_step(&Filter::default(), 3),
        page(&list_question(&narrow(&open).unwrap()), &all, None, None, 3),
        count_step(&open, 3),
    ]);
    let mut h = items(&site);
    let law = laws::tickets::count_is_the_lists_length(&mut h, &[Filter::default(), open], ALL_MAX);
    assert_eq!(law, Ok(()));
    all_played(&player);
    let two_marks = Filter {
        carrying: vec![Mark::Act(Act::Approve), Mark::State(State::Running)],
        ..Filter::default()
    };
    let a_kind = Filter {
        kind: Some(Kind::Bug),
        ..Filter::default()
    };
    for f in [two_marks, a_kind] {
        assert_eq!(
            laws::tickets::a_count_it_cannot_express_is_refused(&mut h, &f),
            Ok(())
        );
        assert_eq!(h.count(&f), Err(Outcome::Refused(Refusal::Unsupported)));
    }
}

#[test]
fn a_ticket_names_its_target_as_targets_does() {
    let mut i = Issue::new(7);
    i.milestone = Some((3, "v2.0"));
    let milestones = format!(
        r#"{{"milestones":{{"totalCount":1,"pageInfo":{},"nodes":[{{"number":3,"title":"v2.0","dueOn":"{T2}","createdAt":"{T0}","state":"OPEN","open":{{"totalCount":1}},"closed":{{"totalCount":0}}}}]}}}}"#,
        info(None, None)
    );
    let (site, player) = played(vec![
        step(
            body(&ticket_question(None), &vars(Some(7), None)),
            ok(one(i.json())),
        ),
        step(body(TARGETS, &vars(None, Some(None))), ok(data(milestones))),
    ]);
    let mut h = items(&site);
    assert_eq!(
        laws::tickets::a_ticket_names_its_target_as_targets_does(&mut h, &key(7), ALL_MAX),
        Ok(())
    );
    all_played(&player);
}

#[test]
fn a_change_of_another_project_that_closed_it_is_named_with_its_link() {
    let closes = vec![event(
        "ClosedEvent",
        T2,
        Some(&user("alice", 101)),
        r#""stateReason":"COMPLETED","closer":{"__typename":"PullRequest","number":12,"merged":true,"url":"https://github.com/acme/tools/pull/12","repository":{"nameWithOwner":"acme/tools"}}"#,
    )];
    let i = Issue::new(7).closed("COMPLETED", closes);
    let (site, _) = played(vec![step(
        body(&ticket_question(None), &vars(Some(7), None)),
        ok(one(i.json())),
    )]);
    let t = items(&site)
        .ticket(&key(7), Depth::Cut { notes: 0 }, None)
        .unwrap();
    let want = Closer::change_elsewhere(
        tehas_ports::ProjectName::new("acme/tools"),
        tehas_ports::ItemName::new("#12"),
        tehas_ports::WebLink::new("https://github.com/acme/tools/pull/12").unwrap(),
    );
    assert_eq!(t.closer, Some(want));
}

#[test]
fn attachments_in_a_text_are_the_blueprints_and_an_author_has_a_relation() {
    let mut i = Issue::new(7);
    i.body = "[a](https://github.com/user-attachments/files/9/a.txt) ![](https://github.com/user-attachments/assets/ff00)".to_owned();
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
    let law = laws::blueprints::attachments_in_a_text_are_the_blueprints(
        &mut h,
        BlueprintNo::new(7).unwrap(),
    );
    assert_eq!(law, Ok(()));
    all_played(&player);
    let (site, _) = played(vec![step(
        body(
            &blueprint_question(Take::Last { n: 0, cut: true }),
            &vars(Some(7), None),
        ),
        ok(one(i.json())),
    )]);
    let b = items(&site)
        .blueprint(BlueprintNo::new(7).unwrap(), Depth::Cut { notes: 0 })
        .unwrap();
    assert_eq!(b.author_relation, Some(Relation::Member));
}

#[test]
fn a_link_is_the_items_own_and_none_elsewhere() {
    let (site, _) = played(Vec::new());
    let h = items(&site);
    let link = |c: &Cite| h.link(c).map(|l| l.as_str().to_owned());
    assert_eq!(
        link(&Cite::Ticket(Ref::Here(key(7)))),
        Some(format!("{WEB}/issues/7"))
    );
    assert_eq!(
        link(&Cite::Blueprint(Ref::Here(BlueprintNo::new(7).unwrap()))),
        Some(format!("{WEB}/issues/7"))
    );
    assert_eq!(
        link(&Cite::Change(Ref::Here(
            tehas_ports::ChangeNo::new(9).unwrap()
        ))),
        Some(format!("{WEB}/pull/9"))
    );
    assert_eq!(
        link(&Cite::Account(Login::new("someone"))),
        Some("https://github.com/someone".to_owned())
    );
    let elsewhere = Ref::Elsewhere {
        project: tehas_ports::ProjectName::new("acme/tools"),
        item: tehas_ports::ItemName::new("#1"),
    };
    assert_eq!(link(&Cite::Ticket(elsewhere)), None);
    assert_eq!(link(&Cite::Mark(Mark::Epic)), None);
    // The link a ticket's own read gives.
    let (site, _) = played(vec![step(
        body(&ticket_question(None), &vars(Some(7), None)),
        ok(one(Issue::new(7).json())),
    )]);
    let mut h = items(&site);
    let t = h.ticket(&key(7), Depth::Cut { notes: 0 }, None).unwrap();
    assert_eq!(
        h.link(&Cite::Ticket(Ref::Here(key(7)))),
        Some(t.digest.link)
    );
}

#[test]
fn a_declined_marker_is_read_typed() {
    let declined = Marker::Declined {
        question: CommentId::new("4000123456"),
    };
    let text = typed(&declined).expect("writable");
    let r = read(&format!("No.\n{text}"), None);
    assert_eq!(r.markers, vec![declined]);
    assert_eq!(r.text, "No.");
    let row = marker_row_of(&MarkerKind::Declined).unwrap();
    for bad in ["0123", "12a", &"1".repeat(20)] {
        let m = read(&row.open.replace("{question}", bad), None).markers;
        assert_eq!(
            m,
            vec![Marker::Unreadable {
                kind: MarkerKind::Declined
            }],
            "{bad}"
        );
    }
}
