//! The waits a session reads from a report, kept in the workshop's store:
//! the one deck the session and the page share. The waits themselves are
//! workshop-sessions' tests/it/waits.rs.

use workshop_sessions::ask::{WaitRow, waits_of};
use workshop_sessions::session::Keep;
use workshop_sync::store::Store;

/// A report that names two waits, as the skill teaches the model to write it.
fn report() -> &'static str {
    include_str!("../../../workshop-sessions/tests/fixtures/waits-report.md")
}

fn rows(at: i64) -> Vec<WaitRow> {
    waits_of(report(), at)
}

/// The store is the one deck: the session that reads the reports and the
/// server that serves the page reach it and nothing else.
#[test]
fn the_store_holds_one_deck_for_the_session_and_the_page() {
    let d = dir("waits-store");
    let store = Store::open(&d.join("c.db")).unwrap();
    let at = 1_700_000_000;

    // Nothing has been said yet: an empty deck, not a missing one.
    assert!(store.waits("acme").unwrap().kept(at).is_empty());

    // What the session read from a report survives to whoever asks next,
    // which is the page, and the next start of the process.
    let mut held = store.waits("acme").unwrap();
    held.record(rows(at));
    store.set_waits("acme", &held).unwrap();
    let read = store.waits("acme").unwrap();
    assert_eq!(read.kept(at).len(), 2);
    assert_eq!(read.kept(at)[0].question, "Read and merge, or restart?");
    assert_eq!(read.kept(at)[0].options, vec!["Read and merge", "Leave it"]);

    // A deck is per factory: one factory's waits are not another's.
    assert!(store.waits("other").unwrap().kept(at).is_empty());

    // The press is written, not just remembered.
    let mut again = store.waits("acme").unwrap();
    assert!(again.pressed(1260));
    store.set_waits("acme", &again).unwrap();
    assert_eq!(
        store
            .waits("acme")
            .unwrap()
            .kept(at)
            .iter()
            .map(|r| r.issue)
            .collect::<Vec<_>>(),
        vec![1207]
    );
}

/// A row that does not read is an error, not an empty deck: a caller told
/// "nothing waits" by a corrupted row would answer that or, worse, write
/// the emptiness back. An absent key stays the ordinary empty.
#[test]
fn a_waits_row_that_does_not_read_is_an_error() {
    let d = dir("waits-poison");
    let db = d.join("chat.db");
    Store::open(&db).unwrap();
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute(
        "INSERT INTO kv (factory, key, value) VALUES ('acme', 'waits', 'not json')",
        [],
    )
    .unwrap();
    let store = Store::open(&db).unwrap();
    let e = store.waits("acme").err().unwrap();
    assert!(e.contains("waits"), "{e}");
    assert!(store.waits("other").unwrap().kept(1_700_000_000).is_empty());
}

fn dir(tag: &str) -> testing::TestDir {
    testing::TestDir::new(&format!("industry-waits-{tag}"))
}
