//! Cycle findings: the coexistence check and the decision, pure, and the
//! pass with the factory, GitHub and the model as fakes.

use std::cell::RefCell;
use std::path::Path;

use chrono::{DateTime, Utc};
use engineer::findings::{
    self, Action, Done, FactoryReads, Hit, Proposal, Stopped, Target, Tracks, Why,
    factory_loop_held, names_repo,
};
use engineer::report;
use engineer::scoring::CycleApi;
use engineer::store::Store;
use factory_api::{LimitState, Status};
use millwright::file_issue::{self, Found, Tracker};
use model_client::{Prompt, Reply};
use serde_json::{Value, json};
use testing::TestDir;

const BUSY: &str = include_str!("../../../../vendor/tehas/api/status.busy.json");
/// The sample's limit runs until 2026-10-17T15:00:00Z.
const NOW: i64 = 1_792_242_000; // 2026-10-16T13:00:00Z

fn at(t: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(t, 0).unwrap()
}

/// The vendored busy status with its limit set to plan off.
fn held_status() -> Status {
    let mut s = Status::parse(BUSY).unwrap();
    s.limit.plan = Some(false);
    s
}

// --- factory_loop_held ---

#[test]
fn the_loop_is_held_only_under_a_live_plan_off_limit() {
    let s = held_status();
    assert_eq!(factory_loop_held(Some(&s), at(NOW)), Ok(()));
}

#[test]
fn every_doubt_refuses_with_its_reason() {
    assert_eq!(factory_loop_held(None, at(NOW)), Err(Why::NoStatus));
    type Change = Box<dyn Fn(&mut Status)>;
    let cases: Vec<(Change, Why)> = vec![
        (Box::new(|s| s.stale = true), Why::Stale),
        (Box::new(|s| s.limit.state = LimitState::None), Why::Cleared),
        (
            Box::new(|s| s.limit.state = LimitState::Expired),
            Why::Expired,
        ),
        (
            Box::new(|s| s.limit.state = LimitState::Unreadable),
            Why::Unreadable,
        ),
        (
            Box::new(|s| s.limit.state = LimitState::Unknown),
            Why::UnknownLimit,
        ),
        (Box::new(|s| s.limit.plan = Some(true)), Why::PlanOn),
        (Box::new(|s| s.limit.plan = None), Why::PlanUnsaid),
        (Box::new(|s| s.limit.until = None), Why::Lasts),
    ];
    for (change, why) in cases {
        let mut s = held_status();
        change(&mut s);
        assert_eq!(
            factory_loop_held(Some(&s), at(NOW)),
            Err(why.clone()),
            "{why}"
        );
    }
    // The vendored sample as it is lets the factory plan.
    let sample = Status::parse(BUSY).unwrap();
    assert_eq!(factory_loop_held(Some(&sample), at(NOW)), Err(Why::PlanOn));
    // Past its time.
    let until = held_status().limit.until.unwrap().timestamp();
    assert_eq!(
        factory_loop_held(Some(&held_status()), at(until)),
        Err(Why::PastUntil)
    );
}

// --- decide ---

fn proposal(title: &str) -> Proposal {
    Proposal {
        title: title.to_owned(),
        body: format!("The cycles show {title}."),
        component: "tehas".to_owned(),
        severity: "medium".to_owned(),
        search: title.to_owned(),
    }
}

fn hit(repo: &str, number: u64, open: bool, title: &str) -> Hit {
    Hit {
        repo: repo.to_owned(),
        number,
        open,
        title: title.to_owned(),
    }
}

const BACKLOG: &str = "acme/backlog";

fn components() -> Vec<String> {
    vec!["tehas".to_owned(), "pi".to_owned()]
}

fn stack() -> Vec<String> {
    vec!["acme/pi".to_owned()]
}

#[test]
fn at_most_three_are_filed_a_pass() {
    let ps: Vec<Proposal> = (1..=5).map(|n| proposal(&format!("finding {n}"))).collect();
    let hits = vec![Some(Vec::new()); 5];
    let got = findings::decide(&ps, &hits, BACKLOG, &components(), &stack(), 3);
    let filed = got
        .iter()
        .filter(|a| matches!(a, Action::File { .. }))
        .count();
    assert_eq!(filed, 3);
    assert!(matches!(&got[3], Action::Drop { why, .. } if why.contains("cap")));
}

#[test]
fn an_open_backlog_match_becomes_a_comment_and_a_closed_one_is_dropped() {
    let ps = vec![
        proposal("Docker pull times out"),
        proposal("Lint step fails"),
    ];
    let hits = vec![
        Some(vec![hit(BACKLOG, 12, true, "docker pull times out")]),
        Some(vec![hit("acme/tehas", 30, false, "Lint step fails!")]),
    ];
    let got = findings::decide(&ps, &hits, BACKLOG, &components(), &stack(), 3);
    assert_eq!(
        got[0],
        Action::Comment {
            proposal: 0,
            issue: 12
        }
    );
    assert!(matches!(&got[1], Action::Drop { why, .. } if why.contains("closed as acme/tehas#30")));
    // Open in a component's own tracker: tracked there, not filed again.
    let hits = vec![Some(vec![hit("acme/pi", 4, true, "Docker pull times out")])];
    let got = findings::decide(&ps[..1], &hits, BACKLOG, &components(), &stack(), 3);
    assert!(matches!(&got[0], Action::Drop { why, .. } if why.contains("open as acme/pi#4")));
}

#[test]
fn a_failed_search_an_unknown_component_or_a_twice_proposed_title_is_dropped() {
    let mut odd = proposal("Something");
    odd.component = "nope".to_owned();
    let ps = vec![proposal("A"), odd, proposal("B"), proposal("b")];
    let hits = vec![None, Some(vec![]), Some(vec![]), Some(vec![])];
    let got = findings::decide(&ps, &hits, BACKLOG, &components(), &stack(), 3);
    assert!(matches!(&got[0], Action::Drop { why, .. } if why.contains("search")));
    assert!(matches!(&got[1], Action::Drop { why, .. } if why.contains("not a component")));
    assert!(matches!(got[2], Action::File { .. }));
    assert!(matches!(&got[3], Action::Drop { why, .. } if why.contains("twice")));
}

#[test]
fn cross_project_only_when_another_stack_repository_is_named() {
    let mut other = proposal("The pi runner drops tools");
    other.body = "See Acme/Pi, which the cycles call.".to_owned();
    let mut own = proposal("Own repository");
    own.body = "Only acme/tehas, the factory's own.".to_owned();
    let ps = vec![other, own];
    let hits = vec![Some(vec![]), Some(vec![])];
    let got = findings::decide(&ps, &hits, BACKLOG, &components(), &stack(), 3);
    assert_eq!(
        got,
        vec![
            Action::File {
                proposal: 0,
                cross_project: true
            },
            Action::File {
                proposal: 1,
                cross_project: false
            },
        ]
    );
}

#[test]
fn a_stack_repository_is_named_only_whole() {
    for (text, named) in [
        ("see acme/tehas#4", true),
        ("See ACME/Tehas.", true),
        ("https://github.com/acme/tehas/issues/4", true),
        ("(acme/tehas)", true),
        ("acme/tehas-industry stopped", false),
        ("acme/tehas.io stopped", false),
        ("bigacme/tehas stopped", false),
        ("acme/tehas_two", false),
        ("nothing here", false),
    ] {
        assert_eq!(names_repo(text, "acme/tehas"), named, "{text}");
    }
}

#[test]
fn a_stack_repository_that_prefixes_the_own_one_is_not_cross_project() {
    // The factory is acme/tehas-industry; one component is acme/tehas.
    let mut own = proposal("Own repository");
    own.body = "Only acme/tehas-industry, the factory's own.".to_owned();
    let stack = vec!["acme/tehas".to_owned()];
    let got = findings::decide(&[own], &[Some(vec![])], BACKLOG, &components(), &stack, 3);
    assert_eq!(
        got,
        vec![Action::File {
            proposal: 0,
            cross_project: false
        }]
    );
}

#[test]
fn a_session_list_entry_reads_only_as_a_stopped_work_run() {
    let s = json!({"id": "work-7-1792240000", "kind": "work", "issue": 7,
        "ended": "2026-10-16T12:30:00Z", "outcome": "parked", "parkReason": "checks",
        "failureCause": "cargo test failed"});
    let got = Stopped::from_session(&s).unwrap();
    assert_eq!(got.issue, 7);
    assert_eq!(got.park_reason.as_deref(), Some("checks"));
    for change in [
        json!({"outcome": "merged"}),
        json!({"kind": "plan"}),
        json!({"ended": null}),
    ] {
        let mut v = s.clone();
        for (k, x) in change.as_object().unwrap() {
            v[k] = x.clone();
        }
        assert_eq!(Stopped::from_session(&v), None, "{change}");
    }
}

#[test]
fn the_answer_is_held_to_its_shape() {
    let ok = json!({"findings": [{"title": "t", "body": "b", "component": "tehas",
        "severity": "low", "search": "w"}]});
    assert_eq!(findings::parse(&ok.to_string()).unwrap().len(), 1);
    assert!(findings::parse("{}").is_err());
    let schema = findings::schema(&components());
    let p = &schema["properties"]["findings"]["items"]["properties"];
    assert_eq!(p["component"]["enum"], json!(["tehas", "pi"]));
    // The prompt asks for no label, and never names ready.
    let prompt = findings::prompt("acme", &[], &components());
    assert!(!prompt.contains("tehas:ready"));
}

// --- the pass, with fakes ---

struct FakeFactory {
    status: Option<Status>,
    stopped: Vec<Stopped>,
    down: bool,
    asked_since: RefCell<Vec<i64>>,
}

impl FakeFactory {
    fn held(stopped: Vec<Stopped>) -> FakeFactory {
        FakeFactory {
            status: Some(held_status()),
            stopped,
            down: false,
            asked_since: RefCell::new(Vec::new()),
        }
    }
}

impl CycleApi for FakeFactory {
    async fn session(&self, _id: &str) -> Result<Value, String> {
        Ok(json!({"logs": [{"file": "console", "size": 10}]}))
    }

    async fn log_tail(&self, _id: &str, _word: &str, _bytes: usize) -> Result<String, String> {
        Ok("error: docker pull timed out\n".to_owned())
    }
}

impl FactoryReads for FakeFactory {
    async fn status(&self) -> Result<Status, String> {
        self.status
            .clone()
            .ok_or("the gate did not answer".to_owned())
    }

    async fn stopped_since(&self, since: i64) -> Result<Vec<Stopped>, String> {
        self.asked_since.borrow_mut().push(since);
        if self.down {
            return Err("factory_sessions: connection refused".to_owned());
        }
        Ok(self.stopped.clone())
    }
}

fn stopped(n: u64, ended: i64) -> Stopped {
    Stopped {
        id: format!("work-{n}-{ended}"),
        issue: n,
        ended,
        outcome: "parked".to_owned(),
        failure_kind: Some("infra".to_owned()),
        cause: Some("docker pull timed out".to_owned()),
        park_reason: None,
    }
}

/// GitHub as the filing route reads and writes it, recording each write.
/// A search for a label answers with `open_findings` open issues.
#[derive(Default)]
struct FakeTracker {
    found: Vec<(String, Found)>,
    open_findings: usize,
    writes: RefCell<Vec<String>>,
}

impl Tracks for FakeTracker {
    type Tracker = FakeTracker;

    async fn tracker(&self) -> Result<&FakeTracker, String> {
        Ok(self)
    }
}

impl Tracker for FakeTracker {
    fn issues(&self, repo: &str, state: &str, search: &str, _: u32) -> Result<Vec<Found>, String> {
        if search.starts_with("label:") {
            assert_eq!((repo, state), (BACKLOG, "open"));
            return Ok((0..self.open_findings)
                .map(|n| Found {
                    number: 100 + n as u64,
                    state: "OPEN".to_owned(),
                    title: format!("finding {n}"),
                })
                .collect());
        }
        Ok(self
            .found
            .iter()
            .filter(|(r, _)| r == repo)
            .map(|(_, f)| f.clone())
            .collect())
    }

    fn label(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn create(
        &self,
        repo: &str,
        title: &str,
        _: &str,
        labels: &[String],
    ) -> Result<String, String> {
        self.writes
            .borrow_mut()
            .push(format!("new {repo} {title} {}", labels.join(",")));
        Ok(format!("https://example.test/{repo}/issues/1\n"))
    }

    fn comment(&self, repo: &str, issue: u64, _: &Path) -> Result<String, String> {
        self.writes
            .borrow_mut()
            .push(format!("comment {repo}#{issue}"));
        Ok(String::new())
    }

    fn repository(&self, _: &str) -> Result<String, String> {
        Ok("{}".to_owned())
    }
}

struct FakeModel {
    answer: Value,
    asked: RefCell<usize>,
}

impl Prompt for FakeModel {
    fn name(&self) -> &str {
        "fake"
    }

    async fn ask(&self, _ask: &str, _schema: Option<&Value>) -> Result<Reply, String> {
        *self.asked.borrow_mut() += 1;
        Ok(Reply {
            text: self.answer.to_string(),
            tokens: 50,
        })
    }
}

fn model(findings: Value) -> FakeModel {
    FakeModel {
        answer: json!({ "findings": findings }),
        asked: RefCell::new(0),
    }
}

fn filing() -> Result<file_issue::Settings, String> {
    file_issue::Settings::read(|k| {
        Some(
            match k {
                "MW_BACKLOG" => BACKLOG,
                "MW_COMPONENTS" => "tehas=acme/tehas pi=acme/pi",
                "MW_REPO" => "acme/tehas",
                "MW_FACTORY" => "tehas",
                "MW_INDUSTRY" => "industry",
                _ => return None,
            }
            .to_owned(),
        )
    })
}

fn target<'a>(api: &'a FakeFactory) -> Target<'a, FakeFactory> {
    Target {
        name: "tehas",
        repo: "acme/tehas",
        filing: filing(),
        api,
    }
}

fn store(dir: &TestDir) -> Store {
    Store::open(&dir.path().join("engineer.db")).unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn a_held_loop_is_read_and_findings_filed_with_industry_s_labels() {
    let dir = TestDir::new("engineer-findings-file");
    let mut s = store(&dir);
    let f = FakeFactory::held(vec![stopped(7, NOW - 600), stopped(8, NOW - 300)]);
    let gh = FakeTracker::default();
    let m = model(json!([
        {"title": "Docker pull times out", "body": "Both cycles stopped on it; see acme/pi.",
         "component": "tehas", "severity": "high", "search": "docker pull timeout"},
    ]));
    let d = findings::pass(&mut s, &target(&f), &gh, &m, 1_000_000, NOW)
        .await
        .unwrap();
    assert_eq!((d.read, d.filed, d.held.clone()), (2, 1, None), "{d:?}");
    assert_eq!(
        gh.writes.borrow().as_slice(),
        [
            "new acme/backlog Docker pull times out component:tehas,severity:high,from:millwright,untriaged,tehas:improvement,cross-project"
        ]
    );
    // The cursor moved to the last cycle read, with the record.
    assert_eq!(s.findings_cursor("tehas").unwrap(), Some(NOW - 300));
    let passes = s.findings_passes().unwrap();
    assert_eq!(passes.len(), 1);
    assert_eq!(passes[0].filed, 1);
    // The model's tokens count against the engineer's day.
    assert_eq!(s.spent(NOW.div_euclid(86_400)).unwrap(), 50);
}

#[tokio::test(flavor = "current_thread")]
async fn a_finding_open_in_the_backlog_is_commented_on() {
    let dir = TestDir::new("engineer-findings-comment");
    let mut s = store(&dir);
    let f = FakeFactory::held(vec![stopped(7, NOW - 600)]);
    let gh = FakeTracker {
        found: vec![(
            BACKLOG.to_owned(),
            Found {
                number: 21,
                state: "OPEN".to_owned(),
                title: "Docker pull times out".to_owned(),
            },
        )],
        ..FakeTracker::default()
    };
    let m = model(json!([
        {"title": "Docker pull times out", "body": "Again.", "component": "tehas",
         "severity": "high", "search": "docker pull"},
    ]));
    let d = findings::pass(&mut s, &target(&f), &gh, &m, 1_000_000, NOW)
        .await
        .unwrap();
    assert_eq!((d.filed, d.commented), (0, 1));
    assert_eq!(gh.writes.borrow().as_slice(), ["comment acme/backlog#21"]);
}

#[tokio::test(flavor = "current_thread")]
async fn a_factory_that_may_plan_or_does_not_answer_is_skipped() {
    for (status, why) in [
        (
            {
                let mut s = held_status();
                s.limit.plan = Some(true);
                Some(s)
            },
            Why::PlanOn,
        ),
        (None, Why::NoStatus),
    ] {
        let dir = TestDir::new("engineer-findings-skip");
        let mut s = store(&dir);
        let f = FakeFactory {
            status,
            ..FakeFactory::held(vec![stopped(7, NOW - 600)])
        };
        let gh = FakeTracker::default();
        let m = model(json!([]));
        let d = findings::pass(&mut s, &target(&f), &gh, &m, 1_000_000, NOW)
            .await
            .unwrap();
        assert_eq!(d.held, Some(why.to_string()));
        assert!(
            f.asked_since.borrow().is_empty(),
            "read a factory that may plan"
        );
        assert_eq!(*m.asked.borrow(), 0);
        assert_eq!(s.findings_cursor("tehas").unwrap(), None);
        assert_eq!(s.findings_passes().unwrap()[0].held, Some(why.to_string()));
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_factory_that_does_not_answer_keeps_its_cursor() {
    let dir = TestDir::new("engineer-findings-down");
    let mut s = store(&dir);
    let f = FakeFactory {
        down: true,
        ..FakeFactory::held(vec![])
    };
    let gh = FakeTracker::default();
    let m = model(json!([]));
    let e = findings::pass(&mut s, &target(&f), &gh, &m, 1_000_000, NOW)
        .await
        .unwrap_err();
    assert!(e.contains("connection refused"), "{e}");
    assert_eq!(s.findings_cursor("tehas").unwrap(), None);
    // The first read reaches back a day.
    assert_eq!(
        f.asked_since.borrow().as_slice(),
        [NOW - findings::FIRST_READ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn no_backlog_means_no_pass_and_a_status_line() {
    let dir = TestDir::new("engineer-findings-nobacklog");
    let mut s = store(&dir);
    let f = FakeFactory::held(vec![stopped(7, NOW - 600)]);
    let t = Target {
        filing: Err("file-issue needs MW_BACKLOG and MW_COMPONENTS in the settings".to_owned()),
        ..target(&f)
    };
    let gh = FakeTracker::default();
    let m = model(json!([]));
    let d = findings::pass(&mut s, &t, &gh, &m, 1_000_000, NOW)
        .await
        .unwrap();
    assert!(d.held.as_deref().unwrap().contains("MW_BACKLOG"), "{d:?}");
    assert!(f.asked_since.borrow().is_empty());
    let lines = report::findings_lines(
        &s.findings_passes().unwrap(),
        &["tehas".to_owned(), "other".to_owned()],
    );
    assert!(
        lines[0].starts_with("findings: tehas held at "),
        "{lines:?}"
    );
    assert!(lines[0].contains("nowhere to file"), "{lines:?}");
    assert_eq!(
        lines[1],
        "findings: other: no cycle findings: not in [engineer].factories, or the engineer has not run"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_spent_day_holds_the_pass() {
    let dir = TestDir::new("engineer-findings-spent");
    let mut s = store(&dir);
    s.spend(NOW.div_euclid(86_400), 500).unwrap();
    let f = FakeFactory::held(vec![stopped(7, NOW - 600)]);
    let gh = FakeTracker::default();
    let m = model(json!([]));
    let d = findings::pass(&mut s, &target(&f), &gh, &m, 500, NOW)
        .await
        .unwrap();
    assert!(d.held.as_deref().unwrap().contains("token limit"));
    assert_eq!(*m.asked.borrow(), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn a_full_backlog_holds_the_pass_and_a_near_full_one_files_fewer() {
    let dir = TestDir::new("engineer-findings-full");
    let mut s = store(&dir);
    let f = FakeFactory::held(vec![stopped(7, NOW - 600)]);
    let gh = FakeTracker {
        open_findings: findings::OPEN_MAX,
        ..FakeTracker::default()
    };
    let m = model(json!([]));
    let d = findings::pass(&mut s, &target(&f), &gh, &m, 1_000_000, NOW)
        .await
        .unwrap();
    assert!(
        d.held
            .as_deref()
            .unwrap()
            .contains("10 open tehas:improvement"),
        "{d:?}"
    );
    assert_eq!(*m.asked.borrow(), 0);
    // The cycles wait for room, as the factory's loop waited.
    assert_eq!(s.findings_cursor("tehas").unwrap(), None);

    let gh = FakeTracker {
        open_findings: findings::OPEN_MAX - 1,
        ..FakeTracker::default()
    };
    let m = model(json!([
        {"title": "One", "body": "b", "component": "tehas", "severity": "low", "search": "one"},
        {"title": "Two", "body": "b", "component": "tehas", "severity": "low", "search": "two"},
    ]));
    let d = findings::pass(&mut s, &target(&f), &gh, &m, 1_000_000, NOW)
        .await
        .unwrap();
    assert_eq!((d.filed, d.dropped), (1, 1), "{d:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn an_answer_off_the_shape_twice_moves_the_cursor_and_says_so() {
    let dir = TestDir::new("engineer-findings-offshape");
    let mut s = store(&dir);
    let f = FakeFactory::held(vec![stopped(7, NOW - 600)]);
    let gh = FakeTracker::default();
    let m = FakeModel {
        answer: json!({"nope": 1}),
        asked: RefCell::new(0),
    };
    let d = findings::pass(&mut s, &target(&f), &gh, &m, 1_000_000, NOW)
        .await
        .unwrap();
    assert_eq!(*m.asked.borrow(), 2);
    assert!(d.failed[0].contains("off the shape"), "{d:?}");
    assert!(gh.writes.borrow().is_empty());
    // Both answers are paid for, and the same cycles are not asked again.
    assert_eq!(s.spent(NOW.div_euclid(86_400)).unwrap(), 100);
    assert_eq!(s.findings_cursor("tehas").unwrap(), Some(NOW - 600));
}

#[test]
fn an_earlier_store_gains_the_findings_tables() {
    let dir = TestDir::new("engineer-findings-migrate");
    let path = dir.path().join("engineer.db");
    {
        let s = Store::open(&path).unwrap();
        drop(s);
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("DROP TABLE findings_cursors; DROP TABLE findings_passes;")
            .unwrap();
    }
    // Read only, a store without them has no passes rather than failing.
    assert!(
        Store::open_read(&path)
            .unwrap()
            .findings_passes()
            .unwrap()
            .is_empty()
    );
    let mut s = Store::open(&path).unwrap();
    s.record_findings("tehas", &Done::default(), Some(5), NOW)
        .unwrap();
    assert_eq!(s.findings_cursor("tehas").unwrap(), Some(5));
}
