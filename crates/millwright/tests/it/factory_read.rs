//! What the tehas adapter makes of the answers it reads.

use millwright::factory::read;
use serde_json::{Value, json};

fn v(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

/// `tehas status --json` as tehas prints it, with `change` made to it.
fn status(change: impl FnOnce(&mut Value)) -> String {
    let mut s = v(include_str!(
        "../../../../vendor/tehas/api/status.quiet.json"
    ));
    change(&mut s);
    s.to_string()
}

/// Cycles of `tehas history --json` from its lines.
fn cycles(lines: Value) -> Vec<factory_api::Cycle> {
    read::cycles(&json!({"api": 1, "runs": lines}).to_string())
}

/// The factory's repository in these tests.
const REPO: &str = "acme/acme-web";

#[test]
fn free_is_the_tightest_known_room_and_never_below_zero() {
    let lines = |room: Value| read::status_lines(&status(|s| s["room"] = room)).unwrap();
    assert_eq!(
        lines(json!({"cycles": 3, "slice": 2, "limit": 1}))[1],
        "free 1"
    );
    assert_eq!(
        lines(json!({"cycles": 3, "slice": 1, "refreshes": 2}))[1],
        "free 0"
    );
    assert_eq!(lines(json!({"slice": null, "cycles": 4}))[1], "free 4");
    assert_eq!(lines(json!({"cycles": -2, "slice": 3}))[1], "free 0");
    assert_eq!(lines(json!(null))[1], "free 0");
    assert_eq!(
        read::status_lines(&status(|s| {
            s["reasons"] = json!(["a", "b"]);
            s["state"] = json!("warn");
            s["demand"] = json!({"waiting": 2});
        }))
        .unwrap(),
        ["health warn a; b", "free 0", "waiting 2"]
    );
    assert_eq!(
        read::status_lines(&status(|s| s["stale"] = json!(true))).unwrap()[0],
        "health stale"
    );
    assert_eq!(
        read::status_lines(&status(|_| {})).unwrap(),
        ["health pass", "free 0", "waiting 0"]
    );
    for bad in [
        r#"{"state": "pass"}"#.to_owned(),
        status(|s| s["api"] = json!(2)),
        status(|s| {
            s.as_object_mut().unwrap().remove("stale");
        }),
        "not json".to_owned(),
    ] {
        assert!(read::status_lines(&bad).is_err(), "{bad}");
    }
}

#[test]
fn held_is_the_last_poll_only() {
    let log = "2026-01-01T09:56:00Z skip #4: older\n\
               2026-01-01T09:58:00Z wait #9: within three minutes\n\
               2026-01-01T10:00:00Z skip #7: newest\n\
               2026-01-01T10:00:00Z skip #7: again\n";
    assert_eq!(read::held(log), ["7", "9"]);
    assert!(read::held("").is_empty());
    assert!(read::held("no time here skip #3:\n").is_empty());
}

#[test]
fn queued_leaves_out_running_stopped_and_held() {
    let issues = json!([
        {"number": 1, "labels": [{"name": "tehas:ready"}]},
        {"number": 2, "labels": [{"name": "tehas:running"}]},
        {"number": 3, "labels": [{"name": "needs-human-attention"}]},
        {"number": 4, "labels": []},
    ]);
    assert_eq!(read::queued(&issues, &["4".into()]), Ok(1));
    assert!(read::queued(&json!({}), &[]).is_err());
}

#[test]
fn a_disk_both_paths_share_is_one_line() {
    let disk = "fs /h/tehas 10 90 /\nfs /var/lib/docker 10 90 /\nplace 5 /h\nfs /srv 20 90 /srv\n\
                fs-other /tmp 1 2 tmpfs\ncut fs /scratch: df gave no second line\n";
    assert_eq!(
        read::disk_lines(disk, "7"),
        ["disk / 10 90 7", "disk /srv 20 90 7"]
    );
    // Two file systems that print the same name are two lines.
    assert_eq!(
        read::disk_lines("fs /h 10 90 overlay\nfs /d 30 90 overlay\n", "7"),
        ["disk overlay 10 90 7", "disk overlay 30 90 7"]
    );
}

#[test]
fn only_the_last_change_of_ready_counts_as_a_hold() {
    let ev = |t: &str, e: &str, l: &str, who: &str| json!({"event": e, "created_at": t, "label": {"name": l}, "actor": {"login": who}});
    let pages = json!([[
        ev("T2", "unlabeled", "tehas:ready", "alice"),
        ev("T3", "labeled", "tehas:ready", "alice"),
        ev("T4", "unlabeled", "tehas:ready", "f[bot]"),
        ev("T0", "unlabeled", "tehas:ready", "alice"),
    ]]);
    assert_eq!(
        read::label_changes(&pages, "T1"),
        [
            "T2 unlabeled tehas:ready by alice",
            "T3 labeled tehas:ready by alice"
        ],
        "off and on again is a re-approval; a bot's and an older change do not count"
    );
    assert_eq!(read::label_changes(&json!(null), "0"), ["none"]);
}

#[test]
fn the_park_comment_is_the_newest_cut_to_900_characters() {
    let long = format!("cycle stopped {}", "é".repeat(1000));
    let c = json!({"comments": [{"body": "pi-rukas:handoff old"}, {"body": long}]});
    assert_eq!(read::park_comment(&c).chars().count(), 900);
    assert_eq!(read::park_comment(&json!({"comments": []})), "none");
}

#[test]
fn an_epics_parts_are_its_sub_issues_then_its_marker_then_its_list() {
    let epic = |sub: Value, comments: Value, body: &str| {
        json!({"data": {"repository": {"issue": {"title": "E", "body": body,
            "subIssues": {"nodes": sub}, "comments": {"nodes": comments}}}}})
    };
    let own = |ns: &[u64]| ns.iter().map(|n| read::Part::own(*n)).collect::<Vec<_>>();
    let parts = |e: Value| read::epic(&e, REPO).unwrap().parts;
    let list = "1. first #4\n  * second #5 and #6\n- #4 again\nnot a list #9\n2) no #8";
    assert_eq!(parts(epic(json!([]), json!([]), list)), own(&[4, 5, 6]));
    let marked = json!([{"body": "<!-- tehas:blocked by=7,8 -->"}, {"body": "no marker"}]);
    assert_eq!(parts(epic(json!([]), marked.clone(), list)), own(&[7, 8]));
    assert_eq!(parts(epic(json!([{"number": 3}]), marked, list)), own(&[3]));
    assert!(read::epic(&v(r#"{"data":{"repository":{"issue":null}}}"#), REPO).is_none());
}

/// A sub-issue of another repository is that repository's, not this one's
/// number (issue #1248).
#[test]
fn a_sub_issue_elsewhere_keeps_its_repository() {
    let e = json!({"data": {"repository": {"issue": {"title": "E", "body": "",
        "subIssues": {"nodes": [
            {"number": 3, "repository": {"nameWithOwner": "Acme/Acme-Web"}},
            {"number": 1896, "repository": {"nameWithOwner": "trail/pi"}}]},
        "comments": {"nodes": []}}}}});
    let epic = read::epic(&e, REPO).unwrap();
    assert_eq!(
        epic.parts.iter().map(read::Part::name).collect::<Vec<_>>(),
        ["#3", "trail/pi#1896"]
    );
    assert_eq!(epic.source_line(), "parts: its sub-issues");
}

/// The references GitHub would link, and nothing else that has a `#` and
/// digits (issues #1248, #1249, #1250).
#[test]
fn a_list_item_names_only_what_github_would_link() {
    let names = |line: &str| {
        read::references(line, REPO)
            .iter()
            .map(read::Part::name)
            .collect::<Vec<_>>()
    };
    assert_eq!(names("- #4, (#5) and #6."), ["#4", "#5", "#6"]);
    assert_eq!(
        names("- “#4” and “trail/pi#5” and é#6"),
        ["#4", "trail/pi#5"],
        "a character wider than a byte before a reference"
    );
    assert_eq!(
        names("- trail/pi-rukas#1896 and tehas-app/tehas-backlog#1184"),
        ["trail/pi-rukas#1896", "tehas-app/tehas-backlog#1184"],
        "another repository's number keeps its repository"
    );
    assert_eq!(
        names("- Acme/acme-web#7"),
        ["#7"],
        "the epic's own, named in full"
    );
    assert_eq!(
        names("- see https://github.com/trail/pi/issues/12 and github.com/acme/acme-web/pull/9#x"),
        ["trail/pi#12", "#9"]
    );
    for none in [
        "- --accent: #2457c5",
        "- `--accent: #2457` in the stylesheet",
        "- ``a ` #3`` quoted",
        "- https://example.com/page#12",
        "- &#123; and x=#4 and word#5 and a/b/c#6",
        "- #12abc and #0",
        "- notgithub.com/acme/x/issues/3 and github.com/acme/x/wiki/3",
    ] {
        assert_eq!(names(none), Vec::<String>::new(), "{none}");
    }
}

/// An epic whose list names no issue says so, so it reads neither as one
/// with parts nor as one with nothing written (issue #1249), and a fenced
/// block's lines are not the body's list (issue #1250).
#[test]
fn an_epic_says_where_its_parts_came_from() {
    let epic = |body: &str, comments: Value| {
        let e = json!({"data": {"repository": {"issue": {"title": "E", "body": body,
            "subIssues": {"nodes": []}, "comments": {"nodes": comments}}}}});
        read::epic(&e, REPO).unwrap()
    };
    let unwritten = epic(
        "## Sub-issues (to cut)\n1. the check\n2. use it\n- upstream half",
        json!([]),
    );
    assert!(unwritten.parts.is_empty());
    assert_eq!(
        unwritten.source_line(),
        "no parts found: no sub-issues, no blocked marker, and none of the body's 3 list items names an issue"
    );
    assert_eq!(
        epic("prose only #4", json!([])).source_line(),
        "no parts found: no sub-issues, no blocked marker, and no list in the body"
    );
    let fenced = epic("```css\n- a: #123\n```\n- part #5", json!([]));
    assert_eq!(fenced.parts, [read::Part::own(5)]);
    assert_eq!(
        fenced.source_line(),
        "parts: the issues its body's list names; it has no sub-issues"
    );
    let marked = epic("", json!([{"body": "<!-- tehas:blocked by=7 -->"}]));
    assert_eq!(
        marked.source_line(),
        "parts: its own blocked marker; it has no sub-issues"
    );
}

/// Each number is asked as an issue or a pull request, in the repository
/// its reference names (issues #1248, #1250).
#[test]
fn the_parts_read_asks_each_repository_for_its_own_numbers() {
    let parts = [
        read::Part::own(4),
        read::Part {
            repo: Some("trail/pi".into()),
            number: 12,
        },
        read::Part {
            repo: Some("trail/pi".into()),
            number: 13,
        },
    ];
    let (q, vars) = read::parts_query(&parts);
    let alias = "x747261696c2f7069";
    assert!(q.starts_with(&format!(
        "query($o: String!, $r: String!, $o{alias}: String!, $r{alias}: String!) {{ repository(owner: $o, name: $r) {{ p4: issueOrPullRequest(number: 4)"
    )), "{q}");
    assert!(q.contains(&format!(
        "{alias}: repository(owner: $o{alias}, name: $r{alias}) {{ p12: issueOrPullRequest(number: 12)"
    )));
    assert_eq!(
        q.matches(": repository(").count(),
        1,
        "one read per repository"
    );
    assert!(q.contains(" p13: issueOrPullRequest(number: 13)"));
    assert_eq!(
        vars,
        json!({format!("o{alias}"): "trail", format!("r{alias}"): "pi"})
    );
}

/// A part that does not read is named on its line; any other error still
/// fails the read.
#[test]
fn only_a_part_that_does_not_read_is_forgiven() {
    let errors = |e: Value| read::parts_errors(&json!({"data": {}, "errors": e}));
    assert_eq!(
        errors(json!([{"type": "NOT_FOUND", "path": ["repository", "p2457"]}])),
        Ok(())
    );
    assert_eq!(
        errors(json!([{"type": "NOT_FOUND", "path": ["xab"]},
            {"type": "FORBIDDEN", "path": ["xab", "p3"]}])),
        Ok(())
    );
    assert_eq!(read::parts_errors(&json!({"data": {}})), Ok(()));
    for bad in [
        json!([{"type": "FORBIDDEN", "path": ["repository", "p3"], "message": "m"}]),
        json!([{"type": "NOT_FOUND", "path": ["repository"], "message": "m"}]),
        json!([{"type": "NOT_FOUND", "message": "m"}]),
        json!([{"type": "RATE_LIMITED", "path": ["repository", "p3"], "message": "m"}]),
        json!([{"type": "NOT_FOUND", "path": ["repository", "p3", "labels"], "message": "m"}]),
    ] {
        assert_eq!(errors(bad.clone()), Err("GraphQL: m".into()), "{bad}");
    }
}

/// A cited pull request, another repository's issue and a number that does
/// not read each have a line of their own, and none is the chain's head.
#[test]
fn a_part_the_factory_cannot_start_says_why() {
    let none = Default::default();
    let elsewhere = read::Part {
        repo: Some("trail/pi".into()),
        number: 12,
    };
    let info = json!({"data": {
        "repository": {
            "p791": {"__typename": "PullRequest", "number": 791, "state": "MERGED", "title": "braces"},
            "p2457": null},
        "x747261696c2f7069": {"p12": {"__typename": "Issue", "number": 12, "state": "OPEN", "title": "ask"}},
        "x6e6f2f6e6f": null}});
    let line = |p: &read::Part| read::part_line(&info, p, REPO, &none);
    let lines = [
        line(&read::Part::own(791)),
        line(&read::Part::own(2457)),
        line(&elsewhere),
        line(&read::Part {
            repo: Some("no/no".into()),
            number: 1,
        }),
    ];
    assert_eq!(
        lines,
        [
            "#791 cited: a pull request (merged), not a part  braces",
            "#2457 not found: no issue or pull request has this number",
            "trail/pi#12 elsewhere: open in another repository, not this factory's to start  ask",
            "no/no#1 not found: GitHub shows no such repository to this token",
        ]
    );
    assert_eq!(
        read::head_line(&lines),
        "head: none: every open part waits, is parked or is not queued"
    );
    let mut done = info.clone();
    done["data"]["x747261696c2f7069"]["p12"]["state"] = json!("CLOSED");
    assert_eq!(
        read::part_line(&done, &elsewhere, REPO, &none),
        "trail/pi#12 done  ask"
    );
}

#[test]
fn a_part_in_review_running_parked_or_unqueued_says_so() {
    let part = |state: &str, labels: &[&str], closing: Value| {
        let labels: Vec<Value> = labels.iter().map(|l| json!({"name": l})).collect();
        json!({"data": {"repository": {"p1": {"number": 1, "state": state, "title": "t",
            "labels": {"nodes": labels}, "comments": {"nodes": []},
            "blockedBy": {"totalCount": 0, "nodes": []},
            "closedByPullRequestsReferences": {"nodes": closing}}}}})
    };
    let none = Default::default();
    let line = |info: Value| read::part_line(&info, &read::Part::own(1), REPO, &none);
    assert_eq!(
        line(part("OPEN", &["tehas:ready"], json!([{"number": 9}]))),
        "#1 review #9  t"
    );
    assert_eq!(
        line(part("OPEN", &["tehas:running"], json!([]))),
        "#1 running  t"
    );
    assert_eq!(
        line(part("OPEN", &["needs-human-attention"], json!([]))),
        "#1 parked  t"
    );
    assert_eq!(line(part("OPEN", &[], json!([]))), "#1 not queued  t");
    assert_eq!(
        line(part("CLOSED", &["tehas:ready"], json!([]))),
        "#1 done  t"
    );
    assert_eq!(
        read::part_line(
            &json!({"data": {"repository": {}}}),
            &read::Part::own(2),
            REPO,
            &none
        ),
        "#2 not found: no issue or pull request has this number"
    );
    assert_eq!(
        read::head_line(&["#1 parked  t".into()]),
        "head: none: every open part waits, is parked or is not queued"
    );
    assert_eq!(
        read::head_line(&["#1 running  t".into(), "#2 can start  u".into()]),
        "head: #1 #2 "
    );
}

/// The chain holds a part on its "blocked by" links as the queue does
/// (issue #823): an open link of the factory's repository is named, and a
/// link to another repository or a list that does not read holds it.
#[test]
fn a_parts_links_hold_as_the_queue_reads_them() {
    let part = |links: Value| {
        json!({"data": {"repository": {"p1": {"number": 1, "state": "OPEN", "title": "t",
            "labels": {"nodes": [{"name": "tehas:ready"}]}, "comments": {"nodes": []},
            "blockedBy": links, "closedByPullRequestsReferences": {"nodes": []}}}}})
    };
    let link = |n: u64, state: &str, repo: &str| json!({"number": n, "state": state, "repository": {"nameWithOwner": repo}});
    let none = Default::default();
    let line = |info: Value| read::part_line(&info, &read::Part::own(1), REPO, &none);
    assert_eq!(
        line(part(
            json!({"totalCount": 1, "nodes": [link(5, "OPEN", REPO)]})
        )),
        "#1 waits #5 (open)  t"
    );
    assert_eq!(
        line(part(
            json!({"totalCount": 1, "nodes": [link(5, "CLOSED", REPO)]})
        )),
        "#1 can start  t"
    );
    let held = "#1 held: a blocked-by link names an issue elsewhere or does not read  t";
    let elsewhere = json!({"totalCount": 1, "nodes": [link(5, "OPEN", "acme/acme-api")]});
    assert_eq!(line(part(elsewhere)), held);
    assert_eq!(line(part(json!({"totalCount": 51, "nodes": []}))), held);
    assert_eq!(line(part(Value::Null)), held);
    assert_eq!(
        read::head_line(&[held.into()]),
        "head: none: every open part waits, is parked or is not queued"
    );
}

/// The chain reads a part's marker by the one reading industry's queue uses
/// (issue #823): a marker that reads names its blockers, and one that does
/// not names none and says so, where the old reading cut it to what read.
#[test]
fn a_parts_marker_reads_as_the_queue_reads_it() {
    let part = |body: &str| {
        json!({"data": {"repository": {"p1": {"number": 1, "state": "OPEN", "title": "t",
            "labels": {"nodes": [{"name": "tehas:ready"}, {"name": "tehas:blocked"}]},
            "comments": {"nodes": [{"body": body}]},
            "blockedBy": {"totalCount": 0, "nodes": []},
            "closedByPullRequestsReferences": {"nodes": []}}}}})
    };
    let open: std::collections::HashMap<String, String> =
        [("7".to_owned(), "OPEN".to_owned())].into();
    let reads = part("<!-- tehas:blocked by=7 -->");
    assert_eq!(read::blockers(&reads), [7]);
    assert_eq!(
        read::part_line(&reads, &read::Part::own(1), REPO, &open),
        "#1 waits #7 (open)  t"
    );
    for bad in ["<!-- tehas:blocked by=7abc -->", "tehas:blocked by=07"] {
        let info = part(bad);
        assert!(read::blockers(&info).is_empty(), "{bad}");
        assert_eq!(
            read::part_line(&info, &read::Part::own(1), REPO, &open),
            "#1 held: its blocked marker does not read  t",
            "{bad}"
        );
    }
}

#[test]
fn follow_prints_a_line_once_and_errors_every_time() {
    let mut f = read::Follow::default();
    assert_eq!(f.take("T1 start #7"), Some("T1 start #7".into()));
    assert_eq!(
        f.take("T2 start #7"),
        None,
        "the same words at another time"
    );
    assert_eq!(f.take("T3 ERROR x"), Some("T3 ERROR x".into()));
    assert_eq!(f.take("T4 ERROR x"), Some("T4 ERROR x".into()));
    assert_eq!(f.take("T5 poll"), None);
    assert_eq!(f.take("==> refresh.log <=="), None);
    assert_eq!(
        read::line_time("2026-01-01T10:00:00Z start #7"),
        Some("2026-01-01T10:00:00Z")
    );
    assert_eq!(read::line_time("T1 start #7"), None);
    assert_eq!(
        read::mark_time(b"2026-01-01T10:00:00Z'; rm -rf ~\n"),
        "2026-01-01T10:00:00Z-"
    );
}

#[test]
fn only_dated_agent_image_tags_bound_an_era() {
    assert_eq!(
        read::image_eras(
            "260102-1000 2026-01-02 10:00:00 +0000 UTC\nlatest 2026-01-03 x\n2601-1 a b\n"
        ),
        ["2026-01-02T10:00:00Z 260102-1000"]
    );
}

#[test]
fn a_run_whose_time_does_not_read_is_an_error() {
    let bad = cycles(json!([{"kind": "work", "issue": 4, "started": "x", "ended": "y"}]));
    assert_eq!(bad.len(), 1);
    assert!(read::eras_report(&bad, &[]).is_err());
    assert_eq!(read::eras_report(&[], &[]), Ok(Vec::new()));
}

#[test]
fn eras_count_runs_prs_minutes_and_caps() {
    let work = cycles(json!([
        {"kind": "work", "issue": 1, "started": "2026-01-01T10:00:00Z",
         "ended": "2026-01-01T10:30:59Z", "pr": "u", "cap": "merge"},
        {"kind": "work", "issue": 2, "started": "2026-01-02T11:00:00Z",
         "ended": "2026-01-02T11:10:00Z"},
        {"kind": "work", "issue": 3, "started": "2026-01-02T12:00:00Z",
         "ended": "2026-01-02T12:20:00Z", "cap": "gate"},
        {"kind": "work", "issue": 4, "started": "2026-01-02T13:00:00Z",
         "ended": "2026-01-02T13:01:00Z", "status": 78},
        {"kind": "work", "issue": 5, "started": "2026-01-02T14:00:00Z",
         "ended": "2026-01-02T14:01:00Z", "outcome": "interrupted"}
    ]));
    assert_eq!(
        read::eras_report(&work, &["2026-01-02T00:00:00Z 260102-0000".to_owned()]).unwrap(),
        [
            "== 260102-0000: 2 runs, 0 PRs, median 20 min",
            "   caps: -=1 gate=1",
            "== before the first known image: 1 runs, 1 PRs, median 30 min",
            "   caps: merge=1",
        ]
    );
}

#[test]
fn a_refused_stop_is_one_whose_newest_work_run_was_refused_before_a_step() {
    let c = cycles(json!([
        {"kind": "work", "issue": 6, "outcome": "refused"},
        {"kind": "work", "issue": 6, "outcome": "parked", "progress": {"step": "develop"}},
        {"kind": "work", "issue": 7, "outcome": "parked", "progress": {"step": "develop"}},
        {"kind": "work", "issue": 7, "outcome": "refused", "progress": {"step": ""}},
        {"kind": "plan", "issue": 7, "outcome": "finished"},
        {"kind": "work", "issue": 8, "outcome": "refused", "progress": {"step": "gate"}}
    ]));
    let refused = read::refused(&c);
    assert_eq!(refused, ["7".to_owned()].into_iter().collect());
}

#[test]
fn the_last_runs_are_written_as_jq_wrote_them() {
    let c = cycles(json!([
        {"kind": "work", "issue": 6, "ended": "2026-01-01T00:00:00Z", "outcome": "a"},
        {"kind": "work", "issue": 6, "ended": "2026-01-02T00:00:00Z", "outcome": "done",
         "progress": {"step": "develop"}, "cap": "gate", "failureKind": "review", "provider": false},
        {"kind": "work", "issue": 6, "ended": "2026-01-03T00:00:00+02:00"},
        {"kind": "work", "issue": 6}
    ]));
    assert_eq!(
        read::last_runs(&c),
        [
            "2026-01-02T00:00:00Z done step=develop cap=gate kind=review provider=false",
            "2026-01-02T22:00:00Z null step=null cap=- kind=- provider=null",
            "null null step=null cap=- kind=- provider=null",
        ]
    );
    assert_eq!(read::last_end(&c), None);
    assert_eq!(
        read::last_end(&c[..3]).as_deref(),
        Some("2026-01-02T22:00:00Z")
    );
    assert!(read::last_runs(&[]).is_empty());
}

#[test]
fn history_lines_pass_through_as_tehas_printed_them() {
    let history = r#"{"api": 1, "runs": [{"kind": "refresh", "issue": 3, "x": [1]}]}"#;
    assert_eq!(
        read::cycle_lines(history).unwrap(),
        [r#"{"kind":"refresh","issue":3,"x":[1]}"#]
    );
    assert_eq!(read::cycle_lines(r#"{"api": 1}"#), Ok(Vec::new()));
    for bad in [
        r#"{"api": 2, "runs": []}"#,
        r#"{"api": 1, "runs": 3}"#,
        "no",
    ] {
        assert!(read::cycle_lines(bad).is_err(), "{bad}");
    }
}

/// A line of a kind industry does not know is not a run: its end does not
/// move where a person's label changes are read from.
#[test]
fn a_history_line_of_an_unknown_kind_is_not_a_run() {
    let c = cycles(json!([
        {"kind": "work", "issue": 4, "ended": "2026-11-01T10:00:00Z"},
        {"kind": "audit", "issue": 4, "ended": "2026-11-02T10:00:00Z"}
    ]));
    assert_eq!(c.len(), 1);
    assert_eq!(read::last_end(&c).as_deref(), Some("2026-11-01T10:00:00Z"));
}
