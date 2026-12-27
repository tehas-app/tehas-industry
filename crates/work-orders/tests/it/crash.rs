//! A program that dies in the middle leaves the whole change or none of it.

use std::num::NonZeroU64;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rusqlite::{Connection, TransactionBehavior};
use work_orders::{Error, Store};

use crate::support::{dir, made, mint_at, new, now, side, ta, ticket};

/// Makes the statement that adds a reference take minutes, so that a mint is
/// killed inside it: after the work order's own row, before the commit.
const SLOW: &str = "
    CREATE TABLE slow (x INTEGER);
    WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 3000)
        INSERT INTO slow SELECT x FROM n;
    CREATE TRIGGER slow_ref AFTER INSERT ON work_order_refs
        BEGIN SELECT count(*) FROM slow a, slow b, slow c; END;";

/// Whether somebody holds the store's lock now.
fn held(db: &mut Connection) -> bool {
    db.transaction_with_behavior(TransactionBehavior::Immediate)
        .is_err()
}

#[test]
fn a_kill_during_a_mint_leaves_nothing() {
    const CHILD: &str = "WORK_ORDERS_KILLED_IN";
    if let Some(d) = std::env::var_os(CHILD) {
        let mut store = Store::open(&std::path::Path::new(&d).join("w.db"), &ta()).unwrap();
        mint_at(&mut store, &ticket("a/x#2", None), 0);
        return;
    }
    let d = dir();
    let mut store = made(&d);
    new(&mut store, &ticket("a/x#1", None));
    drop(store);
    let mut side = side(&d);
    side.execute_batch(SLOW).unwrap();
    side.busy_timeout(Duration::ZERO).unwrap();

    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash::a_kill_during_a_mint_leaves_nothing"])
        .env(CHILD, d.path())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while !held(&mut side) && started.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(1));
    }
    // From the lock to the slow statement it is a few quick ones.
    std::thread::sleep(Duration::from_millis(300));
    child.kill().unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.signal(), Some(9), "it was in the middle: {status}");

    side.execute_batch("DROP TRIGGER slow_ref; DROP TABLE slow;")
        .unwrap();
    let left: [i64; 4] = side
        .query_row(
            "SELECT (SELECT count(*) FROM work_orders), (SELECT count(*) FROM work_order_refs),
               (SELECT count(*) FROM work_order_log), (SELECT next_short FROM work_order_store)",
            [],
            |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?]),
        )
        .unwrap();
    assert_eq!(left, [1, 1, 1, 2]);
    let sound: String = side
        .pragma_query_value(None, "integrity_check", |r| r.get(0))
        .unwrap();
    assert_eq!(sound, "ok");
    let mut store = Store::open(&d.join("w.db"), &ta()).unwrap();
    assert_eq!(new(&mut store, &ticket("a/x#2", None)).short.number, 2);
}

/// What is left when a program dies after the change to WAL and before its
/// first commit.
#[test]
fn a_create_that_died_can_be_done_again() {
    let d = dir();
    let path = d.join("w.db");
    let half = Connection::open(&path).unwrap();
    half.pragma_update(None, "journal_mode", "WAL").unwrap();
    drop(half);
    assert!(std::fs::metadata(&path).unwrap().len() > 0);
    let answer = Store::open(&path, &ta()).err();
    assert_eq!(answer, Some(Error::NotMade { path: path.clone() }));
    let first = NonZeroU64::new(7).unwrap();
    let mut store = Store::create(&path, &ta(), first, now()).unwrap();
    assert_eq!(new(&mut store, &ticket("a/x#1", None)).short.number, 7);
}
