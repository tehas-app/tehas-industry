//! What the store's tests share.

use std::num::NonZeroU64;
use std::path::Path;

use rusqlite::Connection;
use tehas_ports::{At, StableId};
use testing::TestDir;
use work_orders::{Entry, Kind, Minted, Prefix, RemoteRef, Site, Store, Typed, WorkOrder};

pub fn now() -> At {
    At::new(1_800_000_000)
}

/// `secs` after [`now`].
pub fn at(secs: i64) -> At {
    At::new(now().secs() + secs)
}

pub fn dir() -> TestDir {
    TestDir::new("work-orders")
}

pub fn ta() -> Prefix {
    Prefix::new("TA").unwrap()
}

/// A new store in `d` whose first number is 1.
pub fn made(d: &Path) -> Store {
    Store::create(&d.join("w.db"), &ta(), NonZeroU64::MIN, now()).unwrap()
}

/// A connection beside the store with no setting of the store's own, as a
/// shell opens one: what it cannot do, the file refuses.
pub fn side(d: &Path) -> Connection {
    let db = Connection::open(d.join("w.db")).unwrap();
    // The library's SQLite has this one on, and a shell's has not.
    db.pragma_update(None, "foreign_keys", false).unwrap();
    db
}

/// Every table of the file as text, row by row.
pub fn dump(d: &Path) -> Vec<String> {
    let side = side(d);
    let mut rows = Vec::new();
    for table in ["_store", "s", "_items", "_refs", "_log"] {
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

/// A ticket as a read gave it, with the site's id of it when it was asked.
pub fn ticket(key: &str, stable: Option<&str>) -> RemoteRef {
    RemoteRef {
        system: "made-up".into(),
        site: Site::new("tickets.example").unwrap(),
        kind: Kind::Ticket,
        stable_id: stable.map(|id| StableId::new(id).unwrap()),
        display_key: key.into(),
        url: Some(format!("https://tickets.example/{key}")),
    }
}

pub fn task() -> Typed {
    Typed {
        name: "task".into(),
        word: Some("Task".into()),
    }
}

/// `origin` seen `secs` after [`now`].
pub fn mint_at(store: &mut Store, origin: &RemoteRef, secs: i64) -> Minted {
    store.mint(origin, &task(), at(secs)).unwrap()
}

/// A work order that was not there before.
pub fn new(store: &mut Store, origin: &RemoteRef) -> WorkOrder {
    match mint_at(store, origin, 0) {
        Minted::New(made) => made,
        known => panic!("{known:?}"),
    }
}

pub fn whats(log: &[Entry]) -> Vec<&str> {
    log.iter().map(|e| e.what.as_str()).collect()
}
