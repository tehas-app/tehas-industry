//! A program that dies in the middle leaves the whole change or none of it.

use std::num::NonZeroU64;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rusqlite::{Connection, TransactionBehavior};
use work_orders::{Error, Store};

use crate::support::{dir, dump, made, mint_at, new, now, side, ta, ticket};

/// Names the store's folder to the test run again as the program that dies.
const CHILD: &str = "WORK_ORDERS_KILLED_IN";

/// The store to die in, when this process is that program.
fn to_die_in() -> Option<Store> {
    let d = std::env::var_os(CHILD)?;
    Some(Store::open(&Path::new(&d).join("w.db"), &ta()).unwrap())
}

/// Whether somebody holds the store's lock now.
fn held(db: &mut Connection) -> bool {
    db.transaction_with_behavior(TransactionBehavior::Immediate)
        .is_err()
}

/// Runs the test `name` again, and kills it in its first `event` on a
/// reference, which is made to take minutes: after some rows were written
/// and before the commit.
fn kill_in(d: &Path, event: &str, name: &str) {
    let mut side = side(d);
    side.execute_batch(&format!(
        "CREATE TABLE slow (x INTEGER);
         WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 3000)
           INSERT INTO slow SELECT x FROM n;
         CREATE TRIGGER slow_ref AFTER {event}
           BEGIN SELECT count(*) FROM slow a, slow b, slow c; END;"
    ))
    .unwrap();
    side.busy_timeout(Duration::ZERO).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name])
        .env(CHILD, d)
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
    let sound: String = side
        .pragma_query_value(None, "integrity_check", |r| r.get(0))
        .unwrap();
    assert_eq!(sound, "ok");
}

#[test]
fn a_kill_during_a_mint_leaves_nothing() {
    if let Some(mut store) = to_die_in() {
        mint_at(&mut store, &ticket("a/x#2", None), 0);
        return;
    }
    let d = dir();
    new(&mut made(&d), &ticket("a/x#1", None));
    let before = dump(&d);
    let event = "INSERT ON work_order_refs";
    kill_in(&d, event, "crash::a_kill_during_a_mint_leaves_nothing");
    assert_eq!(dump(&d), before);
    let mut store = Store::open(&d.join("w.db"), &ta()).unwrap();
    assert_eq!(new(&mut store, &ticket("a/x#2", None)).short.number, 2);
}

/// Killed when the objects have moved and the state is being written.
#[test]
fn a_kill_during_a_merge_leaves_nothing() {
    let merge = |store: &mut Store| {
        let [a, b, c] = ["a/x#1", "a/x#2", "a/x#3"].map(|key| {
            let found = store.holder(&ticket(key, None)).unwrap();
            found.unwrap().work_order.id
        });
        store.merge(&a, &[b, c], "ann", now()).unwrap()
    };
    if let Some(mut store) = to_die_in() {
        merge(&mut store);
        return;
    }
    let d = dir();
    let mut store = made(&d);
    for key in ["a/x#1", "a/x#2", "a/x#3"] {
        new(&mut store, &ticket(key, None));
    }
    let before = dump(&d);
    let event = "UPDATE OF state ON work_orders";
    kill_in(&d, event, "crash::a_kill_during_a_merge_leaves_nothing");
    assert_eq!(dump(&d), before);
    let survivor = merge(&mut store);
    assert_eq!(store.refs(&survivor.id).unwrap().len(), 3);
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
