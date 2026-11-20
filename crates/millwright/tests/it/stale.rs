use millwright::stale::{self, Ask, Item, Kind, Touch};
use serde_json::json;

// 2026-11-02T12:00:00Z
const NOW: i64 = 1_793_620_800;
const HOUR: i64 = 3_600;
const HEAD: &str = "abc1234def";

/// Industry's ask for pull request `pr` at `head`, first answered `ago`
/// seconds before [`NOW`].
fn ask(pr: u64, head: &str, outcome: &str, ago: i64) -> Ask {
    Ask {
        pr,
        head_sha: head.into(),
        since: NOW - ago,
        at: NOW - 60,
        outcome: outcome.into(),
        why: None,
    }
}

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
        head: String::new(),
        draft: false,
        conflicting: false,
        mergeable_unknown: false,
        issue_open: None,
        others: Vec::new(),
    }
}

fn pull(n: u64, draft: bool, conflicting: bool, labels: &[&str]) -> Item {
    Item {
        kind: Kind::Pull,
        issue: Some(n - 100),
        head: HEAD.into(),
        draft,
        conflicting,
        issue_open: Some(true),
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
    assert!(stale::stale(&[fresh], &[], &mw(), 12, NOW).is_empty());
}

#[test]
fn a_ticket_untouched_for_the_hours_is_stale_with_who_and_how_long() {
    let old = issue(7, vec![t("owner", "2026-11-01T10:00:00Z")]);
    assert_eq!(
        stale::stale(&[old], &[], &mw(), 12, NOW),
        ["stale issue #7 last=2026-11-01T10:00:00Z by=owner for=1d2h mw=- issue 7"]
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
    let lines = stale::stale(&[touched], &[], &mw(), 12, NOW);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("by=owner"), "{lines:?}");
    // It has acted since: the line says when, so a pass does not act again.
    assert!(lines[0].contains(" mw=2026-11-02T11:30:00Z "), "{lines:?}");
}

#[test]
fn the_millwrights_touch_before_the_last_other_one_is_not_an_act_since() {
    let answered = issue(
        7,
        vec![
            t("to-millwright", "2026-10-31T10:00:00Z"),
            t("owner", "2026-11-01T10:00:00Z"),
        ],
    );
    let lines = stale::stale(&[answered], &[], &mw(), 12, NOW);
    assert!(lines[0].contains(" mw=- "), "{lines:?}");
}

#[test]
fn a_factorys_or_a_persons_touch_does_reset_it() {
    let run = issue(7, vec![t("tehas-bot", "2026-11-02T11:00:00Z")]);
    assert!(stale::stale(&[run], &[], &mw(), 12, NOW).is_empty());
}

#[test]
fn a_cut_timeline_of_only_the_millwrights_touches_is_not_known_so_left_out() {
    let mut cut = issue(7, vec![t("to-millwright", "2026-11-02T11:00:00Z")]);
    cut.cut = true;
    assert!(stale::stale(&[cut.clone()], &[], &mw(), 12, NOW).is_empty());
    // Not cut: the opening is the last touch that counts.
    cut.cut = false;
    assert_eq!(stale::stale(&[cut], &[], &mw(), 12, NOW).len(), 1);
}

#[test]
fn an_issue_a_run_owns_is_never_stale() {
    let mut owned = issue(7, vec![]);
    owned.labels.push("tehas:running".into());
    assert!(stale::stale(&[owned], &[], &mw(), 12, NOW).is_empty());
}

#[test]
fn takeover_for_a_conflict_the_refresh_did_not_resolve_draft_or_not() {
    // The refresh takes drafts and handed-off pull requests (tehas#821), so
    // neither decides: an ask answered hours ago at this head, and the
    // conflict still there, say the refresh did not resolve it.
    let mut taken = pull(206, false, true, &[]);
    taken.others = vec![300];
    let cases = [
        (pull(201, true, true, &[]), "also=- closed=no takeover=yes"),
        (pull(202, false, true, &["tehas:question"]), "takeover=yes"),
        (pull(203, false, true, &[]), "takeover=yes"),
        (pull(204, true, false, &[]), "takeover=no"),
        (pull(205, true, true, &["tehas:refreshing"]), "takeover=no"),
        // Taken over already, or a person's pull request carries it.
        (taken, "also=300 closed=no takeover=no"),
    ];
    let asks: Vec<Ask> = (201..=206)
        .map(|n| ask(n, HEAD, "asked", 12 * HOUR))
        .collect();
    for (p, want) in cases {
        let lines = stale::stale(std::slice::from_ref(&p), &asks, &mw(), 12, NOW);
        assert_eq!(lines.len(), 1, "{}", p.number);
        assert!(lines[0].contains(want), "{}: {}", p.number, lines[0]);
    }
}

/// The ask decides: it is at this head, the factory took or declined it,
/// and it is `MW_STALE_HOURS` old.
#[test]
fn takeover_reads_industry_s_ask_at_this_head() {
    let p = pull(201, false, true, &[]);
    let old = 12 * HOUR;
    for (asks, want) in [
        (vec![ask(201, HEAD, "asked", old)], true),
        (vec![ask(201, HEAD, "declined", old)], true),
        (vec![], false),
        (vec![ask(201, HEAD, "asked", old - 1)], false),
        (vec![ask(201, "fff0000", "asked", old)], false),
        (vec![ask(202, HEAD, "asked", old)], false),
        // The factory never answered: industry's part is not done.
        (vec![ask(201, HEAD, "retry", old)], false),
        // Hours of failed asks, then one the factory took just now: its
        // refresh is only queued, and the clock starts at the answer.
        (vec![ask(201, HEAD, "asked", 0)], false),
    ] {
        assert_eq!(p.takeover(&asks, 12, NOW), want, "{asks:?}");
    }
    // A pull request whose head was not read is never one.
    let headless = Item {
        head: String::new(),
        ..p.clone()
    };
    assert!(!headless.takeover(&[ask(201, "", "asked", old)], 12, NOW));
}

#[test]
fn asks_come_from_industry_status_json() {
    let snapshot =
        json!({"api": 1, "at": NOW, "pools": [{"name": "main", "ceiling": 2, "max_wait": 0, "factories": [{
        "name": "web", "priority": "normal", "tag": "v0.29.0", "installed": null, "running": 0,
        "cycles": null, "plan": null, "why": null, "held": 0, "problem": null, "limit_at": null,
        "refreshes": {"asks": [{"pr": 201, "head_sha": HEAD, "since": NOW - 100, "at": NOW,
                                "outcome": "declined", "why": "its cap"}],
                      "hold": null}}]}]})
        .to_string();
    let asks = stale::asks(&snapshot, "web").unwrap();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].pr, 201);
    assert_eq!(asks[0].since, NOW - 100);
    assert!(asks[0].answered());
    let failed = Ask {
        outcome: "retry".into(),
        ..asks[0].clone()
    };
    assert!(!failed.answered());
    assert!(
        stale::asks(&snapshot, "api")
            .unwrap_err()
            .contains("\"api\"")
    );
    assert!(stale::asks("", "web").is_err());
    assert!(stale::asks("{}", "web").is_err());
}

#[test]
fn oldest_first() {
    let lines = stale::stale(
        &[
            issue(2, vec![t("a", "2026-11-01T09:00:00Z")]),
            issue(1, vec![t("a", "2026-10-30T09:00:00Z")]),
        ],
        &[],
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
               "headRefName": head, "headRefOid": "abc1234", "createdAt": "2026-10-01T00:00:00Z", "author": {"login": who},
               "labels": {"nodes": []},
               "closingIssuesReferences": {"nodes": [{"number": 34, "state": "OPEN", "labels": {"nodes": [{"name": "tehas:question"}]},
                   "closedByPullRequestsReferences": {"nodes": [{"number": n}]}}]},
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
    assert_eq!(pull[0].head, "abc1234");
    assert!(pull[0].takeover(&[ask(10, "abc1234", "asked", 12 * HOUR)], 12, NOW));
    assert!(pull[0].others.is_empty());
    assert_eq!(pull[0].last(&[]).unwrap().at, "2026-10-02T00:00:00Z");
}

#[test]
fn a_list_past_one_page_is_an_error_not_half_an_answer() {
    let mut a = answer(json!({"totalCount": 0, "nodes": []}));
    a["data"]["repository"]["pullRequests"]["totalCount"] = json!(101);
    assert!(stale::items(&a, "tehas-bot").is_err());
    assert!(stale::items(&json!({"data": {"repository": null}}), "tehas-bot").is_err());
}

#[test]
fn items_reads_the_other_open_pull_requests_of_the_issue() {
    let pulls = json!({"totalCount": 1, "nodes": [
        {"number": 10, "title": "t", "isDraft": false, "mergeable": "CONFLICTING",
         "headRefName": "feature/issue-34-x", "createdAt": "2026-10-01T00:00:00Z", "author": {"login": "tehas-bot"},
         "labels": {"nodes": []},
         "closingIssuesReferences": {"nodes": [{"number": 34, "state": "OPEN", "labels": {"nodes": []},
             "closedByPullRequestsReferences": {"nodes": [{"number": 10}, {"number": 41}]}}]},
         "timelineItems": {"totalCount": 0, "nodes": []}}]});
    let items = stale::items(&answer(pulls), "tehas-bot").unwrap();
    let pull = items.iter().find(|i| i.kind == Kind::Pull).unwrap();
    assert_eq!(pull.others, [41]);
    assert!(!pull.takeover(&[ask(10, "", "asked", 12 * HOUR)], 12, NOW));
}

/// Work whose issue is closed landed another way, or is not wanted: the
/// line says so and offers no takeover (tehas-industry#1114). Nor does a
/// pull request whose issue's state was not read, since it does not close
/// it.
#[test]
fn a_pull_request_whose_issue_is_closed_is_no_takeover() {
    let asks = [ask(201, HEAD, "asked", 12 * HOUR)];
    for (open, want) in [
        (Some(true), "closed=no takeover=yes"),
        (Some(false), "closed=yes takeover=no"),
        (None, "closed=- takeover=no"),
    ] {
        let p = Item {
            issue_open: open,
            ..pull(201, false, true, &["needs-human-attention"])
        };
        let lines = stale::stale(std::slice::from_ref(&p), &asks, &mw(), 12, NOW);
        assert!(lines[0].contains(want), "{open:?}: {}", lines[0]);
    }
}

/// One pull request from the factory's cycle branch, its issue's `state`
/// and its own `mergeable` as given.
fn cycle_pull(state: &str, mergeable: &str) -> serde_json::Value {
    json!({"totalCount": 1, "nodes": [
        {"number": 10, "title": "t", "isDraft": false, "mergeable": mergeable,
         "headRefName": "feature/issue-34-x", "headRefOid": HEAD,
         "createdAt": "2026-10-01T00:00:00Z", "author": {"login": "tehas-bot"},
         "labels": {"nodes": []},
         "closingIssuesReferences": {"nodes": [{"number": 34, "state": state,
             "labels": {"nodes": [{"name": "needs-human-attention"}]},
             "closedByPullRequestsReferences": {"nodes": [{"number": 10}]}}]},
         "timelineItems": {"totalCount": 0, "nodes": []}}]})
}

#[test]
fn items_read_the_issue_s_state_and_a_mergeable_not_worked_out() {
    let asks = [ask(10, HEAD, "declined", 12 * HOUR)];
    let read = |state: &str, mergeable: &str| {
        let items = stale::items(&answer(cycle_pull(state, mergeable)), "tehas-bot").unwrap();
        items.into_iter().find(|i| i.kind == Kind::Pull).unwrap()
    };
    let p = read("OPEN", "CONFLICTING");
    assert_eq!(p.issue_open, Some(true));
    assert!(p.takeover(&asks, 12, NOW));

    let shipped = read("CLOSED", "CONFLICTING");
    assert_eq!(shipped.issue_open, Some(false));
    assert!(!shipped.takeover(&asks, 12, NOW));

    for word in ["UNKNOWN", "SOMETHING_NEW"] {
        let p = read("OPEN", word);
        assert!(p.mergeable_unknown && !p.conflicting, "{word}");
        assert!(!p.takeover(&asks, 12, NOW), "{word}");
        let lines = stale::stale(std::slice::from_ref(&p), &asks, &mw(), 12, NOW);
        assert!(lines[0].contains(" conflict=unknown "), "{}", lines[0]);
    }
    let p = read("OPEN", "MERGEABLE");
    assert!(!p.mergeable_unknown && !p.conflicting);
}

/// A list or a field the query asks for and the answer lacks is an error,
/// never an item left out or read as not conflicting: a broken read is not
/// "nothing to take over" (tehas-industry#1189, #1135).
#[test]
fn an_answer_that_lacks_what_the_query_asks_for_is_an_error() {
    type Edit = fn(&mut serde_json::Value);
    let cases: [(&str, Edit); 12] = [
        ("pullRequests: no list of nodes", |r| {
            r["pullRequests"]["nodes"] = json!(null);
        }),
        ("stopped: no list of nodes", |r| {
            r["stopped"] = json!({"totalCount": 0});
        }),
        ("pullRequests: an item with no number", |r| {
            r["pullRequests"]["nodes"][0]["number"] = json!(null);
        }),
        ("pullRequests #10: no createdAt", |r| {
            r["pullRequests"]["nodes"][0]["createdAt"] = json!(null);
        }),
        ("pullRequests #10: no mergeable", |r| {
            r["pullRequests"]["nodes"][0]["mergeable"] = json!(null);
        }),
        ("pullRequests #10: no isDraft", |r| {
            r["pullRequests"]["nodes"][0]["isDraft"] = json!("no");
        }),
        ("pullRequests #10: no headRefName", |r| {
            r["pullRequests"]["nodes"][0]["headRefName"] = json!(null);
        }),
        ("pullRequests #10: timelineItems: no count", |r| {
            r["pullRequests"]["nodes"][0]["timelineItems"]["totalCount"] = json!(null);
        }),
        (
            "pullRequests #10: timelineItems: an item with no time",
            |r| {
                r["pullRequests"]["nodes"][0]["timelineItems"]["nodes"] =
                    json!([{"__typename": "LabeledEvent", "actor": {"login": "x"}}]);
            },
        ),
        (
            "pullRequests #10: closingIssuesReferences: no list of nodes",
            |r| {
                r["pullRequests"]["nodes"][0]["closingIssuesReferences"] = json!({});
            },
        ),
        ("pullRequests #10: issue #34: no state", |r| {
            r["pullRequests"]["nodes"][0]["closingIssuesReferences"]["nodes"][0]["state"] =
                json!(null);
        }),
        (
            "stopped #6: closedByPullRequestsReferences: no count",
            |r| {
                r["stopped"]["nodes"][1]["closedByPullRequestsReferences"] = json!({});
            },
        ),
    ];
    for (want, edit) in cases {
        let mut a = answer(cycle_pull("OPEN", "CONFLICTING"));
        edit(&mut a["data"]["repository"]);
        assert_eq!(stale::items(&a, "tehas-bot").unwrap_err(), want);
    }
}
