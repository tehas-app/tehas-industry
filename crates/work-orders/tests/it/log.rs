//! The log of a work order.

use std::collections::BTreeMap;
use std::slice;

use work_orders::{Appended, Error};

use crate::support::{at, dir, made, new, now, side, ticket, whats};

#[test]
fn a_line_cannot_be_changed_or_taken_out() {
    let d = dir();
    let mut store = made(&d);
    let id = new(&mut store, &ticket("a/x#12", None)).id;
    let side = side(&d);
    side.execute(
        "INSERT INTO work_order_log SELECT work_order, 9, at, 'ran', 'the-key', '{}' FROM work_order_log",
        [],
    )
    .unwrap();
    let before = store.log(&id).unwrap();
    for by_hand in [
        "UPDATE work_order_log SET what = 'something else'",
        "DELETE FROM work_order_log",
        "INSERT OR REPLACE INTO work_order_log
           SELECT work_order, seq, at, 'something else', source_key, detail FROM work_order_log",
        "INSERT OR REPLACE INTO work_order_log
           SELECT work_order, seq + 1, at, what, 'the-key', detail FROM work_order_log",
    ] {
        let e = side.execute(by_hand, []).unwrap_err().to_string();
        assert!(e.contains("append only"), "{by_hand}: {e}");
    }
    assert_eq!(store.log(&id).unwrap(), before);
}

#[test]
fn a_repeat_writes_nothing() {
    let d = dir();
    let mut store = made(&d);
    let id = new(&mut store, &ticket("a/x#1", None)).id;
    let other = new(&mut store, &ticket("a/x#2", None)).id;
    let detail = BTreeMap::from([("model", "one"), ("worker", "w-1")]);
    let same = |same| Ok(Appended::Repeat { same });
    let answer = store.append(&id, "cycle-7", "started", &detail, now());
    assert_eq!(answer, Ok(Appended::New));
    let answer = store.append(&id, "cycle-7", "started", &detail, at(5));
    assert_eq!(answer, same(true));
    let before = store.log(&id).unwrap();
    assert_eq!(whats(&before), ["minted", "started"]);
    assert_eq!((before[1].seq, before[1].at), (2, now()));
    assert_eq!(before[1].source_key.as_deref(), Some("cycle-7"));
    assert_eq!(before[1].detail, r#"{"model":"one","worker":"w-1"}"#);

    let answer = store.append(&id, "cycle-7", "started", &"something else", now());
    assert_eq!(answer, same(false));
    let answer = store.append(&id, "cycle-7", "ended", &detail, now());
    assert_eq!(answer, same(false));
    let answer = store.append(&other, "cycle-7", "started", &detail, now());
    assert_eq!(answer, same(false));
    assert_eq!(store.log(&id).unwrap(), before);
    assert_eq!(whats(&store.log(&other).unwrap()), ["minted"]);
}

#[test]
fn a_line_that_cannot_be_kept_is_refused() {
    let d = dir();
    let mut store = made(&d);
    let id = new(&mut store, &ticket("a/x#1", None)).id;
    // With its two quotes.
    let longest = "x".repeat(16 * 1024 - 2);
    let answer = store.append(&id, "k", "said", &format!("{longest}x"), now());
    assert_eq!(answer, Err(Error::BadValue("detail")));
    let answer = store.append(&id, "", "said", &"", now());
    assert_eq!(answer, Err(Error::BadValue("source key")));
    let answer = store.append(&id, "k", "", &"", now());
    assert_eq!(answer, Err(Error::BadValue("word for what happened")));
    let answer = store.append(&id, "k", "said", &longest, now());
    assert_eq!(answer, Ok(Appended::New));
}

#[test]
fn an_entry_for_a_merged_one_goes_to_its_survivor() {
    let d = dir();
    let mut store = made(&d);
    let a = new(&mut store, &ticket("a/x#1", None)).id;
    let b = new(&mut store, &ticket("a/x#2", None)).id;
    store.append(&b, "k-1", "ran", &"", now()).unwrap();
    store.merge(&a, slice::from_ref(&b), "ann", now()).unwrap();
    let answer = store.append(&b, "k-2", "ran", &"", now());
    assert_eq!(answer, Ok(Appended::New));
    // An old line stays where it was written, and is known by either id.
    for id in [&a, &b] {
        let answer = store.append(id, "k-1", "ran", &"", now());
        assert_eq!(answer, Ok(Appended::Repeat { same: true }));
    }
    assert_eq!(whats(&store.log(&a).unwrap()), ["minted", "merged", "ran"]);
    assert_eq!(whats(&store.log(&b).unwrap()), ["minted", "ran", "merged"]);
}
