//! Made-up reads of a few tickets, taken in by lists in any order, with old
//! and repeated rows. Whatever came before, a list that has the newest read of
//! each ticket brings the store to those, and once more writes nothing. Each
//! run is the same every time: its number is the seed.

use work_orders::{State, Store};
use work_orders_sync::{Parent, Report, Seen, key};

use crate::support::{at, dir, made, of, pass, seen, ticket, typed};

const TICKETS: u64 = 5;
const READS: usize = 20;
const RUNS: u64 = 48;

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

    /// The rows in another order, some of them twice.
    fn mixed(&mut self, rows: &[Seen]) -> Vec<Seen> {
        let mut rows = rows.to_vec();
        for _ in 0..3 {
            rows.push(rows[self.below(rows.len())].clone());
        }
        for n in (1..rows.len()).rev() {
            rows.swap(n, self.below(n + 1));
        }
        rows
    }

    /// A read of ticket `n` at `secs`. A parent has a lower number, so that no
    /// loop makes the order count.
    fn read(&mut self, n: u64, secs: i64) -> Seen {
        let mut read = seen(n);
        let repo = ["acme/web", "acme/site"][self.below(2)];
        read.remote.display_key = key(repo, n);
        read.remote.url = Some(format!("https://tickets.example/{}", self.below(3)));
        read.typed = [typed("task", "none"), typed("epic", "Epic")][self.below(2)].clone();
        read.open = self.below(2) == 0;
        read.parent = match self.below(4) {
            0 => Parent::None,
            1 => Parent::Outside,
            _ if n == 1 => Parent::None,
            _ => Parent::Is(ticket("acme/web", 1 + self.below(n as usize - 1) as u64)),
        };
        read.read_at = at(secs);
        read
    }
}

/// All that is written of the tickets.
fn all(store: &Store) -> String {
    let ids = (1..=TICKETS).map(|n| of(store, &ticket("acme/web", n)).id);
    let one = |id| (store.log(&id).unwrap(), store.refs(&id).unwrap());
    format!("{:?}", ids.map(one).collect::<Vec<_>>())
}

/// Each work order is as the newest read of its ticket says.
fn check(store: &Store, rows: &[Seen], run: &str) {
    let newest = |n: u64| {
        let id = ticket("acme/web", n).stable_id;
        let of_it = rows.iter().filter(|r| r.remote.stable_id == id);
        of_it.max_by_key(|r| r.read_at.secs()).unwrap()
    };
    for n in 1..=TICKETS {
        let read = newest(n);
        let (is, held) = store.held(&read.remote).unwrap().unwrap();
        assert_eq!(held.remote, read.remote, "{run}, ticket {n}");
        assert_eq!(is.type_name, read.typed.name, "{run}, ticket {n}");
        assert_eq!(is.state == State::Open, read.open, "{run}, ticket {n}");
        let above = match &read.parent {
            Parent::Is(parent) => {
                let above = of(store, parent);
                (above.type_name == "epic").then_some(above.id)
            }
            _ => None,
        };
        assert_eq!(is.parent.map(|p| p.0), above, "{run}, ticket {n}");
    }
}

#[test]
fn the_newest_reads_are_what_is_left() {
    let mut noted = 0;
    for seed in 0..RUNS {
        let d = dir();
        let mut store = made(&d);
        let mut random = Random(seed);
        // One read of each ticket at least, and no two at one time.
        let rows: Vec<Seen> = (0..READS)
            .map(|n| {
                let ticket = match n as u64 {
                    first if first < TICKETS => first + 1,
                    _ => 1 + random.below(TICKETS as usize) as u64,
                };
                random.read(ticket, n as i64)
            })
            .collect();
        let rows = random.mixed(&rows);
        for round in 0..3 {
            let run = format!("run {seed}, round {round}");
            // Some of the rows, as an old list has them, and then all.
            for _ in 0..random.below(3) {
                let from = random.below(rows.len());
                let to = from + random.below(rows.len() - from) + 1;
                pass(&mut store, &random.mixed(&rows[from..to]));
            }
            pass(&mut store, &random.mixed(&rows));
            check(&store, &rows, &run);
            let before = all(&store);
            let again = pass(&mut store, &random.mixed(&rows));
            assert_eq!(again, Report::default(), "{run}");
            assert_eq!(all(&store), before, "{run}");
            // A list with none of the newest reads. A ticket whose newest read
            // changed something stays as it is, and the next round puts any
            // other right.
            let last = |r: &Seen| {
                let later = |o: &Seen| o.read_at.secs() > r.read_at.secs();
                let same = |o: &&Seen| o.remote.stable_id == r.remote.stable_id;
                !rows.iter().filter(same).any(later)
            };
            let (newest, old): (Vec<Seen>, Vec<Seen>) = rows.iter().cloned().partition(last);
            let of_each = |store: &Store| {
                let held = newest
                    .iter()
                    .map(|r| store.held(&r.remote).unwrap().unwrap());
                held.collect::<Vec<_>>()
            };
            let before = of_each(&store);
            pass(&mut store, &random.mixed(&old));
            for ((read, was), is) in newest.iter().zip(&before).zip(&of_each(&store)) {
                if was.1.taken_at == Some(read.read_at) {
                    noted += 1;
                    assert_eq!(is, was, "{run}");
                }
            }
        }
    }
    assert!(noted > 100, "{noted}");
}
