//! Joining work orders into one, and splitting one in parts.

use std::num::NonZeroU8;
use std::slice;

use tehas_ports::WorkOrderId;
use work_orders::{Error, Followed, Linked, Minted, Name, Relation, Resolved, Role, State, Store};

use crate::support::{at, dir, dump, made, mint_at, new, now, side, ticket, whats};

/// Work orders for `a/x#1` and on, each with a site's id.
fn some<const N: usize>(store: &mut Store) -> [WorkOrderId; N] {
    std::array::from_fn(|n| {
        let n = n + 1;
        new(store, &ticket(&format!("a/x#{n}"), Some(&format!("I_{n}")))).id
    })
}

fn state(store: &Store, id: &WorkOrderId) -> State {
    let log = store.log(id).unwrap();
    assert!(!log.is_empty());
    let found = store.resolve(&Name::Id(id.clone())).unwrap().unwrap();
    match found.redirected_from {
        Some(_) => State::Merged,
        None => found.work_order.state,
    }
}

#[test]
fn a_merge_moves_every_reference_and_keeps_one_origin() {
    let d = dir();
    let mut store = made(&d);
    let [a, b, c] = some(&mut store);
    store.link(&b, &ticket("a/x#9", None), now()).unwrap();
    store.set_parent(&c, &b, now()).unwrap();
    let survivor = store.merge(&a, slice::from_ref(&b), "ann", at(5)).unwrap();
    assert_eq!((&survivor.id, survivor.state), (&a, State::Open));
    let refs = store.refs(&a).unwrap().into_iter();
    let held: Vec<_> = refs.map(|r| (r.remote.display_key, r.role)).collect();
    let want = [
        ("a/x#1".to_owned(), Role::Origin),
        ("a/x#2".to_owned(), Role::Linked),
        ("a/x#9".to_owned(), Role::Linked),
    ];
    assert_eq!(held, want);
    assert_eq!(store.refs(&b).unwrap(), []);
    assert_eq!(state(&store, &b), State::Merged);
    let part = store.resolve(&Name::Id(c)).unwrap().unwrap().work_order;
    assert_eq!(part.parent, Some((a.clone(), Relation::PartOf)));
    // Both logs say it, and whose origin the object was.
    for id in [&a, &b] {
        let log = store.log(id).unwrap();
        let line = log.last().unwrap();
        assert_eq!((line.what.as_str(), line.at), ("merged", at(5)));
        for says in [
            a.as_str(),
            b.as_str(),
            "a/x#2",
            "ann",
            r#""origin_taken":false"#,
        ] {
            assert!(line.detail.contains(says), "{says}: {}", line.detail);
        }
    }
    // A ticket of the merged one is the survivor's, and moves as a linked one.
    let theirs = ticket("a/x#2", Some("I_2"));
    let minted = mint_at(&mut store, &theirs, 6);
    assert!(matches!(minted, Minted::Known { work_order, .. } if work_order == survivor));
    let moved = store.follow(&theirs, &ticket("b/y#2", Some("I_n")), "ann", at(7));
    assert_eq!(moved, Ok(Followed::New));
    assert_eq!(store.refs(&a).unwrap()[0].remote.display_key, "a/x#1");
}

#[test]
fn an_old_id_and_an_old_number_answer_the_survivor() {
    let d = dir();
    let mut store = made(&d);
    let [a, b, c, e] = some(&mut store);
    store.merge(&b, slice::from_ref(&a), "ann", now()).unwrap();
    store.merge(&c, slice::from_ref(&b), "ann", now()).unwrap();
    let last = store.resolve(&Name::Id(c.clone())).unwrap().unwrap();
    assert_eq!(last.redirected_from, None);
    for (name, asked) in [("TA-1", &a), (a.as_str(), &a), ("TA-2", &b)] {
        let found = store.resolve(&name.parse().unwrap()).unwrap();
        let want = Resolved {
            work_order: last.work_order.clone(),
            redirected_from: Some(asked.clone()),
        };
        assert_eq!(found, Some(want), "{name}");
    }

    // What is said of a merged one goes to the survivor, or is refused.
    let object = ticket("a/x#9", None);
    assert_eq!(store.link(&a, &object, now()), Ok(Linked::New));
    assert_eq!(store.refs(&c).unwrap().len(), 4);
    let other = ticket("a/x#8", None);
    store.link(&e, &other, now()).unwrap();
    store.move_ref(&other, &a, "ann", now()).unwrap();
    assert_eq!(store.refs(&c).unwrap().len(), 5);
    store.set_parent(&e, &a, now()).unwrap();
    let part = store.resolve(&Name::Id(e.clone())).unwrap().unwrap();
    assert_eq!(part.work_order.parent, Some((c.clone(), Relation::PartOf)));
    let merged = Err(Error::State {
        id: a.clone(),
        is: State::Merged,
    });
    assert_eq!(store.set_type(&a, "bug", "ann", now()), merged);
    assert_eq!(store.set_state(&a, State::Open, "ann", now()), merged);
    assert_eq!(store.set_parent(&a, &e, now()), merged);
    assert_eq!(
        store.set_parent(&c, &a, now()),
        Err(Error::Itself(c.clone()))
    );
}

#[test]
fn a_loop_of_merges_in_a_damaged_file_ends() {
    let d = dir();
    let mut store = made(&d);
    let [a, b] = some(&mut store);
    store.merge(&b, slice::from_ref(&a), "ann", now()).unwrap();
    side(&d)
        .execute(
            "UPDATE work_orders SET state = 'merged', merged_into = ?1 WHERE id = ?2",
            [a.as_str(), b.as_str()],
        )
        .unwrap();
    let answer = store.resolve(&Name::Id(a.clone()));
    assert_eq!(answer, Err(Error::Damaged(a)));
}

#[test]
fn a_merge_that_fails_on_the_last_one_changes_nothing() {
    let d = dir();
    let mut store = made(&d);
    let [a, b, c, e, f] = some(&mut store);
    store.merge(&f, slice::from_ref(&e), "ann", now()).unwrap();
    let before = dump(&d);
    let answer = store.merge(&a, &[b.clone(), c.clone(), e.clone()], "ann", now());
    let elsewhere = Error::State {
        id: e,
        is: State::Merged,
    };
    assert_eq!(answer, Err(elsewhere));
    assert_eq!(dump(&d), before);

    // Nor does one whose survivor is not open.
    store.set_state(&a, State::Closed, "ann", now()).unwrap();
    let before = dump(&d);
    let closed = Error::State {
        id: a.clone(),
        is: State::Closed,
    };
    assert_eq!(
        store.merge(&a, slice::from_ref(&b), "ann", now()),
        Err(closed)
    );
    assert_eq!(dump(&d), before);
    // One that is closed or given up may be joined to an open one.
    store.set_state(&c, State::Abandoned, "ann", now()).unwrap();
    store.merge(&b, &[a, c], "ann", now()).unwrap();
}

#[test]
fn a_merge_asked_again_is_the_same() {
    let d = dir();
    let mut store = made(&d);
    let [a, b, c] = some(&mut store);
    let asked = [b.clone(), b.clone()];
    let first = store.merge(&a, &asked, "ann", now()).unwrap();
    let before = dump(&d);
    assert_eq!(store.merge(&a, &asked, "ann", at(5)), Ok(first));
    assert_eq!(dump(&d), before);
    // Also when the survivor is closed since, or was joined to another.
    store.set_state(&a, State::Closed, "ann", now()).unwrap();
    assert!(store.merge(&a, &asked, "ann", now()).is_ok());
    store.merge(&c, slice::from_ref(&a), "ann", now()).unwrap();
    assert!(store.merge(&c, &[a.clone(), b], "ann", now()).is_ok());
    assert_eq!(whats(&store.log(&c).unwrap()), ["minted", "merged"]);

    let itself = store.merge(&c, slice::from_ref(&c), "ann", now());
    assert_eq!(itself, Err(Error::Itself(c.clone())));
    assert!(matches!(
        store.merge(&c, &[], "ann", now()),
        Err(Error::BadValue(_))
    ));
}

#[test]
fn a_parent_and_its_part_do_not_merge() {
    let d = dir();
    let mut store = made(&d);
    let [a, b, c, e] = some(&mut store);
    // a over b over c.
    store.set_parent(&b, &a, now()).unwrap();
    store.set_parent(&c, &b, now()).unwrap();
    let before = dump(&d);
    for (one, other) in [(&a, &b), (&b, &a), (&a, &c), (&c, &a)] {
        // Whatever stands before it in the list.
        let answer = store.merge(one, &[e.clone(), other.clone()], "ann", now());
        let related = Error::Related(one.clone(), other.clone());
        assert_eq!(answer, Err(related));
    }
    assert_eq!(dump(&d), before);
    // A parent and its part may both go to a third one, in either order.
    store.merge(&e, &[a, b, c], "ann", now()).unwrap();
    assert_eq!(store.refs(&e).unwrap().len(), 4);
}

#[test]
fn a_split_makes_new_numbers_and_keeps_the_parent() {
    let d = dir();
    let mut store = made(&d);
    let [a, b] = some(&mut store);
    store.set_type(&a, "epic", "ann", now()).unwrap();
    let parts = NonZeroU8::new(3).unwrap();
    let made = store.split(&a, parts, "ann", at(5)).unwrap();
    assert_eq!(
        made.iter().map(|p| p.short.number).collect::<Vec<_>>(),
        [3, 4, 5]
    );
    for part in &made {
        assert_eq!(part.state, State::Open);
        assert_eq!(part.type_name, "epic");
        assert_eq!(part.parent, Some((a.clone(), Relation::SplitFrom)));
        assert_eq!(part.made_at, at(5));
        assert_eq!(store.refs(&part.id).unwrap(), []);
        assert_eq!(whats(&store.log(&part.id).unwrap()), ["split-from"]);
        let line = store.log(&a).unwrap().pop().unwrap();
        assert!(line.detail.contains(part.id.as_str()), "{}", line.detail);
    }
    assert_eq!(state(&store, &a), State::Split);
    assert_eq!(store.refs(&a).unwrap().len(), 1);

    // A link makes no origin on a part. A merge brings one, and says so.
    let part = &made[0].id;
    store.link(part, &ticket("a/x#9", None), now()).unwrap();
    let roles =
        |store: &Store| -> Vec<Role> { store.refs(part).unwrap().iter().map(|r| r.role).collect() };
    assert_eq!(roles(&store), [Role::Linked]);
    store.merge(part, &[b], "ann", now()).unwrap();
    let line = store.log(part).unwrap().pop().unwrap();
    assert!(
        line.detail.contains(r#""origin_taken":true"#),
        "{}",
        line.detail
    );
    assert_eq!(roles(&store), [Role::Origin, Role::Linked]);
}

#[test]
fn a_split_asked_again_makes_no_more_parts() {
    let d = dir();
    let mut store = made(&d);
    let [a, b] = some(&mut store);
    let parts = NonZeroU8::new(2).unwrap();
    store.split(&a, parts, "ann", now()).unwrap();
    store.set_state(&b, State::Closed, "ann", now()).unwrap();
    let before = dump(&d);
    for (id, is) in [(a, State::Split), (b, State::Closed)] {
        let answer = store.split(&id, parts, "ann", now());
        assert_eq!(answer, Err(Error::State { id, is }));
    }
    assert_eq!(dump(&d), before);
}

/// What a caller does with the answer of a move onto a ticket that has a work
/// order: a person says that the two are one.
#[test]
fn a_move_that_names_two_work_orders_ends_in_a_merge() {
    let d = dir();
    let mut store = made(&d);
    let old = ticket("a/x#12", Some("I_old"));
    let moved = ticket("b/y#3", Some("I_new"));
    new(&mut store, &old);
    new(&mut store, &moved);
    let Err(Error::Apart { old: a, new: b }) = store.follow(&old, &moved, "ann", at(1)) else {
        panic!("not apart");
    };
    store.merge(&a, &[b], "ann", at(2)).unwrap();
    // Asked again it makes the live ticket the origin.
    let answer = store.follow(&old, &moved, "ann", at(3));
    assert_eq!(answer, Ok(Followed::Changed));
    assert_eq!(store.refs(&a).unwrap()[0].remote, moved);
}

#[test]
fn a_merge_asked_again_succeeds_when_its_survivor_was_split_since() {
    let d = dir();
    let mut store = made(&d);
    let [a, b] = some(&mut store);
    store.merge(&a, slice::from_ref(&b), "ann", now()).unwrap();
    store.split(&a, NonZeroU8::MIN, "ann", now()).unwrap();
    let before = dump(&d);
    let last = store.merge(&a, slice::from_ref(&b), "ann", at(5)).unwrap();
    assert_eq!((&last.id, last.state), (&a, State::Split));
    assert_eq!(dump(&d), before);
}
