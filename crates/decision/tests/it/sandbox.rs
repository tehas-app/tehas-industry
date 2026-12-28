//! A sandbox in the pool (#1848, tehas-docs `outputs/2026-11-26-sandbox-spec.md`
//! section 3.2): it takes one cycle's room against the pool's ceiling, it
//! is placed only where that room is free, and the decision gives cycles
//! only the room the sandboxes leave.

use decision::{DiskHold, Factory, Place, Pool, Priority, Report, Seconds, State, decide, place};

const T0: Seconds = 1_760_000_000;

fn pool(ceiling: u32) -> Pool {
    Pool {
        ceiling,
        max_wait: 86_400,
        stuck_after: 1_800,
    }
}

fn factory(name: &str, running: u32, sandboxes: u32, waiting: u32) -> Factory {
    Factory {
        name: name.into(),
        priority: Priority::Normal,
        running,
        report: Some(Report {
            waiting,
            startable: waiting,
            ..Report::default()
        }),
        budget_spent: false,
        disk_held: None,
        wip: None,
        waiting_review: None,
        sandboxes,
        theirs: None,
    }
}

#[test]
fn a_sandbox_takes_a_cycle_s_room_from_the_decision() {
    let fs = [factory("a", 1, 2, 5), factory("b", 0, 0, 5)];
    let d = decide(&pool(4), &fs, &State::default(), T0);
    let slots: u32 = d.allowances.values().map(|a| a.slots).sum();
    assert_eq!(
        slots, 1,
        "four places, one cycle and two sandboxes: one left"
    );
}

#[test]
fn a_sandbox_is_never_a_cycle_of_its_factory_s_limit() {
    let fs = [factory("a", 1, 2, 0)];
    let d = decide(&pool(4), &fs, &State::default(), T0);
    assert_eq!(d.allowances["a"].cycles, 1);
}

#[test]
fn sandboxes_that_fill_the_pool_leave_no_slot() {
    let fs = [factory("a", 0, 3, 5)];
    let d = decide(&pool(3), &fs, &State::default(), T0);
    assert_eq!(d.allowances["a"].slots, 0);
    assert_eq!(d.allowances["a"].why, decision::Why::PoolFull);
}

#[test]
fn a_sandbox_is_placed_where_the_pool_has_room() {
    let fs = [factory("a", 1, 1, 0), factory("b", 1, 0, 0)];
    assert_eq!(place(&pool(4), &fs, "a"), Place::Room);
    assert_eq!(place(&pool(4), &fs, "b"), Place::Room);
}

#[test]
fn a_full_pool_is_a_wait_that_says_what_fills_it() {
    let fs = [factory("a", 2, 1, 0), factory("b", 1, 0, 0)];
    assert_eq!(
        place(&pool(4), &fs, "b"),
        Place::Full {
            ceiling: 4,
            cycles: 3,
            sandboxes: 1,
        }
    );
}

#[test]
fn a_pool_over_its_ceiling_is_full_too() {
    let fs = [factory("a", 5, 0, 0)];
    assert!(matches!(place(&pool(4), &fs, "a"), Place::Full { .. }));
}

#[test]
fn a_factory_the_pool_does_not_hold_has_no_place() {
    let fs = [factory("a", 0, 0, 0)];
    assert_eq!(place(&pool(4), &fs, "b"), Place::NotInPool);
}

#[test]
fn a_disk_hold_places_no_sandbox() {
    let mut a = factory("a", 0, 0, 0);
    a.disk_held = Some(DiskHold::Silent);
    assert_eq!(
        place(&pool(4), &[a], "a"),
        Place::DiskHeld(DiskHold::Silent)
    );
}

#[test]
fn a_down_factory_still_counts_what_runs() {
    let mut a = factory("a", 2, 1, 0);
    a.report = None;
    let fs = [a, factory("b", 0, 0, 0)];
    assert!(matches!(place(&pool(3), &fs, "b"), Place::Full { .. }));
}
