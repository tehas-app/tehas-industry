//! Cycle findings: the decision, pure, and the pass with the factory and
//! the model as fakes, and GitHub on tehas's fake site: the backlog's open
//! findings counted, the backlog and the components searched, and the
//! findings filed and commented on in the backlog (I4 slice 12).

use std::cell::RefCell;
use std::sync::Arc;

use engineer::findings::{
    self, Action, Done, FactoryReads, Hit, Proposal, Stopped, Target, names_repo,
};
use engineer::scoring::CycleApi;
use engineer::store::Store;
use engineer::{Said, report};
use factory_api::mcp::{Session, SessionDetail, SessionLog};
use millwright::file_issue;
use model_client::{Prompt, Reply};
use serde_json::{Value, json};
use tehas_ports::fake::{Fault, Op, TicketsOp, World, Wrote};
use tehas_ports::{At, Body, CloseReason, Mark, MarkName, Pool, Site, State, TicketKey, Write};
use testing::TestDir;

use crate::sites;

const NOW: i64 = 1_792_242_000; // 2026-10-16T13:00:00Z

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
    let read = |v: &Value| serde_json::from_value::<Session>(v.clone()).unwrap();
    let got = Stopped::from_session(&read(&s)).unwrap();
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
        assert_eq!(Stopped::from_session(&read(&v)), None, "{change}");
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
    stopped: Vec<Stopped>,
    down: bool,
    asked_since: RefCell<Vec<i64>>,
}

impl FakeFactory {
    fn with(stopped: Vec<Stopped>) -> FakeFactory {
        FakeFactory {
            stopped,
            down: false,
            asked_since: RefCell::new(Vec::new()),
        }
    }
}

impl CycleApi for FakeFactory {
    async fn session(&self, _id: &str) -> Result<SessionDetail, String> {
        Ok(SessionDetail {
            logs: vec![SessionLog {
                file: Some("console".to_owned()),
            }],
            ..SessionDetail::default()
        })
    }

    async fn log_tail(&self, _id: &str, _word: &str, _bytes: usize) -> Result<String, String> {
        Ok("error: docker pull timed out\n".to_owned())
    }
}

impl FactoryReads for FakeFactory {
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

/// The backlog's world: `open` open findings, and beside them a closed one
/// and an open issue that is no finding, which are not counted.
fn backlog_world(open: usize) -> World {
    let mut w = sites::world(NOW).named(BACKLOG);
    let finding = Mark::State(State::Proposal);
    for n in 1..=open as u64 {
        w = w.ticket(n, |t| {
            t.title(&format!("finding {n}")).mark(finding.clone())
        });
    }
    let n = open as u64;
    w = w.ticket(n + 1, |t| {
        t.title("done")
            .mark(finding.clone())
            .closed(CloseReason::Done)
    });
    w.ticket(n + 2, |t| t.title("a bug"))
}

/// The backlog's site, with `open` open findings.
fn backlog(open: usize) -> Arc<dyn Site> {
    sites::site(&backlog_world(open))
}

/// The components' repositories, each a world of its own with one issue:
/// tehas's holds an open one on pulling images, pi's a closed one on a
/// lint step.
fn components_sites() -> Vec<(String, Arc<dyn Site>)> {
    let tehas = sites::world(NOW)
        .named("acme/tehas")
        .ticket(30, |t| t.title("Image pulls hang"));
    let pi = sites::world(NOW)
        .named("acme/pi")
        .ticket(4, |t| t.title("Lint step fails").closed(CloseReason::Done));
    vec![
        ("acme/tehas".to_owned(), sites::site(&tehas)),
        ("acme/pi".to_owned(), sites::site(&pi)),
    ]
}

fn target<'a>(api: &'a FakeFactory) -> Target<'a, FakeFactory> {
    with_backlog(api, backlog(0))
}

fn with_backlog(api: &FakeFactory, site: Arc<dyn Site>) -> Target<'_, FakeFactory> {
    Target {
        name: "tehas",
        repo: "acme/tehas",
        filing: filing(),
        backlog: Some(site),
        components: components_sites(),
        api,
    }
}

/// The writes `w` holds.
fn writes(w: &World) -> Vec<Write> {
    w.wrote()
        .into_iter()
        .map(|Wrote { what, .. }| what)
        .collect()
}

fn project(label: &str) -> Mark {
    Mark::Project(MarkName::new(label).unwrap())
}

fn store(dir: &TestDir) -> Store {
    Store::open(&dir.path().join("engineer.db")).unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn stopped_cycles_are_read_and_findings_filed_with_industry_s_labels() {
    let dir = TestDir::new("engineer-findings-file");
    let mut s = store(&dir);
    let f = FakeFactory::with(vec![stopped(7, NOW - 600), stopped(8, NOW - 300)]);
    let m = model(json!([
        {"title": "Docker pull times out", "body": "Both cycles stopped on it; see acme/pi.",
         "component": "tehas", "severity": "high", "search": "docker pull timeout"},
    ]));
    let w = backlog_world(0);
    let d = findings::pass(
        &mut s,
        &with_backlog(&f, sites::site(&w)),
        &m,
        1_000_000,
        NOW,
        &Said::default(),
    )
    .await
    .unwrap();
    assert_eq!((d.read, d.filed, d.held.clone()), (2, 1, None), "{d:?}");
    let filed: Vec<_> = writes(&w)
        .into_iter()
        .filter_map(|x| match x {
            Write::FileTicket(new) => Some(new),
            _ => None,
        })
        .collect();
    assert_eq!(filed.len(), 1, "{:?}", writes(&w));
    assert_eq!(filed[0].title, "Docker pull times out");
    assert_eq!(
        filed[0].marks,
        [
            project("component:tehas"),
            project("severity:high"),
            project("from:millwright"),
            project("untriaged"),
            Mark::State(State::Proposal),
            project("cross-project"),
        ]
    );
    let Body::Text(text) = &filed[0].text else {
        panic!("a summed text")
    };
    assert!(
        text.starts_with("Both cycles stopped on it; see acme/pi.\n\n---\nFiled by the cycle findings of tehas (industry)."),
        "{text}"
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
    let f = FakeFactory::with(vec![stopped(7, NOW - 600)]);
    let w = backlog_world(0).ticket(21, |t| t.title("Docker pull times out"));
    let m = model(json!([
        {"title": "Docker pull times out", "body": "Again.", "component": "tehas",
         "severity": "high", "search": "docker pull"},
    ]));
    let d = findings::pass(
        &mut s,
        &with_backlog(&f, sites::site(&w)),
        &m,
        1_000_000,
        NOW,
        &Said::default(),
    )
    .await
    .unwrap();
    assert_eq!((d.filed, d.commented), (0, 1), "{d:?}");
    assert_eq!(
        writes(&w),
        [Write::TicketNote {
            ticket: TicketKey::Number(std::num::NonZeroU64::new(21).unwrap()),
            body: Body::Text("Seen again by the cycle findings of tehas:\n\nAgain.".to_owned()),
            markers: Vec::new(),
        }]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_finding_tracked_in_a_component_s_repository_is_not_filed() {
    let dir = TestDir::new("engineer-findings-component");
    let mut s = store(&dir);
    let f = FakeFactory::with(vec![stopped(7, NOW - 600)]);
    let w = backlog_world(0);
    let m = model(json!([
        {"title": "Image pulls hang", "body": "Again.", "component": "tehas",
         "severity": "high", "search": "image pulls"},
        {"title": "Lint step fails", "body": "Again.", "component": "pi",
         "severity": "low", "search": "lint step"},
    ]));
    let d = findings::pass(
        &mut s,
        &with_backlog(&f, sites::site(&w)),
        &m,
        1_000_000,
        NOW,
        &Said::default(),
    )
    .await
    .unwrap();
    assert_eq!((d.filed, d.commented, d.dropped), (0, 0, 2), "{d:?}");
    assert!(writes(&w).is_empty(), "{:?}", writes(&w));
}

#[tokio::test(flavor = "current_thread")]
async fn a_search_that_fails_files_nothing_and_says_it_once() {
    let dir = TestDir::new("engineer-findings-search-fails");
    let mut s = store(&dir);
    let f = FakeFactory::with(vec![stopped(7, NOW - 600)]);
    let w = backlog_world(0);
    let m = model(json!([
        {"title": "One", "body": "b", "component": "tehas", "severity": "low", "search": "one"},
    ]));
    let site = sites::faulty(&w, Op::Tickets(TicketsOp::Search), Fault::Timeout);
    let said = Said::default();
    let d = findings::pass(&mut s, &with_backlog(&f, site), &m, 1_000_000, NOW, &said)
        .await
        .unwrap();
    assert_eq!((d.filed, d.dropped), (0, 1), "{d:?}");
    assert!(
        d.failed[0].starts_with("search: acme/backlog: the search: "),
        "{d:?}"
    );
    assert!(writes(&w).is_empty());
    assert_eq!(said.take().len(), 1);
    // The cycles were read: the cursor moves.
    assert_eq!(s.findings_cursor("tehas").unwrap(), Some(NOW - 600));
}

#[tokio::test(flavor = "current_thread")]
async fn a_component_the_app_cannot_reach_is_said_once_and_its_proposals_are_not_searched() {
    // pi's repository answers as one the App is not installed on, or not
    // granted: its token is not minted, `Forbidden`. (No installation is
    // `NotFound`, which the binary's `check` meets on GitHub's stand-in.)
    {
        let fault = Fault::Forbidden;
        let dir = TestDir::new("engineer-findings-unreached");
        let mut s = store(&dir);
        let f = FakeFactory::with(vec![stopped(7, NOW - 600)]);
        let w = backlog_world(0);
        let m = model(json!([
            {"title": "Docker pull times out", "body": "Both.", "component": "tehas",
             "severity": "high", "search": "docker pull"},
            {"title": "Lint step fails", "body": "Again.", "component": "pi",
             "severity": "low", "search": "lint step"},
            {"title": "Runner drops tools", "body": "Again.", "component": "pi",
             "severity": "low", "search": "runner tools"},
        ]));
        let pi = sites::world(NOW)
            .named("acme/pi")
            .ticket(4, |t| t.title("Lint step fails").closed(CloseReason::Done));
        let mut t = with_backlog(&f, sites::site(&w));
        t.components = vec![
            components_sites().remove(0),
            (
                "acme/pi".to_owned(),
                sites::faulty(&pi, Op::Tickets(TicketsOp::Search), fault),
            ),
        ];
        let d = findings::pass(&mut s, &t, &m, 1_000_000, NOW, &Said::default())
            .await
            .unwrap();
        // Said once, named, for the pass.
        assert_eq!(d.notices.len(), 1, "{fault:?}: {d:?}");
        assert!(
            d.notices[0].starts_with("component pi (acme/pi) not searched this pass: the search: "),
            "{d:?}"
        );
        // pi's proposals are not searched, never filed as if nothing held
        // them; tehas's is searched where it can be and filed.
        assert_eq!(d.filed, 1, "{d:?}");
        let not: Vec<&String> = d
            .failed
            .iter()
            .filter(|l| l.starts_with("not searched: "))
            .collect();
        assert_eq!(not.len(), 2, "{d:?}");
        assert!(
            not[0]
                .starts_with("not searched: Lint step fails: component pi's repository acme/pi: "),
            "{d:?}"
        );
        let titles: Vec<String> = writes(&w)
            .into_iter()
            .filter_map(|x| match x {
                Write::FileTicket(new) => Some(new.title),
                _ => None,
            })
            .collect();
        assert_eq!(titles, ["Docker pull times out"], "{fault:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_filing_whose_answer_was_lost_is_never_filed_again() {
    for applied in [true, false] {
        let dir = TestDir::new("engineer-findings-lost");
        let mut s = store(&dir);
        let f = FakeFactory::with(vec![stopped(7, NOW - 600)]);
        let w = backlog_world(0);
        let m = model(json!([
            {"title": "One", "body": "b", "component": "tehas", "severity": "low", "search": "one"},
        ]));
        let lost = Fault::TimeoutMaybe { applied };
        let site = sites::faulty(&w, Op::Tickets(TicketsOp::File), lost);
        let d = findings::pass(
            &mut s,
            &with_backlog(&f, site),
            &m,
            1_000_000,
            NOW,
            &Said::default(),
        )
        .await
        .unwrap();
        let filed = writes(&w)
            .iter()
            .filter(|x| matches!(x, Write::FileTicket(_)))
            .count();
        assert_eq!(filed, usize::from(applied), "{applied}");
        if applied {
            // Found among the backlog's newest open issues: filed.
            assert_eq!(d.filed, 1, "{d:?}");
            assert!(d.failed.is_empty(), "{d:?}");
        } else {
            assert_eq!(d.filed, 0, "{d:?}");
            assert!(d.failed[0].contains("it may have been filed"), "{d:?}");
        }
        assert_eq!(s.findings_cursor("tehas").unwrap(), Some(NOW - 600));
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_factory_that_does_not_answer_keeps_its_cursor() {
    let dir = TestDir::new("engineer-findings-down");
    let mut s = store(&dir);
    let f = FakeFactory {
        down: true,
        ..FakeFactory::with(vec![])
    };
    let m = model(json!([]));
    let e = findings::pass(&mut s, &target(&f), &m, 1_000_000, NOW, &Said::default())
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
    let f = FakeFactory::with(vec![stopped(7, NOW - 600)]);
    let t = Target {
        filing: Err("file-issue needs MW_BACKLOG and MW_COMPONENTS in the settings".to_owned()),
        ..target(&f)
    };
    let m = model(json!([]));
    let d = findings::pass(&mut s, &t, &m, 1_000_000, NOW, &Said::default())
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
    let f = FakeFactory::with(vec![stopped(7, NOW - 600)]);
    let m = model(json!([]));
    let d = findings::pass(&mut s, &target(&f), &m, 500, NOW, &Said::default())
        .await
        .unwrap();
    assert!(d.held.as_deref().unwrap().contains("token limit"));
    assert_eq!(*m.asked.borrow(), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn a_full_backlog_holds_the_pass_and_a_near_full_one_files_fewer() {
    let dir = TestDir::new("engineer-findings-full");
    let mut s = store(&dir);
    let f = FakeFactory::with(vec![stopped(7, NOW - 600)]);
    let m = model(json!([]));
    let full = with_backlog(&f, backlog(findings::OPEN_MAX));
    let d = findings::pass(&mut s, &full, &m, 1_000_000, NOW, &Said::default())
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

    // Past the bound the list is cut: more than the most, held too.
    let past = with_backlog(&f, backlog(findings::OPEN_MAX + 1));
    let d = findings::pass(&mut s, &past, &m, 1_000_000, NOW, &Said::default())
        .await
        .unwrap();
    assert!(
        d.held
            .as_deref()
            .unwrap()
            .contains("more than 10 open tehas:improvement"),
        "{d:?}"
    );
    assert_eq!(*m.asked.borrow(), 0);
    assert_eq!(s.findings_cursor("tehas").unwrap(), None);

    let m = model(json!([
        {"title": "One", "body": "b", "component": "tehas", "severity": "low", "search": "one"},
        {"title": "Two", "body": "b", "component": "tehas", "severity": "low", "search": "two"},
    ]));
    let near = with_backlog(&f, backlog(findings::OPEN_MAX - 1));
    let d = findings::pass(&mut s, &near, &m, 1_000_000, NOW, &Said::default())
        .await
        .unwrap();
    assert_eq!((d.filed, d.dropped), (1, 1), "{d:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_spent_or_slow_backlog_fails_the_pass_with_one_report() {
    let dir = TestDir::new("engineer-findings-backlog-down");
    let mut s = store(&dir);
    let f = FakeFactory::with(vec![stopped(7, NOW - 600)]);
    let spent = Fault::Spent {
        pool: Pool::Calls,
        until: At::new(NOW + 60),
    };
    for fault in [spent, Fault::Timeout] {
        let m = model(json!([]));
        let site = sites::faulty(&backlog_world(0), Op::Tickets(TicketsOp::List), fault);
        let said = Said::default();
        let e = findings::pass(&mut s, &with_backlog(&f, site), &m, 1_000_000, NOW, &said)
            .await
            .unwrap_err();
        assert!(e.contains("acme/backlog: the open findings: "), "{e}");
        assert_eq!(said.take().len(), 1);
        assert_eq!(*m.asked.borrow(), 0);
        assert_eq!(s.findings_cursor("tehas").unwrap(), None);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_answer_off_the_shape_twice_moves_the_cursor_and_says_so() {
    let dir = TestDir::new("engineer-findings-offshape");
    let mut s = store(&dir);
    let f = FakeFactory::with(vec![stopped(7, NOW - 600)]);
    let m = FakeModel {
        answer: json!({"nope": 1}),
        asked: RefCell::new(0),
    };
    let d = findings::pass(&mut s, &target(&f), &m, 1_000_000, NOW, &Said::default())
        .await
        .unwrap();
    assert_eq!(*m.asked.borrow(), 2);
    assert!(d.failed[0].contains("off the shape"), "{d:?}");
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
