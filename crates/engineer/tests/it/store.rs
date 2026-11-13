//! The store's numbers: SQLite keeps i64, the store's types are u64, and a
//! number that does not fit refuses its row by field and row.

use engineer::decide::Pull;
use engineer::store::Store;
use testing::TestDir;

const NOW: i64 = 1_780_000_000;

fn pull(number: u64) -> Pull {
    Pull {
        number,
        url: format!("https://github.com/acme/web/pull/{number}"),
        head: "tehas/issue-5".to_owned(),
        author: "tehas-bot[bot]".to_owned(),
        merged_at: NOW - 600,
    }
}

#[test]
fn a_number_sqlite_cannot_keep_is_refused_by_field_and_row() {
    let dir = TestDir::new("engineer-store-too-large");
    let mut s = Store::open(&dir.join("engineer.db")).unwrap();
    let err = s
        .record_read("acme-web", &[(pull(12), u64::MAX)], NOW, NOW)
        .unwrap_err();
    assert!(
        err.contains("issue 18446744073709551615 of cycle acme-web #12 is too large"),
        "{err}"
    );
    assert!(
        s.found("acme-web").unwrap().is_empty(),
        "nothing was written"
    );
    assert!(s.spend(20_000, u64::MAX).is_err());
}

#[test]
fn a_number_below_zero_in_the_store_refuses_its_row() {
    let dir = TestDir::new("engineer-store-below-zero");
    let path = dir.join("engineer.db");
    let mut s = Store::open(&path).unwrap();
    s.record_read("acme-web", &[(pull(12), 5)], NOW, NOW)
        .unwrap();
    s.spend(20_000, 7).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute("UPDATE cycles SET issue = -5", []).unwrap();
    db.execute("UPDATE spend SET tokens = -7", []).unwrap();
    let err = s.found("acme-web").unwrap_err();
    assert!(
        err.contains("issue -5 of cycle acme-web #12 is below zero"),
        "{err}"
    );
    assert!(s.cycle("acme-web", 12).is_err());
    // A day whose spend went wrong has no room to spend: it is not read as 0.
    let err = s.spent(20_000).unwrap_err();
    assert!(err.contains("tokens -7 of spend of day 20000"), "{err}");
}
