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
    read::cycles(&json!({"api": 1, "cycles": lines}).to_string())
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
    let list = "1. first #4\n  * second #5 and #6\n- #4 again\nnot a list #9\n2) no #8";
    assert_eq!(
        read::epic(&epic(json!([]), json!([]), list)).unwrap().1,
        ["4", "5", "6"]
    );
    let marked = json!([{"body": "<!-- tehas:blocked by=7,8 -->"}, {"body": "no marker"}]);
    assert_eq!(
        read::epic(&epic(json!([]), marked.clone(), list))
            .unwrap()
            .1,
        ["7", "8"]
    );
    assert_eq!(
        read::epic(&epic(json!([{"number": 3}]), marked, list))
            .unwrap()
            .1,
        ["3"]
    );
    assert!(read::epic(&v(r#"{"data":{"repository":{"issue":null}}}"#)).is_none());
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
    let line = |info: Value| read::part_line(&info, "1", REPO, &none);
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
        read::part_line(&json!({"data": {"repository": {}}}), "2", REPO, &none),
        "#2 not found"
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
    let line = |info: Value| read::part_line(&info, "1", REPO, &none);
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
        read::part_line(&reads, "1", REPO, &open),
        "#1 waits #7 (open)  t"
    );
    for bad in ["<!-- tehas:blocked by=7abc -->", "tehas:blocked by=07"] {
        let info = part(bad);
        assert!(read::blockers(&info).is_empty(), "{bad}");
        assert_eq!(
            read::part_line(&info, "1", REPO, &open),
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
        {"kind": "work", "issue": 6, "outcome": "parked", "step": "develop"},
        {"kind": "work", "issue": 7, "outcome": "parked", "step": "develop"},
        {"kind": "work", "issue": 7, "outcome": "refused", "step": ""},
        {"kind": "plan", "issue": 7, "outcome": "finished"},
        {"kind": "work", "issue": 8, "outcome": "refused", "step": "gate"}
    ]));
    let refused = read::refused(&c);
    assert_eq!(refused, ["7".to_owned()].into_iter().collect());
}

#[test]
fn the_last_runs_are_written_as_jq_wrote_them() {
    let c = cycles(json!([
        {"kind": "work", "issue": 6, "ended": "2026-01-01T00:00:00Z", "outcome": "a"},
        {"kind": "work", "issue": 6, "ended": "2026-01-02T00:00:00Z", "outcome": "done",
         "step": "develop", "cap": "gate", "failureKind": "review", "provider": false},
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
    let history = r#"{"api": 1, "cycles": [{"kind": "refresh", "issue": 3, "x": [1]}]}"#;
    assert_eq!(
        read::cycle_lines(history).unwrap(),
        [r#"{"kind":"refresh","issue":3,"x":[1]}"#]
    );
    assert_eq!(read::cycle_lines(r#"{"api": 1}"#), Ok(Vec::new()));
    for bad in [
        r#"{"api": 2, "cycles": []}"#,
        r#"{"api": 1, "cycles": 3}"#,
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
