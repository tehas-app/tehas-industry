//! What a pass over the tickets of a project does to their work orders.

use std::collections::BTreeSet;
use std::num::NonZeroU8;
use std::slice;

use work_orders::{Error, Relation, State, Store};
use work_orders_sync::{Parent, Report, Seen, take_in};

use crate::support::{at, dir, made, of, pass, seen, ticket, typed, whats};

fn epic(n: u64) -> Seen {
    Seen {
        typed: typed("epic", "Epic"),
        ..seen(n)
    }
}

fn part(n: u64, above: u64) -> Seen {
    Seen {
        parent: Parent::Is(ticket("acme/web", above)),
        ..seen(n)
    }
}

/// The work order above the one of `seen`.
fn above(store: &Store, seen: &Seen) -> Option<tehas_ports::WorkOrderId> {
    of(store, &seen.remote).parent.map(|(id, _)| id)
}

#[test]
fn a_second_pass_writes_nothing() {
    let d = dir();
    let mut store = made(&d);
    let mut tickets = [epic(1), part(2, 1), seen(3)];
    tickets[2].open = false;
    let report = Report {
        made: 3,
        ..Report::default()
    };
    assert_eq!(pass(&mut store, &tickets), report);
    let all = |store: &Store| {
        let one = |s: &Seen| {
            let id = of(store, &s.remote).id;
            (store.log(&id).unwrap(), store.refs(&id).unwrap())
        };
        tickets.each_ref().map(one)
    };
    let before = all(&store);
    let mut later = tickets.clone();
    for s in &mut later {
        s.read_at = at(60);
        // A read that did not ask for these.
        s.remote.url = None;
        s.typed.word = None;
    }
    for again in [&tickets, &later] {
        assert_eq!(pass(&mut store, again), Report::default());
        assert_eq!(all(&store), before);
    }
}

/// By age and not by the order of the list, so a first pass gives numbers
/// that people expect.
#[test]
fn the_oldest_is_first() {
    let d = dir();
    let mut store = made(&d);
    let mut tickets = [seen(3), seen(1), seen(2)];
    tickets[0].created = at(9);
    pass(&mut store, &tickets);
    let numbers = tickets.map(|s| of(&store, &s.remote).short.number);
    assert_eq!(numbers, [3, 1, 2]);
}

#[test]
fn a_ticket_without_an_id_is_counted() {
    let d = dir();
    let mut store = made(&d);
    let mut one = seen(1);
    one.remote.stable_id = None;
    let report = pass(&mut store, &[one.clone(), seen(2)]);
    assert_eq!((report.made, report.without_id), (1, 1));
    assert_eq!(store.holder(&one.remote).unwrap(), None);
}

#[test]
fn a_ticket_that_waits_is_left() {
    let d = dir();
    let mut store = made(&d);
    let tickets = [seen(1), seen(2)];
    let none = BTreeSet::new();
    let wait = BTreeSet::from([0]);
    let report = take_in(&mut store, &tickets, &wait, &none, "made-up", at(9)).unwrap();
    assert_eq!((report.made, report.held_back), (1, 1));
    assert_eq!(store.holder(&tickets[0].remote).unwrap(), None);
}

/// Another key, page or type is written, and only by a later read.
#[test]
fn what_changed_is_written() {
    let d = dir();
    let mut store = made(&d);
    let mut one = seen(1);
    one.read_at = at(5);
    pass(&mut store, slice::from_ref(&one));
    let id = of(&store, &one.remote).id;
    let mut stale = one.clone();
    stale.remote.display_key = "acme/old#1".into();
    stale.typed = typed("epic", "Epic");
    stale.read_at = at(4);
    assert_eq!(pass(&mut store, &[stale]), Report::default());

    let changes: [fn(&mut Seen); 3] = [
        |s| s.remote.display_key = "acme/site#1".into(),
        |s| s.remote.url = Some("https://tickets.example/new".into()),
        |s| s.typed = typed("epic", "Epic"),
    ];
    for (n, change) in (6..).zip(changes) {
        change(&mut one);
        one.read_at = at(n);
        assert_eq!(pass(&mut store, slice::from_ref(&one)).changed, 1, "{n}");
        assert_eq!(pass(&mut store, slice::from_ref(&one)), Report::default());
        assert_eq!(store.refs(&id).unwrap()[0].remote, one.remote);
    }
    assert_eq!(of(&store, &one.remote).type_name, "epic");

    // A person's type stays, and the site's word is kept beside it once.
    store.set_type(&id, "bug", "ann", at(9)).unwrap();
    assert_eq!(pass(&mut store, slice::from_ref(&one)), Report::default());
    one.typed = typed("task", "none");
    one.read_at = at(10);
    assert_eq!(pass(&mut store, slice::from_ref(&one)).changed, 1);
    assert_eq!(pass(&mut store, slice::from_ref(&one)), Report::default());
    let now = of(&store, &one.remote);
    assert_eq!(now.type_name, "bug");
    assert_eq!(now.type_word.as_deref(), Some("none"));
}

#[test]
fn the_state_follows_the_live_ticket() {
    let d = dir();
    let mut store = made(&d);
    let mut one = seen(1);
    pass(&mut store, slice::from_ref(&one));
    for (open, state) in [(false, State::Closed), (true, State::Open)] {
        one.open = open;
        assert_eq!(pass(&mut store, slice::from_ref(&one)).changed, 1);
        assert_eq!(of(&store, &one.remote).state, state);
    }
    let log = store.log(&of(&store, &one.remote).id).unwrap();
    assert_eq!(log[1].at, at(1000));
    assert!(log[1].detail.contains("made-up"), "{}", log[1].detail);
}

#[test]
fn an_abandoned_one_stays() {
    let d = dir();
    let mut store = made(&d);
    let mut tickets = [seen(1), seen(2)];
    pass(&mut store, &tickets);
    let ids = tickets.each_ref().map(|s| of(&store, &s.remote).id);
    store
        .set_state(&ids[0], State::Abandoned, "ann", at(1))
        .unwrap();
    store.split(&ids[1], NonZeroU8::MIN, "ann", at(1)).unwrap();
    for open in [true, false] {
        for s in &mut tickets {
            s.open = open;
        }
        assert_eq!(pass(&mut store, &tickets), Report::default());
    }
}

/// Neither an address that the ticket left nor a ticket that a merge brought
/// along says anything of the work order.
#[test]
fn an_old_address_says_nothing() {
    let d = dir();
    let mut store = made(&d);
    let tickets = [seen(1), seen(2), epic(3)];
    pass(&mut store, &tickets);
    let [a, b, _] = tickets.each_ref().map(|s| of(&store, &s.remote).id);
    let moved = ticket("acme/api", 7);
    store
        .follow(&tickets[0].remote, &moved, "ann", at(1))
        .unwrap();
    store.merge(&a, &[b], "ann", at(1)).unwrap();
    let mut says = tickets;
    for s in &mut says[..2] {
        s.open = false;
        s.typed = typed("bug", "Bug");
        s.parent = Parent::Is(ticket("acme/web", 3));
        s.read_at = at(5);
    }
    let lines = whats(&store, &says[0]);
    assert_eq!(pass(&mut store, &says), Report::default());
    assert_eq!(whats(&store, &says[0]), lines);
    // Its key is still kept as the site says it.
    says[1].remote.display_key = "acme/site#2".into();
    assert_eq!(pass(&mut store, &says).changed, 1);
}

#[test]
fn a_parent_seen_later() {
    let d = dir();
    let mut store = made(&d);
    let tickets = [part(2, 1), epic(1)];
    pass(&mut store, &tickets[..1]);
    assert_eq!(above(&store, &tickets[0]), None);
    let report = pass(&mut store, &tickets);
    assert_eq!((report.made, report.changed), (1, 1));
    let over = of(&store, &tickets[1].remote).id;
    assert_eq!(above(&store, &tickets[0]), Some(over));
}

#[test]
fn an_unknown_parent_clears_nothing() {
    let d = dir();
    let mut store = made(&d);
    let mut tickets = [epic(1), part(2, 1)];
    pass(&mut store, &tickets);
    let over = above(&store, &tickets[1]);
    assert!(over.is_some());
    // One that is known and has no work order yet is not known here either.
    for parent in [Parent::Unknown, Parent::Is(ticket("acme/web", 9))] {
        tickets[1].parent = parent;
        assert_eq!(pass(&mut store, &tickets), Report::default());
        assert_eq!(above(&store, &tickets[1]), over);
    }
}

#[test]
fn a_parent_outside_clears() {
    let d = dir();
    let mut store = made(&d);
    for gone in [Parent::Outside, Parent::None] {
        let mut tickets = [epic(1), part(2, 1)];
        pass(&mut store, &tickets);
        assert!(above(&store, &tickets[1]).is_some());
        tickets[1].parent = gone;
        assert_eq!(pass(&mut store, &tickets).changed, 1);
        assert_eq!(above(&store, &tickets[1]), None);
        assert_eq!(pass(&mut store, &tickets), Report::default());
    }
}

/// A type that holds no parts is no parent, also when it was one before.
#[test]
fn only_a_type_with_parts_is_a_parent() {
    let d = dir();
    let mut store = made(&d);
    let mut tickets = [seen(1), part(2, 1)];
    pass(&mut store, &tickets);
    assert_eq!(above(&store, &tickets[1]), None);
    tickets[0].typed = typed("epic", "Epic");
    pass(&mut store, &tickets);
    assert!(above(&store, &tickets[1]).is_some());
    tickets[0].typed = typed("task", "none");
    pass(&mut store, &tickets);
    assert_eq!(above(&store, &tickets[1]), None);
}

/// A part of a split belongs to what it was split from, whatever its ticket
/// says. A ticket whose parent was merged with it has none.
#[test]
fn a_part_of_a_split_keeps_its_parent() {
    let d = dir();
    let mut store = made(&d);
    let tickets = [epic(1), epic(2), part(3, 2)];
    pass(&mut store, &tickets[..2]);
    let [a, b] = [0, 1].map(|n| of(&store, &tickets[n].remote).id);
    let parts = store.split(&a, NonZeroU8::MIN, "ann", at(1)).unwrap();
    // The part takes the third ticket over, and is what stands for it.
    pass(&mut store, &tickets);
    let third = of(&store, &tickets[2].remote).id;
    store.merge(&parts[0].id, &[third], "ann", at(1)).unwrap();
    // It is the origin there now, so it gives the type, and no parent.
    assert_eq!(pass(&mut store, &tickets).changed, 1);
    assert_eq!(pass(&mut store, &tickets), Report::default());
    let split = of(&store, &tickets[2].remote);
    assert_eq!(split.parent, Some((a, Relation::SplitFrom)));

    let mut tickets = [epic(2), epic(4)];
    pass(&mut store, &tickets);
    let e = of(&store, &tickets[1].remote).id;
    store.merge(&b, &[e], "ann", at(1)).unwrap();
    tickets[0].parent = Parent::Is(tickets[1].remote.clone());
    assert_eq!(pass(&mut store, &tickets), Report::default());
}

#[test]
fn a_loop_is_said() {
    let d = dir();
    let mut store = made(&d);
    let mut tickets = [epic(1), epic(2), part(3, 1)];
    tickets[0].parent = Parent::Is(tickets[1].remote.clone());
    tickets[1].parent = Parent::Is(tickets[0].remote.clone());
    let report = pass(&mut store, &tickets);
    let [a, b, _] = tickets.each_ref().map(|s| of(&store, &s.remote).id);
    assert_eq!(report.refused, [(1, Error::Related(b, a.clone()))]);
    assert_eq!(above(&store, &tickets[2]), Some(a));

    // The two change places: that is no loop, whatever their order.
    tickets[1].parent = Parent::None;
    pass(&mut store, &tickets);
    tickets[0].parent = Parent::None;
    tickets[1].parent = Parent::Is(tickets[0].remote.clone());
    let report = pass(&mut store, &tickets);
    assert_eq!((report.changed, report.refused.len()), (2, 0));
    tickets[1].parent = Parent::None;
    tickets[0].parent = Parent::Is(tickets[1].remote.clone());
    let report = pass(&mut store, &tickets);
    assert_eq!((report.changed, report.refused.len()), (2, 0));
}

/// What one ticket is refused for stops no other. A store that does not
/// answer stops the pass.
#[test]
fn one_that_is_refused_stops_no_other() {
    let d = dir();
    let mut store = made(&d);
    let mut tickets = [seen(1), seen(2)];
    tickets[0].typed.name = String::new();
    let report = pass(&mut store, &tickets);
    assert_eq!(report.refused, [(0, Error::BadValue("type"))]);
    assert_eq!(report.made, 1);
}

/// The key alone was linked by hand to another work order.
#[test]
fn a_twin_is_named() {
    let d = dir();
    let mut store = made(&d);
    let tickets = [seen(1), seen(2)];
    pass(&mut store, &tickets);
    let first = of(&store, &tickets[0].remote).id;
    let mut by_key = ticket("acme/site", 2);
    by_key.stable_id = None;
    store.link(&first, &by_key, at(1)).unwrap();
    let mut renamed = tickets[1].clone();
    renamed.remote.display_key = by_key.display_key;
    renamed.read_at = at(2);
    let report = pass(&mut store, &[renamed]);
    assert_eq!(report.twins, [(0, first)]);
}
