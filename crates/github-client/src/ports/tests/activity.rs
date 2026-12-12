//! Slice 16's `CodeHost::activity` over hand-made replays: a pull
//! request's newest events in one question, each kind as the ports name
//! it, the kinds the ports have no word for kept as `Unknown` with who and
//! when, `more` past the window, each failure as its outcome; and
//! `open_changes` asking it of each change.

use std::num::NonZeroU32;

use tehas_ports::{
    AccountKind, Board, ChangeAsk, ChangeFilter, ChangeHappened, ChangeNo, Outcome, Refusal,
    Unread, Window,
};

use super::super::code_host::{activity_query, activity_vars};
use super::super::words::mark_name;
use super::board::{bound, n, work};
use super::code_host_reads::{changes_q, page, pr, who};
use super::reads::{Played, Q, Read, every_failure, ok, ours, played};

fn no(n: u64) -> ChangeNo {
    ChangeNo::new(n).expect("a change number")
}

fn activity_q(number: u64, last: u32) -> Q {
    Q::ask(
        &activity_query(),
        &activity_vars("acme", "web", no(number), last),
    )
}

/// The answer of pull request `number`'s timeline: `total` events in all,
/// `nodes` of them given.
fn timeline(number: u64, total: u64, nodes: &[String]) -> String {
    format!(
        r#"{{"data":{{"repository":{{"pullRequest":{{"number":{number},"timelineItems":{{"totalCount":{total},"nodes":[{}]}}}}}}}}}}"#,
        nodes.join(",")
    )
}

fn event(kind: &str, at: &str, actor: &str) -> String {
    format!(r#"{{"__typename":"{kind}","createdAt":"{at}","actor":{actor}}}"#)
}

fn every_kind() -> Vec<String> {
    let person = who("User", "Octo-Person", 101);
    let bot = who("Bot", "factory", 9);
    let ready = mark_name(&tehas_ports::Mark::Act(tehas_ports::Act::Approve));
    vec![
        r#"{"__typename":"PullRequestCommit","commit":{"committedDate":"2026-11-20T10:00:00Z","author":{"user":{"__typename":"User","login":"Octo-Person","databaseId":101}}}}"#
            .to_owned(),
        format!(
            r#"{{"__typename":"PullRequestReview","createdAt":"2026-11-20T11:00:00Z","author":{person}}}"#
        ),
        format!(
            r#"{{"__typename":"IssueComment","createdAt":"2026-11-20T12:00:00Z","author":{bot}}}"#
        ),
        format!(
            r#"{{"__typename":"LabeledEvent","createdAt":"2026-11-20T13:00:00Z","actor":{person},"label":{{"name":"{ready}"}}}}"#
        ),
        event("HeadRefForcePushedEvent", "2026-11-20T14:00:00Z", &person),
        event("ReadyForReviewEvent", "2026-11-20T15:00:00Z", &person),
        event("CrossReferencedEvent", "2026-11-20T16:00:00Z", "null"),
    ]
}

#[test]
fn activity_gives_each_kind_oldest_first_with_who_and_when() {
    let p = played_with_bot(vec![activity_q(7, 50).step(ok(&timeline(
        7,
        9,
        &every_kind(),
    )))]);
    let got = p
        .code_host(&ours())
        .activity(no(7), Window::Last(n(50)))
        .unwrap();
    p.all_asked();
    assert!(got.more, "nine events, seven given");
    let what: Vec<ChangeHappened> = got.items.iter().map(|e| e.what.clone()).collect();
    assert_eq!(
        what,
        vec![
            ChangeHappened::Pushed,
            ChangeHappened::Reviewed,
            ChangeHappened::Commented,
            ChangeHappened::Marked(tehas_ports::Mark::Act(tehas_ports::Act::Approve)),
            ChangeHappened::Pushed,
            ChangeHappened::Unknown,
            ChangeHappened::Unknown,
        ]
    );
    let first = &got.items[0];
    assert_eq!(
        first.committed,
        Some(first.at),
        "a commit is at its own time"
    );
    assert_eq!(first.by.as_ref().unwrap().login.as_str(), "octo-person");
    assert_eq!(
        got.items[2].by.as_ref().unwrap().kind,
        AccountKind::Ours,
        "the App's bot by its type and id"
    );
    assert!(got.items[6].by.is_none(), "a gone account is nobody");
    assert!(got.items.windows(2).all(|w| w[0].at <= w[1].at));
}

fn played_with_bot(steps: Vec<super::super::replay::Step>) -> Played {
    super::reads::played_with_bot(steps, Some(9))
}

/// A label event of a change's timeline naming a row of tehas's table in
/// another case is read as that row's mark, as the site holds one label
/// per name whatever the case; `epic ` and `epics`, which no row names,
/// stay the project's own marks by their names.
#[test]
fn a_change_timeline_event_of_a_table_label_in_another_case_reads_its_mark() {
    let person = who("User", "Octo-Person", 101);
    let labeled = |name: &str| {
        format!(
            r#"{{"__typename":"LabeledEvent","createdAt":"2026-11-20T13:00:00Z","actor":{person},"label":{{"name":"{name}"}}}}"#
        )
    };
    let p = played_with_bot(vec![activity_q(7, 50).step(ok(&timeline(
        7,
        3,
        &[labeled("Epic"), labeled("epic "), labeled("epics")],
    )))]);
    let got = p
        .code_host(&ours())
        .activity(no(7), Window::Last(n(50)))
        .unwrap();
    p.all_asked();
    let what: Vec<ChangeHappened> = got.items.iter().map(|e| e.what.clone()).collect();
    assert_eq!(
        what,
        [
            ChangeHappened::Marked(tehas_ports::Mark::Epic),
            ChangeHappened::Marked(project("epic ")),
            ChangeHappened::Marked(project("epics")),
        ]
    );
}

fn project(name: &str) -> tehas_ports::Mark {
    tehas_ports::Mark::Project(tehas_ports::MarkName::new(name).expect("a mark name"))
}

#[test]
fn an_event_with_no_time_is_malformed() {
    let no_time = r#"{"__typename":"IssueComment","createdAt":null,"author":null}"#.to_owned();
    let p = played(vec![activity_q(7, 50).step(ok(&timeline(
        7,
        1,
        &[no_time],
    )))]);
    assert_eq!(
        p.code_host(&ours())
            .activity(no(7), Window::Last(n(50)))
            .map(|_| ()),
        Err(Outcome::Unread(Unread::Malformed))
    );
}

#[test]
fn an_answer_of_another_pull_request_or_more_than_its_count_is_inconsistent() {
    for answer in [
        timeline(8, 1, &every_kind()[..1]),
        timeline(7, 1, &every_kind()[..2]),
    ] {
        let p = played(vec![activity_q(7, 50).step(ok(&answer))]);
        assert_eq!(
            p.code_host(&ours())
                .activity(no(7), Window::Last(n(50)))
                .map(|_| ()),
            Err(Outcome::Unread(Unread::Inconsistent))
        );
    }
}

#[test]
fn a_window_past_one_question_is_refused_with_no_request() {
    let p = played(Vec::new());
    let mut h = p.code_host(&ours());
    for w in [Window::Last(n(101)), Window::Whole(bound(10))] {
        assert_eq!(
            h.activity(no(7), w).map(|_| ()),
            Err(Outcome::Refused(Refusal::Unsupported))
        );
    }
    p.all_asked();
}

#[test]
fn every_failure_of_activity_is_its_outcome() {
    every_failure(&Read {
        name: "activity",
        steps: vec![(activity_q(7, 50), ok(&timeline(7, 1, &every_kind()[..1])))],
        run: |p| {
            p.code_host(&ours())
                .activity(no(7), Window::Last(n(50)))
                .map(|_| ())
        },
        unlike: Vec::new(),
    });
}

fn activity_ask(window: Window) -> ChangeAsk {
    ChangeAsk {
        filter: ChangeFilter::default(),
        files: None,
        closing: false,
        siblings: None,
        activity: Some(window),
    }
}

#[test]
fn open_changes_read_each_changes_activity_by_its_own_question() {
    let pulls = page(
        2,
        None,
        &[pr(1, "OPEN", &[], "null"), pr(2, "OPEN", &[], "null")],
        None,
    );
    let last = NonZeroU32::new(50).unwrap();
    let p = played(vec![
        changes_q(&ChangeFilter::default(), None).step(ok(&pulls)),
        activity_q(1, 50).step(ok(&timeline(1, 1, &every_kind()[1..2]))),
        activity_q(2, 50).step(ok(&timeline(2, 0, &[]))),
    ]);
    let got = work(&p)
        .open_changes(&activity_ask(Window::Last(last)), bound(100))
        .unwrap();
    p.all_asked();
    let items = got.items();
    let one = items[0].activity.as_ref().unwrap();
    assert_eq!(one.items.len(), 1);
    assert!(!one.more);
    assert!(items[1].activity.as_ref().unwrap().items.is_empty());
}

#[test]
fn open_changes_refuse_a_window_activity_does_not_answer_before_any_request() {
    for w in [Window::Last(n(101)), Window::Whole(bound(10))] {
        let p = played(Vec::new());
        assert_eq!(
            work(&p)
                .open_changes(&activity_ask(w), bound(10))
                .map(|_| ()),
            Err(Outcome::Refused(Refusal::Unsupported))
        );
        p.all_asked();
    }
}

#[test]
fn one_changes_activity_failing_fails_the_read() {
    let pulls = page(1, None, &[pr(1, "OPEN", &[], "null")], None);
    let p = played(vec![
        changes_q(&ChangeFilter::default(), None).step(ok(&pulls)),
        activity_q(1, 50).step(ok(&timeline(2, 0, &[]))),
    ]);
    assert_eq!(
        work(&p)
            .open_changes(&activity_ask(Window::Last(n(50))), bound(100))
            .map(|_| ()),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
}

#[test]
fn a_change_gone_before_its_activity_is_read_is_left_out() {
    let pulls = page(
        2,
        None,
        &[pr(1, "OPEN", &[], "null"), pr(2, "OPEN", &[], "null")],
        None,
    );
    let gone = r#"{"data":{"repository":{"pullRequest":null}},"errors":[{"type":"NOT_FOUND","path":["repository","pullRequest"],"message":"Could not resolve to a PullRequest with the number of 1."}]}"#;
    let p = played(vec![
        changes_q(&ChangeFilter::default(), None).step(ok(&pulls)),
        activity_q(1, 50).step(ok(gone)),
        activity_q(2, 50).step(ok(&timeline(2, 0, &[]))),
    ]);
    let got = work(&p)
        .open_changes(&activity_ask(Window::Last(n(50))), bound(100))
        .unwrap();
    p.all_asked();
    let left: Vec<u64> = got.items().iter().map(|i| i.change.no.get()).collect();
    assert_eq!(left, [2]);
}

fn undated(kind: &str) -> String {
    format!(r#"{{"__typename":"{kind}"}}"#)
}

fn comment_at(at: &str) -> String {
    format!(r#"{{"__typename":"IssueComment","createdAt":"{at}","author":null}}"#)
}

fn read_of(nodes: &[String]) -> Result<Vec<(ChangeHappened, i64)>, Outcome> {
    let total = nodes.len() as u64;
    let p = played(vec![activity_q(7, 50).step(ok(&timeline(7, total, nodes)))]);
    p.code_host(&ours())
        .activity(no(7), Window::Last(n(50)))
        .map(|t| t.items.into_iter().map(|e| (e.what, e.at.secs())).collect())
}

#[test]
fn an_undated_item_between_two_dated_ones_takes_the_next_ones_time() {
    let got = read_of(&[
        comment_at("2026-11-20T10:00:00Z"),
        undated("PullRequestReviewThread"),
        comment_at("2026-11-20T12:00:00Z"),
    ])
    .unwrap();
    let (first, next) = (got[0].1, got[2].1);
    assert_eq!(got.len(), 3, "every kind is given");
    assert_eq!(got[1], (ChangeHappened::Unknown, next));
    assert!(first < next);
}

#[test]
fn an_undated_item_at_the_end_takes_the_previous_ones_time() {
    let got = read_of(&[
        comment_at("2026-11-20T10:00:00Z"),
        undated("PullRequestRevisionMarker"),
    ])
    .unwrap();
    assert_eq!(got[1], (ChangeHappened::Unknown, got[0].1));
}

#[test]
fn a_read_with_no_dated_item_is_malformed() {
    assert_eq!(
        read_of(&[undated("PullRequestReviewThread"), undated("SomeNewEvent")]).map(|_| ()),
        Err(Outcome::Unread(Unread::Malformed))
    );
    assert_eq!(read_of(&[]).map(|v| v.len()), Ok(0), "no items is no fault");
}

#[test]
fn a_pending_review_and_a_mark_event_with_no_label_are_left_out() {
    let got = read_of(&[
        r#"{"__typename":"PullRequestReview","state":"PENDING","createdAt":"2026-11-20T09:00:00Z","author":null}"#.to_owned(),
        r#"{"__typename":"LabeledEvent","createdAt":"2026-11-20T09:30:00Z","actor":null,"label":null}"#.to_owned(),
        comment_at("2026-11-20T10:00:00Z"),
    ])
    .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].0, ChangeHappened::Commented);
}

#[test]
fn dated_fills_from_the_next_then_the_previous() {
    use super::super::code_host::dated;
    use tehas_ports::At;
    let t = |s| Some(At::new(s));
    assert_eq!(
        dated(&[None, t(5), None, None, t(9), None]).unwrap(),
        [5, 5, 9, 9, 9, 9].map(At::new)
    );
}

#[test]
fn every_kind_is_asked_with_no_filter_on_the_timeline() {
    let q = activity_query();
    assert!(!q.contains("itemTypes"), "{q}");
}
