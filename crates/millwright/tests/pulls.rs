//! A factory's pull requests: which are its own, the prefixes kept by the
//! rule, the proof that clears `HALT: `, what a stuck one reports, and the
//! commands against a fake GitHub of the test's own.

mod github_reach;

use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;

use millwright::pulls::{
    Checks, Linked, Note, Pull, Titles, ago, api_of, cap_of, checks_of, clean_head, fine_to_merge,
    keep, nothing_blocks, passed_review, stuck,
};
use serde_json::{Value, json};
use testing::TestDir;
use testing::fake_http::{Answer, Fake};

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
/// A REST read answers from `answers`, or `{}` for a path not there, and is
/// kept in `reads`.
#[derive(Default)]
struct Host {
    pulls: Vec<Pull>,
    refuses: Option<u64>,
    answers: BTreeMap<String, Result<Value, String>>,
    writes: Mutex<Vec<(u64, String)>>,
    reads: Mutex<Vec<String>>,
}

impl Host {
    fn writes(&self) -> Vec<(u64, String)> {
        self.writes.lock().unwrap().clone()
    }

    fn reads(&self) -> Vec<String> {
        self.reads.lock().unwrap().clone()
    }

    fn answer(mut self, path: &str, answer: Result<Value, &str>) -> Host {
        self.answers
            .insert(path.to_owned(), answer.map_err(str::to_owned));
        self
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
    fn get(&self, path: &str) -> Result<Value, String> {
        self.reads.lock().unwrap().push(path.to_owned());
        self.answers.get(path).cloned().unwrap_or(Ok(json!({})))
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
    let lines = keep(&h, "o/r", BOT).unwrap();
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
fn a_persons_pull_request_is_never_touched() {
    let mut by_a_person = pull(1, 11, "a", &[NEEDS]);
    by_a_person.author = "someone".into();
    let mut by_hand = pull(2, 12, "b", &[NEEDS]);
    by_hand.head = "takeover/issue-12".into();
    let h = host(vec![by_a_person, by_hand]);
    assert_eq!(keep(&h, "o/r", BOT).unwrap(), Vec::<String>::new());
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
        vec!["failed #1 gh api: HTTP 403", "titled #2 HALT: b"]
    );
    assert_eq!(h.writes(), vec![(2, "HALT: b".to_owned())]);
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

const PULL_PATH: &str = "repos/o/r/pulls/1";
const COMMENTS_PATH: &str = "repos/o/r/issues/1/comments?per_page=100";
const COMMIT_PATH: &str = "repos/o/r/commits/abc";
const HEAD_AT: &str = "2026-11-01T11:14:57Z";
const AFTER: &str = "2026-11-01T11:39:51Z";
const BEFORE: &str = "2026-11-01T10:47:50Z";

/// REST's answer for a pull request, with what says whether it merges.
fn merge_read(draft: bool, mergeable: Value, state: &str) -> Value {
    json!({"draft": draft, "mergeable": mergeable, "mergeable_state": state,
        "head": {"sha": "abc"}})
}

fn clean() -> Value {
    merge_read(false, json!(true), "clean")
}

/// A cycle's review comment by `by` at `at` that lists `findings`.
fn review(by: &str, at: &str, findings: &str) -> Value {
    json!({"user": {"login": by}, "created_at": at, "body": format!(
        "## Six-pass review, residual findings\n\n{findings}\n\n\
         <!-- pi-rukas:lens-residuals branch=b patch=p -->")})
}

fn commit() -> Value {
    json!({"commit": {"committer": {"date": HEAD_AT}}})
}

/// A host whose pull request #1 has `pull`, `comments` and the commit.
fn proving(pull: Value, comments: Value) -> Host {
    Host::default()
        .answer(PULL_PATH, Ok(pull))
        .answer(COMMENTS_PATH, Ok(comments))
        .answer(COMMIT_PATH, Ok(commit()))
}

#[test]
fn a_clean_pull_reviewed_since_its_head_with_nothing_high_is_fine() {
    let comments = json!([review(BOT, AFTER, "- [MEDIUM] a.rs:1 x\n- [LOW] a.rs:2 y")]);
    let h = proving(clean(), comments);
    assert_eq!(fine_to_merge(&h, "o/r", 1, BOT), Ok(true));
    assert_eq!(h.reads(), [PULL_PATH, COMMENTS_PATH, COMMIT_PATH]);
}

#[test]
fn a_pull_github_does_not_call_clean_is_not_fine_and_costs_one_read() {
    for pull in [
        merge_read(true, json!(true), "clean"),
        merge_read(false, json!(false), "clean"),
        merge_read(false, Value::Null, "unknown"),
        merge_read(false, json!(true), "blocked"),
        merge_read(false, json!(true), "unstable"),
        merge_read(false, json!(true), "dirty"),
        json!({"draft": false, "mergeable": true, "mergeable_state": "clean",
            "head": {"sha": "../x"}}),
        json!({}),
    ] {
        let h = Host::default().answer(PULL_PATH, Ok(pull.clone()));
        assert_eq!(fine_to_merge(&h, "o/r", 1, BOT), Ok(false), "{pull}");
        assert_eq!(h.reads().len(), 1, "{pull}");
    }
}

#[test]
fn a_review_must_prove_it_and_only_the_last_one_counts() {
    let low = review(BOT, AFTER, "- [LOW] a.rs:1 x");
    let high = review(BOT, AFTER, "- [HIGH] a.rs:1 x");
    let cases = [
        ("no comment", json!([])),
        (
            "a person's words",
            json!([{"user": {"login": "someone"}, "created_at": AFTER, "body": "lgtm"}]),
        ),
        ("a high", json!([high])),
        (
            "a critical",
            json!([review(BOT, AFTER, "- [CRITICAL] a.rs:1 x")]),
        ),
        (
            "a severity not known",
            json!([review(BOT, AFTER, "- [SEVERE] a.rs:1 x")]),
        ),
        ("clean, then a high", json!([low, high])),
        (
            "a marker only another account wrote",
            json!([review("someone", AFTER, "")]),
        ),
        (
            "a full page may hide the last",
            json!(vec![low.clone(); 100]),
        ),
        ("not a list", json!({"message": "Not Found"})),
    ];
    for (what, comments) in cases {
        let h = proving(clean(), comments);
        assert_eq!(fine_to_merge(&h, "o/r", 1, BOT), Ok(false), "{what}");
        assert_eq!(h.reads().len(), 2, "{what}: the commit is not read");
    }
    let h = proving(clean(), json!([high, low]));
    assert_eq!(
        fine_to_merge(&h, "o/r", 1, BOT),
        Ok(true),
        "a high a later round cleared is gone"
    );
}

#[test]
fn a_review_older_than_the_head_or_a_time_that_does_not_read_proves_nothing() {
    let h = proving(clean(), json!([review(BOT, BEFORE, "- [LOW] a.rs:1 x")]));
    assert_eq!(fine_to_merge(&h, "o/r", 1, BOT), Ok(false));
    let h = proving(clean(), json!([review(BOT, "yesterday", "")]));
    assert_eq!(fine_to_merge(&h, "o/r", 1, BOT), Ok(false));
    let h = proving(clean(), json!([review(BOT, AFTER, "")])).answer(COMMIT_PATH, Ok(json!({})));
    assert_eq!(fine_to_merge(&h, "o/r", 1, BOT), Ok(false));
}

#[test]
fn a_read_that_fails_is_no_answer() {
    let comments = json!([review(BOT, AFTER, "- [LOW] a.rs:1 x")]);
    let failing = [
        Host::default().answer(PULL_PATH, Err("HTTP 502")),
        proving(clean(), json!([])).answer(COMMENTS_PATH, Err("HTTP 502")),
        proving(clean(), comments).answer(COMMIT_PATH, Err("HTTP 502")),
    ];
    for h in failing {
        assert_eq!(fine_to_merge(&h, "o/r", 1, BOT), Err("HTTP 502".to_owned()));
    }
}

#[test]
fn the_parts_of_the_proof() {
    assert!(nothing_blocks("no findings"));
    assert!(nothing_blocks("- [LOW] a\n- [MEDIUM] b"));
    assert!(!nothing_blocks("- [LOW] a\n- [HIGH] b"));
    assert_eq!(clean_head(&clean()), Some("abc"));
    assert_eq!(clean_head(&merge_read(true, json!(true), "clean")), None);
    let upper = review("Factory-Bot[bot]", AFTER, "");
    assert_eq!(passed_review(&json!([upper]), BOT), Some(AFTER));
}

#[test]
fn halt_comes_off_a_pull_request_proven_fine_and_the_label_stays() {
    let mut h = proving(clean(), json!([review(BOT, AFTER, "- [LOW] a.rs:1 x")]));
    h.pulls = vec![pull(1, 11, "HALT: a", &[NEEDS])];
    assert_eq!(keep(&h, "o/r", BOT).unwrap(), vec!["titled #1 a"]);
    assert_eq!(h.writes(), vec![(1, "a".to_owned())]);
}

#[test]
fn halt_stays_on_open_high_findings_and_nothing_is_written() {
    let mut h = proving(clean(), json!([review(BOT, AFTER, "- [HIGH] a.rs:1 x")]));
    h.pulls = vec![pull(1, 11, "HALT: a", &[NEEDS])];
    assert_eq!(keep(&h, "o/r", BOT).unwrap(), Vec::<String>::new());
    assert!(h.writes().is_empty());
}

#[test]
fn a_running_cycle_is_wip_however_fine_the_pull_looks_and_asks_nothing() {
    let mut h = proving(clean(), json!([review(BOT, AFTER, "")]));
    h.pulls = vec![pull(1, 11, "WIP: a", &[RUNNING, NEEDS])];
    assert_eq!(keep(&h, "o/r", BOT).unwrap(), Vec::<String>::new());
    assert!(h.reads().is_empty());
}

#[test]
fn a_failed_proof_read_leaves_the_title_and_the_rest_go_on() {
    let mut h = Host::default().answer(PULL_PATH, Err("HTTP 502"));
    h.pulls = vec![pull(1, 11, "a", &[NEEDS]), pull(2, 12, "b", &[NEEDS])];
    assert_eq!(
        keep(&h, "o/r", BOT).unwrap(),
        vec![
            "left #1 its merge state was not read: HTTP 502",
            "titled #2 HALT: b"
        ]
    );
    assert_eq!(h.writes(), vec![(2, "HALT: b".to_owned())]);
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
        "PATCH /repos/o/r/pulls/7 {\"title\":\"HALT: a\"}\n\
         PATCH /repos/o/r/pulls/8 {\"title\":\"b \\\"quoted\\\"\"}\n"
    );
}

#[test]
fn titles_with_the_feature_listed_writes_all_the_same() {
    let d = stub("feature", Some(&answer()));
    let o = run(&d, &TITLES, &api(&["status", "pr-title"]));
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(out(&o), "titled #7 HALT: a\ntitled #8 b \"quoted\"\n");
}

#[test]
fn titles_takes_halt_off_through_rest_when_the_proof_holds() {
    let mut a = answer();
    a["data"]["repository"]["pullRequests"]["nodes"][0]["title"] = json!("HALT: a");
    let graphql = a.clone();
    let comments = json!([review(BOT, AFTER, "- [LOW] a.rs:1 x")]).to_string();
    let d = Stub {
        dir: github_reach::dir("industry-millwright-pulls-proof"),
        fake: github_reach::start(move |q| match q.path.as_str() {
            "/graphql" => github_reach::graphql(Some(&graphql)),
            "/repos/o/r/pulls/7" if q.method == "GET" => Answer::new(200, clean().to_string()),
            "/repos/o/r/issues/7/comments" => Answer::new(200, comments.clone()),
            "/repos/o/r/commits/abc" => Answer::new(200, commit().to_string()),
            _ => Answer::new(200, "{}"),
        }),
    };
    let o = run(&d, &TITLES, &api(&["status"]));
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(out(&o), "titled #7 a\ntitled #8 b \"quoted\"\n");
    assert_eq!(
        reads(&d),
        "GET /repos/o/r/pulls/7\n\
         GET /repos/o/r/issues/7/comments?per_page=100\n\
         GET /repos/o/r/commits/abc\n"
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
