//! Which work order holds an object, and how one moves.

use work_orders::{Error, Followed, Linked, Minted, RemoteRef, Role, Store, Typed, WorkOrder};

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
    for answer in [Followed::New, Followed::Already] {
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
    store.follow(&moved, &again, "ann", at(6)).unwrap();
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
        Err(Error::Apart {
            old: first.id.clone(),
            new: second.id.clone()
        })
    );
    assert_eq!(holds(&store, &first), [("a/x#12".into(), Role::Origin)]);
    assert_eq!(holds(&store, &second), [("b/y#3".into(), Role::Origin)]);
    assert_eq!(log(&store, &first), ["minted"]);
    assert_eq!(log(&store, &second), ["minted"]);
}

/// The live ticket is the origin, whichever of its old addresses was asked,
/// and however the store came to know the new one.
#[test]
fn the_live_ticket_is_the_origin() {
    let [a, b, c] = [("a/x#1", "I_a"), ("b/y#2", "I_b"), ("c/z#3", "I_c")]
        .map(|(key, id)| ticket(key, Some(id)));
    let moves = |linked: Option<&RemoteRef>, follows: &[(&RemoteRef, &RemoteRef)]| {
        let d = dir();
        let mut store = made(&d);
        let first = new(&mut store, &a);
        if let Some(linked) = linked {
            store.link(&first.id, linked, now()).unwrap();
        }
        for (n, (old, new)) in (1..).zip(follows) {
            store.follow(old, new, "ann", at(n)).unwrap();
        }
        let live = follows[follows.len() - 1].1;
        assert_eq!(
            holds(&store, &first)[0],
            (live.display_key.clone(), Role::Origin)
        );
        let origins = holds(&store, &first).into_iter();
        assert_eq!(origins.filter(|(_, role)| *role == Role::Origin).count(), 1);
        // It gives the type, and asking once more changes nothing.
        let lines = store.log(&first.id).unwrap().len();
        let (old, new) = follows[follows.len() - 1];
        store.follow(old, new, "ann", at(10)).unwrap();
        assert_eq!(store.log(&first.id).unwrap().len(), lines);
        let epic = Typed {
            name: "epic".into(),
            word: Some("Epic".into()),
        };
        store.mint(live, &epic, at(11)).unwrap();
        let found = store.holder(live).unwrap().unwrap();
        assert_eq!(found.work_order.type_name, "epic");
    };
    // One hop was never seen, and then it is told after all.
    moves(None, &[(&a, &b), (&a, &c)]);
    moves(None, &[(&a, &b), (&a, &c), (&b, &c)]);
    // Back at the address it came from.
    moves(None, &[(&a, &b), (&b, &a)]);
    // The new one was linked before the move was known.
    moves(Some(&b), &[(&a, &b)]);
    moves(Some(&c), &[(&a, &b), (&b, &c)]);
}

/// Two programs can tell of two moves in the wrong order.
#[test]
fn an_older_claim_moves_no_origin() {
    let d = dir();
    let mut store = made(&d);
    let [a, b, c] = ["a/x#1", "b/y#2", "c/z#3"].map(|key| ticket(key, None));
    let first = new(&mut store, &a);
    assert_eq!(store.follow(&a, &c, "ann", at(5)), Ok(Followed::New));
    assert_eq!(store.follow(&a, &b, "ann", at(3)), Ok(Followed::New));
    let held = [
        ("c/z#3".into(), Role::Origin),
        ("a/x#1".into(), Role::Linked),
        ("b/y#2".into(), Role::Linked),
    ];
    assert_eq!(holds(&store, &first), held);
    // The same move told again later counts from then, and of two moves in
    // one second the address that came last is the live one.
    assert_eq!(store.follow(&a, &c, "ann", at(9)), Ok(Followed::Already));
    assert_eq!(store.follow(&a, &b, "ann", at(7)), Ok(Followed::Already));
    assert_eq!(store.follow(&c, &a, "ann", at(9)), Ok(Followed::Already));
    assert_eq!(holds(&store, &first), held);
    assert_eq!(store.follow(&c, &a, "ann", at(10)), Ok(Followed::Changed));
    assert_eq!(holds(&store, &first)[0], ("a/x#1".into(), Role::Origin));
}

/// A change is no ticket, wherever it goes. An old address of the origin is
/// the origin, so it stays, and a linked object moves with all its addresses.
#[test]
fn a_linked_object_never_becomes_the_origin() {
    let d = dir();
    let mut store = made(&d);
    let [a, b, change, moved] = ["a/x#1", "b/y#2", "a/x#3", "b/y#4"].map(|key| ticket(key, None));
    let first = new(&mut store, &a);
    store.link(&first.id, &change, now()).unwrap();
    store.follow(&change, &moved, "ann", at(1)).unwrap();
    let again = store.follow(&change, &moved, "ann", at(2));
    assert_eq!(again, Ok(Followed::Already));
    assert_eq!(holds(&store, &first)[0], ("a/x#1".into(), Role::Origin));

    store.follow(&a, &b, "ann", at(3)).unwrap();
    let second = new(&mut store, &ticket("a/x#5", None));
    let answer = store.move_ref(&a, &second.id, "ann", at(4));
    assert_eq!(answer, Err(Error::OriginStays(first.id.clone())));
    store.move_ref(&change, &second.id, "ann", at(5)).unwrap();
    let keys = |of| holds(&store, of).into_iter().map(|(key, _)| key);
    assert!(keys(&first).eq(["b/y#2", "a/x#1"]));
    assert!(keys(&second).eq(["a/x#5", "a/x#3", "b/y#4"]));
    let live: Vec<bool> = store
        .refs(&second.id)
        .unwrap()
        .iter()
        .map(|r| r.live)
        .collect();
    assert_eq!(live, [true, false, true]);
}
