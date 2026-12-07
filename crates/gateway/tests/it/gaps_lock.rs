//! The lock of the gaps file belongs to the gateway alone: only its start
//! makes it (`prepare_gaps`), and a gaps file there without one still
//! reads and reconciles. An absent lock is no writer's guard, so it holds
//! nothing of its own; the file missing, and a lock that is there and held
//! by another, are the failures (#2211).

use chrono::{DateTime, Utc};

fn dir(name: &str) -> testing::TestDir {
    testing::TestDir::new(&format!("gateway-{name}"))
}

fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// A gap opened and closed with four records lost, waiting for a person
/// to say what they cost.
fn waiting_gap(from: &str, to: &str) -> String {
    format!(
        "{{\"event\":\"opened\",\"from\":\"{from}\",\"lost\":4}}\n\
         {{\"event\":\"closed\",\"from\":\"{from}\",\"to\":\"{to}\",\"lost\":4}}\n"
    )
}

/// A gaps file with no lock file beside it reads whole: the reader never
/// makes the lock, and an absent one stops nothing.
#[test]
fn a_gaps_file_with_no_lock_file_reads() {
    let d = dir("gaps-lock-absent-read");
    let records = d.join("records.jsonl");
    let gaps = d.join("gaps.jsonl");
    std::fs::write(
        &gaps,
        waiting_gap("2026-11-03T07:00:00Z", "2026-11-03T08:00:00Z"),
    )
    .unwrap();
    let kept = gateway::records::read_gaps(&records)
        .unwrap()
        .expect("the file is there: it reads");
    let [(gap, tokens)] = &kept[..] else {
        panic!("the one waiting gap: {kept:?}");
    };
    assert_eq!(gap.from, "2026-11-03T07:00:00Z", "{gap:?}");
    assert_eq!(gap.lost, 4, "{gap:?}");
    assert_eq!(*tokens, None, "it still waits to be reconciled: {gap:?}");
    assert!(
        !d.join("gaps.jsonl.lock").exists(),
        "the reader makes no lock file"
    );
}

/// The gap in a gaps file with no lock file beside it reconciles: the
/// writer writes its line whole and syncs, and makes no lock of its own.
#[test]
fn a_gap_in_a_gaps_file_with_no_lock_file_reconciles() {
    let d = dir("gaps-lock-absent-reconcile");
    let records = d.join("records.jsonl");
    let gaps = d.join("gaps.jsonl");
    std::fs::write(
        &gaps,
        waiting_gap("2026-11-03T07:00:00Z", "2026-11-03T08:00:00Z"),
    )
    .unwrap();
    let gap = gateway::records::reconcile(
        &records,
        utc("2026-11-03T07:00:00Z"),
        10,
        "ann",
        utc("2026-11-03T09:00:00Z"),
        &[],
        None,
    )
    .expect("the lock file is absent: the gap reconciles");
    assert_eq!(gap.from, "2026-11-03T07:00:00Z", "{gap:?}");
    let kept = gateway::records::read_gaps(&records)
        .unwrap()
        .expect("the file is there: it reads");
    let [(gap, tokens)] = &kept[..] else {
        panic!("the one reconciled gap: {kept:?}");
    };
    assert_eq!(*tokens, Some(10), "ann said ten: {gap:?}");
    assert!(
        !d.join("gaps.jsonl.lock").exists(),
        "the writer makes no lock file"
    );
}
