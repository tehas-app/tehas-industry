//! The finder and the store, with the code host as tehas's fake site and
//! the factory as a fake.

use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use engineer::Said;
use engineer::decide::{NO_CYCLE, Run, TOO_OLD, TOO_OLD_REASON};
use engineer::finder::{self, FactoryApi, MERGED_MAX, Target};
use engineer::store::{SCHEMA_VERSION, Store};
use tehas_ports::fake::{CodeHostOp, Fault, Op, World};
use tehas_ports::{Pool, Site};
use testing::TestDir;

use crate::sites::{self, BOT, cycle, merged, site};

const NOW: i64 = 1_800_000_000;

/// A factory whose runs are fixed, or which does not answer.
#[derive(Default)]
struct FakeFactory {
    runs: Vec<Run>,
    down: bool,
    asked: RefCell<Vec<u64>>,
}

impl FactoryApi for FakeFactory {
    async fn work_runs(&self, issue: u64) -> Result<Vec<Run>, String> {
        self.asked.borrow_mut().push(issue);
        if self.down {
            return Err("no answer in 20 seconds".to_owned());
        }
        Ok(self.runs.clone())
    }
}

fn target() -> Target {
    Target {
        name: "acme-web".to_owned(),
        repo: sites::PROJECT.to_owned(),
        login: Some(BOT.to_owned()),
    }
}

/// A run of `issue` that worked on change `pr` of `world`.
fn run(world: &World, id: &str, issue: u64, pr: u64, ended: Option<i64>) -> Run {
    Run {
        id: id.to_owned(),
        issue: Some(issue),
        pr_url: Some(sites::link(world, pr)),
        ended,
    }
}

async fn read(s: &mut Store, site: &Arc<dyn Site>, now: i64) -> Result<finder::Report, String> {
    finder::read_merged(s, site, &target(), now, &Said::default()).await
}

fn store(dir: &TestDir) -> Store {
    Store::open(&dir.join("engineer.db")).unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn the_first_read_starts_now_and_later_reads_at_the_cursor() {
    let dir = TestDir::new("engineer-first");
    let mut s = store(&dir);
    let w = cycle(sites::world(NOW), 1, 5, NOW - 60);
    let rep = read(&mut s, &site(&w), NOW).await.unwrap();
    // Merged before the first read: not scored.
    assert_eq!(rep.found, 0);
    assert_eq!(s.cursor("acme-web").unwrap(), Some(NOW));

    let w = cycle(cycle(w, 2, 6, NOW + 100), 3, 7, NOW + 100);
    let rep = read(&mut s, &site(&w), NOW + 200).await.unwrap();
    assert_eq!((rep.merged, rep.found), (2, 2));
    assert_eq!(s.cursor("acme-web").unwrap(), Some(NOW + 100));
    let found = s.found("acme-web").unwrap();
    assert_eq!(found[0].url, sites::link(&w, 2));
    assert_eq!((found[0].issue, found[0].merged_at), (6, NOW + 100));

    // The cursor's second is asked again, and what it gives is kept once.
    let rep = read(&mut s, &site(&w), NOW + 300).await.unwrap();
    assert_eq!((rep.merged, rep.found), (2, 0));
}

#[tokio::test(flavor = "current_thread")]
async fn only_the_factorys_cycles_are_found() {
    let dir = TestDir::new("engineer-keep");
    let mut s = store(&dir);
    let w = sites::world(NOW);
    read(&mut s, &site(&w), NOW).await.unwrap();
    let w = cycle(w, 1, 5, NOW + 10);
    let w = merged(w, 2, "feature/issue-6-words", "a-person", NOW + 10, |c| c);
    let w = merged(w, 3, "bump-version", BOT, NOW + 10, |c| c);
    // Open, not merged: not asked for.
    let w = w.change(4, "feature/issue-8-words", |c| c.author(BOT));
    let rep = read(&mut s, &site(&w), NOW + 20).await.unwrap();
    assert_eq!((rep.merged, rep.found), (3, 1));
    assert_eq!(s.cycle("acme-web", 1).unwrap().unwrap().state, "found");
    assert_eq!(s.cycle("acme-web", 2).unwrap(), None);
    assert_eq!(s.cycle("acme-web", 4).unwrap(), None);
}

#[tokio::test(flavor = "current_thread")]
async fn a_failed_read_leaves_the_cursor() {
    let dir = TestDir::new("engineer-down");
    let mut s = store(&dir);
    let w = sites::world(NOW);
    let down = sites::faulty(&w, Op::CodeHost(CodeHostOp::Changes), Fault::Unreachable);
    let e = read(&mut s, &down, NOW).await.unwrap_err();
    assert!(e.contains("the code host"), "{e}");
    assert_eq!(s.cursor("acme-web").unwrap(), None);
}

#[tokio::test(flavor = "current_thread")]
async fn more_merged_than_the_bound_moves_the_cursor_to_now() {
    let dir = TestDir::new("engineer-cut");
    let mut s = store(&dir);
    let w = sites::world(NOW);
    read(&mut s, &site(&w), NOW).await.unwrap();
    let mut w = w;
    for n in 1..=u64::from(MERGED_MAX.get()) + 1 {
        w = cycle(w, n, n, NOW + 10);
    }
    let rep = read(&mut s, &site(&w), NOW + 600).await.unwrap();
    assert!(rep.cut);
    assert_eq!((rep.merged, rep.found), (0, 0));
    assert_eq!(s.cursor("acme-web").unwrap(), Some(NOW + 600));
    // The next pass reads from now: the list is no longer cut.
    let rep = read(&mut s, &site(&w), NOW + 900).await.unwrap();
    assert!(!rep.cut);
    assert_eq!(rep.merged, 0);
}

#[tokio::test(flavor = "current_thread")]
async fn a_spent_code_host_is_one_report_of_the_pass() {
    let dir = TestDir::new("engineer-spent");
    let mut s = store(&dir);
    let w = sites::world(NOW);
    let spent = Fault::Spent {
        pool: Pool::Calls,
        until: tehas_ports::At::new(NOW + 60),
    };
    let site = sites::faulty(&w, Op::CodeHost(CodeHostOp::Changes), spent);
    let said = Said::default();
    let e = finder::read_merged(&mut s, &site, &target(), NOW, &said)
        .await
        .unwrap_err();
    assert!(e.contains("spent"), "{e}");
    let reports = said.take();
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(reports[0].calls, 1);
}

/// A store whose acme-web has found changes 1 (issue 5), 2 (issue 6) and
/// 3 (issue 7), merged at `merged_at`, and the world they are in.
async fn found(dir: &TestDir, merged_at: i64) -> (Store, World) {
    let mut s = store(dir);
    let w = sites::world(merged_at - 1);
    read(&mut s, &site(&w), merged_at - 1).await.unwrap();
    let w = cycle(
        cycle(cycle(w, 1, 5, merged_at), 2, 6, merged_at),
        3,
        7,
        merged_at,
    );
    read(&mut s, &site(&w), merged_at).await.unwrap();
    (s, w)
}

#[tokio::test(flavor = "current_thread")]
async fn found_cycles_are_matched_queued_unscored_or_left_waiting() {
    let dir = TestDir::new("engineer-match");
    let (s, w) = found(&dir, NOW).await;
    let api = FakeFactory {
        runs: vec![
            run(&w, "work-5-1", 5, 1, Some(NOW - 900)),
            run(&w, "work-5-2", 5, 1, Some(NOW - 10)),
            run(&w, "work-7-1", 7, 3, None),
        ],
        ..FakeFactory::default()
    };
    let rep = finder::match_found(&s, &api, &target(), NOW + 5)
        .await
        .unwrap();
    assert_eq!((rep.queued, rep.unscored, rep.waiting), (1, 1, 1));
    let one = s.cycle("acme-web", 1).unwrap().unwrap();
    assert_eq!(
        (one.state.as_str(), one.session.as_deref()),
        ("queued", Some("work-5-2"))
    );
    let two = s.cycle("acme-web", 2).unwrap().unwrap();
    assert_eq!(
        (two.state.as_str(), two.reason.as_deref()),
        ("unscored", Some(NO_CYCLE))
    );
    let three = s.cycle("acme-web", 3).unwrap().unwrap();
    assert_eq!(three.state, "found");
    assert_eq!(three.waiting_since, Some(NOW + 5));
    assert_eq!(*api.asked.borrow(), [5, 6, 7]);
    let counts = s.counts().unwrap();
    assert_eq!(counts["queued"], 1);
    assert_eq!(counts[&format!("unscored: {NO_CYCLE}")], 1);
    assert_eq!(counts["found"], 1);
    assert_eq!(s.queued().unwrap().len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn a_factory_that_does_not_answer_leaves_its_cycles_waiting_since_first() {
    let dir = TestDir::new("engineer-wait");
    let (s, _) = found(&dir, NOW).await;
    let api = FakeFactory {
        down: true,
        ..FakeFactory::default()
    };
    let e = finder::match_found(&s, &api, &target(), NOW + 5)
        .await
        .unwrap_err();
    assert!(
        e.contains("acme-web") && e.contains("did not answer"),
        "{e}"
    );
    // Asked once, not once per cycle.
    assert_eq!(*api.asked.borrow(), [5]);
    finder::match_found(&s, &api, &target(), NOW + 500)
        .await
        .unwrap_err();
    for pr in [1, 2, 3] {
        let c = s.cycle("acme-web", pr).unwrap().unwrap();
        assert_eq!(c.state, "found");
        assert_eq!(c.waiting_since, Some(NOW + 5), "#{pr}");
        assert!(c.why_waiting.unwrap().contains("did not answer"));
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_cycle_waiting_past_twenty_five_days_is_too_old() {
    let dir = TestDir::new("engineer-old");
    let (s, _) = found(&dir, NOW).await;
    let api = FakeFactory {
        down: true,
        ..FakeFactory::default()
    };
    finder::match_found(&s, &api, &target(), NOW + TOO_OLD + 1)
        .await
        .unwrap();
    // Not asked: its sessions may be gone.
    assert!(api.asked.borrow().is_empty());
    let c = s.cycle("acme-web", 1).unwrap().unwrap();
    assert_eq!(
        (c.state.as_str(), c.reason.as_deref()),
        ("unscored", Some(TOO_OLD_REASON))
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_queued_cycle_past_twenty_five_days_expires() {
    let dir = TestDir::new("engineer-expire");
    let (s, w) = found(&dir, NOW).await;
    let api = FakeFactory {
        runs: vec![run(&w, "work-5-1", 5, 1, Some(NOW))],
        ..FakeFactory::default()
    };
    finder::match_found(&s, &api, &target(), NOW).await.unwrap();
    assert_eq!(finder::expire(&s, NOW + 10, 0, 100).unwrap(), 0);
    // At the token limit it stays queued.
    assert_eq!(finder::expire(&s, NOW + 10, 100, 100).unwrap(), 0);
    assert_eq!(s.queued().unwrap().len(), 1);
    assert_eq!(finder::expire(&s, NOW + TOO_OLD + 1, 0, 100).unwrap(), 1);
    assert!(s.queued().unwrap().is_empty());
    assert_eq!(
        s.cycle("acme-web", 1).unwrap().unwrap().reason.as_deref(),
        Some(TOO_OLD_REASON)
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_pass_matches_what_earlier_reads_found_when_the_code_host_is_down() {
    let dir = TestDir::new("engineer-pass");
    let (mut s, w) = found(&dir, NOW).await;
    let down = sites::faulty(&w, Op::CodeHost(CodeHostOp::Changes), Fault::Timeout);
    let api = FakeFactory {
        runs: vec![run(&w, "work-5-1", 5, 1, Some(NOW))],
        ..FakeFactory::default()
    };
    let e = finder::pass(&mut s, &down, &api, &target(), NOW + 5, &Said::default())
        .await
        .unwrap_err();
    assert!(e.contains("acme-web: the code host"), "{e}");
    assert_eq!(s.cycle("acme-web", 1).unwrap().unwrap().state, "queued");
}

#[test]
fn the_store_keeps_across_reopening_and_is_its_owners_alone() {
    let dir = TestDir::new("engineer-store");
    let path = dir.join("engineer.db");
    {
        let s = Store::open(&path).unwrap();
        s.spend(7, 100).unwrap();
        s.spend(7, 50).unwrap();
    }
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.spent(7).unwrap(), 150);
    assert_eq!(s.spent(8).unwrap(), 0);
}

#[test]
fn a_store_others_can_read_is_refused() {
    let dir = TestDir::new("engineer-mode");
    let path = dir.join("engineer.db");
    drop(Store::open(&path).unwrap());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let e = Store::open(&path).err().unwrap();
    assert!(e.contains("mode 600"), "{e}");
}

#[test]
fn a_store_of_a_newer_schema_is_refused() {
    let dir = TestDir::new("engineer-schema");
    let path = dir.join("engineer.db");
    drop(Store::open(&path).unwrap());
    let db = rusqlite::Connection::open(&path).unwrap();
    db.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    drop(db);
    let e = Store::open(&path).err().unwrap();
    assert!(e.contains("newer than this build"), "{e}");
}

#[test]
fn a_score_outside_zero_to_one_is_refused_by_the_schema() {
    let dir = TestDir::new("engineer-scores");
    let path = dir.join("engineer.db");
    drop(Store::open(&path).unwrap());
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO cycles (factory, pr, issue, url, merged_at, found_at, state)
         VALUES ('acme-web', 1, 5, 'u', 0, 0, 'queued');",
    )
    .unwrap();
    let insert = |score: f64| {
        db.execute(
            "INSERT INTO scores (factory, pr, rubric, rubric_commit, score, state, reason, scored_at)
             VALUES ('acme-web', 1, 'Efficiency', 'abc', ?1, 'checked', 'r', 0)",
            [score],
        )
    };
    assert!(insert(1.5).is_err());
    assert!(insert(0.8).is_ok());
}
