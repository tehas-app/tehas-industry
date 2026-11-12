//! A factory's pull requests: which are its own, the state labels and the
//! old title prefixes kept by the rule, what a stuck one reports, and the
//! commands against a fake GitHub of the test's own.

mod github_reach;

use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;

use millwright::pulls::{
    Checks, Linked, Note, Pull, Titles, ago, api_of, cap_of, checks_of, keep, stuck,
};
use serde_json::{Value, json};
use testing::TestDir;
use testing::fake_http::{Answer, Fake};

const BOT: &str = "factory-bot[bot]";
const NEEDS: &str = "needs-human-attention";
const RUNNING: &str = "tehas:running";
const AWAITING: &str = "tehas:awaiting-merge";
const REFRESHING: &str = "tehas:refreshing";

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

/// As [`pull`], with `on_pull` the labels on the pull request itself.
fn labelled(number: u64, issue: u64, title: &str, labels: &[&str], on_pull: &[&str]) -> Pull {
    let mut p = pull(number, issue, title, labels);
    p.labels = names(on_pull);
    p
}

/// A host that answers with `pulls`, keeps each write as a line, and fails
/// every write to `refuses`.
#[derive(Default)]
struct Host {
    pulls: Vec<Pull>,
    refuses: Option<u64>,
    writes: Mutex<Vec<String>>,
}

impl Host {
    fn writes(&self) -> Vec<String> {
        self.writes.lock().unwrap().clone()
    }

    fn write(&self, number: u64, line: String) -> Result<(), String> {
        if self.refuses == Some(number) {
            return Err("gh api: HTTP 403".into());
        }
        self.writes.lock().unwrap().push(line);
        Ok(())
    }
}

impl Titles for Host {
    fn pulls(&self, _repo: &str) -> Result<Vec<Pull>, String> {
        Ok(self.pulls.clone())
    }
    fn set_title(&self, _repo: &str, number: u64, title: &str) -> Result<(), String> {
        self.write(number, format!("title #{number} {title}"))
    }
    fn add_label(&self, _repo: &str, number: u64, label: &str) -> Result<(), String> {
        self.write(number, format!("add #{number} {label}"))
    }
    fn remove_label(&self, _repo: &str, number: u64, label: &str) -> Result<(), String> {
        self.write(number, format!("remove #{number} {label}"))
    }
}

fn host(pulls: Vec<Pull>) -> Host {
    Host {
        pulls,
        ..Host::default()
    }
}

#[test]
fn each_pull_request_gets_its_issues_state_label() {
    let h = host(vec![
        pull(1, 11, "a", &[RUNNING]),
        pull(2, 12, "b", &[NEEDS]),
        pull(3, 13, "c", &[AWAITING]),
        pull(4, 14, "d", &[]),
        pull(5, 15, "e", &[NEEDS, RUNNING]),
    ]);
    let lines = keep(&h, "o/r", BOT).unwrap();
    assert_eq!(
        h.writes(),
        vec![
            format!("add #1 {RUNNING}"),
            format!("add #2 {NEEDS}"),
            format!("add #3 {AWAITING}"),
            format!("add #5 {RUNNING}"),
        ]
    );
    assert_eq!(
        lines,
        vec![
            format!("labelled #1 {RUNNING}"),
            format!("labelled #2 {NEEDS}"),
            format!("labelled #3 {AWAITING}"),
            format!("labelled #5 {RUNNING}"),
        ]
    );
}

#[test]
fn a_state_that_moved_on_takes_the_old_label_off_and_leaves_others() {
    let h = host(vec![
        labelled(1, 11, "a", &[AWAITING], &[RUNNING, "bug"]),
        labelled(2, 12, "b", &[], &[NEEDS, AWAITING]),
        labelled(3, 13, "c", &[NEEDS], &[NEEDS, "bug"]),
    ]);
    keep(&h, "o/r", BOT).unwrap();
    assert_eq!(
        h.writes(),
        vec![
            format!("remove #1 {RUNNING}"),
            format!("add #1 {AWAITING}"),
            format!("remove #2 {NEEDS}"),
            format!("remove #2 {AWAITING}"),
        ],
        "#3 is right already, and `bug` is never touched"
    );
}

#[test]
fn a_refresh_alone_adds_nothing_beside_its_own_label() {
    let h = host(vec![labelled(1, 11, "a", &[NEEDS], &[REFRESHING, NEEDS])]);
    keep(&h, "o/r", BOT).unwrap();
    assert_eq!(h.writes(), vec![format!("remove #1 {NEEDS}")]);
}

#[test]
fn an_old_prefix_comes_off_the_title() {
    let h = host(vec![
        pull(1, 11, "WIP: a", &[]),
        pull(2, 12, "HALT: STUCK: b", &[]),
        pull(3, 13, "fix WIP: c", &[]),
    ]);
    assert_eq!(
        keep(&h, "o/r", BOT).unwrap(),
        vec!["titled #1 a", "titled #2 b"]
    );
    assert_eq!(h.writes(), vec!["title #1 a", "title #2 b"]);
}

#[test]
fn a_persons_pull_request_is_never_touched() {
    let mut by_a_person = pull(1, 11, "HALT: a", &[NEEDS]);
    by_a_person.author = "someone".into();
    let mut by_hand = pull(2, 12, "b", &[NEEDS]);
    by_hand.head = "takeover/issue-12".into();
    let h = host(vec![by_a_person, by_hand]);
    assert_eq!(keep(&h, "o/r", BOT).unwrap(), Vec::<String>::new());
    assert!(h.writes().is_empty());
}

#[test]
fn a_state_that_cannot_be_read_is_left_alone() {
    let mut p = pull(1, 11, "HALT: a", &[]);
    p.issues.clear();
    let mut other = pull(2, 12, "WIP: b", &[]);
    other.issues[0].number = 99;
    let h = host(vec![p, other]);
    assert_eq!(
        keep(&h, "o/r", BOT).unwrap(),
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
        keep(&h, "o/r", BOT).unwrap(),
        vec![
            "failed #1 gh api: HTTP 403".to_owned(),
            format!("labelled #2 {NEEDS}")
        ]
    );
    assert_eq!(h.writes(), vec![format!("add #2 {NEEDS}")]);
}

#[test]
fn a_title_of_nothing_but_a_prefix_is_left_alone() {
    let h = host(vec![pull(1, 11, "WIP: ", &[])]);
    assert_eq!(
        keep(&h, "o/r", BOT).unwrap(),
        vec!["left #1 its title is only a prefix"]
    );
    assert!(h.writes().is_empty());
}

fn api(features: &[&str]) -> String {
    json!({"api": 1, "repo": "o/r", "features": features}).to_string()
}

#[test]
fn a_factory_that_lists_pr_title_still_gets_the_rule() {
    assert_eq!(api_of(&api(&["status", "pr-title"]), "o/r"), Ok(()));
    assert_eq!(api_of(&api(&["status"]), "O/R"), Ok(()));
}

#[test]
fn an_api_that_cannot_be_read_is_an_error_so_no_title_is_written() {
    for answer in [
        String::new(),
        "not json".to_owned(),
        json!({"api": 2, "repo": "o/r", "features": []}).to_string(),
    ] {
        assert!(api_of(&answer, "o/r").is_err(), "{answer:?}");
    }
    let err = api_of(&api(&["status"]), "o/other").unwrap_err();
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

struct Stub {
    dir: TestDir,
    fake: Fake,
}

fn stub(name: &str, graphql: Option<&Value>) -> Stub {
    stub_checks(name, graphql, None)
}

/// As [`stub`], and with `checks` the check runs and the status a head read
/// answers; without it that read fails as a 403 does.
fn stub_checks(name: &str, graphql: Option<&Value>, checks: Option<(&Value, &Value)>) -> Stub {
    let graphql = graphql.cloned();
    let checks = checks.map(|(r, st)| (r.clone(), st.clone()));
    Stub {
        dir: github_reach::dir(&format!("industry-millwright-pulls-{name}")),
        fake: github_reach::start(move |a| {
            if a.path == "/graphql" {
                return github_reach::graphql(graphql.as_ref());
            }
            let read = a.path.contains("/check-runs") || a.path.ends_with("/status");
            match (&checks, read) {
                (Some((r, _)), true) if a.path.contains("/check-runs") => {
                    Answer::new(200, r.to_string())
                }
                (Some((_, st)), true) => Answer::new(200, st.to_string()),
                (None, true) => Answer::new(403, r#"{"message":"Resource not accessible"}"#),
                _ => Answer::new(200, "{}"),
            }
        }),
    }
}

fn run(d: &Stub, args: &[&str], stdin: &str) -> Output {
    let mut child = github_reach::reach(
        &mut Command::new(env!("CARGO_BIN_EXE_industry-millwright")),
        &d.dir,
        &d.fake,
    )
    .args(args)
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

fn writes(d: &Stub) -> String {
    github_reach::writes(&d.fake)
}

/// The reads that are not GraphQL, as `METHOD path`, one per line.
fn reads(d: &Stub) -> String {
    d.fake
        .seen()
        .iter()
        .filter(|a| a.method == "GET")
        .map(|a| format!("{}\n", a.line()))
        .collect()
}

const TITLES: [&str; 6] = ["titles", "--repo", "o/r", "--login", BOT, "--api-stdin"];

#[test]
fn titles_labels_and_strips_through_the_rest_endpoints() {
    let d = stub("writes", Some(&answer()));
    let o = run(&d, &TITLES, &api(&["status"]));
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(
        out(&o),
        format!("labelled #7 {NEEDS}\ntitled #8 b \"quoted\"\n"),
        "the third is by a person of the same name"
    );
    assert_eq!(
        writes(&d),
        format!(
            "POST /repos/o/r/issues/7/labels {{\"labels\":[\"{NEEDS}\"]}}\n\
             PATCH /repos/o/r/pulls/8 {{\"title\":\"b \\\"quoted\\\"\"}}\n"
        )
    );
}

#[test]
fn titles_takes_a_stale_state_label_off_through_rest() {
    let mut a = answer();
    a["data"]["repository"]["pullRequests"]["nodes"][1]["labels"] =
        json!({"nodes": [{"name": AWAITING}]});
    let d = stub("unlabel", Some(&a));
    let o = run(&d, &TITLES, &api(&["status"]));
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(
        out(&o),
        format!("labelled #7 {NEEDS}\nunlabelled #8 {AWAITING}\ntitled #8 b \"quoted\"\n")
    );
    assert!(
        writes(&d).contains("DELETE /repos/o/r/issues/8/labels/tehas%3Aawaiting-merge"),
        "{}",
        writes(&d)
    );
    assert_eq!(
        reads(&d),
        "",
        "the rule reads nothing beside the GraphQL page"
    );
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
        err, "industry-millwright: o/r: stuck: GitHub not read: GraphQL: no\n",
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
        reads(&d),
        "GET /repos/o/r/commits/abc123/check-runs?per_page=100\nGET /repos/o/r/commits/abc123/status\n"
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
