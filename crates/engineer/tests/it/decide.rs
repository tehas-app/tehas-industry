//! The decision of what to score is pure: these tests give it every input
//! and read what it decides.

use engineer::decide::{
    Keep, Match, Pick, Queued, Run, TOO_OLD, cursor_after, epoch, keep, match_cycle, merged_at,
    pick, same_pull, too_old, utc_day,
};
use factory_api::mcp::Session;
use serde_json::json;
use tehas_ports::{
    Account, AccountKind, At, Branch, ChangeDigest, ChangeNo, ChangeState, CommitId, Login, Realm,
    WebLink,
};

const URL: &str = "https://github.com/acme/web/pull/9";

/// Change 9 from `head`, opened by `author`, merged at `at`.
fn change(head: &str, author: &str, at: i64) -> ChangeDigest {
    let commit = CommitId::new("abc1234").unwrap();
    let mut c = ChangeDigest::new(
        ChangeNo::new(9).unwrap(),
        ChangeState::Merged {
            at: At::new(at),
            by: None,
            commit: Some(commit.clone()),
        },
        Branch::new(head).unwrap(),
        commit.clone(),
        Branch::new("main").unwrap(),
        commit,
        At::new(0),
        At::new(at),
        WebLink::new(URL).unwrap(),
    );
    c.author = Some(Account::new(
        Realm::CodeHost,
        Login::new(author),
        AccountKind::Bot,
    ));
    c
}

fn pull(head: &str, author: &str) -> ChangeDigest {
    change(head, author, 1_000)
}

fn run(id: &str, pr: Option<&str>, ended: Option<i64>) -> Run {
    Run {
        id: id.to_owned(),
        issue: Some(5),
        pr_url: pr.map(str::to_owned),
        ended,
    }
}

#[test]
fn a_cycle_branch_names_its_issue() {
    assert_eq!(
        keep(&pull("feature/issue-5-fix-it", "tehas-bot[bot]"), None),
        Keep::Cycle { issue: 5 }
    );
    assert_eq!(
        keep(&pull("feature/issue-12", "anyone"), None),
        Keep::Cycle { issue: 12 }
    );
}

#[test]
fn other_branches_are_skipped() {
    for head in ["main", "fix-5", "feature/issue-", "feature/issue-x-5"] {
        assert!(
            matches!(keep(&pull(head, "tehas-bot[bot]"), None), Keep::Skip(_)),
            "{head}"
        );
    }
}

#[test]
fn the_factorys_account_must_open_it_when_known() {
    let login = Some("tehas-bot[bot]");
    // REST names the App with [bot], GraphQL without; either is the account.
    assert_eq!(
        keep(&pull("feature/issue-5", "tehas-bot[bot]"), login),
        Keep::Cycle { issue: 5 }
    );
    assert_eq!(
        keep(&pull("feature/issue-5", "Tehas-Bot"), login),
        Keep::Cycle { issue: 5 }
    );
    assert!(matches!(
        keep(&pull("feature/issue-5", "a-person"), login),
        Keep::Skip(_)
    ));
    // A change whose author the site does not name is not the factory's.
    let mut nobody = pull("feature/issue-5", "x");
    nobody.author = None;
    assert!(matches!(keep(&nobody, login), Keep::Skip(_)));
    assert_eq!(keep(&nobody, None), Keep::Cycle { issue: 5 });
}

#[test]
fn the_cycle_that_finished_the_pull_request_is_matched() {
    let runs = [
        run("work-5-1", Some(URL), Some(100)),
        run(
            "work-5-2",
            Some("https://github.com/acme/web/pull/9/"),
            Some(300),
        ),
        run(
            "work-5-3",
            Some("https://github.com/acme/web/pull/10"),
            Some(400),
        ),
        run("work-5-0", None, Some(50)),
    ];
    assert_eq!(match_cycle(URL, &runs), Match::Cycle("work-5-2".to_owned()));
}

#[test]
fn a_pull_request_with_no_cycle_is_unscored_never_guessed() {
    assert!(matches!(match_cycle(URL, &[]), Match::Unscored(_)));
    let others = [run(
        "work-5-1",
        Some("https://github.com/acme/web/pull/8"),
        Some(1),
    )];
    assert!(matches!(match_cycle(URL, &others), Match::Unscored(_)));
}

#[test]
fn a_run_still_going_waits() {
    let runs = [
        run("work-5-1", Some(URL), Some(1)),
        run("work-5-2", Some(URL), None),
    ];
    assert!(matches!(match_cycle(URL, &runs), Match::Wait(_)));
}

#[test]
fn pull_urls_compare_without_case_or_trailing_slash() {
    assert!(same_pull(URL, "https://github.com/Acme/Web/pull/9/"));
    assert!(!same_pull(URL, "https://github.com/acme/web/pull/90"));
}

#[test]
fn too_old_is_past_twenty_five_days() {
    assert_eq!(TOO_OLD, 25 * 86_400);
    assert!(!too_old(0, TOO_OLD));
    assert!(too_old(0, TOO_OLD + 1));
}

#[test]
fn the_cursor_moves_to_the_newest_merge_and_never_back() {
    let a = change("feature/issue-5", "x", 500);
    let b = change("feature/issue-5", "x", 700);
    assert_eq!(cursor_after(600, &[a.clone(), b]), 700);
    assert_eq!(cursor_after(600, &[a]), 600);
    assert_eq!(cursor_after(600, &[]), 600);
}

#[test]
fn utc_days_split_at_midnight() {
    assert_eq!(utc_day(86_399), 0);
    assert_eq!(utc_day(86_400), 1);
}

fn q(factory: &str, pr: u64, merged_at: i64) -> Queued {
    Queued {
        factory: factory.to_owned(),
        pr,
        merged_at,
    }
}

#[test]
fn the_oldest_queued_cycle_is_scored_first() {
    let queue = [q("b", 2, 300), q("a", 7, 200), q("a", 3, 400)];
    assert_eq!(
        pick(&queue, 1_000, 0, 10),
        Pick {
            too_old: vec![],
            next: Some(("a".to_owned(), 7)),
            held: None,
        }
    );
}

#[test]
fn at_the_days_limit_nothing_is_scored_and_nothing_is_dropped() {
    let queue = [q("a", 1, 200)];
    let p = pick(&queue, 1_000, 10, 10);
    assert_eq!(p.next, None);
    assert!(p.held.is_some());
    assert!(p.too_old.is_empty());
}

#[test]
fn queued_cycles_past_the_limit_of_days_are_too_old() {
    let now = TOO_OLD + 1_000;
    let queue = [q("a", 1, 999), q("a", 2, 1_000)];
    let p = pick(&queue, now, 0, 10);
    assert_eq!(p.too_old, [("a".to_owned(), 1)]);
    assert_eq!(p.next, Some(("a".to_owned(), 2)));
}

#[test]
fn an_empty_queue_holds_nothing() {
    assert_eq!(pick(&[], 0, 99, 10), Pick::default());
}

#[test]
fn a_merged_change_says_when_and_an_open_one_does_not() {
    let c = change("feature/issue-5", "x", 1_234);
    assert_eq!(merged_at(&c), Some(1_234));
    let mut open = c.clone();
    open.state = ChangeState::Open;
    assert_eq!(merged_at(&open), None);
    // An open change moves no cursor.
    assert_eq!(cursor_after(600, &[open]), 600);
}

fn session(v: serde_json::Value) -> Session {
    serde_json::from_value(v).unwrap()
}

#[test]
fn a_session_reads_as_a_work_run() {
    let v = json!({"id": "work-5-2", "kind": "work", "issue": 5, "prUrl": URL,
        "ended": "2026-11-09T08:00:00Z", "outcome": "finished"});
    assert_eq!(
        Run::from_session(&session(v)),
        Some(run("work-5-2", Some(URL), epoch("2026-11-09T08:00:00Z")))
    );
    assert_eq!(
        Run::from_session(&session(
            json!({"id": "plan-5-0", "kind": "plan", "issue": 5})
        )),
        None
    );
    assert_eq!(
        Run::from_session(&session(json!({"kind": "work", "issue": 5}))),
        None
    );
}

#[test]
fn a_session_without_a_kind_is_a_work_run_and_an_open_one_has_not_ended() {
    let v = json!({"id": "work-5-3", "issue": 5, "prUrl": "", "ended": ""});
    assert_eq!(
        Run::from_session(&session(v)),
        Some(run("work-5-3", None, None))
    );
}
