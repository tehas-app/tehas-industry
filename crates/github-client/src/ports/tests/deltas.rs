//! Slice 14's deltas over hand-made replays: each list oldest first, a
//! page of the bound across passes by the stored cursor, nothing given
//! twice or lost when many change in one second, comments split between
//! issues and pull requests, markers read out of a comment's body, and
//! the failures a read meets.

use std::time::Instant;

use tehas_ports::{
    Actor, BlueprintNo, Blueprints, Bound, ChangeNo, Cursor, Marker, Outcome, ParkMarker, Passing,
    Refusal, Scope, Sent, Sha256, Tickets,
};

use super::super::code_host::changes::{DeltaAsk, delta_query};
use super::super::deltas::{Of, On, issues_question, on_of, resume_cursor};
use super::super::marker_text::typed;
use super::C;
use super::code_host_reads::{page, pr};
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

/// The change delta's page question after `after`.
fn changes_step(after: Option<&str>, answer: String) -> super::super::replay::Step {
    let ask = DeltaAsk {
        owner: OWNER,
        name: NAME,
        after,
    };
    Q::ask(&delta_query(), &ask).step(ok(answer))
}

/// Pull request `no`, last updated at `updated`.
fn pr_at(no: u64, updated: &str) -> String {
    pr(no, "OPEN", &[], "null").replace(
        r#""updatedAt":"2026-11-22T08:00:00Z""#,
        &format!(r#""updatedAt":"{updated}""#),
    )
}

/// The comments list from `t`.
fn comments_since(t: &str) -> String {
    format!("{COMMENTS}&since={t}")
}

/// The code host handle of `site`, as the factory makes it: the deadline
/// is the site's own pass length. A hand-written few seconds only measures
/// how busy the machine is while the player answers at once (#2361). The
/// delta of a past deadline has its own test.
fn code_host(site: &super::super::site::GitHub) -> Box<dyn tehas_ports::CodeHost + Send> {
    site.code_host_until(&Actor::Ours(Scope::Full), C, site.deadline())
        .expect("a code host")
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
    let comments = format!(
        "[{},{}]",
        rest_comment(501, "issues", 1, "On the issue.", T1),
        rest_comment(502, "pull", 9, "On the pull request.", T2),
    );
    let (site, player) = played(vec![
        changes_step(None, page(1, None, &[pr(9, "OPEN", &[], "null")], None)),
        get(COMMENTS, ok(comments)),
    ]);
    let got = code_host(&site).delta(None, bound(10)).expect("a delta");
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
fn a_full_page_of_one_second_reads_on_by_the_link_header() {
    // A hundred comments in one second: asking from that second would
    // answer them again, so the next page is GitHub's.
    let next = format!("{COMMENTS}&page=2");
    let link = format!("<https://api.github.com{next}>; rel=\"next\"");
    let first: Vec<String> = (1..=100)
        .map(|i| rest_comment(1000 + i, "issues", 1, "One.", T1))
        .collect();
    let (site, player) = played(vec![
        step(issues_ask(None, None), ok(issues_page(&[], None))),
        get(
            COMMENTS,
            with_headers(200, &format!("[{}]", first.join(",")), &[("link", link)]),
        ),
        get(
            &next,
            ok(format!("[{}]", rest_comment(502, "issues", 2, "Two.", T2))),
        ),
    ]);
    let got = Blueprints::delta(&mut items(&site), None, bound(200)).expect("a delta");
    assert_eq!(got.comments.len(), 101);
    assert_eq!(got.comments[100].1.id.as_str(), "502");
    all_played(&player);
}

#[test]
fn the_comments_read_on_by_time_so_an_edit_meanwhile_is_not_lost() {
    // The first page ends at T1; the next is asked from T1, where the
    // comment edited meanwhile now stands, with the last of the first
    // page again, which is given once.
    let first: Vec<String> = (1..=100)
        .map(|i| {
            rest_comment(
                1000 + i,
                "issues",
                1,
                "One.",
                if i == 100 { T1 } else { T0 },
            )
        })
        .collect();
    let second = format!(
        "[{},{}]",
        rest_comment(1100, "issues", 1, "One.", T1),
        rest_comment(1050, "issues", 1, "Edited.", T2)
    );
    let (site, player) = played(vec![
        step(issues_ask(None, None), ok(issues_page(&[], None))),
        get(COMMENTS, ok(format!("[{}]", first.join(",")))),
        get(&comments_since(T1), ok(second)),
    ]);
    let got = Blueprints::delta(&mut items(&site), None, bound(200)).expect("a delta");
    let ids: Vec<&str> = got.comments.iter().map(|(_, c)| c.id.as_str()).collect();
    assert_eq!(
        ids.len(),
        100,
        "the edited one is not given twice in one delta"
    );
    assert!(ids.contains(&"1050") && ids.contains(&"1100"));
    all_played(&player);
}

/// A busy list of issue comments never stalls the change delta: they are
/// passed over and the mark moves past them, page by page, past the most
/// pages a pass reads, and the next delta reads on from there.
#[test]
fn a_hundred_and_one_pages_of_issue_comments_do_not_stall_the_change_delta() {
    let base = at_secs(T1).unwrap();
    let t = |k: i64| super::super::board::stamp(tehas_ports::At::new(base + k)).unwrap();
    // Comment k, on an issue, changed at base + k.
    let c = |k: i64| rest_comment(10_000 + k as u64, "issues", 1, "x", &t(k));
    let page_of = |from: i64, to: i64| {
        let all: Vec<String> = (from..=to).map(c).collect();
        format!("[{}]", all.join(","))
    };
    let mut steps = vec![changes_step(None, page(0, None, &[], None))];
    steps.push(get(COMMENTS, ok(page_of(1, 100))));
    // Each next page from the second the one before ended at: that one
    // again, then a hundred new.
    for p in 1..100 {
        steps.push(get(
            &comments_since(&t(p * 100)),
            ok(page_of(p * 100, p * 100 + 100)),
        ));
    }
    // The next pass: from the last second passed over, the rest.
    steps.push(changes_step(None, page(0, None, &[], None)));
    steps.push(get(
        &comments_since(&t(10_000)),
        ok(format!(
            "[{},{}]",
            c(10_000),
            rest_comment(99, "pull", 9, "On the pull request.", &t(10_001))
        )),
    ));
    let (site, player) = played(steps);
    let mut code = code_host(&site);
    let one = code.delta(None, bound(10)).expect("the first pass");
    assert!(one.comments.is_empty() && one.changes.is_empty());
    assert!(!one.more, "a page that gives nothing says no more");
    assert!(
        one.next
            .as_str()
            .contains(&format!("c={}:20000", base + 10_000)),
        "{}",
        one.next.as_str()
    );
    let two = code
        .delta(Some(&one.next), bound(10))
        .expect("the next pass");
    assert_eq!(two.comments.len(), 1);
    assert_eq!(two.comments[0].1.id.as_str(), "99");
    all_played(&player);
}

#[test]
fn a_comment_of_another_project_is_passed_over_and_said_once() {
    let other = serde_json::json!({
        "id": 777,
        "html_url": "https://github.com/acme/moved/issues/1#issuecomment-777",
        "body": "x",
        "user": { "login": "octo-person", "id": 101, "type": "User" },
        "created_at": T0,
        "updated_at": T1,
    })
    .to_string();
    let (site, player) = played(vec![
        step(issues_ask(None, None), ok(issues_page(&[], None))),
        get(
            COMMENTS,
            ok(format!(
                "[{other},{}]",
                rest_comment(501, "issues", 1, "One.", T2)
            )),
        ),
    ]);
    let mut h = items(&site);
    let got = Blueprints::delta(&mut h, None, bound(10)).expect("a delta");
    let ids: Vec<&str> = got.comments.iter().map(|(_, c)| c.id.as_str()).collect();
    assert_eq!(ids, ["501"]);
    let reports = tehas_ports::Reports::take_reports(&mut h);
    assert_eq!(reports.len(), 1, "{reports:?}");
    all_played(&player);
}

#[test]
fn a_cursor_not_the_adapters_is_refused_with_nothing_sent() {
    let (site, player) = played(Vec::new());
    let mut h = items(&site);
    for bad in [
        "2026-01-01T00:00:00Z",
        "v2 tickets i=- c=- p=-",
        "v1 blueprints i=- c=- p=-",
        "v1 tickets i=12:01 c=- p=-",
        "v1 tickets i=12:1,1 c=- p=-",
        "v1 tickets i=- c=-x p=-",
        "v1 tickets i=- c=- p=abc",
        "v1 tickets i=- c=-",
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
    // Both pull requests changed in the same second, on the one page.
    let updated = "2026-11-22T08:00:00Z";
    let two = || vec![pr_at(1, updated), pr_at(2, updated)];
    let (site, player) = played(vec![
        changes_step(None, page(2, None, &two(), None)),
        get(COMMENTS, ok("[]".to_owned())),
        changes_step(None, page(2, None, &two(), None)),
        get(COMMENTS, ok("[]".to_owned())),
    ]);
    let mut code = code_host(&site);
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

/// The change delta resumes at the page of GitHub's list it got to, never
/// from the start; a pull request opened meanwhile, which only lengthens
/// the list, fails nothing.
#[test]
fn a_change_delta_resumes_at_its_page() {
    let (site, player) = played(vec![
        changes_step(None, page(1, Some("Y3Vyc29yOjE="), &[pr_at(1, T1)], None)),
        changes_step(Some("Y3Vyc29yOjE="), page(2, None, &[pr_at(2, T2)], None)),
        get(COMMENTS, ok("[]".to_owned())),
        // The next pass starts at the second page; one more opened since.
        changes_step(
            Some("Y3Vyc29yOjE="),
            page(3, None, &[pr_at(2, T2), pr_at(3, T3)], None),
        ),
        get(COMMENTS, ok("[]".to_owned())),
    ]);
    let mut code = code_host(&site);
    let one = code.delta(None, bound(1)).expect("the first pass");
    assert_eq!(one.changes[0].no, ChangeNo::new(1).unwrap());
    assert!(one.more);
    assert!(
        one.next.as_str().ends_with(" p=Y3Vyc29yOjE="),
        "{}",
        one.next.as_str()
    );
    let two = code
        .delta(Some(&one.next), bound(5))
        .expect("the next pass");
    let nos: Vec<u64> = two.changes.iter().map(|c| c.no.get()).collect();
    assert_eq!(nos, [2, 3]);
    assert!(!two.more);
    all_played(&player);
}

/// tehas's law over the change delta: two pull requests in one second,
/// a comment on one between them and a third, paged two at a time.
#[test]
fn the_changes_delta_law_holds_with_comments_between_changes() {
    let all = || vec![pr_at(1, T1), pr_at(2, T1), pr_at(3, T3)];
    let comments = || format!("[{}]", rest_comment(601, "pull", 1, "On one.", T2));
    let (site, player) = played(vec![
        // The whole delta.
        changes_step(None, page(3, None, &all(), None)),
        get(COMMENTS, ok(comments())),
        // The first page: 1 and 2.
        changes_step(None, page(3, None, &all(), None)),
        get(COMMENTS, ok(comments())),
        // The second: the comment, then 3.
        changes_step(None, page(3, None, &all(), None)),
        get(COMMENTS, ok(comments())),
        // After the last page: nothing new.
        changes_step(None, page(3, None, &all(), None)),
        get(&comments_since(T2), ok(comments())),
    ]);
    let mut code = code_host(&site);
    assert_eq!(
        tehas_ports::laws::delta::changes_page_on(&mut *code, None, bound(2)),
        Ok(())
    );
    all_played(&player);
}

#[test]
fn a_cursor_of_a_second_with_no_items_reads_that_second_again() {
    let start = tehas_ports::At::new(at_secs(T1).unwrap());
    let from = resume_cursor(Of::Tickets, Some(start), None);
    assert_eq!(
        from.as_str(),
        format!("v1 tickets i={}: c=- p=-", start.secs())
    );
    let (site, player) = played(vec![step(
        issues_ask(Some(T1), None),
        ok(issues_page(&[issue(1, T1), issue(2, T2)], None)),
    )]);
    let got = Tickets::delta(&mut items(&site), Some(&from), bound(10)).expect("a delta");
    assert_eq!(numbers_of(&got), [1, 2]);
    all_played(&player);
}
