//! A factory's pull requests: which are its own, the prefixes kept by the
//! rule when the factory does not keep them itself, what a stuck one
//! reports, and the commands against a `gh` of the test's own.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;

use millwright::pulls::{
    Checks, Keeper, Linked, Note, Pull, Titles, ago, cap_of, checks_of, keep, keeper, stuck,
};
use serde_json::{Value, json};
use testing::{TestDir, write_exe};

const BOT: &str = "factory-bot[bot]";
const NEEDS: &str = "needs-human-attention";
const RUNNING: &str = "tehas:running";

fn names(l: &[&str]) -> Vec<String> {
    l.iter().map(|s| (*s).to_owned()).collect()
}

fn pull(number: u64, issue: u64, title: &str, labels: &[&str]) -> Pull {
    Pull {
        number,
        title: title.to_owned(),
        draft: true,
        head: format!("feature/issue-{issue}-a-word"),
        head_sha: format!("{number:040x}"),
        author: BOT.to_owned(),
        labels: Vec::new(),
        issues: vec![Linked {
            number: issue,
            labels: names(labels),
            stopped: None,
            notes: Vec::new(),
        }],
    }
}

/// A host that answers with `pulls`, keeps each write, and fails on `refuses`.
#[derive(Default)]
struct Host {
    pulls: Vec<Pull>,
    refuses: Option<u64>,
    writes: Mutex<Vec<(u64, String)>>,
}

impl Host {
    fn writes(&self) -> Vec<(u64, String)> {
        self.writes.lock().unwrap().clone()
    }
}

impl Titles for Host {
    fn pulls(&self, _repo: &str) -> Result<Vec<Pull>, String> {
        Ok(self.pulls.clone())
    }
    fn set_title(&self, _repo: &str, number: u64, title: &str) -> Result<(), String> {
        if self.refuses == Some(number) {
            return Err("gh api: HTTP 403".into());
        }
        self.writes.lock().unwrap().push((number, title.to_owned()));
        Ok(())
    }
}

fn host(pulls: Vec<Pull>) -> Host {
    Host {
        pulls,
        ..Host::default()
    }
}

#[test]
fn the_millwright_keeps_each_state_and_writes_only_what_differs() {
    let h = host(vec![
        pull(1, 11, "a", &[RUNNING]),
        pull(2, 12, "b", &[NEEDS]),
        pull(3, 13, "WIP: c", &[]),
        pull(4, 14, "HALT: d", &[NEEDS]),
        pull(5, 15, "e", &[]),
        pull(6, 16, "HALT: f", &[NEEDS, RUNNING]),
    ]);
    let lines = keep(&h, "o/r", BOT, Keeper::Millwright).unwrap();
    assert_eq!(
        h.writes(),
        vec![
            (1, "WIP: a".to_owned()),
            (2, "HALT: b".to_owned()),
            (3, "c".to_owned()),
            (6, "WIP: f".to_owned()),
        ]
    );
    assert_eq!(
        lines,
        vec![
            "titled #1 WIP: a",
            "titled #2 HALT: b",
            "titled #3 c",
            "titled #6 WIP: f"
        ]
    );
}

#[test]
fn a_factory_that_keeps_the_titles_gets_no_write_and_a_difference_is_only_said() {
    let h = host(vec![pull(1, 11, "WIP: a", &[]), pull(2, 12, "b", &[])]);
    let lines = keep(&h, "o/r", BOT, Keeper::Factory).unwrap();
    assert!(h.writes().is_empty());
    assert_eq!(lines, vec!["differs #1 a"]);
}

// tehas clears HALT from a pull request proven fine to merge, on what the
// labels here do not show. A bare title is that call, not a difference.
#[test]
fn a_factory_may_leave_stuck_off_a_pull_request_that_needs_a_person() {
    let h = host(vec![
        pull(1, 11, "a", &[NEEDS]),
        pull(2, 12, "WIP: b", &[NEEDS]),
    ]);
    let lines = keep(&h, "o/r", BOT, Keeper::Factory).unwrap();
    assert!(h.writes().is_empty());
    assert_eq!(lines, vec!["differs #2 HALT: b"]);
}

#[test]
fn a_persons_pull_request_is_never_touched() {
    let mut by_a_person = pull(1, 11, "a", &[NEEDS]);
    by_a_person.author = "someone".into();
    let mut by_hand = pull(2, 12, "b", &[NEEDS]);
    by_hand.head = "takeover/issue-12".into();
    let h = host(vec![by_a_person, by_hand]);
    assert_eq!(
        keep(&h, "o/r", BOT, Keeper::Millwright).unwrap(),
        Vec::<String>::new()
    );
    assert!(h.writes().is_empty());
}

#[test]
fn the_title_of_a_state_that_cannot_be_read_is_left_alone() {
    let mut p = pull(1, 11, "HALT: a", &[]);
    p.issues.clear();
    let mut other = pull(2, 12, "WIP: b", &[]);
    other.issues[0].number = 99;
    let h = host(vec![p, other]);
    assert_eq!(
        keep(&h, "o/r", BOT, Keeper::Millwright).unwrap(),
        vec![
            "left #1 it does not close issue #11",
            "left #2 it does not close issue #12"
        ]
    );
    assert!(h.writes().is_empty());
}

#[test]
fn a_failed_write_is_reported_and_holds_nothing() {
    let mut h = host(vec![pull(1, 11, "a", &[NEEDS]), pull(2, 12, "b", &[NEEDS])]);
    h.refuses = Some(1);
    assert_eq!(
        keep(&h, "o/r", BOT, Keeper::Millwright).unwrap(),
        vec!["failed #1 gh api: HTTP 403", "titled #2 HALT: b"]
    );
    assert_eq!(h.writes(), vec![(2, "HALT: b".to_owned())]);
}

#[test]
fn a_title_of_nothing_but_a_prefix_is_left_alone() {
    let h = host(vec![pull(1, 11, "WIP: ", &[])]);
    assert_eq!(
        keep(&h, "o/r", BOT, Keeper::Millwright).unwrap(),
        vec!["left #1 its title is only a prefix"]
    );
    assert!(h.writes().is_empty());
}

fn api(features: &[&str]) -> String {
    json!({"api": 1, "repo": "o/r", "features": features}).to_string()
}

#[test]
fn the_feature_says_who_keeps_the_titles() {
    assert_eq!(
        keeper(&api(&["status", "pr-title"]), "o/r"),
        Ok(Keeper::Factory)
    );
    assert_eq!(keeper(&api(&["status"]), "O/R"), Ok(Keeper::Millwright));
}

#[test]
fn features_that_cannot_be_read_are_an_error_so_no_title_is_written() {
    for answer in [
        String::new(),
        "not json".to_owned(),
        json!({"api": 2, "repo": "o/r", "features": []}).to_string(),
    ] {
        assert!(keeper(&answer, "o/r").is_err(), "{answer:?}");
    }
    let err = keeper(&api(&["status"]), "o/other").unwrap_err();
    assert!(err.contains("o/r"), "{err}");
}

#[test]
fn the_cap_comes_from_the_marker_or_the_factorys_own_words() {
    assert_eq!(
        cap_of(
            "<!-- pi-rukas:handoff issue=5 cap=lens-fix-reposition -->\ntext",
            5
        ),
        Some("lens-fix-reposition".to_owned())
    );
    assert_eq!(
        cap_of("<!-- pi-rukas:handoff issue=6 cap=x -->", 5),
        None,
        "another issue's marker"
    );
    assert_eq!(
        cap_of("<!-- pi-rukas:handoff issue=5 cap=none -->", 5),
        None
    );
    assert_eq!(
        cap_of(
            "Tehas cycle stopped. pi-rukas stopped on the cap `deadline`.",
            5
        ),
        Some("deadline".to_owned())
    );
    assert_eq!(cap_of("no cap here", 5), None);
}

#[test]
fn time_stopped_comes_from_the_label_event() {
    let at = |t: &str| chrono::DateTime::parse_from_rfc3339(t).unwrap().timestamp();
    let now = at("2026-10-31T16:20:07Z");
    assert_eq!(ago("2026-10-31T13:15:07Z", now).as_deref(), Some("3h5m"));
    assert_eq!(ago("2026-10-29T13:15:07Z", now).as_deref(), Some("2d3h"));
    assert_eq!(ago("2026-10-31T16:19:50Z", now).as_deref(), Some("0h0m"));
    assert_eq!(ago("2026-10-31T17:00:00Z", now), None, "not yet");
    assert_eq!(ago("not a time", now), None);
}

#[test]
fn a_stuck_pull_request_reports_its_cap_and_how_long_it_stopped() {
    let mut p = pull(7, 5, "HALT: a", &[NEEDS]);
    p.issues[0].stopped = Some("2026-10-31T13:15:07Z".into());
    p.issues[0].notes = vec![
        Note {
            author: BOT.into(),
            body: "<!-- pi-rukas:handoff issue=5 cap=old -->".into(),
        },
        Note {
            author: BOT.into(),
            body: "<!-- pi-rukas:handoff issue=5 cap=lens-fix-reposition -->".into(),
        },
        Note {
            author: "someone".into(),
            body: "<!-- pi-rukas:handoff issue=5 cap=forged -->".into(),
        },
    ];
    let now = chrono::DateTime::parse_from_rfc3339("2026-10-31T16:20:07Z")
        .unwrap()
        .timestamp();
    let running = pull(8, 6, "b", &[NEEDS, RUNNING]);
    let mut unread = pull(9, 7, "c", &[NEEDS]);
    unread.issues.clear();
    assert_eq!(
        stuck(
            &[p, running, unread, pull(10, 8, "d", &[])],
            BOT,
            now,
            |p| {
                assert_eq!(p.number, 7, "only a stuck one has its checks read");
                Checks::Failing
            }
        ),
        vec![
            "stuck #7 issue=5 cap=lens-fix-reposition draft=yes checks=failing since=2026-10-31T13:15:07Z for=3h5m HALT: a",
            "left #9 it does not close issue #7"
        ]
    );
}

#[test]
fn a_stuck_pull_request_with_no_cap_or_time_says_so_and_guesses_nothing() {
    let mut p = pull(7, 5, "a", &[NEEDS]);
    p.draft = false;
    assert_eq!(
        stuck(&[p], BOT, 0, |_| Checks::Unreadable),
        vec!["stuck #7 issue=5 cap=- draft=no checks=unreadable since=- for=- a"]
    );
}

fn run_of(status: &str, conclusion: Option<&str>) -> Value {
    json!({"status": status, "conclusion": conclusion})
}

fn runs(list: &[Value]) -> Value {
    json!({"total_count": list.len(), "check_runs": list})
}

fn statuses(state: &str, n: u64) -> Value {
    json!({"state": state, "total_count": n})
}

#[test]
fn checks_read_from_the_runs_and_the_statuses() {
    let done = run_of("completed", Some("success"));
    let skipped = run_of("completed", Some("skipped"));
    let failed = run_of("completed", Some("timed_out"));
    let going = run_of("in_progress", None);
    let none = statuses("pending", 0);
    assert_eq!(
        checks_of(&runs(&[done.clone(), skipped]), &none),
        Checks::Ok
    );
    assert_eq!(
        checks_of(&runs(&[done.clone(), failed.clone()]), &none),
        Checks::Failing
    );
    assert_eq!(
        checks_of(&runs(&[done.clone(), going]), &none),
        Checks::Pending
    );
    assert_eq!(
        checks_of(&runs(&[]), &none),
        Checks::None,
        "no status at all is not one that waits"
    );
    assert_eq!(
        checks_of(&runs(std::slice::from_ref(&done)), &statuses("failure", 1)),
        Checks::Failing
    );
    assert_eq!(
        checks_of(&runs(std::slice::from_ref(&done)), &statuses("pending", 2)),
        Checks::Pending
    );
    assert_eq!(checks_of(&runs(&[]), &statuses("success", 1)), Checks::Ok);
}

#[test]
fn checks_not_read_whole_are_unreadable_never_a_pass() {
    let done = run_of("completed", Some("success"));
    let none = statuses("pending", 0);
    let mut cut = runs(std::slice::from_ref(&done));
    cut["total_count"] = json!(150);
    assert_eq!(checks_of(&cut, &none), Checks::Unreadable);
    cut["check_runs"] = json!([run_of("completed", Some("failure"))]);
    assert_eq!(
        checks_of(&cut, &none),
        Checks::Failing,
        "a failure seen is a failure"
    );
    assert_eq!(
        checks_of(
            &json!({"message": "Resource not accessible by integration"}),
            &none
        ),
        Checks::Unreadable
    );
    assert_eq!(
        checks_of(&runs(std::slice::from_ref(&done)), &json!({})),
        Checks::Unreadable
    );
    assert_eq!(
        checks_of(&runs(&[json!({"conclusion": "success"})]), &none),
        Checks::Unreadable
    );
}

// The commands, with a `gh` that logs its arguments and what it reads,
// answers GraphQL from a file, and fails a write of the title `refused`.

fn answer() -> Value {
    let issue = |n: u64, labels: Value, stopped: Value, comments: Value| {
        json!({"number": n, "labels": {"nodes": labels},
            "timelineItems": {"nodes": stopped}, "comments": {"nodes": comments}})
    };
    json!({"data": {"repository": {"pullRequests": {"totalCount": 3, "nodes": [
        {"number": 7, "title": "a", "isDraft": true, "headRefName": "feature/issue-5-a",
         "author": {"__typename": "Bot", "login": "factory-bot"},
         "labels": {"nodes": []},
         "closingIssuesReferences": {"nodes": [issue(5,
            json!([{"name": NEEDS}]),
            json!([
                {"createdAt": "2026-10-30T10:00:00Z", "label": {"name": NEEDS}},
                {"createdAt": "2026-10-31T13:15:07Z", "label": {"name": NEEDS}},
                {"createdAt": "2026-10-31T13:16:00Z", "label": {"name": "other"}},
            ]),
            json!([{"author": {"__typename": "Bot", "login": "factory-bot"},
                    "body": "<!-- pi-rukas:handoff issue=5 cap=lens-fix-abort -->"}]),
         )]}},
        {"number": 8, "title": "WIP: b \"quoted\"", "isDraft": false, "headRefName": "feature/issue-6-b",
         "author": {"__typename": "Bot", "login": "factory-bot"},
         "labels": {"nodes": []},
         "closingIssuesReferences": {"nodes": [issue(6, json!([]), json!([]), json!([]))]}},
        {"number": 9, "title": "c", "isDraft": false, "headRefName": "feature/issue-7-c",
         "author": {"__typename": "User", "login": "factory-bot"},
         "labels": {"nodes": []},
         "closingIssuesReferences": {"nodes": [issue(7, json!([{"name": NEEDS}]), json!([]), json!([]))]}},
    ]}}}})
}

fn stub(name: &str, graphql: Option<&Value>) -> TestDir {
    stub_checks(name, graphql, None)
}

/// As [`stub`], and with `checks` the check runs and the status a head read
/// answers; without it that read fails as a 403 does.
fn stub_checks(name: &str, graphql: Option<&Value>, checks: Option<(&Value, &Value)>) -> TestDir {
    let dir = TestDir::new(&format!("industry-millwright-pulls-{name}"));
    let checks = match checks {
        Some((r, st)) => {
            std::fs::write(dir.join("runs.json"), r.to_string()).unwrap();
            std::fs::write(dir.join("status.json"), st.to_string()).unwrap();
            format!(
                "  *check-runs*) echo \"$*\" >>\"$d/reads\"; cat '{d}/runs.json' ;;\n  */status) echo \"$*\" >>\"$d/reads\"; cat '{d}/status.json' ;;\n",
                d = dir.display()
            )
        }
        None => "  *check-runs* | */status) echo 'HTTP 403' >&2; exit 1 ;;\n".to_owned(),
    };
    let read = match graphql {
        Some(a) => {
            std::fs::write(dir.join("answer.json"), a.to_string()).unwrap();
            format!("cat '{}/answer.json'", dir.display())
        }
        None => "echo 'GraphQL: no' >&2; exit 1".to_owned(),
    };
    let script = format!(
        "#!/bin/sh\nd='{d}'\ncase \"$*\" in\n  *graphql*) {read} ;;\n{checks}  *) echo \"$*\" >>\"$d/writes\"; cat >>\"$d/writes\"; echo >>\"$d/writes\"; echo '{{}}' ;;\nesac\n",
        d = dir.display()
    );
    let gh = dir.join("gh");
    write_exe(&gh, &script);
    dir
}

fn run(dir: &Path, args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_industry-millwright"))
        .args(args)
        .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A verb that stops early need not read its input.
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    child.wait_with_output().unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn writes(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("writes")).unwrap_or_default()
}

const TITLES: [&str; 6] = ["titles", "--repo", "o/r", "--login", BOT, "--api-stdin"];

#[test]
fn titles_writes_through_the_rest_endpoint() {
    let d = stub("writes", Some(&answer()));
    let o = run(&d, &TITLES, &api(&["status"]));
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(
        out(&o),
        "titled #7 HALT: a\ntitled #8 b \"quoted\"\n",
        "the third is by a person of the same name"
    );
    assert_eq!(
        writes(&d),
        "api -X PATCH repos/o/r/pulls/7 --input -\n{\"title\":\"HALT: a\"}\n\
         api -X PATCH repos/o/r/pulls/8 --input -\n{\"title\":\"b \\\"quoted\\\"\"}\n"
    );
}

#[test]
fn titles_with_the_feature_listed_writes_nothing() {
    let d = stub("feature", Some(&answer()));
    let o = run(&d, &TITLES, &api(&["status", "pr-title"]));
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(out(&o), "differs #8 b \"quoted\"\n");
    assert_eq!(writes(&d), "");
}

#[test]
fn titles_with_no_features_read_exits_3_and_writes_nothing() {
    let d = stub("no-features", Some(&answer()));
    let o = run(&d, &TITLES, "");
    assert_eq!(o.status.code(), Some(3), "{o:?}");
    assert_eq!(out(&o), "");
    assert_eq!(writes(&d), "");
}

#[test]
fn a_github_that_cannot_be_read_exits_2_and_writes_nothing() {
    let d = stub("unread", None);
    let o = run(&d, &TITLES, &api(&["status"]));
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert_eq!(writes(&d), "");
    let o = run(&d, &["stuck", "--repo", "o/r", "--login", BOT], "");
    assert_eq!(o.status.code(), Some(2), "{o:?}");
}

#[test]
fn a_refused_stuck_read_says_so_and_never_looks_clean() {
    let d = stub("refused", None);
    let o = run(&d, &["stuck", "--repo", "o/r", "--login", BOT], "");
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert_eq!(out(&o), "");
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(
        err, "industry-millwright: o/r: stuck: GitHub not read: gh api: exit 1: GraphQL: no\n",
        "one line: the repository, the read and the reason"
    );
}

#[test]
fn nothing_stuck_exits_0_with_no_output() {
    let none = json!({"data": {"repository": {"pullRequests": {"totalCount": 0, "nodes": []}}}});
    let d = stub("none", Some(&none));
    let o = run(&d, &["stuck", "--repo", "o/r", "--login", BOT], "");
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(out(&o), "");
    assert_eq!(String::from_utf8_lossy(&o.stderr), "");
}

#[test]
fn a_line_too_long_to_read_whole_is_not_read() {
    let mut a = answer();
    a["data"]["repository"]["pullRequests"]["totalCount"] = json!(101);
    let d = stub("long", Some(&a));
    let o = run(&d, &TITLES, &api(&["status"]));
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert_eq!(writes(&d), "");
}

#[test]
fn stuck_reads_the_time_of_the_newest_label_and_the_cap_and_writes_nothing() {
    let d = stub("stuck", Some(&answer()));
    let o = run(&d, &["stuck", "--repo", "o/r", "--login", BOT], "");
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    let text = out(&o);
    assert!(
        text.starts_with(
            "stuck #7 issue=5 cap=lens-fix-abort draft=yes checks=unreadable since=2026-10-31T13:15:07Z for="
        ),
        "{text}"
    );
    assert_eq!(text.lines().count(), 1, "{text}");
    assert_eq!(writes(&d), "");
}

#[test]
fn stuck_reads_the_checks_of_the_head_through_rest() {
    let mut a = answer();
    a["data"]["repository"]["pullRequests"]["nodes"][0]["headRefOid"] = json!("abc123");
    let r = runs(&[run_of("completed", Some("failure"))]);
    let d = stub_checks("checks", Some(&a), Some((&r, &statuses("pending", 0))));
    let o = run(&d, &["stuck", "--repo", "o/r", "--login", BOT], "");
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert!(out(&o).contains(" checks=failing "), "{}", out(&o));
    assert_eq!(
        std::fs::read_to_string(d.join("reads")).unwrap(),
        "api repos/o/r/commits/abc123/check-runs?per_page=100\napi repos/o/r/commits/abc123/status\n"
    );
    assert_eq!(writes(&d), "");
}

#[test]
fn a_refused_check_read_is_unreadable_and_the_line_still_prints() {
    let mut a = answer();
    a["data"]["repository"]["pullRequests"]["nodes"][0]["headRefOid"] = json!("abc123");
    let d = stub_checks("refused", Some(&a), None);
    let o = run(&d, &["stuck", "--repo", "o/r", "--login", BOT], "");
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert!(out(&o).contains(" checks=unreadable "), "{}", out(&o));
}

#[test]
fn a_login_that_is_not_one_stops_the_command() {
    let d = stub("login", Some(&answer()));
    for login in ["", "a b", "-x", "x[bot][bot]"] {
        let o = run(&d, &["stuck", "--repo", "o/r", "--login", login], "");
        assert_eq!(o.status.code(), Some(78), "{login:?}: {o:?}");
    }
    assert_eq!(writes(&d), "");
}

#[test]
fn a_bad_call_exits_64() {
    let d = stub("usage", Some(&answer()));
    for args in [
        vec!["titles", "--repo", "o/r"],
        vec!["stuck", "--login", BOT],
        vec!["stuck", "--repo", "bad", "--login", BOT],
        vec!["stuck", "--repo", "o/r", "--login", BOT, "12"],
    ] {
        let o = run(&d, &args, "");
        assert_eq!(o.status.code(), Some(64), "{args:?}: {o:?}");
    }
}
