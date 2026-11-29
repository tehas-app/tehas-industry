//! `CodeHost::checks`'s fold by workflow and event (Decided 129 as
//! amended by tehas#3251), over hand-made replays: where GitHub's workflow
//! runs place a check suite, a newer run of the same workflow and event
//! supersedes the older; a suite they do not place keeps the fold by App,
//! suite and name; a read that cannot place the suites fails.

use tehas_ports::{
    CheckStatus, CommitId, Conclusion, Outcome, Overall, Passing, Pool, Sent, Unread,
};

use super::super::code_host::{runs_path, statuses_path};
use super::reads::{Played, Q, answer, ok, ours, played, sample};

const HEAD: &str = "2222222222222222222222222222222222222222";

fn commit() -> CommitId {
    CommitId::new(HEAD).expect("a commit")
}

fn runs_q(name: Option<&str>) -> Q {
    Q::Get(runs_path("acme", "web", &commit(), name, 1))
}

fn statuses_q() -> Q {
    Q::Get(statuses_path("acme", "web", &commit(), 1))
}

/// Page `page` of the commit's workflow runs, written out here so the
/// test holds GitHub's path on its own.
fn workflows_q(page: u32) -> Q {
    Q::Get(format!(
        "/repos/acme/web/actions/runs?head_sha={HEAD}&exclude_pull_requests=true&per_page=100&page={page}"
    ))
}

/// A check run of App 2: `state` is a conclusion of a completed run, or
/// `queued` or `in_progress`; `started` an hour of 2026-11-28, or none.
fn run(id: u64, name: &str, state: &str, suite: u64, started: Option<u32>) -> String {
    let (status, conclusion) = match state {
        "queued" | "in_progress" => (state, "null".to_owned()),
        word => ("completed", format!(r#""{word}""#)),
    };
    let started = started.map_or("null".to_owned(), |h| {
        format!(r#""2026-11-28T{h:02}:00:00Z""#)
    });
    format!(
        r#"{{"id":{id},"name":"{name}","status":"{status}","conclusion":{conclusion},"started_at":{started},"app":{{"id":2,"slug":"github-actions"}},"check_suite":{{"id":{suite}}}}}"#
    )
}

fn runs(list: &[String]) -> String {
    format!(
        r#"{{"total_count":{},"check_runs":[{}]}}"#,
        list.len(),
        list.join(",")
    )
}

/// A workflow run `id` of workflow `workflow` for `event`, in `suite`.
fn wf(id: u64, workflow: u64, event: &str, suite: u64) -> String {
    format!(
        r#"{{"id":{id},"name":"ci","workflow_id":{workflow},"event":"{event}","check_suite_id":{suite},"run_attempt":1,"status":"completed"}}"#
    )
}

fn workflows(total: usize, list: &[String]) -> String {
    format!(
        r#"{{"total_count":{total},"workflow_runs":[{}]}}"#,
        list.join(",")
    )
}

/// The checks of the commit over the runs `r`, the workflow runs `w` (one
/// page) and no status.
fn checks_of(
    name: Option<&str>,
    r: &str,
    w: &str,
) -> (Played, Result<tehas_ports::Checks, Outcome>) {
    let p = played(vec![
        runs_q(name).step(ok(r)),
        workflows_q(1).step(ok(w)),
        statuses_q().step(ok(sample!("statuses_none.json"))),
    ]);
    let got = p.code_host(&ours()).checks(&commit(), name);
    (p, got)
}

type Named = Vec<(String, CheckStatus)>;

fn named(got: &Result<tehas_ports::Checks, Outcome>) -> Result<(Named, Overall), Outcome> {
    got.clone().map(|c| {
        let runs = c.runs.iter().map(|r| (r.name.clone(), r.status)).collect();
        (runs, c.overall)
    })
}

fn want(runs: &[(&str, CheckStatus)], overall: Overall) -> Result<(Named, Overall), Outcome> {
    Ok((
        runs.iter().map(|(n, s)| ((*n).to_owned(), *s)).collect(),
        overall,
    ))
}

const PASSED: CheckStatus = CheckStatus::Done(Conclusion::Passed);
const FAILED: CheckStatus = CheckStatus::Done(Conclusion::Failed);

#[test]
fn a_rerun_in_a_new_suite_that_passes_supersedes_the_older_failure() {
    let r = runs(&[
        run(10, "build", "failure", 100, Some(10)),
        run(11, "lint", "success", 200, Some(11)),
        run(12, "build", "success", 200, Some(11)),
    ]);
    let w = workflows(2, &[wf(500, 7, "push", 100), wf(501, 7, "push", 200)]);
    let (p, got) = checks_of(None, &r, &w);
    assert_eq!(
        named(&got),
        want(&[("build", PASSED), ("lint", PASSED)], Overall::Pass)
    );
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 3);
    // Asked by name, the same fold.
    let r = runs(&[
        run(10, "build", "failure", 100, Some(10)),
        run(12, "build", "success", 200, Some(11)),
    ]);
    let (p, got) = checks_of(Some("build"), &r, &w);
    assert_eq!(named(&got), want(&[("build", PASSED)], Overall::Pass));
    p.all_asked();
}

#[test]
fn the_newest_run_of_a_workflow_and_event_is_the_latest_started() {
    // A scheduled run started later holds over one with a larger id that
    // started earlier.
    let r = runs(&[
        run(15, "build", "failure", 100, Some(12)),
        run(20, "build", "success", 300, Some(9)),
    ]);
    let w = workflows(
        2,
        &[wf(500, 7, "schedule", 100), wf(501, 7, "schedule", 300)],
    );
    let (p, got) = checks_of(None, &r, &w);
    assert_eq!(named(&got), want(&[("build", FAILED)], Overall::Fail));
    p.all_asked();
    // A run not yet started is the newest.
    let r = runs(&[
        run(31, "build", "success", 500, Some(13)),
        run(30, "build", "queued", 400, None),
    ]);
    let w = workflows(2, &[wf(500, 7, "push", 400), wf(501, 7, "push", 500)]);
    let (_, got) = checks_of(None, &r, &w);
    assert_eq!(
        named(&got),
        want(&[("build", CheckStatus::Queued)], Overall::Pending)
    );
    // At one start, the larger id.
    let r = runs(&[
        run(41, "build", "success", 200, Some(8)),
        run(40, "build", "failure", 100, Some(8)),
    ]);
    let w = workflows(2, &[wf(500, 7, "push", 100), wf(501, 7, "push", 200)]);
    let (_, got) = checks_of(None, &r, &w);
    assert_eq!(named(&got), want(&[("build", PASSED)], Overall::Pass));
}

#[test]
fn two_workflows_with_a_job_of_one_name_stay_apart() {
    let r = runs(&[
        run(10, "build", "failure", 100, Some(10)),
        run(12, "build", "success", 200, Some(11)),
    ]);
    // Two workflows: a pass of one never hides the other's failure.
    let w = workflows(2, &[wf(500, 7, "push", 100), wf(501, 8, "push", 200)]);
    let (p, got) = checks_of(None, &r, &w);
    assert_eq!(
        named(&got),
        want(&[("build", FAILED), ("build", PASSED)], Overall::Fail)
    );
    p.all_asked();
    // One workflow's runs of two events stay apart too.
    let w = workflows(
        2,
        &[wf(500, 7, "push", 100), wf(501, 7, "pull_request", 200)],
    );
    let (p, got) = checks_of(None, &r, &w);
    assert_eq!(
        named(&got),
        want(&[("build", FAILED), ("build", PASSED)], Overall::Fail)
    );
    p.all_asked();
}

#[test]
fn a_suite_no_workflow_run_places_keeps_the_fold_by_suite() {
    let r = runs(&[
        run(10, "build", "failure", 100, Some(10)),
        run(11, "build", "failure", 200, Some(10)),
        run(12, "build", "success", 300, Some(11)),
    ]);
    // Suite 100 is not placed: its failure is held beside the newest run
    // of workflow 7.
    let w = workflows(2, &[wf(500, 7, "push", 200), wf(501, 7, "push", 300)]);
    let (p, got) = checks_of(None, &r, &w);
    assert_eq!(
        named(&got),
        want(&[("build", FAILED), ("build", PASSED)], Overall::Fail)
    );
    p.all_asked();
    // No workflow run at all: every suite keeps its own newest run.
    let (p, got) = checks_of(None, &r, &workflows(0, &[]));
    assert_eq!(
        named(&got),
        want(
            &[("build", FAILED), ("build", FAILED), ("build", PASSED)],
            Overall::Fail
        )
    );
    p.all_asked();
}

#[test]
fn no_workflow_read_where_no_name_stands_in_two_suites() {
    let r = runs(&[
        run(10, "build", "failure", 100, Some(10)),
        run(11, "build", "success", 100, Some(11)),
        run(12, "lint", "success", 200, Some(11)),
    ]);
    let p = played(vec![
        runs_q(None).step(ok(&r)),
        statuses_q().step(ok(sample!("statuses_none.json"))),
    ]);
    let got = p.code_host(&ours()).checks(&commit(), None);
    assert_eq!(
        named(&got),
        want(&[("build", PASSED), ("lint", PASSED)], Overall::Pass)
    );
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 2);
}

fn two_suites() -> String {
    runs(&[
        run(10, "build", "failure", 100, Some(10)),
        run(12, "build", "success", 200, Some(11)),
    ])
}

/// The checks over `two_suites` when the workflow read answers `heard`.
fn failed_with(heard: tehas_ports::Outcome, status: u16, body: &str) {
    let p = played(vec![
        runs_q(None).step(ok(&two_suites())),
        workflows_q(1).step(answer(status, body)),
    ]);
    assert_eq!(
        p.code_host(&ours()).checks(&commit(), None).map(|_| ()),
        Err(heard),
        "{status} {body}"
    );
    p.all_asked();
}

#[test]
fn a_workflow_read_refused_is_forbidden_and_one_that_cannot_place_is_unread() {
    failed_with(
        Outcome::Forbidden,
        403,
        r#"{"message":"Resource not accessible by integration"}"#,
    );
    failed_with(
        Outcome::Unread(Unread::Inconsistent),
        404,
        r#"{"message":"Not Found"}"#,
    );
    failed_with(
        Outcome::Unread(Unread::Inconsistent),
        422,
        r#"{"message":"Validation Failed"}"#,
    );
    failed_with(Outcome::Unread(Unread::Malformed), 200, "not json");
    // One suite placed in two workflows: the site's answer disagrees.
    let w = workflows(
        3,
        &[
            wf(500, 7, "push", 100),
            wf(501, 8, "push", 100),
            wf(502, 7, "push", 200),
        ],
    );
    failed_with(Outcome::Unread(Unread::Inconsistent), 200, &w);
    // GitHub down is an outage like any read's, for the caller to wait
    // out, not an answer that places nothing.
    failed_with(
        Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe,
        },
        502,
        "",
    );
}

fn filler(ids: std::ops::Range<u64>) -> Vec<String> {
    ids.map(|i| wf(1000 + i, 9, "push", 5000 + i)).collect()
}

#[test]
fn the_workflow_runs_are_read_whole_to_the_bound() {
    // 101 workflow runs over two pages; suite 200 is placed on the second.
    let mut first = vec![wf(500, 7, "push", 100)];
    first.extend(filler(1..100));
    let second = vec![wf(501, 7, "push", 200)];
    let p = played(vec![
        runs_q(None).step(ok(&two_suites())),
        workflows_q(1).step(ok(&workflows(101, &first))),
        workflows_q(2).step(ok(&workflows(101, &second))),
        statuses_q().step(ok(sample!("statuses_none.json"))),
    ]);
    let got = p.code_host(&ours()).checks(&commit(), None);
    assert_eq!(named(&got), want(&[("build", PASSED)], Overall::Pass));
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 4);
    // Past the bound: cut, never a fold of part of them.
    let p = played(vec![
        runs_q(None).step(ok(&two_suites())),
        workflows_q(1).step(ok(&workflows(1001, &first))),
    ]);
    assert_eq!(
        p.code_host(&ours()).checks(&commit(), None).map(|_| ()),
        Err(Outcome::Unread(Unread::Cut))
    );
    p.all_asked();
    // Pages that disagree, repeat a run or end short: inconsistent.
    for page in [
        workflows(102, &second),
        workflows(101, &[wf(500, 7, "push", 100)]),
        workflows(101, &[]),
    ] {
        let p = played(vec![
            runs_q(None).step(ok(&two_suites())),
            workflows_q(1).step(ok(&workflows(101, &first))),
            workflows_q(2).step(ok(&page)),
        ]);
        assert_eq!(
            p.code_host(&ours()).checks(&commit(), None).map(|_| ()),
            Err(Outcome::Unread(Unread::Inconsistent)),
            "{page}"
        );
        p.all_asked();
    }
}
