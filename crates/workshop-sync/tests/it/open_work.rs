use mcp::FactoryTool;
use std::collections::BTreeSet;

use queue::ticket::Ticket;
use queue::{Order, Pin, State, Unnamed};
use serde_json::{Value, json};
use workshop_sync::open_work;

use crate::reads::Host;
use crate::support::{self, item, items};
use testing::fake_mcp;

const REPO: &str = "acme/acme-web";

fn pages() -> Vec<Value> {
    serde_json::from_str(include_str!("../fixtures/issues-pages.json")).unwrap()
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

/// `open_work::state` of the factory `REPO`, on an issue without links unless
/// it names them.
fn state(
    issue: &Value,
    reserved: &BTreeSet<u64>,
    open: &BTreeSet<u64>,
    markers: &BTreeSet<String>,
) -> State {
    open_work::state(&item(&unlinked(issue)), REPO, reserved, open, markers)
}

/// `open_work::view` of the factory `REPO`, as [`state`] reads each issue.
fn view(issues: &[Value], reserved: &BTreeSet<u64>, markers: &BTreeSet<String>) -> queue::View {
    // A pull request is no ticket: the board lists tickets alone.
    let issues: Vec<Value> = issues
        .iter()
        .filter(|i| i["__typename"] != "PullRequest")
        .map(unlinked)
        .collect();
    open_work::view(&items(&issues), REPO, reserved, markers)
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
    assert_eq!(open_work::parts(&item(&epic)), vec![3, 2]);
}

#[test]
fn parts_fall_back_to_marker() {
    let epic = json!({
        "body": "- #40\n- #41",
        "subIssues": {"nodes": []},
        "comments": {"nodes": [
            {"author": {"login": "x"}, "body": "Was held.",
             "markers": [{"blocked": [30]}]},
            {"author": {"login": "x"}, "body": "no marker here"},
            {"author": {"login": "y"}, "body": "Now:",
             "markers": [{"blocked": [32, 31, 32]}]},
        ]},
    });
    assert_eq!(open_work::parts(&item(&epic)), vec![32, 31]);
}

#[test]
fn parts_fall_back_to_list() {
    assert_eq!(open_work::parts(&item(&issue(4))), vec![6, 7]);
    let epic = json!({
        "body": "Intro #1\n* #12 and #11\n  1. #13\n2. #12 again\n-#14 not a list item",
        "subIssues": {"nodes": []},
        "comments": {"nodes": []},
    });
    assert_eq!(open_work::parts(&item(&epic)), vec![12, 11, 13]);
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
    let paths = open_work::issue_paths(&items(&issues));
    let rank = |asked: &[u64]| {
        let mut v = view(&issues, &none(), &markers());
        open_work::refreshes_asked(&mut v, &items(&issues), &asked.iter().copied().collect());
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
        open_work::overlap_says(held),
        "it changes src/q.rs too, and a refresh of #104, the pull request of #4, is asked or running"
    );
    // Another pull request's ask holds nothing here.
    assert_eq!(rank(&[999]).ranked, vec![5, 6]);
}

/// Two issues of tehas 2.4 whose spec blocks name the same file do not start together.
#[test]
fn issues_whose_spec_blocks_meet_do_not_start_together() {
    let ready = |n: u64, path: &str| {
        let body = format!("```pi-spec v1\n{{\"scope\": {{\"paths\": [\"{path}\"]}}}}\n```\n");
        json!({"number": n, "labels": {"nodes": [{"name": "tehas:ready"}]}, "comments": {"nodes": []}, "body": body})
    };
    let issues = [
        ready(4, "src/q.rs"),
        ready(5, "src/"),
        ready(6, "docs/x.md"),
    ];
    let order = Order {
        priority: vec![],
        epics: vec![],
        loose: vec![4, 5, 6],
    };
    let paths = open_work::issue_paths(&items(&issues));
    let v = view(&issues, &none(), &markers());
    let got = queue::rank(&order, &v, 3, &paths, &Default::default());
    assert_eq!(got.ranked, vec![4, 6]);
    assert_eq!(got.held[&5].with, 4);
}

#[test]
fn a_stopped_cycle_with_a_pull_request_is_stuck() {
    let needs = "needs-human-attention";
    // A lean cycle's branch, and one of before tehas 2.4.
    for head in ["lean/issue-5", "feature/issue-5-a-word"] {
        let i = in_review(5, &[needs], head, &[]);
        assert_eq!(state(&i, &none(), &none(), &markers()), State::Stuck(105));
        // Held or not, the pull request is stuck and is shown so.
        assert_eq!(
            state(&i, &set(&[5]), &none(), &markers()),
            State::Stuck(105)
        );
    }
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
        "lean/issue-6",
        "lean/issue-5-another",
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
            {"author": {"login": "acme-owner"}, "editor": null, "body": "Hold.",
             "markers": [{"blocked": [2]}]},
            {"author": {"login": "stranger"}, "editor": null, "body": "No say.",
             "markers": [{"blocked": [5]}]},
        ]},
        "closedByPullRequestsReferences": {"nodes": []},
    });
    assert_eq!(
        state(&i, &none(), &set(&[2, 5]), &markers()),
        State::Waits(vec![2])
    );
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
    let unreadable_issue = json!({
        "number": 11,
        "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]},
        "comments": {"nodes": [
            {"author": {"login": "acme-owner"}, "editor": null, "body": "Hold.",
             "markers": [{"blocked": [2]}]},
            {"author": {"login": "acme-owner"}, "editor": null, "body": "Still held.",
             "markers": [{"unreadable": "blocked"}]},
        ]},
        "closedByPullRequestsReferences": {"nodes": []},
    });
    let unreadable = state(&unreadable_issue, &none(), &set(&[2]), &markers());
    assert_eq!(unreadable, State::Unreadable);
    assert_ne!(unreadable, no_marker);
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
fn state_blocked_only_with_closed_blockers_can_start() {
    // The dispatcher lists an issue labelled tehas:blocked in no other flow
    // as ready, and starts it once its blockers are closed.
    let i = json!({
        "number": 11,
        "labels": {"nodes": [{"name": "tehas:blocked"}]},
        "comments": {"nodes": [
            {"author": {"login": "acme-owner"}, "editor": null, "body": "Hold.",
             "markers": [{"blocked": [5]}]},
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
                {"author": {"login": "acme-owner"}, "editor": null, "body": "Hold.",
                 "markers": [{"blocked": [5]}]},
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
fn a_counted_comment_marker_wins_over_the_body() {
    let counted = json!([{"author": {"login": "acme-owner"}, "editor": null, "body": "Held.",
        "markers": [{"blocked": [7]}]}]);
    let mut i = blocked_with("Waits on the cart.", counted.clone());
    i["markers"] = json!([{"blocked": [5]}]);
    assert_eq!(
        state(&i, &none(), &set(&[5, 7]), &markers()),
        State::Waits(vec![7])
    );
    // An edited one is Edited, not InBody: the comment is where to look.
    let mut edited = counted;
    edited[0]["editor"] = json!({"login": "stranger"});
    let mut j = blocked_with("Waits on the cart.", edited);
    j["markers"] = json!([{"blocked": [5]}]);
    assert_eq!(
        state(&j, &none(), &set(&[5, 7]), &markers()),
        State::Unnamed(Unnamed::Edited)
    );
}

#[test]
fn newest_marker_edited_by_another_account_holds() {
    // The dispatcher takes the newest marker by an allowed account and holds
    // the issue when someone other than its author edited it.
    let i = blocked_with(
        "",
        json!([
            {"author": {"login": "acme-owner"}, "editor": null, "body": "Hold.",
             "markers": [{"blocked": [2]}]},
            {"author": {"login": "acme-owner"}, "editor": {"login": "acme-millwright"},
             "body": "Moved.", "markers": [{"blocked": [10]}]},
        ]),
    );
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
fn a_marker_holds_whatever_the_case_of_its_authors_login() {
    // GitHub's logins ignore case and GraphQL names an App by its slug, so a
    // marker from `Acme-Millwright` is the settings' `acme-millwright[bot]`,
    // and an edit by the author in another case is still the author's.
    let i = blocked_with(
        "",
        json!([
            {"author": {"login": "Acme-Millwright"},
             "editor": {"login": "acme-millwright"}, "body": "Hold.",
             "markers": [{"blocked": [5]}]},
        ]),
    );
    assert_eq!(
        state(&i, &none(), &set(&[5]), &markers()),
        State::Waits(vec![5])
    );
}

#[test]
fn a_marker_only_in_the_body_says_so() {
    // Today's commonest case: the marker went into the body, which tehas
    // does not read, so it held the issue on nothing anyone could see.
    // Any marker the body carries counts, even one that would not read:
    // either way it has to move into a comment.
    let mut i = blocked_with("Waits on the cart.", json!([]));
    i["markers"] = json!([{"blocked": [5]}]);
    assert_eq!(
        state(&i, &none(), &set(&[5, 6]), &markers()),
        State::Unnamed(Unnamed::InBody)
    );
    let mut i = blocked_with("", json!([]));
    i["markers"] = json!([{"blocked": [5, 6]}]);
    assert_eq!(
        state(&i, &none(), &set(&[5, 6]), &markers()),
        State::Unnamed(Unnamed::InBody)
    );
    let mut i = blocked_with("", json!([]));
    i["markers"] = json!([{"unreadable": "blocked"}]);
    assert_eq!(
        state(&i, &none(), &set(&[5, 6]), &markers()),
        State::Unnamed(Unnamed::InBody)
    );
    // A stranger's comment marker does not count either: still the body.
    let mut j = blocked_with(
        "Waits on the cart.",
        json!([{"author": {"login": "stranger"}, "editor": null, "body": "No say.",
                "markers": [{"blocked": [5]}]}]),
    );
    j["markers"] = json!([{"blocked": [5]}]);
    assert_eq!(
        state(&j, &none(), &set(&[5, 6]), &markers()),
        State::Unnamed(Unnamed::InBody)
    );
    // No marker at all: NoMarker, whose words name the wrapped form.
    let k = blocked_with("Use the blocked marker when you wait.", json!([]));
    assert_eq!(
        state(&k, &none(), &set(&[5, 6]), &markers()),
        State::Unnamed(Unnamed::NoMarker)
    );
}

#[test]
fn a_comment_whose_wrapped_markers_all_fail_is_unreadable_despite_bare_text() {
    // The newest comment carries a bare marker and a wrapped one that does
    // not read: the reading is the plugin's law, what the dispatcher does
    // with the result is here. The comment does not read, and no older
    // marker stands in: of the four reasons, this is Unreadable.
    let i = blocked_with(
        "",
        json!([
            {"author": {"login": "acme-owner"}, "editor": null, "body": "Hold.",
             "markers": [{"blocked": [2]}]},
            {"author": {"login": "acme-owner"}, "editor": null,
             "body": "tehas blocked by seven, and a broken wrap.",
             "markers": [{"bare": [7]}, {"unreadable": "blocked"}]},
        ]),
    );
    assert_eq!(
        state(&i, &none(), &set(&[2, 7]), &markers()),
        State::Unreadable
    );
}

#[test]
fn several_open_blockers_are_still_a_list() {
    let counted = json!([{"author": {"login": "acme-owner"}, "editor": null, "body": "Held.",
        "markers": [{"blocked": [5, 6, 8]}]}]);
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
    let owner = |body: &str, by: &[u64]| {
        json!({"author": {"login": "acme-owner"}, "editor": null, "body": body,
               "markers": [{"blocked": by}]})
    };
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
        ticket(11, &held, "", vec![owner("Hold.", &[1])]),
        // A lone tehas:blocked waits the same way.
        ticket(12, &["tehas:blocked"], "", vec![owner("Hold.", &[1])]),
        // Held with no counted marker: a stranger's, a bare one, one in the
        // body, one edited by another account.
        ticket(
            13,
            &held,
            "",
            vec![
                json!({"author": {"login": "stranger"}, "editor": null, "body": "No say.",
                       "markers": [{"blocked": [1]}]}),
            ],
        ),
        ticket(
            14,
            &held,
            "",
            vec![
                json!({"author": {"login": "acme-owner"}, "editor": null, "body": "A bare one.",
                       "markers": [{"bare": [1]}]}),
            ],
        ),
        ticket(15, &held, "Held in the body.", vec![]),
        ticket(
            16,
            &held,
            "",
            vec![
                json!({"author": {"login": "acme-owner"}, "editor": {"login": "stranger"},
                       "body": "Hold.", "markers": [{"blocked": [1]}]}),
            ],
        ),
        // Held by a marker that does not read.
        ticket(
            17,
            &held,
            "",
            vec![
                json!({"author": {"login": "acme-owner"}, "editor": null, "body": "Hold.",
                       "markers": [{"unreadable": "blocked"}]}),
            ],
        ),
        // An epic whose one part waits on the blocker.
        ticket(30, &["epic"], "- #31", vec![]),
        ticket(31, &held, "", vec![owner("Hold.", &[1])]),
        // Nothing holds it: the marker names only a closed issue.
        ticket(20, &held, "", vec![owner("Done with it.", &[2])]),
        // Held only by a "blocked by" link, with no tehas:blocked at all.
        linked(
            ticket(18, &["tehas:ready"], "", vec![]),
            vec![link(1, "OPEN", REPO)],
        ),
    ];
    // The one marker in a body is a value of the port's type, as the ticket
    // page rig gives it.
    let mut all = all;
    all.iter_mut().find(|t| t["number"] == 15).unwrap()["markers"] = json!([{"blocked": [1]}]);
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

/// A ticket the board could not read whole (more links than it gives, a
/// node that does not read) fails alone (I4 slice 18): it is in no view, and
/// a marker that names it still holds, as on an open ticket. In 1.x the
/// read gave a cut link list and the ticket was held on it.
#[test]
fn a_ticket_that_did_not_read_still_holds_what_names_it() {
    let owner = json!({"author": {"login": "acme-owner"}, "editor": null,
        "body": "Hold.", "markers": [{"blocked": [9]}]});
    let mut waits = ready(11);
    waits["labels"] = json!({"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]});
    waits["comments"] = json!({"nodes": [owner]});
    let read = items(&[waits]);
    let unread = set(&[9]);
    let v = open_work::view_live(&read, REPO, &none(), &markers(), None, &unread);
    assert_eq!(v.state(11), Some(&State::Waits(vec![9])));
    assert_eq!(v.state(9), None, "an unread ticket is in no view");
    // Read with nothing unread, #9 is not open and holds nothing.
    let v = open_work::view_live(&read, REPO, &none(), &markers(), None, &none());
    assert_eq!(v.state(11), Some(&State::CanStart));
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
        let now = workshop_sync::ticket_chat::item_state(&item(&i), true, &waits, true);
        assert_eq!(now, Ticket::Blocked, "{i}");
        let why = workshop_sync::ticket_chat::refused(
            &now,
            &queue::ticket::Action::Start,
            "acme-owner",
            true,
        );
        assert_eq!(why.as_deref(), Some(queue::ticket::BLOCKED_WHY));
        // The history reads it as the page does.
        let reads = open_work::ticket_reads(&[item(&i)], &v);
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
    let events = open_work::label_events(&item(&ticket_issue(7)));
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].label, "tehas:ready");
    assert!(events[0].added);
    assert_eq!(
        events[0].actor.as_ref().map(|a| a.login.as_str()),
        Some("acme-owner")
    );
    assert_eq!(events[0].at, 1_793_865_600, "2026-11-05T08:00:00Z");
    assert!(!events[1].added);
}

#[test]
fn a_hold_comment_is_read_until_ready_comes_after_it() {
    let issue = ticket_issue(7);
    let (hold, posted) = open_work::hold_of(&item(&issue)).unwrap();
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
    assert_eq!(open_work::hold_of(&item(&released)), None);
}

#[test]
fn a_hold_comment_edited_by_someone_else_holds_nothing() {
    let mut issue = ticket_issue(7);
    issue["comments"]["nodes"][0]["editor"] = json!({"login": "someone-else"});
    assert_eq!(open_work::hold_of(&item(&issue)), None);
}

#[test]
fn ticket_reads_give_each_open_issue_its_state() {
    let issues: Vec<Value> = ticket_pages()[0]["data"]["repository"]["issues"]["nodes"]
        .as_array()
        .unwrap()
        .clone();
    let view = view(&issues, &none(), &markers());
    let reads = open_work::ticket_reads(&items(&issues), &view);
    let state = |n: u64| &reads.iter().find(|r| r.issue == n).unwrap().ticket;
    assert_eq!(reads.len(), 4);
    assert_eq!(state(2), &Ticket::Queued);
    assert!(matches!(state(7), Ticket::Held(_)), "{:?}", state(7));
}

async fn ticket_sync(managed: Option<&str>) -> open_work::SyncReport {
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
    let (q, world) = support::queue_of(&support::issues_of_pages(&pages()));
    let mcp_fake = fake_mcp::start(fake_mcp::Script {
        status: Some(500),
        ..Default::default()
    });
    let host = Host::over_mcp("acme-web");
    let factory = host.factory(&mcp_fake.url);
    let got = open_work::sync(
        &q,
        &factory,
        REPO,
        &order_two_first(),
        &open_work::Rules {
            lanes: 2,
            known_running: 0,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
            holds: &Default::default(),
        },
    )
    .await;
    assert!(got.is_err(), "{got:?}");
    assert!(orders.asked().is_empty(), "{:?}", orders.asked());
    assert!(world.wrote().is_empty(), "{:?}", world.wrote());
}

#[tokio::test]
async fn status_of_another_repo_sends_no_order() {
    let orders = FakeOrders::default();
    let (q, world) = support::queue_of(&support::issues_of_pages(&pages()));
    let mut status = status_running_one();
    status["repo"] = json!("acme/elsewhere");
    let mcp_fake =
        fake_mcp::start(fake_mcp::Script::default().tool(FactoryTool::Status.name(), status));
    let host = Host::over_mcp("acme-web");
    let factory = host.factory(&mcp_fake.url);
    let err = open_work::sync(
        &q,
        &factory,
        REPO,
        &order_two_first(),
        &open_work::Rules {
            lanes: 2,
            known_running: 0,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
            holds: &Default::default(),
        },
    )
    .await
    .unwrap_err();
    assert!(err.contains("acme/elsewhere"), "{err}");
    assert!(orders.asked().is_empty(), "{:?}", orders.asked());
    assert!(world.wrote().is_empty());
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
    let (q, _world) = support::queue_of(&support::issues_of_pages(&pages));
    let mcp_fake = fake_mcp::start(
        fake_mcp::Script::default().tool(FactoryTool::Status.name(), status_running_one()),
    );
    let host = Host::over_mcp("acme-web");
    let factory = host.factory(&mcp_fake.url);
    let report = open_work::sync(
        &q,
        &factory,
        REPO,
        &order_two_first(),
        &open_work::Rules {
            lanes: 2,
            known_running: 0,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
            holds: &Default::default(),
        },
    )
    .await
    .unwrap();
    assert_eq!(report.view.state(2), Some(&State::Waits(vec![5])));
    assert!(!report.next.contains(&2), "{:?}", report.next);
    assert!(!report.ranked.contains(&2), "{:?}", report.ranked);
}

// --- Milestones: the bump and the tag (spec 2026-11-05-ticket-state.md) -------

/// `sync` over the usual issues with `status` as the factory's answer, and
/// the writes it made to GitHub.
async fn sync_with(
    status: Value,
) -> (
    Result<open_work::SyncReport, String>,
    Vec<tehas_ports::fake::Wrote>,
) {
    let orders = FakeOrders::default();
    let (q, world) = support::queue_of(&support::issues_of_pages(&pages()));
    let mcp_fake =
        fake_mcp::start(fake_mcp::Script::default().tool(FactoryTool::Status.name(), status));
    let host = Host::over_mcp("acme-web");
    let factory = host.factory(&mcp_fake.url);
    let report = open_work::sync(
        &q,
        &factory,
        REPO,
        &order_two_first(),
        &open_work::Rules {
            lanes: 2,
            known_running: 0,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
            holds: &Default::default(),
        },
    )
    .await;
    (report, world.wrote())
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
    let (q, world) = support::queue_of(&support::issues_of_pages(&pages_with_bodies(&[
        (6, "Rework `lib/`."),
        (5, "Fix it. [paths: `lib/a.sh`, docs/x.md (new)]"),
        (2, "Change `src/main.rs`."),
    ])));
    let mcp_fake = fake_mcp::start(
        fake_mcp::Script::default().tool(FactoryTool::Status.name(), status_running_one()),
    );
    let host = Host::over_mcp("acme-web");
    let factory = host.factory(&mcp_fake.url);
    let order = Order {
        priority: vec![Pin::Issue(5)],
        epics: vec![1, 4],
        loose: vec![2, 5, 8, 10],
    };
    let report = open_work::sync(
        &q,
        &factory,
        REPO,
        &order,
        &open_work::Rules {
            lanes: 2,
            known_running: 0,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
            holds: &Default::default(),
        },
    )
    .await
    .unwrap();
    // Pinned first, #5 is held all the same, and its lane goes to #2.
    assert!(world.wrote().is_empty(), "{:?}", world.wrote());
    assert_eq!(report.next, vec![2]);
    assert!(!report.ranked.contains(&5), "{:?}", report.ranked);
    let held = &report.held[&5];
    assert_eq!((held.with, held.busy), (6, true));
    assert_eq!(held.shared, vec!["lib/a.sh".to_owned()]);
    assert_eq!(
        open_work::overlap_says(held),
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
    let got = open_work::issue_paths(&items(&all));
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
    open_work::refreshes_asked(&mut v, &items(&issues), &set(&[104]));
    let rank = |files: &[(u64, &[&str])]| {
        let files = files
            .iter()
            .map(|(n, f)| (*n, f.iter().map(|s| (*s).to_owned()).collect()))
            .collect();
        let mut paths = open_work::issue_paths(&items(&issues));
        open_work::refresh_paths(&mut paths, &v, &files);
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

/// #824 end to end: a refresh industry asked for, of a pull request whose
/// issue names no paths, keeps out of the order sent an issue that meets
/// the files it changes; when they cannot be read, the issue waits too.
#[tokio::test]
async fn sync_holds_an_issue_that_meets_an_asked_refreshs_files() {
    use std::sync::Arc;
    use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op};
    let mut issues = support::issues_of_pages(&pages_with_bodies(&[(2, "Change `src/main.rs`.")]));
    let mut review = in_review(
        40,
        &["tehas:awaiting-merge"],
        "feature/issue-40-a-word",
        &[],
    );
    review["body"] = json!("Nothing named.");
    // Its pull request is put with the files it changes, below.
    review
        .as_object_mut()
        .unwrap()
        .remove("closedByPullRequestsReferences");
    issues.push(review);
    // The code host lists the changed files; past a fault of that read they
    // count as every path an issue names.
    for unread in [false, true] {
        let orders = FakeOrders::default();
        let (_, world) = support::queue_of(&issues);
        world.clone().change(140, "feature/issue-40-a-word", |c| {
            c.closes(40).file("src/main.rs", 1, 0)
        });
        let mut faulty = Faulty::new(FakeSite::new(&world));
        if unread {
            faulty = faulty.on(Op::CodeHost(CodeHostOp::ChangedFiles), Fault::Unreachable);
        }
        let q = open_work::QueueSite {
            site: Arc::new(faulty),
            me: workshop_sync::open_work::Me::known(),
            holders: Default::default(),
        };
        let mcp_fake = fake_mcp::start(
            fake_mcp::Script::default().tool(FactoryTool::Status.name(), status_running_one()),
        );
        let host = Host::over_mcp("acme-web");
        let factory = host.factory(&mcp_fake.url);
        let order = Order {
            priority: vec![],
            epics: vec![1, 4],
            loose: vec![2, 5, 8, 10, 40],
        };
        let report = open_work::sync(
            &q,
            &factory,
            REPO,
            &order,
            &open_work::Rules {
                lanes: 2,
                known_running: 0,
                reserved: &none(),
                markers: &markers(),
                managed: None,
                orders: &orders,
                refreshes: &set(&[140]),
                milestones: settings::Milestones::Industry,
                stalls: &Default::default(),
                holds: &Default::default(),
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

// --- the App's own account ---

/// A queue whose site does not know the App's account reads it from a
/// `me` that answers `Unknown` with the id and login, as the plugin does of
/// its own account: the id and the login are given to the program, once, the
/// site becomes known, and the line is said once, on the read that got
/// there. The answer is written by hand: no recording of the plugin's own
/// `me` is in this repository.
#[tokio::test]
async fn ask_me_knows_the_site_though_it_cannot_tell_the_kind_of_its_own_account() {
    use std::sync::Arc;
    use tehas_ports::fake::{FACTORY, FACTORY_ID, FakeSite, World};
    use tehas_ports::{AccountKind, Standing};
    let world = World::new().with_account(FACTORY, AccountKind::Unknown, Standing::Write);
    let given = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sites = Arc::clone(&given);
    let q = open_work::QueueSite {
        site: Arc::new(FakeSite::new(&world)),
        me: workshop_sync::open_work::Me::unread(move |id, login| {
            sites.lock().unwrap().push((id, login.to_owned()));
        }),
        holders: Default::default(),
    };
    assert_eq!(
        open_work::ask_me(&q).await,
        Some(
            "the adapter's app's bot account was read: its own account counts as the adapter's app's again".to_owned()
        ),
    );
    assert!(q.me.is_known(), "the site knows the App now");
    assert_eq!(open_work::ask_me(&q).await, None, "nothing is asked twice");
    assert_eq!(
        *given.lock().unwrap(),
        [(FACTORY_ID, FACTORY.to_owned())],
        "the program holds both"
    );
}

/// A `me` that says a person is no read of the App: the site stays
/// unknown, quietly, and the next sync asks again.
#[tokio::test]
async fn ask_me_stays_unknown_on_a_site_that_answers_its_own_account_a_person() {
    use std::sync::Arc;
    use tehas_ports::fake::{FACTORY, FakeSite, World};
    use tehas_ports::{AccountKind, Standing};
    let world = World::new().with_account(FACTORY, AccountKind::Person, Standing::Write);
    let q = open_work::QueueSite {
        site: Arc::new(FakeSite::new(&world)),
        me: workshop_sync::open_work::Me::unread(|id, _| panic!("{id} is a person's")),
        holders: Default::default(),
    };
    assert_eq!(open_work::ask_me(&q).await, None, "a person is not the App");
    assert!(!q.me.is_known(), "the site stays unknown");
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
            // Its marks put on fill their window: an older removal may be
            // cut, so it is not marked (1.x: a timeline not read).
            issue(60, "[Epic] unread", &[], "- #61", Value::Array(vec![json!(
                {"__typename": "LabeledEvent", "createdAt": "2026-11-01T08:00:00Z",
                 "actor": {"login": "acme-owner"}, "label": {"name": "tehas:ready"}}); 101])),
            issue(61, "Unread part", &[], "", json!([])),
        ],
    }}}});
    let (q, world) = support::queue_of(&support::issues_of_pages(&[page]));
    let mcp_fake = fake_mcp::start(
        fake_mcp::Script::default().tool(FactoryTool::Status.name(), status_running_one()),
    );
    let host = Host::over_mcp("acme-web");
    let factory = host.factory(&mcp_fake.url);
    let report = open_work::sync(
        &q,
        &factory,
        REPO,
        &Order {
            priority: vec![Pin::Issue(40)],
            epics: Vec::new(),
            loose: Vec::new(),
        },
        &open_work::Rules {
            lanes: 3,
            known_running: 0,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
            holds: &Default::default(),
        },
    )
    .await
    .unwrap();
    // The mark, as the factory's account (I4 slice 18), where 1.x posted
    // the label by REST: `prepare_one` of that mark first sends nothing
    // while it is right, and the project's whole set is never prepared.
    let wrote: Vec<_> = world.wrote().into_iter().map(|w| w.what).collect();
    assert_eq!(
        wrote,
        vec![tehas_ports::Write::Mark {
            ticket: world.key(40),
            mark: tehas_ports::Mark::Epic,
        }]
    );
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
    assert!(open_work::epic_to_label(&item(&i)));
    assert!(open_work::is_epic(&item(&i)));
    i["state"] = json!("CLOSED");
    assert!(!open_work::epic_to_label(&item(&i)));
    i["state"] = json!("OPEN");
    // A window of marks put on that holds more than the 100 it reads may
    // have cut an older removal of `epic` (I4 slice 18: each kind in a
    // window of its own, `open_work::QUEUE_HISTORY`).
    let other = json!({"__typename": "LabeledEvent", "createdAt": "2026-11-01T08:00:00Z",
        "actor": {"login": "acme-owner"}, "label": {"name": "tehas:ready"}});
    i["timelineItems"]["nodes"] = Value::Array(vec![other.clone(); 101]);
    assert!(open_work::history_cut(&item(&i)));
    assert!(!open_work::epic_to_label(&item(&i)));
    assert!(!open_work::is_epic(&item(&i)));
    // 100 of them fit the window whole.
    i["timelineItems"]["nodes"] = Value::Array(vec![other; 100]);
    assert!(open_work::epic_to_label(&item(&i)));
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
) -> (
    Result<open_work::SyncReport, String>,
    Vec<tehas_ports::fake::Wrote>,
) {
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
) -> (
    Result<open_work::SyncReport, String>,
    Vec<tehas_ports::fake::Wrote>,
) {
    let (q, world) = support::queue_of(&support::issues_of_pages(&pages));
    let mcp_fake =
        fake_mcp::start(fake_mcp::Script::default().tool(FactoryTool::Status.name(), status));
    let host = Host::over_mcp("acme-web");
    let factory = host.factory(&mcp_fake.url);
    let report = open_work::sync(
        &q,
        &factory,
        REPO,
        &order_two_first(),
        &open_work::Rules {
            lanes: 2,
            known_running: 0,
            reserved,
            markers: &markers(),
            managed,
            orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls: &Default::default(),
            holds: &Default::default(),
        },
    )
    .await;
    (report, world.wrote())
}

/// A sync of `pages` with lanes free and no cycle running, whose
/// factory answers `factory_decisions` with `decisions` (none: it does not
/// serve them), after a sync that learnt `stalls`.
async fn stall_sync(
    pages: Vec<Value>,
    decisions: Option<Value>,
    stalls: &queue::Stalls,
) -> open_work::SyncReport {
    stall_sync_of(pages, decisions, stalls, (false, 0, 0)).await
}

/// [`stall_sync`] with a status that says `stale`, after a sync that saw
/// `known` cycles.
async fn stall_sync_of(
    pages: Vec<Value>,
    decisions: Option<Value>,
    stalls: &queue::Stalls,
    (stale, known, listed): (bool, u32, u64),
) -> open_work::SyncReport {
    let orders = FakeOrders::default();
    let (q, _world) = support::queue_of(&support::issues_of_pages(&pages));
    let cycles = (0..listed).map(|n| json!({"issue": 90 + n, "running": true}));
    let status = json!({
        "status": "pass", "stale": stale, "repo": REPO, "paused": false,
        "queue": {"inLine": 1, "building": 0}, "cycles": cycles.collect::<Vec<_>>(),
        "time": "2026-11-19T12:00:00Z",
    });
    let mut script = fake_mcp::Script::default().tool(FactoryTool::Status.name(), status);
    if let Some(d) = decisions {
        script = script.tool(FactoryTool::Decisions.name(), d);
    }
    let mcp_fake = fake_mcp::start(script);
    let host = Host::over_mcp("acme-web");
    let factory = host.factory(&mcp_fake.url);
    open_work::sync(
        &q,
        &factory,
        REPO,
        &order_two_first(),
        &open_work::Rules {
            lanes: 2,
            known_running: known,
            reserved: &none(),
            markers: &markers(),
            managed: None,
            orders: &orders,
            refreshes: &BTreeSet::new(),
            milestones: settings::Milestones::Industry,
            stalls,
            holds: &Default::default(),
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

/// A stale status does not say all that runs: over MCP a factory that could not read its cycles
/// says it so. The last count known stands, no start is shown as next, and no issue is taken for
/// one that is refused while a slot is free.
#[tokio::test]
async fn a_stale_status_shows_no_free_slot() {
    for (stale, known, listed, runs, next) in [
        (true, 2, 0, 2, vec![]),
        (true, 0, 0, 0, vec![]),
        // It lists more than was known: they run.
        (true, 1, 3, 3, vec![]),
        (false, 2, 0, 0, vec![5]),
    ] {
        let pages = pages_one_ready(5);
        let r = stall_sync_of(pages, None, &Default::default(), (stale, known, listed)).await;
        assert_eq!(
            (r.running, r.next),
            (runs, next),
            "{stale} {known} {listed}"
        );
        assert_eq!(r.runs_whole, !stale);
        // The order goes to the factory all the same.
        assert_eq!(r.ranked, vec![5]);
    }
    let skipped = |at: &str| Some(skip_of(5, at));
    let mut stalls = Default::default();
    for at in [
        "2026-11-19T10:00:00Z",
        "2026-11-19T10:01:00Z",
        "2026-11-19T10:02:00Z",
    ] {
        let r = stall_sync_of(pages_one_ready(5), skipped(at), &stalls, (true, 0, 0)).await;
        assert_eq!(r.ranked, vec![5], "{at}: {:?}", r.skipped);
        stalls = r.stalls;
    }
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
    let st = |i: &Value, live: Option<&open_work::Live>| {
        open_work::state_live(&item(i), REPO, &none(), &set(&[5]), &markers(), live)
    };
    let live = |issues: &[u64]| {
        open_work::Live::of(&answer(json!({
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
        open_work::Live::of(&answer(json!({"stale": false, "cycles": []}))),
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
    let (q, _world) = support::queue_of(&support::issues_of_pages(&pages));
    let mcp_fake =
        fake_mcp::start(fake_mcp::Script::default().tool(FactoryTool::Status.name(), status));
    let host = Host::over_mcp("acme-web");
    let factory = host.factory(&mcp_fake.url);
    let rules = open_work::Rules {
        lanes: 1,
        known_running: 0,
        reserved: &none(),
        markers: &markers(),
        managed: None,
        orders: &orders,
        refreshes: &BTreeSet::new(),
        milestones: settings::Milestones::Industry,
        stalls: &Default::default(),
        holds: &Default::default(),
    };
    let report = open_work::sync(&q, &factory, REPO, &order, &rules)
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
    assert!(open_work::order_issues(&queue::Picked::default()).is_empty());
    let picked = queue::Picked {
        ranked: (1..=250).collect(),
        ..Default::default()
    };
    let issues = open_work::order_issues(&picked);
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

/// One read of the features says whether the factory has every one
/// industry needs: the start order the queue hands it, and an answer press
/// by `tehas answer`, with its choices from `tehas question`, among them.
/// One it lacks is named.
#[tokio::test]
async fn the_answer_backend_follows_the_factorys_features() {
    use std::sync::Arc;
    use workshop_sync::{Features, Ordering};
    let two = Ordering::new(Arc::new(FakeOrders {
        features: factory_api::NEEDED.to_vec(),
        ..Default::default()
    }));
    assert_eq!(two.features().await.unwrap(), Features::Manageable);
    for lacks in [
        factory_api::START_ORDER,
        factory_api::ANSWER,
        factory_api::QUESTION,
    ] {
        let without = Ordering::new(Arc::new(FakeOrders {
            features: factory_api::NEEDED
                .into_iter()
                .filter(|f| *f != lacks)
                .collect(),
            ..Default::default()
        }));
        assert_eq!(without.features().await.unwrap(), Features::Lacks(lacks));
    }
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
        let step = close(&Ticket::Queued, &c, reason, of, None, "jules")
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
        "jules",
    )
    .unwrap()
    .step;
    assert_eq!(workshop_sync::ticket_chat::port_step(&step, None), None);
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
        let marks = labels
            .iter()
            .map(|l| queue::ticket::mark_of(l))
            .collect::<Vec<_>>();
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
        by: "jules".into(),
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
            if let Ok(step) = act(now, a, "jules") {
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
            if let Ok(closed) = close(now, &c, reason, of, None, "jules") {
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

impl workshop_sync::Orders for FakeOrders {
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

/// The site of a fake world whose project is `project`: it reads back
/// the remotes `https://fake.test/<project>.git` of its own project alone.
fn site_of(project: &str) -> std::sync::Arc<dyn tehas_ports::Site> {
    let world = tehas_ports::fake::World::new().named(project);
    std::sync::Arc::new(tehas_ports::fake::FakeSite::new(&world))
}

/// The sites of the workshop's rows: a factory's, then the settings'.
fn rows() -> Vec<std::sync::Arc<dyn tehas_ports::Site>> {
    vec![site_of("acme/web"), site_of("acme/industry-settings")]
}

/// The project the first ask of `sites` gives `remote`, or why it is
/// refused or asked again.
async fn origin_asked(
    sites: Vec<std::sync::Arc<dyn tehas_ports::Site>>,
    remote: &str,
) -> Result<String, String> {
    let (say, mut said) = tokio::sync::mpsc::unbounded_channel();
    let every = std::time::Duration::from_secs(3600);
    let say = move |why: &str| say.send(why.to_owned()).unwrap();
    tokio::select! {
        named = open_work::project_of_origin_kept(sites, remote, every, say) => named,
        Some(why) = said.recv() => Err(why),
    }
}

/// The settings clone's origin is read back by the sites, which alone
/// know their hosts' remotes, and the first that names it gives the
/// project: here the second row. The line `git remote get-url` prints,
/// with its end of line, names the project.
#[tokio::test]
async fn the_origin_is_the_project_a_site_reads_back() {
    for remote in [
        "https://fake.test/acme/industry-settings.git",
        "https://fake.test/acme/industry-settings.git\n",
        " https://fake.test/acme/industry-settings.git ",
    ] {
        assert_eq!(
            origin_asked(rows(), remote).await.as_deref(),
            Ok("acme/industry-settings"),
            "{remote:?}"
        );
    }
    assert_eq!(
        origin_asked(rows(), "https://fake.test/acme/web.git")
            .await
            .as_deref(),
        Ok("acme/web")
    );
}

/// A remote no site names a project of is refused, and so is a line that
/// is no git remote, and any remote where no site is there to ask: nothing
/// is read from them. The refusal leaves the remote out, which may carry a
/// credential.
#[tokio::test]
async fn an_origin_no_site_names_a_project_of_is_refused() {
    for remote in [
        "https://fake.test/acme/other.git",
        "https://user:secret-word@elsewhere.test/acme/industry-settings.git",
        "/srv/git/settings.git",
        "",
    ] {
        let why = origin_asked(rows(), remote).await.expect_err(remote);
        assert!(why.contains("origin"), "{remote:?}: {why}");
        assert!(!why.contains("secret-word"), "{why}");
        assert!(!why.contains("GitHub"), "{why}");
    }
    let why = origin_asked(Vec::new(), "https://fake.test/acme/web.git")
        .await
        .expect_err("no site");
    assert!(why.contains("origin"), "{why}");
}

/// A site whose adapter is not up for its first `down` asks: it names no
/// project then, as a site answers when its socket does not connect, and
/// reads every remote back as the site under it does after.
struct Late {
    inner: std::sync::Arc<dyn tehas_ports::Site>,
    down: usize,
    asked: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl tehas_ports::Site for Late {
    fn realms(&self) -> &[tehas_ports::Realm] {
        self.inner.realms()
    }
    fn tickets(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Tickets + Send>> {
        self.inner.tickets(by, caller)
    }
    fn ticket_writes(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::TicketWrites + Send>> {
        self.inner.ticket_writes(by, caller)
    }
    fn blueprints(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Blueprints + Send>> {
        self.inner.blueprints(by, caller)
    }
    fn blueprint_writes(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::BlueprintWrites + Send>> {
        self.inner.blueprint_writes(by, caller)
    }
    fn code_host(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::CodeHost + Send>> {
        self.inner.code_host(by, caller)
    }
    fn code_host_writes(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::CodeHostWrites + Send>> {
        self.inner.code_host_writes(by, caller)
    }
    fn identity(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Identity + Send>> {
        self.inner.identity(by, caller)
    }
    fn board(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Board + Send>> {
        self.inner.board(by, caller)
    }
    fn meter(&self) -> Vec<tehas_ports::MeterRow> {
        self.inner.meter()
    }
    fn mark_name(&self, mark: &tehas_ports::Mark) -> String {
        self.inner.mark_name(mark)
    }
    fn read_names(&self, text: &str) -> tehas_ports::Got<Vec<tehas_ports::Named>> {
        self.inner.read_names(text)
    }
    fn read_page(
        &self,
        page: &tehas_ports::SitePage,
    ) -> tehas_ports::Got<Option<tehas_ports::WebLink>> {
        self.inner.read_page(page)
    }
    fn project_of(&self, remote: &tehas_ports::GitRemote) -> Option<tehas_ports::ProjectName> {
        let asked = self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        (asked >= self.down)
            .then(|| self.inner.project_of(remote))
            .flatten()
    }
    fn until(&self, until: tehas_ports::At) -> std::sync::Arc<dyn tehas_ports::Site> {
        std::sync::Arc::new(Late {
            inner: self.inner.until(until),
            down: self.down,
            asked: std::sync::Arc::clone(&self.asked),
        })
    }
}

/// The settings row's site, whose adapter is up only from its `down`th
/// ask, and the count of its asks.
fn late_rows(
    down: usize,
) -> (
    Vec<std::sync::Arc<dyn tehas_ports::Site>>,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
) {
    let asked = std::sync::Arc::default();
    let late = Late {
        inner: site_of("acme/industry-settings"),
        down,
        asked: std::sync::Arc::clone(&asked),
    };
    (vec![std::sync::Arc::new(late)], asked)
}

/// An adapter that is not up yet when the workshop starts, as on a host's
/// start, names no project of the origin: the origin is asked again until
/// it is up and names it, and the settings pull gets its project then. The
/// reason it waits is said once while it stands, and nothing more is asked
/// once the project is named.
#[tokio::test]
async fn an_origin_is_asked_again_until_the_adapter_is_up_and_names_it() {
    let (rows, asked) = late_rows(3);
    let mut said = Vec::new();
    let named = open_work::project_of_origin_kept(
        rows,
        "https://fake.test/acme/industry-settings.git\n",
        std::time::Duration::from_millis(1),
        |why: &str| said.push(why.to_owned()),
    )
    .await;
    assert_eq!(named.as_deref(), Ok("acme/industry-settings"));
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 4);
    assert_eq!(said, ["the adapter names no project of origin"]);
}

/// A line that is no git remote is refused at once: no asking again
/// could make it one, so no site is asked.
#[tokio::test]
async fn an_origin_that_is_no_git_remote_is_refused_without_asking() {
    let (rows, asked) = late_rows(0);
    let mut said = Vec::new();
    let why = open_work::project_of_origin_kept(
        rows,
        "",
        std::time::Duration::from_millis(1),
        |why: &str| said.push(why.to_owned()),
    )
    .await
    .expect_err("no git remote");
    assert_eq!(why, "origin is no git remote");
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(said.is_empty(), "{said:?}");
}

/// The keeper opens its credential port at the rows of the run: over a
/// rows file of the law's own folder the port answers from that file's
/// rows, and a rows file that does not read names its own path; with no
/// rows named the port is still the shipped road, and its line names the
/// shipped rows file. No secret stands in any line.
#[test]
fn the_keeper_opens_its_port_at_the_rows_of_the_run() {
    let d = testing::TestDir::new("keeper-rows");
    let rows = d.path().join("rows.json");
    std::fs::write(
        &rows,
        r#"{"api":1,"rows":[{"id":"000000ab","place":"host","repository":"acme/elsewhere"}]}"#,
    )
    .unwrap();
    let e = (open_work::keeper_port(Some(rows)))(REPO).err().unwrap();
    assert!(
        e.contains("no row names"),
        "the port answers from the file it is given: {e}"
    );
    let e = (open_work::keeper_port(Some(d.path().join("no-rows.json"))))(REPO)
        .err()
        .unwrap();
    assert!(
        e.contains("no-rows.json"),
        "the line names the rows file of the run: {e}"
    );
    let e = (open_work::keeper_port(None))(REPO).err().unwrap();
    assert!(
        e.contains(port_site::rows::ROWS),
        "the None road is the shipped one: {e}"
    );
    assert!(!e.contains("ghs_"), "no secret stands in a line: {e}");
}
