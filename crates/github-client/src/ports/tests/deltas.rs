//! Slice 14's deltas over hand-made replays: each list oldest first, a
//! page of the bound across passes by the stored cursor, nothing given
//! twice or lost when many change in one second, comments split between
//! issues and pull requests, markers read out of a comment's body, and
//! the failures a read meets.

use std::time::{Duration, Instant};

use tehas_ports::{
    Actor, BlueprintNo, Blueprints, Bound, ChangeNo, Cursor, Marker, Outcome, ParkMarker, Passing,
    Refusal, Scope, Sent, Sha256, Tickets,
};

use super::super::code_host::changes_ask;
use super::super::deltas::{On, issues_question, on_of};
use super::super::marker_text::typed;
use super::C;
use super::code_host_reads::{every, page, pr};
use super::issues::*;
use super::reads::Q;

const T3: &str = "2026-01-04T00:00:00Z";
const COMMENTS: &str = "/repos/acme/web/issues/comments?sort=updated&direction=asc&per_page=100";

fn bound(n: u32) -> Bound {
    Bound::new(n).expect("a bound")
}

/// The question of the issues since `since`, from `cursor`.
fn issues_ask(since: Option<&str>, cursor: Option<&str>) -> String {
    let mut v = vars(None, None);
    v.push((
        "since",
        since.map_or(super::super::issue_reads::Var::Null, |s| {
            super::super::issue_reads::Var::Text(s.to_owned())
        }),
    ));
    v.push((
        "cursor",
        cursor.map_or(super::super::issue_reads::Var::Null, |c| {
            super::super::issue_reads::Var::Text(c.to_owned())
        }),
    ));
    body(&issues_question(), &v)
}

/// A page of issues `nodes`, its next cursor `next`.
fn issues_page(nodes: &[Issue], next: Option<&str>) -> String {
    let nodes: Vec<String> = nodes.iter().map(Issue::json).collect();
    data(format!(
        r#"{{"issues":{{"pageInfo":{},"nodes":[{}]}}}}"#,
        info(next, None),
        nodes.join(",")
    ))
}

fn issue(n: u64, updated: &'static str) -> Issue {
    let mut i = Issue::new(n);
    i.updated = updated;
    i
}

/// A REST comment `id` on `kind` (`issues` or `pull`) `n`.
fn rest_comment(id: u64, kind: &str, n: u64, body: &str, updated: &str) -> String {
    serde_json::json!({
        "id": id,
        "html_url": format!("{WEB}/{kind}/{n}#issuecomment-{id}"),
        "body": body,
        "user": { "login": "octo-person", "id": 101, "type": "User" },
        "created_at": T0,
        "updated_at": updated,
    })
    .to_string()
}

fn get(path: &str, answer: super::super::replay::Heard) -> super::super::replay::Step {
    Q::Get(path.to_owned()).step(answer)
}

fn numbers_of(d: &tehas_ports::TicketDelta) -> Vec<u64> {
    d.tickets
        .iter()
        .map(|t| super::super::tickets::number(&t.digest.key).expect("a number"))
        .collect()
}

#[test]
fn a_ticket_delta_pages_over_passes_by_its_cursor_with_none_given_twice() {
    // Three change in one second, then one each second after.
    let all = || {
        vec![
            issue(1, T1),
            issue(2, T1),
            issue(3, T1),
            issue(4, T2),
            issue(5, T3),
        ]
    };
    let (site, player) = played(vec![
        step(issues_ask(None, None), ok(issues_page(&all(), None))),
        // GitHub's since takes the second it names: 1 to 3 come again.
        step(issues_ask(Some(T1), None), ok(issues_page(&all(), None))),
        step(
            issues_ask(Some(T2), None),
            ok(issues_page(&all()[3..], None)),
        ),
    ]);
    let mut h = items(&site);
    let one = Tickets::delta(&mut h, None, bound(2)).expect("the first page");
    assert_eq!(numbers_of(&one), [1, 2]);
    assert!(one.more);
    assert!(one.notes.is_empty());
    let two = Tickets::delta(&mut h, Some(&one.next), bound(2)).expect("the second page");
    assert_eq!(numbers_of(&two), [3, 4]);
    assert!(two.more);
    let three = Tickets::delta(&mut h, Some(&two.next), bound(2)).expect("the last page");
    assert_eq!(numbers_of(&three), [5]);
    assert!(!three.more);
    assert_eq!(three.tickets[0].text, "What to build.");
    all_played(&player);
}

#[test]
fn a_ticket_delta_reads_on_past_a_page() {
    let (site, player) = played(vec![
        step(
            issues_ask(None, None),
            ok(issues_page(&[issue(1, T1)], Some("c1"))),
        ),
        step(
            issues_ask(None, Some("c1")),
            ok(issues_page(&[issue(2, T2)], None)),
        ),
    ]);
    let got = Tickets::delta(&mut items(&site), None, bound(10)).expect("a delta");
    assert_eq!(numbers_of(&got), [1, 2]);
    assert!(!got.more);
    all_played(&player);
}

/// A park marker of blueprint 1, written by the table.
fn park() -> (Marker, String) {
    let sig = Sha256::new("a".repeat(64)).expect("a sig");
    let m = Marker::Park(ParkMarker::new(BlueprintNo::new(1).unwrap(), sig));
    let text = typed(&m).expect("a writable marker");
    (m, text)
}

#[test]
fn a_blueprint_delta_takes_issue_comments_and_reads_their_markers() {
    let (marker, text) = park();
    let comments = format!(
        "[{},{}]",
        rest_comment(501, "issues", 1, &format!("Parked.\n{text}"), T2),
        rest_comment(502, "pull", 9, "On the pull request.", T2),
    );
    let (site, player) = played(vec![
        step(
            issues_ask(None, None),
            ok(issues_page(&[issue(1, T1)], None)),
        ),
        get(COMMENTS, ok(comments)),
    ]);
    let got = Blueprints::delta(&mut items(&site), None, bound(10)).expect("a delta");
    assert_eq!(got.blueprints.len(), 1);
    assert_eq!(got.blueprints[0].no.get(), 1);
    assert!(got.blueprints[0].open);
    assert_eq!(got.comments.len(), 1);
    let (no, c) = &got.comments[0];
    assert_eq!(no.get(), 1);
    assert_eq!(c.id.as_str(), "501");
    assert_eq!(c.body, "Parked.");
    assert_eq!(c.markers, vec![marker]);
    assert_eq!(c.edited.map(|e| e.secs()), at_secs(T2));
    assert!(!got.more);
    all_played(&player);
}

fn at_secs(t: &str) -> Option<i64> {
    crate::app::epoch_of(t).and_then(|s| i64::try_from(s).ok())
}

#[test]
fn a_change_delta_takes_pull_request_comments_alone() {
    let every = every();
    let (query, ask) = changes_ask(OWNER, NAME, &every).expect("a question");
    let comments = format!(
        "[{},{}]",
        rest_comment(501, "issues", 1, "On the issue.", T1),
        rest_comment(502, "pull", 9, "On the pull request.", T2),
    );
    let (site, player) = played(vec![
        Q::ask(&query, &ask).step(ok(page(1, None, &[pr(9, "OPEN", &[], "null")], None))),
        get(COMMENTS, ok(comments)),
    ]);
    let mut code = site
        .code_host_until(
            &Actor::Ours(Scope::Full),
            C,
            Instant::now() + Duration::from_secs(20),
        )
        .expect("a code host");
    let got = code.delta(None, bound(10)).expect("a delta");
    assert_eq!(got.changes.len(), 1);
    assert_eq!(got.changes[0].no, ChangeNo::new(9).unwrap());
    assert_eq!(got.comments.len(), 1);
    assert_eq!(got.comments[0].0, ChangeNo::new(9).unwrap());
    assert_eq!(got.comments[0].1.body, "On the pull request.");
    // The pull request changed before its comment: it comes first, and
    // the cursor names both.
    assert!(got.next.as_str().starts_with("v1 changes i="));
    all_played(&player);
}

#[test]
fn the_comments_read_on_by_the_link_header() {
    let next = format!("{COMMENTS}&page=2");
    let link = format!("<https://api.github.com{next}>; rel=\"next\"");
    let (site, player) = played(vec![
        step(issues_ask(None, None), ok(issues_page(&[], None))),
        get(
            COMMENTS,
            with_headers(
                200,
                &format!("[{}]", rest_comment(501, "issues", 1, "One.", T1)),
                &[("link", link)],
            ),
        ),
        get(
            &next,
            ok(format!("[{}]", rest_comment(502, "issues", 2, "Two.", T2))),
        ),
    ]);
    let got = Blueprints::delta(&mut items(&site), None, bound(10)).expect("a delta");
    let ids: Vec<&str> = got.comments.iter().map(|(_, c)| c.id.as_str()).collect();
    assert_eq!(ids, ["501", "502"]);
    all_played(&player);
}

#[test]
fn a_cursor_not_the_adapters_is_refused_with_nothing_sent() {
    let (site, player) = played(Vec::new());
    let mut h = items(&site);
    for bad in [
        "2026-01-01T00:00:00Z",
        "v2 tickets i=- c=-",
        "v1 blueprints i=- c=-",
        "v1 tickets i=12:01 c=-",
        "v1 tickets i=12:1,1 c=-",
        "v1 tickets i=- c=-x",
    ] {
        let got = Tickets::delta(&mut h, Some(&Cursor::new(bad)), bound(5));
        assert_eq!(
            got.map(|_| ()),
            Err(Outcome::Refused(Refusal::Invalid)),
            "{bad}"
        );
    }
    all_played(&player);
}

#[test]
fn a_spent_budget_and_a_past_deadline_give_their_outcome() {
    let (site, player) = played(vec![step(issues_ask(None, None), status(429, ""))]);
    let got = Tickets::delta(&mut items(&site), None, bound(5));
    assert!(matches!(got, Err(Outcome::Spent { .. })), "{got:?}");
    all_played(&player);

    let (site, player) = played(Vec::new());
    let mut late = items_until(&site, Instant::now());
    let got = Blueprints::delta(&mut late, None, bound(5)).map(|_| ());
    assert_eq!(
        got,
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::No
        })
    );
    all_played(&player);
}

#[test]
fn a_comment_address_names_its_issue_or_pull_request() {
    let on = |url: &str| on_of(url, "acme", "web", 7);
    assert_eq!(
        on("https://github.com/acme/web/issues/3#issuecomment-7"),
        Some(On::Issue(3))
    );
    assert_eq!(
        on("https://github.com/Acme/Web/pull/4#issuecomment-7"),
        Some(On::Change(4))
    );
    for bad in [
        "https://github.com/acme/web/issues/3#issuecomment-8",
        "https://github.com/acme/other/issues/3#issuecomment-7",
        "https://github.com/acme/web/discussions/3#issuecomment-7",
        "https://github.com/acme/web/issues/03#issuecomment-7",
        "https://github.com/acme/web/issues/3",
    ] {
        assert_eq!(on(bad), None, "{bad}");
    }
}

#[test]
fn the_tickets_delta_law_holds_over_passes() {
    let all = || {
        vec![
            issue(1, T1),
            issue(2, T1),
            issue(3, T1),
            issue(4, T2),
            issue(5, T3),
        ]
    };
    let (site, player) = played(vec![
        // The whole delta, then three pages, then the read after them.
        step(issues_ask(None, None), ok(issues_page(&all(), None))),
        step(issues_ask(None, None), ok(issues_page(&all(), None))),
        step(issues_ask(Some(T1), None), ok(issues_page(&all(), None))),
        step(
            issues_ask(Some(T2), None),
            ok(issues_page(&all()[3..], None)),
        ),
        step(
            issues_ask(Some(T3), None),
            ok(issues_page(&all()[4..], None)),
        ),
    ]);
    let mut h = items(&site);
    assert_eq!(
        tehas_ports::laws::delta::tickets_page_on(&mut h, None, bound(2)),
        Ok(())
    );
    all_played(&player);
}

#[test]
fn the_blueprints_delta_law_holds_with_comments_between_issues() {
    let issues = || vec![issue(1, T1), issue(2, T2)];
    let comments = |from: usize| {
        let all = [
            rest_comment(501, "issues", 1, "First.", T1),
            rest_comment(502, "issues", 2, "Second.", T3),
        ];
        format!("[{}]", all[from..].join(","))
    };
    let since = |t: &str| format!("{COMMENTS}&since={t}");
    let (site, player) = played(vec![
        step(issues_ask(None, None), ok(issues_page(&issues(), None))),
        get(COMMENTS, ok(comments(0))),
        step(issues_ask(None, None), ok(issues_page(&issues(), None))),
        get(COMMENTS, ok(comments(0))),
        step(issues_ask(Some(T1), None), ok(issues_page(&issues(), None))),
        get(&since(T1), ok(comments(0))),
        step(
            issues_ask(Some(T2), None),
            ok(issues_page(&issues()[1..], None)),
        ),
        get(&since(T3), ok(comments(1))),
    ]);
    let mut h = items(&site);
    assert_eq!(
        tehas_ports::laws::delta::blueprints_page_on(&mut h, None, bound(2)),
        Ok(())
    );
    all_played(&player);
}

#[test]
fn a_change_delta_pages_on_by_its_cursor_through_one_second() {
    let every = every();
    let (first, first_ask) = changes_ask(OWNER, NAME, &every).expect("a question");
    // Both pull requests changed in the same second.
    let updated = "2026-11-22T08:00:00Z";
    let mut since = every.clone();
    since.updated_since = at_secs(updated).map(tehas_ports::At::new);
    let (later, later_ask) = changes_ask(OWNER, NAME, &since).expect("a question");
    let two = || vec![pr(1, "OPEN", &[], "null"), pr(2, "OPEN", &[], "null")];
    let (site, player) = played(vec![
        Q::ask(&first, &first_ask).step(ok(page(2, None, &two(), None))),
        get(COMMENTS, ok("[]".to_owned())),
        Q::ask(&later, &later_ask).step(ok(page(2, None, &two(), None))),
        get(COMMENTS, ok("[]".to_owned())),
    ]);
    let mut code = site
        .code_host_until(
            &Actor::Ours(Scope::Full),
            C,
            Instant::now() + Duration::from_secs(20),
        )
        .expect("a code host");
    let one = code.delta(None, bound(1)).expect("the first page");
    assert_eq!(one.changes.len(), 1);
    assert_eq!(one.changes[0].no, ChangeNo::new(1).unwrap());
    assert!(one.more);
    let two = code
        .delta(Some(&one.next), bound(1))
        .expect("the next page");
    assert_eq!(two.changes.len(), 1);
    assert_eq!(two.changes[0].no, ChangeNo::new(2).unwrap());
    assert!(!two.more);
    all_played(&player);
}
