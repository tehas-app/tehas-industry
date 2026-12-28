//! Changes that a read of a ticket asks for, in the order of the reads.

use work_orders::{Change, Error, Minted, State, Store};

use crate::support::{at, dir, dump, made, new, now, task, ticket, whats};

const CLOSE: Change<'_> = Change::State(State::Closed, "site");

fn taken(store: &Store, key: &str) -> Option<tehas_ports::At> {
    let found = store.held(&ticket(key, None)).unwrap();
    found.unwrap().1.taken_at
}

#[test]
fn an_older_read_changes_nothing() {
    let d = dir();
    let mut store = made(&d);
    let a = ticket("a/x#1", None);
    let above = new(&mut store, &ticket("a/x#2", None)).id;
    let task = task();
    let made = store
        .take(&a, Change::Ticket(&task), at(5), at(50))
        .unwrap();
    let Some(Minted::New(of)) = made else {
        panic!("{made:?}");
    };
    assert_eq!(taken(&store, "a/x#1"), Some(at(5)));
    let closed = store.take(&a, CLOSE, at(10), at(50)).unwrap();
    assert!(
        matches!(&closed, Some(Minted::Known { work_order, .. }) if work_order.state == State::Closed),
        "{closed:?}"
    );
    assert_eq!(taken(&store, "a/x#1"), Some(at(10)));
    let before = dump(&d);
    for change in [
        Change::Ticket(&task),
        Change::State(State::Open, "site"),
        Change::Parent(Some(&above)),
        Change::Parent(None),
    ] {
        assert_eq!(store.take(&a, change, at(9), at(50)), Ok(None));
    }
    assert_eq!(dump(&d), before);
    // One of the same second goes on where the first was cut short.
    store
        .take(&a, Change::Parent(Some(&above)), at(10), at(50))
        .unwrap();
    store
        .take(&a, Change::Parent(None), at(11), at(50))
        .unwrap();
    let log = store.log(&of.id).unwrap();
    assert_eq!(
        whats(&log),
        ["minted", "state-set", "parent-set", "parent-cleared"]
    );
    // What happens has the time it happened, and the ticket that of the read.
    assert_eq!((log[0].at, log[1].at), (at(5), at(50)));
}

/// Another program's read says nothing of the state, so it is not noted.
#[test]
fn a_plain_mint_is_not_noted() {
    let d = dir();
    let mut store = made(&d);
    let a = ticket("a/x#1", None);
    new(&mut store, &a);
    store.mint(&a, &task(), at(20)).unwrap();
    assert_eq!(taken(&store, "a/x#1"), None);
    assert!(store.take(&a, CLOSE, at(10), at(50)).unwrap().is_some());
}

#[test]
fn only_the_live_origin_speaks() {
    let d = dir();
    let mut store = made(&d);
    let [a, b, c] = ["a/x#1", "a/x#2", "a/x#3"].map(|key| ticket(key, None));
    assert_eq!(store.take(&a, CLOSE, now(), now()), Ok(None));
    let of = new(&mut store, &a).id;
    store.follow(&a, &b, "ann", at(1)).unwrap();
    store.link(&of, &c, now()).unwrap();
    for silent in [&a, &c] {
        assert_eq!(store.take(silent, CLOSE, at(5), at(5)), Ok(None));
    }
    assert!(store.take(&b, CLOSE, at(5), at(5)).unwrap().is_some());
}

/// A change that is refused leaves the time of the read as it was.
#[test]
fn a_refused_change_is_not_noted() {
    let d = dir();
    let mut store = made(&d);
    let a = ticket("a/x#1", None);
    let of = new(&mut store, &a).id;
    let itself = store.take(&a, Change::Parent(Some(&of)), at(5), at(5));
    assert_eq!(itself, Err(Error::Itself(of)));
    assert_eq!(taken(&store, "a/x#1"), None);
}

/// The time is of the address: a row at the new one can have been read before
/// the last read of the old one, and is the only one that speaks now.
#[test]
fn a_new_address_starts_with_no_time() {
    let d = dir();
    let mut store = made(&d);
    let [a, b] = ["a/x#1", "a/x#2"].map(|key| ticket(key, None));
    let task = task();
    store
        .take(&a, Change::Ticket(&task), at(10), at(10))
        .unwrap();
    store.follow(&a, &b, "ann", at(8)).unwrap();
    let closed = store.take(&b, CLOSE, at(8), at(11)).unwrap();
    assert!(
        matches!(&closed, Some(Minted::Known { work_order, .. }) if work_order.state == State::Closed),
        "{closed:?}"
    );
}
