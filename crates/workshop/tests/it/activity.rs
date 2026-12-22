//! Millwright's activity, read from its memory as `mw-mem act` writes it.
//! The panel drawn from it is the Interface's.

use std::collections::BTreeSet;
use std::path::Path;

use rusqlite::{Connection, params};
use testing::TestDir;
use workshop_sync::LATEST;

fn dir() -> TestDir {
    TestDir::new("chat-activity")
}

/// The actions table as `mw-mem init` makes it.
fn memory(path: &Path) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE actions (
           at TEXT NOT NULL, industry TEXT NOT NULL, factory TEXT NOT NULL,
           issue INTEGER NOT NULL, verb TEXT NOT NULL, detail TEXT NOT NULL,
           skills TEXT NOT NULL DEFAULT '');",
    )
    .unwrap();
    db
}

fn act(db: &Connection, at: &str, factory: &str, issue: i64, verb: &str, detail: &str) {
    db.execute(
        "INSERT INTO actions (at, industry, factory, issue, verb, detail) VALUES (?1, 'i', ?2, ?3, ?4, ?5)",
        params![at, factory, issue, verb, detail],
    )
    .unwrap();
}

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn a_memory_not_there_yet_has_no_actions() {
    let d = dir();
    let got = workshop_sync::read(&d.path().join("memory.db"), &names(&["web"])).unwrap();
    assert!(got.is_empty());
}

#[test]
fn a_memory_with_no_actions_table_has_no_actions() {
    let d = dir();
    let path = d.path().join("memory.db");
    Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE TABLE cases (id INTEGER);")
        .unwrap();
    assert!(
        workshop_sync::read(&path, &names(&["web"]))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn each_factory_gives_its_latest_and_others_are_left_out() {
    let d = dir();
    let path = d.path().join("memory.db");
    let db = memory(&path);
    for i in 0..30 {
        act(
            &db,
            &format!("2026-11-01T10:{i:02}:00Z"),
            "web",
            i,
            "label",
            "x",
        );
    }
    act(&db, "2026-11-02T08:00:00Z", "api", 7, "body", "rewrote it");
    act(
        &db,
        "2026-11-02T09:00:00Z",
        "elsewhere",
        1,
        "label",
        "not ours",
    );
    act(&db, "not a time", "api", 8, "label", "no time");
    let got = workshop_sync::read(&path, &names(&["web", "api"])).unwrap();
    let web: Vec<_> = got.iter().filter(|a| a.factory == "web").collect();
    assert_eq!(web.len(), LATEST as usize);
    assert_eq!(web[0].issue, 29, "newest first");
    assert!(got.iter().all(|a| a.factory != "elsewhere"));
    let api: Vec<_> = got.iter().filter(|a| a.factory == "api").collect();
    assert_eq!(api.len(), 1, "a row whose time does not read is left out");
    assert_eq!(api[0].at, 1_793_606_400);
    assert_eq!(api[0].detail, "rewrote it");
}

#[test]
fn notes_and_checks_are_not_read_and_do_not_take_a_place() {
    let d = dir();
    let path = d.path().join("memory.db");
    let db = memory(&path);
    for i in 0..30 {
        act(
            &db,
            &format!("2026-11-01T11:{i:02}:00Z"),
            "web",
            0,
            if i % 2 == 0 { "note" } else { "Checked" },
            "looked, all fine",
        );
    }
    act(&db, "2026-11-01T10:00:00Z", "web", 5, "label", "queued it");
    let got = workshop_sync::read(&path, &names(&["web"])).unwrap();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].verb, "label");
}

/// The memory is the agent's sessions' file, in the agent's folder: the
/// workshop reads it where it is and follows no link put in its place, so
/// a link there to a file of the workshop's reads as an error, never as
/// that file's rows.
#[test]
fn the_activity_follows_no_link_in_the_memorys_place() {
    let d = dir();
    let other = d.path().join("other.db");
    let db = memory(&other);
    act(&db, "2026-11-01T10:00:00Z", "web", 1, "label", "theirs");
    drop(db);
    let path = d.path().join("memory.db");
    std::os::unix::fs::symlink(&other, &path).unwrap();
    let got = workshop_sync::read(&path, &names(&["web"]));
    assert!(got.is_err(), "{got:?}");
}
