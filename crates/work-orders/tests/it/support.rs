//! What the store's tests share.

use std::num::NonZeroU64;
use std::path::Path;

use rusqlite::Connection;
use tehas_ports::{At, StableId};
use testing::TestDir;
use work_orders::{Entry, Kind, Minted, Prefix, RemoteRef, Store, Typed, WorkOrder};

pub fn now() -> At {
    At::new(1_800_000_000)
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

/// A connection beside the store, set as the store sets its own.
pub fn side(d: &Path) -> Connection {
    let db = Connection::open(d.join("w.db")).unwrap();
    db.execute_batch("PRAGMA foreign_keys = ON; PRAGMA recursive_triggers = ON;")
        .unwrap();
    db
}

/// A ticket as a read gave it, with the site's id of it when it was asked.
pub fn ticket(key: &str, stable: Option<&str>) -> RemoteRef {
    RemoteRef {
        system: "made-up".into(),
        site: "tickets.example".into(),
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
    let at = At::new(now().secs() + secs);
    store.mint(origin, &task(), at).unwrap()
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
