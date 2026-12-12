//! The tickets port's reads over played answers: what each answers, from
//! how many questions, and how each failure is named.

use std::num::{NonZeroU32, NonZeroU64};
use std::time::{Duration, Instant};

use tehas_ports::{
    ALL_MAX, Act, Blocker, BlockerState, Bound, CloseReason, Closer, Depth, Filter, Happened,
    HappenedKind, Item, KeyText, Kind, Mark, MarkId, Outcome, Part, Passing, Pool, Ref, Refusal,
    Sent, State, TargetId, TicketKey, TicketState, Tickets, Unread, Window,
};

use super::super::issue_reads::{of_item, of_items};
use super::super::tickets::{
    MARKS, TARGETS, history_question, list_question, narrow, several_question, ticket_question,
};
use super::super::wire::Fault;
use super::super::words::mark_name;
use super::issues::*;
use tehas_ports::Site as _;

fn key(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

fn n(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

fn approve() -> String {
    mark_name(&Mark::Act(Act::Approve))
}

fn running() -> String {
    mark_name(&Mark::State(State::Running))
}

/// The question `ticket` asks of `number` at `window`.
fn ticket_ask(number: u64, window: Option<Window>) -> String {
    let cursor = window.map(|_| None);
    body(&ticket_question(window), &vars(Some(number), cursor))
}

/// Ticket 7: labels, a milestone, parts and blockers, a history.
fn seven() -> Issue {
    let mut i = Issue::new(7);
    i.labels = vec![
        ("LA_approve".to_owned(), approve()),
        ("LA_bug".to_owned(), "bug".to_owned()),
        ("LA_bad".to_owned(), "a#b".to_owned()),
    ];
    i.milestone = Some((3, "v2.0"));
    i.parent = Some(2);
    i.kind = Some("Bug");
    i.assignees = vec![user("worker", 21)];
    i.parts = vec![(8, "OPEN"), (9, "CLOSED")];
    i.blockers = vec![(5, "OPEN")];
    i.mentions = vec![40, 40, 41];
    i.events = vec![
        event(
            "LabeledEvent",
            T0,
            Some(&user("alice", 101)),
            &label("LA_bug", "bug"),
        ),
        event(
            "LabeledEvent",
            T1,
            Some(&bot("tehas-bot", 900)),
            &label("LA_approve", &approve()),
        ),
        event(
            "UnlabeledEvent",
            T1,
            Some(&bot("tehas-bot", 900)),
            &label("LA_bug", "bug"),
        ),
        event(
            "MilestonedEvent",
            T1,
            Some(&user("alice", 101)),
            r#""milestoneTitle":"v2.0""#,
        ),
        event(
            "RenamedTitleEvent",
            T2,
            None,
            r#""previousTitle":"old","currentTitle":"Ticket 7""#,
        ),
    ];
    i
}

#[test]
fn a_ticket_at_cut_is_one_question_with_parts_and_blockers_whole() {
    let (site, player) = played(vec![step(ticket_ask(7, None), ok(one(seven().json())))]);
    let t = items(&site)
        .ticket(&key(7), Depth::Cut { notes: 0 }, None)
        .expect("the ticket");
    all_played(&player);
    let d = &t.digest;
    assert_eq!(d.title, "Ticket 7");
    assert_eq!(d.state, TicketState::Open);
    assert_eq!(d.kind, Some(Kind::Bug));
    // A label no mark can have is left out; a project's own is its name.
    assert_eq!(d.marks.len(), 2);
    assert!(d.marks.contains(&Mark::Act(Act::Approve)));
    assert_eq!(d.target.as_ref().map(|t| t.id.as_str()), Some("3"));
    assert_eq!(d.parent, Some(Ref::Here(key(2))));
    assert_eq!(d.author.as_ref().map(|a| a.login.as_str()), Some("filer"));
    assert_eq!(
        t.parts,
        vec![
            Part::new(Ref::Here(key(8)), true),
            Part::new(Ref::Here(key(9)), false)
        ]
    );
    assert_eq!(
        t.blockers,
        vec![Blocker::new(
            Ref::Here(Item::Ticket(key(5))),
            BlockerState::Open
        )]
    );
    assert_eq!(t.assignees.len(), 1);
    assert_eq!(t.mentioned_by.len(), 2, "each change once");
    assert!(
        t.history.items.is_empty() && t.history.more,
        "Cut takes no history"
    );
    assert_eq!(t.closed, None);
    assert_eq!(site.meter()[0].pool, Pool::Priced);
    assert_eq!(site.meter()[0].calls, 1);
}

#[test]
fn ticket_and_history_come_from_one_mapping() {
    let whole = Window::Whole(ALL_MAX);
    let answer = one(seven().json());
    let (site, player) = played(vec![
        step(ticket_ask(7, Some(whole)), ok(answer.clone())),
        step(
            body(&history_question(None, whole), &vars(Some(7), Some(None))),
            ok(answer),
        ),
    ]);
    let mut h = items(&site);
    let t = h.ticket(&key(7), Depth::All, None).expect("the ticket");
    let history = h.history(&key(7), whole, None).expect("the history");
    all_played(&player);
    assert_eq!(t.history, history);
    assert_eq!(history.items.len(), 5);
    assert!(!history.more);
    // Oldest first; in one second the addition before the removal.
    assert_eq!(
        history.items[1].what,
        Happened::Marked(Mark::Act(Act::Approve))
    );
    assert!(matches!(history.items[3].what, Happened::Unmarked(_)));
    assert_eq!(
        history.items[2].what,
        Happened::Targeted(Some(TargetId::new("3")))
    );
    assert_eq!(
        history.items[4].by, None,
        "an account that is gone names nobody"
    );
    // The bot's GraphQL spelling folds to one login, and is no account of ours.
    let by = history.items[1].by.as_ref().unwrap();
    assert_eq!(by.login.as_str(), "tehas-bot");
    assert_eq!(by.kind, tehas_ports::AccountKind::Bot);
}

/// A label that equals a row of tehas's table ignoring ASCII case is read
/// as that row's mark, as the site holds one label per name whatever the
/// case: `Epic` reads as tehas's epic mark, while `epic ` and `epics`,
/// which no row names, stay the project's own marks by their names.
#[test]
fn a_ticket_holding_a_table_label_in_another_case_reads_its_mark() {
    let mut i = Issue::new(7);
    i.labels = vec![
        ("LA_epic".to_owned(), "Epic".to_owned()),
        ("LA_spaced".to_owned(), "epic ".to_owned()),
        ("LA_plural".to_owned(), "epics".to_owned()),
    ];
    let (site, player) = played(vec![step(ticket_ask(7, None), ok(one(i.json())))]);
    let t = items(&site)
        .ticket(&key(7), Depth::Cut { notes: 0 }, None)
        .expect("the ticket");
    all_played(&player);
    assert_eq!(
        t.digest.marks,
        [
            Mark::Epic,
            Mark::Project(tehas_ports::MarkName::new("epic ").unwrap()),
            Mark::Project(tehas_ports::MarkName::new("epics").unwrap()),
        ]
    );
}

/// The same read of a timeline: a label event naming a row of the table
/// in another case is that row's mark, and a name no row names stays a
/// project's mark by its own name.
#[test]
fn a_timeline_event_of_a_table_label_in_another_case_reads_its_mark() {
    let mut i = Issue::new(7);
    let alice = user("alice", 101);
    i.events = vec![
        event("LabeledEvent", T0, Some(&alice), &label("LA_epic", "Epic")),
        event(
            "LabeledEvent",
            T1,
            Some(&alice),
            &label("LA_spaced", "epic "),
        ),
        event(
            "LabeledEvent",
            T2,
            Some(&alice),
            &label("LA_plural", "epics"),
        ),
    ];
    let whole = Window::Whole(ALL_MAX);
    let answer = one(i.json());
    let (site, player) = played(vec![
        step(ticket_ask(7, Some(whole)), ok(answer.clone())),
        step(
            body(&history_question(None, whole), &vars(Some(7), Some(None))),
            ok(answer),
        ),
    ]);
    let mut h = items(&site);
    h.ticket(&key(7), Depth::All, None).expect("the ticket");
    let history = h.history(&key(7), whole, None).expect("the history");
    all_played(&player);
    let whats: Vec<Happened> = history.items.iter().map(|e| e.what.clone()).collect();
    assert_eq!(
        whats,
        [
            Happened::Marked(Mark::Epic),
            Happened::Marked(Mark::Project(tehas_ports::MarkName::new("epic ").unwrap())),
            Happened::Marked(Mark::Project(tehas_ports::MarkName::new("epics").unwrap())),
        ]
    );
}

#[test]
fn a_ticket_at_every_depth_holds_the_same_parts_and_blockers() {
    let last = Window::Last(n(2));
    let answer = one(seven().json());
    let (site, player) = played(vec![
        step(ticket_ask(7, None), ok(answer.clone())),
        step(ticket_ask(7, Some(last)), ok(answer.clone())),
        step(ticket_ask(7, Some(Window::Whole(ALL_MAX))), ok(answer)),
    ]);
    let mut h = items(&site);
    let cut = h.ticket(&key(7), Depth::Cut { notes: 3 }, None).unwrap();
    let last_two = h
        .ticket(&key(7), Depth::Last { notes: n(2) }, None)
        .unwrap();
    let all = h.ticket(&key(7), Depth::All, None).unwrap();
    all_played(&player);
    for t in [&last_two, &all] {
        assert_eq!(t.parts, cut.parts);
        assert_eq!(t.blockers, cut.blockers);
    }
    assert_eq!(last_two.history.items.len(), 2);
    assert!(last_two.history.more);
    assert_eq!(last_two.history.items[..], all.history.items[3..]);
}

#[test]
fn parts_past_one_page_are_cut_never_short() {
    let mut i = seven();
    i.parts = (100..200).map(|n| (n, "OPEN")).collect();
    i.parts_total = Some(101);
    let (site, _) = played(vec![step(ticket_ask(7, None), ok(one(i.json())))]);
    let t = items(&site).ticket(&key(7), Depth::Cut { notes: 0 }, None);
    assert_eq!(t.map(|_| ()), Err(Outcome::Unread(Unread::Cut)));
}

#[test]
fn a_closed_ticket_names_its_closer_and_close() {
    let closes = vec![event(
        "ClosedEvent",
        T2,
        Some(&user("alice", 101)),
        &format!(
            r#""stateReason":"COMPLETED","closer":{{"__typename":"PullRequest","number":40,"merged":true,"repository":{{"nameWithOwner":"{}"}}}}"#,
            super::REPO
        ),
    )];
    let i = Issue::new(7).closed("COMPLETED", closes);
    let (site, _) = played(vec![step(ticket_ask(7, None), ok(one(i.json())))]);
    let t = items(&site)
        .ticket(&key(7), Depth::Cut { notes: 0 }, None)
        .unwrap();
    assert_eq!(t.digest.state, TicketState::Closed(CloseReason::Done));
    assert_eq!(
        t.closer,
        Some(Closer::Change {
            no: tehas_ports::ChangeNo::new(40).unwrap(),
            merged: true
        })
    );
    assert!(t.closed.is_some());
}

#[test]
fn a_ticket_text_is_cut_on_a_character_after_its_markers_are_read() {
    let mut i = Issue::new(7);
    i.body = "\u{e4}".repeat(300);
    let (site, _) = played(vec![step(ticket_ask(7, None), ok(one(i.json())))]);
    let t = items(&site)
        .ticket(&key(7), Depth::Cut { notes: 0 }, None)
        .unwrap();
    assert_eq!(t.text.chars().count(), 200);
    // The revision is the text as GitHub holds it, not as cut.
    let (site, _) = played(vec![step(
        ticket_ask(7, Some(Window::Whole(ALL_MAX))),
        ok(one(i.json())),
    )]);
    let whole = items(&site).ticket(&key(7), Depth::All, None).unwrap();
    assert_eq!(whole.digest.revision, t.digest.revision);
}

#[test]
fn a_revision_moves_with_the_title_or_the_text_and_not_with_marks() {
    let digest = |i: Issue| {
        let (site, _) = played(vec![step(ticket_ask(7, None), ok(one(i.json())))]);
        items(&site)
            .ticket(&key(7), Depth::Cut { notes: 0 }, None)
            .unwrap()
            .digest
            .revision
    };
    let base = digest(Issue::new(7));
    let mut marked = Issue::new(7);
    marked.labels = vec![("LA_bug".to_owned(), "bug".to_owned())];
    assert_eq!(digest(marked), base);
    let mut retitled = Issue::new(7);
    retitled.title = "Another".to_owned();
    assert_ne!(digest(retitled), base);
    let mut edited = Issue::new(7);
    edited.body = "Other words.".to_owned();
    assert_ne!(digest(edited), base);
}

#[test]
fn a_pull_requests_number_is_no_ticket_and_nothing_more_is_asked() {
    let (site, player) = played(vec![step(ticket_ask(40, None), ok(one(pull(40))))]);
    let t = items(&site).ticket(&key(40), Depth::Cut { notes: 0 }, None);
    assert_eq!(t.map(|_| ()), Err(Outcome::NotFound));
    all_played(&player);
}

#[test]
fn an_answer_for_another_repository_or_number_is_inconsistent() {
    let mut other = Issue::new(7);
    other.repo = "acme/other".to_owned();
    let (site, _) = played(vec![
        step(ticket_ask(7, None), ok(one(other.json()))),
        step(ticket_ask(7, None), ok(one(Issue::new(8).json()))),
    ]);
    let mut h = items(&site);
    for _ in 0..2 {
        let t = h.ticket(&key(7), Depth::Cut { notes: 0 }, None);
        assert_eq!(t.map(|_| ()), Err(Outcome::Unread(Unread::Inconsistent)));
    }
}

#[test]
fn a_key_of_another_tracker_is_not_found_with_nothing_asked() {
    let (site, player) = played(Vec::new());
    let k = TicketKey::Key(KeyText::new("ABC-1").unwrap());
    let t = items(&site).ticket(&k, Depth::All, None);
    assert_eq!(t.map(|_| ()), Err(Outcome::NotFound));
    all_played(&player);
}

#[test]
fn every_failure_on_the_first_question_is_its_outcome() {
    let reset = net::now() + 600;
    let spent_headers = [
        ("x-ratelimit-remaining", "0".to_owned()),
        ("x-ratelimit-reset", reset.to_string()),
    ];
    let partial = r#"{"data":{"repository":{"issueOrPullRequest":null}},"errors":[{"type":"FORBIDDEN","message":"no"}]}"#;
    let server = Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    };
    let cases = vec![
        (
            status(401, r#"{"message":"Bad credentials"}"#),
            Outcome::SignedOut,
        ),
        (
            status(
                403,
                r#"{"message":"Resource not accessible by integration"}"#,
            ),
            Outcome::Forbidden,
        ),
        (
            with_headers(
                403,
                r#"{"message":"API rate limit exceeded"}"#,
                &spent_headers,
            ),
            Outcome::Spent {
                pool: Pool::Priced,
                until: tehas_ports::At::new(reset),
            },
        ),
        (status(404, r#"{"message":"Not Found"}"#), Outcome::NotFound),
        (
            status(410, r#"{"message":"Issues are disabled"}"#),
            Outcome::NotFound,
        ),
        (status(502, ""), server.clone()),
        (
            fault(Fault::Late),
            Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::Maybe,
            },
        ),
        (
            ok("{\"data\":".to_owned()),
            Outcome::Unread(Unread::Malformed),
        ),
        (ok(partial.to_owned()), Outcome::Forbidden),
        (
            ok(r#"{"data":null,"errors":[{"type":"NOT_FOUND","message":"x"}]}"#.to_owned()),
            Outcome::NotFound,
        ),
    ];
    for (heard, want) in cases {
        let (site, player) = played(vec![step(ticket_ask(7, None), heard)]);
        let got = items(&site).ticket(&key(7), Depth::Cut { notes: 0 }, None);
        assert_eq!(got.map(|_| ()), Err(want.clone()), "{want:?}");
        all_played(&player);
    }
}

#[test]
fn a_429_is_spent_and_holds_the_next_call() {
    let (site, player) = played(vec![step(ticket_ask(7, None), status(429, ""))]);
    let mut h = items(&site);
    let first = h.ticket(&key(7), Depth::Cut { notes: 0 }, None);
    assert!(matches!(
        first,
        Err(Outcome::Spent {
            pool: Pool::Priced,
            ..
        })
    ));
    let second = h.ticket(&key(7), Depth::Cut { notes: 0 }, None);
    assert_eq!(
        first.map(|_| ()),
        second.map(|_| ()),
        "held, with no request"
    );
    all_played(&player);
}

#[test]
fn a_failure_on_a_later_page_of_history_is_its_outcome() {
    let mut i = seven();
    i.events_info = info(Some("e1"), None);
    let whole = Window::Whole(ALL_MAX);
    for (heard, want) in [
        (status(401, ""), Outcome::SignedOut),
        (
            status(502, ""),
            Outcome::Unavailable {
                why: Passing::Server,
                sent: Sent::Maybe,
            },
        ),
        (ok("[".to_owned()), Outcome::Unread(Unread::Malformed)),
    ] {
        let (site, player) = played(vec![
            step(
                body(&history_question(None, whole), &vars(Some(7), Some(None))),
                ok(one(i.json())),
            ),
            step(
                body(
                    &history_question(None, whole),
                    &vars(Some(7), Some(Some("e1"))),
                ),
                heard,
            ),
        ]);
        let got = items(&site).history(&key(7), whole, None);
        assert_eq!(got.map(|_| ()), Err(want));
        all_played(&player);
    }
}

#[test]
fn a_call_past_the_deadline_is_not_sent_and_times_out() {
    let (site, player) = played(Vec::new());
    let mut h = items_until(&site, Instant::now() - Duration::from_secs(1));
    let timeout = Err(Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::No,
    });
    assert_eq!(h.ticket(&key(7), Depth::All, None).map(|_| ()), timeout);
    assert_eq!(h.list(&Filter::default(), ALL_MAX).map(|_| ()), timeout);
    assert_eq!(h.several(&[key(7)])[0].1.clone().map(|_| ()), timeout);
    assert_eq!(h.marks(ALL_MAX).map(|_| ()), timeout);
    assert_eq!(h.kinds().map(|_| ()), timeout);
    all_played(&player);
    assert!(site.meter().is_empty());
}

#[test]
fn history_takes_the_kinds_asked_and_the_newest_n() {
    let only = [HappenedKind::Unmarked];
    let last = Window::Last(n(1));
    let (site, player) = played(vec![step(
        body(
            &history_question(Some(&only), last),
            &vars(Some(7), Some(None)),
        ),
        ok(one(seven().json())),
    )]);
    let got = items(&site).history(&key(7), last, Some(&only)).unwrap();
    all_played(&player);
    assert_eq!(got.items.len(), 1);
    assert!(!got.more, "one removal of that kind");
    assert!(matches!(got.items[0].what, Happened::Unmarked(_)));
}

#[test]
fn a_history_past_its_bound_is_cut() {
    let whole = Window::Whole(Bound::new(4).unwrap());
    let (site, _) = played(vec![step(
        body(&history_question(None, whole), &vars(Some(7), Some(None))),
        ok(one(seven().json())),
    )]);
    let got = items(&site).history(&key(7), whole, None);
    assert_eq!(got.map(|_| ()), Err(Outcome::Unread(Unread::Cut)));
}

#[test]
fn marks_name_each_labels_node_id_and_trust_no_name_alone() {
    // A label with the approval's name and another id than any pin: the
    // id answered is the label's own, never one made from its name.
    let labels = format!(
        r#"{{"labels":{{"totalCount":3,"pageInfo":{},"nodes":[{{"id":"LA_other","name":"{}"}},{{"id":"LA_bug","name":"bug"}},{{"id":"LA_x","name":"a#b"}}]}}}}"#,
        info(None, None),
        approve()
    );
    let mut i = Issue::new(7);
    i.events = vec![event(
        "LabeledEvent",
        T0,
        Some(&user("alice", 101)),
        &label("LA_other", &approve()),
    )];
    let only = [HappenedKind::Marked];
    let whole = Window::Whole(ALL_MAX);
    let (site, player) = played(vec![
        step(body(MARKS, &vars(None, Some(None))), ok(data(labels))),
        step(
            body(
                &history_question(Some(&only), whole),
                &vars(Some(7), Some(None)),
            ),
            ok(one(i.json())),
        ),
    ]);
    let mut h = items(&site);
    let marks = h.marks(ALL_MAX).unwrap().into_items();
    let history = h.history(&key(7), whole, Some(&only)).unwrap();
    all_played(&player);
    assert_eq!(marks.len(), 2, "a name no mark can have is left out");
    assert_eq!(marks[0].mark, Mark::Act(Act::Approve));
    assert_eq!(marks[0].id, MarkId::new("LA_other"));
    assert_eq!(history.items[0].mark_id, Some(MarkId::new("LA_other")));
}

#[test]
fn several_answers_each_key_alone_from_one_question() {
    let numbers = [7, 8, 40];
    let answer = format!(
        r#"{{"data":{{"repository":{{"k0":{},"k1":null,"k2":{}}}}},"errors":[{{"type":"NOT_FOUND","path":["repository","k1"],"message":"no"}}]}}"#,
        seven().json(),
        pull(40)
    );
    let (site, player) = played(vec![step(
        body(
            &several_question(3, false),
            &super::issues::numbers(&numbers),
        ),
        ok(answer),
    )]);
    let other = TicketKey::Key(KeyText::new("ABC-1").unwrap());
    let keys = [key(40), key(7), other.clone(), key(8)];
    let got = items(&site).several(&keys);
    all_played(&player);
    assert_eq!(got.len(), 4);
    assert_eq!(got[0].1.clone().map(|_| ()), Err(Outcome::NotFound));
    assert_eq!(got[1].1.as_ref().unwrap().title, "Ticket 7");
    assert_eq!(got[2], (other, Err(Outcome::NotFound)));
    assert_eq!(got[3].1.clone().map(|_| ()), Err(Outcome::NotFound));
}

#[test]
fn several_fails_every_key_on_any_other_error() {
    let answer = r#"{"data":{"repository":{"k0":null}},"errors":[{"type":"FORBIDDEN","path":["repository","k0"],"message":"no"}]}"#;
    let (site, _) = played(vec![step(
        body(&several_question(1, false), &super::issues::numbers(&[7])),
        ok(answer.to_owned()),
    )]);
    let got = items(&site).several(&[key(7)]);
    assert_eq!(got[0].1.clone().map(|_| ()), Err(Outcome::Forbidden));
}

#[test]
fn several_with_closers_carries_each_closer() {
    let closes = vec![event(
        "ClosedEvent",
        T2,
        Some(&user("alice", 101)),
        r#""stateReason":"NOT_PLANNED","closer":null"#,
    )];
    let answer = data(format!(
        r#"{{"k0":{},"k1":{}}}"#,
        Issue::new(7)
            .closed("NOT_PLANNED", closes)
            .json_with_closers(&[]),
        Issue::new(8).json_with_closers(&[])
    ));
    let (site, player) = played(vec![step(
        body(&several_question(2, true), &super::issues::numbers(&[7, 8])),
        ok(answer),
    )]);
    let got = items(&site).several_with_closers(&[key(7), key(8)]);
    all_played(&player);
    let seven = got[0].1.as_ref().unwrap();
    assert_eq!(
        seven.digest.state,
        TicketState::Closed(CloseReason::NotPlanned)
    );
    assert!(matches!(&seven.closer, Some(Closer::Account(a)) if a.login.as_str() == "alice"));
    assert_eq!(got[1].1.as_ref().unwrap().closer, None);
}

#[test]
fn what_is_and_what_are_tell_a_ticket_from_a_change() {
    let (site, player) = played(vec![
        step(
            body(&of_item("", ""), &vars(Some(40), None)),
            ok(one(pull(40))),
        ),
        step(
            body(&of_items(2, ""), &super::issues::numbers(&[7, 40])),
            ok(data(format!(
                r#"{{"k0":{},"k1":{}}}"#,
                Issue::new(7).json(),
                pull(40)
            ))),
        ),
    ]);
    let mut h = items(&site);
    let one_item = h.what_is(NonZeroU64::new(40).unwrap()).unwrap();
    assert_eq!(
        one_item,
        Item::Change(tehas_ports::ChangeNo::new(40).unwrap())
    );
    let both = h.what_are(&[NonZeroU64::new(7).unwrap(), NonZeroU64::new(40).unwrap()]);
    all_played(&player);
    assert_eq!(both[0].1, Ok(Item::Ticket(key(7))));
    assert!(matches!(both[1].1, Ok(Item::Change(_))));
}

/// A page of the project's issues.
fn issues_page(issues: &[Issue], next: Option<&str>, total: usize) -> String {
    let nodes: Vec<String> = issues.iter().map(Issue::json).collect();
    data(format!(
        r#"{{"issues":{{"totalCount":{total},"pageInfo":{},"nodes":[{}]}}}}"#,
        info(next, None),
        nodes.join(",")
    ))
}

#[test]
fn list_reads_every_page_and_holds_each_ticket_to_the_filter() {
    let mut a = Issue::new(1);
    a.labels = vec![("LA_approve".to_owned(), approve())];
    let mut b = Issue::new(2);
    b.labels = vec![("LA_run".to_owned(), running())];
    let c = Issue::new(3);
    let filter = Filter {
        carrying_any: vec![Mark::Act(Act::Approve), Mark::State(State::Running)],
        ..Filter::default()
    };
    let question = list_question(&narrow(&filter).unwrap());
    let (site, player) = played(vec![
        step(
            body(&question, &vars(None, Some(None))),
            ok(issues_page(&[a, b.clone()], Some("c1"), 3)),
        ),
        step(
            body(&question, &vars(None, Some(Some("c1")))),
            ok(issues_page(&[c], None, 3)),
        ),
    ]);
    let got = items(&site).list(&filter, ALL_MAX).unwrap().into_items();
    all_played(&player);
    let keys: Vec<_> = got.iter().map(|d| d.key.clone()).collect();
    assert_eq!(keys, vec![key(1), key(2)]);
}

#[test]
fn a_list_past_its_bound_is_cut_and_a_mark_with_no_label_refused() {
    let question = list_question(&narrow(&Filter::default()).unwrap());
    let (site, player) = played(vec![step(
        body(&question, &vars(None, Some(None))),
        ok(issues_page(&[Issue::new(1), Issue::new(2)], Some("c1"), 3)),
    )]);
    let mut h = items(&site);
    let got = h.list(&Filter::default(), Bound::new(1).unwrap());
    assert_eq!(got.map(|_| ()), Err(Outcome::Unread(Unread::Cut)));
    all_played(&player);
    let unknown = Filter {
        carrying: vec![Mark::Unknown],
        ..Filter::default()
    };
    let got = h.list(&unknown, ALL_MAX);
    assert_eq!(got.map(|_| ()), Err(Outcome::Refused(Refusal::Invalid)));
}

#[test]
fn targets_carry_the_milestone_number_and_their_counts() {
    let milestones = format!(
        r#"{{"milestones":{{"totalCount":2,"pageInfo":{},"nodes":[{{"number":3,"title":"v2.0","dueOn":"{T2}","createdAt":"{T0}","state":"OPEN","open":{{"totalCount":4}},"closed":{{"totalCount":6}}}},{{"number":5,"title":"v1.9","dueOn":null,"createdAt":"{T0}","state":"CLOSED","open":{{"totalCount":0}},"closed":{{"totalCount":2}}}}]}}}}"#,
        info(None, None)
    );
    let (site, player) = played(vec![step(
        body(TARGETS, &vars(None, Some(None))),
        ok(data(milestones)),
    )]);
    let got = items(&site).targets(ALL_MAX).unwrap().into_items();
    all_played(&player);
    // The TargetId encoding is pinned: the milestone's number, as text.
    assert_eq!(got[0].id, TargetId::new("3"));
    assert_eq!(
        (got[0].open, got[0].open_count, got[0].closed_count),
        (true, 4, 6)
    );
    assert!(got[0].due.is_some());
    assert_eq!((got[1].id.as_str(), got[1].open), ("5", false));
}

#[test]
fn notes_are_the_blueprints_comments_so_a_ticket_has_none() {
    let (site, player) = played(vec![
        step(
            body(&of_item("", ""), &vars(Some(7), None)),
            ok(one(Issue::new(7).json())),
        ),
        step(
            body(&of_item("", ""), &vars(Some(40), None)),
            ok(one(pull(40))),
        ),
    ]);
    let mut h = items(&site);
    let notes = h.notes(&key(7), Window::Whole(ALL_MAX)).unwrap();
    assert!(notes.items.is_empty() && !notes.more);
    let pr = h.notes(&key(40), Window::Whole(ALL_MAX));
    assert_eq!(pr.map(|_| ()), Err(Outcome::NotFound));
    all_played(&player);
}

#[test]
fn a_new_ticket_link_fills_in_its_title_and_text() {
    let (site, _) = played(Vec::new());
    let h = items(&site);
    let link = h.new_ticket_link("A bug", "It breaks");
    assert_eq!(
        link.as_str(),
        format!("{WEB}/issues/new?title=A%20bug&body=It%20breaks")
    );
    let long = h.new_ticket_link("A bug", &"x".repeat(9000));
    assert_eq!(long.as_str(), format!("{WEB}/issues/new?title=A%20bug"));
}

// ----- the merged changes that close a ticket, and `closed_since` -----

/// Change `no` of this project, merged, nested as a closer.
fn merged_closer(no: u64) -> String {
    super::board::ours_closer(&super::code_host_reads::pr(no, "MERGED", &[], "null"))
}

fn merged_nos(merged: &[tehas_ports::ChangeDigest]) -> Vec<u64> {
    merged.iter().map(|c| c.no.get()).collect()
}

#[test]
fn several_with_closers_lists_the_merged_changes_of_this_project() {
    let open_pr = super::board::ours_closer(&super::code_host_reads::pr(22, "OPEN", &[], "null"));
    let elsewhere =
        super::board::closer_of(&super::code_host_reads::pr(23, "MERGED", &[], "null"), 999);
    let answer = data(format!(
        r#"{{"k0":{},"k1":{}}}"#,
        Issue::new(7)
            .closed("COMPLETED", Vec::new())
            .json_with_closers(&[merged_closer(21), open_pr, elsewhere]),
        Issue::new(8).json_with_closers(&[merged_closer(24)])
    ));
    let (site, player) = played(vec![step(
        body(&several_question(2, true), &super::issues::numbers(&[7, 8])),
        ok(answer),
    )]);
    let got = items(&site).several_with_closers(&[key(7), key(8)]);
    all_played(&player);
    assert_eq!(merged_nos(&got[0].1.as_ref().unwrap().merged), [21]);
    // An open ticket lists none, whatever GitHub nests.
    assert!(got[1].1.as_ref().unwrap().merged.is_empty());
}

/// T1 in seconds.
const SINCE: i64 = 1_767_225_600 + 86_400;

#[test]
fn closed_since_reads_each_close_with_its_closer_parts_and_merged_changes() {
    let since = tehas_ports::At::new(SINCE);
    let closes = vec![event(
        "ClosedEvent",
        T2,
        Some(&user("alice", 101)),
        r#""stateReason":"COMPLETED","closer":{"__typename":"Commit","oid":"abc1234"}"#,
    )];
    let mut six = Issue::new(6).closed("COMPLETED", closes);
    six.parts = vec![(9, "OPEN"), (10, "CLOSED")];
    let five = Issue::new(5).closed("NOT_PLANNED", Vec::new());
    let mut before = Issue::new(4).closed("COMPLETED", Vec::new());
    before.closed_at = Some(T0);
    // Newest updated first, as GitHub reads them.
    let page = closed_page(&[
        (&six, vec![merged_closer(21)]),
        (&five, Vec::new()),
        (&before, vec![merged_closer(22)]),
    ]);
    let (site, player) = played(vec![step(closed_since_ask(since, None), ok(page))]);
    let got = items(&site)
        .closed_since(&Filter::default(), since, Bound::new(10).unwrap())
        .unwrap();
    all_played(&player);
    let got = got.into_items();
    // In list order, the one closed before the window left out.
    assert_eq!(
        got.iter().map(|c| c.digest.key.clone()).collect::<Vec<_>>(),
        [key(5), key(6)]
    );
    assert_eq!(got[1].closed.secs(), SINCE + 86_400);
    assert!(matches!(&got[1].closer, Some(Closer::Commit(_))));
    assert_eq!(got[1].part_count, 2);
    assert_eq!(merged_nos(&got[1].merged), [21]);
    assert!(got[0].merged.is_empty());
}

#[test]
fn closed_since_holds_the_marks_and_its_bound() {
    let since = tehas_ports::At::new(SINCE);
    let mut five = Issue::new(5).closed("COMPLETED", Vec::new());
    five.labels = vec![("LA_approve".to_owned(), approve())];
    let six = Issue::new(6).closed("COMPLETED", Vec::new());
    let page = closed_page(&[(&five, Vec::new()), (&six, Vec::new())]);
    let (site, player) = played(vec![
        step(closed_since_ask(since, None), ok(page.clone())),
        step(closed_since_ask(since, None), ok(page)),
    ]);
    let filter = Filter {
        carrying: vec![Mark::Act(Act::Approve)],
        ..Filter::default()
    };
    let one = Bound::new(1).unwrap();
    let marked = items(&site).closed_since(&filter, since, one).unwrap();
    assert_eq!(marked.into_items()[0].digest.key, key(5));
    let all = items(&site).closed_since(&Filter::default(), since, one);
    assert_eq!(all.map(|_| ()), Err(Outcome::Unread(Unread::Cut)));
    all_played(&player);
}

#[test]
fn closed_since_refuses_what_its_read_cannot_ask_and_sends_nothing() {
    let (site, player) = played(Vec::new());
    let since = tehas_ports::At::new(SINCE);
    let ten = Bound::new(10).unwrap();
    let open = Filter {
        open: Some(true),
        ..Filter::default()
    };
    let target = Filter {
        target: Some(TargetId::new("1")),
        ..Filter::default()
    };
    let mut h = items(&site);
    assert_eq!(
        h.closed_since(&open, since, ten).map(|_| ()),
        Err(Outcome::Refused(Refusal::Invalid))
    );
    assert_eq!(
        h.closed_since(&target, since, ten).map(|_| ()),
        Err(Outcome::Refused(Refusal::Unsupported))
    );
    all_played(&player);
}
