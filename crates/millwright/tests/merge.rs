//! Whether the line is blocked on merges: the waiting count from the labels
//! and never the title, the merged count from GitHub's `mergedAt` and never a
//! cycle outcome, the window as a passed-in bound, the owner's list in the
//! order it should be read, and the `gh` calls of the verb against a `gh` of
//! the test's own.

use std::path::Path;
use std::process::Output;

use millwright::merge::{self, Change, ChangeTime, State, changes, line, query};
use serde_json::{Value, json};
use testing::{TestDir, write_exe};

/// The clock the rule is asked about. `NOW` is a fixed date so the window and
/// the ages read as the numbers the pass names; the fixtures that compare a
/// `mergedAt` against a live clock's now take it from here, as the verb does.
const NOW: i64 = 1_793_620_800;

/// An RFC 3339 time `ago` seconds before the clock a verb of this run would
/// read, so a fixture's `mergedAt` is never in that clock's future.
fn iso(ago: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    stamp(now, ago)
}

const BOT: &str = "factory-bot";
const NEEDS: &str = "needs-human-attention";
const AWAITING: &str = "tehas:awaiting-merge";
const RUNNING: &str = "tehas:running";
const REFRESHING: &str = "tehas:refreshing";

/// 48 hours before NOW: the window the pass asks for.
const WINDOW: i64 = NOW - 48 * 3600;

fn names(l: &[&str]) -> Vec<String> {
    l.iter().map(|s| (*s).to_owned()).collect()
}

/// The factory's own pull request `n`, closing issue `issue`, with `labels`.
fn change(n: u64, issue: u64, labels: &[&str]) -> Change {
    Change {
        number: n,
        issue: Some(issue),
        labels: names(labels),
        draft: false,
        mergeable: Some("MERGEABLE".into()),
        merged_at: None,
        merged: false,
        title: format!("pull {n}"),
        url: format!("https://example.test/o/r/pull/{n}"),
    }
}

/// An RFC 3339 time `ago` seconds before `now`, as GitHub writes one.
fn stamp(now: i64, ago: i64) -> String {
    chrono::DateTime::from_timestamp(now - ago, 0)
        .unwrap()
        .to_rfc3339()
}

/// A merge inside the window, on the clock the case asks about.
fn merged_within(n: u64, now: i64) -> Change {
    Change {
        merged_at: Some(ChangeTime(stamp(now, 3600))),
        ..change(n, n + 100, &[])
    }
}

/// A pull request GitHub put in its merged list and gave no `mergedAt` for:
/// what the read answers when the field is absent, empty or not a string.
fn merged_without_a_time(n: u64, labels: &[&str]) -> Change {
    Change {
        merged: true,
        ..change(n, n + 100, labels)
    }
}

#[test]
fn a_window_of_hours_is_whole_and_bounded() {
    assert_eq!(merge::hours("48"), Ok(48));
    assert_eq!(merge::hours("1"), Ok(1));
    assert_eq!(merge::hours("720"), Ok(720));
    for bad in [
        "0",
        "721",
        "048",
        "-1",
        "+48",
        "+048",
        "0 48",
        " 48",
        "48 ",
        "48.5",
        "",
        "forty-eight",
    ] {
        assert!(merge::hours(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_pull_request_waiting_for_a_person_is_counted_by_its_labels() {
    // The issue's labels arrive with the pull request's, as the read gives
    // them: tehas parks a stopped cycle on the issue.
    let waiting = change(7, 5, &[NEEDS]);
    assert_eq!(merge::state_of(&waiting, WINDOW, NOW), State::Waiting);
    // A title is never the evidence, so a pull request whose title the pass
    // has not yet written counts the same as one whose `HALT: ` has.
    assert_eq!(waiting.title, "pull 7");
}

#[test]
fn awaiting_merge_alone_waits_too_where_the_title_rule_says_clear() {
    // tehas clears the stop label hourly on a pull request whose issue carries
    // this one, so the mark is Clear and the owner still has to merge it.
    let c = change(7, 5, &[AWAITING]);
    assert_eq!(merge::state_of(&c, WINDOW, NOW), State::Waiting);
}

#[test]
fn a_cycle_that_runs_or_a_refresh_queued_waits_on_the_factory_not_a_person() {
    for labels in [
        vec![NEEDS, RUNNING],
        vec![AWAITING, RUNNING],
        vec![NEEDS, REFRESHING],
    ] {
        let c = change(7, 5, &labels);
        assert_eq!(merge::state_of(&c, WINDOW, NOW), State::Other, "{labels:?}");
    }
}

#[test]
fn an_open_pull_request_that_waits_on_nobody_is_not_counted() {
    for labels in [vec![], vec!["tehas:next"], vec!["bug"]] {
        let c = change(7, 5, &labels);
        assert_eq!(merge::state_of(&c, WINDOW, NOW), State::Other, "{labels:?}");
    }
}

#[test]
fn a_merge_counts_from_githubs_mergedat_at_the_edge_of_the_window() {
    // The times reach the rule as GitHub writes them: RFC 3339. A time that
    // does not read, or that has not come, is no answer at all, so the labels
    // speak instead of a state invented from a clock that disagrees.
    let at = |offset: i64| {
        ChangeTime(
            chrono::DateTime::from_timestamp(WINDOW + offset, 0)
                .unwrap()
                .to_rfc3339(),
        )
    };
    // A merge exactly at the bound counts; one a second before it does not.
    assert_eq!(state_of_merged(&at(0)), State::Merged);
    assert_eq!(state_of_merged(&at(1)), State::Merged);
    assert_eq!(state_of_merged(&at(-1)), State::Other);
    // An open pull request whose mergedAt cannot be read still waits on the
    // person its labels name.
    let mut quiet = change(7, 5, &[AWAITING]);
    quiet.merged_at = Some(ChangeTime("not a time".into()));
    assert_eq!(
        merge::state_of(&quiet, WINDOW, NOW),
        State::Waiting,
        "a mergedAt that does not read is no answer for an open pull request"
    );
    let mut future = change(7, 5, &[AWAITING]);
    future.merged_at = Some(ChangeTime(stamp(NOW, -3600)));
    assert_eq!(
        merge::state_of(&future, WINDOW, NOW),
        State::Waiting,
        "a time later than the clock the pass asked about says nothing about a merge"
    );
    let mut clean = change(7, 5, &[]);
    clean.merged_at = Some(ChangeTime(stamp(NOW, -3600)));
    assert_eq!(
        merge::state_of(&clean, WINDOW, NOW),
        State::Other,
        "and no label is invented to make it one"
    );
    assert_eq!(
        merge::state_of(&merged_within(7, NOW), WINDOW, NOW),
        State::Merged,
        "the same rule with a merge inside the window"
    );
}

/// Where a pull request GitHub's merged list answered for, carrying only
/// `merged_at`, stands: the window is the one every case here asks about.
fn state_of_merged(merged_at: &ChangeTime) -> State {
    let mut c = change(7, 5, &[]);
    c.merged = true;
    c.merged_at = Some(merged_at.clone());
    merge::state_of(&c, WINDOW, NOW)
}

#[test]
fn a_merged_pull_request_the_read_gave_no_time_for_waits_on_nobody() {
    // GitHub answered for it among the merged and carried no readable
    // mergedAt. Its labels still say `tehas:awaiting-merge` (a merged pull
    // request gets no refresh to clear it), so the labels alone would hand the
    // owner a merge that is already done and leave `merged` at 0.
    for labels in [vec![AWAITING], vec![NEEDS], vec![NEEDS, AWAITING], vec![]] {
        assert_eq!(
            merge::state_of(&merged_without_a_time(7, &labels), WINDOW, NOW),
            State::Other,
            "{labels:?}"
        );
    }
    // The counts say so too: not in `waiting`, not in `merged`, and no row in
    // the owner's list.
    let lines = line(
        &[
            merged_without_a_time(7, &[AWAITING]),
            change(8, 6, &[NEEDS]),
        ],
        WINDOW,
        NOW,
    );
    assert_eq!(lines[0], "waiting 1 8", "{lines:?}");
    assert_eq!(lines[1], "merged 0 -", "{lines:?}");
    assert_eq!(lines.len(), 4, "{lines:?}");
    assert!(lines[3].starts_with("merge #8 "), "{lines:?}");
}

#[test]
fn a_merge_outside_the_window_does_not_waive_the_waiting_count() {
    // A pull request GitHub merged last week is not this window's merge, and
    // no person waits on it either: it is closed.
    let long_ago = stamp(NOW, 30 * 86_400);
    let c = Change {
        merged_at: Some(ChangeTime(long_ago)),
        merged: true,
        ..change(7, 5, &[NEEDS])
    };
    assert_eq!(merge::state_of(&c, WINDOW, NOW), State::Other);
}

#[test]
fn the_counts_name_the_pull_requests_and_say_how_many() {
    let changes = [
        change(3, 1, &[NEEDS]),
        change(4, 2, &[AWAITING]),
        merged_within(9, NOW),
        change(5, 3, &[]),
        // GitHub answered for it among the merged and gave no time: counted
        // neither as a merge nor as a row for the owner.
        merged_without_a_time(6, &[AWAITING]),
    ];
    assert_eq!(
        line(&changes, WINDOW, NOW),
        vec![
            "waiting 2 3,4",
            "merged 1 9",
            "left 0 -",
            "merge #3 issue=1 mergeable=yes draft=no url=https://example.test/o/r/pull/3 pull 3",
            "merge #4 issue=2 mergeable=yes draft=no url=https://example.test/o/r/pull/4 pull 4",
        ]
    );
}

#[test]
fn nothing_waiting_and_nothing_merged_reads_as_zero_not_absent() {
    assert_eq!(
        line(&[change(5, 3, &["tehas:next"])], WINDOW, NOW),
        vec!["waiting 0 -", "merged 0 -", "left 0 -"]
    );
}

#[test]
fn the_owners_list_puts_what_merges_before_an_uncomputed_state_and_a_conflict() {
    let clean = change(11, 1, &["needs-human-attention"]);
    let mut uncomputed = change(10, 2, &["needs-human-attention"]);
    uncomputed.mergeable = None;
    // GitHub has not computed the state: it is present and says UNKNOWN, and
    // is no more a merge than a state the read never carried.
    let mut not_yet = change(13, 4, &["needs-human-attention"]);
    not_yet.mergeable = Some("UNKNOWN".into());
    let mut conflict = change(12, 3, &["needs-human-attention"]);
    conflict.mergeable = Some("CONFLICTING".into());
    let lines = line(&[conflict, not_yet, uncomputed, clean], WINDOW, NOW);
    let rows: Vec<String> = lines
        .iter()
        .filter(|l| l.starts_with("merge "))
        .cloned()
        .collect();
    assert_eq!(
        rows,
        vec![
            "merge #11 issue=1 mergeable=yes draft=no url=https://example.test/o/r/pull/11 pull 11",
            "merge #10 issue=2 mergeable=unknown draft=no url=https://example.test/o/r/pull/10 pull 10",
            "merge #13 issue=4 mergeable=unknown draft=no url=https://example.test/o/r/pull/13 pull 13",
            "merge #12 issue=3 mergeable=no draft=no url=https://example.test/o/r/pull/12 pull 12",
        ],
        "a state GitHub has not computed is not sent to the owner as a merge it may not be"
    );
}

#[test]
fn a_draft_is_not_offered_as_a_merge() {
    // GitHub says a draft is MERGEABLE; nobody has asked for it to be merged.
    let mut draft = change(14, 1, &["needs-human-attention"]);
    draft.draft = true;
    let clean = change(11, 2, &["needs-human-attention"]);
    let lines = line(&[draft, clean], WINDOW, NOW);
    let rows: Vec<String> = lines
        .iter()
        .filter(|l| l.starts_with("merge "))
        .cloned()
        .collect();
    assert_eq!(
        rows,
        vec![
            "merge #11 issue=2 mergeable=yes draft=no url=https://example.test/o/r/pull/11 pull 11",
            "merge #14 issue=1 mergeable=no draft=yes url=https://example.test/o/r/pull/14 pull 14",
        ],
        "a draft sorts with what cannot merge, and says it is a draft"
    );
}

#[test]
fn a_pull_request_whose_state_was_not_read_is_left_and_counted_nowhere() {
    let mut unread = change(7, 5, &[NEEDS]);
    unread.issue = None;
    let lines = line(&[unread, change(8, 6, &[NEEDS])], WINDOW, NOW);
    assert_eq!(lines[0], "waiting 1 8");
    assert_eq!(lines[2], "left 1 7");
    assert_eq!(lines.len(), 4, "the left one is not in the owner's list");
    assert!(lines[3].starts_with("merge #8 "), "{:?}", lines[3]);
}

fn pull(n: u64, head: &str, author: &str, labels: Value, issue: Option<u64>) -> Value {
    closes(n, head, author, labels, issue, "MERGEABLE")
}

fn closes(
    n: u64,
    head: &str,
    author: &str,
    labels: Value,
    issue: Option<u64>,
    state: &str,
) -> Value {
    let closes = issue
        .map(|i| json!({"number": i, "labels": {"nodes": [{"name": NEEDS}]}}))
        .into_iter()
        .collect::<Vec<_>>();
    json!({
        "number": n,
        "title": format!("pull {n}"),
        "url": format!("https://example.test/o/r/pull/{n}"),
        "isDraft": false,
        "mergeable": state,
        "headRefName": head,
        "author": {"__typename": "Bot", "login": author},
        "labels": {"nodes": labels},
        "closingIssuesReferences": {"nodes": closes}
    })
}

/// A pull request that closes its issue while the issue carries no label: the
/// read gives no labels at all, so nothing waits on a person.
fn open_pull(n: u64, head: &str, author: &str) -> Value {
    json!({
        "number": n,
        "title": format!("pull {n}"),
        "url": format!("https://example.test/o/r/pull/{n}"),
        "isDraft": false,
        "mergeable": "MERGEABLE",
        "headRefName": head,
        "author": {"__typename": "Bot", "login": author},
        "labels": {"nodes": []},
        "closingIssuesReferences": {"nodes": [{"number": 6, "labels": {"nodes": []}}]}
    })
}

fn answer(open: Value, merged: Value) -> Value {
    json!({"data": {"repository": {
        "open": {"totalCount": open.as_array().map_or(0, Vec::len), "nodes": open},
        "merged": {"totalCount": merged.as_array().map_or(0, Vec::len), "nodes": merged}}}})
}

#[test]
fn the_read_keeps_only_the_factorys_cycle_pull_requests() {
    let a = answer(
        json!([
            pull(7, "feature/issue-5-a", BOT, json!([]), Some(5)),
            pull(8, "feature/issue-6-b", "someone", json!([]), Some(6)),
            pull(9, "takeover/issue-7-c", BOT, json!([]), Some(7)),
            pull(10, "feature/issue-x-d", BOT, json!([]), None),
        ]),
        json!([]),
    );
    let found = changes(&a, BOT, WINDOW).unwrap();
    assert_eq!(
        found
            .iter()
            .map(|c| (c.number, c.issue))
            .collect::<Vec<_>>(),
        vec![(7, Some(5))],
        "a person's pull request and a takeover branch are not the line's"
    );
    assert_eq!(
        found[0].labels,
        vec!["needs-human-attention".to_owned()],
        "the issue's labels arrive with the pull request's"
    );
}

#[test]
fn the_read_knows_a_factorys_bot_by_either_of_its_names() {
    let a = answer(
        json!([pull(
            7,
            "feature/issue-5-a",
            "factory-bot[bot]",
            json!([]),
            Some(5)
        )]),
        json!([]),
    );
    assert_eq!(changes(&a, BOT, WINDOW).unwrap().len(), 1);
    assert_eq!(changes(&a, "factory-bot[bot]", WINDOW).unwrap().len(), 1);
}

#[test]
fn a_pull_request_that_does_not_close_its_issue_is_a_left_line() {
    let a = answer(
        json!([pull(7, "feature/issue-5-a", BOT, json!([]), None)]),
        json!([]),
    );
    let found = changes(&a, BOT, WINDOW).unwrap();
    assert_eq!(found[0].issue, None, "its state is not known");
    // The issue's labels are not mixed in when the branch's issue is absent.
    assert!(found[0].labels.is_empty(), "{:?}", found[0].labels);
    assert_eq!(line(&found, WINDOW, NOW)[2], "left 1 7");
}

#[test]
fn a_list_past_one_page_is_an_error_not_half_an_answer() {
    for list in ["open", "merged"] {
        let mut a = answer(
            json!([pull(7, "feature/issue-5-a", BOT, json!([]), Some(5))]),
            json!([]),
        );
        a["data"]["repository"][list]["totalCount"] = json!(101);
        let why = changes(&a, BOT, WINDOW).unwrap_err();
        assert!(why.contains(list) && why.contains("101"), "{why}");
    }
    let a = answer(json!([]), json!([]));
    assert_eq!(changes(&a, BOT, WINDOW).unwrap(), Vec::new());
}

/// A merged page of `PAGE_MAX` pull requests, newest update first, the last
/// one updated at `last`.
fn long_history(last: &str) -> Value {
    let mut m = pull(9, "feature/issue-8-a", BOT, json!([]), Some(8));
    m["mergedAt"] = json!("2026-11-02T10:00:00Z");
    m["updatedAt"] = json!("2026-11-02T10:00:00Z");
    let mut page = vec![m];
    for n in 1..100 {
        page.push(json!({"number": 1000 + n, "headRefName": "x", "updatedAt": last}));
    }
    let mut a = answer(json!([]), Value::Array(page));
    a["data"]["repository"]["merged"]["totalCount"] = json!(4000);
    a
}

#[test]
fn a_long_merged_history_reads_when_the_page_reaches_past_the_window() {
    // 4000 merges in all: the page of the newest updates ends before the
    // window, so no merge inside the window is past the page.
    let before = "2026-10-20T00:00:00Z";
    let found = changes(&long_history(before), BOT, WINDOW).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].merged);
}

#[test]
fn a_long_merged_history_whose_page_ends_inside_the_window_is_an_error() {
    for last in ["2026-11-01T09:00:00Z", "", "not a time"] {
        let why = changes(&long_history(last), BOT, WINDOW).unwrap_err();
        assert!(
            why.contains("merged") && why.contains("4000"),
            "{last:?}: {why}"
        );
    }
}

#[test]
fn an_answer_without_the_repository_is_an_error() {
    assert!(changes(&json!({"data": {"repository": null}}), BOT, WINDOW).is_err());
    assert!(changes(&json!({}), BOT, WINDOW).is_err());
}

#[test]
fn the_read_keeps_a_merge_and_its_time_for_the_rule_to_bound() {
    let mut m = pull(9, "feature/issue-8-a", BOT, json!([]), Some(8));
    m["mergedAt"] = json!("2026-11-02T11:00:00Z");
    m["mergeable"] = Value::Null;
    let found = changes(&answer(json!([]), json!([m])), BOT, WINDOW).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].merged_at.as_ref().unwrap().0,
        "2026-11-02T11:00:00Z"
    );
    assert_eq!(found[0].mergeable, None, "a state GitHub has not computed");
    assert!(found[0].merged, "it came from the merged list");
    assert!(!found[0].draft);
    assert_eq!(line(&found, WINDOW, NOW)[1], "merged 1 9");
}

#[test]
fn the_read_names_the_list_a_pull_request_came_from() {
    let open = pull(7, "feature/issue-5-a", BOT, json!([]), Some(5));
    let mut m = pull(9, "feature/issue-8-a", BOT, json!([]), Some(8));
    m["mergedAt"] = json!(iso(3600));
    let found = changes(&answer(json!([open]), json!([m])), BOT, WINDOW).unwrap();
    assert_eq!(
        found
            .iter()
            .map(|c| (c.number, c.merged))
            .collect::<Vec<_>>(),
        vec![(7, false), (9, true)],
        "which list it came from is the read's answer that it is closed"
    );
}

#[test]
fn a_merged_pull_request_whose_time_the_read_did_not_care_is_counted_nowhere() {
    // The shapes GitHub's answer can take where mergedAt is no answer: absent,
    // empty, or not a string at all. None of them is a merge to do.
    for shape in [None, Some(json!("")), Some(json!(0)), Some(json!(true))] {
        let mut m = pull(9, "feature/issue-8-a", BOT, json!([AWAITING]), Some(8));
        match &shape {
            Some(v) => m["mergedAt"] = v.clone(),
            None => {
                m.as_object_mut().unwrap().remove("mergedAt");
            }
        }
        let found = changes(&answer(json!([]), json!([m])), BOT, WINDOW).unwrap();
        assert_eq!(found.len(), 1);
        assert!(
            found[0]
                .merged_at
                .as_ref()
                .is_none_or(|at| at.at_or_after(WINDOW, NOW).is_none()),
            "{shape:?}: the read carried no time the rule can compare"
        );
        assert_eq!(
            line(&found, WINDOW, NOW),
            vec!["waiting 0 -", "merged 0 -", "left 0 -"],
            "{shape:?}: a merged pull request is never the owner's merge to do"
        );
    }
}

#[test]
fn the_read_keeps_what_github_says_a_draft_is() {
    let mut d = pull(9, "feature/issue-8-a", BOT, json!([]), Some(8));
    d["isDraft"] = json!(true);
    let found = changes(&answer(json!([d]), json!([])), BOT, WINDOW).unwrap();
    assert!(found[0].draft);
    assert!(
        line(&found, WINDOW, NOW)[3].contains("draft=yes"),
        "{:?}",
        found
    );
}

// The verb, against a `gh` that answers GraphQL from a file and logs writes.

fn stub(name: &str, graphql: Option<&Value>) -> TestDir {
    let dir = TestDir::new(&format!("industry-millwright-merge-{name}"));
    let read = match graphql {
        Some(a) => {
            std::fs::write(dir.join("answer.json"), a.to_string()).unwrap();
            format!(
                "cat '{}/answer.json'; printf '%s\\n' \"$*\" >>\"$d/queries\"",
                dir.display()
            )
        }
        None => "echo 'GraphQL: no' >&2; exit 1".to_owned(),
    };
    let script = format!(
        "#!/bin/sh\nd='{d}'\ncase \"$*\" in\n  *graphql*) {read} ;;\n  *) echo \"$*\" >>\"$d/writes\"; echo '{{}}' ;;\nesac\n",
        d = dir.display()
    );
    let gh = dir.join("gh");
    write_exe(&gh, &script);
    dir
}

fn run(dir: &Path, args: &[&str]) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_industry-millwright"))
        .args(args)
        .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .output()
        .unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn queries(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("queries")).unwrap_or_default()
}

fn writes(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("writes")).unwrap_or_default()
}

fn verb(dir: &Path, hours: &str) -> Output {
    run(
        dir,
        &["merges", "--repo", "o/r", "--login", BOT, "--hours", hours],
    )
}

#[test]
fn the_verb_prints_the_counts_and_writes_nothing() {
    let mut m = pull(9, "feature/issue-8-a", BOT, json!([]), Some(8));
    m["mergedAt"] = json!(iso(3600));
    let a = answer(
        json!([
            // 7 waits on a person through its issue's label; 8 is open and
            // waits on nobody; the third is a person's and is not the line's.
            pull(7, "feature/issue-5-a", BOT, json!([]), Some(5)),
            open_pull(8, "feature/issue-6-b", BOT),
            open_pull(10, "feature/issue-9-c", "someone"),
        ]),
        json!([m]),
    );
    let d = stub("read", Some(&a));
    let o = verb(&d, "48");
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    let text = out(&o);
    assert!(
        text.starts_with("waiting 1 7\nmerged 1 9\nleft 0 -\n"),
        "{text}"
    );
    assert!(
        text.contains(
            "merge #7 issue=5 mergeable=yes draft=no url=https://example.test/o/r/pull/7 pull 7\n"
        ),
        "{text}"
    );
    assert_eq!(text.lines().count(), 4, "{text}");
    assert_eq!(writes(&d), "", "the verb is read-only");
    let q = queries(&d);
    assert!(q.contains("states: OPEN"), "{q}");
    assert!(q.contains("states: MERGED"), "{q}");
    assert!(q.contains("mergedAt"), "{q}");
}

#[test]
fn the_query_asks_github_for_open_pull_requests_and_merges_newest_first() {
    let q = query();
    assert!(q.contains("pullRequests(states: OPEN, first: 100)"), "{q}");
    assert!(
        q.contains("orderBy: {field: UPDATED_AT, direction: DESC}"),
        "{q}: GitHub has no MERGED_AT order; the newest updates reach the window"
    );
    assert!(!q.contains("MERGED_AT"), "{q}: GitHub rejects it");
    assert!(q.contains("mergedAt updatedAt"), "{q}");
    for field in [
        "mergeable",
        "isDraft",
        "headRefName",
        "closingIssuesReferences",
        "url",
    ] {
        assert!(q.contains(field), "{field}");
    }
    assert_eq!(q.matches("totalCount").count(), 2, "{q}");
}

#[test]
fn a_github_that_cannot_be_read_exits_2_and_prints_nothing() {
    let d = stub("unread", None);
    let o = verb(&d, "48");
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert_eq!(out(&o), "");
    assert_eq!(writes(&d), "");
}

#[test]
fn a_list_past_one_page_exits_2_rather_than_counting_what_it_saw() {
    let mut a = answer(json!([]), json!([]));
    a["data"]["repository"]["merged"]["totalCount"] = json!(101);
    let d = stub("long", Some(&a));
    let o = verb(&d, "48");
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert_eq!(out(&o), "");
}

#[test]
fn the_hours_are_a_setting_that_stops_the_verb_before_it_reads() {
    let d = stub("hours", Some(&answer(json!([]), json!([]))));
    for bad in ["0", "721", "048", "-1", "twelve", ""] {
        let o = verb(&d, bad);
        assert_eq!(o.status.code(), Some(78), "{bad:?}: {o:?}");
    }
    assert_eq!(verb(&d, "48").status.code(), Some(0));
}

#[test]
fn a_login_that_is_not_one_stops_the_verb() {
    let d = stub("login", Some(&answer(json!([]), json!([]))));
    for login in ["", "a b", "-x", "x[bot][bot]"] {
        let o = run(
            &d,
            &["merges", "--repo", "o/r", "--login", login, "--hours", "48"],
        );
        assert_eq!(o.status.code(), Some(78), "{login:?}: {o:?}");
    }
}

#[test]
fn a_bad_call_exits_64() {
    let d = stub("usage", Some(&answer(json!([]), json!([]))));
    for args in [
        vec!["merges", "--repo", "o/r"],
        vec!["merges", "--login", BOT, "--hours", "48"],
        vec!["merges", "--repo", "bad", "--login", BOT, "--hours", "48"],
        vec![
            "merges", "--repo", "o/r", "--login", BOT, "--hours", "48", "--ignore", "x",
        ],
        vec!["merges", "--repo", "o/r", "--login", BOT, "--hours"],
    ] {
        let o = run(&d, &args);
        assert_eq!(o.status.code(), Some(64), "{args:?}: {o:?}");
    }
}
