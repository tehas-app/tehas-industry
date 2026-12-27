//! Tickets that moved to another project.

use std::collections::BTreeSet;
use std::slice;

use tehas_ports::StableId;
use work_orders::{Error, Role, Site, Store};
use work_orders_sync::{Answer, Question, Seen, Settled, questions, settle, take_in};

use crate::support::{at, dir, made, of, pass, seen, ticket, typed};

/// Ticket `n` of `repo`, filed at `created` and read at `read_at`.
fn filed(repo: &str, n: u64, created: i64, read_at: i64) -> Seen {
    Seen {
        remote: ticket(repo, n),
        created: at(created),
        read_at: at(read_at),
        ..seen(n)
    }
}

fn moved_to(new: &Seen) -> Answer {
    Answer::Moved(new.remote.stable_id.clone().unwrap())
}

fn ask(old: &Seen, new: usize) -> Question {
    Question {
        old: old.remote.clone(),
        new,
    }
}

/// What [`settle`] does when every question that was asked has its answer.
fn told(
    store: &mut Store,
    seen: &[Seen],
    answers: &[(Question, Answer)],
    by: &str,
) -> Result<Settled, Error> {
    let asked: Vec<Question> = answers.iter().map(|(q, _)| q.clone()).collect();
    settle(store, seen, &asked, answers, by)
}

/// A store that took `old` in, each in its turn.
fn holding(d: &std::path::Path, old: &[Seen]) -> Store {
    std::fs::create_dir_all(d).unwrap();
    let mut store = made(d);
    pass(&mut store, old);
    store
}

#[test]
fn a_moved_ticket_keeps_its_work_order() {
    let d = dir();
    let old = filed("acme/api", 1, -50, 0);
    let mut store = holding(&d, slice::from_ref(&old));
    let first = of(&store, &old.remote).id;
    let list = [seen(7), filed("acme/web", 2, -50, 5)];
    let asked = questions(&store, &list, slice::from_ref(&old)).unwrap();
    assert_eq!(asked, [ask(&old, 1)]);
    let answers = [(ask(&old, 1), moved_to(&list[1]))];
    let settled = told(&mut store, &list, &answers, "made-up").unwrap();
    assert_eq!((settled.moved, settled.held_back.len()), (1, 0));
    assert_eq!(settled.refused, []);
    assert_eq!(pass(&mut store, &list).made, 1);
    assert_eq!(of(&store, &list[1].remote).id, first);
    // It is known now, so nobody asks again.
    let again = questions(&store, &list, slice::from_ref(&old)).unwrap();
    assert_eq!(again, []);
}

/// In the same pass: the claim is as old as the read that brings the type.
#[test]
fn the_new_address_gives_the_type() {
    let d = dir();
    let old = filed("acme/api", 1, -50, 0);
    let mut store = holding(&d, slice::from_ref(&old));
    let mut new = filed("acme/web", 2, -50, 5);
    new.typed = typed("epic", "Epic");
    new.open = false;
    let answers = [(ask(&old, 0), moved_to(&new))];
    told(&mut store, slice::from_ref(&new), &answers, "made-up").unwrap();
    assert_eq!(pass(&mut store, slice::from_ref(&new)).changed, 1);
    let (is, held) = store.held(&new.remote).unwrap().unwrap();
    assert_eq!(is.type_name, "epic");
    assert_eq!(is.state, work_orders::State::Closed);
    assert_eq!((held.role, held.live), (Role::Origin, true));
    assert_eq!(held.verified_at, at(5));
}

#[test]
fn every_answer() {
    let d = dir();
    let olds = [filed("acme/api", 1, -50, 0), filed("acme/api", 2, -50, 0)];
    let new = filed("acme/web", 3, -50, 5);
    let elsewhere = Answer::Moved(StableId::new("I_other").unwrap());
    let here = moved_to(&new);
    // The answers for the first and the second old one; whether the new
    // ticket is theirs, waits, or is one of its own.
    let cases = [
        (vec![here.clone(), Answer::NotMoved], "moved"),
        (vec![elsewhere.clone(), Answer::CannotSay], "new"),
        (vec![elsewhere.clone()], "waits"),
        (vec![Answer::NotMoved, Answer::CannotSay], "new"),
        (vec![Answer::NotMoved], "waits"),
        (vec![Answer::CannotSay, Answer::CannotSay], "new"),
        (vec![Answer::CannotSay], "waits"),
        (vec![Answer::Later], "waits"),
        (vec![here.clone(), Answer::Later], "moved"),
        (vec![Answer::Later, here.clone()], "moved"),
        (vec![here], "moved"),
        (vec![Answer::Later, Answer::NotMoved], "waits"),
        (vec![Answer::CannotSay, Answer::Later], "waits"),
        (vec![elsewhere, Answer::NotMoved], "new"),
        (vec![], "waits"),
    ];
    for (n, (answers, want)) in cases.into_iter().enumerate() {
        let mut store = holding(&d.join(n.to_string()), &olds);
        let list = slice::from_ref(&new);
        let asked = questions(&store, list, &olds).unwrap();
        assert_eq!(asked, [ask(&olds[0], 0), ask(&olds[1], 0)]);
        let answers: Vec<_> = asked.iter().cloned().zip(answers).collect();
        let settled = settle(&mut store, list, &asked, &answers, "made-up").unwrap();
        assert_eq!(settled.refused, [], "{answers:?}");
        assert_eq!(settled.unanswered, 2 - answers.len(), "{answers:?}");
        let wait = &settled.held_back;
        let report = take_in(&mut store, list, wait, &BTreeSet::new(), "made-up", at(9)).unwrap();
        let is = match (settled.moved, report.made, report.held_back) {
            (1, 0, 0) => "moved",
            (0, 1, 0) => "new",
            (0, 0, 1) => "waits",
            other => panic!("{answers:?}: {other:?}"),
        };
        assert_eq!(is, want, "{answers:?}");
    }
}

/// Only a new ticket that was filed in the same second as one that a work
/// order holds at its live address.
#[test]
fn only_a_ticket_that_may_be_an_old_one_is_asked_about() {
    let d = dir();
    let old = filed("acme/api", 1, -50, 0);
    let mut store = holding(&d, slice::from_ref(&old));
    let asks = |store: &Store, new: &Seen, other: &Seen| {
        let asked = questions(store, slice::from_ref(new), slice::from_ref(other));
        !asked.unwrap().is_empty()
    };
    let new = filed("acme/web", 2, -50, 5);
    assert!(asks(&store, &new, &old));
    let mut later = new.clone();
    later.created = at(-49);
    assert!(!asks(&store, &later, &old));
    let mut no_id = new.clone();
    no_id.remote.stable_id = None;
    assert!(!asks(&store, &no_id, &old));
    // One that no work order holds, by its id or by none.
    assert!(!asks(&store, &new, &filed("acme/api", 9, -50, 0)));
    let mut no_id = old.clone();
    no_id.remote.stable_id = None;
    assert!(!asks(&store, &new, &no_id));
    // A key that nothing can be asked by stops nothing.
    let mut empty = new.clone();
    empty.remote.display_key.clear();
    assert!(!asks(&store, &empty, &old));
    // An address that the ticket left.
    let moved = ticket("acme/docs", 4);
    store.follow(&old.remote, &moved, "ann", at(1)).unwrap();
    assert!(!asks(&store, &new, &old));
    // One that has a work order.
    let docs = filed("acme/docs", 4, -50, 2);
    assert!(asks(&store, &new, &docs));
    pass(&mut store, slice::from_ref(&new));
    assert!(!asks(&store, &new, &docs));
}

/// A ticket is asked about once, by its newest read, and waits as one.
#[test]
fn a_repeated_row_is_one_ticket() {
    let d = dir();
    let old = filed("acme/api", 1, -50, 0);
    let mut store = holding(&d, slice::from_ref(&old));
    let list = [
        filed("acme/web", 2, -50, 5),
        filed("acme/web", 2, -50, 9),
        filed("acme/web", 2, -50, 7),
    ];
    let asked = questions(&store, &list, &[old.clone(), old.clone()]).unwrap();
    assert_eq!(asked, [ask(&old, 1)]);
    let answers = [(ask(&old, 1), Answer::Later)];
    let wait = told(&mut store, &list, &answers, "made-up")
        .unwrap()
        .held_back;
    let report = take_in(&mut store, &list, &wait, &BTreeSet::new(), "made-up", at(9)).unwrap();
    assert_eq!((report.made, report.held_back), (0, 1));
}

/// Nothing is joined where both have a work order. It is said, and the other
/// moves are followed.
#[test]
fn a_move_onto_another_work_order_is_said() {
    let d = dir();
    let olds = [filed("acme/api", 1, -50, 0), filed("acme/api", 2, -40, 0)];
    let mut store = holding(&d, &olds);
    let list = [filed("acme/web", 3, -50, 5), filed("acme/web", 4, -40, 5)];
    let asked = questions(&store, &list, &olds).unwrap();
    // It got a work order while the site was asked.
    pass(&mut store, &list[..1]);
    let answers: Vec<_> = asked
        .into_iter()
        .map(|q| {
            let to = moved_to(&list[q.new]);
            (q, to)
        })
        .collect();
    let settled = told(&mut store, &list, &answers, "made-up").unwrap();
    let apart = Error::Apart {
        old: of(&store, &olds[0].remote).id,
        new: of(&store, &list[0].remote).id,
    };
    assert_eq!(settled.refused, [(0, apart)]);
    assert_eq!(settled.moved, 1);
    let second = of(&store, &olds[1].remote).id;
    assert_eq!(of(&store, &list[1].remote).id, second);
}

/// Two sites can give one id to two tickets, and no ticket moves between them.
#[test]
fn a_ticket_of_another_site_is_another_ticket() {
    let d = dir();
    let old = filed("acme/api", 1, -50, 0);
    let mut store = holding(&d, slice::from_ref(&old));
    let new = filed("acme/web", 2, -50, 5);
    let mut site = new.clone();
    site.remote.site = Site::new("other.example").unwrap();
    let mut system = new.clone();
    system.remote.system = "another".into();
    for other in [site, system] {
        let list = slice::from_ref(&other);
        let asked = questions(&store, list, slice::from_ref(&old)).unwrap();
        assert_eq!(asked, [], "{:?}", other.remote);
        let answers = [(ask(&old, 0), moved_to(&other))];
        let settled = told(&mut store, list, &answers, "made-up").unwrap();
        assert_eq!(settled, Settled::default(), "{:?}", other.remote);
        assert_eq!(pass(&mut store, list).made, 1);
    }
}
