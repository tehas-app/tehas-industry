//! The issues the ticket pages keep: a slow read never puts back what a
//! later read or a press replaced.

use serde_json::json;
use workshop::issues_kept::IssuesKept;

fn key(n: u64) -> (String, u64) {
    ("tehas".to_owned(), n)
}

#[test]
fn a_read_is_kept_and_says_whether_it_changed() {
    let kept = IssuesKept::new(4);
    assert!(kept.get(&key(1)).is_none());
    let one = kept.start();
    assert!(kept.keep(one, 100, key(1), Some(json!({"title": "a"}))));
    assert_eq!(kept.get(&key(1)), Some((100, json!({"title": "a"}))));
    // The same issue read again is no change, and is kept as newer.
    let two = kept.start();
    assert!(!kept.keep(two, 200, key(1), Some(json!({"title": "a"}))));
    assert_eq!(kept.get(&key(1)).unwrap().0, 200);
    let three = kept.start();
    assert!(kept.keep(three, 300, key(1), Some(json!({"title": "b"}))));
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
    assert!(kept.keep(fast, 100, key(1), Some(json!({"title": "new"}))));
    assert!(!kept.keep(slow, 99, key(1), Some(json!({"title": "old"}))));
    assert_eq!(kept.get(&key(1)).unwrap().1, json!({"title": "new"}));
}

#[test]
fn a_forgotten_read_is_not_served_and_an_earlier_read_does_not_return_it() {
    let kept = IssuesKept::new(4);
    let one = kept.start();
    kept.keep(one, 100, key(1), Some(json!({"title": "a"})));
    let behind = kept.start();
    kept.forget(&key(1));
    assert!(kept.get(&key(1)).is_none());
    assert!(!kept.keep(behind, 100, key(1), Some(json!({"title": "a"}))));
    assert!(kept.get(&key(1)).is_none());
    // A read that started after the press is served.
    let after = kept.start();
    assert!(kept.keep(after, 101, key(1), Some(json!({"title": "b"}))));
    assert_eq!(kept.get(&key(1)).unwrap().1, json!({"title": "b"}));
    // Forgetting an issue never read also drops a read started before.
    let early = kept.start();
    kept.forget(&key(2));
    assert!(!kept.keep(early, 100, key(2), Some(json!({}))));
    assert!(kept.get(&key(2)).is_none());
}

#[test]
fn the_oldest_read_makes_room() {
    let kept = IssuesKept::new(2);
    for (n, at) in [(1, 300), (2, 100)] {
        let s = kept.start();
        kept.keep(s, at, key(n), Some(json!({})));
    }
    let s = kept.start();
    kept.keep(s, 400, key(3), Some(json!({})));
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
