//! What a mint answers, and which number a work order gets.

use std::num::{NonZeroU8, NonZeroU64};
use std::slice;

use tehas_ports::{At, StableId, WorkOrderId};
use work_orders::{Error, HeldRef, Kind, Minted, Name, Role, Site, State, Store, Typed, WorkOrder};

use crate::support::{dir, made, mint_at, new, now, ta, task, ticket, whats};

fn known(minted: Minted) -> (WorkOrder, Option<WorkOrderId>) {
    match minted {
        Minted::Known { work_order, twin } => (work_order, twin),
        new => panic!("{new:?}"),
    }
}

fn one_ref(store: &Store, id: &WorkOrderId) -> HeldRef {
    let mut refs = store.refs(id).unwrap();
    assert_eq!(refs.len(), 1, "{refs:?}");
    refs.remove(0)
}

#[test]
fn a_new_ticket_is_a_new_work_order_with_one_origin() {
    let d = dir();
    let mut store = made(&d);
    let origin = ticket("a/x#12", Some("I_12"));
    let work_order = new(&mut store, &origin);
    assert_eq!(work_order.short.to_string(), "TA-1");
    assert_eq!(work_order.type_name, "task");
    assert_eq!(work_order.type_word.as_deref(), Some("Task"));
    assert_eq!(work_order.type_set_by, None);
    assert_eq!(work_order.state, State::Open);
    assert_eq!(work_order.parent, None);
    assert_eq!(work_order.made_at, now());
    let held = HeldRef {
        remote: origin,
        role: Role::Origin,
        live: true,
        verified_at: now(),
        taken_at: None,
    };
    assert_eq!(store.refs(&work_order.id).unwrap(), [held]);
    let log = store.log(&work_order.id).unwrap();
    assert_eq!(whats(&log), ["minted"]);
    assert_eq!((log[0].seq, log[0].at), (1, now()));
    assert!(log[0].detail.contains("a/x#12"), "{}", log[0].detail);
}

#[test]
fn a_ticket_seen_twice_is_one_work_order() {
    let d = dir();
    let mut store = made(&d);
    for origin in [ticket("a/x#12", Some("I_12")), ticket("a/x#13", None)] {
        let first = new(&mut store, &origin);
        let again = known(mint_at(&mut store, &origin, 5));
        assert_eq!(again, (first.clone(), None));
        assert_eq!(whats(&store.log(&first.id).unwrap()), ["minted"]);
        assert_eq!(
            one_ref(&store, &first.id).verified_at.secs(),
            now().secs() + 5
        );
    }
    assert_eq!(new(&mut store, &ticket("a/x#14", None)).short.number, 3);
}

/// A site that keeps an item's id: its project got another name, or the site
/// carries the id along on a move. A site that gives a moved item a new id
/// and a new key makes it another object here.
#[test]
fn a_moved_ticket_with_its_id_keeps_its_work_order() {
    let d = dir();
    let mut store = made(&d);
    let first = new(&mut store, &ticket("a/x#12", Some("I_12")));
    let moved = ticket("b/y#3", Some("I_12"));
    assert_eq!(known(mint_at(&mut store, &moved, 5)), (first.clone(), None));
    assert_eq!(one_ref(&store, &first.id).remote, moved);
    let log = store.log(&first.id).unwrap();
    assert_eq!(whats(&log), ["minted", "key-changed"]);
    let detail = &log[1].detail;
    assert!(
        detail.contains("a/x#12") && detail.contains("b/y#3"),
        "{detail}"
    );
}

#[test]
fn a_key_becomes_a_stable_id_in_place() {
    let d = dir();
    let mut store = made(&d);
    let first = new(&mut store, &ticket("a/x#12", None));
    let with_id = ticket("a/x#12", Some("I_12"));
    // The id is a fact whenever it was read; the time of the row is not.
    assert_eq!(
        known(mint_at(&mut store, &with_id, -5)),
        (first.clone(), None)
    );
    let held = one_ref(&store, &first.id);
    assert_eq!((held.remote, held.verified_at), (with_id, now()));
    assert_eq!(
        whats(&store.log(&first.id).unwrap()),
        ["minted", "id-learned"]
    );
    // It is found by the id from here on, wherever it went.
    let moved = ticket("b/y#3", Some("I_12"));
    assert_eq!(known(mint_at(&mut store, &moved, 5)).0, first);
}

#[test]
fn a_read_that_did_not_ask_for_the_id_finds_the_ticket() {
    let d = dir();
    let mut store = made(&d);
    let with_id = ticket("a/x#12", Some("I_12"));
    let first = new(&mut store, &with_id);
    let without = ticket("a/x#12", None);
    assert_eq!(
        known(mint_at(&mut store, &without, 5)),
        (first.clone(), None)
    );
    assert_eq!(one_ref(&store, &first.id).remote, with_id, "the id stays");
}

#[test]
fn two_repositories_same_number_are_two() {
    let d = dir();
    let mut store = made(&d);
    let x = new(&mut store, &ticket("a/x#12", None));
    let y = new(&mut store, &ticket("a/y#12", None));
    assert_ne!(x.id, y.id);
    assert_eq!((x.short.number, y.short.number), (1, 2));
    // The same key on another site, or in another system, is another object.
    let mut elsewhere = ticket("a/x#12", None);
    elsewhere.site = Site::new("other.example").unwrap();
    assert_eq!(new(&mut store, &elsewhere).short.number, 3);
    elsewhere.system = "other".into();
    assert_eq!(new(&mut store, &elsewhere).short.number, 4);
}

/// The store knows no site's rule for capital letters. The caller hands in
/// one spelling, and this is what happens when it does not.
#[test]
fn two_spellings_of_a_key_are_two_objects_without_an_id() {
    let d = dir();
    let mut store = made(&d);
    let first = new(&mut store, &ticket("owner/name#12", None));
    let other = ticket("Owner/Name#12", None);
    assert_eq!(store.holder(&other), Ok(None));
    assert_ne!(new(&mut store, &other).id, first.id);
    // With the site's id the spelling decides nothing.
    let by_id = new(&mut store, &ticket("owner/name#13", Some("I_13")));
    let again = ticket("Owner/Name#13", Some("I_13"));
    assert_eq!(known(mint_at(&mut store, &again, 5)).0, by_id);
}

#[test]
fn a_host_is_one_site_however_it_is_written() {
    let d = dir();
    let mut store = made(&d);
    for origin in [ticket("a/x#12", Some("I_12")), ticket("a/x#13", None)] {
        let first = new(&mut store, &origin);
        let mut other = origin.clone();
        other.site = Site::new("Tickets.Example").unwrap();
        assert_eq!(known(mint_at(&mut store, &other, 5)).0, first);
        assert_eq!(one_ref(&store, &first.id).remote, origin);
    }
}

/// The key may name the ticket that left it, or a new one in a project that
/// took the old name. Only the site's id says which.
#[test]
fn a_key_that_was_left_behind_is_not_guessed() {
    let d = dir();
    let mut store = made(&d);
    let first = new(&mut store, &ticket("a/x#12", Some("I_12")));
    mint_at(&mut store, &ticket("b/y#3", Some("I_12")), 5);
    let asked = ticket("a/x#12", None);
    for answer in [
        store.mint(&asked, &task(), now()).err(),
        store.holder(&asked).err(),
    ] {
        let left = Error::Ambiguous {
            display_key: "a/x#12".into(),
            work_orders: vec![first.id.clone()],
        };
        assert_eq!(answer, Some(left));
    }
    let taken = new(&mut store, &ticket("a/x#12", Some("I_99")));
    assert_ne!(taken.id, first.id);
    // Now a work order has the key, and has it since a later read.
    assert_eq!(known(mint_at(&mut store, &asked, 9)).0, taken);
}

#[test]
fn a_twin_is_named_and_left() {
    let d = dir();
    let mut store = made(&d);
    let by_key = new(&mut store, &ticket("b/y#3", None));
    let by_id = new(&mut store, &ticket("a/x#12", Some("I_12")));
    let before = store.refs(&by_key.id).unwrap();
    // The ticket moved to a key the store holds already, for another one.
    let moved = ticket("b/y#3", Some("I_12"));
    let answer = known(mint_at(&mut store, &moved, 5));
    assert_eq!(answer, (by_id.clone(), Some(by_key.id.clone())));
    assert_eq!(store.refs(&by_key.id).unwrap(), before);
    assert_eq!(whats(&store.log(&by_key.id).unwrap()), ["minted"]);
    // From here the key alone fits two, and nothing is guessed.
    let mut both = vec![by_key.id, by_id.id];
    both.sort();
    let unsure = Error::Ambiguous {
        display_key: "b/y#3".into(),
        work_orders: both,
    };
    let asked = ticket("b/y#3", None);
    assert_eq!(store.mint(&asked, &task(), now()), Err(unsure.clone()));
    assert_eq!(store.holder(&asked), Err(unsure));
}

#[test]
fn an_older_read_overwrites_nothing() {
    let d = dir();
    let mut store = made(&d);
    let latest = ticket("b/y#3", Some("I_12"));
    let first = new(&mut store, &latest);
    let old = ticket("a/x#12", Some("I_12"));
    assert_eq!(known(mint_at(&mut store, &old, -5)), (first.clone(), None));
    let held = one_ref(&store, &first.id);
    assert_eq!((held.remote, held.verified_at), (latest, now()));
    assert_eq!(whats(&store.log(&first.id).unwrap()), ["minted"]);
}

#[test]
fn a_page_is_kept_until_the_key_changes() {
    let d = dir();
    let mut store = made(&d);
    let first = new(&mut store, &ticket("a/x#12", Some("I_12")));
    let mut without = ticket("a/x#12", Some("I_12"));
    without.url = None;
    mint_at(&mut store, &without, 5);
    let page = "https://tickets.example/a/x#12";
    assert_eq!(one_ref(&store, &first.id).remote.url.as_deref(), Some(page));
    without.display_key = "b/y#3".into();
    mint_at(&mut store, &without, 6);
    assert_eq!(one_ref(&store, &first.id).remote.url, None);
}

#[test]
fn a_value_that_cannot_be_kept_makes_nothing() {
    let d = dir();
    let mut store = made(&d);
    let good = ticket("a/x#12", None);
    let mut bad = [good.clone(), good.clone()];
    bad[0].system.clear();
    assert!(Site::new("").is_err());
    bad[1].display_key.clear();
    for (origin, what) in bad.iter().zip(["system", "display key"]) {
        assert_eq!(
            store.mint(origin, &task(), now()),
            Err(Error::BadValue(what))
        );
        assert_eq!(store.holder(origin), Err(Error::BadValue(what)));
    }
    let untyped = Typed {
        name: String::new(),
        word: None,
    };
    let answer = store.mint(&good, &untyped, now());
    assert_eq!(answer, Err(Error::BadValue("type")));
    let answer = store.mint(&good, &task(), At::new(-1));
    assert_eq!(answer, Err(Error::BadValue("time")));
    assert_eq!(
        new(&mut store, &good).short.number,
        1,
        "no number was spent"
    );
}

#[test]
fn numbers_run_on_after_a_merge_a_split_and_a_reopen() {
    let d = dir();
    let mut store = made(&d);
    let [a, b, c] = ["a/x#1", "a/x#2", "a/x#3"].map(|key| new(&mut store, &ticket(key, None)));
    store
        .merge(&a.id, slice::from_ref(&b.id), "ann", now())
        .unwrap();
    let parts = store.split(&c.id, NonZeroU8::new(2).unwrap(), "ann", now());
    let [d1, d2] = parts.unwrap().try_into().unwrap();
    // The last one is merged, so the highest number is on none that is open.
    store
        .merge(&a.id, slice::from_ref(&d2.id), "ann", now())
        .unwrap();
    drop(store);
    let mut store = Store::open(&d.join("w.db"), &ta()).unwrap();
    let last = new(&mut store, &ticket("a/x#4", None));
    let numbers = [a, b, c, d1, d2, last].map(|w| w.short.number);
    assert_eq!(numbers, [1, 2, 3, 4, 5, 6]);
}

#[test]
fn a_store_made_after_a_loss_counts_from_the_number_given() {
    let d = dir();
    let first = NonZeroU64::new(1043).unwrap();
    let mut store = Store::create(&d.join("w.db"), &ta(), first, now()).unwrap();
    let work_order = new(&mut store, &ticket("a/x#12", None));
    assert_eq!(work_order.short.to_string(), "TA-1043");
}

#[test]
fn the_last_number_is_refused_and_not_rounded() {
    let d = dir();
    let path = d.join("w.db");
    let past = NonZeroU64::new(1 << 63).unwrap();
    let answer = Store::create(&path, &ta(), past, now()).err();
    assert_eq!(answer, Some(Error::BadValue("first number")));
    let last = NonZeroU64::new((1 << 63) - 1).unwrap();
    let mut store = Store::create(&path, &ta(), last, now()).unwrap();
    let answer = store.mint(&ticket("a/x#12", None), &task(), now());
    assert!(matches!(answer, Err(Error::BadValue(_))), "{answer:?}");
}

#[test]
fn a_work_order_is_found_by_its_id_its_number_and_its_object() {
    let d = dir();
    let mut store = made(&d);
    let origin = ticket("a/x#12", Some("I_12"));
    let work_order = new(&mut store, &origin);
    let by_name = |text: &str| {
        let name: Name = text.parse().unwrap();
        store.resolve(&name).unwrap().map(|r| r.work_order)
    };
    assert_eq!(by_name("TA-1"), Some(work_order.clone()));
    assert_eq!(by_name(work_order.id.as_str()), Some(work_order.clone()));
    for nobody in [
        "TA-2",
        "TB-1",
        "TA-18446744073709551615",
        "0193a1b2-c3d4-7e5f-8a6b-7c8d9e0f1a2b",
    ] {
        assert_eq!(by_name(nobody), None, "{nobody}");
    }

    let mut asked = origin.clone();
    let holder = |asked: &_| store.holder(asked).unwrap().map(|r| r.work_order.id);
    assert_eq!(holder(&asked), Some(work_order.id.clone()));
    asked.kind = Kind::Blueprint;
    assert_eq!(
        holder(&asked),
        Some(work_order.id.clone()),
        "one item, one id"
    );
    asked.stable_id = None;
    assert_eq!(holder(&asked), Some(work_order.id.clone()));
    asked.stable_id = Some(StableId::new("I_13").unwrap());
    assert_eq!(holder(&asked), None, "another ticket with a key used again");
}

#[test]
fn an_id_nobody_has_is_unknown_to_refs_and_log() {
    let d = dir();
    let store = made(&d);
    let id = WorkOrderId::new("0193a1b2-c3d4-7e5f-8a6b-7c8d9e0f1a2b").unwrap();
    assert_eq!(store.refs(&id), Err(Error::Unknown(id.clone())));
    assert_eq!(store.log(&id), Err(Error::Unknown(id)));
}
