use millwright::stale::{self, Item, Kind, Touch};
use serde_json::json;

// 2026-11-02T12:00:00Z
const NOW: i64 = 1_793_620_800;

fn t(who: &str, at: &str) -> Touch {
    Touch {
        who: who.into(),
        at: at.into(),
    }
}

fn issue(n: u64, touches: Vec<Touch>) -> Item {
    Item {
        kind: Kind::Issue,
        number: n,
        title: format!("issue {n}"),
        opened: t("someone", "2026-10-01T00:00:00Z"),
        touches,
        cut: false,
        labels: vec!["needs-human-attention".into()],
        issue: None,
        draft: false,
        conflicting: false,
    }
}

fn pull(n: u64, draft: bool, conflicting: bool, labels: &[&str]) -> Item {
    Item {
        kind: Kind::Pull,
        issue: Some(n - 100),
        draft,
        conflicting,
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        ..issue(n, vec![t("bot", "2026-11-01T00:00:00Z")])
    }
}

fn mw() -> Vec<String> {
    vec!["to-millwright[bot]".into()]
}

#[test]
fn now_is_the_time_the_tests_say() {
    assert_eq!(
        stale::stale(
            &[issue(1, vec![t("a", "2026-11-02T00:00:00Z")])],
            &[],
            12,
            NOW
        )
        .len(),
        1
    );
    assert!(
        stale::stale(
            &[issue(1, vec![t("a", "2026-11-02T00:00:01Z")])],
            &[],
            12,
            NOW
        )
        .is_empty()
    );
}

#[test]
fn a_ticket_touched_within_the_hours_is_not_stale() {
    let fresh = issue(1, vec![t("owner", "2026-11-02T06:00:00Z")]);
    assert!(stale::stale(&[fresh], &mw(), 12, NOW).is_empty());
}

#[test]
fn a_ticket_untouched_for_the_hours_is_stale_with_who_and_how_long() {
    let old = issue(7, vec![t("owner", "2026-11-01T10:00:00Z")]);
    assert_eq!(
        stale::stale(&[old], &mw(), 12, NOW),
        ["stale issue #7 last=2026-11-01T10:00:00Z by=owner for=1d2h issue 7"]
    );
}

#[test]
fn the_millwrights_own_touches_do_not_reset_the_clock() {
    // GraphQL names an app by its slug, REST as <slug>[bot]: both are ignored.
    let touched = issue(
        7,
        vec![
            t("owner", "2026-11-01T10:00:00Z"),
            t("to-millwright", "2026-11-02T11:00:00Z"),
            t("To-Millwright[bot]", "2026-11-02T11:30:00Z"),
        ],
    );
    let lines = stale::stale(&[touched], &mw(), 12, NOW);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("by=owner"), "{lines:?}");
}

#[test]
fn a_factorys_or_a_persons_touch_does_reset_it() {
    let run = issue(7, vec![t("tehas-bot", "2026-11-02T11:00:00Z")]);
    assert!(stale::stale(&[run], &mw(), 12, NOW).is_empty());
}

#[test]
fn a_cut_timeline_of_only_the_millwrights_touches_is_not_known_so_left_out() {
    let mut cut = issue(7, vec![t("to-millwright", "2026-11-02T11:00:00Z")]);
    cut.cut = true;
    assert!(stale::stale(&[cut.clone()], &mw(), 12, NOW).is_empty());
    // Not cut: the opening is the last touch that counts.
    cut.cut = false;
    assert_eq!(stale::stale(&[cut], &mw(), 12, NOW).len(), 1);
}

#[test]
fn an_issue_a_run_owns_is_never_stale() {
    let mut owned = issue(7, vec![]);
    owned.labels.push("tehas:running".into());
    assert!(stale::stale(&[owned], &mw(), 12, NOW).is_empty());
}

#[test]
fn takeover_only_for_a_conflict_the_refresh_will_not_take() {
    let cases = [
        (pull(201, true, true, &[]), "takeover=yes"),
        (pull(202, false, true, &["tehas:question"]), "takeover=yes"),
        (pull(203, false, true, &[]), "takeover=no"),
        (pull(204, true, false, &[]), "takeover=no"),
        (pull(205, true, true, &["tehas:refreshing"]), "takeover=no"),
    ];
    for (p, want) in cases {
        let lines = stale::stale(std::slice::from_ref(&p), &mw(), 12, NOW);
        assert_eq!(lines.len(), 1, "{}", p.number);
        assert!(lines[0].contains(want), "{}: {}", p.number, lines[0]);
    }
}

#[test]
fn oldest_first() {
    let lines = stale::stale(
        &[
            issue(2, vec![t("a", "2026-11-01T09:00:00Z")]),
            issue(1, vec![t("a", "2026-10-30T09:00:00Z")]),
        ],
        &[],
        12,
        NOW,
    );
    assert!(lines[0].starts_with("stale issue #1 "), "{lines:?}");
}

#[test]
fn hours_are_whole_and_bounded() {
    assert_eq!(stale::hours("12"), Ok(12));
    assert_eq!(stale::hours("720"), Ok(720));
    for bad in ["0", "721", "012", "-1", "1.5", "", "twelve"] {
        assert!(stale::hours(bad).is_err(), "{bad}");
    }
}

fn answer(pulls: serde_json::Value) -> serde_json::Value {
    json!({"data": {"repository": {
        "stopped": {"totalCount": 2, "nodes": [
            {"number": 5, "title": "parked", "createdAt": "2026-10-01T00:00:00Z",
             "author": {"login": "owner"}, "lastEditedAt": "2026-11-01T01:00:00Z", "editor": {"login": "owner"},
             "labels": {"nodes": [{"name": "needs-human-attention"}]},
             "closedByPullRequestsReferences": {"totalCount": 0},
             "timelineItems": {"totalCount": 1, "nodes": [
                {"__typename": "IssueComment", "createdAt": "2026-10-31T00:00:00Z", "author": {"login": "tehas-bot"}}]}},
            {"number": 6, "title": "in review", "createdAt": "2026-10-01T00:00:00Z",
             "author": {"login": "owner"}, "labels": {"nodes": []},
             "closedByPullRequestsReferences": {"totalCount": 1},
             "timelineItems": {"totalCount": 0, "nodes": []}}]},
        "asked": {"totalCount": 1, "nodes": [
            {"number": 5, "title": "parked", "createdAt": "2026-10-01T00:00:00Z",
             "author": {"login": "owner"}, "labels": {"nodes": []},
             "closedByPullRequestsReferences": {"totalCount": 0},
             "timelineItems": {"totalCount": 0, "nodes": []}}]},
        "pullRequests": pulls
    }}})
}

#[test]
fn items_reads_issues_once_and_skips_those_in_review() {
    let items = stale::items(
        &answer(json!({"totalCount": 0, "nodes": []})),
        "tehas-bot[bot]",
    )
    .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].number, 5);
    // The body's last edit counts as a touch.
    assert_eq!(items[0].last(&[]).unwrap().at, "2026-11-01T01:00:00Z");
}

#[test]
fn items_reads_only_the_factorys_cycle_pull_requests() {
    let p = |n: u64, head: &str, who: &str| {
        json!({"number": n, "title": "t", "isDraft": true, "mergeable": "CONFLICTING",
               "headRefName": head, "createdAt": "2026-10-01T00:00:00Z", "author": {"login": who},
               "labels": {"nodes": []},
               "closingIssuesReferences": {"nodes": [{"number": 34, "labels": {"nodes": [{"name": "tehas:question"}]}}]},
               "timelineItems": {"totalCount": 1, "nodes": [
                  {"__typename": "PullRequestCommit", "commit": {"committedDate": "2026-10-02T00:00:00Z", "author": {"user": {"login": "tehas-bot"}}}}]}})
    };
    let pulls = json!({"totalCount": 3, "nodes": [
        p(10, "feature/issue-34-x", "tehas-bot"),
        p(11, "feature/issue-35-y", "someone"),
        p(12, "my-branch", "tehas-bot"),
    ]});
    let items = stale::items(&answer(pulls), "tehas-bot[bot]").unwrap();
    let pull: Vec<&Item> = items.iter().filter(|i| i.kind == Kind::Pull).collect();
    assert_eq!(pull.len(), 1);
    assert_eq!(pull[0].number, 10);
    assert_eq!(pull[0].issue, Some(34));
    assert!(pull[0].refresh_skips() && pull[0].conflicting);
    assert_eq!(pull[0].last(&[]).unwrap().at, "2026-10-02T00:00:00Z");
}

#[test]
fn a_list_past_one_page_is_an_error_not_half_an_answer() {
    let mut a = answer(json!({"totalCount": 0, "nodes": []}));
    a["data"]["repository"]["pullRequests"]["totalCount"] = json!(101);
    assert!(stale::items(&a, "tehas-bot").is_err());
    assert!(stale::items(&json!({"data": {"repository": null}}), "tehas-bot").is_err());
}
