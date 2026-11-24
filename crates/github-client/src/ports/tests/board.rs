//! The board's reads over played answers (slice 9): what each answers,
//! from how many questions, one item failing alone, each failure as its
//! named outcome on the first request and a later page, the closing pull
//! requests read apart with the nested fallback, the history per kind,
//! the target join, and the vendored Board laws. Questions are built by
//! the code that asks them; no label, marker or GraphQL text is written
//! here by hand.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use tehas_ports::{
    ALL_MAX, Act, Actor, At, Board, BoardAsk, Bound, ChangeFilter, ChangeStates, Depth, Filter,
    HappenedKind, Mark, MarkName, Marker, MarkerKind, Outcome, Passing, PortName, Sent, TargetId,
    TicketKey, Tickets, Unread, Window, laws,
};

use super::super::board::{
    CLOSERS_IN_LIST, Closers, OPEN_PAGE, Which, Work, closing_question, item_fields, item_question,
    list_question, pull_fields, stamp,
};
use super::super::board_cache::{BoardCache, Clock};
use super::super::issue_reads::{Items, Var, several_vars};
use super::super::marker_text::HOLD;
use super::super::replay::{Exchange, Step};
use super::super::tickets::{TARGETS, history_question, narrow};
use super::super::wire::Fault;
use super::super::words::{mark_name, marker_row_of};
use super::C;
use super::code_host_reads::{changes_q, page, pr, who};
use super::issues::{Issue, Note, T0, T1, T2, info, label, notes_page, user};
use super::reads::{Played, Q, Read, answer, every_failure, ok, ours, played};

/// A clock the test sets, in seconds.
pub(super) struct TestClock(pub(super) AtomicI64);

impl Clock for TestClock {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }

    /// The wall time shown beside a kept answer: the same seconds.
    fn wall(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

impl TestClock {
    pub(super) fn at(t: i64) -> Arc<TestClock> {
        Arc::new(TestClock(AtomicI64::new(t)))
    }

    pub(super) fn set(&self, t: i64) {
        self.0.store(t, Ordering::SeqCst);
    }
}

pub(super) fn n(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

pub(super) fn key(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

pub(super) fn bound(n: u32) -> Bound {
    Bound::new(n).unwrap()
}

/// A cache on its own test clock, at time 0.
pub(super) fn cache() -> (Arc<BoardCache>, Arc<TestClock>) {
    let clock = TestClock::at(0);
    (Arc::new(BoardCache::new(clock.clone())), clock)
}

/// The board's handle of `p` for `by`, with `cache`.
pub(super) fn work_as(p: &Played, by: &Actor, cache: &Arc<BoardCache>) -> Work {
    let h = p
        .site
        .port(
            by,
            C,
            PortName::Board,
            false,
            Instant::now() + Duration::from_secs(60),
        )
        .expect("a board handle");
    Work::new(Items::new(h), Arc::clone(cache))
}

pub(super) fn work(p: &Played) -> Work {
    work_as(p, &ours(), &cache().0)
}

/// The queue's ask: the last five notes and events of each.
pub(super) fn queue_ask() -> BoardAsk {
    BoardAsk::new(Depth::Last { notes: n(5) })
}

pub(super) fn open_which(filter: &Filter) -> Which {
    let mut f = filter.clone();
    f.open = Some(true);
    Which::Open(narrow(&f).expect("a filter GitHub can narrow by"))
}

/// The question of a page of `which` after `after`, as the board asks it.
pub(super) fn list_q(
    which: &Which,
    ask: &BoardAsk,
    closers: Closers,
    counted: bool,
    after: Option<&str>,
) -> Q {
    let question = list_question(which, &item_fields(ask, closers), counted);
    let mut vars: Vec<(&str, Var)> = vec![
        ("owner", Var::Text("acme".to_owned())),
        ("name", Var::Text("web".to_owned())),
        (
            "after",
            after.map_or(Var::Null, |a| Var::Text(a.to_owned())),
        ),
    ];
    if question.contains("$cursor: String") {
        vars.push(("cursor", Var::Null));
    }
    vars.extend(match which {
        Which::Open(n) | Which::Target(n) => n.vars(),
        Which::ClosedSince(s) => vec![("since", Var::Text(s.clone()))],
    });
    Q::Ask(super::super::issue_reads::body(&question, &vars))
}

/// The key of a node in `keys`: its number, filing and close, and how
/// many open pull requests close it when counted.
pub(super) fn key_node(i: &Issue, closers: Option<u64>) -> String {
    let closed = i
        .closed_at
        .map_or("null".to_owned(), |c| format!("\"{c}\""));
    let count = closers.map_or(String::new(), |c| {
        format!(r#","closedByPullRequestsReferences":{{"totalCount":{c}}}"#)
    });
    format!(
        r#"{{"number":{},"createdAt":"{T0}","closedAt":{closed}{count}}}"#,
        i.number
    )
}

/// A page of a list: its nodes as given, and `keys` beside them.
pub(super) fn list_page(
    total: u64,
    next: Option<&str>,
    nodes: &[String],
    keys: &[String],
) -> String {
    let info = match next {
        Some(c) => format!(r#"{{"hasNextPage":true,"endCursor":"{c}"}}"#),
        None => r#"{"hasNextPage":false,"endCursor":null}"#.to_owned(),
    };
    format!(
        r#"{{"data":{{"repository":{{"list":{{"totalCount":{total},"pageInfo":{info},"nodes":[{}]}},"keys":{{"nodes":[{}]}}}}}}}}"#,
        nodes.join(","),
        keys.join(",")
    )
}

/// The page of `issues`, whole, none counted.
pub(super) fn whole_page(issues: &[Issue]) -> String {
    let nodes: Vec<String> = issues.iter().map(Issue::json).collect();
    let keys: Vec<String> = issues.iter().map(|i| key_node(i, None)).collect();
    list_page(issues.len() as u64, None, &nodes, &keys)
}

/// An issue's JSON with more members put in it.
pub(super) fn with(json: &str, members: &str) -> String {
    format!("{},{members}}}", &json[..json.len() - 1])
}

/// A nested closing pull request of this repository: slice 4's node with
/// the repository the nested question asks beside it.
pub(super) fn ours_closer(pr: &str) -> String {
    closer_of(pr, 4242)
}

/// A nested closing pull request of the repository with id `repo`.
pub(super) fn closer_of(pr: &str, repo: u64) -> String {
    with(pr, &format!(r#""repository":{{"databaseId":{repo}}}"#))
}

/// The comment's opening, as the table writes it.
fn marker_open() -> &'static str {
    let row = marker_row_of(&MarkerKind::HoldCleared).unwrap();
    &row.open[..row.open.find(row.word).unwrap()]
}

/// Issue 7, held by a person's 1.0 hold comment, and issue 8, plain.
pub(super) fn seven_and_eight() -> Vec<Issue> {
    let mut seven = Issue::new(7);
    seven.labels = vec![("LA_approve".to_owned(), mark_name(&Mark::Act(Act::Approve)))];
    seven.milestone = Some((3, "v2.0"));
    let hold = format!(
        "{}{HOLD} by=someone -->\nHeld by someone: later",
        marker_open()
    );
    seven.comments = notes_page(1, &[Note::new(70, 7, &hold)], info(None, None));
    seven.events = vec![super::issues::event(
        "LabeledEvent",
        T1,
        Some(&user("someone", 7)),
        &label("LA_approve", &mark_name(&Mark::Act(Act::Approve))),
    )];
    vec![seven, Issue::new(8)]
}

fn open_read(p: &Played) -> Result<(), Outcome> {
    let w = work(p).open_work(&queue_ask(), bound(100))?;
    assert_eq!(w.items.items().len(), 2);
    Ok(())
}

#[test]
fn open_work_is_one_question_a_page_each_item_whole() {
    let issues = seven_and_eight();
    let q = list_q(
        &open_which(&Filter::default()),
        &queue_ask(),
        Closers::None,
        false,
        None,
    );
    let p = played(vec![q.step(ok(&whole_page(&issues)))]);
    let w = work(&p)
        .open_work(&queue_ask(), bound(100))
        .expect("the open work");
    p.all_asked();
    assert_eq!(p.calls(tehas_ports::Pool::Priced), 1, "one question");
    let items = w.items.items();
    assert_eq!(
        items.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
        [key(7), key(8)]
    );
    let seven = items[0].1.as_ref().expect("item 7");
    assert_eq!(seven.ticket.digest.title, "Ticket 7");
    assert!(seven.ticket.digest.marks.contains(&Mark::Act(Act::Approve)));
    assert_eq!(seven.ticket.history.items.len(), 1);
    // Ticket and blueprint are one issue: no notes of the ticket's own.
    assert!(seven.notes.items.is_empty() && !seven.notes.more);
    assert_eq!(seven.blueprints.len(), 1);
    assert_eq!(seven.blueprints[0].no.get(), 7);
    // Not asked: empty, possibly cut.
    assert!(seven.changes.items.is_empty() && seven.changes.more);
    assert!(w.control.is_none());
}

#[test]
fn a_hold_in_a_work_item_reads_typed_through_the_reader() {
    let issues = seven_and_eight();
    let q = list_q(
        &open_which(&Filter::default()),
        &queue_ask(),
        Closers::None,
        false,
        None,
    );
    let p = played(vec![q.step(ok(&whole_page(&issues)))]);
    let w = work(&p).open_work(&queue_ask(), bound(100)).unwrap();
    let seven = w.items.items()[0].1.as_ref().unwrap();
    let note = &seven.ticket_comments().items[0];
    let held = Marker::Project {
        name: MarkName::new(HOLD).unwrap(),
        key: None,
        fields: [("by".to_owned(), "someone".to_owned())]
            .into_iter()
            .collect(),
    };
    assert_eq!(note.markers, [held]);
    assert!(
        note.body.starts_with("Held by someone: later"),
        "{}",
        note.body
    );
}

#[test]
fn every_failure_of_open_work_is_its_outcome_on_each_page() {
    let issues = seven_and_eight();
    let which = open_which(&Filter::default());
    let first = list_page(
        2,
        Some("c1"),
        &[issues[0].json()],
        &[key_node(&issues[0], None)],
    );
    let second = list_page(2, None, &[issues[1].json()], &[key_node(&issues[1], None)]);
    every_failure(&Read {
        name: "open_work over two pages",
        steps: vec![
            (
                list_q(&which, &queue_ask(), Closers::None, false, None),
                ok(&first),
            ),
            (
                list_q(&which, &queue_ask(), Closers::None, false, Some("c1")),
                ok(&second),
            ),
        ],
        run: open_read,
        unlike: Vec::new(),
    });
}

#[test]
fn a_later_page_past_the_deadline_is_a_timeout_never_sent() {
    let issues = seven_and_eight();
    let which = open_which(&Filter::default());
    let first = list_page(
        2,
        Some("c1"),
        &[issues[0].json()],
        &[key_node(&issues[0], None)],
    );
    let p = played(vec![
        list_q(&which, &queue_ask(), Closers::None, false, None).step(ok(&first)),
        list_q(&which, &queue_ask(), Closers::None, false, Some("c1"))
            .step(super::super::replay::Heard::Fault(Fault::Past)),
    ]);
    assert_eq!(
        work(&p).open_work(&queue_ask(), bound(100)),
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::No
        })
    );
    p.all_asked();
}

#[test]
fn a_handle_past_its_deadline_asks_nothing() {
    let p = played(Vec::new());
    let h = p
        .site
        .port(&ours(), C, PortName::Board, false, Instant::now())
        .unwrap();
    let mut w = Work::new(Items::new(h), cache().0);
    let timeout = Err(Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::No,
    });
    assert_eq!(w.open_work(&queue_ask(), bound(10)).map(|_| ()), timeout);
    assert_eq!(w.work_item(&key(7), &queue_ask()).map(|_| ()), timeout);
    p.all_asked();
}

#[test]
fn one_item_fails_alone_in_a_list() {
    let mut issues = seven_and_eight();
    let mut nine = Issue::new(9);
    nine.state = "SIDEWAYS";
    let mut ten = Issue::new(10);
    ten.parts = (11..=110).map(|n| (n, "OPEN")).collect();
    ten.parts_total = Some(101);
    issues.push(nine);
    issues.push(ten);
    issues.push(Issue::new(12));
    let mut nodes: Vec<String> = issues.iter().map(Issue::json).collect();
    // Item 8 null, with a FORBIDDEN error under it; item 12 null with none.
    nodes[1] = "null".to_owned();
    nodes[4] = "null".to_owned();
    let keys: Vec<String> = issues.iter().map(|i| key_node(i, None)).collect();
    let body = list_page(5, None, &nodes, &keys);
    let body = format!(
        r#"{},"errors":[{{"type":"FORBIDDEN","path":["repository","list","nodes",1,"timelineItems"],"message":"Resource not accessible by integration"}}]}}"#,
        &body[..body.len() - 1]
    );
    let q = list_q(
        &open_which(&Filter::default()),
        &queue_ask(),
        Closers::None,
        false,
        None,
    );
    let p = played(vec![q.step(ok(&body))]);
    let w = work(&p).open_work(&queue_ask(), bound(100)).unwrap();
    p.all_asked();
    let got: Vec<(u64, Result<(), Outcome>)> = w
        .items
        .items()
        .iter()
        .map(|(k, g)| {
            let TicketKey::Number(n) = k else { panic!() };
            (n.get(), g.as_ref().map(|_| ()).map_err(Clone::clone))
        })
        .collect();
    assert_eq!(
        got,
        [
            (7, Ok(())),
            (8, Err(Outcome::Forbidden)),
            (9, Err(Outcome::Unread(Unread::Malformed))),
            (10, Err(Outcome::Unread(Unread::Cut))),
            (12, Err(Outcome::Unread(Unread::Malformed))),
        ]
    );
}

#[test]
fn an_error_under_no_node_fails_the_list() {
    let issues = seven_and_eight();
    let body = whole_page(&issues);
    let body = format!(
        r#"{},"errors":[{{"type":"FORBIDDEN","path":["repository","keys"],"message":"no"}}]}}"#,
        &body[..body.len() - 1]
    );
    let q = list_q(
        &open_which(&Filter::default()),
        &queue_ask(),
        Closers::None,
        false,
        None,
    );
    let p = played(vec![q.step(ok(&body))]);
    assert_eq!(
        work(&p).open_work(&queue_ask(), bound(100)).map(|_| ()),
        Err(Outcome::Forbidden)
    );
}

#[test]
fn a_list_that_moves_between_pages_is_read_again_once_then_inconsistent() {
    let issues = seven_and_eight();
    let which = open_which(&Filter::default());
    let first = |total| {
        list_page(
            total,
            Some("c1"),
            &[issues[0].json()],
            &[key_node(&issues[0], None)],
        )
    };
    let second = list_page(3, None, &[issues[1].json()], &[key_node(&issues[1], None)]);
    let good = list_page(2, None, &[issues[1].json()], &[key_node(&issues[1], None)]);
    let q0 = list_q(&which, &queue_ask(), Closers::None, false, None);
    let q1 = list_q(&which, &queue_ask(), Closers::None, false, Some("c1"));
    // Moved once, then read whole.
    let p = played(vec![
        q0.step(ok(&first(2))),
        q1.step(ok(&second)),
        q0.step(ok(&first(2))),
        q1.step(ok(&good)),
    ]);
    assert_eq!(
        work(&p)
            .open_work(&queue_ask(), bound(100))
            .unwrap()
            .items
            .items()
            .len(),
        2
    );
    p.all_asked();
    // Moved twice: inconsistent, never a list of two moments.
    let p = played(vec![
        q0.step(ok(&first(2))),
        q1.step(ok(&second)),
        q0.step(ok(&first(2))),
        q1.step(ok(&second)),
    ]);
    assert_eq!(
        work(&p).open_work(&queue_ask(), bound(100)).map(|_| ()),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
    p.all_asked();
}

#[test]
fn past_the_bound_the_list_is_cut_never_short() {
    let issues = seven_and_eight();
    let q = list_q(
        &open_which(&Filter::default()),
        &queue_ask(),
        Closers::None,
        false,
        None,
    );
    let p = played(vec![q.step(ok(&whole_page(&issues)))]);
    assert_eq!(
        work(&p).open_work(&queue_ask(), bound(1)).map(|_| ()),
        Err(Outcome::Unread(Unread::Cut))
    );
}

#[test]
fn a_carrying_filter_is_asked_of_github_and_held_again() {
    let issues = seven_and_eight();
    let mut ask = queue_ask();
    ask.filter.carrying = vec![Mark::Act(Act::Approve)];
    let which = open_which(&ask.filter);
    let q = list_q(&which, &ask, Closers::None, false, None);
    // GitHub's filter only narrows: 8 does not carry the mark and is left
    // out here.
    let p = played(vec![q.step(ok(&whole_page(&issues)))]);
    let w = work(&p).open_work(&ask, bound(100)).unwrap();
    assert_eq!(
        w.items
            .items()
            .iter()
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>(),
        [key(7)]
    );
    // A mark no label can be is refused before any request.
    let mut bad = queue_ask();
    bad.filter.carrying = vec![Mark::Unknown];
    let p = played(Vec::new());
    assert_eq!(
        work(&p).open_work(&bad, bound(100)).map(|_| ()),
        Err(Outcome::Refused(tehas_ports::Refusal::Invalid))
    );
    p.all_asked();
}

#[test]
fn the_control_ticket_is_read_whole_beside_the_list_and_fails_alone() {
    let issues = seven_and_eight();
    let mut ask = queue_ask();
    ask.control = Some(key(1));
    let q = list_q(
        &open_which(&Filter::default()),
        &ask,
        Closers::None,
        false,
        None,
    );
    let control = Q::Ask(super::super::issue_reads::body(
        &super::super::tickets::ticket_question(Some(Window::Whole(ALL_MAX))),
        &super::issues::vars(Some(1), Some(None)),
    ));
    let p = played(vec![
        q.step(ok(&whole_page(&issues))),
        control.step(answer(403, r#"{"message":"no"}"#)),
    ]);
    let w = work(&p).open_work(&ask, bound(100)).unwrap();
    p.all_asked();
    assert_eq!(w.items.items().len(), 2);
    assert_eq!(w.control, Some(Err(Outcome::Forbidden)));
}

// ----- the changes that close an item -----

fn changes_ask() -> BoardAsk {
    let mut ask = queue_ask();
    ask.changes = Some((ChangeStates::Open, Window::Last(n(5))));
    ask
}

fn counted_page(issues: &[Issue], counts: &[u64]) -> String {
    let nodes: Vec<String> = issues.iter().map(Issue::json).collect();
    let keys: Vec<String> = issues
        .iter()
        .zip(counts)
        .map(|(i, c)| key_node(i, Some(*c)))
        .collect();
    list_page(issues.len() as u64, None, &nodes, &keys)
}

#[test]
fn no_open_pull_request_closing_an_issue_reads_nothing_more() {
    let issues = seven_and_eight();
    let ask = changes_ask();
    let q = list_q(
        &open_which(&Filter::default()),
        &ask,
        Closers::None,
        true,
        None,
    );
    let p = played(vec![q.step(ok(&counted_page(&issues, &[0, 0])))]);
    let w = work(&p).open_work(&ask, bound(100)).unwrap();
    p.all_asked();
    let seven = w.items.items()[0].1.as_ref().unwrap();
    assert!(seven.changes.items.is_empty() && !seven.changes.more);
}

#[test]
fn the_closing_pull_requests_are_read_apart_and_joined_to_their_issues() {
    let issues = seven_and_eight();
    let ask = changes_ask();
    let q = list_q(
        &open_which(&Filter::default()),
        &ask,
        Closers::None,
        true,
        None,
    );
    let pulls = page(
        2,
        None,
        &[
            pr(1, "OPEN", &["bug"], &who("User", "Octo-Person", 101)),
            pr(2, "OPEN", &[], "null"),
        ],
        None,
    );
    let p = played(vec![
        q.step(ok(&counted_page(&issues, &[1, 0]))),
        changes_q(&ChangeFilter::default(), None).step(ok(&pulls)),
    ]);
    let w = work(&p).open_work(&ask, bound(100)).unwrap();
    p.all_asked();
    assert_eq!(
        p.calls(tehas_ports::Pool::Priced),
        2,
        "the list and the pulls"
    );
    let seven = w.items.items()[0].1.as_ref().unwrap();
    assert_eq!(
        seven
            .changes
            .items
            .iter()
            .map(|c| c.no.get())
            .collect::<Vec<_>>(),
        [1]
    );
    let eight = w.items.items()[1].1.as_ref().unwrap();
    assert!(eight.changes.items.is_empty());
}

/// workshop-sync's `too_many_open_pull_requests_read_the_labels_nested_
/// for_that_sync`: past the pages the read apart takes, the list is read
/// again with the closing pull requests nested, for that read.
#[test]
fn too_many_open_pull_requests_read_the_closers_nested_for_that_read() {
    let issues = seven_and_eight();
    let ask = changes_ask();
    let which = open_which(&Filter::default());
    let mut steps = vec![
        list_q(&which, &ask, Closers::None, true, None).step(ok(&counted_page(&issues, &[1, 0]))),
    ];
    let total = 2000;
    for i in 0..10u64 {
        let after = (i > 0).then(|| format!("p{i}"));
        let next = format!("p{}", i + 1);
        let nodes: Vec<String> = (0..100)
            .map(|k| pr(1000 + i * 100 + k, "OPEN", &[], "null"))
            .collect();
        steps.push(
            changes_q(&ChangeFilter::default(), after.as_deref()).step(ok(&page(
                total,
                Some(&next),
                &nodes,
                None,
            ))),
        );
    }
    let nested: Vec<String> = issues
        .iter()
        .map(|i| {
            let json = i.json().replacen(
                r#""repository":{"nameWithOwner":"acme/web"}"#,
                r#""repository":{"nameWithOwner":"acme/web","databaseId":4242}"#,
                1,
            );
            let closers = if i.number == 7 {
                format!(
                    r#""closers":{{"totalCount":1,"nodes":[{}]}}"#,
                    ours_closer(&pr(1, "OPEN", &["bug"], "null"))
                )
            } else {
                r#""closers":{"totalCount":0,"nodes":[]}"#.to_owned()
            };
            with(&json, &closers)
        })
        .collect();
    let keys: Vec<String> = issues.iter().map(|i| key_node(i, None)).collect();
    steps.push(
        list_q(
            &which,
            &ask,
            Closers::Nested {
                first: CLOSERS_IN_LIST,
                closed: false,
            },
            false,
            None,
        )
        .step(ok(&list_page(2, None, &nested, &keys))),
    );
    let p = played(steps);
    let w = work(&p).open_work(&ask, bound(100)).unwrap();
    p.all_asked();
    assert_eq!(
        p.calls(tehas_ports::Pool::Priced),
        12,
        "10 pull pages, 2 lists"
    );
    let seven = w.items.items()[0].1.as_ref().unwrap();
    assert_eq!(seven.changes.items.len(), 1);
    assert!(
        seven.changes.items[0]
            .marks
            .iter()
            .any(|m| mark_name(m) == "bug")
    );
}

#[test]
fn a_failure_of_the_read_apart_that_is_no_list_fails_the_read() {
    let issues = seven_and_eight();
    let ask = changes_ask();
    let q = list_q(
        &open_which(&Filter::default()),
        &ask,
        Closers::None,
        true,
        None,
    );
    let p = played(vec![
        q.step(ok(&counted_page(&issues, &[1, 0]))),
        changes_q(&ChangeFilter::default(), None).step(answer(502, "<html>bad gateway</html>")),
    ]);
    assert_eq!(
        work(&p).open_work(&ask, bound(100)).map(|_| ()),
        Err(Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe
        })
    );
    p.all_asked();
}

#[test]
fn the_nested_pull_request_fields_are_slice_fours() {
    let fields = pull_fields();
    assert!(fields.starts_with("number title state"), "{fields}");
    assert!(fields.ends_with("} }"), "{fields}");
    assert!(fields.contains("closingIssuesReferences"));
}

// ----- one item -----

#[test]
fn a_work_item_is_one_question_with_its_closers_nested() {
    let mut ask = queue_ask();
    ask.changes = Some((ChangeStates::All, Window::Whole(ALL_MAX)));
    let seven = &seven_and_eight()[0];
    let json = seven.json().replacen(
        r#""repository":{"nameWithOwner":"acme/web"}"#,
        r#""repository":{"nameWithOwner":"acme/web","databaseId":4242}"#,
        1,
    );
    let json = with(
        &json,
        &format!(
            r#""closers":{{"totalCount":2,"nodes":[{},{}]}}"#,
            ours_closer(&pr(2, "MERGED", &[], "null")),
            ours_closer(&pr(1, "OPEN", &[], "null"))
        ),
    );
    let q = Q::Ask(super::super::issue_reads::body(
        &item_question(
            &ask,
            Closers::Nested {
                first: 100,
                closed: true,
            },
        ),
        &super::issues::vars(Some(7), Some(None)),
    ));
    let p = played(vec![q.step(ok(&super::issues::one(json)))]);
    let item = work(&p).work_item(&key(7), &ask).expect("the item");
    p.all_asked();
    // Open first, then the rest newest ended first.
    assert_eq!(
        item.changes
            .items
            .iter()
            .map(|c| c.no.get())
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(item.blueprints[0].comments.items.len(), 1);
}

fn item_read(p: &Played) -> Result<(), Outcome> {
    work(p).work_item(&key(7), &queue_ask()).map(|_| ())
}

#[test]
fn every_failure_of_a_work_item_is_its_outcome() {
    let q = Q::Ask(super::super::issue_reads::body(
        &item_question(&queue_ask(), Closers::None),
        &super::issues::vars(Some(7), Some(None)),
    ));
    every_failure(&Read {
        name: "work_item",
        steps: vec![(q, ok(&super::issues::one(seven_and_eight()[0].json())))],
        run: item_read,
        unlike: Vec::new(),
    });
}

#[test]
fn a_pull_requests_number_is_no_work_item() {
    let q = Q::Ask(super::super::issue_reads::body(
        &item_question(&queue_ask(), Closers::None),
        &super::issues::vars(Some(40), Some(None)),
    ));
    let p = played(vec![
        q.step(ok(&super::issues::one(super::issues::pull(40)))),
    ]);
    assert_eq!(
        work(&p).work_item(&key(40), &queue_ask()).map(|_| ()),
        Err(Outcome::NotFound)
    );
}

// ----- the history, a window per kind -----

fn by_kind_ask() -> BoardAsk {
    let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
    ask.history_by_kind = vec![
        (HappenedKind::Marked, Window::Whole(ALL_MAX)),
        (HappenedKind::Closed, Window::Last(n(1))),
        // Named again: read by its first window alone.
        (HappenedKind::Marked, Window::Last(n(1))),
    ];
    ask
}

/// Issue 7 with three label events and two closes, each kind's page under
/// its own alias.
fn by_kind_issue() -> String {
    let approve = mark_name(&Mark::Act(Act::Approve));
    let labeled = |at: &str| {
        super::issues::event(
            "LabeledEvent",
            at,
            Some(&user("someone", 7)),
            &label("LA_approve", &approve),
        )
    };
    let closed = |at: &str| {
        super::issues::event(
            "ClosedEvent",
            at,
            Some(&user("someone", 7)),
            r#""stateReason":"COMPLETED","closer":null"#,
        )
    };
    let i = Issue::new(7);
    with(
        &i.json(),
        &format!(
            r#""h0":{{"pageInfo":{},"nodes":[{},{},{}]}},"h1":{{"pageInfo":{},"nodes":[{},{}]}}"#,
            info(None, None),
            labeled(T0),
            labeled(T1),
            labeled(T2),
            info(None, None),
            closed(T0),
            closed(T2)
        ),
    )
}

fn by_kind_q() -> Q {
    Q::Ask(super::super::issue_reads::body(
        &item_question(&by_kind_ask(), Closers::None),
        &super::issues::vars(Some(7), Some(None)),
    ))
}

#[test]
fn a_window_per_kind_is_one_question_each_kind_its_own() {
    let p = played(vec![
        by_kind_q().step(ok(&super::issues::one(by_kind_issue()))),
    ]);
    let item = work(&p).work_item(&key(7), &by_kind_ask()).unwrap();
    p.all_asked();
    let h = &item.ticket.history;
    let marked = h
        .items
        .iter()
        .filter(|e| e.what.kind() == HappenedKind::Marked)
        .count();
    let closed = h
        .items
        .iter()
        .filter(|e| e.what.kind() == HappenedKind::Closed)
        .count();
    assert_eq!((marked, closed), (3, 1), "the busy kind cuts no other");
    assert!(h.more, "the closes' window held more");
    assert!(
        h.items.windows(2).all(|w| w[0].at <= w[1].at),
        "oldest first"
    );
}

#[test]
fn law_a_window_per_kind_cuts_no_other() {
    let ask = by_kind_ask();
    let issue = by_kind_issue();
    let history_q = |kind: HappenedKind, window: Window| {
        Q::Ask(super::super::issue_reads::body(
            &history_question(Some(&[kind]), window),
            &super::issues::vars(Some(7), Some(None)),
        ))
    };
    // Each kind's own read answers from the same events.
    let marked = issue.replace(r#""h0":"#, r#""events":"#);
    let closed = issue.replace(r#""h1":"#, r#""events":"#);
    let p = played(vec![
        by_kind_q().step(ok(&super::issues::one(issue.clone()))),
        history_q(HappenedKind::Marked, Window::Whole(ALL_MAX))
            .step(ok(&super::issues::one(marked))),
        history_q(HappenedKind::Closed, Window::Last(n(1))).step(ok(&super::issues::one(closed))),
    ]);
    let mut b = work(&p);
    let mut t = super::issues::items(&p.site);
    laws::board::a_window_per_kind_cuts_no_other(&mut b, &mut t, &key(7), &ask)
        .expect("the law holds");
    p.all_asked();
}

#[test]
fn law_one_item_fails_alone() {
    let mut issues = seven_and_eight();
    let mut big = Issue::new(9);
    big.blockers = (20..=119).map(|n| (n, "OPEN")).collect();
    issues.push(big);
    let nodes: Vec<String> = issues
        .iter()
        .map(|i| {
            if i.number == 9 {
                i.json().replacen(
                    r#""blockedBy":{"totalCount":100"#,
                    r#""blockedBy":{"totalCount":101"#,
                    1,
                )
            } else {
                i.json()
            }
        })
        .collect();
    let keys: Vec<String> = issues.iter().map(|i| key_node(i, None)).collect();
    let q = list_q(
        &open_which(&Filter::default()),
        &queue_ask(),
        Closers::None,
        false,
        None,
    );
    let p = played(vec![q.step(ok(&list_page(3, None, &nodes, &keys)))]);
    laws::board::one_item_fails_alone(&mut work(&p), &queue_ask(), bound(100), &key(9))
        .expect("the law holds");
}

// ----- closed and target work, the target join -----

#[test]
fn closed_work_leaves_out_what_closed_before_the_window() {
    let since = At::new(1_767_225_600 + 86_400); // T1
    let stamp = stamp(since).unwrap();
    assert_eq!(stamp, T1);
    let in_window = Issue::new(5).closed("COMPLETED", Vec::new()); // closed at T2
    let mut before = Issue::new(6).closed("COMPLETED", Vec::new());
    before.closed_at = Some(T0);
    let issues = [in_window, before];
    let ask = BoardAsk::new(Depth::Cut { notes: 0 });
    let which = Which::ClosedSince(stamp);
    let q = list_q(&which, &ask, Closers::None, false, None);
    let p = played(vec![q.step(ok(&whole_page(&issues)))]);
    let w = work(&p).closed_work(&ask, since, bound(100)).unwrap();
    p.all_asked();
    assert_eq!(
        w.items().iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
        [key(5)]
    );
    let five = w.items()[0].1.as_ref().unwrap();
    assert!(five.ticket.closed.is_some());
}

#[test]
fn closed_work_over_two_pages_reads_its_first_page_again() {
    let a = Issue::new(5).closed("COMPLETED", Vec::new());
    let b = Issue::new(6).closed("COMPLETED", Vec::new());
    let since = At::new(0);
    let ask = BoardAsk::new(Depth::Cut { notes: 0 });
    let which = Which::ClosedSince(stamp(since).unwrap());
    let first = list_page(2, Some("c1"), &[a.json()], &[key_node(&a, None)]);
    let second = list_page(2, None, &[b.json()], &[key_node(&b, None)]);
    let q0 = list_q(&which, &ask, Closers::None, false, None);
    let q1 = list_q(&which, &ask, Closers::None, false, Some("c1"));
    let p = played(vec![
        q0.step(ok(&first)),
        q1.step(ok(&second)),
        q0.step(ok(&first)),
    ]);
    assert_eq!(
        work(&p)
            .closed_work(&ask, since, bound(10))
            .unwrap()
            .items()
            .len(),
        2
    );
    p.all_asked();
}

#[test]
fn target_work_names_the_target_as_targets_does() {
    let mut a = Issue::new(7);
    a.milestone = Some((3, "v2.0"));
    let mut b = Issue::new(8).closed("COMPLETED", Vec::new());
    b.milestone = Some((3, "v2.0"));
    let issues = [a, b];
    let ask = BoardAsk::new(Depth::Cut { notes: 0 });
    let target = TargetId::new("3");
    let filter = Filter {
        target: Some(target.clone()),
        ..Filter::default()
    };
    let which = Which::Target(narrow(&filter).unwrap());
    let targets = format!(
        r#"{{"data":{{"repository":{{"milestones":{{"totalCount":1,"pageInfo":{{"hasNextPage":false,"endCursor":null}},"nodes":[{{"number":3,"title":"v2.0","dueOn":"{T2}","createdAt":"{T0}","state":"OPEN","open":{{"totalCount":1}},"closed":{{"totalCount":1}}}}]}}}}}}}}"#
    );
    let p = played(vec![
        list_q(&which, &ask, Closers::None, false, None).step(ok(&whole_page(&issues))),
        Q::Ask(super::super::issue_reads::body(
            TARGETS,
            &super::issues::vars(None, Some(None)),
        ))
        .step(ok(&targets)),
    ]);
    let w = work(&p).target_work(&ask, &target, bound(10)).unwrap();
    let listed = super::issues::items(&p.site).targets(bound(10)).unwrap();
    p.all_asked();
    let t = &listed.items()[0];
    assert_eq!(w.items().len(), 2);
    for (_, got) in w.items() {
        let named = got.as_ref().unwrap().ticket.digest.target.clone().unwrap();
        assert_eq!(named.id, t.id, "joined through targets");
        assert_eq!(named.open, Some(t.open));
        assert_eq!(named.due, t.due);
    }
}

// ----- open_changes -----

fn closing_q(numbers: &[u64]) -> Q {
    Q::Ask(super::super::issue_reads::body(
        &closing_question(numbers.len()),
        &several_vars("acme", "web", numbers),
    ))
}

#[test]
fn open_changes_give_what_each_closes_by_one_question_of_several() {
    let pulls = page(1, None, &[pr(1, "OPEN", &[], "null")], None);
    let seven = Issue::new(7).json();
    let closing = format!(r#"{{"data":{{"repository":{{"k0":{seven}}}}}}}"#);
    let p = played(vec![
        changes_q(&ChangeFilter::default(), None).step(ok(&pulls)),
        closing_q(&[7]).step(ok(&closing)),
    ]);
    let ask = tehas_ports::ChangeAsk {
        filter: ChangeFilter::default(),
        files: None,
        closing: true,
        siblings: Some(bound(5)),
        activity: None,
    };
    let got = work(&p).open_changes(&ask, bound(100)).unwrap();
    p.all_asked();
    let item = &got.items()[0];
    assert_eq!(item.closing.len(), 1);
    assert_eq!(item.closing[0].0.no.get(), 7);
    assert_eq!(item.closing[0].1.as_ref().unwrap().title, "Ticket 7");
    assert!(item.siblings.is_empty(), "the change itself is no sibling");
}

#[test]
fn a_closed_blueprint_not_found_is_left_out_and_any_other_error_fails() {
    let pulls = page(1, None, &[pr(1, "OPEN", &[], "null")], None);
    let ask = tehas_ports::ChangeAsk {
        filter: ChangeFilter::default(),
        files: None,
        closing: true,
        siblings: None,
        activity: None,
    };
    let run = |closing: &str| {
        let p = played(vec![
            changes_q(&ChangeFilter::default(), None).step(ok(&pulls)),
            closing_q(&[7]).step(ok(closing)),
        ]);
        work(&p)
            .open_changes(&ask, bound(100))
            .map(|w| w.items()[0].closing.len())
    };
    // A NOT_FOUND that names its alias: left out.
    assert_eq!(
        run(
            r#"{"data":{"repository":{"k0":null}},"errors":[{"type":"NOT_FOUND","path":["repository","k0"],"message":"gone"}]}"#
        ),
        Ok(0)
    );
    // A null no error names: malformed.
    assert_eq!(
        run(r#"{"data":{"repository":{"k0":null}}}"#),
        Err(Outcome::Unread(Unread::Malformed))
    );
    // A permission error is never read as not found.
    assert_eq!(
        run(
            r#"{"data":{"repository":{"k0":null}},"errors":[{"type":"FORBIDDEN","path":["repository","k0"],"message":"no"}]}"#
        ),
        Err(Outcome::Forbidden)
    );
}

#[test]
fn an_ask_of_activity_is_refused_before_any_request() {
    let p = played(Vec::new());
    let ask = tehas_ports::ChangeAsk {
        filter: ChangeFilter::default(),
        files: None,
        closing: false,
        siblings: None,
        activity: Some(Window::Last(n(50))),
    };
    assert_eq!(
        work(&p).open_changes(&ask, bound(10)).map(|_| ()),
        Err(Outcome::Refused(tehas_ports::Refusal::Unsupported))
    );
    p.all_asked();
}

#[test]
fn every_failure_of_open_changes_is_its_outcome() {
    fn run(p: &Played) -> Result<(), Outcome> {
        let ask = tehas_ports::ChangeAsk {
            filter: ChangeFilter::default(),
            files: None,
            closing: true,
            siblings: None,
            activity: None,
        };
        work(p).open_changes(&ask, bound(100)).map(|_| ())
    }
    let pulls = page(1, None, &[pr(1, "OPEN", &[], "null")], None);
    let closing = format!(
        r#"{{"data":{{"repository":{{"k0":{}}}}}}}"#,
        Issue::new(7).json()
    );
    every_failure(&Read {
        name: "open_changes with what each closes",
        steps: vec![
            (changes_q(&ChangeFilter::default(), None), ok(&pulls)),
            (closing_q(&[7]), ok(&closing)),
        ],
        run,
        unlike: Vec::new(),
    });
}

// ----- what a question costs: the history windows measured -----

/// GitHub's points for a question, by its published rule: each connection
/// costs as many requests as the `first` or `last` of every connection it
/// sits in multiply to; the sum over 100, rounded, at least 1. Returns the
/// requests and the points.
pub(super) fn points_of(question: &str) -> (u64, u64) {
    let b = question.as_bytes();
    let size = |args: &str| {
        ["first: ", "last: "].iter().find_map(|w| {
            let at = args.find(w)? + w.len();
            let digits: String = args[at..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.parse::<u64>().ok()
        })
    };
    let mut stack = vec![1u64];
    let mut pending = None;
    let mut sum = 0u64;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' => {
                let mut depth = 0;
                let mut j = i;
                while j < b.len() {
                    match b[j] {
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                pending = size(&question[i + 1..j]);
                i = j;
            }
            b'{' => {
                let top = *stack.last().unwrap();
                match pending.take() {
                    Some(n) => {
                        sum += top;
                        stack.push(top * n);
                    }
                    None => stack.push(top),
                }
            }
            b'}' => {
                stack.pop();
            }
            _ => {}
        }
        i += 1;
    }
    (sum, ((sum + 50) / 100).max(1))
}

#[test]
fn points_are_counted_by_githubs_rule() {
    // GitHub's own example: 100 repositories, 50 issues each, 60 labels
    // each: 1 + 100 + 5000 requests, 51 points.
    let q = "{ viewer { repositories(first: 100) { nodes { issues(first: 50) { nodes { labels(first: 60) { nodes { name } } } } } } } }";
    assert_eq!(points_of(q), (5101, 51));
}

#[test]
fn the_history_windows_measured() {
    let which = open_which(&Filter::default());
    let cost = |ask: &BoardAsk| {
        points_of(&list_question(
            &which,
            &item_fields(ask, Closers::None),
            false,
        ))
    };
    // One window of the whole history, as workshop-sync's last 100 label
    // events: one timeline connection a node.
    let mut one = queue_ask();
    one.history = Some(Window::Last(n(100)));
    // The same window per kind: marks and unmarks each their own.
    let mut two = queue_ask();
    two.history_by_kind = super::super::board::QUEUE_HISTORY.to_vec();
    // Every kind the port names, each its own.
    let mut every = queue_ask();
    every.history_by_kind = [
        HappenedKind::Marked,
        HappenedKind::Unmarked,
        HappenedKind::Assigned,
        HappenedKind::Unassigned,
        HappenedKind::Targeted,
        HappenedKind::Retitled,
        HappenedKind::Closed,
        HappenedKind::Reopened,
        HappenedKind::Kind,
        HappenedKind::BlockerAdded,
        HappenedKind::BlockerRemoved,
    ]
    .iter()
    .map(|k| (*k, Window::Last(n(100))))
    .collect();
    // A window's size under a page costs nothing more: each kind's page is
    // a hundred, read on per item only past it.
    let mut small = queue_ask();
    small.history = Some(Window::Last(n(10)));
    assert_eq!(cost(&small), cost(&one));
    assert_eq!(cost(&one), (402, 4), "one window, a page of 50");
    assert_eq!(cost(&two), (452, 5), "marks and unmarks apart");
    assert_eq!(cost(&every), (902, 9), "every kind apart");
    // Read apart instead, each kind a question of its own per item: the
    // list's question and a question per kind and item, at least 1 point
    // each, 50 items a page.
    let apart_two = 4 + 2 * OPEN_PAGE as u64;
    assert_eq!(apart_two, 104);
}

// ----- after the first read -----

#[test]
fn an_outage_on_an_items_extra_page_fails_the_read() {
    use super::super::blueprints::{Take, comments_question};
    let ask = BoardAsk::new(Depth::All);
    let mut seven = Issue::new(7);
    let notes: Vec<Note> = (1..=100).map(|i| Note::new(i, 7, "a note")).collect();
    seven.comments = notes_page(150, &notes, info(Some("c2"), None));
    let issues = [seven, Issue::new(8)];
    let more = Q::Ask(super::super::issue_reads::body(
        &comments_question(Take::All {
            bound: ALL_MAX.get(),
        }),
        &super::issues::vars(Some(7), Some(Some("c2"))),
    ));
    for (heard, want) in [
        (
            answer(502, "<html>bad gateway</html>"),
            Outcome::Unavailable {
                why: Passing::Server,
                sent: Sent::Maybe,
            },
        ),
        (
            super::super::replay::Heard::Fault(Fault::Past),
            Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::No,
            },
        ),
    ] {
        let q = list_q(
            &open_which(&Filter::default()),
            &ask,
            Closers::None,
            false,
            None,
        );
        let p = played(vec![q.step(ok(&whole_page(&issues))), more.step(heard)]);
        assert_eq!(work(&p).open_work(&ask, bound(10)).map(|_| ()), Err(want));
        p.all_asked();
    }
    // A spent pool too.
    let q = list_q(
        &open_which(&Filter::default()),
        &ask,
        Closers::None,
        false,
        None,
    );
    let spent = super::super::replay::Heard::Answer {
        status: 403,
        headers: vec![
            ("x-ratelimit-remaining".to_owned(), "0".to_owned()),
            (
                "x-ratelimit-reset".to_owned(),
                (net::now() + 600).to_string(),
            ),
        ],
        body: r#"{"message":"API rate limit exceeded"}"#.to_owned(),
    };
    let p = played(vec![q.step(ok(&whole_page(&issues))), more.step(spent)]);
    assert!(matches!(
        work(&p).open_work(&ask, bound(10)),
        Err(Outcome::Spent { .. })
    ));
}

#[test]
fn a_closer_of_another_repository_is_left_out_on_both_paths_alike() {
    // Nested: one of ours and one of another repository with a number
    // that names another change here.
    let mut ask = queue_ask();
    ask.changes = Some((ChangeStates::Open, Window::Last(n(5))));
    let seven = &seven_and_eight()[0];
    let json = seven.json().replacen(
        r#""repository":{"nameWithOwner":"acme/web"}"#,
        r#""repository":{"nameWithOwner":"acme/web","databaseId":4242}"#,
        1,
    );
    let json = with(
        &json,
        &format!(
            r#""closers":{{"totalCount":2,"nodes":[{},{}]}}"#,
            ours_closer(&pr(1, "OPEN", &[], "null")),
            closer_of(&pr(12, "OPEN", &[], "null"), 999)
        ),
    );
    let q = Q::Ask(super::super::issue_reads::body(
        &item_question(
            &ask,
            Closers::Nested {
                first: 100,
                closed: true,
            },
        ),
        &super::issues::vars(Some(7), Some(None)),
    ));
    let p = played(vec![q.step(ok(&super::issues::one(json)))]);
    let nested = work(&p).work_item(&key(7), &ask).unwrap();
    // Apart: the project's open pull requests, which hold none of another.
    let issues = seven_and_eight();
    let list = list_q(
        &open_which(&Filter::default()),
        &ask,
        Closers::None,
        true,
        None,
    );
    let pulls = page(1, None, &[pr(1, "OPEN", &[], "null")], None);
    let p = played(vec![
        list.step(ok(&counted_page(&issues, &[2, 0]))),
        changes_q(&ChangeFilter::default(), None).step(ok(&pulls)),
    ]);
    let apart = work(&p).open_work(&ask, bound(100)).unwrap();
    let nos = |t: &tehas_ports::Took<tehas_ports::ChangeDigest>| {
        t.items.iter().map(|c| c.no.get()).collect::<Vec<_>>()
    };
    let apart_seven = apart.items.items()[0].1.as_ref().unwrap();
    assert_eq!(nos(&nested.changes), [1]);
    assert_eq!(nos(&apart_seven.changes), nos(&nested.changes));
}

#[test]
fn a_missing_count_never_reads_as_no_closing_pull_request() {
    let issues = seven_and_eight();
    let ask = changes_ask();
    let q = list_q(
        &open_which(&Filter::default()),
        &ask,
        Closers::None,
        true,
        None,
    );
    // The count asked, and GitHub gave none for either issue.
    let pulls = page(1, None, &[pr(1, "OPEN", &[], "null")], None);
    let p = played(vec![
        q.step(ok(&whole_page(&issues))),
        changes_q(&ChangeFilter::default(), None).step(ok(&pulls)),
    ]);
    let w = work(&p).open_work(&ask, bound(100)).unwrap();
    p.all_asked();
    let seven = w.items.items()[0].1.as_ref().unwrap();
    assert_eq!(seven.changes.items.len(), 1, "the pull requests were read");
}

#[test]
fn keys_that_do_not_pair_with_the_list_make_the_page_read_again() {
    let issues = seven_and_eight();
    let nodes: Vec<String> = issues.iter().map(Issue::json).collect();
    let shifted = vec![key_node(&issues[1], None), key_node(&issues[0], None)];
    let q = list_q(
        &open_which(&Filter::default()),
        &queue_ask(),
        Closers::None,
        false,
        None,
    );
    let p = played(vec![
        q.step(ok(&list_page(2, None, &nodes, &shifted))),
        q.step(ok(&whole_page(&issues))),
    ]);
    let w = work(&p).open_work(&queue_ask(), bound(100)).unwrap();
    p.all_asked();
    assert!(w.items.items().iter().all(|(_, g)| g.is_ok()));
    // Shifted twice: inconsistent.
    let p = played(vec![
        q.step(ok(&list_page(2, None, &nodes, &shifted))),
        q.step(ok(&list_page(2, None, &nodes, &shifted))),
    ]);
    assert_eq!(
        work(&p).open_work(&queue_ask(), bound(100)).map(|_| ()),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
}

#[test]
fn the_count_and_the_nested_fallback_cost_what_they_add() {
    let which = open_which(&Filter::default());
    let ask = changes_ask();
    let counted = points_of(&list_question(
        &which,
        &item_fields(&ask, Closers::None),
        true,
    ));
    assert_eq!(counted, (452, 5), "the queue's ask with the count in keys");
    let nested = points_of(&list_question(
        &which,
        &item_fields(
            &ask,
            Closers::Nested {
                first: CLOSERS_IN_LIST,
                closed: false,
            },
        ),
        false,
    ));
    assert_eq!(
        nested,
        (1452, 15),
        "the nested fallback, 10 closers an issue"
    );
}

/// What the loop's read costs today (I4 slice 13 measures it, the Board's
/// own pull request changes it): 30 open changes, each closing an issue of
/// the project, asked with their files and what they close, are one list
/// question, then for each change a REST read of its files and a question
/// of what it closes, one after another: 61 requests on one deadline.
/// The loop's GraphQL read before slice 13 took 2 (pages of 25).
#[test]
fn the_loops_open_changes_of_thirty_cost_sixty_one_requests() {
    let empty = r#""closingIssuesReferences":{"totalCount":0,"nodes":[]}"#;
    let nodes: Vec<String> = (1..=30u64)
        .map(|n| {
            let closes = format!(
                r#""closingIssuesReferences":{{"totalCount":1,"nodes":[{{"number":{},"repository":{{"databaseId":4242,"nameWithOwner":"acme/web"}}}}]}}"#,
                n + 100
            );
            let node = pr(n + 3, "OPEN", &[], "null");
            assert!(node.contains(empty), "the fixture's node closes nothing");
            node.replacen(empty, &closes, 1)
        })
        .collect();
    let pulls = page(30, None, &nodes, None);
    let mut steps = vec![changes_q(&ChangeFilter::default(), None).step(ok(&pulls))];
    for n in 1..=30u64 {
        steps.push(Step::Asked(Exchange {
            method: "GET".to_owned(),
            path: super::super::board::files_path(
                "acme",
                "web",
                tehas_ports::ChangeNo::new(n + 3).unwrap(),
                1,
            ),
            body: None,
            tag: None,
            answer: ok("[]"),
        }));
        let issue = Issue::new(n + 100).json();
        steps.push(closing_q(&[n + 100]).step(ok(&format!(
            r#"{{"data":{{"repository":{{"k0":{issue}}}}}}}"#
        ))));
    }
    assert_eq!(steps.len(), 61);
    let p = played(steps);
    let ask = tehas_ports::ChangeAsk {
        filter: ChangeFilter::default(),
        files: Some(bound(100)),
        closing: true,
        siblings: None,
        activity: None,
    };
    let got = work(&p).open_changes(&ask, bound(100)).unwrap();
    p.all_asked();
    assert_eq!(got.items().len(), 30);
    assert!(got.items().iter().all(|i| i.closing.len() == 1));
}
