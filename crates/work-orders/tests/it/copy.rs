//! A copy of the store, and a store made from one.

use std::num::{NonZeroU8, NonZeroU64};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use work_orders::{About, Error, Prefix, State, Store};

use crate::support::{at, dir, dump, made, new, now, side, ta, ticket};

fn first(n: u64) -> NonZeroU64 {
    NonZeroU64::new(n).unwrap()
}

/// The files in `d`, by name.
fn files(d: &Path) -> Vec<String> {
    let all = std::fs::read_dir(d).unwrap();
    let mut names: Vec<String> = all
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Two work orders in `d`, and a copy of them in `into`.
fn copied(d: &Path, into: &Path) -> (Store, PathBuf) {
    let mut store = made(d);
    let a = new(&mut store, &ticket("a/x#1", Some("I_1"))).id;
    let b = new(&mut store, &ticket("a/x#2", None)).id;
    store.merge(&a, &[b], "ann", at(1)).unwrap();
    let copy = into.join("w.db");
    store.copy_to(&copy).unwrap();
    (store, copy)
}

#[test]
fn a_copy_is_the_store() {
    let [d, into] = [dir(), dir()];
    let (mut store, copy) = copied(&d, &into);
    assert_eq!(files(&into), ["w.db"]);
    let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let before = dump(&into);
    assert_eq!(before, dump(&d));
    // It is of one moment, and is never written over.
    new(&mut store, &ticket("a/x#3", None));
    let exists = Err(Error::Exists { path: copy.clone() });
    assert_eq!(store.copy_to(&copy), exists);
    assert_eq!(dump(&into), before);
    let mut opened = Store::open(&copy, &ta()).unwrap();
    assert_eq!(new(&mut opened, &ticket("a/x#4", None)).short.number, 3);
}

#[test]
fn a_restore_goes_on_above() {
    let [d, into, to] = [dir(), dir(), dir()];
    let (_, copy) = copied(&d, &into);
    let bytes = std::fs::read(&copy).unwrap();
    let path = to.join("w.db");
    drop(Store::restore(&copy, &path, &ta(), first(9)).unwrap());
    assert_eq!(files(&to), ["w.db"]);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let mut restored = Store::open(&path, &ta()).unwrap();
    let journal: String = side(&to)
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    assert_eq!(journal, "wal");
    // All but the first row, which has the next number.
    assert_eq!(dump(&to)[1..], dump(&into)[1..]);
    assert_eq!(new(&mut restored, &ticket("a/x#3", None)).short.number, 9);
    assert!(std::fs::read(&copy).unwrap() == bytes, "the copy changed");
}

#[test]
fn a_low_first_number_is_refused() {
    let [d, into, to] = [dir(), dir(), dir()];
    let (_, copy) = copied(&d, &into);
    let path = to.join("w.db");
    let low = Store::restore(&copy, &path, &ta(), first(2)).err();
    assert_eq!(low, Some(Error::LowFirst { next: 3 }));
    assert_eq!(files(&to), Vec::<String>::new());
    Store::restore(&copy, &path, &ta(), first(3)).unwrap();
}

#[test]
fn a_store_is_not_written_over() {
    let [d, into] = [dir(), dir()];
    let (store, copy) = copied(&d, &into);
    drop(store);
    let before = dump(&d);
    let path = d.join("w.db");
    let there = Store::restore(&copy, &path, &ta(), first(9)).err();
    assert_eq!(there, Some(Error::Exists { path }));
    assert_eq!(files(&d), ["w.db"]);
    assert_eq!(dump(&d), before);
}

/// SQLite would play an old one into the store that is made. A file that a
/// restore was cut short on is left for a person too.
#[test]
fn an_old_wal_is_refused() {
    let [d, into] = [dir(), dir()];
    let (_, copy) = copied(&d, &into);
    for left in ["w.db-wal", "w.db-shm", "w.db-journal", "w.db.new"] {
        let to = dir();
        let path = to.join(left);
        std::fs::write(&path, "left").unwrap();
        let there = Store::restore(&copy, &to.join("w.db"), &ta(), first(9)).err();
        assert_eq!(there, Some(Error::Exists { path }));
        assert_eq!(files(&to), [left]);
        assert_eq!(std::fs::read(to.join(left)).unwrap(), b"left");
    }
}

#[test]
fn what_is_no_copy_is_refused() {
    let [d, into, to] = [dir(), dir(), dir()];
    let (_, copy) = copied(&d, &into);
    let restore = |copy: &Path, prefix: &Prefix| {
        let answer = Store::restore(copy, &to.join("w.db"), prefix, first(9)).err();
        assert_eq!(files(&to), Vec::<String>::new());
        answer
    };
    let path = into.join("none.db");
    assert_eq!(
        restore(&path, &ta()),
        Some(Error::NotMade { path: path.clone() })
    );
    assert!(!path.exists());
    std::fs::write(&path, "a text that is no database. ".repeat(40)).unwrap();
    assert_eq!(restore(&path, &ta()), Some(Error::NotOurs { path }));
    let asked = Prefix::new("AB").unwrap();
    let kept = ta();
    let changed = Error::PrefixChanged {
        kept,
        asked: asked.clone(),
    };
    assert_eq!(restore(&copy, &asked), Some(changed));
    side(&into).pragma_update(None, "user_version", 2).unwrap();
    let newer = Error::Newer {
        path: copy.clone(),
        found: 2,
        known: 1,
    };
    assert_eq!(restore(&copy, &ta()), Some(newer));
}

#[test]
fn a_store_says_what_it_is() {
    let [d, into] = [dir(), dir()];
    let mut store = made(&d);
    let mut about = About {
        prefix: ta(),
        next: 1,
        made_at: now(),
        states: Vec::new(),
    };
    assert_eq!(store.about(), Ok(about.clone()));
    let ids = ["a/x#1", "a/x#2", "a/x#3"].map(|key| new(&mut store, &ticket(key, None)).id);
    store
        .set_state(&ids[0], State::Closed, "ann", now())
        .unwrap();
    store.split(&ids[1], NonZeroU8::MIN, "ann", now()).unwrap();
    about.next = 5;
    about.states = vec![(State::Closed, 1), (State::Open, 2), (State::Split, 1)];
    assert_eq!(store.about(), Ok(about.clone()));
    // A file says it too, with no prefix asked and nothing written.
    let copy = into.join("w.db");
    store.copy_to(&copy).unwrap();
    let bytes = std::fs::read(&copy).unwrap();
    assert_eq!(About::read(&copy), Ok(about.clone()));
    assert_eq!(files(&into), ["w.db"]);
    assert!(std::fs::read(&copy).unwrap() == bytes, "the copy changed");
    assert_eq!(About::read(&d.join("w.db")), Ok(about));
    let path = into.join("none.db");
    assert_eq!(About::read(&path), Err(Error::NotMade { path }));
}
