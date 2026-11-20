//! The stall rule (#1411): an issue the factory keeps refusing leaves the
//! ranking, and comes back when the refusals stop or the issue changes.

use std::collections::BTreeMap;

use queue::stall::{Decided, Said, Seen, Stalls};

fn decided(rows: &[(u64, i64, Said)]) -> Option<BTreeMap<u64, Decided>> {
    Some(
        rows.iter()
            .map(|&(n, at, said)| {
                (
                    n,
                    Decided {
                        at,
                        said,
                        reason: format!("reason at {at}"),
                    },
                )
            })
            .collect(),
    )
}

fn seen(rows: &[(u64, i64, Said)], first: Option<u64>, free: bool) -> Seen {
    Seen {
        decided: decided(rows),
        first,
        free,
        updated: [(7, "t1".to_owned()), (8, "t1".to_owned())].into(),
    }
}

/// Two syncs, each with a newer skip while first with a lane free.
fn stalled_7() -> Stalls {
    let s = Stalls::default().step(&seen(&[(7, 100, Said::Refused)], Some(7), true));
    assert!(s.stalled().is_empty(), "one sync is not enough");
    let s = s.step(&seen(&[(7, 160, Said::Refused)], Some(7), true));
    assert_eq!(s.stalled(), [(7, "reason at 160".to_owned())].into());
    s
}

#[test]
fn two_syncs_of_new_refusals_stall_the_first_issue() {
    stalled_7();
}

#[test]
fn the_same_refusal_read_twice_counts_once() {
    let s = Stalls::default().step(&seen(&[(7, 100, Said::Refused)], Some(7), true));
    let s = s.step(&seen(&[(7, 100, Said::Refused)], Some(7), true));
    assert!(s.stalled().is_empty());
    // The count stands: the next new refusal stalls it.
    let s = s.step(&seen(&[(7, 160, Said::Refused)], Some(7), true));
    assert_eq!(s.stalled().len(), 1);
}

#[test]
fn only_the_first_issue_with_a_free_lane_is_counted() {
    let s = Stalls::default().step(&seen(&[(7, 100, Said::Refused)], Some(8), true));
    let s = s.step(&seen(&[(7, 160, Said::Refused)], Some(8), true));
    assert!(s.stalled().is_empty(), "not first");
    let s = Stalls::default().step(&seen(&[(7, 100, Said::Refused)], Some(7), false));
    let s = s.step(&seen(&[(7, 160, Said::Refused)], Some(7), false));
    assert!(s.stalled().is_empty(), "no lane free");
    // A sync between that is not first ends the run.
    let s = Stalls::default().step(&seen(&[(7, 100, Said::Refused)], Some(7), true));
    let s = s.step(&seen(&[(7, 130, Said::Refused)], Some(8), true));
    let s = s.step(&seen(&[(7, 160, Said::Refused)], Some(7), true));
    assert!(s.stalled().is_empty());
}

#[test]
fn a_start_or_a_wait_between_ends_the_run() {
    for said in [Said::Other, Said::Waits] {
        let s = Stalls::default().step(&seen(&[(7, 100, Said::Refused)], Some(7), true));
        let s = s.step(&seen(&[(7, 130, said)], Some(7), true));
        let s = s.step(&seen(&[(7, 160, Said::Refused)], Some(7), true));
        assert!(s.stalled().is_empty(), "{said:?}");
    }
}

#[test]
fn a_stall_stands_while_the_factory_refuses_or_waits() {
    let s = stalled_7();
    // Out of the order, the dispatcher only says it waits.
    let s = s.step(&seen(&[(7, 220, Said::Waits)], Some(8), true));
    let s = s.step(&seen(&[(7, 280, Said::Refused)], None, false));
    assert_eq!(s.stalled(), [(7, "reason at 280".to_owned())].into());
    assert_eq!(s.get(7).unwrap().at, 280);
}

#[test]
fn a_start_or_silence_readmits() {
    let s = stalled_7().step(&seen(&[(7, 220, Said::Other)], Some(8), true));
    assert!(s.stalled().is_empty());
    let s = stalled_7().step(&seen(&[], Some(8), true));
    assert!(s.stalled().is_empty());
}

#[test]
fn a_change_on_github_readmits_and_its_old_refusal_does_not_count_again() {
    let mut changed = seen(&[(7, 160, Said::Refused)], Some(8), true);
    changed.updated.insert(7, "t2".to_owned());
    let s = stalled_7().step(&changed);
    assert!(s.stalled().is_empty());
    // First again, the same refusal is read: it does not count.
    let mut again = seen(&[(7, 160, Said::Refused)], Some(7), true);
    again.updated.insert(7, "t2".to_owned());
    let s = s.step(&again);
    let s = s.step(&again);
    assert!(s.stalled().is_empty());
    // Two new ones do.
    let mut new = seen(&[(7, 220, Said::Refused)], Some(7), true);
    new.updated.insert(7, "t2".to_owned());
    let s = s.step(&new);
    let mut newer = seen(&[(7, 280, Said::Refused)], Some(7), true);
    newer.updated.insert(7, "t2".to_owned());
    assert_eq!(s.step(&newer).stalled().len(), 1);
}

#[test]
fn unread_decisions_stall_nothing_and_forget_the_counts() {
    let unread = Seen {
        decided: None,
        first: Some(7),
        free: true,
        ..Seen::default()
    };
    assert_eq!(stalled_7().step(&unread), Stalls::default());
    let s = Stalls::default().step(&seen(&[(7, 100, Said::Refused)], Some(7), true));
    let s = s.step(&unread);
    let s = s.step(&seen(&[(7, 160, Said::Refused)], Some(7), true));
    assert!(s.stalled().is_empty());
}
