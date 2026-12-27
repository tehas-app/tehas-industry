//! Which state may follow which, what may be above what, and whose type
//! stays.

use work_orders::{Error, OnSet, Relation, State, Typed, WorkOrder};

use crate::support::{at, dir, made, mint_at, new, now, side, ticket, whats};

const ALL: [State; 5] = [
    State::Open,
    State::Closed,
    State::Merged,
    State::Split,
    State::Abandoned,
];

/// What leads from one state (a row) to another (a column), in the order of
/// [`ALL`]: a person's `set`, a `merge`, a `split`, nothing to do (`same`),
/// or no way (`-`). Five words are the whole input, so this is every case.
const TABLE: [[&str; 5]; 5] = [
    ["same", "set", "merge", "split", "set"],
    ["set", "same", "merge", "-", "-"],
    ["-", "-", "-", "-", "-"],
    ["-", "-", "-", "-", "-"],
    ["set", "-", "merge", "-", "same"],
];

fn way(from: State, to: State) -> &'static str {
    match (from.on_set(to), to) {
        (OnSet::Changes, _) => "set",
        (OnSet::Stays, _) => "same",
        (OnSet::Refused, State::Merged) if from.may_be_merged() => "merge",
        (OnSet::Refused, State::Split) if from.may_be_split() => "split",
        (OnSet::Refused, _) => "-",
    }
}

#[test]
fn every_pair_of_states() {
    for (from, row) in ALL.into_iter().zip(TABLE) {
        for (to, want) in ALL.into_iter().zip(row) {
            assert_eq!(way(from, to), want, "{from} to {to}");
        }
    }
}

#[test]
fn only_an_open_one_takes_others_over() {
    let may: Vec<State> = ALL.into_iter().filter(|s| s.may_survive()).collect();
    assert_eq!(may, [State::Open]);
}

#[test]
fn a_state_is_set_once_and_never_to_merged_or_split() {
    let d = dir();
    let mut store = made(&d);
    let id = new(&mut store, &ticket("a/x#1", None)).id;
    for to in [State::Closed, State::Closed, State::Open, State::Abandoned] {
        store.set_state(&id, to, "ann", now()).unwrap();
        let found = store.holder(&ticket("a/x#1", None)).unwrap().unwrap();
        assert_eq!(found.work_order.state, to);
    }
    let lines = ["minted", "state-set", "state-set", "state-set"];
    assert_eq!(whats(&store.log(&id).unwrap()), lines);
    for to in [State::Merged, State::Split, State::Closed] {
        let refused = Error::State {
            id: id.clone(),
            is: State::Abandoned,
        };
        assert_eq!(store.set_state(&id, to, "ann", now()), Err(refused));
    }
    assert_eq!(whats(&store.log(&id).unwrap()), lines);
}

#[test]
fn a_parent_loop_is_refused() {
    let d = dir();
    let mut store = made(&d);
    let [a, b, c, e] = ["a/x#1", "a/x#2", "a/x#3", "a/x#4"].map(|key| {
        let WorkOrder { id, .. } = new(&mut store, &ticket(key, None));
        id
    });
    let itself = Err(Error::Itself(a.clone()));
    assert_eq!(store.set_parent(&a, &a, now()), itself);
    // a over b over c.
    for _ in 0..2 {
        store.set_parent(&b, &a, now()).unwrap();
        store.set_parent(&c, &b, now()).unwrap();
    }
    assert_eq!(whats(&store.log(&c).unwrap()), ["minted", "parent-set"]);
    for below in [&b, &c] {
        let related = Err(Error::Related(a.clone(), below.clone()));
        assert_eq!(store.set_parent(&a, below, now()), related);
    }
    store.set_parent(&c, &e, now()).unwrap();
    store.set_parent(&a, &c, now()).unwrap();
    let parent = |key| {
        let found = store.holder(&ticket(key, None)).unwrap().unwrap();
        found.work_order.parent
    };
    assert_eq!(parent("a/x#3"), Some((e.clone(), Relation::PartOf)));
    assert_eq!(parent("a/x#1"), Some((c.clone(), Relation::PartOf)));

    // Made by hand, since this store has no split yet.
    side(&d)
        .execute(
            "UPDATE work_orders SET parent_rel = 'split-from' WHERE id = ?1",
            [c.as_str()],
        )
        .unwrap();
    let answer = store.set_parent(&c, &b, now());
    assert_eq!(answer, Err(Error::Related(c, e)));
}

#[test]
fn a_persons_type_stays() {
    let d = dir();
    let mut store = made(&d);
    let origin = ticket("a/x#1", None);
    let id = new(&mut store, &origin).id;
    let read = |name: &str, word: Option<&str>| Typed {
        name: name.into(),
        word: word.map(str::to_owned),
    };
    let of = |store: &work_orders::Store| {
        let found = store.holder(&origin).unwrap().unwrap().work_order;
        (found.type_name, found.type_word, found.type_set_by)
    };
    let is = |name: &str, word: &str, by: Option<&str>| {
        (
            name.to_owned(),
            Some(word.to_owned()),
            by.map(str::to_owned),
        )
    };
    // Until a person sets one, the type follows the site's.
    store
        .mint(&origin, &read("epic", Some("Epic")), at(1))
        .unwrap();
    assert_eq!(of(&store), is("epic", "Epic", None));
    // An older read, a read with no word and an object that is not the
    // origin change nothing.
    mint_at(&mut store, &origin, 0);
    store.mint(&origin, &read("task", None), at(2)).unwrap();
    let linked = ticket("a/x#2", None);
    store.link(&id, &linked, now()).unwrap();
    mint_at(&mut store, &linked, 3);
    assert_eq!(of(&store), is("epic", "Epic", None));

    for _ in 0..2 {
        store.set_type(&id, "bug", "ann", at(3)).unwrap();
        assert_eq!(of(&store), is("bug", "Epic", Some("ann")));
    }
    mint_at(&mut store, &origin, 4);
    mint_at(&mut store, &origin, 5);
    assert_eq!(of(&store), is("bug", "Task", Some("ann")));
    let lines = ["minted", "type-read", "linked", "type-set", "type-read"];
    assert_eq!(whats(&store.log(&id).unwrap()), lines);

    new(&mut store, &ticket("a/x#3", None));
    let used: Vec<String> = store.types_in_use().unwrap().into_iter().collect();
    assert_eq!(used, ["bug", "task"]);
}
