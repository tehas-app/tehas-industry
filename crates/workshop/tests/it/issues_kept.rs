//! The tickets the ticket pages keep: a slow read never puts back what a
//! later read or a press replaced.

use workshop::issues_kept::IssuesKept;

/// A ticket as the board reads it, told apart by its title alone.
fn item(title: &str) -> tehas_ports::WorkItem {
    use std::sync::OnceLock;
    static ONE: OnceLock<tehas_ports::WorkItem> = OnceLock::new();
    let mut item = ONE
        .get_or_init(|| {
            use tehas_ports::{Actor, Caller, Scope, Site};
            let world = tehas_ports::fake::World::new().ticket(1, |t| t);
            tehas_ports::fake::FakeSite::new(&world)
                .board(&Actor::Ours(Scope::Read), Caller::new("workshop.test"))
                .unwrap()
                .work_item(&world.key(1), &workshop::web::page_ask())
                .unwrap()
        })
        .clone();
    item.ticket.digest.title = title.to_owned();
    item
}

fn key(n: u64) -> (String, u64) {
    ("tehas".to_owned(), n)
}

#[test]
fn a_read_is_kept_and_says_whether_it_changed() {
    let kept = IssuesKept::new(4);
    assert!(kept.get(&key(1)).is_none());
    let one = kept.start();
    assert!(kept.keep(one, 100, key(1), Some(item("a"))));
    assert_eq!(kept.get(&key(1)), Some((100, item("a"))));
    // The same issue read again is no change, and is kept as newer.
    let two = kept.start();
    assert!(!kept.keep(two, 200, key(1), Some(item("a"))));
    assert_eq!(kept.get(&key(1)).unwrap().0, 200);
    let three = kept.start();
    assert!(kept.keep(three, 300, key(1), Some(item("b"))));
    // No such issue any more: a change, and nothing is kept.
    let four = kept.start();
    assert!(kept.keep(four, 400, key(1), None));
    assert!(kept.get(&key(1)).is_none());
}

#[test]
fn a_read_that_started_before_a_kept_one_is_dropped() {
    let kept = IssuesKept::new(4);
    let slow = kept.start();
    let fast = kept.start();
    assert!(kept.keep(fast, 100, key(1), Some(item("new"))));
    assert!(!kept.keep(slow, 99, key(1), Some(item("old"))));
    assert_eq!(kept.get(&key(1)).unwrap().1, item("new"));
}

#[test]
fn a_forgotten_read_is_not_served_and_an_earlier_read_does_not_return_it() {
    let kept = IssuesKept::new(4);
    let one = kept.start();
    kept.keep(one, 100, key(1), Some(item("a")));
    let behind = kept.start();
    kept.forget(&key(1));
    assert!(kept.get(&key(1)).is_none());
    assert!(!kept.keep(behind, 100, key(1), Some(item("a"))));
    assert!(kept.get(&key(1)).is_none());
    // A read that started after the press is served.
    let after = kept.start();
    assert!(kept.keep(after, 101, key(1), Some(item("b"))));
    assert_eq!(kept.get(&key(1)).unwrap().1, item("b"));
    // Forgetting an issue never read also drops a read started before.
    let early = kept.start();
    kept.forget(&key(2));
    assert!(!kept.keep(early, 100, key(2), Some(item(""))));
    assert!(kept.get(&key(2)).is_none());
}

#[test]
fn the_oldest_read_makes_room() {
    let kept = IssuesKept::new(2);
    for (n, at) in [(1, 300), (2, 100)] {
        let s = kept.start();
        kept.keep(s, at, key(n), Some(item("")));
    }
    let s = kept.start();
    kept.keep(s, 400, key(3), Some(item("")));
    assert!(kept.get(&key(2)).is_none());
    assert!(kept.get(&key(1)).is_some());
    assert!(kept.get(&key(3)).is_some());
}

#[test]
fn one_read_behind_a_page_at_a_time() {
    let kept = IssuesKept::new(2);
    assert!(kept.begin_refresh(&key(1)));
    assert!(!kept.begin_refresh(&key(1)));
    assert!(kept.begin_refresh(&key(2)));
    kept.end_refresh(&key(1));
    assert!(kept.begin_refresh(&key(1)));
}
