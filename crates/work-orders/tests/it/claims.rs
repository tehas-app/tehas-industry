//! What the store says of its objects, against a small model of it, over many
//! runs of made-up calls. Each run is the same every time: its number is the
//! seed.

use std::collections::{BTreeMap, BTreeSet};

use tehas_ports::WorkOrderId;
use work_orders::{Error, Minted, RemoteRef, Role, State, Store, Typed};

use crate::support::{at, dir, made, now, task, ticket};

/// How many addresses there are, and the calls and runs with them.
const ADDRESSES: usize = 6;
const CALLS: usize = 30;
const START: usize = 4;
const RUNS: u64 = 32;

/// Numbers that look random, by the rule of `splitmix64`.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((x ^ (x >> 31)) % end as u64) as usize
    }

    fn shuffle<T>(&mut self, all: &mut [T]) {
        for n in (1..all.len()).rev() {
            all.swap(n, self.below(n + 1));
        }
    }
}

fn address(n: usize) -> RemoteRef {
    ticket(&format!("p{n}/x#1"), Some(&format!("I_{n}")))
}

/// One outside object: its addresses, each with the latest claim that it is
/// there and its place in the order in which they came.
struct Thing {
    order: usize,
    origin: bool,
    at: BTreeMap<usize, (Option<i64>, usize)>,
}

impl Thing {
    fn live(&self) -> usize {
        let latest = self.at.iter().max_by_key(|(_, claim)| **claim);
        *latest.unwrap().0
    }
}

/// A work order. Its place in the list is its number.
struct Order {
    id: WorkOrderId,
    state: State,
    into: Option<usize>,
    above: Option<usize>,
}

#[derive(Default)]
struct Model {
    orders: Vec<Order>,
    things: Vec<Thing>,
    /// The merges that were done: into which, and of which.
    merges: Vec<(usize, [usize; 2])>,
    came: usize,
}

impl Model {
    fn add_order(&mut self, id: WorkOrderId, above: Option<usize>) -> usize {
        self.orders.push(Order {
            id,
            state: State::Open,
            into: None,
            above,
        });
        self.orders.len() - 1
    }

    fn add_thing(&mut self, order: usize, origin: bool, address: usize) {
        self.came += 1;
        self.things.push(Thing {
            order,
            origin,
            at: BTreeMap::from([(address, (None, self.came))]),
        });
    }

    fn of(&self, address: usize) -> Option<usize> {
        self.things.iter().position(|t| t.at.contains_key(&address))
    }

    fn standing(&self, mut order: usize) -> usize {
        while let Some(into) = self.orders[order].into {
            order = into;
        }
        order
    }

    fn is_above(&self, above: usize, mut order: usize) -> bool {
        while let Some(next) = self.orders[order].above {
            if next == above {
                return true;
            }
            order = next;
        }
        false
    }

    fn has_origin(&self, order: usize) -> bool {
        self.things.iter().any(|t| t.origin && t.order == order)
    }

    fn follow(&mut self, old: usize, new: usize, secs: i64) -> bool {
        let Some(from) = self.of(old) else {
            return false;
        };
        let there = self.of(new);
        if there.is_some_and(|t| self.things[t].order != self.things[from].order) {
            return false;
        }
        if old == new {
            return true;
        }
        self.came += 1;
        let mut whole = self.things.remove(from);
        if let Some(there) = self.of(new) {
            let other = self.things.remove(there);
            whole.origin |= other.origin;
            whole.at.extend(other.at);
        }
        let claim = whole.at.entry(new).or_insert((None, self.came));
        claim.0 = claim.0.max(Some(secs));
        self.things.push(whole);
        true
    }

    fn merge(&mut self, survivor: usize, others: &[usize]) -> bool {
        let mut left = Vec::new();
        for &other in others {
            if other == survivor {
                return false;
            }
            match self.orders[other].state {
                State::Merged if self.standing(other) == self.standing(survivor) => {}
                State::Merged | State::Split => return false,
                _ => left.push(other),
            }
        }
        if !left.is_empty() && self.orders[survivor].state != State::Open {
            return false;
        }
        let related = |&o: &usize| self.is_above(o, survivor) || self.is_above(survivor, o);
        if left.iter().any(related) {
            return false;
        }
        left.sort_unstable();
        left.dedup();
        for other in left {
            let taken = !self.has_origin(survivor);
            for thing in self.things.iter_mut().filter(|t| t.order == other) {
                thing.order = survivor;
                thing.origin &= taken;
            }
            for order in &mut self.orders {
                if order.above == Some(other) {
                    order.above = Some(survivor);
                }
            }
            self.orders[other].state = State::Merged;
            self.orders[other].into = Some(survivor);
        }
        true
    }

    /// The store says the same as this model, of every address and every
    /// work order.
    fn check(&self, store: &Store, after: &str) {
        for n in 0..ADDRESSES {
            let holder = store.holder(&address(n)).unwrap();
            let want = self.of(n).map(|t| &self.orders[self.things[t].order].id);
            let found = holder.as_ref().map(|r| &r.work_order.id);
            assert_eq!(found, want, "who holds {n}, after {after}");
        }
        for (n, order) in self.orders.iter().enumerate() {
            let mut found: Vec<(String, Role, bool)> = store
                .refs(&order.id)
                .unwrap()
                .into_iter()
                .map(|r| (r.remote.display_key, r.role, r.live))
                .collect();
            found.sort_by(|a, b| a.0.cmp(&b.0));
            let mut want = Vec::new();
            for thing in self.things.iter().filter(|t| t.order == n) {
                for &a in thing.at.keys() {
                    let live = a == thing.live();
                    let role = if live && thing.origin {
                        Role::Origin
                    } else {
                        Role::Linked
                    };
                    want.push((address(a).display_key, role, live));
                }
            }
            want.sort_by(|a, b| a.0.cmp(&b.0));
            assert_eq!(found, want, "work order {}, after {after}", n + 1);
        }
    }
}

/// One made-up call, on the store and on the model, which agree on whether it
/// is refused. It says what was asked.
fn call(random: &mut Random, store: &mut Store, model: &mut Model) -> String {
    // A run starts with some work orders, so that there is something to merge.
    let start = model.orders.len();
    let a = if start < START {
        start
    } else {
        random.below(ADDRESSES)
    };
    let b = random.below(ADDRESSES);
    let secs = random.below(8) as i64;
    let kind = random.below(30);
    if kind < 4 || start < START {
        let minted = store.mint(&address(a), &task(), at(secs)).unwrap();
        match (minted, model.of(a)) {
            (Minted::New(made), None) => {
                let order = model.add_order(made.id, None);
                model.add_thing(order, true, a);
            }
            (Minted::Known { work_order, twin }, Some(t)) => {
                assert_eq!(work_order.id, model.orders[model.things[t].order].id);
                assert_eq!(twin, None);
            }
            (minted, _) => panic!("mint {a}: {minted:?}"),
        }
        return format!("mint {a}");
    }
    let x = random.below(model.orders.len());
    let y = random.below(model.orders.len());
    // Half of the merges name one other, so that more of them are taken.
    let z = [y, random.below(model.orders.len())][random.below(2)];
    let id = |n: usize| model.orders[n].id.clone();
    let (asked, done, want) = match kind {
        4..=5 => {
            let done = store.link(&id(x), &address(a), at(secs));
            let order = model.standing(x);
            let held = model.of(a).map(|t| model.things[t].order);
            if held.is_none() {
                model.add_thing(order, false, a);
            }
            let want = held.is_none_or(|held| held == order);
            (format!("link {a} to {}", x + 1), done.map(drop), want)
        }
        6..=16 => {
            let done = store.follow(&address(a), &address(b), "ann", at(secs));
            let want = model.follow(a, b, secs);
            (format!("follow {a} to {b} at {secs}"), done.map(drop), want)
        }
        17..=23 => {
            // One in two asks for a merge that was done before.
            let before = model.merges.len();
            let (x, others) = match random.below(2) {
                0 if before > 0 => model.merges[random.below(before)],
                _ => (x, [y, z]),
            };
            let done = store.merge(&id(x), &others.map(id), "ann", at(secs));
            let want = model.merge(x, &others);
            if let Ok(last) = &done {
                model.merges.push((x, others));
                assert_eq!(last.id, model.orders[model.standing(x)].id);
            }
            let asked = format!("merge {} and {} into {}", y + 1, z + 1, x + 1);
            (asked, done.map(drop), want)
        }
        24..=28 => {
            let done = store.move_ref(&address(a), &id(x), "ann", at(secs));
            let to = model.standing(x);
            let want = model.of(a).is_some_and(|t| {
                let thing = &mut model.things[t];
                let may = !thing.origin || thing.order == to;
                if may {
                    thing.order = to;
                }
                may
            });
            (format!("move {a} to {}", x + 1), done, want)
        }
        _ => {
            let done = store.split(&id(x), std::num::NonZeroU8::MIN, "ann", at(secs));
            let want = model.orders[x].state == State::Open;
            if let Ok(parts) = &done {
                model.orders[x].state = State::Split;
                model.add_order(parts[0].id.clone(), Some(x));
            }
            (format!("split {}", x + 1), done.map(drop), want)
        }
    };
    assert_eq!(done.is_ok(), want, "{asked}: {done:?}");
    asked
}

/// The live address of an origin gives its work order the type, and no other
/// address does.
fn only_the_live_origin_gives_the_type(store: &mut Store, model: &Model) {
    for n in 0..ADDRESSES {
        let Some(thing) = model.of(n).map(|t| &model.things[t]) else {
            continue;
        };
        let read = Typed {
            name: format!("type-{n}"),
            word: Some("Word".into()),
        };
        store.mint(&address(n), &read, at(100)).unwrap();
        let found = store.holder(&address(n)).unwrap().unwrap().work_order;
        let gives = thing.origin && thing.live() == n;
        assert_eq!(found.type_name == read.name, gives, "{n}");
    }
}

#[test]
fn the_store_says_what_the_model_says() {
    for seed in 0..RUNS {
        let d = dir();
        let mut store = made(&d);
        let mut random = Random(seed);
        let mut model = Model::default();
        let mut had = BTreeSet::new();
        let mut calls = format!("run {seed}:");
        for _ in 0..CALLS {
            let asked = call(&mut random, &mut store, &mut model);
            calls = format!("{calls}\n{asked}");
            model.check(&store, &calls);
            // Once a work order has an origin it has one until it is merged.
            for (n, order) in model.orders.iter().enumerate() {
                let refs = store.refs(&order.id).unwrap();
                let has = refs.iter().any(|r| r.role == Role::Origin);
                let merged = order.state == State::Merged;
                assert!(
                    has || merged || !had.contains(&n),
                    "{}, after {calls}",
                    n + 1
                );
                if has {
                    had.insert(n);
                }
            }
        }
        only_the_live_origin_gives_the_type(&mut store, &model);
    }
}

/// Every reference of a work order: its key, what it is, and if it is live.
type Said = Vec<(String, Role, bool)>;

/// Two tickets with a work order each and a linked object, and moves of them
/// all, told in the order of `claims`. One that is refused is told again when
/// more is known. The two are one from the claim at `merged` on.
fn told(claims: &[(usize, usize, i64)], merged: usize) -> Said {
    let d = dir();
    let mut store = made(&d);
    let ids = [0, 1].map(|n| match store.mint(&address(n), &task(), now()).unwrap() {
        Minted::New(made) => made.id,
        known => panic!("{known:?}"),
    });
    store.link(&ids[0], &address(2), now()).unwrap();
    let tell = |store: &mut Store, claims: &[(usize, usize, i64)]| -> Vec<_> {
        let refused = claims.iter().filter(|(old, new, secs)| {
            match store.follow(&address(*old), &address(*new), "ann", at(*secs)) {
                Ok(_) => false,
                Err(Error::NotHeld { .. } | Error::Apart { .. }) => true,
                Err(e) => panic!("{e}"),
            }
        });
        refused.copied().collect()
    };
    let mut left = tell(&mut store, &claims[..merged]);
    store.merge(&ids[0], &ids[1..], "ann", now()).unwrap();
    left.extend(&claims[merged..]);
    loop {
        let still = tell(&mut store, &left);
        if still.len() == left.len() {
            break;
        }
        left = still;
    }
    let refs = store.refs(&ids[0]).unwrap().into_iter();
    let mut said: Said = refs
        .map(|r| (r.remote.display_key, r.role, r.live))
        .collect();
    said.sort_by(|a, b| a.0.cmp(&b.0));
    said
}

#[test]
fn the_order_of_the_claims_says_nothing() {
    for seed in 0..RUNS {
        let mut random = Random(seed);
        // No two at one time: there the address that came last is the live one.
        let mut claims: Vec<_> = (1..9)
            .map(|secs| (random.below(ADDRESSES), random.below(ADDRESSES), secs))
            .collect();
        let first = told(&claims, random.below(9));
        for _ in 0..3 {
            random.shuffle(&mut claims);
            assert_eq!(
                told(&claims, random.below(9)),
                first,
                "run {seed}: {claims:?}"
            );
        }
    }
}
