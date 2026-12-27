//! Several programs at the store at once.

use std::num::NonZeroU64;
use std::sync::Barrier;

use work_orders::{Error, Minted, Store};

use crate::support::{dir, made, mint_at, now, side, ta, ticket};

#[test]
fn four_writers_mint_the_same_tickets_once() {
    const TICKETS: i64 = 200;
    let d = dir();
    drop(made(&d));
    let start = Barrier::new(4);
    let new: usize = std::thread::scope(|s| {
        let writers: Vec<_> = (0..4)
            .map(|_| {
                s.spawn(|| {
                    let mut store = Store::open(&d.join("w.db"), &ta()).unwrap();
                    start.wait();
                    (0..TICKETS)
                        .map(|n| ticket(&format!("a/x#{n}"), Some(&format!("I_{n}"))))
                        .map(|origin| mint_at(&mut store, &origin, 0))
                        .filter(|minted| matches!(minted, Minted::New(_)))
                        .count()
                })
            })
            .collect();
        writers.into_iter().map(|w| w.join().unwrap()).sum()
    });
    assert_eq!(new as i64, TICKETS);
    let numbers: [i64; 5] = side(&d)
        .query_row(
            "SELECT count(*), min(short), max(short),
               (SELECT next_short FROM work_order_store), (SELECT count(*) FROM work_order_log)
             FROM work_orders",
            [],
            |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]),
        )
        .unwrap();
    assert_eq!(numbers, [TICKETS, 1, TICKETS, TICKETS + 1, TICKETS]);
}

#[test]
fn first_creates_race_and_one_wins() {
    for _ in 0..20 {
        let d = dir();
        let path = d.join("w.db");
        let start = Barrier::new(6);
        let answers: Vec<Option<Error>> = std::thread::scope(|s| {
            let makers: Vec<_> = (0..6)
                .map(|_| {
                    s.spawn(|| {
                        start.wait();
                        Store::create(&path, &ta(), NonZeroU64::MIN, now()).err()
                    })
                })
                .collect();
            makers.into_iter().map(|m| m.join().unwrap()).collect()
        });
        let made = answers.iter().filter(|a| a.is_none()).count();
        assert_eq!(made, 1, "{answers:?}");
        let exists = Error::Exists { path: path.clone() };
        assert!(
            answers.iter().flatten().all(|e| *e == exists),
            "{answers:?}"
        );
        assert!(Store::open(&path, &ta()).is_ok());
    }
}
