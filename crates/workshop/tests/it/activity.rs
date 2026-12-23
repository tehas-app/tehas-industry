//! Millwright's activity, read from its memory as `mw-mem act` writes it.
//! The panel drawn from it is the Interface's.

use std::collections::BTreeSet;
use std::path::Path;

use rusqlite::{Connection, params};
use testing::TestDir;
use workshop_sync::{FailureKind, LATEST};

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
    assert_eq!(kind_of(&path), FailureKind::Other);
}

fn kind_of(path: &Path) -> FailureKind {
    let got = workshop_sync::read(path, &names(&["web"]));
    got.expect_err("it does not read").kind
}

/// What the page says of a memory that did not read is true of it: only
/// content that is no memory "does not read".
#[test]
fn a_memory_that_does_not_read_says_of_which_kind_that_is() {
    let d = dir();
    let garbage = d.path().join("garbage.db");
    std::fs::write(&garbage, "no database at all. ".repeat(100)).unwrap();
    assert_eq!(kind_of(&garbage), FailureKind::Unreadable);

    let form = d.path().join("form.db");
    let db = Connection::open(&form).unwrap();
    db.execute_batch("CREATE TABLE actions (id INTEGER);")
        .unwrap();
    assert_eq!(kind_of(&form), FailureKind::Unreadable, "another form");

    let value = d.path().join("value.db");
    let db = memory(&value);
    act(&db, "2026-11-01T10:00:00Z", "web", 1, "label", "x");
    db.execute("UPDATE actions SET detail = x'ff00'", [])
        .unwrap();
    assert_eq!(kind_of(&value), FailureKind::Unreadable, "no text");

    // A memory whose first page is whole and the rest is not.
    let corrupt = d.path().join("corrupt.db");
    let db = memory(&corrupt);
    act(&db, "2026-11-01T10:00:00Z", "web", 1, "label", "x");
    let page: i64 = db.query_row("PRAGMA page_size", [], |r| r.get(0)).unwrap();
    let page = usize::try_from(page).unwrap();
    drop(db);
    let mut bytes = std::fs::read(&corrupt).unwrap();
    assert!(bytes.len() > page, "one page alone");
    bytes[page..].fill(0xff);
    std::fs::write(&corrupt, bytes).unwrap();
    assert_eq!(kind_of(&corrupt), FailureKind::Unreadable, "corrupt");

    // A folder is no file, whatever is in it.
    assert_eq!(kind_of(d.path()), FailureKind::Other);
}

/// `mw-mem` holds the memory while it writes: a read that waited its time
/// for it says that, and works once it is free.
#[test]
fn a_memory_somebody_holds_is_locked() {
    let d = dir();
    let path = d.path().join("memory.db");
    let db = memory(&path);
    db.execute_batch("BEGIN EXCLUSIVE").unwrap();
    assert_eq!(kind_of(&path), FailureKind::Locked);
    db.execute_batch("COMMIT").unwrap();
    assert!(workshop_sync::read(&path, &names(&["web"])).is_ok());
}
