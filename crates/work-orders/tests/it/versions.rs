//! The file: how it is made, what opens it, and what it refuses by itself.

use std::num::NonZeroU64;
use std::os::unix::fs::PermissionsExt;

use rusqlite::Connection;
use work_orders::{Error, Prefix, Store};

use crate::support::{dir, made, new, now, side, ta, ticket};

#[test]
fn open_makes_nothing() {
    let d = dir();
    let path = d.join("w.db");
    let answer = Store::open(&path, &ta()).err();
    assert_eq!(answer, Some(Error::NotMade { path }));
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
}

#[test]
fn a_store_is_made_once_and_for_its_user_alone() {
    let d = dir();
    let mut store = made(&d);
    let work_order = new(&mut store, &ticket("a/x#12", None));
    let path = d.join("w.db");
    let again = Store::create(&path, &ta(), NonZeroU64::MIN, now()).err();
    assert_eq!(again, Some(Error::Exists { path }));
    for file in std::fs::read_dir(&d).unwrap() {
        let file = file.unwrap();
        let mode = file.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{:?}", file.file_name());
    }
    assert_eq!(store.refs(&work_order.id).unwrap().len(), 1);
}

#[test]
fn a_newer_store_is_refused_and_untouched() {
    let d = dir();
    drop(made(&d));
    side(&d).pragma_update(None, "user_version", 2).unwrap();
    let path = d.join("w.db");
    let before = std::fs::read(&path).unwrap();
    let newer = Error::Newer {
        path: path.clone(),
        found: 2,
        known: 1,
    };
    assert_eq!(Store::open(&path, &ta()).err(), Some(newer.clone()));
    let made = Store::create(&path, &ta(), NonZeroU64::MIN, now()).err();
    assert_eq!(made, Some(newer));
    assert!(std::fs::read(&path).unwrap() == before, "the file changed");
}

#[test]
fn a_file_of_another_program_is_left() {
    let d = dir();
    let path = d.join("w.db");
    let refused = || {
        let before = std::fs::read(&path).unwrap();
        let not_ours = Some(Error::NotOurs { path: path.clone() });
        assert_eq!(Store::open(&path, &ta()).err(), not_ours);
        let made = Store::create(&path, &ta(), NonZeroU64::MIN, now()).err();
        assert_eq!(made, not_ours);
        assert!(std::fs::read(&path).unwrap() == before, "the file changed");
    };
    for version in [0, 1, 7, -1] {
        let _ = std::fs::remove_file(&path);
        let other = Connection::open(&path).unwrap();
        other.execute_batch("CREATE TABLE notes (x)").unwrap();
        other.pragma_update(None, "user_version", version).unwrap();
        drop(other);
        refused();
    }
    std::fs::write(
        &path,
        "a text, and long enough to have a header. ".repeat(40),
    )
    .unwrap();
    refused();
}

#[test]
fn the_prefix_is_fixed_once_a_work_order_exists() {
    let d = dir();
    let path = d.join("w.db");
    drop(made(&d));
    let ab = Prefix::new("AB").unwrap();
    let mut store = Store::open(&path, &ab).unwrap();
    let first = new(&mut store, &ticket("a/x#12", None));
    assert_eq!(first.short.to_string(), "AB-1");
    let answer = Store::open(&path, &ta()).err();
    let changed = Error::PrefixChanged {
        kept: ab.clone(),
        asked: ta(),
    };
    assert_eq!(answer, Some(changed));
    assert!(Store::open(&path, &ab).is_ok());
}

/// What a person with a shell, or a mistake in a later release, meets.
#[test]
fn the_schema_refuses_a_delete_a_new_number_and_a_counter_going_back() {
    let d = dir();
    let mut store = made(&d);
    for key in ["a/x#1", "a/x#2"] {
        new(&mut store, &ticket(key, None));
    }
    let side = side(&d);
    // With no row that refers to it, only the trigger keeps a work order.
    side.execute_batch(
        "INSERT INTO work_orders (id, short, type, state, made_at)
           VALUES ('0193a1b2-c3d4-7e5f-8a6b-7c8d9e0f1a2b', 3, 'task', 'open', 0);
         UPDATE work_order_store SET next_short = 4;",
    )
    .unwrap();
    for (by_hand, says) in [
        ("DELETE FROM work_orders WHERE short = 3", "never deleted"),
        (
            "INSERT OR REPLACE INTO work_orders (id, short, type, state, made_at)
               VALUES ('0193a1b2-c3d4-7e5f-8a6b-7c8d9e0f1a2c', 3, 'task', 'open', 0)",
            "used once",
        ),
        (
            "UPDATE work_orders SET short = 9 WHERE short = 3",
            "keeps its id, number and time",
        ),
        (
            "UPDATE work_orders SET made_at = 9 WHERE short = 3",
            "keeps its id, number and time",
        ),
        ("DELETE FROM work_order_store", "counter is never deleted"),
        (
            "INSERT OR REPLACE INTO work_orders (id, short, type, state, made_at)
               VALUES ('0193a1b2-c3d4-7e5f-8a6b-7c8d9e0f1a2b', 9, 'task', 'open', 0)",
            "used once",
        ),
        (
            "INSERT OR REPLACE INTO work_order_store VALUES (1, 'TA', 1, 0)",
            "made once",
        ),
        (
            "UPDATE work_order_store SET next_short = 2",
            "counter never goes back",
        ),
    ] {
        let e = side.execute(by_hand, []).unwrap_err().to_string();
        assert!(e.contains(says), "{by_hand}: {e}");
    }
    assert_eq!(new(&mut store, &ticket("a/x#4", None)).short.number, 4);
}

/// Every table of the file as text, row by row.
fn dump(d: &std::path::Path) -> Vec<String> {
    let side = side(d);
    let mut rows = Vec::new();
    for table in ["_store", "s", "_refs", "_log"] {
        let mut all = side
            .prepare(&format!("SELECT * FROM work_order{table}"))
            .unwrap();
        let columns = all.column_count();
        let read = all.query_map([], |r| {
            (0..columns)
                .map(|n| r.get::<_, rusqlite::types::Value>(n))
                .collect::<Result<Vec<_>, _>>()
        });
        rows.extend(
            read.unwrap()
                .map(|row| format!("{table} {:?}", row.unwrap())),
        );
    }
    rows
}

/// `OR REPLACE` takes out each row that the new one meets, by any of its keys
/// or by the number SQLite gives a row, and runs no delete trigger. Every
/// table, by an insert and by an update, by each of these.
#[test]
fn no_row_is_written_over() {
    let d = dir();
    let mut store = made(&d);
    let a = new(&mut store, &ticket("a/x#1", None)).id;
    new(&mut store, &ticket("a/x#2", None));
    store.append(&a, "k-1", "ran", &"", now()).unwrap();
    store.append(&a, "k-2", "ran", &"", now()).unwrap();
    let before = dump(&d);
    let order = "INTO work_orders (id, short, type, state, made_at) SELECT";
    let refs = "INTO work_order_refs (id, work_order, role, system, site, kind, stable_id, stable,
        display_key, verified_at, origin_at) SELECT";
    let log = "INTO work_order_log (work_order, seq, at, what, source_key, detail) SELECT";
    let id = "'0193a1b2-c3d4-7e5f-8a6b-7c8d9e0f1a2b'";
    let of_a = "FROM work_orders WHERE short = 1";
    let first = "FROM work_order_refs WHERE display_key = 'a/x#1'";
    let second = "FROM work_order_refs WHERE display_key = 'a/x#2'";
    let line = "FROM work_order_log WHERE source_key = 'k-1'";
    let inserts = [
        // The counter: by its key, which is its row's number.
        "INTO work_order_store SELECT 1, 'TA', 1, 0".to_owned(),
        "INTO work_order_store (rowid, prefix, next_short, made_at) SELECT 1, 'TA', 1, 0".into(),
        // A work order: by its id, its number and its row's number.
        format!("{order} id, 9, 'task', 'open', 0 {of_a}"),
        format!("{order} {id}, short, 'task', 'open', 0 {of_a}"),
        format!(
            "INTO work_orders (rowid, id, short, type, state, made_at) SELECT 1, {id}, 9, 'task', 'open', 0"
        ),
        // A reference: by its number, its object and the one origin.
        format!(
            "{refs} id, work_order, 'linked', system, site, kind, 'new', 0, 'new', 0, 0 {first}"
        ),
        format!(
            "{refs} 9, work_order, 'linked', system, site, kind, stable_id, 0, 'new', 0, 0 {second}"
        ),
        format!(
            "{refs} NULL, work_order, 'linked', system, site, kind, stable_id, 0, 'new', 0, 0 {second}"
        ),
        format!(
            "{refs} 9, work_order, 'origin', system, site, kind, 'new', 0, 'new', 0, 0 {first}"
        ),
        // A line: by its place, its key and its row's number.
        format!("{log} work_order, seq, 0, 'new', NULL, '1' {line}"),
        format!("{log} work_order, 9, 0, 'new', source_key, '1' {line}"),
        format!(
            "INTO work_order_log (rowid, work_order, seq, at, what, detail) SELECT 1, work_order, 9, 0, 'new', '1' {line}"
        ),
    ];
    let updates = [
        "work_order_store SET next_short = 1",
        "work_order_store SET rowid = 2",
        "work_orders SET id = (SELECT id FROM work_orders WHERE short = 1) WHERE short = 2",
        "work_orders SET short = 1 WHERE short = 2",
        "work_orders SET rowid = 1 WHERE short = 2",
        "work_order_refs SET id = 1 WHERE id = 2",
        "work_order_refs SET rowid = 1 WHERE id = 2",
        "work_order_refs SET stable_id = 'a/x#1' WHERE id = 2",
        "work_order_refs SET work_order = (SELECT id FROM work_orders WHERE short = 1) WHERE id = 2",
        "work_order_log SET seq = 2 WHERE source_key = 'k-2'",
        "work_order_log SET source_key = 'k-1' WHERE source_key = 'k-2'",
        "work_order_log SET rowid = 1 WHERE source_key = 'k-2'",
    ];
    let inserts = inserts.iter().map(|i| format!("INSERT OR REPLACE {i}"));
    let updates = updates.iter().map(|u| format!("UPDATE OR REPLACE {u}"));
    let written: Vec<String> = inserts
        .chain(updates)
        .filter(|by_hand| side(&d).execute(by_hand, []).is_ok())
        .collect();
    assert_eq!(written, Vec::<String>::new());
    assert_eq!(dump(&d), before);
}

#[test]
fn a_work_order_has_one_origin_and_more_objects() {
    let d = dir();
    let mut store = made(&d);
    let id = new(&mut store, &ticket("a/x#12", None)).id;
    let insert = |role: &str| {
        side(&d).execute(
            "INSERT INTO work_order_refs
               (work_order, role, system, site, kind, stable_id, stable, display_key, verified_at,
                origin_at)
             SELECT work_order, ?1, system, site, kind, 'a/x#13', 0, 'a/x#13', 0, 0
             FROM work_order_refs",
            [role],
        )
    };
    let e = insert("origin").unwrap_err().to_string();
    assert!(e.contains("one origin"), "{e}");
    insert("linked").unwrap();
    assert_eq!(store.refs(&id).unwrap().len(), 2);
}
