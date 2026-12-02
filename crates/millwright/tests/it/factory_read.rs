//! What the tehas adapter makes of the answers it reads. What it makes of
//! GitHub's is tested on tehas's fake site, in `factory_board.rs`.

use factory_api::{History, HistoryLines, Status};
use millwright::factory::read;
use serde_json::{Value, json};

fn v(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

/// `tehas status --json` as tehas prints it, with `change` made to it.
fn status_text(change: impl FnOnce(&mut Value)) -> String {
    let mut s = v(include_str!(
        "../../../../vendor/tehas/api/status.quiet.json"
    ));
    change(&mut s);
    s.to_string()
}

/// A read status, as the adapter hands one to [`read::status_lines`].
fn status(change: impl FnOnce(&mut Value)) -> Status {
    Status::parse(&status_text(change)).unwrap()
}

/// Cycles of `tehas history --json` from its lines.
fn cycles(lines: Value) -> Vec<factory_api::Cycle> {
    read::cycles(&History::parse(&json!({"api": 1, "runs": lines}).to_string()).unwrap())
}

/// The factory's repository in these tests.
const REPO: &str = "acme/acme-web";

#[test]
fn free_is_the_tightest_known_room_and_never_below_zero() {
    let lines = |room: Value| read::status_lines(&status(|s| s["room"] = room));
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
        })),
        ["health warn a; b", "free 0", "waiting 2"]
    );
    assert_eq!(
        read::status_lines(&status(|s| s["stale"] = json!(true)))[0],
        "health stale"
    );
    assert_eq!(
        read::status_lines(&status(|_| {})),
        ["health pass", "free 0", "waiting 0"]
    );
    // An answer that does not read is no status: the read keeps it from
    // the lines, as the sweep takes it.
    for bad in [
        r#"{"state": "pass"}"#.to_owned(),
        status_text(|s| s["api"] = json!(2)),
        status_text(|s| {
            s.as_object_mut().unwrap().remove("stale");
        }),
        "not json".to_owned(),
    ] {
        assert!(Status::parse(&bad).is_err(), "{bad}");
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
    // The sweep's stop of 7 says so; a refusal before a later run is not
    // the stop, and with no history nothing is refused.
    let stops = ["stopped 6 U6".to_owned(), "stopped 7 U7".to_owned()];
    assert_eq!(
        read::mark_refused(&stops, &refused),
        ["stopped 6 U6", "stopped 7 U7 refused"]
    );
    let no_history = History::parse("no history")
        .map(|h| read::cycles(&h))
        .unwrap_or_default();
    assert_eq!(
        read::mark_refused(&stops, &read::refused(&no_history)),
        stops
    );
    // Over MCP the words are the lines of `industry-mcp refused`: a stop
    // whose newest run the sessions did not give says `not read` and does
    // not stay plain, for plain would read as a run that was not one.
    let unread: std::collections::HashSet<String> = ["6".to_owned()].into_iter().collect();
    assert_eq!(
        read::mark_words(&stops, &refused, &unread),
        ["stopped 6 U6 not read", "stopped 7 U7 refused"]
    );
    assert_eq!(
        read::mark_words(&stops, &refused, &std::collections::HashSet::new()),
        ["stopped 6 U6", "stopped 7 U7 refused"]
    );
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
        read::cycle_lines(&HistoryLines::parse(history).unwrap()),
        [r#"{"kind":"refresh","issue":3,"x":[1]}"#]
    );
    // tehas always gives `runs`: left out, null or not a list, the lines
    // do not read, as in `History::parse`.
    for bad in [
        r#"{"api": 1}"#,
        r#"{"api": 1, "runs": null}"#,
        r#"{"api": 2, "runs": []}"#,
        r#"{"api": 1, "runs": 3}"#,
        "no",
    ] {
        assert!(HistoryLines::parse(bad).is_err(), "{bad}");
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
