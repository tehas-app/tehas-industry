//! Which work order holds an object, and how one moves.

use work_orders::{Error, Linked, Minted, Role, Store, WorkOrder};

use crate::support::{at, dir, made, mint_at, new, now, ticket, whats};

/// The keys a work order holds, with what each is to it.
fn holds(store: &Store, of: &WorkOrder) -> Vec<(String, Role)> {
    let refs = store.refs(&of.id).unwrap().into_iter();
    refs.map(|r| (r.remote.display_key, r.role)).collect()
}

fn log(store: &Store, of: &WorkOrder) -> Vec<String> {
    let log = store.log(&of.id).unwrap();
    whats(&log).into_iter().map(str::to_owned).collect()
}

#[test]
fn an_object_of_another_work_order_is_not_taken() {
    let d = dir();
    let mut store = made(&d);
    let a = new(&mut store, &ticket("a/x#1", Some("I_1")));
    let b = new(&mut store, &ticket("a/x#2", Some("I_2")));
    let change = ticket("a/x#3", None);
    assert_eq!(store.link(&a.id, &change, now()), Ok(Linked::New));
    assert_eq!(store.link(&a.id, &change, at(5)), Ok(Linked::Already));
    let held = Err(Error::HeldBy {
        holder: a.id.clone(),
    });
    assert_eq!(store.link(&b.id, &change, now()), held);
    assert_eq!(
        store.link(&b.id, &ticket("a/x#1", Some("I_1")), now()),
        held
    );
    assert_eq!(
        holds(&store, &a),
        [
            ("a/x#1".into(), Role::Origin),
            ("a/x#3".into(), Role::Linked)
        ]
    );
    assert_eq!(holds(&store, &b), [("a/x#2".into(), Role::Origin)]);
    assert_eq!(log(&store, &a), ["minted", "linked"]);
    assert_eq!(log(&store, &b), ["minted"]);
    assert_eq!(store.refs(&a.id).unwrap()[1].verified_at, at(5));
}

#[test]
fn an_origin_does_not_move() {
    let d = dir();
    let mut store = made(&d);
    let a = new(&mut store, &ticket("a/x#1", None));
    let b = new(&mut store, &ticket("a/x#2", None));
    let change = ticket("a/x#3", None);
    let nobodys = Err(Error::NotHeld {
        display_key: "a/x#3".into(),
    });
    assert_eq!(store.move_ref(&change, &b.id, "ann", now()), nobodys);
    store.link(&a.id, &change, now()).unwrap();
    for _ in 0..2 {
        store.move_ref(&change, &b.id, "ann", now()).unwrap();
        assert_eq!(holds(&store, &a), [("a/x#1".into(), Role::Origin)]);
        assert_eq!(holds(&store, &b).len(), 2);
        assert_eq!(log(&store, &a), ["minted", "linked", "ref-moved"]);
        assert_eq!(log(&store, &b), ["minted", "ref-moved"]);
    }
    let origin = ticket("a/x#1", None);
    let answer = store.move_ref(&origin, &b.id, "ann", now());
    assert_eq!(answer, Err(Error::OriginStays(a.id.clone())));
    let answer = store.move_ref(&change, &a.id, "", now());
    assert_eq!(answer, Err(Error::BadValue("person")));
}

/// A site that gives a moved ticket a new id and a new key: only the old
/// address says where it went, so the caller has to tell the store.
#[test]
fn a_ticket_with_a_new_id_is_followed() {
    let d = dir();
    let mut store = made(&d);
    let old = ticket("a/x#12", Some("I_old"));
    let moved = ticket("b/y#3", Some("I_new"));
    let nobodys = Err(Error::NotHeld {
        display_key: "a/x#12".into(),
    });
    assert_eq!(store.follow(&old, &moved, "ann", now()), nobodys);
    let first = new(&mut store, &old);
    for answer in [Linked::New, Linked::Already] {
        assert_eq!(store.follow(&old, &moved, "ann", now()), Ok(answer));
        assert_eq!(
            holds(&store, &first),
            [
                ("b/y#3".into(), Role::Origin),
                ("a/x#12".into(), Role::Linked)
            ]
        );
        assert_eq!(log(&store, &first), ["minted", "moved"]);
    }
    for seen in [&old, &moved] {
        let minted = mint_at(&mut store, seen, 5);
        assert!(
            matches!(&minted, Minted::Known { work_order, twin: None } if *work_order == first),
            "{minted:?}"
        );
    }
    // It moves on, and a linked object stays one.
    let again = ticket("c/z#1", Some("I_newer"));
    store.follow(&moved, &again, "ann", now()).unwrap();
    assert_eq!(holds(&store, &first)[0], ("c/z#1".into(), Role::Origin));
    let change = ticket("a/x#13", None);
    store.link(&first.id, &change, now()).unwrap();
    store
        .follow(&change, &ticket("b/y#4", None), "ann", now())
        .unwrap();
    let held = holds(&store, &first);
    assert_eq!(held.len(), 5);
    assert_eq!(held[4], ("b/y#4".into(), Role::Linked));
}

#[test]
fn a_followed_ticket_that_has_a_work_order_is_not_joined() {
    let d = dir();
    let mut store = made(&d);
    let old = ticket("a/x#12", Some("I_old"));
    let moved = ticket("b/y#3", Some("I_new"));
    let first = new(&mut store, &old);
    let second = new(&mut store, &moved);
    let answer = store.follow(&old, &moved, "ann", now());
    assert_eq!(
        answer,
        Err(Error::HeldBy {
            holder: second.id.clone()
        })
    );
    assert_eq!(holds(&store, &first), [("a/x#12".into(), Role::Origin)]);
    assert_eq!(holds(&store, &second), [("b/y#3".into(), Role::Origin)]);
    assert_eq!(log(&store, &first), ["minted"]);
    assert_eq!(log(&store, &second), ["minted"]);
}
