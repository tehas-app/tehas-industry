use queue::budget::{
    Asked, FIELDS_EVERY_SECS, SYNC_FLOOR_SECS, WRITES_PER_PASS, first, may_write, sync_wait,
};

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

#[test]
fn the_fields_write_once_a_window_however_often_a_sync_runs() {
    assert!(may_write(None, 1000));
    // Syncs every 30 seconds after a write: none writes until the window ends.
    for now in [1000, 1030, 1060, 1090, 1119] {
        assert!(!may_write(Some(1000), now), "{now}");
    }
    assert!(may_write(Some(1000), 1000 + FIELDS_EVERY_SECS));
    const { assert!(FIELDS_EVERY_SECS >= 120) };
    // A clock that went back writes nothing until the window has passed.
    assert!(!may_write(Some(1000), 900));
}

#[test]
fn a_press_syncs_at_once_and_the_rest_wait_for_the_floor() {
    let last = Some(1000);
    for now in [1000, 1050, 1200, 5000] {
        assert_eq!(sync_wait(last, now, Asked::Press), 0, "{now}");
    }
    for asked in [Asked::Event, Asked::Timer] {
        assert_eq!(sync_wait(None, 1000, asked), 0);
        assert_eq!(sync_wait(last, 1000, asked), SYNC_FLOOR_SECS);
        assert_eq!(sync_wait(last, 1030, asked), SYNC_FLOOR_SECS - 30);
        assert_eq!(sync_wait(last, 1000 + SYNC_FLOOR_SECS, asked), 0);
        assert_eq!(sync_wait(last, 9000, asked), 0);
        // A clock that went back waits one floor, no more.
        assert_eq!(sync_wait(last, 10, asked), SYNC_FLOOR_SECS);
    }
}
