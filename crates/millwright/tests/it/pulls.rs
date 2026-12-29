//! A factory's pull requests: which are its own, the state marks and the
//! old title prefixes kept by the rule, what a stuck one reports, on
//! tehas's fake site as the operator reads and writes them (I4 slice 16),
//! and the commands' own failures.

use crate::unreached;

use std::io::Write as _;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

use millwright::Said;
use millwright::{
    Checks, PULLS_MAX, ago, api_of, cap_of, checks_of, exit, factorys, keep, overlap, overlap_line,
    stale, stale_read, stuck_of,
};
use port_site::testing::Hosts;
use serde_json::json;
use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, IdentityOp, Op, World};

use crate::seam;
use tehas_ports::{
    AccountKind, At, ChangeHappened, Check, CheckStatus, Conclusion, Happened, Mark, MarkName,
    Outcome, Overall, Passing, Pool, Sent, Site, Standing, State, Write,
};

const BOT: &str = "factory[bot]";
const NEEDS: Mark = Mark::State(State::NeedsPerson);
const RUNNING: Mark = Mark::State(State::Running);
const AWAITING: Mark = Mark::State(State::AwaitingMerge);
const REFRESHING: Mark = Mark::State(State::Refreshing);

/// A state mark as the lines name it.
fn label(m: &Mark) -> String {
    match m {
        m if *m == NEEDS => "needs-human-attention".into(),
        m if *m == RUNNING => "tehas:running".into(),
        m if *m == AWAITING => "tehas:awaiting-merge".into(),
        other => format!("{other:?}"),
    }
}

fn bug() -> Mark {
    Mark::Project(MarkName::new("bug").unwrap())
}

/// acme/web, with alice a person who may write. The world's own account,
/// `factory`, is the factory's.
fn world() -> World {
    World::new()
        .named("acme/web")
        .with_account("alice", AccountKind::Person, Standing::Write)
}

/// The factory's pull request `n` from issue `issue`'s cycle branch,
/// closing it; the issue carrying `on_issue`, the pull request `on_pull`.
fn pull(w: World, n: u64, issue: u64, title: &str, on_issue: &[Mark], on_pull: &[Mark]) -> World {
    let w = w.ticket(issue, |t| on_issue.iter().fold(t, |t, m| t.mark(m.clone())));
    w.change(n, &format!("feature/issue-{issue}-a-word"), |c| {
        on_pull
            .iter()
            .fold(c.title(title).closes(issue), |c, m| c.mark(m.clone()))
    })
}

fn site(w: &World) -> Arc<dyn Site> {
    Arc::new(FakeSite::new(w))
}

/// What `titles` does on `site` as the factory `login`.
async fn titles_as(site: &Arc<dyn Site>, login: &str) -> Result<Vec<String>, String> {
    let said = Said::default();
    let f = factorys(site, &said, login).await?;
    Ok(keep(site, &said, &f).await)
}

async fn titles(site: &Arc<dyn Site>) -> Vec<String> {
    titles_as(site, BOT).await.unwrap()
}

/// What the world took, one line a write.
fn writes(w: &World) -> Vec<String> {
    w.wrote()
        .into_iter()
        .map(|w| match w.what {
            Write::MarkChange { no, mark } => format!("mark #{} {}", no.get(), label(&mark)),
            Write::UnmarkChange { no, mark } => format!("unmark #{} {}", no.get(), label(&mark)),
            Write::EditChange { no, title, .. } => {
                format!("title #{} {}", no.get(), title.unwrap_or_default())
            }
            other => format!("{other:?}"),
        })
        .collect()
}

/// A cycle of tehas 2.4 works on `lean/issue-<n>`. A person's branch that only looks like it,
/// and one of words after the number, are no cycle's.
#[tokio::test(flavor = "current_thread")]
async fn a_lean_cycle_s_pull_request_gets_its_issues_state_mark() {
    let w = world()
        .ticket(11, |t| t.mark(NEEDS))
        .ticket(12, |t| t.mark(NEEDS))
        .change(1, "lean/issue-11", |c| c.title("a").closes(11))
        .change(2, "lean/issue-12-b", |c| c.title("b").closes(12));
    titles(&site(&w)).await;
    assert_eq!(writes(&w), ["mark #1 needs-human-attention"]);
}

#[tokio::test(flavor = "current_thread")]
async fn each_pull_request_gets_its_issues_state_mark() {
    let w = world();
    let w = pull(w, 1, 11, "a", &[RUNNING], &[]);
    let w = pull(w, 2, 12, "b", &[NEEDS], &[]);
    let w = pull(w, 3, 13, "c", &[AWAITING], &[]);
    let w = pull(w, 4, 14, "d", &[], &[]);
    let w = pull(w, 5, 15, "e", &[NEEDS, RUNNING], &[]);
    let lines = titles(&site(&w)).await;
    assert_eq!(
        writes(&w),
        [
            "mark #1 tehas:running",
            "mark #2 needs-human-attention",
            "mark #3 tehas:awaiting-merge",
            "mark #5 tehas:running",
        ]
    );
    assert_eq!(
        lines,
        [
            "labelled #1 tehas:running",
            "labelled #2 needs-human-attention",
            "labelled #3 tehas:awaiting-merge",
            "labelled #5 tehas:running",
        ]
    );
    // Brought to the rule, a second pass writes nothing.
    assert!(titles(&site(&w)).await.is_empty());
    assert_eq!(writes(&w).len(), 4);
}

#[tokio::test(flavor = "current_thread")]
async fn a_state_that_moved_on_takes_the_old_mark_off_and_leaves_others() {
    let w = world();
    let w = pull(w, 1, 11, "a", &[AWAITING], &[RUNNING, bug()]);
    let w = pull(w, 2, 12, "b", &[], &[NEEDS, AWAITING]);
    let w = pull(w, 3, 13, "c", &[NEEDS], &[NEEDS, bug()]);
    let lines = titles(&site(&w)).await;
    assert_eq!(
        writes(&w),
        [
            "unmark #1 tehas:running",
            "mark #1 tehas:awaiting-merge",
            "unmark #2 needs-human-attention",
            "unmark #2 tehas:awaiting-merge",
        ],
        "#3 is right already, and `bug` is never touched"
    );
    assert_eq!(
        lines,
        [
            "unlabelled #1 tehas:running",
            "labelled #1 tehas:awaiting-merge",
            "unlabelled #2 needs-human-attention",
            "unlabelled #2 tehas:awaiting-merge",
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_refresh_alone_adds_nothing_beside_its_own_mark() {
    let w = pull(world(), 1, 11, "a", &[NEEDS], &[REFRESHING, NEEDS]);
    titles(&site(&w)).await;
    assert_eq!(writes(&w), ["unmark #1 needs-human-attention"]);
}

#[tokio::test(flavor = "current_thread")]
async fn an_old_prefix_comes_off_the_title() {
    let w = world();
    let w = pull(w, 1, 11, "WIP: a", &[], &[]);
    let w = pull(w, 2, 12, "HALT: STUCK: b \"quoted\"", &[], &[]);
    let w = pull(w, 3, 13, "fix WIP: c", &[], &[]);
    assert_eq!(
        titles(&site(&w)).await,
        ["titled #1 a", "titled #2 b \"quoted\""]
    );
    assert_eq!(writes(&w), ["title #1 a", "title #2 b \"quoted\""]);
    // Each write is the operator's.
    assert!(w.wrote().iter().all(|w| w.by.login.as_str() == "operator"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_persons_pull_request_is_never_touched() {
    let w = world()
        .ticket(11, |t| t.mark(NEEDS))
        .ticket(12, |t| t.mark(NEEDS))
        // A person's from a cycle's branch, and the factory's from a
        // branch of no cycle.
        .change(1, "feature/issue-11-a", |c| {
            c.title("HALT: a").author("alice").closes(11)
        })
        .change(2, "takeover/issue-12", |c| c.title("b").closes(12));
    assert!(titles(&site(&w)).await.is_empty());
    assert!(w.wrote().is_empty());
}

/// The factory is told by its account's kind and id: a person's login
/// reads that person's pull requests, and a login of no account of its
/// kind stops the read before anything is written.
#[tokio::test(flavor = "current_thread")]
async fn the_factorys_login_names_an_account_of_its_kind() {
    let w = pull(world(), 1, 11, "WIP: a", &[], &[]).change(2, "feature/issue-11-b", |c| {
        c.title("WIP: b").author("alice").closes(11)
    });
    let s = site(&w);
    for login in ["nobody", "nobody[bot]", "factory", "alice[bot]"] {
        let got = titles_as(&s, login).await;
        assert!(got.is_err(), "{login}: {got:?}");
    }
    assert!(w.wrote().is_empty());
    assert_eq!(titles_as(&s, "alice").await.unwrap(), ["titled #2 b"]);
    assert_eq!(titles_as(&s, BOT).await.unwrap(), ["titled #1 a"]);
}

#[tokio::test(flavor = "current_thread")]
async fn a_state_that_cannot_be_read_is_left_alone() {
    let w = world()
        .ticket(11, |t| t.mark(NEEDS))
        .ticket(99, |t| t.mark(NEEDS))
        .change(1, "feature/issue-11-a", |c| c.title("HALT: a"))
        .change(2, "feature/issue-12-b", |c| c.title("WIP: b").closes(99));
    assert_eq!(
        titles(&site(&w)).await,
        [
            "left #1 it does not close issue #11",
            "left #2 it does not close issue #12"
        ]
    );
    assert!(w.wrote().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn a_failed_write_is_reported_and_the_rest_go_on() {
    let w = pull(world(), 1, 11, "a", &[NEEDS], &[]);
    let w = pull(w, 2, 12, "b", &[NEEDS], &[]);
    let s: Arc<dyn Site> = Arc::new(
        Faulty::new(FakeSite::new(&w))
            .on(Op::CodeHost(CodeHostOp::MarkChange), Fault::Forbidden)
            .times(1),
    );
    assert_eq!(
        titles(&s).await,
        [
            "failed #1 this actor may not do this",
            "labelled #2 needs-human-attention"
        ]
    );
    assert_eq!(writes(&w), ["mark #2 needs-human-attention"]);
}

/// An old prefix that a public repository does not let off is left and not
/// failed; where the facts do not say that it is public, the write failed.
#[tokio::test(flavor = "current_thread")]
async fn a_title_refused_on_a_public_repository_is_left() {
    let w = pull(world(), 1, 11, "WIP: a", &[], &[]);
    let refused = || {
        Faulty::new(FakeSite::new(&w)).on(Op::CodeHost(CodeHostOp::EditChange), Fault::Forbidden)
    };
    let s: Arc<dyn Site> = Arc::new(refused());
    assert_eq!(
        titles(&s).await,
        ["left #1 its title: the repository is public"]
    );
    let s: Arc<dyn Site> =
        Arc::new(refused().on(Op::CodeHost(CodeHostOp::Facts), Fault::Forbidden));
    assert_eq!(titles(&s).await, ["failed #1 this actor may not do this"]);
    assert!(w.wrote().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn a_title_of_nothing_but_a_prefix_is_left_alone() {
    let w = pull(world(), 1, 11, "WIP: ", &[], &[]);
    assert_eq!(
        titles(&site(&w)).await,
        ["left #1 its title is only a prefix"]
    );
    assert!(w.wrote().is_empty());
}

/// A read that fails stops `titles` before any write.
#[tokio::test(flavor = "current_thread")]
async fn a_read_that_fails_writes_nothing() {
    let w = pull(world(), 1, 11, "WIP: a", &[NEEDS], &[]);
    let spent = Fault::Spent {
        pool: Pool::Priced,
        until: At::new(2_000_000),
    };
    for (op, fault) in [
        (Op::Board(tehas_ports::fake::BoardOp::OpenChanges), spent),
        (
            Op::Identity(tehas_ports::fake::IdentityOp::AccountByLogin),
            Fault::Timeout,
        ),
    ] {
        let s: Arc<dyn Site> = Arc::new(Faulty::new(FakeSite::new(&w)).on(op, fault));
        assert!(titles_as(&s, BOT).await.is_err(), "{op:?}");
    }
    assert!(w.wrote().is_empty());
}

fn api(features: &[&str]) -> String {
    json!({"api": 1, "repo": "o/r", "features": features}).to_string()
}

#[test]
fn a_factory_with_any_features_gets_the_rule() {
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

// `stuck` on tehas's fake site.

/// 2026-10-31T13:15:07Z, when issue 5 stopped last.
const STOPPED: i64 = 1_793_452_507;

fn at(t: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(t).unwrap().timestamp()
}

/// The factory's pull request 7 of issue 5, which stopped twice, the
/// second time at [`STOPPED`]; the factory said its cap twice, and alice
/// forged a third.
fn stopped(w: World) -> World {
    let w = w.ticket(5, |t| {
        t.mark(NEEDS)
            .event(
                Happened::Marked(NEEDS),
                Some("factory"),
                Some(At::new(STOPPED - 86_400)),
            )
            .event(
                Happened::Marked(NEEDS),
                Some("factory"),
                Some(At::new(STOPPED)),
            )
            .event(
                Happened::Marked(RUNNING),
                Some("factory"),
                Some(At::new(STOPPED + 60)),
            )
            .comment("factory", "<!-- pi-rukas:handoff issue=5 cap=old -->")
            .comment(
                "factory",
                "<!-- pi-rukas:handoff issue=5 cap=lens-fix-reposition -->",
            )
            .comment("alice", "<!-- pi-rukas:handoff issue=5 cap=forged -->")
    });
    w.change(7, "feature/issue-5-a-word", |c| {
        c.title("HALT: a").closes(5)
    })
}

async fn stuck(site: &Arc<dyn Site>, now: i64) -> Vec<String> {
    stuck_of(site, &Said::default(), BOT, now).await.unwrap()
}

/// Nothing stuck is no line and a read that succeeded, so the verb exits
/// 0 with nothing on stdout: not 2, which says GitHub was not read, and
/// no line that reads as a stop.
#[tokio::test(flavor = "current_thread")]
async fn nothing_stuck_exits_0_with_no_output() {
    for w in [
        world(),
        pull(world(), 7, 5, "a", &[RUNNING], &[]),
        world().change(9, "feature/issue-7-c", |c| {
            c.title("c").author("alice").closes(7)
        }),
    ] {
        let got = stuck_of(&site(&w), &Said::default(), BOT, 0).await;
        assert_eq!(got, Ok(Vec::new()));
        assert!(w.wrote().is_empty(), "stuck writes nothing");
    }
}

fn check(name: &str, status: CheckStatus) -> Check {
    Check::new(name.into(), status)
}

#[tokio::test(flavor = "current_thread")]
async fn a_stuck_pull_request_reports_its_cap_and_how_long_it_stopped() {
    let w = stopped(world());
    let head = w.head("feature/issue-5-a-word").unwrap();
    let w = w
        .check(&head, check("build", CheckStatus::Done(Conclusion::Failed)))
        .check(&head, check("lint", CheckStatus::Done(Conclusion::Passed)));
    let w = pull(w, 8, 6, "b", &[NEEDS, RUNNING], &[]);
    let w = w.change(9, "feature/issue-7-c", |c| c.title("c"));
    let w = pull(w, 10, 18, "d", &[], &[]);
    assert_eq!(
        stuck(&site(&w), at("2026-10-31T16:20:07Z")).await,
        [
            "stuck #7 issue=5 cap=lens-fix-reposition draft=no checks=failing since=2026-10-31T13:15:07Z for=3h5m HALT: a",
            "left #9 it does not close issue #7"
        ]
    );
    assert!(w.wrote().is_empty(), "stuck writes nothing");
}

#[tokio::test(flavor = "current_thread")]
async fn a_stuck_pull_request_with_no_cap_or_time_says_so_and_guesses_nothing() {
    let w = pull(world(), 7, 5, "a", &[NEEDS], &[]);
    assert_eq!(
        stuck(&site(&w), 0).await,
        ["stuck #7 issue=5 cap=- draft=no checks=none since=- for=- a"]
    );
}

/// A check that ended in a word the ports do not fold is no pass: the
/// line says the checks are unreadable, unless a failure beside it says
/// they fail.
#[tokio::test(flavor = "current_thread")]
async fn an_unknown_conclusion_reads_as_unreadable() {
    let w = stopped(world());
    let head = w.head("feature/issue-5-a-word").unwrap();
    let w = w
        .check(&head, check("odd", CheckStatus::Done(Conclusion::Unknown)))
        .check(&head, check("lint", CheckStatus::Done(Conclusion::Passed)));
    let lines = stuck(&site(&w), STOPPED).await;
    assert!(lines[0].contains(" checks=unreadable "), "{lines:?}");
    let w = w.check(&head, check("build", CheckStatus::Done(Conclusion::Failed)));
    let lines = stuck(&site(&w), STOPPED).await;
    assert!(lines[0].contains(" checks=failing "), "{lines:?}");
}

/// A check read the budget or the clock stopped is unreadable, never a
/// pass, and the line still prints with what was read.
#[tokio::test(flavor = "current_thread")]
async fn a_check_read_that_fails_is_unreadable_and_the_line_still_prints() {
    let w = stopped(world());
    let head = w.head("feature/issue-5-a-word").unwrap();
    let w = w.check(&head, check("build", CheckStatus::Done(Conclusion::Passed)));
    assert!(stuck(&site(&w), STOPPED).await[0].contains(" checks=ok "));
    let spent = Fault::Spent {
        pool: Pool::Calls,
        until: At::new(STOPPED + 3_600),
    };
    for fault in [spent, Fault::Timeout] {
        let s: Arc<dyn Site> =
            Arc::new(Faulty::new(FakeSite::new(&w)).on(Op::CodeHost(CodeHostOp::Checks), fault));
        assert_eq!(
            stuck(&s, STOPPED).await,
            [
                "stuck #7 issue=5 cap=lens-fix-reposition draft=no checks=unreadable since=2026-10-31T13:15:07Z for=0h0m HALT: a"
            ],
            "{fault:?}"
        );
    }
}

fn checks(runs: &[CheckStatus]) -> tehas_ports::Checks {
    let mut c = tehas_ports::Checks::default();
    c.runs = runs.iter().map(|s| check("c", *s)).collect();
    c.overall = Overall::of(&c.runs);
    c
}

#[test]
fn checks_read_from_the_runs() {
    use CheckStatus::{Done, Running};
    use Conclusion::{Cancelled, Failed, Passed, Skipped, Unknown};
    for (runs, want) in [
        (vec![Done(Passed), Done(Skipped)], Checks::Ok),
        (vec![Done(Passed), Done(Failed)], Checks::Failing),
        (vec![Done(Passed), Done(Cancelled)], Checks::Failing),
        (vec![Done(Passed), Running], Checks::Pending),
        (vec![CheckStatus::Queued], Checks::Pending),
        (vec![], Checks::None),
        (vec![Done(Unknown), Done(Passed)], Checks::Unreadable),
        (vec![Done(Unknown), Running], Checks::Unreadable),
        (vec![Done(Unknown), Done(Failed)], Checks::Failing),
    ] {
        assert_eq!(checks_of(&Ok(checks(&runs))), want, "{runs:?}");
    }
}

#[test]
fn checks_not_read_are_unreadable_never_a_pass() {
    let timeout = Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::No,
    };
    assert_eq!(checks_of(&Err(timeout)), Checks::Unreadable);
    assert_eq!(checks_of(&Err(Outcome::Forbidden)), Checks::Unreadable);
    let mut unknown = checks(&[]);
    unknown.overall = Overall::Unknown;
    assert_eq!(checks_of(&Ok(unknown)), Checks::Unreadable);
}

// The commands, which stop before GitHub is read, or exit 2 when it
// cannot be.

const TITLES: [&str; 6] = ["titles", "--repo", "o/r", "--login", BOT, "--api-stdin"];

fn run(name: &str, args: &[&str], stdin: &str) -> Output {
    let dir = unreached::dir(&format!("industry-millwright-pulls-{name}"));
    let mut child = unreached::command(&dir)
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

#[test]
fn titles_with_no_features_read_exits_3_and_writes_nothing() {
    let o = run("no-features", &TITLES, "");
    assert_eq!(o.status.code(), Some(3), "{o:?}");
    assert!(o.stdout.is_empty());
    let o = run(
        "other-repo",
        &TITLES,
        &api(&["status"]).replace("o/r", "o/x"),
    );
    assert_eq!(o.status.code(), Some(3), "{o:?}");
}

#[test]
fn a_github_that_cannot_be_read_exits_2_and_says_so_once() {
    // The factory's login is the first read of both verbs: the port's
    // fake answers it unreachable, so neither reads anything.
    let w = World::new().named("o/r");
    let site: Arc<dyn Site> = seam::faulty(
        &w,
        &[(Op::Identity(IdentityOp::AccountByLogin), Fault::Unreachable)],
    );
    let hosts = Hosts::of(&[("o/r", site)]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_industry-millwright"))
        .args(TITLES)
        .args(hosts.args())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child
        .stdin
        .take()
        .unwrap()
        .write_all(api(&["status"]).as_bytes());
    let o = child.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert!(o.stdout.is_empty());
    let o = Command::new(env!("CARGO_BIN_EXE_industry-millwright"))
        .args(["stuck", "--repo", "o/r", "--login", BOT])
        .args(hosts.args())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert!(o.stdout.is_empty());
    let err = String::from_utf8_lossy(&o.stderr);
    let not_read: Vec<&str> = err
        .lines()
        .filter(|l| l.contains("the adapter was not read"))
        .collect();
    assert_eq!(not_read.len(), 1, "{err}");
    assert!(
        not_read[0].starts_with("industry-millwright: o/r: stuck: the adapter was not read: "),
        "{err}"
    );
    assert!(not_read[0].ends_with("could not be reached"), "{err}");
}

#[test]
fn a_login_that_is_not_one_stops_the_command() {
    for login in ["", "a b", "-x", "x[bot][bot]"] {
        let o = run("login", &["stuck", "--repo", "o/r", "--login", login], "");
        assert_eq!(o.status.code(), Some(78), "{login:?}: {o:?}");
    }
}

#[test]
fn a_bad_call_exits_64() {
    let dir = unreached::dir("industry-millwright-pulls-usage");
    let fake = testing::fake_http::start();
    for args in [
        vec!["titles", "--repo", "o/r"],
        vec!["stuck", "--login", BOT],
        vec!["stuck", "--repo", "bad", "--login", BOT],
        vec!["stuck", "--repo", "o/r", "--login", BOT, "12"],
    ] {
        let o = unreached::command(&dir)
            .env(millwright::API_SETTING, &fake.url)
            .args(&args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(64), "{args:?}: {o:?}");
    }
    assert!(fake.seen().is_empty(), "GitHub was asked on a bad call");
}

/// More open pull requests than a read takes, by others: the factory's own
/// are read by their author alone, so a busy project still reads.
#[tokio::test(flavor = "current_thread")]
async fn others_open_pull_requests_past_the_bound_do_not_cut_the_factorys() {
    let mut w = pull(world(), 1, 11, "WIP: a", &[], &[]);
    for n in 2..=(u64::from(PULLS_MAX) + 2) {
        w = w.change(n, &format!("feature/issue-{}-x", n + 1000), |c| {
            c.title("a person's").author("alice")
        });
    }
    assert_eq!(titles(&site(&w)).await, ["titled #1 a"]);
}

/// A busy project: the board cuts the one call for the open changes,
/// and the read asks again for less and walks the changes one by one,
/// reading each change's issue by itself, so the rule still brings every
/// pull request to its label and its bare title. A second cut stops the
/// run with the counting line and writes nothing (tehas-industry#3097).
#[tokio::test(flavor = "current_thread")]
async fn a_cut_open_changes_read_goes_on_in_smaller_asks() {
    let cut = |w: &World, times: Option<u32>| -> Arc<dyn Site> {
        let mut f = Faulty::new(FakeSite::new(w)).on(
            Op::Board(tehas_ports::fake::BoardOp::OpenChanges),
            Fault::Cut,
        );
        if let Some(n) = times {
            f = f.times(n);
        }
        Arc::new(f)
    };
    let w = pull(world(), 1, 11, "WIP: a", &[RUNNING], &[]);
    let w = pull(w, 2, 12, "b", &[NEEDS], &[]);
    assert_eq!(
        titles(&cut(&w, Some(1))).await,
        [
            "labelled #1 tehas:running",
            "titled #1 a",
            "labelled #2 needs-human-attention",
        ]
    );
    assert_eq!(
        writes(&w),
        [
            "mark #1 tehas:running",
            "title #1 a",
            "mark #2 needs-human-attention",
        ]
    );
    // The same world read whole in one ask writes the same lines.
    let w = pull(world(), 3, 13, "c", &[NEEDS], &[]);
    let e = titles_as(&cut(&w, None), BOT).await.unwrap_err();
    assert!(
        e.contains("none read") && e.contains("nothing is written"),
        "{e}"
    );
    assert!(w.wrote().is_empty(), "a cut read writes nothing");
}

/// The whole read, at [`LAW_NOW`] minus two days: the changes' events and
/// openings are that old, and [`LAW_NOW`] alone is stale at twelve hours.
const LAW_NOW: i64 = 1_793_620_800;
const LAW_DAY: i64 = 86_400;

/// The law's world, of the factory's own changes: #1 closes issue 11,
/// #2 names issue 12 in its branch without closing it, #3 names no issue
/// at all, #4 closes issue 44 whose ticket is gone, and #5 and #6 close
/// the same issue 15. Issue 12 is the one the overlap check asks about,
/// its paths met by #3 and #5 and by the running #13; issue 20 stands
/// stopped on its own.
fn law_world() -> World {
    let w =
        World::new()
            .named("acme/web")
            .with_account("alice", AccountKind::Person, Standing::Write);
    w.set_now(At::new(LAW_NOW - 2 * LAW_DAY));
    let w = w
        .ticket(11, |t| t.title("eleven").mark(RUNNING))
        .ticket(12, |t| {
            t.title("twelve")
                .text("Change `libexec/` and `tools/x.sh`.")
        })
        .ticket(13, |t| {
            t.title("thirteen")
                .mark(RUNNING)
                .text("Change `libexec/work`.")
        })
        .ticket(15, |t| t.title("fifteen").mark(NEEDS))
        .ticket(20, |t| t.title("twenty").mark(NEEDS));
    let w = w.change(1, "feature/issue-11-a", |c| {
        c.title("WIP: a")
            .closes(11)
            .event("factory", ChangeHappened::Pushed)
    });
    let w = w.change(2, "feature/issue-12-b", |c| {
        c.title("b").event("factory", ChangeHappened::Pushed)
    });
    let w = w.change(3, "freeform-three", |c| {
        c.title("c")
            .file("tools/x.sh", 1, 0)
            .event("factory", ChangeHappened::Pushed)
    });
    let w = w.change(4, "feature/issue-44-c", |c| {
        c.title("d")
            .closes(44)
            .event("factory", ChangeHappened::Pushed)
    });
    let w = w.change(5, "feature/issue-15-a", |c| {
        c.title("e")
            .closes(15)
            .file("libexec/work", 1, 0)
            .event("factory", ChangeHappened::Pushed)
    });
    w.change(6, "feature/issue-15-b", |c| {
        c.title("f")
            .closes(15)
            .event("factory", ChangeHappened::Pushed)
    })
}

/// The one law of the cut read: over the same world, the answer of the
/// smaller asks the board's cut sends the read into equals the answer of
/// the whole ask, item by item, for each of the three callers. What comes
/// out unequal is a fault. The law's world holds a change that closes its
/// issue, one that does not, one whose branch names no issue, one whose
/// issue is gone, and two that close the same issue.
#[tokio::test(flavor = "current_thread")]
async fn the_smaller_asks_answer_item_by_item_as_the_whole_ask_does() {
    let cut_site = |w: &World| -> Arc<dyn Site> {
        Arc::new(
            Faulty::new(FakeSite::new(w))
                .on(
                    Op::Board(tehas_ports::fake::BoardOp::OpenChanges),
                    Fault::Cut,
                )
                .times(1),
        )
    };
    // The factory's pull request list: the same lines, the same writes.
    let (w, c) = (law_world(), law_world());
    let whole = titles(&site(&w)).await;
    let cut = titles(&cut_site(&c)).await;
    assert_eq!(cut, whole, "the cut read says other lines");
    assert_eq!(writes(&c), writes(&w), "the cut read writes other things");
    // The stale read: the same items, the same stale lines.
    let (w, c) = (law_world(), law_world());
    let said = Said::default();
    let (items, ignore) = stale_read(&site(&w), &said, BOT, &[]).await.unwrap();
    let (cut_items, cut_ignore) = stale_read(&cut_site(&c), &said, BOT, &[]).await.unwrap();
    assert_eq!(cut_items, items, "the cut read reads other items");
    assert_eq!(cut_ignore, ignore, "the cut read ignores other accounts");
    assert_eq!(
        stale(&cut_items, &[], &cut_ignore, 12, LAW_NOW),
        stale(&items, &[], &ignore, 12, LAW_NOW),
        "the cut read calls other things stale"
    );
    // The overlap check: the same line, the same findings, the same exit.
    let (w, c) = (law_world(), law_world());
    let said = Said::default();
    let line = overlap_line(&site(&w), &Said::default(), 12).await.unwrap();
    let cut_line = overlap_line(&cut_site(&c), &said, 12).await.unwrap();
    assert_eq!(cut_line, line, "the cut read reads another line");
    let (found, cut_found) = (overlap(12, &line), overlap(12, &cut_line));
    assert_eq!(cut_found, found, "the cut check finds another overlap");
    assert_eq!(
        exit(&cut_line, &cut_found),
        exit(&line, &found),
        "the cut check exits otherwise"
    );
    // And the walk's reports are taken as the board's are, or the count
    // of requests misses the walk: a code host read the walk made that
    // failed is said, on a read that then fails closed.
    let w = law_world();
    let s: Arc<dyn Site> = Arc::new(
        Faulty::new(FakeSite::new(&w))
            .on(
                Op::Board(tehas_ports::fake::BoardOp::OpenChanges),
                Fault::Cut,
            )
            .times(1)
            .on(Op::CodeHost(CodeHostOp::ChangedFiles), Fault::Timeout),
    );
    let said = Said::default();
    assert!(
        overlap_line(&s, &said, 12).await.is_err(),
        "a cut file read fails closed"
    );
    assert!(
        said.lines().iter().any(|l| l.starts_with("the code host:")),
        "the walk's requests went uncounted: {:?}",
        said.lines()
    );
}
