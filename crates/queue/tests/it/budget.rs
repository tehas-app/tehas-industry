use queue::budget::{WRITES_PER_PASS, first};

#[test]
fn a_pass_writes_the_first_up_to_the_budget_and_leaves_the_rest() {
    let strays: Vec<u64> = (1..=370).collect();
    let now = first(strays.clone(), |_| 1, WRITES_PER_PASS);
    assert_eq!(now, (1..=WRITES_PER_PASS as u64).collect::<Vec<_>>());
    // Fewer than the budget are all written.
    assert_eq!(first(vec![1, 2, 3], |_| 1, 20), vec![1, 2, 3]);
    assert!(first(Vec::<u64>::new(), |_| 1, 20).is_empty());
}

#[test]
fn costs_add_up_and_a_large_first_write_is_never_put_off() {
    // (issue, cost): a type and two links cost three.
    let w = vec![(1, 3), (2, 2), (3, 4), (4, 1)];
    assert_eq!(first(w.clone(), |x| x.1, 5), vec![(1, 3), (2, 2)]);
    assert_eq!(first(w.clone(), |x| x.1, 6), vec![(1, 3), (2, 2)]);
    assert_eq!(first(vec![(9, 30), (1, 1)], |x| x.1, 5), vec![(9, 30)]);
    // A write that costs nothing still waits once the budget is spent.
    assert_eq!(first(vec![(1, 5), (2, 0)], |x| x.1, 5), vec![(1, 5)]);
}
