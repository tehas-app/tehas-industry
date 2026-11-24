use mcp::FactoryTool;
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

use queue::ticket::Ticket;
use queue::{Order, Pin, State, Unnamed};
use serde_json::{Value, json};
use workshop_sync::achievements;
use workshop_sync::github::{self, Gh};

use testing::fake_github;
use testing::fake_mcp;

const PEM: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");
const REPO: &str = "acme/acme-web";

fn pages() -> Vec<Value> {
    serde_json::from_str(include_str!("../fixtures/issues-pages.json")).unwrap()
}

/// The fake's answers to the closed issues query: an epic with two parts and
/// the pulls that closed them, on two pages, one issue closed as not planned.
fn closed_pages() -> Vec<Value> {
    serde_json::from_str(include_str!("../fixtures/closed-issues-pages.json")).unwrap()
}

fn issues() -> Vec<Value> {
    pages()
        .iter()
        .flat_map(|p| {
            p["data"]["repository"]["issues"]["nodes"]
                .as_array()
                .unwrap()
                .clone()
        })
        .collect()
}

/// `issue` with no "blocked by" links when it names none, as GitHub answers
/// the queue's read: most cases here are about the labels and the marker.
fn unlinked(issue: &Value) -> Value {
    let mut i = issue.clone();
    if i.get("blockedBy").is_none() {
        i["blockedBy"] = json!({"totalCount": 0, "nodes": []});
    }
    i
}

/// `github::state` of the factory `REPO`, on an issue without links unless
/// it names them.
fn state(
    issue: &Value,
    reserved: &BTreeSet<u64>,
    open: &BTreeSet<u64>,
    markers: &BTreeSet<String>,
) -> State {
    github::state(&unlinked(issue), REPO, reserved, open, markers)
}

/// `github::view` of the factory `REPO`, as [`state`] reads each issue.
fn view(issues: &[Value], reserved: &BTreeSet<u64>, markers: &BTreeSet<String>) -> queue::View {
    let issues: Vec<Value> = issues.iter().map(unlinked).collect();
    github::view(&issues, REPO, reserved, markers)
}

fn issue(n: u64) -> Value {
    issues().into_iter().find(|i| i["number"] == n).unwrap()
}

fn set(ns: &[u64]) -> BTreeSet<u64> {
    ns.iter().copied().collect()
}

/// The accounts whose blocked marker counts: an allowed labeller and the
/// millwright, as its settings name it.
fn markers() -> BTreeSet<String> {
    ["acme-owner", "acme-millwright[bot]"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

fn none() -> BTreeSet<u64> {
    BTreeSet::new()
}

fn gh(fake: &fake_github::Fake) -> Gh {
    Gh::new(github_client::app::App {
        id: 12345,
        pem: PEM.to_owned(),
    })
    .with_api(&fake.url)
}

fn status_running_one() -> Value {
    json!({
        "status": "pass", "stale": false, "repo": REPO, "paused": false,
        "queue": {"inLine": 2, "building": 1},
        "cycles": [{"issue": 6, "running": true}],
    })
}

// --- parts ---

#[test]
fn parts_prefer_sub_issues() {
    let epic = json!({
        "body": "- #40\n- #41",
        "subIssues": {"nodes": [{"number": 3}, {"number": 2}, {"number": 3}]},
        "comments": {"nodes": [{"author": {"login": "x"}, "body": "<!-- tehas:blocked by=30 -->"}]},
    });
    assert_eq!(github::parts(&epic), vec![3, 2]);
}

#[test]
fn parts_fall_back_to_marker() {
    let epic = json!({
        "body": "- #40\n- #41",
        "subIssues": {"nodes": []},
        "comments": {"nodes": [
            {"author": {"login": "x"}, "body": "<!-- tehas:blocked by=30 -->"},
            {"author": {"login": "x"}, "body": "no marker here"},
            {"author": {"login": "y"}, "body": "Now: <!-- tehas:blocked by=32,31,32 -->"},
        ]},
    });
    assert_eq!(github::parts(&epic), vec![32, 31]);
}

#[test]
fn parts_fall_back_to_list() {
    assert_eq!(github::parts(&issue(4)), vec![6, 7]);
    let epic = json!({
        "body": "Intro #1\n* #12 and #11\n  1. #13\n2. #12 again\n-#14 not a list item",
        "subIssues": {"nodes": []},
        "comments": {"nodes": []},
    });
    assert_eq!(github::parts(&epic), vec![12, 11, 13]);
}

// --- state ---

#[test]
fn state_a_reservation_is_held_and_wins() {
    // In MW_RESERVED, with tehas:ready.
    assert_eq!(
        state(&issue(2), &set(&[2]), &none(), &markers()),
        State::Held
    );
    // Running, but held still.
    assert_eq!(
        state(&issue(6), &set(&[6]), &none(), &markers()),
        State::Held
    );
}

#[test]
fn state_a_pull_request_is_in_review() {
    assert_eq!(
        state(&issue(8), &none(), &none(), &markers()),
        State::InReview
    ); // Reserved as well: the reservation is the one shown.
    assert_eq!(
        state(&issue(8), &set(&[8]), &none(), &markers()),
        State::Held
    );
}

#[test]
fn a_cross_project_finding_never_starts_and_either_label_alone_does() {
    let with = |labels: &[&str]| {
        let names: Value = labels.iter().map(|n| json!({"name": n})).collect();
        json!({"number": 40, "labels": {"nodes": names}, "comments": {"nodes": []}})
    };
    let both = with(&["tehas:ready", "tehas:improvement", "cross-project"]);
    assert_eq!(state(&both, &none(), &none(), &markers()), State::Held);
    for one in ["tehas:improvement", "cross-project"] {
        assert_eq!(
            state(&with(&["tehas:ready", one]), &none(), &none(), &markers()),
            State::CanStart,
            "{one}"
        );
    }
}

/// An issue in review: `labels` on it, one open pull request from `head`
/// with `pull_labels`.
fn in_review(number: u64, labels: &[&str], head: &str, pull_labels: &[&str]) -> Value {
    let names = |l: &[&str]| -> Value { l.iter().map(|n| json!({"name": n})).collect() };
    json!({
        "number": number,
        "labels": {"nodes": names(labels)},
        "comments": {"nodes": []},
        "closedByPullRequestsReferences": {"nodes": [{
            "number": number + 100,
            "headRefName": head,
            "labels": {"nodes": names(pull_labels)},
        }]},
    })
}

#[test]
fn a_cycle_on_an_issue_in_review_is_work_going_on() {
    // In review reads as InReview; the overlap hold still counts a refresh
    // of the pull request, or a cycle on the issue, as running work.
    let head = |n: u64| format!("feature/issue-{n}-a-word");
    let issues = [
        in_review(4, &[], &head(4), &["tehas:refreshing"]),
        in_review(5, &["tehas:running"], &head(5), &[]),
        in_review(
            6,
            &["tehas:awaiting-merge"],
            &head(6),
            &["tehas:awaiting-merge"],
        ),
    ];
    let v = view(&issues, &none(), &markers());
    assert_eq!(v.working, set(&[4, 5]));
    assert_eq!(v.state(4), Some(&State::InReview));
    assert_eq!(v.refreshing, [(4, 104)].into());
}

/// #824: a refresh industry asked for holds an issue out of the start order
/// before any label shows it, and the hold says it is the refresh.
#[test]
fn an_asked_refresh_holds_an_issue_whose_paths_meet_it() {
    let head = |n: u64| format!("feature/issue-{n}-a-word");
    let mut review = in_review(4, &["tehas:awaiting-merge"], &head(4), &[]);
    review["body"] = json!("Change `src/q.rs`.");
    let ready = |n: u64, body: &str| json!({"number": n, "labels": {"nodes": [{"name": "tehas:ready"}]}, "comments": {"nodes": []}, "body": body});
    let issues = [
        review,
        ready(5, "Fix `src/`."),
        ready(6, "Fix `docs/x.md`."),
    ];
    let order = Order {
        priority: vec![],
        epics: vec![],
        loose: vec![4, 5, 6],
    };
    let paths = github::issue_paths(&issues);
    let rank = |asked: &[u64]| {
        let mut v = view(&issues, &none(), &markers());
        github::refreshes_asked(&mut v, &issues, &asked.iter().copied().collect());
        queue::rank(&order, &v, 2, &paths, &Default::default())
    };
    // Nothing asked: both start.
    assert_eq!(rank(&[]).ranked, vec![5, 6]);
    // #104 asked: #5 meets it and waits, #6 does not.
    let got = rank(&[104]);
    assert_eq!(got.ranked, vec![6]);
    let held = &got.held[&5];
    assert_eq!((held.with, held.refresh), (4, Some(104)));
    assert_eq!(
        github::overlap_says(held),
        "it changes src/q.rs too, and a refresh of #104, the pull request of #4, is asked or running"
    );
    // Another pull request's ask holds nothing here.
    assert_eq!(rank(&[999]).ranked, vec![5, 6]);
}

#[test]
fn a_stopped_cycle_with_a_pull_request_is_stuck() {
    let needs = "needs-human-attention";
    let i = in_review(5, &[needs], "feature/issue-5-a-word", &[]);
    assert_eq!(state(&i, &none(), &none(), &markers()), State::Stuck(105));
    // Held or not, the pull request is stuck and is shown so.
    assert_eq!(
        state(&i, &set(&[5]), &none(), &markers()),
        State::Stuck(105)
    );
}

#[test]
fn a_pull_request_is_not_stuck_while_a_cycle_runs_or_nobody_is_needed() {
    let needs = "needs-human-attention";
    let head = "feature/issue-5-a-word";
    for (labels, pull_labels) in [
        (vec![needs, "tehas:running"], vec![]),
        (vec![needs], vec!["tehas:refreshing"]),
        (vec![], vec![]),
        (vec!["tehas:running"], vec![]),
    ] {
        let i = in_review(5, &labels, head, &pull_labels);
        assert_eq!(
            state(&i, &none(), &none(), &markers()),
            State::InReview,
            "{labels:?} {pull_labels:?}"
        );
    }
}

#[test]
fn only_the_pull_request_of_the_issues_own_cycle_is_stuck() {
    let needs = "needs-human-attention";
    for head in [
        "a-persons-branch",
        "feature/issue-6-another",
        "takeover/issue-5",
    ] {
        let i = in_review(5, &[needs], head, &[]);
        assert_eq!(
            state(&i, &none(), &none(), &markers()),
            State::InReview,
            "{head}"
        );
    }
}

#[test]
fn state_running() {
    assert_eq!(
        state(&issue(6), &none(), &none(), &markers()),
        State::Running
    );
}

#[test]
fn state_planning() {
    let mut planned = issue(6);
    planned["labels"]["nodes"] = serde_json::json!([{"name": "tehas:planning"}]);
    assert_eq!(
        state(&planned, &none(), &none(), &markers()),
        State::Planning
    );
}

#[test]
fn state_waits() {
    assert_eq!(
        state(&issue(3), &none(), &set(&[2, 3]), &markers()),
        State::Waits(vec![2])
    );
}

#[test]
fn state_waits_not_on_closed_blockers() {
    // #2 is not open: the hold is over, and tehas:ready lets it start.
    assert_eq!(
        state(&issue(3), &none(), &set(&[3]), &markers()),
        State::CanStart
    );
}

#[test]
fn state_can_start() {
    assert_eq!(
        state(&issue(2), &none(), &none(), &markers()),
        State::CanStart
    );
}

#[test]
fn state_needs_approval() {
    assert_eq!(
        state(&issue(10), &none(), &none(), &markers()),
        State::NeedsApproval
    );
}

#[test]
fn marker_by_stranger_is_ignored() {
    let i = json!({
        "number": 11,
        "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]},
        "comments": {"nodes": [
            {"author": {"login": "acme-owner"}, "editor": null, "body": "<!-- tehas:blocked by=2 -->"},
            {"author": {"login": "stranger"}, "editor": null, "body": "<!-- tehas:blocked by=5 -->"},
        ]},
        "closedByPullRequestsReferences": {"nodes": []},
    });
    assert_eq!(
        state(&i, &none(), &set(&[2, 5]), &markers()),
        State::Waits(vec![2])
    );
}

#[test]
fn newest_marker_edited_by_another_account_holds() {
    // The dispatcher takes the newest marker by an allowed account and holds
    // the issue when someone other than its author edited it.
    let i = json!({
        "number": 11,
        "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]},
        "comments": {"nodes": [
            {"author": {"login": "acme-owner"}, "editor": null, "body": "<!-- tehas:blocked by=2 -->"},
            {"author": {"login": "acme-owner"}, "editor": {"login": "acme-millwright"}, "body": "<!-- tehas:blocked by=10 -->"},
        ]},
        "closedByPullRequestsReferences": {"nodes": []},
    });
    // Of the four reasons, this is Edited: an older marker does not stand in.
    assert_eq!(
        state(&i, &none(), &set(&[2, 10]), &markers()),
        State::Unnamed(Unnamed::Edited)
    );
    // Edited by its own author, it reads.
    let mut j = i.clone();
    j["comments"]["nodes"][1]["editor"] = json!({"login": "acme-owner"});
    assert_eq!(
        state(&j, &none(), &set(&[2, 10]), &markers()),
        State::Waits(vec![10])
    );
}

#[test]
fn prose_mention_is_not_a_marker() {
    // A mention with no list after it names the marker; it is not one, so
    // the older marker still holds.
    let i = json!({
        "number": 11,
        "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]},
        "comments": {"nodes": [
            {"author": {"login": "acme-owner"}, "editor": null, "body": "<!-- tehas:blocked by=2 -->"},
            {"author": {"login": "acme-millwright"}, "editor": null, "body": "I set the `tehas:blocked by=` marker on this one."},
        ]},
        "closedByPullRequestsReferences": {"nodes": []},
    });
    assert_eq!(
        state(&i, &none(), &set(&[2, 3]), &markers()),
        State::Waits(vec![2])
    );
}

/// A blocked issue whose newest counted comment is `body`, after an older
/// marker on #2.
fn held(body: &str) -> Value {
    json!({
        "number": 11,
        "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]},
        "comments": {"nodes": [
            {"author": {"login": "acme-owner"}, "editor": null, "body": "<!-- tehas:blocked by=2 -->"},
            {"author": {"login": "acme-owner"}, "editor": null, "body": body},
        ]},
        "closedByPullRequestsReferences": {"nodes": []},
    })
}

/// An epic with no sub-issues and no list items whose only marker is in
/// `body`, so its parts come from the marker or are none.
fn epic_marked(body: &str) -> Value {
    json!({
        "body": "An epic.",
        "subIssues": {"nodes": []},
        "comments": {"nodes": [{"author": {"login": "x"}, "body": body}]},
    })
}

/// What both readers give: an epic's parts, and a hold's open blockers
/// (all are open here). The dispatcher counts a comment as a hold only when
/// it holds a wrapped marker, so a bare `body` is read for the hold inside
/// a wrapped comment of its own: the same list, read by the same rules.
fn both(body: &str) -> (Vec<u64>, State) {
    let open: BTreeSet<u64> = (1..=100).collect();
    let hold = if body.contains("<!-- tehas:blocked") {
        body.to_string()
    } else {
        format!("<!-- {body} -->")
    };
    (
        github::parts(&epic_marked(body)),
        state(&held(&hold), &none(), &open, &markers()),
    )
}

#[test]
fn bare_and_wrapped_markers_read_the_same_through_both_readers() {
    for body in ["tehas:blocked by=12,34", "<!-- tehas:blocked by=12,34 -->"] {
        assert_eq!(
            both(body),
            (vec![12, 34], State::Waits(vec![12, 34])),
            "{body}"
        );
    }
}

#[test]
fn a_marker_holds_whatever_the_case_of_its_authors_login() {
    // GitHub's logins ignore case and GraphQL names an App by its slug, so a
    // marker from `Acme-Millwright` is the settings' `acme-millwright[bot]`,
    // and an edit by the author in another case is still the author's.
    let i = json!({
        "number": 11,
        "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]},
        "comments": {"nodes": [
            {"author": {"login": "Acme-Millwright"}, "editor": {"login": "acme-millwright"}, "body": "<!-- tehas:blocked by=5 -->"},
        ]},
        "closedByPullRequestsReferences": {"nodes": []},
    });
    assert_eq!(
        state(&i, &none(), &set(&[5]), &markers()),
        State::Waits(vec![5])
    );
}

#[test]
fn a_comment_with_only_a_bare_marker_does_not_hold() {
    // The dispatcher counts only comments with `<!-- tehas:blocked`. A newer
    // bare marker on a closed #2 does not replace the older wrapped one on
    // the open #5: tehas still holds on #5, and so does industry.
    let i = json!({
        "number": 11,
        "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]},
        "comments": {"nodes": [
            {"author": {"login": "acme-owner"}, "editor": null, "body": "<!-- tehas:blocked by=5 -->"},
            {"author": {"login": "acme-owner"}, "editor": null, "body": "tehas:blocked by=2"},
        ]},
        "closedByPullRequestsReferences": {"nodes": []},
    });
    assert_eq!(
        state(&i, &none(), &set(&[5]), &markers()),
        State::Waits(vec![5])
    );
}

/// Refused by both readers: the epic takes no parts from it, and the hold
/// neither names numbers nor says it waits on nothing.
fn refused(body: &str) {
    assert_eq!(both(body), (vec![], State::Unreadable), "{body}");
}

#[test]
fn a_leading_zero_is_refused_by_both_readers() {
    refused("tehas:blocked by=012");
    refused("<!-- tehas:blocked by=1,02 -->");
}

#[test]
fn a_list_over_twenty_is_refused_by_both_readers_not_cut() {
    let list: Vec<String> = (1..=21).map(|n| n.to_string()).collect();
    refused(&format!("<!-- tehas:blocked by={} -->", list.join(",")));
    refused(&format!("tehas:blocked by={}", list.join(",")));
    // Twenty still reads, whole.
    let twenty: Vec<u64> = (1..=20).collect();
    let body = format!("tehas:blocked by={}", list[..20].join(","));
    assert_eq!(both(&body), (twenty.clone(), State::Waits(twenty)));
}

#[test]
fn an_empty_part_or_a_ten_digit_part_is_refused() {
    refused("tehas:blocked by=1,,2");
    refused("<!-- tehas:blocked by=1,,2 -->");
    refused("tehas:blocked by=1234567890");
    refused("<!-- tehas:blocked by=1,1234567890 -->");
}

#[test]
fn an_unreadable_marker_is_not_a_wait_on_nothing() {
    // No counted marker: tehas holds it on nothing it can name.
    let none_counted = json!({
        "number": 11,
        "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]},
        "comments": {"nodes": []},
        "closedByPullRequestsReferences": {"nodes": []},
    });
    let no_marker = state(&none_counted, &none(), &set(&[2]), &markers());
    assert_eq!(no_marker, State::Unnamed(Unnamed::NoMarker));
    // The newest counted marker does not read: a different answer, and not
    // the older marker's #2 either.
    let unreadable = state(
        &held("<!-- tehas:blocked by=02 -->"),
        &none(),
        &set(&[2]),
        &markers(),
    );
    assert_eq!(unreadable, State::Unreadable);
    assert_ne!(unreadable, no_marker);
}

#[test]
fn a_hold_reads_only_wrapped_markers_and_skips_one_that_does_not_read() {
    // As the dispatcher's `blockers`: bare text in the comment is never read,
    // a wrapped marker that does not read is skipped, and the first wrapped
    // one that reads holds.
    let open: BTreeSet<u64> = (1..=1000).collect();
    for (body, on) in [
        (
            "Hold with `tehas:blocked by=712`.\n<!-- tehas:blocked by=712 -->",
            vec![712],
        ),
        (
            "Waits on 3 (tehas:blocked by=3, then more).\n<!-- tehas:blocked by=3 -->",
            vec![3],
        ),
        (
            "Set tehas:blocked by=5\n<!-- tehas:blocked by=6 -->",
            vec![6],
        ),
        (
            "<!-- tehas:blocked by=2 and 3 --> fixed: <!-- tehas:blocked by=4 -->",
            vec![4],
        ),
    ] {
        assert_eq!(
            state(&held(body), &none(), &open, &markers()),
            State::Waits(on),
            "{body}"
        );
    }
}

#[test]
fn an_epic_reads_a_wrapped_marker_after_bare_text_that_does_not_read() {
    let body = "Hold with `tehas:blocked by=712`.\n<!-- tehas:blocked by=712 -->";
    assert_eq!(github::parts(&epic_marked(body)), vec![712]);
    // A wrapped marker that reads is taken before a bare one, so the epic
    // and the hold name the same numbers.
    let body = "Set tehas:blocked by=5\n<!-- tehas:blocked by=6 -->";
    assert_eq!(github::parts(&epic_marked(body)), vec![6]);
}

#[test]
fn a_comment_whose_wrapped_markers_all_fail_is_unreadable_despite_bare_text() {
    let body = "tehas:blocked by=7\n<!-- tehas:blocked by=07 -->";
    assert_eq!(
        state(&held(body), &none(), &set(&[2, 7]), &markers()),
        State::Unreadable
    );
}

#[test]
fn a_real_empty_wait_reads_as_it_did() {
    // The fence around the change: queue's wording for a wait on nothing
    // it can name is the same.
    let i = json!({
        "number": 11,
        "title": "Held",
        "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]},
        "comments": {"nodes": []},
        "closedByPullRequestsReferences": {"nodes": []},
    });
    let mut v = view(&[i], &none(), &markers());
    // The reading no longer gives a wait on nothing: it says why.
    assert_eq!(v.state(11), Some(&State::Unnamed(Unnamed::NoMarker)));
    // A wait on nothing it can name still reads as it did.
    v.loose.get_mut(&11).unwrap().state = State::Waits(vec![]);
    assert_eq!(
        queue::held_back(&Pin::Issue(11), &v).as_deref(),
        Some("it waits on other issues")
    );
    // A hold that does not read says so, not that it waits on others.
    v.loose.get_mut(&11).unwrap().state = State::Unreadable;
    assert_eq!(
        queue::held_back(&Pin::Issue(11), &v).as_deref(),
        Some(
            "its blocker marker does not read; check the numbers after `tehas:blocked by=` and the ` -->` that closes it"
        )
    );
}

#[test]
fn newest_marker_that_does_not_read_holds() {
    // tehas holds an issue whose newest marker cannot be read, and does not
    // fall back to an older one. Of the four reasons, this is Unreadable:
    // it waits on a person to mend the marker, not on nothing.
    for bad in [
        "<!-- tehas:blocked by=02 -->",
        "<!-- tehas:blocked by=2,,3 -->",
        "<!-- tehas:blocked by=2 and 3 -->",
        "<!-- tehas:blocked by=1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21 -->",
        "<!-- tehas:blocked by=#12 -->",
        "<!-- tehas:blocked by= 12 -->",
        "<!-- tehas:blocked -->",
    ] {
        let i = json!({
            "number": 11,
            "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]},
            "comments": {"nodes": [
                {"author": {"login": "acme-owner"}, "editor": null, "body": "<!-- tehas:blocked by=2 -->"},
                {"author": {"login": "acme-owner"}, "editor": null, "body": bad},
            ]},
            "closedByPullRequestsReferences": {"nodes": []},
        });
        assert_eq!(
            state(&i, &none(), &set(&[2]), &markers()),
            State::Unreadable,
            "{bad}"
        );
    }
}

#[test]
fn state_blocked_only_with_closed_blockers_can_start() {
    // The dispatcher lists an issue labelled tehas:blocked in no other flow
    // as ready, and starts it once its blockers are closed.
    let i = json!({
        "number": 11,
        "labels": {"nodes": [{"name": "tehas:blocked"}]},
        "comments": {"nodes": [
            {"author": {"login": "acme-owner"}, "editor": null, "body": "<!-- tehas:blocked by=5 -->"},
        ]},
        "closedByPullRequestsReferences": {"nodes": []},
    });
    assert_eq!(state(&i, &none(), &set(&[11]), &markers()), State::CanStart);
    assert_eq!(
        state(&i, &none(), &set(&[5, 11]), &markers()),
        State::Waits(vec![5])
    );
}

#[test]
fn state_blocked_in_another_flow_needs_approval() {
    for flow in [
        "tehas:awaiting-merge",
        "tehas:question",
        "tehas:refreshing",
        "tehas:plan",
        "tehas:refine",
    ] {
        let i = json!({
            "number": 11,
            "labels": {"nodes": [{"name": "tehas:blocked"}, {"name": flow}]},
            "comments": {"nodes": [
                {"author": {"login": "acme-owner"}, "editor": null, "body": "<!-- tehas:blocked by=5 -->"},
            ]},
            "closedByPullRequestsReferences": {"nodes": []},
        });
        assert_eq!(
            state(&i, &none(), &set(&[11]), &markers()),
            State::NeedsApproval,
            "{flow}"
        );
    }
}

#[test]
fn blocked_without_a_marker_that_counts_waits() {
    // tehas holds a blocked issue whose marker is missing, so it is not
    // offered to start. Of the four reasons, this is NoMarker: a stranger's
    // marker is no marker to the dispatcher.
    let i = json!({
        "number": 11,
        "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]},
        "comments": {"nodes": [
            {"author": {"login": "stranger"}, "editor": null, "body": "<!-- tehas:blocked by=5 -->"},
        ]},
        "closedByPullRequestsReferences": {"nodes": []},
    });
    assert_eq!(
        state(&i, &none(), &set(&[5]), &markers()),
        State::Unnamed(Unnamed::NoMarker)
    );
}

/// A blocked issue with `comments` and `body`.
fn blocked_with(body: &str, comments: Value) -> Value {
    json!({
        "number": 11,
        "title": "Held",
        "body": body,
        "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]},
        "comments": {"nodes": comments},
        "closedByPullRequestsReferences": {"nodes": []},
    })
}

#[test]
fn a_marker_only_in_the_body_says_so() {
    // Today's commonest case: the marker went into the body, which tehas
    // does not read, so it held the issue on nothing anyone could see.
    // Any wrapped marker counts, even one that would not read: either way
    // it has to move into a comment.
    for body in [
        "Waits on the cart.\n\n<!-- tehas:blocked by=5 -->",
        "<!-- tehas:blocked by=5,6 -->",
        "<!-- tehas:blocked by=05 -->",
    ] {
        let i = blocked_with(body, json!([]));
        assert_eq!(
            state(&i, &none(), &set(&[5, 6]), &markers()),
            State::Unnamed(Unnamed::InBody),
            "{body}"
        );
        // A stranger's comment marker does not count either: still the body.
        let j = blocked_with(
            body,
            json!([{"author": {"login": "stranger"}, "editor": null, "body": "<!-- tehas:blocked by=5 -->"}]),
        );
        assert_eq!(
            state(&j, &none(), &set(&[5, 6]), &markers()),
            State::Unnamed(Unnamed::InBody),
            "{body}"
        );
    }
    // Prose naming the marker in the body is not one, and a bare one is no
    // hold even in a comment, as the dispatcher reads only wrapped markers:
    // NoMarker, whose words name the wrapped form.
    for body in [
        "Use the `tehas:blocked by=` marker.",
        "tehas:blocked by=5,6",
    ] {
        let i = blocked_with(body, json!([]));
        assert_eq!(
            state(&i, &none(), &set(&[5, 6]), &markers()),
            State::Unnamed(Unnamed::NoMarker),
            "{body}"
        );
    }
}

#[test]
fn a_counted_comment_marker_wins_over_the_body() {
    let counted = json!([{"author": {"login": "acme-owner"}, "editor": null, "body": "<!-- tehas:blocked by=7 -->"}]);
    let i = blocked_with("<!-- tehas:blocked by=5 -->", counted.clone());
    assert_eq!(
        state(&i, &none(), &set(&[5, 7]), &markers()),
        State::Waits(vec![7])
    );
    // An edited one is Edited, not InBody: the comment is where to look.
    let mut edited = counted;
    edited[0]["editor"] = json!({"login": "stranger"});
    let j = blocked_with("<!-- tehas:blocked by=5 -->", edited);
    assert_eq!(
        state(&j, &none(), &set(&[5, 7]), &markers()),
        State::Unnamed(Unnamed::Edited)
    );
}

#[test]
fn several_open_blockers_are_still_a_list() {
    let counted = json!([{"author": {"login": "acme-owner"}, "editor": null, "body": "<!-- tehas:blocked by=5,6,8 -->"}]);
    let mut all = vec![blocked_with("", counted)];
    for n in [5, 6, 8] {
        all.push(json!({
            "__typename": "Issue", "number": n, "title": "Blocker", "state": "OPEN", "body": "",
            "labels": {"nodes": []}, "comments": {"nodes": []},
            "closedByPullRequestsReferences": {"nodes": []},
        }));
    }
    let v = view(&all, &none(), &markers());
    assert_eq!(v.state(11), Some(&State::Waits(vec![5, 6, 8])));
    assert_eq!(
        queue::held_back(&Pin::Issue(11), &v).as_deref(),
        Some("it waits on #5, #6 and #8")
    );
}

#[test]
fn marker_without_the_label_holds_nothing() {
    let i = json!({
        "number": 11,
        "labels": {"nodes": [{"name": "tehas:ready"}]},
        "comments": {"nodes": [
            {"author": {"login": "acme-owner"}, "editor": null, "body": "<!-- tehas:blocked by=5 -->"},
        ]},
        "closedByPullRequestsReferences": {"nodes": []},
    });
    assert_eq!(state(&i, &none(), &set(&[5]), &markers()), State::CanStart);
}

/// Issue #823: industry decides whether a ticket is held, and hands the
/// factory only work that may start. Every way the one reading of a marker
/// holds a ticket keeps it out of what starts, pinned or not, in an epic or
/// loose, with every lane free; and the one ticket nothing holds is the one
/// handed over.
#[test]
fn a_held_ticket_is_never_handed_to_the_factory() {
    let owner =
        |body: &str| json!({"author": {"login": "acme-owner"}, "editor": null, "body": body});
    let ticket = |n: u64, labels: &[&str], body: &str, comments: Vec<Value>| {
        let labels: Vec<Value> = labels.iter().map(|l| json!({"name": l})).collect();
        json!({
            "__typename": "Issue", "number": n, "title": format!("#{n}"), "state": "OPEN",
            "body": body, "labels": {"nodes": labels}, "comments": {"nodes": comments},
            "closedByPullRequestsReferences": {"nodes": []},
        })
    };
    let held = ["tehas:ready", "tehas:blocked"];
    let all = vec![
        // The blocker every hold names, open and not ready.
        ticket(1, &[], "", vec![]),
        // Waits on an open blocker, by a counted marker.
        ticket(11, &held, "", vec![owner("<!-- tehas:blocked by=1 -->")]),
        // A lone tehas:blocked waits the same way.
        ticket(
            12,
            &["tehas:blocked"],
            "",
            vec![owner("<!-- tehas:blocked by=1 -->")],
        ),
        // Held with no counted marker: a stranger's, a bare one, one in the
        // body, one edited by another account.
        ticket(
            13,
            &held,
            "",
            vec![
                json!({"author": {"login": "stranger"}, "editor": null, "body": "<!-- tehas:blocked by=1 -->"}),
            ],
        ),
        ticket(14, &held, "", vec![owner("tehas:blocked by=1")]),
        ticket(15, &held, "<!-- tehas:blocked by=1 -->", vec![]),
        ticket(
            16,
            &held,
            "",
            vec![
                json!({"author": {"login": "acme-owner"}, "editor": {"login": "stranger"}, "body": "<!-- tehas:blocked by=1 -->"}),
            ],
        ),
        // Held by a marker that does not read.
        ticket(17, &held, "", vec![owner("<!-- tehas:blocked by=01 -->")]),
        // An epic whose one part waits on the blocker.
        ticket(30, &["epic"], "- #31", vec![]),
        ticket(31, &held, "", vec![owner("<!-- tehas:blocked by=1 -->")]),
        // Nothing holds it: the marker names only a closed issue.
        ticket(
            20,
            &["tehas:ready", "tehas:blocked"],
            "",
            vec![owner("<!-- tehas:blocked by=2 -->")],
        ),
        // Held only by a "blocked by" link, with no tehas:blocked at all.
        linked(
            ticket(18, &["tehas:ready"], "", vec![]),
            vec![link(1, "OPEN", REPO)],
        ),
    ];
    let v = view(&all, &none(), &markers());
    let holds = [11, 12, 13, 14, 15, 16, 17, 18, 31];
    for n in holds {
        assert_ne!(v.state(n), Some(&State::CanStart), "#{n} reads as free");
    }
    let mut priority: Vec<Pin> = holds.iter().map(|&n| Pin::Issue(n)).collect();
    priority.push(Pin::Epic(30));
    let order = Order {
        priority,
        epics: vec![30],
        loose: vec![11, 12, 13, 14, 15, 16, 17, 18, 20],
    };
    let want = queue::pick(&order, &v, 20, 0);
    assert_eq!(want, vec![20]);
}

// --- blocked-by links, as the dispatcher's links_ok holds on them ---

fn link(n: u64, state: &str, repo: &str) -> Value {
    json!({"number": n, "state": state, "repository": {"nameWithOwner": repo}})
}

/// `issue` with these "blocked by" links, all of them read.
fn linked(mut issue: Value, links: Vec<Value>) -> Value {
    issue["blockedBy"] = json!({"totalCount": links.len(), "nodes": links});
    issue
}

/// A ready issue with no marker and no `tehas:blocked`.
fn ready(n: u64) -> Value {
    json!({"__typename": "Issue", "number": n, "title": format!("#{n}"), "state": "OPEN",
        "body": "", "labels": {"nodes": [{"name": "tehas:ready"}]}, "comments": {"nodes": []},
        "closedByPullRequestsReferences": {"nodes": []}})
}

#[test]
fn a_hand_set_link_holds_the_ticket() {
    let i = linked(ready(9), vec![link(5, "OPEN", REPO)]);
    assert_eq!(
        state(&i, &none(), &set(&[5, 9]), &markers()),
        State::Waits(vec![5])
    );
    let v = view(&[ready(5), i], &none(), &markers());
    // What the ticket page greys Start, Retry and Plan out on.
    assert_eq!(workshop_sync::ticket_chat::waits_of(&v, 9), [5]);
    let order = Order {
        priority: vec![Pin::Issue(9)],
        epics: vec![],
        loose: vec![9, 5],
    };
    let want = queue::pick(&order, &v, 5, 0);
    assert_eq!(want, vec![5], "#9 was handed to the factory");
}

#[test]
fn a_link_to_a_closed_issue_does_not_hold() {
    let i = linked(ready(9), vec![link(5, "CLOSED", REPO)]);
    assert_eq!(state(&i, &none(), &set(&[9]), &markers()), State::CanStart);
}

#[test]
fn a_stale_link_holds_after_the_marker_moves() {
    // The marker moved from #5 to #6 and #6 closed; the App's link to #5
    // stays, and tehas holds on it while #5 is open.
    let mut i = linked(ready(9), vec![link(5, "OPEN", REPO)]);
    i["labels"] = json!({"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]});
    i["comments"] = json!({"nodes": [{"author": {"login": "acme-owner"}, "editor": null,
        "body": "<!-- tehas:blocked by=6 -->"}]});
    assert_eq!(
        state(&i, &none(), &set(&[5, 9]), &markers()),
        State::Waits(vec![5])
    );
    // While both are open, both are named, once each.
    let both = linked(
        i.clone(),
        vec![link(6, "OPEN", REPO), link(5, "OPEN", REPO)],
    );
    assert_eq!(
        state(&both, &none(), &set(&[5, 6, 9]), &markers()),
        State::Waits(vec![5, 6])
    );
}

#[test]
fn a_link_to_another_repository_holds() {
    let i = linked(ready(9), vec![link(5, "OPEN", "acme/acme-api")]);
    let held = state(&i, &none(), &set(&[5, 9]), &markers());
    assert_eq!(held, State::Unnamed(Unnamed::Linked));
    // An issue of this repository is named beside it; the case of the
    // repository's name does not matter.
    let j = linked(
        ready(9),
        vec![
            link(5, "OPEN", "acme/acme-api"),
            link(7, "OPEN", "Acme/Acme-Web"),
        ],
    );
    assert_eq!(
        state(&j, &none(), &set(&[7, 9]), &markers()),
        State::Waits(vec![7])
    );
}

#[test]
fn an_unreadable_link_list_holds() {
    // More links than were read, and none read at all: either may hide an
    // open blocker, so the ticket is held.
    let mut cut = linked(ready(9), vec![link(5, "CLOSED", REPO)]);
    cut["blockedBy"]["totalCount"] = json!(51);
    let mut missing = ready(9);
    missing["blockedBy"] = Value::Null;
    for i in [cut, missing] {
        assert_eq!(
            github::state(&i, REPO, &none(), &set(&[9]), &markers()),
            State::Unnamed(Unnamed::Linked),
            "{i}"
        );
    }
    let mut no_list = ready(9);
    no_list.as_object_mut().unwrap().remove("blockedBy");
    assert_eq!(
        github::state(&no_list, REPO, &none(), &set(&[9]), &markers()),
        State::Unnamed(Unnamed::Linked)
    );
}

#[test]
fn a_link_nobody_can_name_holds_the_ticket_page_too() {
    // With and without tehas:ready: the factory holds it either way.
    let mut not_ready = linked(ready(9), vec![link(5, "OPEN", "acme/acme-api")]);
    not_ready["labels"] = json!({"nodes": []});
    for i in [
        linked(ready(9), vec![link(5, "OPEN", "acme/acme-api")]),
        not_ready,
    ] {
        let v = view(std::slice::from_ref(&i), &none(), &markers());
        assert!(workshop_sync::ticket_chat::unnamed_of(&v, 9));
        let waits = workshop_sync::ticket_chat::waits_of(&v, 9);
        let now = workshop_sync::ticket_chat::state(&i, true, &waits, true);
        assert_eq!(now, Ticket::Blocked, "{i}");
        let why = workshop_sync::ticket_chat::refused(
            &now,
            &queue::ticket::Action::Start,
            "acme-owner",
            true,
        );
        assert_eq!(why.as_deref(), Some(queue::ticket::BLOCKED_WHY));
        // The history reads it as the page does.
        let reads = github::ticket_reads(std::slice::from_ref(&i), &v);
        assert_eq!(reads[0].ticket, Ticket::Blocked);
    }
}

// --- view ---

#[test]
fn view_reads_open_industry_milestones_as_releases() {
    let mut all = issues();
    let put = |all: &mut Vec<Value>, n: u64, m: Value| {
        all.iter_mut().find(|i| i["number"] == n).unwrap()["milestone"] = m;
    };
    put(
        &mut all,
        1,
        json!({"number": 3, "title": "0.10 Ripeä Ilves", "state": "OPEN"}),
    );
    put(
        &mut all,
        5,
        json!({"number": 4, "title": "0.11 Sileä Salakka", "state": "OPEN"}),
    );
    // A project's own milestone and a closed one move nothing.
    put(
        &mut all,
        2,
        json!({"number": 1, "title": "Q4 launch", "state": "OPEN"}),
    );
    put(
        &mut all,
        10,
        json!({"number": 2, "title": "0.9 Sorja Käki", "state": "CLOSED"}),
    );
    let v = view(&all, &none(), &markers());
    let minor = |m: u64| queue::milestone::Version {
        major: 0,
        minor: m,
        patch: 0,
    };
    assert_eq!(
        v.releases.into_iter().collect::<Vec<_>>(),
        vec![(1, minor(10)), (5, minor(11))]
    );
}

#[test]
fn view_puts_parts_in_their_epic_and_rest_loose() {
    let mut all = issues();
    all.push(json!({"__typename": "PullRequest", "number": 9, "title": "A pull request", "state": "OPEN"}));
    let v = view(&all, &none(), &markers());
    assert_eq!(v.epics.keys().copied().collect::<Vec<_>>(), vec![1, 4]);
    let parts = |e: u64| -> Vec<(u64, State)> {
        v.epics[&e]
            .parts
            .iter()
            .map(|p| (p.issue, p.state.clone()))
            .collect()
    };
    assert_eq!(v.epics[&1].title, "Checkout rework");
    assert_eq!(
        parts(1),
        vec![(2, State::CanStart), (3, State::Waits(vec![2]))]
    );
    assert_eq!(
        parts(4),
        vec![(6, State::Running), (7, State::NeedsApproval)]
    );
    assert_eq!(
        v.loose
            .values()
            .map(|i| (i.issue, i.state.clone()))
            .collect::<Vec<_>>(),
        vec![
            (5, State::CanStart),
            (8, State::InReview),
            (10, State::NeedsApproval)
        ]
    );
    // A title is kept as GitHub gives it; the page escapes it.
    assert_eq!(
        v.epics[&4].parts[1].title,
        "Search page <script>alert(1)</script>"
    );
}

#[test]
fn view_leaves_out_parts_that_are_not_open() {
    // Epic #1 names #2 and #3; only #3 is in the list of open issues.
    let all: Vec<Value> = issues().into_iter().filter(|i| i["number"] != 2).collect();
    let v = view(&all, &none(), &markers());
    let parts: Vec<u64> = v.epics[&1].parts.iter().map(|p| p.issue).collect();
    assert_eq!(parts, vec![3]);
    // #2 is closed now, so #3 waits on nothing.
    assert_eq!(v.epics[&1].parts[0].state, State::CanStart);
}

// --- the client ---

#[tokio::test]
async fn token_is_reused_until_near_expiry() {
    let fake = fake_github::start(fake_github::Script::default());
    let g = gh(&fake);
    assert_eq!(g.token_for(REPO, None).await.unwrap(), fake_github::TOKEN);
    assert_eq!(g.token_for(REPO, None).await.unwrap(), fake_github::TOKEN);
    assert_eq!(fake.mints(), 1);
    assert_eq!(
        fake.requests(),
        vec![
            "GET /repos/acme/acme-web/installation",
            "POST /app/installations/77/access_tokens"
        ]
    );
}

#[tokio::test]
async fn token_near_expiry_is_minted_again() {
    let fake = fake_github::start(fake_github::Script {
        expires_at: "2000-01-01T00:00:00Z".into(),
        ..Default::default()
    });
    let g = gh(&fake);
    g.token_for(REPO, None).await.unwrap();
    g.token_for(REPO, None).await.unwrap();
    assert_eq!(fake.mints(), 2);
}

#[tokio::test]
async fn debug_of_gh_holds_no_key_or_token() {
    let fake = fake_github::start(fake_github::Script::default());
    let g = gh(&fake);
    g.token_for(REPO, None).await.unwrap();
    let shown = format!("{g:?}");
    assert!(!shown.contains(fake_github::TOKEN), "{shown}");
    assert!(!shown.contains("PRIVATE KEY"), "{shown}");
}

#[tokio::test]
async fn issues_are_read_page_by_page() {
    let fake = fake_github::start(fake_github::Script {
        pages: pages(),
        ..Default::default()
    });
    let got = gh(&fake).issues(REPO).await.unwrap();
    let numbers: Vec<u64> = got.iter().map(|i| i["number"].as_u64().unwrap()).collect();
    assert_eq!(numbers, vec![1, 2, 3, 4, 5, 6, 7, 8, 10]);
    let asked = fake.graphql();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0]["variables"]["owner"], "acme");
    assert_eq!(asked[0]["variables"]["name"], "acme-web");
    assert_eq!(asked[0]["variables"]["after"], Value::Null);
    assert_eq!(asked[1]["variables"]["after"], "c1");
}

#[tokio::test]
async fn graphql_errors_are_an_error() {
    let fake = fake_github::start(fake_github::Script {
        pages: vec![json!({"errors": [{"message": "Something went wrong"}]})],
        ..Default::default()
    });
    let err = gh(&fake).issues(REPO).await.unwrap_err();
    assert!(err.contains("Something went wrong"), "{err}");
}

#[tokio::test]
async fn closed_issues_are_read_page_by_page() {
    let fake = fake_github::start(fake_github::Script {
        closed: closed_pages(),
        ..Default::default()
    });
    // The same instant eight days back, as `since` takes it.
    let now = 1_793_683_200;
    let got = gh(&fake)
        .closed_issues(REPO, now - achievements::KEEP_DAYS * 86_400)
        .await
        .unwrap();
    let numbers: Vec<u64> = got.iter().map(|i| i["number"].as_u64().unwrap()).collect();
    assert_eq!(numbers, vec![20, 21, 22, 23]);
    let asked = fake.closed_queries();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0]["variables"]["owner"], "acme");
    assert_eq!(asked[0]["variables"]["name"], "acme-web");
    assert_eq!(
        asked[0]["variables"]["since"],
        // 1793683200 is 2026-11-03T05:20:00Z, the read's own clock.
        "2026-10-26T05:20:00Z"
    );
    assert_eq!(asked[0]["variables"]["after"], Value::Null);
    assert_eq!(asked[1]["variables"]["after"], "c1");
    // GitHub orders issues by update and filters them by update time: it has
    // no close to order or filter by, and a query that names one fails.
    let line = asked[0]["query"].as_str().unwrap();
    assert!(line.contains("field: UPDATED_AT"), "{line}");
    assert!(line.contains("since:"), "{line}");
    assert!(line.contains("$since: DateTime!"), "{line}");
    assert!(!line.contains("CLOSED_AT"), "{line}");
    assert!(!line.contains("closedSince"), "{line}");
    // What a card reads is there: the state reason, the close, and the lines
    // of the pulls that closed the issue.
    assert_eq!(got[1]["stateReason"], "COMPLETED");
    assert_eq!(got[1]["closedAt"], "2026-11-01T10:30:00Z");
    assert_eq!(
        got[1]["closedByPullRequestsReferences"]["nodes"][0]["additions"],
        120
    );
    assert_eq!(
        got[1]["closedByPullRequestsReferences"]["nodes"][0]["deletions"],
        40
    );
    assert_eq!(got[3]["stateReason"], "NOT_PLANNED");
    // The queue's query was not asked, and neither was the other's: the read
    // went to the closed handler and nowhere else.
    assert!(fake.graphql().is_empty());
    assert_eq!(
        fake.closed_queries().len(),
        2,
        "both pages were the closed read"
    );
}

/// One page of the closed issues answer holding `nodes`, the last page.
fn closed_page_of(nodes: Value) -> Value {
    json!({"data": {"repository": {"issues": {
        "pageInfo": {"hasNextPage": false, "endCursor": "c1"},
        "nodes": nodes,
    }}}})
}

/// A closed issue as the closed issues query answers it, closed at `closed_at`.
fn closed_node(number: u64, closed_at: Value) -> Value {
    json!({"__typename": "Issue", "number": number, "title": "An issue",
        "state": "CLOSED", "body": "", "closedAt": closed_at,
        "stateReason": "COMPLETED", "labels": {"nodes": []},
        "subIssues": {"nodes": []},
        "closedByPullRequestsReferences": {"nodes": []}})
}

#[tokio::test]
async fn closed_issues_keep_only_the_closes_in_the_window() {
    // Both were updated in the window, which is what the query asks: #40 was
    // closed in it, #41 closed before it and only commented on since.
    let fake = fake_github::start(fake_github::Script {
        closed: vec![closed_page_of(json!([
            closed_node(40, json!("2026-11-02T09:00:00Z")),
            closed_node(41, json!("2026-10-20T09:00:00Z")),
        ]))],
        ..Default::default()
    });
    // 1793683200 is 2026-11-03T05:20:00Z; the window opens 2026-10-26T05:20:00Z.
    let now = 1_793_683_200;
    let got = gh(&fake)
        .closed_issues(REPO, now - achievements::KEEP_DAYS * 86_400)
        .await
        .unwrap();
    let numbers: Vec<u64> = got.iter().map(|i| i["number"].as_u64().unwrap()).collect();
    assert_eq!(numbers, vec![40]);
}

#[tokio::test]
async fn closed_issues_with_no_close_time_are_dropped() {
    let fake = fake_github::start(fake_github::Script {
        closed: vec![closed_page_of(json!([
            closed_node(50, Value::Null),
            closed_node(51, json!("2026-11-02T09:00:00Z")),
        ]))],
        ..Default::default()
    });
    let now = 1_793_683_200;
    let got = gh(&fake)
        .closed_issues(REPO, now - achievements::KEEP_DAYS * 86_400)
        .await
        .unwrap();
    let numbers: Vec<u64> = got.iter().map(|i| i["number"].as_u64().unwrap()).collect();
    assert_eq!(numbers, vec![51]);
}

#[tokio::test]
async fn closed_issues_of_a_second_that_names_no_date_are_refused() {
    let fake = fake_github::start(fake_github::Script::default());
    // A clock past the last year chrono can name a date of GitHub's shape: the
    // read is refused rather than asking GitHub for a window it cannot name.
    let err = gh(&fake).closed_issues(REPO, i64::MAX).await.unwrap_err();
    assert!(err.contains("not a GitHub time"), "{err}");
    assert!(fake.requests().is_empty(), "{:?}", fake.requests());
}

#[tokio::test]
async fn closed_issues_errors_are_an_error() {
    let fake = fake_github::start(fake_github::Script {
        closed: vec![json!({"errors": [{"message": "Something went wrong"}]})],
        ..Default::default()
    });
    let err = gh(&fake)
        .closed_issues(REPO, 1_793_277_005)
        .await
        .unwrap_err();
    assert!(err.contains("Something went wrong"), "{err}");
}

#[tokio::test]
async fn closed_issues_without_a_next_cursor_are_an_error() {
    let fake = fake_github::start(fake_github::Script {
        closed: vec![json!({"data": {"repository": {"issues": {
            "pageInfo": {"hasNextPage": true, "endCursor": Value::Null},
            "nodes": []
        }}}})],
        ..Default::default()
    });
    let err = gh(&fake)
        .closed_issues(REPO, 1_793_277_005)
        .await
        .unwrap_err();
    assert!(err.contains("no next page"), "{err}");
}

#[tokio::test]
async fn closed_issues_that_repeat_their_page_are_an_error() {
    // A layer that replays one answer - a proxy's cache, a GitHub edge with a
    // stale payload - says `hasNextPage` with the same cursor every time. The
    // read asks for that cursor once and no more: a read whose end depends
    // wholly on a field the other side supplies must not hang the task that
    // runs it every ten minutes.
    let one = json!({"data": {"repository": {"issues": {
        "pageInfo": {"hasNextPage": true, "endCursor": "c0"},
        "nodes": [{"__typename": "Issue", "number": 20, "state": "CLOSED"}]
    }}}});
    let fake = fake_github::start(fake_github::Script {
        closed: vec![one.clone()],
        ..Default::default()
    });
    let got = tokio::time::timeout(
        Duration::from_secs(10),
        gh(&fake).closed_issues(REPO, 1_793_277_005),
    )
    .await
    .expect("the read ends rather than paging forever");
    let err = got.unwrap_err();
    assert!(err.contains("repeated its page"), "{err}");
    // Once for the page, once for the cursor it repeated: no storm of POSTs.
    assert_eq!(fake.closed_queries().len(), 2, "{:?}", fake.requests());
}

#[tokio::test]
async fn closed_issues_of_more_pages_than_this_reads_are_an_error() {
    // Every page is a new cursor, so nothing repeats and the read is bounded
    // only by the ceiling on pages. The script holds page 0 and the fake is
    // told to hand back a cursor of its own for any cursor beyond it, so the
    // read lands on that one page over and over while the cursor it asks with
    // is always new - nothing here can be mistaken for the read stuck on a
    // cursor it has seen. A factory's eight-day window holds nowhere near this
    // many closes; a repository, or a proxy, that says otherwise gets an error,
    // not a task that asks GitHub a thousand times.
    let page = json!({"data": {"repository": {"issues": {
        "pageInfo": {"hasNextPage": true, "endCursor": "c0"},
        "nodes": [{"__typename": "Issue", "number": 1, "state": "CLOSED"}]
    }}}});
    let fake = fake_github::start(fake_github::Script {
        closed: vec![page],
        ..Default::default()
    });
    fake.closed_fresh_cursor("next-");
    let got = tokio::time::timeout(
        Duration::from_secs(30),
        gh(&fake).closed_issues(REPO, 1_793_277_005),
    )
    .await
    .expect("the read ends at the page bound");
    let err = got.unwrap_err();
    assert!(err.contains("more than 40 pages"), "{err}");
    // 40 pages asked - `after` null for the first, then 39 cursors - and the
    // read stops there rather than paging on.
    assert_eq!(fake.closed_queries().len(), 40, "{:?}", fake.requests());
    assert_eq!(
        fake.closed_queries()[1]["variables"]["after"],
        "next-1",
        "a cursor the fake made, which the read has not asked with before"
    );
    assert_eq!(
        fake.closed_queries()[2]["variables"]["after"],
        "next-2",
        "and a new one every page"
    );
}

#[tokio::test]
async fn a_closed_issues_answer_that_is_not_json_is_an_error() {
    // The fake answers a page of its own; a body that is not JSON at all is
    // what an intermediate proxy's page looks like to the read.
    let fake = fake_github::start(fake_github::Script {
        closed: vec![json!({"not": "the shape GitHub gives"})],
        ..Default::default()
    });
    let err = gh(&fake)
        .closed_issues(REPO, 1_793_277_005)
        .await
        .unwrap_err();
    assert!(err.contains("gave no issues"), "{err}");
}

#[tokio::test]
async fn a_closed_issues_answer_that_is_not_200_is_an_error() {
    // A proxy's page, a rate limit, a repository that is not there: the read
    // is refused, and the reason names the query and no request, so no token
    // can be in it.
    for status in [401u16, 403, 404, 500] {
        let fake = fake_github::start(fake_github::Script::default());
        fake.closed_status(status);
        let err = gh(&fake)
            .closed_issues(REPO, 1_793_277_005)
            .await
            .unwrap_err();
        // The read reached the closed handler: were it answered by the queue's
        // pages instead, this would assert the ceiling against the wrong one.
        assert_eq!(fake.closed_queries().len(), 1, "{status}");
        assert!(
            err.contains(&format!("{status} to the closed issues query")),
            "{err}"
        );
        assert!(!err.contains(fake_github::TOKEN), "{err}");
    }
}

#[tokio::test]
async fn a_repo_that_is_not_owner_name_is_refused() {
    let fake = fake_github::start(fake_github::Script::default());
    let g = gh(&fake);
    for bad in ["acme", "acme/web/x", "acme/../x", "acme/we b", "/x"] {
        assert!(g.issues(bad).await.is_err(), "{bad}");
        assert!(g.closed_issues(bad, 1_793_277_005).await.is_err(), "{bad}");
        assert!(g.add_label(bad, 1, "epic").await.is_err(), "{bad}");
    }
    assert!(fake.requests().is_empty(), "{:?}", fake.requests());
}

// --- sync ---

/// The fake's answers for the ticket state: label events with who and when,
/// and a hold comment.
fn ticket_pages() -> Vec<Value> {
    serde_json::from_str(include_str!("../fixtures/ticket-pages.json")).unwrap()
}

fn ticket_issue(n: u64) -> Value {
    ticket_pages()[0]["data"]["repository"]["issues"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["number"] == n)
        .unwrap()
        .clone()
}

#[test]
fn label_events_say_who_and_when() {
    let events = github::label_events(&ticket_issue(7));
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].label, "tehas:ready");
    assert!(events[0].added);
    assert_eq!(events[0].actor.as_deref(), Some("acme-owner"));
    assert_eq!(events[0].at, 1_793_865_600, "2026-11-05T08:00:00Z");
    assert!(!events[1].added);
}

#[test]
fn a_hold_comment_is_read_until_ready_comes_after_it() {
    let issue = ticket_issue(7);
    let events = github::label_events(&issue);
    let (hold, posted) = github::hold_of(&issue, &events).unwrap();
    assert_eq!(hold.by, "acme-owner");
    assert_eq!(hold.reason, "waits for the design review");
    assert_eq!(posted, 1_793_876_400, "2026-11-05T11:00:00Z");

    let mut released = issue.clone();
    released["timelineItems"]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(
            json!({"__typename": "LabeledEvent", "createdAt": "2026-11-05T12:00:00Z",
            "actor": {"login": "acme-owner"}, "label": {"name": "tehas:ready"}}),
        );
    let events = github::label_events(&released);
    assert_eq!(github::hold_of(&released, &events), None);
}

#[test]
fn a_hold_comment_edited_by_someone_else_holds_nothing() {
    let mut issue = ticket_issue(7);
    issue["comments"]["nodes"][0]["editor"] = json!({"login": "someone-else"});
    assert_eq!(github::hold_of(&issue, &github::label_events(&issue)), None);
}

/// The legacy read of slice 6: a hold comment as a 1.0.x install wrote it
/// reads as the project marker `industry:hold` and still holds, with its
/// reason and what it waited on, and one a person wrote that does not read
/// holds too, saying so.
#[test]
fn a_one_zero_hold_comment_still_holds() {
    let issue = |body: &str| {
        json!({"comments": {"nodes": [{"createdAt": "2026-11-05T11:00:00Z",
            "author": {"login": "acme-owner"}, "body": body}]}})
    };
    let written = [
        (
            "<!-- industry:hold by=acme-owner -->\nHeld by acme-owner: later\n\nAdd `tehas:ready` again to release it.",
            vec![],
        ),
        (
            "<!-- industry:hold by=acme-owner waited_on=3,4 -->\nHeld by acme-owner: later It waited on #3 and #4.\n\nAdd `tehas:ready` again to release it.",
            vec![3, 4],
        ),
        (
            "<!-- industry:hold by=acme-owner waited_on=3,4 -->\r\nHeld by acme-owner: later It waited on #3 and #4.\r\n\r\nAdd `tehas:ready` again to release it.",
            vec![3, 4],
        ),
    ];
    for (body, waited_on) in written {
        let (hold, _) = github::hold_of(&issue(body), &[]).unwrap_or_else(|| panic!("{body}"));
        assert_eq!(hold.by, "acme-owner");
        assert_eq!(hold.reason, "later");
        assert_eq!(hold.waited_on, waited_on);
    }
    for body in [
        "> <!-- industry:hold by=acme-owner -->\n> Held by acme-owner: later",
        "\n<!-- industry:hold by=acme-owner -->\nHeld by acme-owner: later",
        "<!-- industry:hold by=acme-owner",
        "<!-- industry:hold by=acme-owner extra=1 -->\nHeld by acme-owner: later",
        "<!-- industry:hold by=someone -->\nHeld by someone: later",
    ] {
        let (hold, _) = github::hold_of(&issue(body), &[]).unwrap_or_else(|| panic!("{body}"));
        assert_eq!(hold.by, "acme-owner", "{body}");
        assert!(
            hold.reason
                .starts_with("a hold comment that does not read ("),
            "{body}: {}",
            hold.reason
        );
    }
    assert_eq!(
        github::hold_of(&issue("Held by acme-owner: later"), &[]),
        None
    );
}

#[test]
fn ticket_reads_give_each_open_issue_its_state() {
    let issues: Vec<Value> = ticket_pages()[0]["data"]["repository"]["issues"]["nodes"]
        .as_array()
        .unwrap()
        .clone();
    let view = view(&issues, &none(), &markers());
    let reads = github::ticket_reads(&issues, &view);
    let state = |n: u64| &reads.iter().find(|r| r.issue == n).unwrap().ticket;
    assert_eq!(reads.len(), 4);
    assert_eq!(state(2), &Ticket::Queued);
    assert!(matches!(state(7), Ticket::Held(_)), "{:?}", state(7));
}

#[tokio::test]
async fn the_issues_query_asks_for_label_events_and_comment_times() {
    let gh_fake = fake_github::start(fake_github::Script {
        pages: ticket_pages(),
        ..Default::default()
    });
    gh(&gh_fake).issues(REPO).await.unwrap();
    let query = gh_fake.graphql()[0]["query"].as_str().unwrap().to_owned();
    assert!(query.contains("LABELED_EVENT, UNLABELED_EVENT"), "{query}");
    assert!(query.contains("actor { login } label { name }"), "{query}");
    assert!(
        query.contains("comments(last: 100) { nodes { createdAt"),
        "{query}"
    );
}

async fn ticket_sync(managed: Option<&str>) -> github::SyncReport {
    let orders = FakeOrders::default();
    let (report, writes) = order_sync(ticket_pages(), status_running_one(), &orders, managed).await;
    assert!(writes.is_empty(), "{writes:?}");
    report.unwrap()
}

#[tokio::test]
async fn managed_tickets_are_read_on_each_sync() {
    let report = ticket_sync(Some("acme-workshop[bot]")).await;
    assert_eq!(report.tickets.len(), 4);
    assert!(ticket_sync(None).await.tickets.is_empty());
}

fn order_two_first() -> Order {
    Order {
        priority: vec![Pin::Issue(2)],
        epics: vec![1, 4],
        loose: vec![5, 8, 10],
    }
}

#[tokio::test]
async fn unreadable_status_sends_no_order() {
    let orders = FakeOrders::default();
    let gh_fake = fake_github::start(fake_github::Script {
        pages: pages(),
        ..Default::default()
    });
    let mcp_fake = fake_mcp::start(fake_mcp::Script {
        status: Some(500),
        ..Default::default()
    });
    let mcp = mcp::Client::new(&mcp_fake.url, fake_mcp::KEY.into()).unwrap();
    let got = github::sync(
        &gh(&gh_fake),
        &mcp,
        REPO,
        &order_two_first(),
        &github::Rules {
            lanes: 2,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
        },
    )
    .await;
    assert!(got.is_err(), "{got:?}");
    assert!(orders.asked().is_empty(), "{:?}", orders.asked());
    assert!(gh_fake.writes().is_empty(), "{:?}", gh_fake.writes());
}

#[tokio::test]
async fn status_of_another_repo_sends_no_order() {
    let orders = FakeOrders::default();
    let gh_fake = fake_github::start(fake_github::Script {
        pages: pages(),
        ..Default::default()
    });
    let mut status = status_running_one();
    status["repo"] = json!("acme/elsewhere");
    let mcp_fake =
        fake_mcp::start(fake_mcp::Script::default().tool(FactoryTool::Status.name(), status));
    let mcp = mcp::Client::new(&mcp_fake.url, fake_mcp::KEY.into()).unwrap();
    let err = github::sync(
        &gh(&gh_fake),
        &mcp,
        REPO,
        &order_two_first(),
        &github::Rules {
            lanes: 2,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
        },
    )
    .await
    .unwrap_err();
    assert!(err.contains("acme/elsewhere"), "{err}");
    assert!(orders.asked().is_empty(), "{:?}", orders.asked());
    assert!(gh_fake.writes().is_empty());
}

#[tokio::test]
async fn sync_reads_the_links_and_starts_no_linked_issue() {
    let orders = FakeOrders::default();
    // #2 goes first by the order, but a person linked it as blocked by the
    // open #5: tehas holds it, so the sync marks nothing it would refuse.
    let mut pages = pages();
    for page in &mut pages {
        for node in page["data"]["repository"]["issues"]["nodes"]
            .as_array_mut()
            .unwrap()
        {
            if node["number"] == 2 {
                node["blockedBy"] = json!({"totalCount": 1, "nodes": [link(5, "OPEN", REPO)]});
            }
        }
    }
    let gh_fake = fake_github::start(fake_github::Script {
        pages,
        ..Default::default()
    });
    let mcp_fake = fake_mcp::start(
        fake_mcp::Script::default().tool(FactoryTool::Status.name(), status_running_one()),
    );
    let mcp = mcp::Client::new(&mcp_fake.url, fake_mcp::KEY.into()).unwrap();
    let report = github::sync(
        &gh(&gh_fake),
        &mcp,
        REPO,
        &order_two_first(),
        &github::Rules {
            lanes: 2,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
        },
    )
    .await
    .unwrap();
    assert!(
        gh_fake.graphql()[0]["query"]
            .as_str()
            .unwrap()
            .contains("blockedBy(first: 50) { totalCount nodes { number state repository { nameWithOwner } } }"),
        "the issues query does not ask for the links"
    );
    assert_eq!(report.view.state(2), Some(&State::Waits(vec![5])));
    assert!(!report.next.contains(&2), "{:?}", report.next);
    assert!(!report.ranked.contains(&2), "{:?}", report.ranked);
}

// --- gh's config ---

/// A scratch directory, and a path in it that is not there yet: the config
/// writer makes it, with its own mode.
fn dir() -> (testing::TestDir, PathBuf) {
    let t = testing::TestDir::new("chat-gh");
    let d = t.join("gh");
    (t, d)
}

#[test]
fn gh_config_is_mode_600() {
    let (_t, d) = dir();
    // Not `write_exe`: production writes both files here and nothing runs
    // them, so no fork can hold one, and the modes are what is asserted.
    github::write_gh_config(&d, "ghs_one").unwrap();
    github::write_gh_config(&d, "ghs_two").unwrap();
    let hosts = d.join("hosts.yml");
    let mode = std::fs::metadata(&hosts).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let text = std::fs::read_to_string(&hosts).unwrap();
    assert!(text.contains("oauth_token: ghs_two"), "{text}");
    assert!(!text.contains("ghs_one"), "{text}");
    // Without a config of version 1, gh tries to migrate the hosts file,
    // which needs the account's name, and an installation token has none.
    let config = std::fs::read_to_string(d.join("config.yml")).unwrap();
    assert!(config.contains("version: \"1\""), "{config}");
    let dir_mode = std::fs::metadata(&d).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);
    // Nothing is left beside them.
    let mut names: Vec<String> = std::fs::read_dir(&d)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["config.yml", "hosts.yml"]);
}

#[test]
fn gh_config_refuses_a_token_that_could_break_the_file() {
    let (_t, d) = dir();
    assert!(github::write_gh_config(&d, "ghs_x\nuser: other").is_err());
    assert!(github::write_gh_config(&d, "").is_err());
}

// --- Milestones: the bump and the tag (spec 2026-11-05-ticket-state.md) -------

#[tokio::test]
async fn a_bump_is_opened_as_the_person_and_its_files_read_as_the_app() {
    use workshop_sync::milestones::{As, Bump};
    use workshop_sync::ports::Forge;
    let fake = fake_github::start(fake_github::Script {
        file: "[workspace.package]\nversion = \"0.9.2\"\n".repeat(4),
        ..Default::default()
    });
    let gh = gh(&fake);
    let base = gh
        .base("acme/acme-web", &["Cargo.toml".to_owned()])
        .await
        .unwrap();
    assert_eq!((base.branch.as_str(), base.sha.as_str()), ("main", "base"));
    assert_eq!(
        base.files[0].1,
        "[workspace.package]\nversion = \"0.9.2\"\n".repeat(4)
    );
    let bump = Bump {
        branch: "release-v0.9.3".into(),
        title: "release v0.9.3".into(),
        body: "Release v0.9.3.".into(),
        files: vec![("Cargo.toml".into(), "version = \"0.9.3\"\n".into())],
    };
    let pr = gh
        .open_bump(
            As::Person(fake_github::USER_TOKEN),
            "acme/acme-web",
            &base,
            &bump,
        )
        .await
        .unwrap();
    assert_eq!(pr.number, 77);
    let r = fake.release();
    let by = |what: &str| -> Vec<String> {
        r.iter()
            .filter(|(req, _, _)| req.starts_with(what))
            .map(|(_, who, _)| who.clone())
            .collect()
    };
    assert_eq!(by("GET /repos/acme/acme-web/contents/"), ["app"]);
    for write in [
        "POST /repos/acme/acme-web/git/trees",
        "POST /repos/acme/acme-web/git/commits",
        "POST /repos/acme/acme-web/git/refs",
        "POST /repos/acme/acme-web/pulls",
    ] {
        assert_eq!(by(write), ["user"], "{write}");
    }
    let pull = r
        .iter()
        .find(|(req, _, _)| req.ends_with("/pulls"))
        .unwrap();
    assert_eq!(pull.2["head"], "release-v0.9.3");
    assert_eq!(pull.2["base"], "main");
    let tree = r
        .iter()
        .find(|(req, _, _)| req.ends_with("/git/trees"))
        .unwrap();
    assert_eq!(tree.2["base_tree"], "tree0");
    assert_eq!(tree.2["tree"][0]["content"], "version = \"0.9.3\"\n");
}

#[tokio::test]
async fn a_bump_again_moves_the_branch_a_closed_pull_request_left() {
    use workshop_sync::milestones::{As, Bump};
    use workshop_sync::ports::Forge;
    let fake = fake_github::start(fake_github::Script {
        file: "version = \"0.9.2\"\n".into(),
        ..Default::default()
    });
    let gh = gh(&fake);
    let base = gh
        .base("acme/acme-web", &["Cargo.toml".to_owned()])
        .await
        .unwrap();
    let bump = Bump {
        branch: "release-v0.9.3".into(),
        title: "release v0.9.3".into(),
        body: "Release v0.9.3.".into(),
        files: vec![("Cargo.toml".into(), "version = \"0.9.3\"\n".into())],
    };
    let token = fake_github::USER_TOKEN;
    gh.open_bump(As::Person(token), "acme/acme-web", &base, &bump)
        .await
        .unwrap();
    // The pull request is closed unmerged; GitHub keeps its branch. The
    // second press moves the branch to its own commit and opens a new one.
    let pr = gh
        .open_bump(As::Person(token), "acme/acme-web", &base, &bump)
        .await
        .unwrap();
    assert_eq!(pr.number, 77);
    let r = fake.release();
    let moved: Vec<_> = r
        .iter()
        .filter(|(req, _, _)| req.starts_with("PATCH "))
        .collect();
    assert_eq!(moved.len(), 1, "{r:?}");
    assert_eq!(
        moved[0].0,
        "PATCH /repos/acme/acme-web/git/refs/heads/release-v0.9.3"
    );
    assert_eq!(moved[0].1, "user");
    assert_eq!(moved[0].2, json!({"sha": "commit1", "force": true}));
    let pulls = r
        .iter()
        .filter(|(req, _, _)| req.ends_with("/pulls"))
        .count();
    assert_eq!(pulls, 2);
    // A branch an open pull request still uses is not moved.
    fake.with(|s| fake_github::Script {
        open_heads: vec!["release-v0.9.3".into()],
        ..s
    });
    let e = gh
        .open_bump(As::Person(token), "acme/acme-web", &base, &bump)
        .await
        .unwrap_err();
    assert!(e.contains("open pull request #77"), "{e}");
    let r = fake.release();
    assert_eq!(
        r.iter()
            .filter(|(req, _, _)| req.starts_with("PATCH "))
            .count(),
        1
    );
}

#[tokio::test]
async fn a_persons_branch_of_the_bumps_name_is_not_moved() {
    use workshop_sync::milestones::{As, Bump};
    use workshop_sync::ports::Forge;
    let token = fake_github::USER_TOKEN;
    let bump = Bump {
        branch: "release-v0.9.3".into(),
        title: "release v0.9.3".into(),
        body: "Release v0.9.3.".into(),
        files: vec![("Cargo.toml".into(), "version = \"0.9.3\"\n".into())],
    };
    // Each head is not industry's bump: another title, a merge, and a parent
    // the default branch does not hold. The last one is industry's own, on a
    // parent the default branch has since moved past, and is moved.
    let heads = [
        (
            json!({"message": "my own work", "parents": [{"sha": "base"}]}),
            false,
        ),
        (
            json!({"message": "release v0.9.3", "parents": [{"sha": "base"}, {"sha": "old"}]}),
            false,
        ),
        (
            json!({"message": "release v0.9.3", "parents": [{"sha": "elsewhere"}]}),
            false,
        ),
        (
            json!({"message": "release v0.9.3\n", "parents": [{"sha": "old"}]}),
            true,
        ),
    ];
    for (head, moved) in heads {
        let fake = fake_github::start(fake_github::Script {
            file: "version = \"0.9.2\"\n".into(),
            ..Default::default()
        });
        let gh = gh(&fake);
        let base = gh
            .base("acme/acme-web", &["Cargo.toml".to_owned()])
            .await
            .unwrap();
        gh.open_bump(As::Person(token), "acme/acme-web", &base, &bump)
            .await
            .unwrap();
        fake.with(|s| fake_github::Script {
            branch_commit: Some(head.clone()),
            ..s
        });
        let got = gh
            .open_bump(As::Person(token), "acme/acme-web", &base, &bump)
            .await;
        let patches = fake
            .release()
            .iter()
            .filter(|(req, _, _)| req.starts_with("PATCH "))
            .count();
        if moved {
            assert_eq!(got.map(|o| o.number), Ok(77), "{head}");
            assert_eq!(patches, 1, "{head}");
        } else {
            let e = got.unwrap_err();
            assert!(
                e.contains("not a version bump industry made"),
                "{head}: {e}"
            );
            assert_eq!(patches, 0, "{head}");
        }
    }
}

#[tokio::test]
async fn the_tag_is_made_as_the_app_and_kept_when_it_is_there() {
    use workshop_sync::ports::Forge;
    let fake = fake_github::start(fake_github::Script::default());
    gh(&fake)
        .tag("acme/acme-web", "v0.9.3", "merge")
        .await
        .unwrap();
    let r = fake.release();
    assert_eq!(r[0].1, "app");
    assert_eq!(r[0].2, json!({"ref": "refs/tags/v0.9.3", "sha": "merge"}));
    // After a restart the tag may be there already: on the same commit it is
    // fine, on another it is said.
    fake.with(|s| fake_github::Script {
        tag_on: Some("merge".into()),
        ..s
    });
    gh(&fake)
        .tag("acme/acme-web", "v0.9.3", "merge")
        .await
        .unwrap();
    let e = gh(&fake)
        .tag("acme/acme-web", "v0.9.3", "other")
        .await
        .unwrap_err();
    assert!(e.contains("another commit"), "{e}");
}

/// `sync` over the usual issues with `status` as the factory's answer, and
/// the writes it made to GitHub.
async fn sync_with(status: Value) -> (Result<github::SyncReport, String>, Vec<(String, u64)>) {
    let orders = FakeOrders::default();
    let gh_fake = fake_github::start(fake_github::Script {
        pages: pages(),
        ..Default::default()
    });
    let mcp_fake =
        fake_mcp::start(fake_mcp::Script::default().tool(FactoryTool::Status.name(), status));
    let mcp = mcp::Client::new(&mcp_fake.url, fake_mcp::KEY.into()).unwrap();
    let report = github::sync(
        &gh(&gh_fake),
        &mcp,
        REPO,
        &order_two_first(),
        &github::Rules {
            lanes: 2,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
        },
    )
    .await;
    (report, gh_fake.writes())
}

#[tokio::test]
async fn a_malformed_building_count_fails_the_sync() {
    // Read as 0, a damaged count would free every lane.
    for bad in [json!(2.5), json!(-1), json!("x")] {
        let mut status = status_running_one();
        status["queue"]["building"] = bad.clone();
        status["cycles"] = json!([]);
        let (report, writes) = sync_with(status).await;
        let err = report.err().unwrap_or_else(|| panic!("{bad} was taken"));
        assert!(err.contains("queue.building"), "{bad}: {err}");
        assert!(writes.is_empty(), "{bad}: {writes:?}");
    }
}

#[tokio::test]
async fn an_absent_building_count_reads_the_cycles() {
    let (want, _) = sync_with(status_running_one()).await;
    let mut status = status_running_one();
    status["queue"].as_object_mut().unwrap().remove("building");
    let (got, _) = sync_with(status.clone()).await;
    assert_eq!(got.unwrap().next, want.unwrap().next);
    // Without the running cycle too, both lanes are free: the cycle counted.
    status["cycles"] = json!([]);
    let (idle, _) = sync_with(status).await;
    let (busy, _) = sync_with(status_running_one()).await;
    assert_ne!(idle.unwrap().next, busy.unwrap().next);
}

/// `pages()` with the bodies of some issues replaced.
fn pages_with_bodies(bodies: &[(u64, &str)]) -> Vec<Value> {
    let mut pages = pages();
    for page in &mut pages {
        for node in page["data"]["repository"]["issues"]["nodes"]
            .as_array_mut()
            .unwrap()
        {
            if let Some((_, body)) = bodies.iter().find(|(n, _)| node["number"] == *n) {
                node["body"] = json!(body);
            }
        }
    }
    pages
}

#[tokio::test]
async fn sync_holds_an_issue_whose_paths_meet_running_work() {
    let orders = FakeOrders::default();
    // #6 runs and changes `lib/`; #5 says, in the factory's list form, that
    // it changes a file under it.
    let gh_fake = fake_github::start(fake_github::Script {
        pages: pages_with_bodies(&[
            (6, "Rework `lib/`."),
            (5, "Fix it. [paths: `lib/a.sh`, docs/x.md (new)]"),
            (2, "Change `src/main.rs`."),
        ]),
        ..Default::default()
    });
    let mcp_fake = fake_mcp::start(
        fake_mcp::Script::default().tool(FactoryTool::Status.name(), status_running_one()),
    );
    let mcp = mcp::Client::new(&mcp_fake.url, fake_mcp::KEY.into()).unwrap();
    let order = Order {
        priority: vec![Pin::Issue(5)],
        epics: vec![1, 4],
        loose: vec![2, 5, 8, 10],
    };
    let report = github::sync(
        &gh(&gh_fake),
        &mcp,
        REPO,
        &order,
        &github::Rules {
            lanes: 2,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
        },
    )
    .await
    .unwrap();
    // Pinned first, #5 is held all the same, and its lane goes to #2.
    assert!(gh_fake.writes().is_empty(), "{:?}", gh_fake.writes());
    assert_eq!(report.next, vec![2]);
    assert!(!report.ranked.contains(&5), "{:?}", report.ranked);
    let held = &report.held[&5];
    assert_eq!((held.with, held.busy), (6, true));
    assert_eq!(held.shared, vec!["lib/a.sh".to_owned()]);
    assert_eq!(
        github::overlap_says(held),
        "it changes lib/a.sh too, and #6 is in progress"
    );
}

#[test]
fn issue_paths_leave_out_bodies_that_name_none() {
    let all = vec![
        json!({"number": 1, "body": "Edit `a/b.rs` and `c.md`."}),
        json!({"number": 2, "body": "Nothing named."}),
        json!({"number": 3}),
    ];
    let got = github::issue_paths(&all);
    assert_eq!(got.keys().copied().collect::<Vec<_>>(), vec![1]);
    assert_eq!(got[&1], vec!["a/b.rs".to_owned(), "c.md".to_owned()]);
}

/// #824: the files a refreshed pull request changes are paths of its
/// issue, so an issue whose body names nothing still holds one that meets
/// its pull request; files not all read hold every issue that names a path.
#[test]
fn a_refreshed_pull_requests_files_are_its_issues_paths() {
    let mut review = in_review(4, &["tehas:awaiting-merge"], "feature/issue-4-a-word", &[]);
    review["body"] = json!("Nothing named.");
    let ready = |n: u64, body: &str| json!({"number": n, "labels": {"nodes": [{"name": "tehas:ready"}]}, "comments": {"nodes": []}, "body": body});
    let issues = [
        review,
        ready(5, "Fix `src/`."),
        ready(6, "Fix `docs/x.md`."),
        ready(7, "Nothing named either."),
    ];
    let order = Order {
        priority: vec![],
        epics: vec![],
        loose: vec![4, 5, 6, 7],
    };
    let mut v = view(&issues, &none(), &markers());
    github::refreshes_asked(&mut v, &issues, &set(&[104]));
    let rank = |files: &[(u64, &[&str])]| {
        let files = files
            .iter()
            .map(|(n, f)| (*n, f.iter().map(|s| (*s).to_owned()).collect()))
            .collect();
        let mut paths = github::issue_paths(&issues);
        github::refresh_paths(&mut paths, &v, &files);
        queue::rank(&order, &v, 3, &paths, &Default::default())
    };
    // Its body names nothing, and its pull request changes src/q.rs.
    let got = rank(&[(104, &["src/q.rs"])]);
    assert_eq!(got.ranked, vec![6, 7]);
    let held = &got.held[&5];
    assert_eq!((held.with, held.refresh), (4, Some(104)));
    assert_eq!(held.shared, vec!["src/q.rs".to_owned()]);
    // A pull request that changes no file holds nothing.
    assert_eq!(rank(&[(104, &[])]).ranked, vec![5, 6, 7]);
    // Its files were not all read: what names a path waits.
    let got = rank(&[]);
    assert_eq!(got.ranked, vec![7]);
    assert_eq!(got.held.keys().copied().collect::<Vec<_>>(), vec![5, 6]);
}

#[test]
fn pull_files_leave_out_a_pull_request_not_all_read() {
    let data = json!({"repository": {
        "p1": {"number": 1, "files": {"totalCount": 2, "nodes": [{"path": "a.rs"}, {"path": "b/c.md"}]}},
        "p2": {"number": 2, "files": {"totalCount": 101, "nodes": [{"path": "a.rs"}]}},
        "p3": {"number": 3, "files": {"nodes": [{"path": "a.rs"}]}},
        "p4": {"number": 4, "files": {"totalCount": 0, "nodes": []}},
    }});
    let got = github::pull_files(&data);
    assert_eq!(got.keys().copied().collect::<Vec<_>>(), vec![1, 4]);
    assert_eq!(got[&1], vec!["a.rs".to_owned(), "b/c.md".to_owned()]);
    let q = github::files_query(REPO, &set(&[40, 7])).unwrap().unwrap();
    let text = q["query"].as_str().unwrap();
    assert!(text.contains("p7: pullRequest(number: 7)"), "{text}");
    assert!(text.contains("p40: pullRequest(number: 40)"), "{text}");
    assert!(github::files_query(REPO, &none()).unwrap().is_none());
}

/// #824 end to end: a refresh industry asked for, of a pull request whose
/// issue names no paths, keeps out of the order sent an issue that meets
/// the files it changes; when they cannot be read, the issue waits too.
#[tokio::test]
async fn sync_holds_an_issue_that_meets_an_asked_refreshs_files() {
    let mut pages = pages_with_bodies(&[(2, "Change `src/main.rs`.")]);
    let mut review = in_review(
        40,
        &["tehas:awaiting-merge"],
        "feature/issue-40-a-word",
        &[],
    );
    review["body"] = json!("Nothing named.");
    pages[0]["data"]["repository"]["issues"]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(review);
    let files = json!({"repository": {"p140": {"number": 140, "files": {"totalCount": 1, "nodes": [{"path": "src/main.rs"}]}}}});
    for (data, unread) in [(files, false), (Value::Null, true)] {
        let orders = FakeOrders::default();
        let gh_fake = fake_github::start(fake_github::Script {
            pages: pages.clone(),
            pull_files_data: data,
            ..Default::default()
        });
        let mcp_fake = fake_mcp::start(
            fake_mcp::Script::default().tool(FactoryTool::Status.name(), status_running_one()),
        );
        let mcp = mcp::Client::new(&mcp_fake.url, fake_mcp::KEY.into()).unwrap();
        let order = Order {
            priority: vec![],
            epics: vec![1, 4],
            loose: vec![2, 5, 8, 10, 40],
        };
        let report = github::sync(
            &gh(&gh_fake),
            &mcp,
            REPO,
            &order,
            &github::Rules {
                lanes: 2,
                reserved: &none(),
                markers: &markers(),
                managed: None,
                orders: &orders,
                refreshes: &set(&[140]),
                milestones: settings::Milestones::Industry,
                stalls: &Default::default(),
            },
        )
        .await
        .unwrap();
        assert!(!report.ranked.contains(&2), "{:?}", report.ranked);
        let held = &report.held[&2];
        assert_eq!((held.with, held.refresh), (40, Some(140)));
        assert_eq!(report.files_unread.is_some(), unread);
        let sent = orders.asked();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(!sent[0].split([' ', ',']).any(|w| w == "2"), "{sent:?}");
    }
}

// --- one app, installations looked up ---

fn one_app(fake: &fake_github::Fake) -> Gh {
    Gh::new(github_client::app::App {
        id: 12345,
        pem: PEM.to_owned(),
    })
    .with_api(&fake.url)
}

#[tokio::test]
async fn token_for_caches_per_owner_and_scope() {
    let fake = fake_github::start(fake_github::Script::default());
    let gh = one_app(&fake);
    let wide = github_client::app::Scope::agents(&["acme-web".to_owned()]);
    let narrow = github_client::app::Scope::agents(&["settings".to_owned()]);
    for _ in 0..2 {
        assert_eq!(
            gh.token_for("acme/acme-web", Some(&wide)).await.unwrap(),
            fake_github::TOKEN
        );
    }
    assert_eq!(fake.mints(), 1, "same owner and scope: one mint");
    gh.token_for("acme/settings", Some(&narrow)).await.unwrap();
    gh.token_for("acme/acme-web", None).await.unwrap();
    assert_eq!(fake.mints(), 3, "another scope: another mint");
    gh.token_for("other-owner/x", Some(&wide)).await.unwrap();
    assert_eq!(fake.mints(), 4, "another owner: another mint");
    let installs = fake
        .requests()
        .into_iter()
        .filter(|r| r.ends_with("/installation"))
        .collect::<Vec<_>>();
    assert_eq!(
        installs,
        [
            "GET /repos/acme/acme-web/installation",
            "GET /repos/other-owner/x/installation"
        ],
        "one lookup per owner"
    );
    let bodies = fake.record.lock().unwrap().mint_bodies.clone();
    assert_eq!(bodies[0], (77, wide.json()));
    assert_eq!(bodies[1], (77, narrow.json()));
    assert_eq!(bodies[2], (77, serde_json::Value::Null));
    assert_eq!(bodies[3], (88, wide.json()));
}

#[tokio::test]
async fn token_for_names_repos_the_app_is_not_on_and_owners_it_is_not_on() {
    let fake = fake_github::start(fake_github::Script::default());
    let gh = one_app(&fake);
    let scope = github_client::app::Scope::agents(&["uninstalled".to_owned()]);
    let e = gh
        .token_for("acme/uninstalled", Some(&scope))
        .await
        .unwrap_err();
    assert!(e.contains("uninstalled") && !e.contains("no token"), "{e}");
    let e = gh.token_for("nobody/x", None).await.unwrap_err();
    assert!(e.contains("nobody") && e.contains("404"), "{e}");
}

#[tokio::test]
async fn login_is_the_slug_and_bot_and_debug_shows_no_key() {
    let fake = fake_github::start(fake_github::Script::default());
    let gh = one_app(&fake);
    assert_eq!(gh.login().await.unwrap(), "acme-industry[bot]");
    let shown = format!("{gh:?}");
    assert!(!shown.contains("PRIVATE"), "{shown}");
}

// --- epics ---

/// Issue #825: industry writes the `epic` label and decides when a part may
/// start. An issue whose title marks it an epic is labelled, never handed
/// to the factory, and its parts start in its place, all on the same sync.
/// A label a person took off stays off, and an issue whose label history
/// could not be read is not labelled.
#[tokio::test]
async fn sync_labels_a_marked_epic_and_starts_its_parts() {
    let orders = FakeOrders::default();
    let issue = |n: u64, title: &str, labels: &[&str], body: &str, timeline: Value| {
        let labels: Vec<Value> = labels.iter().map(|l| json!({"name": l})).collect();
        let mut i = json!({
            "__typename": "Issue", "number": n, "title": title, "state": "OPEN",
            "body": body, "labels": {"nodes": labels}, "subIssues": {"nodes": []},
            "comments": {"nodes": []}, "closedByPullRequestsReferences": {"nodes": []},
        });
        if !timeline.is_null() {
            i["timelineItems"] = json!({"nodes": timeline});
        }
        i
    };
    let taken_off = json!([
        {"__typename": "LabeledEvent", "createdAt": "2026-11-01T08:00:00Z",
         "actor": {"login": "acme-factory[bot]"}, "label": {"name": "epic"}},
        {"__typename": "UnlabeledEvent", "createdAt": "2026-11-02T08:00:00Z",
         "actor": {"login": "acme-owner"}, "label": {"name": "epic"}},
    ]);
    let page = json!({"data": {"repository": {"issues": {
        "pageInfo": {"hasNextPage": false, "endCursor": null},
        "nodes": [
            issue(40, "Epic: search", &[], "- #41\n- #42", json!([])),
            issue(41, "Index", &["tehas:ready"], "", json!([])),
            issue(42, "Page", &["tehas:ready"], "", json!([])),
            issue(50, "Epic: old plan", &[], "- #51", taken_off),
            issue(51, "Old part", &[], "", json!([])),
            issue(60, "[Epic] unread", &[], "- #61", Value::Null),
            issue(61, "Unread part", &[], "", json!([])),
        ],
    }}}});
    let gh_fake = fake_github::start(fake_github::Script {
        pages: vec![page],
        ..Default::default()
    });
    let mcp_fake = fake_mcp::start(
        fake_mcp::Script::default().tool(FactoryTool::Status.name(), status_running_one()),
    );
    let mcp = mcp::Client::new(&mcp_fake.url, fake_mcp::KEY.into()).unwrap();
    let report = github::sync(
        &gh(&gh_fake),
        &mcp,
        REPO,
        &Order {
            priority: vec![Pin::Issue(40)],
            epics: Vec::new(),
            loose: Vec::new(),
        },
        &github::Rules {
            lanes: 3,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
        },
    )
    .await
    .unwrap();
    assert_eq!(gh_fake.writes(), vec![("epic".to_owned(), 40)]);
    assert_eq!(report.labelled, vec![40]);
    assert!(report.unlabelled.is_empty(), "{:?}", report.unlabelled);
    assert_eq!(report.next, vec![41, 42]);
    let parts: Vec<u64> = report.view.epics[&40]
        .parts
        .iter()
        .map(|p| p.issue)
        .collect();
    assert_eq!(parts, vec![41, 42]);
    assert_eq!(
        report.view.loose.keys().copied().collect::<Vec<_>>(),
        vec![50, 51, 60, 61]
    );
}

#[test]
fn an_epic_label_is_written_only_on_an_open_issue_with_a_whole_timeline() {
    let mut i = json!({
        "__typename": "Issue", "number": 7, "title": "Epic: search", "state": "OPEN",
        "labels": {"nodes": []}, "timelineItems": {"nodes": []},
    });
    assert!(github::epic_to_label(&i));
    assert!(github::is_epic(&i));
    i["state"] = json!("CLOSED");
    assert!(!github::epic_to_label(&i));
    i["state"] = json!("OPEN");
    // 100 label events is as many as the read asks: an older removal of
    // `epic` may be missing.
    let other = json!({"__typename": "LabeledEvent", "label": {"name": "tehas:ready"}});
    i["timelineItems"]["nodes"] = Value::Array(vec![other; 100]);
    assert!(!github::epic_to_label(&i));
    assert!(!github::is_epic(&i));
    i["timelineItems"]["nodes"] = Value::Array(Vec::new());
    i["__typename"] = json!("PullRequest");
    assert!(!github::epic_to_label(&i));
}

#[test]
fn the_issues_query_reads_as_many_label_events_as_the_epic_rule_counts() {
    // `epic_read` calls a timeline of 100 events cut.
    assert!(
        include_str!("../../src/github.rs")
            .contains("timelineItems(last: 100, itemTypes: [LABELED_EVENT, UNLABELED_EVENT])")
    );
}

// --- the start order (#1001) ---

/// A factory's start order as the gate would answer: what was asked, and an
/// answer that holds it, or `refuse` as the failure.
#[derive(Default)]
struct FakeOrders {
    asked: std::sync::Mutex<Vec<String>>,
    features: Vec<&'static str>,
    refuse: Option<String>,
    /// What the factory answers after a clear. None answers that it holds none,
    /// as tehas does; some other state stands for an order that survived it.
    clear_state: Option<&'static str>,
}

impl FakeOrders {
    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
    fn answer(&self, json: String) -> Result<factory_api::OrderShow, String> {
        match &self.refuse {
            Some(why) => Err(why.clone()),
            None => factory_api::OrderShow::parse(&json).map_err(|e| e.to_string()),
        }
    }
}

impl workshop_sync::ports::Orders for FakeOrders {
    fn api(&self) -> workshop_sync::ticket_chat::Fut<'_, factory_api::Api> {
        let features = self.features.clone();
        Box::pin(async move {
            let json = json!({"api": 1, "repo": REPO, "features": features}).to_string();
            factory_api::Api::parse(&json).map_err(|e| e.to_string())
        })
    }
    fn set<'a>(
        &'a self,
        issues: &'a [u64],
    ) -> workshop_sync::ticket_chat::Fut<'a, factory_api::OrderShow> {
        Box::pin(async move {
            let list: Vec<String> = issues.iter().map(u64::to_string).collect();
            self.asked
                .lock()
                .unwrap()
                .push(format!("set {} --only", list.join(",")));
            self.answer(
                json!({"api": 1, "state": "ok", "issues": issues, "only": true,
                       "reason": "industry queue"})
                .to_string(),
            )
        })
    }

    fn clear(&self) -> workshop_sync::ticket_chat::Fut<'_, factory_api::OrderShow> {
        Box::pin(async move {
            self.asked.lock().unwrap().push("clear".to_owned());
            let state = self.clear_state.unwrap_or("none");
            let mut shown = json!({"api": 1, "state": state});
            if state != "none" {
                shown["only"] = json!(true);
            }
            self.answer(shown.to_string())
        })
    }
}

/// `pages()` with every label taken off: no issue can start and none is held.
fn pages_unlabelled() -> Vec<Value> {
    let mut pages = pages();
    for page in &mut pages {
        for node in page["data"]["repository"]["issues"]["nodes"]
            .as_array_mut()
            .unwrap()
        {
            node["labels"] = json!({"nodes": []});
        }
    }
    pages
}

/// `sync` over `pages` with the start order sent through `orders`, under
/// `managed`.
async fn order_sync(
    pages: Vec<Value>,
    status: Value,
    orders: &FakeOrders,
    managed: Option<&str>,
) -> (Result<github::SyncReport, String>, Vec<(String, u64)>) {
    order_reserved(pages, status, orders, managed, &none()).await
}

/// `pages()` with every label taken off except `tehas:ready` on one issue.
fn pages_one_ready(n: u64) -> Vec<Value> {
    let mut pages = pages_unlabelled();
    for page in &mut pages {
        for node in page["data"]["repository"]["issues"]["nodes"]
            .as_array_mut()
            .unwrap()
        {
            if node["number"] == n {
                node["labels"] = json!({"nodes": [{"name": "tehas:ready"}]});
            }
        }
    }
    pages
}

/// [`order_sync`] with the numbers the millwright reserves for a person.
async fn order_reserved(
    pages: Vec<Value>,
    status: Value,
    orders: &FakeOrders,
    managed: Option<&str>,
    reserved: &BTreeSet<u64>,
) -> (Result<github::SyncReport, String>, Vec<(String, u64)>) {
    let gh_fake = fake_github::start(fake_github::Script {
        pages,
        ..Default::default()
    });
    let mcp_fake =
        fake_mcp::start(fake_mcp::Script::default().tool(FactoryTool::Status.name(), status));
    let mcp = mcp::Client::new(&mcp_fake.url, fake_mcp::KEY.into()).unwrap();
    let report = github::sync(
        &gh(&gh_fake),
        &mcp,
        REPO,
        &order_two_first(),
        &github::Rules {
            lanes: 2,
            reserved,
            markers: &markers(),
            managed,
            orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
        },
    )
    .await;
    (report, gh_fake.writes())
}

/// A sync of `pages` with lanes free and no cycle running, whose
/// factory answers `factory_decisions` with `decisions` (none: it does not
/// serve them), after a sync that learnt `stalls`.
async fn stall_sync(
    pages: Vec<Value>,
    decisions: Option<Value>,
    stalls: &queue::stall::Stalls,
) -> github::SyncReport {
    let orders = FakeOrders::default();
    let gh_fake = fake_github::start(fake_github::Script {
        pages,
        ..Default::default()
    });
    let status = json!({
        "status": "pass", "stale": false, "repo": REPO, "paused": false,
        "queue": {"inLine": 1, "building": 0}, "cycles": [],
        "time": "2026-11-19T12:00:00Z",
    });
    let mut script = fake_mcp::Script::default().tool(FactoryTool::Status.name(), status);
    if let Some(d) = decisions {
        script = script.tool(FactoryTool::Decisions.name(), d);
    }
    let mcp_fake = fake_mcp::start(script);
    let mcp = mcp::Client::new(&mcp_fake.url, fake_mcp::KEY.into()).unwrap();
    github::sync(
        &gh(&gh_fake),
        &mcp,
        REPO,
        &order_two_first(),
        &github::Rules {
            lanes: 2,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls,
        },
    )
    .await
    .unwrap()
}

fn skip_of(n: u64, time: &str) -> Value {
    json!({"decisions": [
        {"time": time, "decision": "skip", "issue": n, "reason": "its question on record could not be read"},
    ], "whole": false})
}

/// #5 is first and the factory skips it on two syncs running, with lanes
/// free: it leaves the order, and comes back once the factory starts it
/// (#1411).
#[tokio::test]
async fn an_issue_the_factory_keeps_skipping_leaves_the_order() {
    let first = stall_sync(
        pages_one_ready(5),
        Some(skip_of(5, "2026-11-19T10:00:00Z")),
        &Default::default(),
    )
    .await;
    assert_eq!(first.ranked, vec![5]);
    assert!(first.skipped.is_empty());
    assert!(first.decisions_unread.is_none());

    let second = stall_sync(
        pages_one_ready(5),
        Some(skip_of(5, "2026-11-19T10:01:00Z")),
        &first.stalls,
    )
    .await;
    assert!(second.ranked.is_empty(), "{:?}", second.ranked);
    assert_eq!(
        second.skipped,
        [(5, "its question on record could not be read".to_owned())].into()
    );

    let mut started = skip_of(5, "2026-11-19T10:02:00Z");
    started["decisions"][0]["decision"] = json!("start");
    let third = stall_sync(pages_one_ready(5), Some(started), &second.stalls).await;
    assert_eq!(third.ranked, vec![5]);
}

/// A factory whose decisions cannot be read stalls nothing (rule 2).
#[tokio::test]
async fn unread_decisions_stall_nothing() {
    let first = stall_sync(
        pages_one_ready(5),
        Some(skip_of(5, "2026-11-19T10:00:00Z")),
        &Default::default(),
    )
    .await;
    let second = stall_sync(
        pages_one_ready(5),
        Some(skip_of(5, "2026-11-19T10:01:00Z")),
        &first.stalls,
    )
    .await;
    assert!(second.ranked.is_empty());
    let unread = stall_sync(pages_one_ready(5), None, &second.stalls).await;
    assert_eq!(unread.ranked, vec![5]);
    assert!(unread.decisions_unread.is_some());
    assert_eq!(unread.stalls, Default::default());
}

/// A `tehas:running` that no cycle of the factory's status holds is a
/// label a finished cycle left: the issue reads by its other labels, and a
/// re-applied `tehas:ready` starts it (#1094).
#[tokio::test]
async fn a_running_label_no_cycle_holds_does_not_keep_an_issue_out() {
    let mut pages = pages_one_ready(5);
    for page in &mut pages {
        for node in page["data"]["repository"]["issues"]["nodes"]
            .as_array_mut()
            .unwrap()
        {
            if node["number"] == 5 {
                node["labels"] =
                    json!({"nodes": [{"name": "tehas:ready"}, {"name": "tehas:running"}]});
                node["timelineItems"] = running_added("2026-11-19T00:38:45Z");
            }
        }
    }
    let r = stall_sync(pages, None, &Default::default()).await;
    assert_eq!(r.view.state(5), Some(&State::CanStart));
    assert_eq!(r.ranked, vec![5]);
}

/// The timeline of an issue that had `tehas:running` put on at `at`.
fn running_added(at: &str) -> Value {
    json!({"nodes": [{
        "__typename": "LabeledEvent", "createdAt": at,
        "actor": {"login": "acme[bot]"}, "label": {"name": "tehas:running"},
    }]})
}

/// A `factory_status` answer as the factory's client reads it.
fn answer(v: Value) -> factory_api::mcp::StatusAnswer {
    serde_json::from_value(v).unwrap()
}

#[test]
fn the_running_label_is_read_against_the_live_cycles() {
    let labelled = |timeline: Value| {
        unlinked(&json!({
            "number": 5,
            "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:running"}]},
            "timelineItems": timeline,
        }))
    };
    let st = |i: &Value, live: Option<&github::Live>| {
        github::state_live(i, REPO, &none(), &set(&[5]), &markers(), live)
    };
    let live = |issues: &[u64]| {
        github::Live::of(&answer(json!({
            "stale": false, "time": "2026-11-19T12:00:00Z",
            "cycles": issues.iter().map(|n| json!({"issue": n})).collect::<Vec<_>>(),
        })))
        .unwrap()
    };
    let old = labelled(running_added("2026-11-19T11:00:00Z"));
    assert_eq!(
        st(&old, None),
        State::Running,
        "an unread status keeps the label"
    );
    assert_eq!(st(&old, Some(&live(&[5]))), State::Running);
    assert_eq!(st(&old, Some(&live(&[6]))), State::CanStart);
    assert_eq!(state(&old, &none(), &set(&[5]), &markers()), State::Running);
    // A cycle that started after the status was written is in no list yet.
    for at in ["2026-11-19T12:00:30Z", "2026-11-19T11:59:00Z"] {
        let new = labelled(running_added(at));
        assert_eq!(st(&new, Some(&live(&[6]))), State::Running, "{at}");
    }
    // A label whose adding is not among the events read is a cycle's.
    let unknown = labelled(json!({"nodes": []}));
    assert_eq!(st(&unknown, Some(&live(&[6]))), State::Running);
    // A status whose time does not read cannot place a new label.
    assert_eq!(
        github::Live::of(&answer(json!({"stale": false, "cycles": []}))),
        None
    );
}

#[tokio::test]
async fn a_start_order_factory_gets_the_whole_ranking_and_no_label() {
    let orders = FakeOrders::default();
    let (report, writes) = order_sync(pages(), status_running_one(), &orders, None).await;
    let report = report.unwrap();
    // The whole ranking goes, with --only, in one call: #5 too, though one
    // lane is free.
    assert_eq!(orders.asked(), vec!["set 2,5 --only".to_owned()]);
    assert_eq!(report.ranked, vec![2, 5]);
    assert!(writes.is_empty(), "{writes:?}");
    let shown = report.order;
    assert_eq!(shown.order.issues, vec![2, 5]);
    assert_eq!(shown.order.only, Some(true));
    assert_eq!(report.next, vec![2]);
}

#[tokio::test]
async fn a_held_issue_is_left_out_of_the_order() {
    // #6 runs and changes `lib/`; #5 is pinned first and changes a file
    // under it. With --only the factory does not start #5.
    let orders = FakeOrders::default();
    let pages = pages_with_bodies(&[
        (6, "Rework `lib/`."),
        (5, "Fix it. [paths: `lib/a.sh`]"),
        (2, "Change `src/main.rs`."),
    ]);
    let (report, writes) = order_sync(pages, status_running_one(), &orders, None).await;
    let report = report.unwrap();
    assert!(!report.ranked.contains(&5), "{:?}", report.ranked);
    assert_eq!(report.held[&5].with, 6);
    assert!(writes.is_empty(), "{writes:?}");
    let asked = orders.asked();
    assert_eq!(asked.len(), 1);
    assert!(
        asked[0].ends_with(" --only") && !asked[0].contains('5'),
        "{asked:?}"
    );
}

#[tokio::test]
async fn with_issues_held_the_order_is_empty_and_never_cleared() {
    // #2 and #5 could start, and both meet running #6: the order is empty,
    // so --only keeps them waiting. The sync never clears the order.
    let orders = FakeOrders::default();
    let pages = pages_with_bodies(&[
        (6, "Rework `src/`."),
        (2, "Change `src/main.rs`."),
        (5, "Change `src/lib.rs`."),
    ]);
    let mut status = status_running_one();
    status["queue"]["building"] = json!(1);
    let order = Order {
        priority: vec![],
        epics: vec![],
        loose: vec![2],
    };
    let gh_fake = fake_github::start(fake_github::Script {
        pages,
        ..Default::default()
    });
    let mcp_fake =
        fake_mcp::start(fake_mcp::Script::default().tool(FactoryTool::Status.name(), status));
    let mcp = mcp::Client::new(&mcp_fake.url, fake_mcp::KEY.into()).unwrap();
    let rules = github::Rules {
        lanes: 1,
        reserved: &none(),
        markers: &markers(),
        managed: None,
        orders: &orders,
        refreshes: &BTreeSet::new(),
        milestones: settings::Milestones::Industry,
        stalls: &Default::default(),
    };
    let report = github::sync(&gh(&gh_fake), &mcp, REPO, &order, &rules)
        .await
        .unwrap();
    assert!(report.ranked.is_empty(), "{:?}", report.ranked);
    let asked = orders.asked();
    assert_eq!(asked, vec!["set  --only".to_owned()]);
    let shown = report.order;
    assert!(shown.order.issues.is_empty());
    assert_eq!(shown.order.only, Some(true));
}

#[tokio::test]
async fn with_nothing_to_say_the_order_is_cleared() {
    // Nothing ranks and nothing is held: the queue has no opinion. The empty
    // list with --only would hold whatever the factory counts as ready by its
    // own labels, and tehas does not reach its epic rule for an issue the
    // order holds, so a readied epic would never be handed to the millwright.
    let orders = FakeOrders::default();
    let (report, writes) =
        order_sync(pages_unlabelled(), status_running_one(), &orders, None).await;
    let report = report.unwrap();
    assert!(report.ranked.is_empty(), "{:?}", report.ranked);
    assert!(report.held.is_empty(), "{:?}", report.held);
    assert_eq!(orders.asked(), vec!["clear".to_owned()]);
    assert_eq!(report.order.order.state, factory_api::OrderState::None);
    assert!(writes.is_empty(), "{writes:?}");
}

#[tokio::test]
async fn a_readied_epic_clears_the_order_it_holds_itself() {
    // The shape of the deadlock: #4 is an epic, readied by a person, and none
    // of its parts can start. An epic is never in the ranking, so the order
    // named no issue, and tehas does not reach its epic rule for an issue the
    // order holds, so no part was ever fed.
    let mut pages = pages_unlabelled();
    for page in &mut pages {
        for node in page["data"]["repository"]["issues"]["nodes"]
            .as_array_mut()
            .unwrap()
        {
            if node["number"] == 4 {
                node["labels"] = json!({"nodes": [{"name": "epic"}, {"name": "tehas:ready"}]});
            }
        }
    }
    let orders = FakeOrders::default();
    let (report, _) = order_sync(pages, status_running_one(), &orders, None).await;
    let report = report.unwrap();
    assert!(report.ranked.is_empty(), "{:?}", report.ranked);
    assert!(report.held.is_empty(), "{:?}", report.held);
    assert_eq!(orders.asked(), vec!["clear".to_owned()]);
    assert_eq!(report.order.order.state, factory_api::OrderState::None);
}

#[tokio::test]
async fn a_reserved_issue_tehas_would_start_keeps_the_empty_order() {
    // Industry keeps a reserved number out of its queue and tehas has no rule
    // for it, so the order naming no issue is the only thing holding such an
    // issue back: clearing would let the factory start work its owner kept.
    let mut reserved = none();
    reserved.insert(2);
    let orders = FakeOrders::default();
    let (report, writes) = order_reserved(
        pages_one_ready(2),
        status_running_one(),
        &orders,
        None,
        &reserved,
    )
    .await;
    let report = report.unwrap();
    assert!(report.ranked.is_empty(), "{:?}", report.ranked);
    assert_eq!(orders.asked(), vec!["set  --only".to_owned()]);
    assert_eq!(report.order.order.only, Some(true));
    assert!(writes.is_empty(), "{writes:?}");
}

#[tokio::test]
async fn a_clear_that_leaves_an_order_fails_the_sync() {
    // Fail closed: the sync says so and writes nothing, so a factory is never
    // told its order is gone while it still holds one.
    let orders = FakeOrders {
        clear_state: Some("ok"),
        ..Default::default()
    };
    let (report, writes) =
        order_sync(pages_unlabelled(), status_running_one(), &orders, None).await;
    let err = report.unwrap_err();
    assert!(err.contains("after a clear"), "{err}");
    assert_eq!(orders.asked(), vec!["clear".to_owned()]);
    assert!(writes.is_empty(), "{writes:?}");
}

#[test]
fn the_order_is_the_ranking_cut_to_what_tehas_takes() {
    assert!(github::order_issues(&queue::Picked::default()).is_empty());
    let picked = queue::Picked {
        ranked: (1..=250).collect(),
        ..Default::default()
    };
    let issues = github::order_issues(&picked);
    assert_eq!(issues.len(), factory_api::ORDER_MAX);
    assert_eq!(issues[..3], [1, 2, 3]);
}

#[tokio::test]
async fn an_order_the_factory_refuses_fails_the_sync() {
    let orders = FakeOrders {
        refuse: Some("the gate's factory order acme-web exited 77".into()),
        ..Default::default()
    };
    let (report, writes) = order_sync(pages(), status_running_one(), &orders, None).await;
    let err = report.unwrap_err();
    assert!(err.contains("start order could not be set"), "{err}");
    assert!(writes.is_empty(), "{writes:?}");
}

/// One read of the features says both what the queue hands the factory and
/// whether it takes an answer press: by `tehas answer`, with its choices
/// from `tehas question`, where it lists both `answer` and `question`.
#[tokio::test]
async fn the_answer_backend_follows_the_factorys_features() {
    use std::sync::Arc;
    use workshop_sync::watch::{Features, Ordering};
    let two = Ordering::new(Arc::new(FakeOrders {
        features: vec!["status", "limit", "start-order", "answer", "question"],
        ..Default::default()
    }));
    let got = two.features().await.unwrap();
    assert_eq!(
        got,
        Features {
            start_order: true,
            answer: true
        }
    );
    let one = Ordering::new(Arc::new(FakeOrders {
        features: vec!["status", "limit", "start-order"],
        ..Default::default()
    }));
    let got = one.features().await.unwrap();
    assert!(got.start_order && !got.answer);
    // `answer` alone is not tehas 2.0: it tells no choice's word.
    let half = Ordering::new(Arc::new(FakeOrders {
        features: vec!["status", "limit", "start-order", "answer"],
        ..Default::default()
    }));
    assert!(!half.features().await.unwrap().answer);
    let old = Ordering::new(Arc::new(FakeOrders {
        features: vec!["status", "limit"],
        ..Default::default()
    }));
    assert!(!old.features().await.unwrap().start_order);
}

#[tokio::test]
async fn a_linked_block_keeps_an_issue_out_of_the_start_order() {
    // As sync_reads_the_links_and_starts_no_linked_issue, on a factory with
    // start-order: #2 is blocked by the open #5, so the ranking sent with
    // --only leaves it out and the factory does not start it.
    let mut pages = pages();
    for page in &mut pages {
        for node in page["data"]["repository"]["issues"]["nodes"]
            .as_array_mut()
            .unwrap()
        {
            if node["number"] == 2 {
                node["blockedBy"] = json!({"totalCount": 1, "nodes": [link(5, "OPEN", REPO)]});
            }
        }
    }
    let orders = FakeOrders::default();
    let (report, writes) = order_sync(pages, status_running_one(), &orders, None).await;
    let report = report.unwrap();
    assert_eq!(report.view.state(2), Some(&State::Waits(vec![5])));
    assert!(!report.ranked.contains(&2), "{:?}", report.ranked);
    assert_eq!(orders.asked(), vec!["set 5 --only".to_owned()]);
    assert!(writes.is_empty(), "{writes:?}");
}

#[test]
fn closing_pull_requests_take_their_labels_by_id() {
    let mut issues = vec![
        json!({"number": 5, "closedByPullRequestsReferences": {"nodes": [
            {"id": "PR_a", "number": 105, "headRefName": "feature/issue-5-a"},
            {"id": "PR_b", "number": 106, "headRefName": "feature/issue-5-b"}]}}),
        json!({"number": 6, "closedByPullRequestsReferences": {"nodes": []}}),
        json!({"number": 7}),
    ];
    assert_eq!(
        github::closing_pulls(&issues),
        BTreeSet::from(["PR_a".to_owned(), "PR_b".to_owned()])
    );
    let read = vec![
        json!({"id": "PR_a", "labels": {"nodes": [{"name": "needs-human-attention"}]}}),
        Value::Null,
        json!({"labels": {"nodes": [{"name": "lost"}]}}),
    ];
    let labels = github::labels_by_id(&read);
    assert_eq!(labels.len(), 1);
    github::put_pull_labels(&mut issues, &labels);
    let pulls = &issues[0]["closedByPullRequestsReferences"]["nodes"];
    assert_eq!(
        pulls[0]["labels"],
        json!({"nodes": [{"name": "needs-human-attention"}]})
    );
    // One not read has none: in review, and not stuck.
    assert_eq!(pulls[1]["labels"], json!({"nodes": []}));
    assert_eq!(issues[2], json!({"number": 7}));
}

#[tokio::test]
async fn the_issues_read_asks_the_pull_requests_labels_apart_and_reads_the_same() {
    let needs = "needs-human-attention";
    let issue = in_review(5, &[needs], "feature/issue-5-a-word", &[needs]);
    let page = json!({"data": {"repository": {"issues": {
        "pageInfo": {"hasNextPage": false, "endCursor": null},
        "nodes": [issue]}}}});
    let gh_fake = fake_github::start(fake_github::Script {
        pages: vec![page],
        ..Default::default()
    });
    let issues = gh(&gh_fake).issues(REPO).await.unwrap();
    let query = gh_fake.graphql()[0]["query"].as_str().unwrap().to_owned();
    assert!(
        query.contains("closedByPullRequestsReferences(first: 5, includeClosedPrs: false) { nodes { id number headRefName } }"),
        "{query}"
    );
    assert_eq!(gh_fake.pull_labels().len(), 1);
    assert_eq!(
        state(&issues[0], &none(), &none(), &markers()),
        State::Stuck(105)
    );
    // No closing pull request: nothing more is read.
    let gh_fake = fake_github::start(fake_github::Script {
        pages: ticket_pages(),
        ..Default::default()
    });
    gh(&gh_fake).issues(REPO).await.unwrap();
    assert!(gh_fake.pull_labels().is_empty());
}

/// One page of `n` issues, each stopped with a pull request that needs a
/// person: each reads as stuck only when its pull request's labels are read.
fn stuck_page(n: u64) -> Value {
    let needs = "needs-human-attention";
    let nodes: Vec<Value> = (1..=n)
        .map(|i| in_review(i, &[needs], &format!("feature/issue-{i}-a-word"), &[needs]))
        .collect();
    json!({"data": {"repository": {"issues": {
        "pageInfo": {"hasNextPage": false, "endCursor": null},
        "nodes": nodes}}}})
}

fn all_stuck(issues: &[Value]) -> bool {
    issues.iter().all(|i| {
        let n = i["number"].as_u64().unwrap();
        state(i, &none(), &none(), &markers()) == State::Stuck(n + 100)
    })
}

#[test]
fn the_nested_read_asks_for_the_labels_the_cheap_one_leaves_out() {
    let q = github::nested_issues_query();
    assert!(
        q.contains("{ id number headRefName labels(first: 50) { nodes { name } } }"),
        "{q}"
    );
    let body = br#"{"data":{"nodes":[{"id":"PR_1","labels":{"nodes":[]}},null]},"errors":[{"type":"NOT_FOUND"}]}"#;
    assert_eq!(github::answered_nodes(body).unwrap().len(), 2);
    assert_eq!(
        github::answered_nodes(br#"{"errors":[{"message":"x"}]}"#),
        None
    );
}

#[tokio::test]
async fn too_many_open_pull_requests_read_the_labels_nested_for_that_sync() {
    let gh_fake = fake_github::start(fake_github::Script {
        pages: vec![stuck_page(3)],
        open_pulls_endless: true,
        ..Default::default()
    });
    let issues = gh(&gh_fake).issues(REPO).await.unwrap();
    assert_eq!(gh_fake.pull_labels().len(), 10);
    let asked = gh_fake.graphql();
    assert_eq!(asked.len(), 2);
    assert!(
        asked[1]["query"]
            .as_str()
            .unwrap()
            .contains("headRefName labels(first: 50)")
    );
    assert!(all_stuck(&issues));
}

#[tokio::test]
async fn closing_pull_requests_not_open_are_read_by_id_a_hundred_at_a_time() {
    let gh_fake = fake_github::start(fake_github::Script {
        pages: vec![stuck_page(150)],
        open_pulls_none: true,
        ..Default::default()
    });
    let issues = gh(&gh_fake).issues(REPO).await.unwrap();
    assert_eq!(gh_fake.node_ids(), vec![100, 50]);
    assert_eq!(gh_fake.graphql().len(), 1, "no nested read");
    assert_eq!(issues.len(), 150);
    assert!(all_stuck(&issues));
}

#[tokio::test]
async fn an_id_github_does_not_resolve_reads_the_labels_nested() {
    let gh_fake = fake_github::start(fake_github::Script {
        pages: vec![stuck_page(3)],
        open_pulls_none: true,
        unresolvable: vec!["PR_102".to_owned()],
        ..Default::default()
    });
    let issues = gh(&gh_fake).issues(REPO).await.unwrap();
    assert_eq!(gh_fake.node_ids(), vec![3]);
    assert_eq!(gh_fake.graphql().len(), 2, "the nested read");
    assert!(all_stuck(&issues));
}

#[tokio::test]
async fn a_milestone_s_issues_are_read_as_the_app_with_their_state_and_pulls() {
    use workshop_sync::milestones::{InRelease, Sort};
    use workshop_sync::ports::Forge;
    let fake = fake_github::start(fake_github::Script {
        members: vec![
            json!({"number": 50, "title": "Login", "state": "CLOSED", "stateReason": "COMPLETED",
                "issueType": {"name": "Feature"}, "labels": {"nodes": []},
                "closedByPullRequestsReferences": {"nodes": []}}),
            json!({"number": 51, "title": "fix: crash", "state": "CLOSED", "stateReason": "COMPLETED",
                "issueType": null, "labels": {"nodes": []},
                "closedByPullRequestsReferences": {"nodes": [{"number": 77}]}}),
            json!({"number": 52, "title": "Later", "state": "CLOSED", "stateReason": "NOT_PLANNED",
                "issueType": null, "labels": {"nodes": []},
                "closedByPullRequestsReferences": {"nodes": []}}),
            json!({"number": 53, "title": "Open", "state": "OPEN", "stateReason": null,
                "issueType": null, "labels": {"nodes": [{"name": "tehas:ready"}]},
                "closedByPullRequestsReferences": {"nodes": []}}),
        ],
        ..fake_github::Script::default()
    });
    let got = gh(&fake).members("acme/acme-web", 7).await.unwrap();
    let pick = |n: u64| got.iter().find(|i| i.issue == n).unwrap().clone();
    assert_eq!(
        pick(50),
        InRelease {
            issue: 50,
            title: "Login".into(),
            kind: Sort::Feature,
            open: false,
            completed: true,
            held: false,
            open_pull: None,
        }
    );
    assert_eq!(pick(51).open_pull, Some(77));
    assert_eq!(pick(51).kind, Sort::Bug);
    assert!(!pick(52).completed);
    assert!(pick(53).open && !pick(53).completed);
    let r = fake.release();
    let (what, who, body) = &r[0];
    assert_eq!((what.as_str(), who.as_str()), ("POST /graphql", "app"));
    assert_eq!(body["variables"]["milestone"], "7");
}

#[tokio::test]
async fn an_issue_of_no_state_stops_the_read() {
    use workshop_sync::ports::Forge;
    let fake = fake_github::start(fake_github::Script {
        members: vec![json!({"number": 50, "title": "Login"})],
        ..fake_github::Script::default()
    });
    let e = gh(&fake).members("acme/acme-web", 7).await.unwrap_err();
    assert!(e.contains("#50 no state"), "{e}");
}

#[tokio::test]
async fn a_bump_is_closed_as_the_app() {
    use workshop_sync::ports::Forge;
    let fake = fake_github::start(fake_github::Script::default());
    gh(&fake).close_pull("acme/acme-web", 100).await.unwrap();
    let r = fake.release();
    assert_eq!(r[0].0, "PATCH /repos/acme/acme-web/pulls/100");
    assert_eq!(r[0].1, "app");
    assert_eq!(r[0].2, json!({"state": "closed"}));
}

/// A close as the person, as the tickets port applies it: the note first,
/// the line's labels off, then the close with its reason. A duplicate names
/// the ticket it duplicates; the adapter closes it as not planned where
/// GitHub does not take the reason (its own tests hold that).
#[test]
fn a_close_is_a_note_then_its_labels_then_its_reason() {
    use queue::ticket::{Closing, Reason, close};
    use tehas_ports::{CloseReason, TicketKey};
    let c = Closing {
        number: 432,
        open: true,
        underway: false,
        open_parts: 0,
        pull: None,
        of_found: true,
    };
    for (reason, of, want) in [
        (Reason::Completed, None, CloseReason::Done),
        (Reason::NotPlanned, None, CloseReason::NotPlanned),
        (
            Reason::Duplicate,
            Some(431),
            CloseReason::Duplicate(TicketKey::Number(431.try_into().unwrap())),
        ),
    ] {
        let step = close(&Ticket::Queued, &c, reason, of, None, "janit")
            .unwrap()
            .step;
        let port = workshop_sync::ticket_chat::port_step(&step, of).unwrap();
        assert_eq!(port.note.as_deref(), Some(step.comment.as_str()));
        assert_eq!(port.unmark.len(), queue::ticket::CLOSE_REMOVES.len());
        assert_eq!(port.close, Some(want));
    }
    // A duplicate that names no ticket is no step.
    let step = close(
        &Ticket::Queued,
        &c,
        Reason::Duplicate,
        Some(431),
        None,
        "janit",
    )
    .unwrap()
    .step;
    assert_eq!(workshop_sync::ticket_chat::port_step(&step, None), None);
}

// --- GitHub's web flow, the sign-in's SignIn ---------------------------------

/// GitHub's web flow as a test's App has it.
fn web_flow() -> workshop_sync::ports::GitHubSignIn {
    workshop_sync::ports::GitHubSignIn {
        web: "https://github.com/".into(),
        client_id: "Iv1.abc".into(),
        client_secret: "never-shown".into(),
        gh: std::sync::Arc::new(Gh::new(github_client::app::App {
            id: 1,
            pem: String::new(),
        })),
    }
}

#[test]
fn the_authorize_url_sends_people_back_to_the_site_they_came_from() {
    use workshop_auth::SignIn;
    let u = web_flow().authorize_url("http://chat.tehas", "s123");
    assert!(
        u.starts_with("https://github.com/login/oauth/authorize?client_id=Iv1.abc&"),
        "{u}"
    );
    assert!(
        u.contains("redirect_uri=http%3A%2F%2Fchat.tehas%2Fauth%2Fcallback"),
        "{u}"
    );
    assert!(u.contains("state=s123"));
    assert!(!u.contains("never-shown"), "the secret is in the URL");
}

#[test]
fn the_web_flow_s_debug_holds_no_secret() {
    assert!(!format!("{:?}", web_flow()).contains("never-shown"));
}

#[test]
fn an_issue_in_a_plugins_phase_is_in_the_queue_by_its_labels_name() {
    let phase = State::Phase("tehas:p-audit-review".into());
    for labels in [
        json!([{"name": "tehas:p-audit-review"}]),
        json!([{"name": "tehas:ready"}, {"name": "tehas:p-audit-review"}]),
    ] {
        let i = json!({"number": 5, "labels": {"nodes": labels}});
        assert_eq!(state(&i, &none(), &set(&[5]), &markers()), phase, "{i}");
    }
    let running = json!({"number": 5, "labels": {"nodes": [
        {"name": "tehas:running"}, {"name": "tehas:p-audit-review"},
    ]}});
    assert_eq!(
        state(&running, &none(), &set(&[5]), &markers()),
        State::Running
    );
}

/// The ticket page and the queue read a plugin's phase in one order
/// (`queue::ticket::phase_of`): each case's full state on both, and the
/// phase's name where it is one.
#[test]
fn the_queue_and_the_ticket_agree_on_a_plugins_phase() {
    use queue::ticket::Ticket;
    let phase = "tehas:p-audit-review";
    let named = || Ticket::Phase(phase.into());
    let queued = || State::Phase(phase.into());
    let cases: Vec<(Vec<&str>, bool, Ticket, State)> = vec![
        (vec![phase], false, named(), queued()),
        (vec![phase, "tehas:ready"], false, named(), queued()),
        // What only the queue sees does not start a phase.
        (vec![phase], true, named(), queued()),
        (
            vec![phase, "tehas:improvement", "cross-project"],
            false,
            named(),
            queued(),
        ),
        // tehas's own flow says more.
        (
            vec![phase, "tehas:planning"],
            false,
            Ticket::Planning,
            State::Planning,
        ),
        (
            vec![phase, "needs-human-attention"],
            false,
            Ticket::NeedsPerson,
            State::NeedsApproval,
        ),
        (
            vec![phase, "tehas:question"],
            false,
            Ticket::Question,
            State::NeedsApproval,
        ),
        (
            vec![phase, "tehas:awaiting-merge"],
            true,
            Ticket::InReview,
            State::InReview,
        ),
    ];
    for (labels, pull, page, queue) in cases {
        let nodes: Vec<Value> = labels.iter().map(|l| json!({"name": l})).collect();
        let mut issue = json!({"number": 5, "labels": {"nodes": nodes}});
        if pull {
            issue["closedByPullRequestsReferences"] = json!({"nodes": [{"number": 9}]});
        }
        let marks = github_client::legacy::marks(labels.iter().copied());
        assert_eq!(
            queue::ticket::read(&marks, &[], false, None),
            page,
            "{labels:?} {pull}"
        );
        assert_eq!(
            state(&issue, &none(), &set(&[5]), &markers()),
            queue,
            "{labels:?} {pull}"
        );
    }
}

/// Every label a press or a close writes is a mark the adapter knows, so no
/// press of the page is refused as one the workshop cannot write.
#[test]
fn every_label_a_press_writes_is_a_mark() {
    use queue::ticket::{Action, Closing, Hold, Reason, act, close};
    let hold = Hold {
        by: "janit".into(),
        reason: "later".into(),
        waited_on: vec![4],
    };
    let states = [
        Ticket::Queued,
        Ticket::Running,
        Ticket::Planning,
        Ticket::Refreshing,
        Ticket::Held(hold),
        Ticket::Waits(vec![4]),
        Ticket::Blocked,
        Ticket::Question,
        Ticket::NeedsPerson,
        Ticket::InReview,
        Ticket::NotReady,
        Ticket::Done,
    ];
    let actions = [
        Action::Start,
        Action::Hold {
            reason: "later".into(),
        },
        Action::Release,
        Action::Top,
        Action::Retry,
        Action::Plan,
        Action::Refine,
        Action::Reply {
            text: "words".into(),
        },
        Action::Log {
            text: "words".into(),
        },
    ];
    let mut checked = 0;
    for now in &states {
        for a in &actions {
            if let Ok(step) = act(now, a, "janit") {
                assert!(
                    workshop_sync::ticket_chat::port_step(&step, None).is_some(),
                    "{now:?} {a:?}: {step:?}"
                );
                checked += 1;
            }
        }
        for reason in Reason::ALL {
            let c = Closing {
                number: 9,
                open: true,
                underway: false,
                open_parts: 0,
                pull: None,
                of_found: true,
            };
            let of = (reason == Reason::Duplicate).then_some(8);
            if let Ok(closed) = close(now, &c, reason, of, None, "janit") {
                assert!(
                    workshop_sync::ticket_chat::port_step(&closed.step, of).is_some(),
                    "{now:?} {reason:?}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 20, "{checked}");
}
