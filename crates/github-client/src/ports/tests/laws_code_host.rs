//! tehas-ports' laws of the code host's reads, run against the adapter's
//! handle over hand-made replays, each inside a pass as a consumer would
//! call them.

use std::sync::Arc;

use tehas_ports::{
    ChangeFilter, ChangeStates, CheckStatus, CommitId, Conclusion, Mark, MarkName, Outcome, laws,
};

use super::super::bridge::blocking;
use super::super::code_host::{changes_ask, runs_path, statuses_path};
use super::{C, REPO_PATH};
use super::reads::{Q, code_host_of, ok, ours, played, sample};

const HEAD: &str = "2222222222222222222222222222222222222222";

fn mark(name: &str) -> Mark {
    Mark::Project(MarkName::new(name).expect("a mark name"))
}

fn changes_q(filter: &ChangeFilter) -> Q {
    let (query, ask) = changes_ask("acme", "web", filter).expect("a question");
    Q::ask(&query, &ask)
}

/// A page of the fixture's pull requests: 1 carries `bug` and `area:
/// docs`, 2 carries `bug`, 3 carries none.
fn pulls(nos: &[u64]) -> String {
    let node = |no: u64| {
        let labels = match no {
            1 => r#"{"totalCount":2,"nodes":[{"name":"bug"},{"name":"area: docs"}]}"#,
            2 => r#"{"totalCount":1,"nodes":[{"name":"bug"}]}"#,
            _ => r#"{"totalCount":0,"nodes":[]}"#,
        };
        format!(
            r#"{{"number":{no},"title":"Change {no}","state":"OPEN","isDraft":false,"isCrossRepository":false,"headRefName":"feature-{no}","headRefOid":"{HEAD}","baseRefName":"main","baseRefOid":"{HEAD}","createdAt":"2026-11-19T08:00:00Z","updatedAt":"2026-11-22T08:00:00Z","mergedAt":null,"closedAt":null,"lastEditedAt":null,"additions":1,"deletions":0,"changedFiles":1,"mergeable":"UNKNOWN","mergeStateStatus":"UNKNOWN","url":"https://github.com/acme/web/pull/{no}","authorAssociation":"MEMBER","author":null,"editor":null,"mergedBy":null,"mergeCommit":null,"labels":{labels},"closingIssuesReferences":{{"totalCount":0,"nodes":[]}}}}"#
        )
    };
    let nodes: Vec<String> = nos.iter().map(|n| node(*n)).collect();
    format!(
        r#"{{"data":{{"repository":{{"databaseId":4242,"pullRequests":{{"totalCount":{},"pageInfo":{{"hasNextPage":false,"endCursor":null}},"nodes":[{}]}}}}}}}}"#,
        nos.len(),
        nodes.join(",")
    )
}

fn ok_law(law: Result<laws::Law, tehas_ports::Outcome>) {
    match law {
        Ok(Ok(())) => {}
        Ok(Err(broken)) => panic!("{}: {}", broken.law, broken.what),
        Err(o) => panic!("the pass: {o:?}"),
    }
}

/// A checks law over the runs `all` and the statuses `statuses`, then
/// the runs `build` and the statuses again, as the adapter reads them
/// inside a pass, each read of runs followed by the reads that place its
/// suites, `places`, the paths under the project's REST root. A law that
/// reads the checks once leaves the second reads unasked, so `whole` asks
/// that every step was taken only when it reads both.
async fn checks_law(
    all: &'static str,
    build: &'static str,
    statuses: &'static str,
    places: &[(&str, &'static str)],
    whole: bool,
    law: fn(&mut dyn tehas_ports::CodeHost, &CommitId) -> laws::Law,
) -> Result<laws::Law, Outcome> {
    let at = CommitId::new(HEAD).unwrap();
    let statuses_q = || Q::Get(statuses_path("acme", "web", &at, 1));
    let placed = || {
        places
            .iter()
            .map(|(path, body)| Q::Get(format!("{REPO_PATH}{path}")).step(ok(body)))
    };
    let mut steps = vec![Q::Get(runs_path("acme", "web", &at, None, 1)).step(ok(all))];
    steps.extend(placed());
    steps.push(statuses_q().step(ok(statuses)));
    steps.push(Q::Get(runs_path("acme", "web", &at, Some("build"), 1)).step(ok(build)));
    steps.extend(placed());
    steps.push(statuses_q().step(ok(statuses)));
    let p = played(steps);
    let site = Arc::clone(&p.site);
    let got = blocking(&p.site, C, move |_| {
        let mut ch = code_host_of(&site, &ours(), site.deadline());
        Ok(law(&mut *ch, &at))
    })
    .await;
    if whole {
        p.all_asked();
    }
    got
}

#[tokio::test]
async fn checks_hold_the_newest_run_of_each_app_and_name() {
    // One App ran build twice: the newer pass is held, the older failure
    // not.
    ok_law(
        checks_law(
            sample!("check_runs_rerun.json"),
            sample!("check_runs_build.json"),
            sample!("statuses_none.json"),
            &[(WORKFLOWS, NO_WORKFLOW_RUN)],
            true,
            |ch, at| {
                laws::code_host::checks_hold_the_newest_run_of_each_app_and_name(
                    ch,
                    at,
                    "build",
                    &CheckStatus::Done(Conclusion::Passed),
                )
            },
        )
        .await,
    );
}

#[tokio::test]
async fn two_apps_runs_of_one_name_are_both_held() {
    // One App's newest build failed, a newer build of another App passed:
    // both are held, and the failure fails the checks.
    ok_law(
        checks_law(
            sample!("check_runs.json"),
            sample!("check_runs_build_two_apps.json"),
            sample!("statuses_none.json"),
            &[],
            true,
            |ch, at| laws::code_host::two_apps_runs_of_one_name_are_both_held(ch, at, "build"),
        )
        .await,
    );
}

/// Page 1 of the commit's workflow runs, under the project's REST root.
const WORKFLOWS: &str = "/actions/runs?head_sha=2222222222222222222222222222222222222222&exclude_pull_requests=true&per_page=100&page=1";

/// No workflow run places a suite.
const NO_WORKFLOW_RUN: &str = r#"{"total_count":0,"workflow_runs":[]}"#;

/// Suites 100 and 200 placed in two workflows, 7 and 8, of one event.
const TWO_WORKFLOWS: &str = r#"{"total_count":2,"workflow_runs":[{"id":500,"workflow_id":7,"event":"push","check_suite_id":100},{"id":501,"workflow_id":8,"event":"push","check_suite_id":200}]}"#;

#[tokio::test]
async fn a_rerun_of_one_workflow_in_a_new_suite_is_the_newest_run() {
    // Workflow run 500 of workflow 7 on a push, re-run: GitHub lists it
    // once, at attempt 2 in suite 200, and its attempt 1 ran in suite 100.
    // The newer build, a pass in 200, supersedes the failure in 100
    // (Decided 129 as amended by tehas#3251), and the law holds one build.
    ok_law(
        checks_law(
            sample!("check_runs_two_suites.json"),
            sample!("check_runs_build_two_suites.json"),
            sample!("statuses_none.json"),
            &[
                (
                    WORKFLOWS,
                    r#"{"total_count":1,"workflow_runs":[{"id":500,"workflow_id":7,"event":"push","check_suite_id":200,"run_attempt":2}]}"#,
                ),
                (
                    "/actions/runs/500/attempts/1",
                    r#"{"id":500,"workflow_id":7,"event":"push","check_suite_id":100,"run_attempt":1}"#,
                ),
            ],
            true,
            |ch, at| {
                laws::code_host::checks_hold_the_newest_run_of_each_app_and_name(
                    ch,
                    at,
                    "build",
                    &CheckStatus::Done(Conclusion::Passed),
                )
            },
        )
        .await,
    );
}

#[tokio::test]
async fn two_suites_runs_of_one_name_are_both_held() {
    // One App ran build in two suites, two workflows: the newest of the
    // first failed, a newer build of the second passed. Both are held
    // (tehas's Decided 129), and the failure fails the checks: the adapter
    // keys runs on App, workflow, event and name, and reads every run
    // (`filter=all`).
    ok_law(
        checks_law(
            sample!("check_runs_two_suites.json"),
            sample!("check_runs_build_two_suites.json"),
            sample!("statuses_none.json"),
            &[(WORKFLOWS, TWO_WORKFLOWS)],
            true,
            |ch, at| laws::code_host::two_suites_runs_of_one_name_are_both_held(ch, at, "build"),
        )
        .await,
    );
}

#[tokio::test]
async fn a_failed_status_beside_a_passing_run_fails() {
    // build passed by a run; the status ci/external failed.
    ok_law(
        checks_law(
            r#"{"total_count":1,"check_runs":[{"id":12,"name":"build","status":"completed","conclusion":"success","app":{"id":2}}]}"#,
            sample!("check_runs_build.json"),
            sample!("statuses_failed.json"),
            &[],
            false,
            |ch, at| {
                laws::code_host::a_failed_status_beside_a_passing_run_fails(
                    ch,
                    at,
                    "build",
                    "ci/external",
                )
            },
        )
        .await,
    );
}

#[tokio::test]
async fn carrying_takes_changes_with_every_mark() {
    let marks = vec![mark("bug"), mark("area: docs")];
    let every = ChangeFilter {
        states: ChangeStates::All,
        ..Default::default()
    };
    let carrying = ChangeFilter {
        carrying: marks.clone(),
        ..every.clone()
    };
    let p = played(vec![
        changes_q(&every).step(ok(&pulls(&[1, 2, 3]))),
        // GitHub's label filter takes any of the labels.
        changes_q(&carrying).step(ok(&pulls(&[1, 2]))),
    ]);
    let site = Arc::clone(&p.site);
    let law = blocking(&p.site, C, move |_| {
        let mut ch = code_host_of(&site, &ours(), site.deadline());
        Ok(laws::code_host::carrying_takes_changes_with_every_mark(
            &mut *ch, &marks,
        ))
    })
    .await;
    ok_law(law);
    p.all_asked();
}

#[tokio::test]
async fn changes_past_the_bound_are_unread() {
    let every = ChangeFilter {
        states: ChangeStates::All,
        ..Default::default()
    };
    let p = played(vec![
        changes_q(&every).step(ok(&pulls(&[1, 2, 3]))),
        changes_q(&every).step(ok(&pulls(&[1, 2, 3]))),
    ]);
    let site = Arc::clone(&p.site);
    let law = blocking(&p.site, C, move |_| {
        let mut ch = code_host_of(&site, &ours(), site.deadline());
        Ok(laws::lists::past_the_bound_is_unread(
            |bound| ch.changes(&every, bound),
            3,
        ))
    })
    .await;
    ok_law(law);
    p.all_asked();
}
