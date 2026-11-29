//! `CodeHost::checks`'s fold by workflow and event (Decided 129 as
//! amended by tehas#3251), over replays in GitHub's shapes: where GitHub's
//! workflow runs place a check suite, a newer run of the same workflow and
//! event supersedes the older, an earlier attempt of a re-run included; a
//! suite they do not place keeps the fold by App, suite and name; a read
//! that cannot place the suites fails.

use tehas_ports::{
    CheckStatus, CommitId, Conclusion, Outcome, Overall, Passing, Pool, Sent, Unread,
};

use super::super::code_host::{runs_path, statuses_path};
use super::REPO_PATH;
use super::reads::{Played, Q, Read, answer, every_failure, failures, ok, ours, played, sample};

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
        "{REPO_PATH}/actions/runs?head_sha={HEAD}&exclude_pull_requests=true&per_page=100&page={page}"
    ))
}

/// Attempt `attempt` of workflow run `run`, written out as `workflows_q`.
fn attempt_q(run: u64, attempt: u32) -> Q {
    Q::Get(format!("{REPO_PATH}/actions/runs/{run}/attempts/{attempt}"))
}

/// A check run of App 2: `state` is a conclusion of a completed run, or a
/// status of one not done (`queued`, `waiting`, `pending`, `requested`,
/// `in_progress`); `started` an hour of 2026-11-28, or none.
fn run(id: u64, name: &str, state: &str, suite: u64, started: Option<u32>) -> String {
    let (status, conclusion) = match state {
        "queued" | "waiting" | "pending" | "requested" | "in_progress" => {
            (state, "null".to_owned())
        }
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
    wf_at(id, workflow, event, suite, 1)
}

/// `wf` at attempt `attempt`: a re-run keeps the run's id.
fn wf_at(id: u64, workflow: u64, event: &str, suite: u64, attempt: u32) -> String {
    format!(
        r#"{{"id":{id},"name":"ci","workflow_id":{workflow},"event":"{event}","check_suite_id":{suite},"run_attempt":{attempt},"status":"completed"}}"#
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
fn a_newer_run_in_a_new_suite_that_passes_supersedes_the_older_failure() {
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

/// A check run of App 2 in status `status`, with no conclusion and no
/// start: a word `run` does not write, such as one GitHub adds later.
fn run_in(id: u64, name: &str, status: &str, suite: u64) -> String {
    format!(
        r#"{{"id":{id},"name":"{name}","status":"{status}","conclusion":null,"started_at":null,"app":{{"id":2,"slug":"github-actions"}},"check_suite":{{"id":{suite}}}}}"#
    )
}

#[test]
fn a_waiting_run_with_no_start_is_the_newest() {
    let w = workflows(2, &[wf(500, 7, "push", 100), wf(501, 7, "push", 200)]);
    // Each status that is not completed or in progress, with no start,
    // holds over a later started run: the four GitHub has and a word it
    // may add, which reads as waiting too.
    for word in ["queued", "waiting", "pending", "requested"] {
        let r = runs(&[
            run(10, "build", word, 100, None),
            run(12, "build", "success", 200, Some(11)),
        ]);
        let (p, got) = checks_of(None, &r, &w);
        assert_eq!(
            named(&got),
            want(&[("build", CheckStatus::Queued)], Overall::Pending),
            "{word}"
        );
        p.all_asked();
    }
    for id in [10, 20] {
        let r = runs(&[
            run_in(id, "build", "future_word", 100),
            run(12, "build", "success", 200, Some(11)),
        ]);
        let (p, got) = checks_of(None, &r, &w);
        assert_eq!(
            named(&got),
            want(&[("build", CheckStatus::Queued)], Overall::Pending),
            "{id}"
        );
        p.all_asked();
    }
}

#[test]
fn a_run_done_or_running_with_no_start_orders_its_group_by_id() {
    let w = workflows(2, &[wf(500, 7, "push", 100), wf(501, 7, "push", 200)]);
    // A newer failure with no start supersedes an older started pass.
    let r = runs(&[
        run(10, "build", "success", 100, Some(11)),
        run(20, "build", "failure", 200, None),
    ]);
    let (p, got) = checks_of(None, &r, &w);
    assert_eq!(named(&got), want(&[("build", FAILED)], Overall::Fail));
    p.all_asked();
    // So does a newer cancel with no start.
    let r = runs(&[
        run(10, "build", "success", 100, Some(11)),
        run(20, "build", "cancelled", 200, None),
    ]);
    let (_, got) = checks_of(None, &r, &w);
    assert_eq!(
        named(&got),
        want(
            &[("build", CheckStatus::Done(Conclusion::Cancelled))],
            Overall::Unknown
        )
    );
    // An older run with no start does not hide a newer started one,
    // whatever their starts.
    let r = runs(&[
        run(10, "build", "skipped", 100, None),
        run(12, "build", "failure", 200, Some(11)),
    ]);
    let (p, got) = checks_of(None, &r, &w);
    assert_eq!(named(&got), want(&[("build", FAILED)], Overall::Fail));
    p.all_asked();
    // A run in progress with no start orders by id too.
    let r = runs(&[
        run(20, "build", "in_progress", 100, None),
        run(12, "build", "failure", 200, Some(11)),
    ]);
    let (_, got) = checks_of(None, &r, &w);
    assert_eq!(
        named(&got),
        want(&[("build", CheckStatus::Running)], Overall::Pending)
    );
    // By id alone the whole group: a later start and a waiting run with
    // no start do not count.
    let w3 = workflows(
        3,
        &[
            wf(500, 7, "push", 100),
            wf(501, 7, "push", 200),
            wf(502, 7, "push", 300),
        ],
    );
    let r = runs(&[
        run(30, "build", "success", 300, Some(15)),
        run(40, "build", "failure", 100, None),
        run(35, "build", "queued", 200, None),
    ]);
    let (_, got) = checks_of(None, &r, &w3);
    assert_eq!(named(&got), want(&[("build", FAILED)], Overall::Fail));
    // Among runs that are done or running with no start, the larger id.
    let r = runs(&[
        run(11, "build", "failure", 200, None),
        run(10, "build", "success", 100, None),
    ]);
    let (_, got) = checks_of(None, &r, &w);
    assert_eq!(named(&got), want(&[("build", FAILED)], Overall::Fail));
    let r = runs(&[
        run(10, "build", "failure", 100, None),
        run(11, "build", "in_progress", 200, None),
    ]);
    let (_, got) = checks_of(None, &r, &w);
    assert_eq!(
        named(&got),
        want(&[("build", CheckStatus::Running)], Overall::Pending)
    );
    // Another group's run with no start leaves this group by start: the
    // two workflows fold apart.
    let w4 = workflows(
        3,
        &[
            wf(500, 7, "push", 100),
            wf(501, 7, "push", 200),
            wf(502, 8, "push", 300),
        ],
    );
    let r = runs(&[
        run(15, "build", "failure", 100, Some(12)),
        run(20, "build", "success", 200, Some(9)),
        run(30, "build", "success", 300, None),
    ]);
    let (_, got) = checks_of(None, &r, &w4);
    assert_eq!(
        named(&got),
        want(&[("build", FAILED), ("build", PASSED)], Overall::Fail)
    );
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
fn no_workflow_read_where_each_app_runs_each_name_once() {
    let r = runs(&[
        run(10, "build", "failure", 100, Some(10)),
        run(12, "lint", "success", 200, Some(11)),
    ]);
    let p = played(vec![
        runs_q(None).step(ok(&r)),
        statuses_q().step(ok(sample!("statuses_none.json"))),
    ]);
    let got = p.code_host(&ours()).checks(&commit(), None);
    assert_eq!(
        named(&got),
        want(&[("build", FAILED), ("lint", PASSED)], Overall::Fail)
    );
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 2);
}

#[test]
fn two_runs_of_one_name_in_one_suite_read_the_workflow_runs() {
    // Suite 100 is workflow 7 on a push. Build 10 started later than build
    // 11: by start it is the newest, though its id is smaller. The read of
    // every name and the read of build alone both place the suite, so both
    // hold build 10, as the vendored law of the two reads asks.
    let w = workflows(1, &[wf(500, 7, "push", 100)]);
    let r = runs(&[
        run(10, "build", "failure", 100, Some(13)),
        run(11, "build", "success", 100, Some(12)),
        run(12, "lint", "success", 200, Some(11)),
    ]);
    let (p, got) = checks_of(None, &r, &w);
    assert_eq!(
        named(&got),
        want(&[("build", FAILED), ("lint", PASSED)], Overall::Fail)
    );
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 3);
    let r = runs(&[
        run(10, "build", "failure", 100, Some(13)),
        run(11, "build", "success", 100, Some(12)),
    ]);
    let (p, got) = checks_of(Some("build"), &r, &w);
    assert_eq!(named(&got), want(&[("build", FAILED)], Overall::Fail));
    p.all_asked();
    // Lint alone, a single run, needs no read.
    let p = played(vec![
        runs_q(Some("lint")).step(ok(&runs(&[run(12, "lint", "success", 200, Some(11))]))),
        statuses_q().step(ok(sample!("statuses_none.json"))),
    ]);
    let got = p.code_host(&ours()).checks(&commit(), Some("lint"));
    assert_eq!(named(&got), want(&[("lint", PASSED)], Overall::Pass));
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

// ----- re-runs: one workflow run id, two attempts -----
//
// The samples `workflow_runs_rerun.json` and `workflow_run_attempt_1.json`
// are cut from GitHub's answers for a re-run of tehas-industry's vendored
// job on 2026-11-28, with fields changed. The two-suite case is made, not
// seen: GitHub's real answers kept attempt 1's suite 124924029297 for
// attempt 2 (`a_rerun_whose_attempts_share_a_suite_folds_by_start` holds
// that case). The listing sample puts attempt 2 in suite 124924029299,
// with a `check_suite_node_id` to match and a later `updated_at`, so the
// samples model a re-run in a new suite, the case the fold must place.
// Beside that, both samples put the test's head sha, the branch `feature`
// and the title `a change` in place of the real ones and change the run
// node ids; the listing changes verify's `run_number` (2692 to 2101) and
// `updated_at`, and keeps only the vendored and verify runs of five; and
// fields the adapter does not read are dropped.

/// The re-run of the samples: workflow run `RERUN` of workflow
/// `VENDORED`, listed at attempt 2 in suite `SECOND`; its attempt 1 ran in
/// suite `FIRST`.
const RERUN: u64 = 46_179_527_358;
const VENDORED: u64 = 413_852_231;
const FIRST: u64 = 124_924_029_297;
const SECOND: u64 = 124_924_029_299;

/// The re-run's check runs: attempt 1's vendored failed, attempt 2's
/// passed, and verify ran once.
fn rerun_runs(name: Option<&str>) -> String {
    let all = [
        run(10, "vendored", "failure", FIRST, Some(19)),
        run(12, "vendored", "success", SECOND, Some(20)),
        run(11, "verify", "success", 124_924_029_317, Some(19)),
    ];
    let kept: Vec<String> = all
        .into_iter()
        .filter(|r| name.is_none_or(|n| r.contains(&format!(r#""name":"{n}""#))))
        .collect();
    runs(&kept)
}

#[test]
fn an_earlier_attempt_of_a_rerun_is_placed_and_superseded() {
    for name in [None, Some("vendored")] {
        let p = played(vec![
            runs_q(name).step(ok(&rerun_runs(name))),
            workflows_q(1).step(ok(sample!("workflow_runs_rerun.json"))),
            attempt_q(RERUN, 1).step(ok(sample!("workflow_run_attempt_1.json"))),
            statuses_q().step(ok(sample!("statuses_none.json"))),
        ]);
        let got = p.code_host(&ours()).checks(&commit(), name);
        let mut runs = vec![("vendored", PASSED)];
        if name.is_none() {
            runs.push(("verify", PASSED));
        }
        assert_eq!(named(&got), want(&runs, Overall::Pass), "{name:?}");
        p.all_asked();
        assert_eq!(p.calls(Pool::Calls), 4);
    }
}

#[test]
fn a_rerun_whose_attempts_share_a_suite_folds_by_start() {
    // As GitHub answered for a re-run of tehas-industry's vendored job on
    // 2026-11-28: both attempts name one suite.
    let r = runs(&[
        run(10, "vendored", "failure", FIRST, Some(19)),
        run(12, "vendored", "success", FIRST, Some(20)),
    ]);
    let p = played(vec![
        runs_q(None).step(ok(&r)),
        workflows_q(1).step(ok(&workflows(
            1,
            &[wf_at(RERUN, VENDORED, "pull_request", FIRST, 2)],
        ))),
        attempt_q(RERUN, 1).step(ok(&wf_at(RERUN, VENDORED, "pull_request", FIRST, 1))),
        statuses_q().step(ok(sample!("statuses_none.json"))),
    ]);
    let got = p.code_host(&ours()).checks(&commit(), None);
    assert_eq!(named(&got), want(&[("vendored", PASSED)], Overall::Pass));
    p.all_asked();
}

/// The checks over the re-run's runs when its attempt 1 answers `heard`.
fn attempt_answers(heard: tehas_ports::Outcome, attempt: &str) {
    let p = played(vec![
        runs_q(None).step(ok(&rerun_runs(None))),
        workflows_q(1).step(ok(sample!("workflow_runs_rerun.json"))),
        attempt_q(RERUN, 1).step(ok(attempt)),
    ]);
    assert_eq!(
        p.code_host(&ours()).checks(&commit(), None).map(|_| ()),
        Err(heard),
        "{attempt}"
    );
    p.all_asked();
}

#[test]
fn an_attempt_that_is_not_the_one_asked_is_inconsistent() {
    let inconsistent = Outcome::Unread(Unread::Inconsistent);
    // Another run, another attempt, another workflow, another event.
    for attempt in [
        wf_at(RERUN + 1, VENDORED, "pull_request", FIRST, 1),
        wf_at(RERUN, VENDORED, "pull_request", FIRST, 2),
        wf_at(RERUN, VENDORED + 1, "pull_request", FIRST, 1),
        wf_at(RERUN, VENDORED, "push", FIRST, 1),
    ] {
        attempt_answers(inconsistent.clone(), &attempt);
    }
    // Attempt 1's suite is verify's: one suite in two workflows.
    attempt_answers(
        inconsistent,
        &wf_at(RERUN, VENDORED, "pull_request", 124_924_029_317, 1),
    );
}

#[test]
fn the_attempts_read_are_bounded_and_past_the_bound_cut() {
    // One page and 19 earlier attempts: 20 reads, the bound, read whole.
    let r = runs(&[
        run(10, "build", "failure", 100, Some(10)),
        run(12, "build", "success", 200, Some(11)),
    ]);
    let mut steps = vec![
        runs_q(None).step(ok(&r)),
        workflows_q(1).step(ok(&workflows(1, &[wf_at(500, 7, "push", 200, 20)]))),
    ];
    for n in 1..20 {
        let suite = if n == 1 { 100 } else { 1000 + u64::from(n) };
        steps.push(attempt_q(500, n).step(ok(&wf_at(500, 7, "push", suite, n))));
    }
    steps.push(statuses_q().step(ok(sample!("statuses_none.json"))));
    let p = played(steps);
    let got = p.code_host(&ours()).checks(&commit(), None);
    assert_eq!(named(&got), want(&[("build", PASSED)], Overall::Pass));
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 22);
    // One more attempt: cut before any attempt is read.
    let p = played(vec![
        runs_q(None).step(ok(&r)),
        workflows_q(1).step(ok(&workflows(1, &[wf_at(500, 7, "push", 200, 21)]))),
    ]);
    assert_eq!(
        p.code_host(&ours()).checks(&commit(), None).map(|_| ()),
        Err(Outcome::Unread(Unread::Cut))
    );
    p.all_asked();
    // The pages count too: two pages leave room for 18 attempts, not 19.
    let mut first = vec![wf_at(500, 7, "push", 200, 20)];
    first.extend(filler(1..100));
    let p = played(vec![
        runs_q(None).step(ok(&r)),
        workflows_q(1).step(ok(&workflows(101, &first))),
        workflows_q(2).step(ok(&workflows(101, &[wf(501, 7, "push", 300)]))),
    ]);
    assert_eq!(
        p.code_host(&ours()).checks(&commit(), None).map(|_| ()),
        Err(Outcome::Unread(Unread::Cut))
    );
    p.all_asked();
}

#[test]
fn short_pages_of_workflow_runs_are_cut_at_the_bound() {
    // 25 workflow runs, one a page: the 20th page is the last asked, and
    // the 21st is never sent.
    let mut steps = vec![runs_q(None).step(ok(&two_suites()))];
    for n in 1..=20u32 {
        let id = u64::from(n);
        steps.push(workflows_q(n).step(ok(&workflows(25, &[wf(900 + id, 9, "push", 9000 + id)]))));
    }
    let p = played(steps);
    let got = p.code_host(&ours()).checks(&commit(), None).map(|_| ());
    assert_eq!(
        p.player.misses(),
        Vec::<String>::new(),
        "asked past the bound"
    );
    assert_eq!(got, Err(Outcome::Unread(Unread::Cut)));
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 21);
}

// ----- a run or attempt that names no suite -----

#[test]
fn a_workflow_run_or_attempt_that_names_no_suite_places_nothing() {
    // A listed run with no check_suite_id places no suite: suite 100 keeps
    // the fold by suite, and its failure is held beside the pass.
    let r = two_suites();
    let w = workflows(
        2,
        &[
            wf(500, 7, "push", 100).replace(r#""check_suite_id":100,"#, ""),
            wf(501, 7, "push", 200),
        ],
    );
    let (p, got) = checks_of(None, &r, &w);
    assert_eq!(
        named(&got),
        want(&[("build", FAILED), ("build", PASSED)], Overall::Fail)
    );
    p.all_asked();
    // An earlier attempt with no check_suite_id places nothing either:
    // attempt 1's failure stays beside attempt 2's pass.
    let first =
        sample!("workflow_run_attempt_1.json").replace(r#""check_suite_id":124924029297,"#, "");
    assert!(!first.contains("check_suite_id\""));
    let p = played(vec![
        runs_q(None).step(ok(&rerun_runs(None))),
        workflows_q(1).step(ok(sample!("workflow_runs_rerun.json"))),
        attempt_q(RERUN, 1).step(ok(&first)),
        statuses_q().step(ok(sample!("statuses_none.json"))),
    ]);
    let got = p.code_host(&ours()).checks(&commit(), None);
    assert_eq!(
        named(&got),
        want(
            &[
                ("vendored", FAILED),
                ("vendored", PASSED),
                ("verify", PASSED)
            ],
            Overall::Fail
        )
    );
    p.all_asked();
}

// ----- a failed workflow read -----

#[test]
fn a_failed_workflow_or_attempt_read_fails_the_checks_as_any_read_or_unread() {
    // Every failure the shared reads list (401, 403, a spent budget, 502,
    // a time out, a malformed body) on the workflow page and on the
    // attempt: as any read gives it, a refusal `Forbidden`, an outage,
    // spent budget or sign-out as the adapter says them.
    let read = Read {
        name: "checks with a re-run",
        steps: vec![
            (runs_q(None), ok(&rerun_runs(None))),
            (workflows_q(1), ok(sample!("workflow_runs_rerun.json"))),
            (
                attempt_q(RERUN, 1),
                ok(sample!("workflow_run_attempt_1.json")),
            ),
            (statuses_q(), ok(sample!("statuses_none.json"))),
        ],
        run: |p| p.code_host(&ours()).checks(&commit(), None).map(|_| ()),
        unlike: vec![(1, "404"), (2, "404")],
    };
    every_failure(&read);
    // A 404 of either cannot place the suites: `Unread`, not `NotFound`.
    for at in [1, 2] {
        let (q, _) = &read.steps[at];
        let (_, heard, was) = failures(q)
            .into_iter()
            .find(|(n, _, _)| *n == "404")
            .expect("a 404");
        assert_eq!(was, Outcome::NotFound);
        let mut steps: Vec<_> = read.steps[..at]
            .iter()
            .map(|(q, a)| q.step(a.clone()))
            .collect();
        steps.push(q.step(heard));
        let p = played(steps);
        assert_eq!(
            (read.run)(&p),
            Err(Outcome::Unread(Unread::Inconsistent)),
            "404 at {at}"
        );
        p.all_asked();
    }
}

// ----- the amended law's limits, as they stand -----

#[test]
fn a_start_in_the_far_future_stays_the_newest() {
    // A check run's writer sets its start: a pass that says it started in
    // 2099 holds over a later failure of its workflow and event.
    let r = runs(&[
        run(10, "build", "success", 100, Some(10)).replace("2026-11-28T10", "2099-01-01T10"),
        run(12, "build", "failure", 200, Some(11)),
    ]);
    let w = workflows(2, &[wf(500, 7, "push", 100), wf(501, 7, "push", 200)]);
    let (p, got) = checks_of(None, &r, &w);
    assert_eq!(named(&got), want(&[("build", PASSED)], Overall::Pass));
    p.all_asked();
}

#[test]
fn one_sha_on_two_branches_folds_together() {
    // The key has no branch: two pull requests of one commit, one a
    // failure and the later a pass, run one workflow on one event.
    let r = runs(&[
        run(10, "build", "failure", 100, Some(10)),
        run(12, "build", "success", 200, Some(11)),
    ]);
    let w = workflows(
        2,
        &[
            wf(500, 7, "pull_request", 100),
            wf(501, 7, "pull_request", 200),
        ],
    );
    let (p, got) = checks_of(None, &r, &w);
    assert_eq!(named(&got), want(&[("build", PASSED)], Overall::Pass));
    p.all_asked();
}
