//! tehas-ports' laws of the code host's reads, run against the adapter's
//! handle over hand-made replays, each inside a pass as a consumer would
//! call them.

use std::sync::Arc;

use tehas_ports::{
    ChangeFilter, ChangeStates, CheckStatus, CommitId, Conclusion, Mark, MarkName, Outcome, laws,
};

use super::super::bridge::blocking;
use super::super::code_host::{changes_ask, runs_path, statuses_path};
use super::C;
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

/// The checks law over the runs `all` and `build` and the commit's
/// statuses, none, as the adapter reads them inside a pass.
async fn checks_law(
    all: &'static str,
    build: &'static str,
    whole: bool,
) -> Result<laws::Law, Outcome> {
    let at = CommitId::new(HEAD).unwrap();
    let statuses = || Q::Get(statuses_path("acme", "web", &at, 1));
    let p = played(vec![
        Q::Get(runs_path("acme", "web", &at, None, 1)).step(ok(all)),
        statuses().step(ok(sample!("statuses_none.json"))),
        Q::Get(runs_path("acme", "web", &at, Some("build"), 1)).step(ok(build)),
        statuses().step(ok(sample!("statuses_none.json"))),
    ]);
    let site = Arc::clone(&p.site);
    let law = blocking(&p.site, C, move |_| {
        let mut ch = code_host_of(&site, &ours(), site.deadline());
        Ok(laws::code_host::checks_hold_the_newest_run_of_each_name(
            &mut *ch,
            &at,
            "build",
            &CheckStatus::Done(Conclusion::Passed),
        ))
    })
    .await;
    if whole {
        p.all_asked();
    }
    law
}

#[tokio::test]
async fn checks_hold_the_newest_run_of_each_name() {
    // One App ran build twice: the newer pass is held, the older failure
    // not.
    ok_law(
        checks_law(
            sample!("check_runs_rerun.json"),
            sample!("check_runs_build.json"),
            true,
        )
        .await,
    );
}

/// Two Apps' runs of one name are each held, so the law as vendored at
/// P3, which asks one entry per name, is broken by them. tehas's coming
/// ports change words it "the newest of each App and name"; this pin
/// flips to a pass when the lead vendors it.
#[tokio::test]
async fn two_apps_runs_of_one_name_break_the_law_as_vendored_at_p3() {
    let law = checks_law(
        sample!("check_runs.json"),
        sample!("check_runs_build_two_apps.json"),
        false,
    )
    .await;
    let Ok(Err(broken)) = law else {
        panic!("the law as vendored at P3 asks one run of each name: {law:?}");
    };
    assert_eq!(
        broken.law,
        "code_host::checks_hold_the_newest_run_of_each_name"
    );
    assert_eq!(broken.what, "build is given more than once");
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
