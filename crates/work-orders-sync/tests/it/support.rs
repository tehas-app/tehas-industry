//! What the tests share.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::path::Path;

use tehas_ports::{At, StableId};
use testing::TestDir;
use work_orders::{Kind, Prefix, RemoteRef, Site, Store, Typed, WorkOrder};
use work_orders_sync::{Parent, Report, Seen, key, take_in};

/// `secs` after the time the tests begin.
pub fn at(secs: i64) -> At {
    At::new(1_800_000_000 + secs)
}

pub fn dir() -> TestDir {
    TestDir::new("work-orders-sync")
}

pub fn made(d: &Path) -> Store {
    let prefix = Prefix::new("TA").unwrap();
    std::fs::create_dir_all(d).unwrap();
    Store::create(&d.join("w.db"), &prefix, NonZeroU64::MIN, at(0)).unwrap()
}

/// The ticket `n` of `repo`, with an id of the site.
pub fn ticket(repo: &str, n: u64) -> RemoteRef {
    RemoteRef {
        system: "made-up".into(),
        site: Site::new("tickets.example").unwrap(),
        kind: Kind::Ticket,
        stable_id: Some(StableId::new(format!("I_{repo}_{n}")).unwrap()),
        display_key: key(repo, n),
        url: Some(format!("https://tickets.example/{repo}/{n}")),
    }
}

pub fn typed(name: &str, word: &str) -> Typed {
    Typed {
        name: name.into(),
        word: Some(word.into()),
    }
}

/// An open task `n` of `acme/web` with no parent, filed and read at the start.
pub fn seen(n: u64) -> Seen {
    Seen {
        remote: ticket("acme/web", n),
        typed: typed("task", "none"),
        open: true,
        parent: Parent::None,
        created: at(0),
        read_at: at(0),
    }
}

/// A pass over `seen` in which only an epic holds parts.
pub fn pass(store: &mut Store, seen: &[Seen]) -> Report {
    let parts = BTreeSet::from(["epic".to_owned()]);
    take_in(store, seen, &BTreeSet::new(), &parts, "made-up", at(1000)).unwrap()
}

/// The work order that holds `remote`.
pub fn of(store: &Store, remote: &RemoteRef) -> WorkOrder {
    let found = store.holder(remote).unwrap();
    found.expect("a work order").work_order
}

/// What the log of the work order of `seen` tells, in words.
pub fn whats(store: &Store, seen: &Seen) -> Vec<String> {
    let log = store.log(&of(store, &seen.remote).id).unwrap();
    log.into_iter().map(|e| e.what).collect()
}
