//! A ticket and its addresses: which one is live, and which ticket defined
//! the work order.

use std::num::NonZeroU8;
use std::slice;

use tehas_ports::WorkOrderId;
use work_orders::{Error, RemoteRef, Role, State, Store, Typed};

use crate::support::{at, dir, made, new, now, ticket};

fn addresses<const N: usize>(names: [&str; N]) -> [RemoteRef; N] {
    names.map(|name| ticket(&format!("{name}/x#1"), Some(name)))
}

/// `live` is the origin of its work order, and a read of it gives the type.
fn is_the_origin(store: &mut Store, live: &RemoteRef, secs: i64) {
    let found = store.holder(live).unwrap().unwrap().work_order;
    let refs = store.refs(&found.id).unwrap();
    let origins: Vec<&str> = refs
        .iter()
        .filter(|r| r.role == Role::Origin)
        .map(|r| r.remote.display_key.as_str())
        .collect();
    assert_eq!(origins, [live.display_key.as_str()]);
    let epic = Typed {
        name: "epic".into(),
        word: Some("Epic".into()),
    };
    store.mint(live, &epic, at(secs)).unwrap();
    let found = store.holder(live).unwrap().unwrap().work_order;
    assert_eq!(found.type_name, "epic");
}

#[test]
fn a_survivor_with_no_origin_takes_the_merged_ones() {
    let d = dir();
    let mut store = made(&d);
    let [a, t, u] = addresses(["a", "t", "u"]);
    let whole = new(&mut store, &a).id;
    let of_t = new(&mut store, &t).id;
    let of_u = new(&mut store, &u).id;
    let part = store.split(&whole, NonZeroU8::MIN, "ann", now()).unwrap();
    // The oldest by number, whatever the order of the list.
    store
        .merge(&part[0].id, &[of_u, of_t], "ann", now())
        .unwrap();
    is_the_origin(&mut store, &t, 5);
}

#[test]
fn a_move_told_late_still_adds_an_address_of_the_ticket() {
    let d = dir();
    let mut store = made(&d);
    let [a, b, c, e] = addresses(["a", "b", "c", "e"]);
    new(&mut store, &a);
    store.follow(&a, &c, "ann", at(5)).unwrap();
    store.follow(&a, &b, "ann", at(3)).unwrap();
    store.follow(&b, &e, "ann", at(9)).unwrap();
    is_the_origin(&mut store, &e, 10);
}

#[test]
fn a_move_told_again_after_a_merge_makes_the_two_one_ticket() {
    let d = dir();
    let mut store = made(&d);
    let [a, b, c] = addresses(["a", "b", "c"]);
    let of_a = new(&mut store, &a).id;
    let of_b = new(&mut store, &b).id;
    assert!(store.follow(&a, &b, "ann", at(1)).is_err());
    store
        .merge(&of_b, slice::from_ref(&of_a), "ann", at(2))
        .unwrap();
    store.follow(&a, &b, "ann", at(3)).unwrap();
    store.follow(&a, &c, "ann", at(4)).unwrap();
    is_the_origin(&mut store, &c, 5);
}

#[test]
fn a_merge_asked_again_succeeds_when_its_survivor_was_merged_since() {
    let d = dir();
    let mut store = made(&d);
    let [a, b, c] = addresses(["a", "b", "c"]).map(|t| new(&mut store, &t).id);
    store.merge(&a, slice::from_ref(&b), "ann", now()).unwrap();
    store.merge(&c, slice::from_ref(&a), "ann", now()).unwrap();
    let last = store.merge(&a, slice::from_ref(&b), "ann", now()).unwrap();
    assert_eq!(last.id, c, "the one that stands for them");
}

/// The other way round: the one that took it over was merged into nothing.
#[test]
fn a_merge_into_one_that_was_merged_is_refused() {
    let d = dir();
    let mut store = made(&d);
    let [a, b] = addresses(["a", "b"]).map(|t| new(&mut store, &t).id);
    store.merge(&b, slice::from_ref(&a), "ann", now()).unwrap();
    let merge = |store: &mut Store| store.merge(&a, slice::from_ref(&b), "ann", now());
    let refused = |id: &WorkOrderId, is| Err(Error::State { id: id.clone(), is });
    assert_eq!(merge(&mut store), refused(&a, State::Merged));
    store.split(&b, NonZeroU8::MIN, "ann", now()).unwrap();
    assert_eq!(merge(&mut store), refused(&b, State::Split));
}
