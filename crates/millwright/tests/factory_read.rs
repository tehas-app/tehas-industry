//! What the tehas adapter makes of the answers it reads.

use millwright::factory::read;
use serde_json::{Value, json};

fn v(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

#[test]
fn free_is_the_tightest_known_room_and_never_below_zero() {
    let lines = |room: Value| {
        read::status_lines(&json!({"api": 1, "state": "pass", "reasons": [], "room": room}))
            .unwrap()
    };
    assert_eq!(
        lines(json!({"cycles": 3, "slice": 2, "limit": 1}))[1],
        "free 1"
    );
    assert_eq!(
        lines(json!({"cycles": 3, "slice": 1, "refreshes": 2}))[1],
        "free 0"
    );
    assert_eq!(lines(json!({"slice": null, "cycles": 4}))[1], "free 4");
    assert_eq!(lines(json!(null))[1], "free 0");
    assert_eq!(
        read::status_lines(
            &json!({"api": 1, "state": "pass", "reasons": ["a"], "demand": {"waiting": 2}})
        )
        .unwrap(),
        ["health pass a", "free 0", "waiting 2"]
    );
    assert!(
        read::status_lines(&json!({"state": "pass"})).is_err(),
        "no api is no status"
    );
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
    let probe = "fs /h/tehas 10 90 /\nfs /var/lib/docker 10 90 /\nplace 5 /h\nfs /srv 20 90 /srv\n";
    assert_eq!(
        read::disk_lines(probe, "7"),
        ["disk / 10 90 7", "disk /srv 20 90 7"]
    );
}

#[test]
fn the_merge_counts_are_the_three_count_lines() {
    let lines: Vec<String> = [
        "waiting 3 41,42",
        "merged 0 -",
        "left 1 9",
        "merge #41 issue=7",
    ]
    .map(String::from)
    .into();
    assert_eq!(
        read::merge_counts(&lines),
        ["merges waiting 3", "merges merged 0", "merges left 1"]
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
            "closedByPullRequestsReferences": {"nodes": closing}}}}})
    };
    let none = Default::default();
    let line = |info: Value| read::part_line(&info, "1", &none);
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
        line(part("CLOSED", &["tehas:next"], json!([]))),
        "#1 done  t"
    );
    assert_eq!(
        read::part_line(&json!({"data": {"repository": {}}}), "2", &none),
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
    assert!(read::eras_report(&[json!({"started": "x", "ended": "y"})], &[]).is_err());
    assert_eq!(read::eras_report(&[], &[]), Ok(Vec::new()));
}
