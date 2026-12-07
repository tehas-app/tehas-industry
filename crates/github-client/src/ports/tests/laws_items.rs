//! tehas-ports' laws of the tickets and blueprints reads, run against the
//! adapter's handle over played answers: each recording holds exactly the
//! questions the law makes the adapter ask, in order.

use std::num::{NonZeroU32, NonZeroU64};

use tehas_ports::laws::{self, markers::Text};
use tehas_ports::{
    ALL_MAX, Act, BlueprintNo, Blueprints, Bound, Filter, Mark, Marker, MarkerKind, State,
    TicketKey, Tickets, Window, Within,
};

use super::super::blueprints::{Take, blueprint_question, body_question};
use super::super::deltas::issues_question;
use super::super::issue_reads::{Var, of_item};
use super::super::replay::Step;
use super::super::search::{query, search_question, words_of};
use super::super::tickets::{
    blockers_fields, history_question, list_question, narrow, parts_fields, recent_question,
    several_question, ticket_question,
};
use super::super::words::mark_name;
use super::issues::*;
use super::marker_text::{question, text_of};

fn key(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

fn last(n: u32) -> Window {
    Window::Last(NonZeroU32::new(n).unwrap())
}

/// Ticket 7 with five events of history.
fn seven() -> Issue {
    let mut i = Issue::new(7);
    i.events = vec![
        event(
            "LabeledEvent",
            T0,
            Some(&user("alice", 101)),
            &label("LA_bug", "bug"),
        ),
        event("ReopenedEvent", T0, None, ""),
        event(
            "UnlabeledEvent",
            T1,
            Some(&user("alice", 101)),
            &label("LA_bug", "bug"),
        ),
        event("DemilestonedEvent", T1, None, r#""milestoneTitle":"v1""#),
        event(
            "RenamedTitleEvent",
            T2,
            None,
            r#""previousTitle":"a","currentTitle":"Ticket 7""#,
        ),
    ];
    i
}

fn history_step(window: Window, answer: &Issue) -> Step {
    step(
        body(&history_question(None, window), &vars(Some(7), Some(None))),
        ok(one(answer.json())),
    )
}

fn ticket_step(n: u64, window: Option<Window>, answer: &Issue) -> Step {
    step(
        body(
            &ticket_question(window),
            &vars(Some(n), window.map(|_| None)),
        ),
        ok(one(answer.json())),
    )
}

#[test]
fn history_oldest_first() {
    let i = seven();
    let mut steps = vec![
        history_step(Window::Whole(ALL_MAX), &i),
        ticket_step(7, Some(Window::Whole(ALL_MAX)), &i),
    ];
    steps.extend((1..=5).map(|n| history_step(last(n), &i)));
    let (site, player) = played(steps);
    let mut h = items(&site);
    assert_eq!(laws::history::oldest_first(&mut h, &key(7)), Ok(()));
    all_played(&player);
}

#[test]
fn lists_last_n_is_never_cut_and_more_is_exact() {
    let i = seven();
    let whole = Window::Whole(Bound::new(5).unwrap());
    let mut steps = vec![history_step(whole, &i)];
    steps.extend((1..=6).map(|n| history_step(last(n), &i)));
    steps.extend((1..=6).map(|n| history_step(last(n), &i)));
    steps.push(history_step(whole, &i));
    let (site, player) = played(steps);
    let mut h = items(&site);
    let law = laws::lists::last_n_is_never_cut(|w| h.history(&key(7), w, None), 5);
    assert_eq!(law, Ok(()));
    let law = laws::lists::more_is_exact(|w| h.history(&key(7), w, None), 5);
    assert_eq!(law, Ok(()));
    all_played(&player);
}

fn list_step(filter: &Filter, issues: &[Issue]) -> Step {
    let nodes: Vec<String> = issues.iter().map(Issue::json).collect();
    let answer = data(format!(
        r#"{{"issues":{{"totalCount":{},"pageInfo":{},"nodes":[{}]}}}}"#,
        issues.len(),
        info(None, None),
        nodes.join(",")
    ));
    let narrow = narrow(filter).unwrap();
    let mut v = vars(None, Some(None));
    v.extend(narrow.vars());
    step(body(&list_question(&narrow), &v), ok(answer))
}

#[test]
fn lists_past_the_bound_is_unread() {
    let two = [Issue::new(1), Issue::new(2)];
    let (site, player) = played(vec![
        list_step(&Filter::default(), &two),
        list_step(&Filter::default(), &two),
    ]);
    let mut h = items(&site);
    let law = laws::lists::past_the_bound_is_unread(|b| h.list(&Filter::default(), b), 2);
    assert_eq!(law, Ok(()));
    all_played(&player);
}

#[test]
fn tickets_carrying_any_takes_any_of_the_marks() {
    let approve = Mark::Act(Act::Approve);
    let running = Mark::State(State::Running);
    let labelled = |n, mark: &Mark| {
        let mut i = Issue::new(n);
        i.labels = vec![(format!("LA_{n}"), mark_name(mark))];
        i
    };
    let all = [labelled(1, &approve), labelled(2, &running), Issue::new(3)];
    let one_mark = |m: &Mark| Filter {
        carrying: vec![m.clone()],
        ..Filter::default()
    };
    let any = Filter {
        carrying_any: vec![approve.clone(), running.clone()],
        ..Filter::default()
    };
    let (site, player) = played(vec![
        list_step(&Filter::default(), &all),
        list_step(&one_mark(&approve), &all[..1]),
        list_step(&one_mark(&running), &all[1..2]),
        list_step(&any, &all),
    ]);
    let mut h = items(&site);
    let law =
        laws::tickets::carrying_any_takes_any_of_the_marks(&mut h, &[approve, running], ALL_MAX);
    assert_eq!(law, Ok(()));
    all_played(&player);
}

#[test]
fn tickets_a_parent_holds_its_parts() {
    let mut parent = Issue::new(7);
    parent.parts = vec![(8, "OPEN")];
    parent.blockers = vec![(9, "CLOSED")];
    let mut part = Issue::new(8);
    part.parent = Some(7);
    let fields = |f: String| of_item("", &f);
    let mut steps = Vec::new();
    for i in [&parent, &part] {
        steps.push(step(
            body(&fields(parts_fields()), &vars(Some(i.number), None)),
            ok(one(i.json())),
        ));
        steps.push(step(
            body(&fields(blockers_fields()), &vars(Some(i.number), None)),
            ok(one(i.json())),
        ));
        steps.push(ticket_step(i.number, None, i));
        steps.push(ticket_step(i.number, Some(Window::Whole(ALL_MAX)), i));
    }
    steps.push(step(
        body(&several_question(2, false), &numbers(&[7, 8])),
        ok(data(format!(
            r#"{{"k0":{},"k1":{}}}"#,
            parent.json(),
            part.json()
        ))),
    ));
    let (site, player) = played(steps);
    let mut h = items(&site);
    assert_eq!(
        laws::tickets::a_parent_holds_its_parts(&mut h, &[key(7), key(8)]),
        Ok(())
    );
    all_played(&player);
}

#[test]
fn tickets_several_carries_each_closer() {
    let closes = vec![event(
        "ClosedEvent",
        T2,
        Some(&user("alice", 101)),
        r#""stateReason":"COMPLETED","closer":{"__typename":"Commit","oid":"abc1234"}"#,
    )];
    let closed = Issue::new(7).closed("COMPLETED", closes);
    let open = Issue::new(8);
    let both = data(format!(
        r#"{{"k0":{},"k1":{}}}"#,
        closed.json(),
        open.json()
    ));
    let with_closers = data(format!(
        r#"{{"k0":{},"k1":{}}}"#,
        closed.json_with_closers(&[]),
        open.json_with_closers(&[])
    ));
    let (site, player) = played(vec![
        step(
            body(&several_question(2, false), &numbers(&[7, 8])),
            ok(both),
        ),
        step(
            body(&several_question(2, true), &numbers(&[7, 8])),
            ok(with_closers),
        ),
        ticket_step(7, None, &closed),
        ticket_step(8, None, &open),
    ]);
    let mut h = items(&site);
    assert_eq!(
        laws::tickets::several_carries_each_closer(&mut h, &[key(7), key(8)]),
        Ok(())
    );
    all_played(&player);
}

/// Ticket 7's labels in the site's order: names outside the mark rule
/// around a tehas mark, and a project mark last. The order is not by name.
fn many_labels() -> Issue {
    let mut i = Issue::new(7);
    i.labels = vec![
        ("LA_wont".to_owned(), "won't fix".to_owned()),
        ("LA_approve".to_owned(), mark_name(&Mark::Act(Act::Approve))),
        ("LA_cpp".to_owned(), "c++".to_owned()),
        ("LA_ship".to_owned(), "\u{1f680} ship".to_owned()),
        ("LA_bug".to_owned(), "bug".to_owned()),
    ];
    i
}

/// `labels` holds every name the site gives, in its order, through both
/// `list` and `several`. A name no mark can be is kept, and a ticket with
/// no labels has an empty list.
#[test]
fn tickets_every_label_is_in_labels_in_order() {
    let seven = many_labels();
    let eight = Issue::new(8);
    let held: Vec<(TicketKey, Vec<String>)> = vec![
        (
            key(7),
            seven.labels.iter().map(|(_, n)| n.clone()).collect(),
        ),
        (key(8), Vec::new()),
    ];
    let (site, player) = played(vec![
        list_step(&Filter::default(), &[seven.clone(), eight.clone()]),
        step(
            body(&several_question(2, false), &numbers(&[7, 8])),
            ok(data(format!(
                r#"{{"k0":{},"k1":{}}}"#,
                seven.json(),
                eight.json()
            ))),
        ),
    ]);
    let mut h = items(&site);
    assert_eq!(
        laws::tickets::every_label_is_in_labels_in_order(&mut h, &held, ALL_MAX),
        Ok(())
    );
    all_played(&player);
}

/// A label outside the mark rule is shown in `labels` but is no mark: a
/// name like "won't fix" can never be asked for or written as one.
#[test]
fn a_label_outside_the_mark_rule_is_in_labels_and_not_in_marks() {
    let seven = many_labels();
    let (site, player) = played(vec![step(
        body(&several_question(1, false), &numbers(&[7])),
        ok(data(format!(r#"{{"k0":{}}}"#, seven.json()))),
    )]);
    let mut h = items(&site);
    let (_, digest) = Tickets::several(&mut h, &[key(7)]).pop().unwrap();
    let digest = digest.unwrap();
    assert!(digest.labels.contains(&"won't fix".to_owned()));
    assert!(digest.labels.contains(&"c++".to_owned()));
    let names: Vec<String> = digest.marks.iter().map(mark_name).collect();
    assert_eq!(
        names,
        [mark_name(&Mark::Act(Act::Approve)), "bug".to_owned()]
    );
    all_played(&player);
}

fn no(n: u64) -> BlueprintNo {
    BlueprintNo::new(n).unwrap()
}

fn blueprint_step(n: u64, answer: String) -> Step {
    let take = Take::Last { n: 0, cut: true };
    step(
        body(&blueprint_question(take), &vars(Some(n), None)),
        ok(answer),
    )
}

#[test]
fn blueprints_a_changes_number_is_no_blueprint() {
    let (site, player) = played(vec![
        blueprint_step(40, one(pull(40))),
        blueprint_step(40, one(pull(40))),
    ]);
    let mut h = items(&site);
    assert_eq!(
        laws::blueprints::a_changes_number_is_no_blueprint(&mut h, no(40)),
        Ok(())
    );
    all_played(&player);
}

#[test]
fn blueprints_an_attachment_has_a_link_and_a_pasted_one_no_name() {
    let mut i = Issue::new(7);
    i.body = "[a](https://github.com/user-attachments/files/9/a.txt) ![](https://github.com/user-attachments/assets/ff00)".to_owned();
    let (site, player) = played(vec![step(
        body(&body_question(), &vars(Some(7), None)),
        ok(one(i.json())),
    )]);
    let mut h = items(&site);
    let law = laws::blueprints::an_attachment_has_a_link_and_a_pasted_one_no_name(
        &mut h,
        no(7),
        &["a.txt"],
        1,
    );
    assert_eq!(law, Ok(()));
    all_played(&player);
}

/// A blueprint whose body is `text`, read once by a marker law.
fn body_law(text: String, law: impl FnOnce(Text<'_>) -> laws::Law) {
    let mut i = Issue::new(7);
    i.body = text;
    let (site, player) = played(vec![blueprint_step(7, one(i.json()))]);
    let mut h = items(&site);
    assert_eq!(
        law(Text::Body(&mut h as &mut dyn Blueprints, no(7))),
        Ok(())
    );
    all_played(&player);
}

#[test]
fn markers_laws_over_a_blueprints_body() {
    let good = text_of(&question(7));
    let q = MarkerKind::Question;
    body_law(
        format!("> {good}"),
        laws::markers::a_quoted_marker_is_no_marker,
    );
    body_law(good.replace("turn=2", "turn=x"), |t| {
        laws::markers::a_bad_field_is_unreadable(t, &q)
    });
    body_law(good.replace("turn=2", "turn=02"), |t| {
        laws::markers::leading_zeros_are_unreadable(t, &q)
    });
    let many: Vec<String> = (1..=21).map(|n| n.to_string()).collect();
    let blocked = super::super::words::marker_row_of(&MarkerKind::Blocked).unwrap();
    body_law(
        blocked.open.replace("{by}", &many.join(",")),
        laws::markers::a_list_over_its_limit_is_unreadable,
    );
    let row = super::super::words::marker_row_of(&q).unwrap();
    let bare = good
        .strip_prefix(&row.open[..row.open.find(row.word).unwrap()])
        .and_then(|b| b.strip_suffix(" -->"))
        .unwrap()
        .to_owned();
    body_law(format!("Please {bare}"), |t| {
        laws::markers::a_bare_marker_is_bare(t, &q, Some(&question(7)))
    });
    body_law(
        format!("about {} today", row.word),
        laws::markers::words_without_a_field_are_prose,
    );
    let bad = good.replace("turn=2", "turn=x");
    let unreadable = Marker::Unreadable { kind: q.clone() };
    body_law(format!("{bad}\n{good}\n{bad}"), |t| {
        laws::markers::markers_keep_their_order(t, &[unreadable.clone(), question(7), unreadable])
    });
    body_law(text_of(&question(8)), |t| {
        laws::markers::another_items_marker_does_not_read(t, &q)
    });
    let block = super::super::words::marker_row_of(&MarkerKind::LastAttempt).unwrap();
    body_law(
        format!("{}\nnote", block.open.replace("{base}", &"b".repeat(64))),
        |t| laws::markers::a_block_without_its_close_is_unreadable(t, &MarkerKind::LastAttempt),
    );
}

/// Change `no` of this project, merged, nested as a closer.
fn merged_closer(no: u64) -> String {
    super::board::ours_closer(&super::code_host_reads::pr(no, "MERGED", &[], "null"))
}

/// Ticket 7 closed by merged change 21 (and a commit after it), ticket 8
/// open: `several_with_closers` lists 7's merged change as `closed_since`
/// does, and none of 8's.
#[test]
fn tickets_several_lists_merged_as_closed_since() {
    let closes = vec![event(
        "ClosedEvent",
        T2,
        Some(&user("alice", 101)),
        r#""stateReason":"COMPLETED","closer":{"__typename":"Commit","oid":"abc1234"}"#,
    )];
    let closed = Issue::new(7).closed("COMPLETED", closes);
    let open = Issue::new(8);
    let since = tehas_ports::At::new(0);
    let (site, player) = played(vec![
        step(
            closed_since_ask(since, None),
            ok(closed_page(&[(&closed, vec![merged_closer(21)])])),
        ),
        step(
            body(&several_question(2, true), &numbers(&[7, 8])),
            ok(data(format!(
                r#"{{"k0":{},"k1":{}}}"#,
                closed.json_with_closers(&[merged_closer(21)]),
                open.json_with_closers(&[])
            ))),
        ),
    ]);
    let mut h = items(&site);
    assert_eq!(
        laws::tickets::several_lists_merged_as_closed_since(
            &mut h,
            &[key(7), key(8)],
            Bound::new(10).unwrap()
        ),
        Ok(())
    );
    all_played(&player);
}

/// Ticket 7 holds ticket 8 as its part: every read that builds a digest
/// names 8's parent as `parts` does, `recently_closed` refusing.
#[test]
fn tickets_every_digest_answers_parent_or_refuses() {
    let mut parent = Issue::new(7);
    parent.parts = vec![(8, "OPEN")];
    let mut part = Issue::new(8);
    part.parent = Some(7);
    let both = [parent.clone(), part.clone()];
    let ten = Bound::new(10).unwrap();
    let since = tehas_ports::At::new(0);
    let mut steps = Vec::new();
    for i in &both {
        steps.push(step(
            body(&of_item("", &parts_fields()), &vars(Some(i.number), None)),
            ok(one(i.json())),
        ));
    }
    for i in &both {
        steps.push(ticket_step(i.number, None, i));
        steps.push(ticket_step(i.number, Some(Window::Whole(ALL_MAX)), i));
    }
    steps.push(step(
        body(&several_question(2, false), &numbers(&[7, 8])),
        ok(data(format!(
            r#"{{"k0":{},"k1":{}}}"#,
            parent.json(),
            part.json()
        ))),
    ));
    steps.push(step(
        body(&several_question(2, true), &numbers(&[7, 8])),
        ok(data(format!(
            r#"{{"k0":{},"k1":{}}}"#,
            parent.json_with_closers(&[]),
            part.json_with_closers(&[])
        ))),
    ));
    steps.push(list_step(&Filter::default(), &both));
    let every = narrow(&Filter::default()).unwrap();
    let mut recent_vars = vars(None, Some(None));
    recent_vars.extend(every.vars());
    steps.push(step(
        body(&recent_question(&every), &recent_vars),
        ok(issues_answer(&both)),
    ));
    steps.push(step(closed_since_ask(since, None), ok(closed_page(&[]))));
    let mut delta_vars = vars(None, None);
    delta_vars.push(("since", Var::Null));
    delta_vars.push(("cursor", Var::Null));
    steps.push(step(
        body(&issues_question(), &delta_vars),
        ok(data(format!(
            r#"{{"issues":{{"pageInfo":{},"nodes":[{},{}]}}}}"#,
            info(None, None),
            parent.json(),
            part.json()
        ))),
    ));
    for i in &both {
        let q = query(super::REPO, &words_of(&i.title), Within::Titles, None).unwrap();
        steps.push(step(
            body(
                &search_question(),
                &[
                    ("q", Var::Text(q)),
                    ("first", Var::Int(11)),
                    ("cursor", Var::Null),
                ],
            ),
            ok(format!(
                r#"{{"data":{{"search":{{"pageInfo":{},"nodes":[{}]}}}}}}"#,
                info(None, None),
                i.json()
            )),
        ));
    }
    let (site, player) = played(steps);
    let mut h = items(&site);
    assert_eq!(
        laws::tickets::every_digest_answers_parent_or_refuses(
            &mut h,
            &[key(7), key(8)],
            since,
            ten
        ),
        Ok(())
    );
    all_played(&player);
}

/// The answer of a question of the issues, whole on one page.
fn issues_answer(issues: &[Issue]) -> String {
    let nodes: Vec<String> = issues.iter().map(Issue::json).collect();
    data(format!(
        r#"{{"issues":{{"totalCount":{},"pageInfo":{},"nodes":[{}]}}}}"#,
        issues.len(),
        info(None, None),
        nodes.join(",")
    ))
}
