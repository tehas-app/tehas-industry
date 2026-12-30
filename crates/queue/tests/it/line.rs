use std::collections::BTreeMap;

use queue::line::{Counts, Holds, Pass, Queue, Record, Shift, Slots};
use queue::{Epic, State, Unnamed, View};

use super::support::item;

fn view() -> View {
    let loose = [
        item(1, State::CanStart),
        item(2, State::NeedsApproval),
        item(3, State::Waits(vec![1])),
        item(4, State::Unnamed(Unnamed::NoMarker)),
        item(5, State::Unreadable),
        item(6, State::Stuck(60)),
        item(7, State::Running),
        item(8, State::Planning),
        item(9, State::Held),
        item(10, State::InReview),
    ]
    .into_iter()
    .map(|i| (i.issue, i))
    .collect();
    let epics = [(
        20,
        Epic {
            epic: 20,
            title: "epic".into(),
            parts: vec![item(21, State::NeedsApproval), item(22, State::CanStart)],
        },
    )]
    .into_iter()
    .collect();
    View {
        epics,
        loose,
        ..View::default()
    }
}

#[test]
fn each_state_is_counted_once_and_an_epic_by_its_parts() {
    assert_eq!(
        queue::line::counts(&view()),
        Counts {
            can_start: 2,
            needs_approval: 2,
            waits: 3,
            stuck: 1,
            running: 2,
            held: 1,
            in_review: 1,
        }
    );
}

#[test]
fn the_oldest_approval_is_the_earliest_created_issue_that_needs_one() {
    let created: BTreeMap<u64, i64> = [(1, 10), (2, 500), (21, 300)].into_iter().collect();
    assert_eq!(
        queue::line::oldest_approval(&view(), &created, 1000),
        Some(700)
    );
    // Issue 1 is older but can start: it does not count.
    assert_eq!(
        queue::line::oldest_approval(&view(), &BTreeMap::new(), 1000),
        None
    );
}

fn record(at: i64) -> Record {
    let created: BTreeMap<u64, i64> = [(2, 0)].into_iter().collect();
    let v = view();
    queue::line::record(Pass {
        factory: "tehas",
        at,
        fresh_for: 600,
        read: Some((
            &v,
            at - 30,
            Slots {
                lanes: 4,
                allowed: Some(3),
                busy: 2,
                busy_unsure: false,
            },
        )),
        created: &created,
        shift: Some(Shift {
            started: at - 1800,
            minutes: 30,
            start_context: Some(52_000),
            peak: 201_000,
            last_end: Some("hours".into()),
        }),
        holds: Some(Holds {
            day: "2026-11-04".into(),
            count: 212,
        }),
    })
}

#[test]
fn a_pass_without_a_queue_read_records_none() {
    let created = BTreeMap::new();
    let r = queue::line::record(Pass {
        factory: "tehas",
        at: 100,
        fresh_for: 600,
        read: None,
        created: &created,
        shift: None,
        holds: None,
    });
    assert_eq!(r.queue, None);
    let table = queue::line::table(&[("tehas".into(), Ok(r))], 100);
    assert!(table.contains("| CanStart | not read |"), "{table}");
    assert!(table.contains("| Shift | none up |"), "{table}");
    assert!(table.contains("| Guard holds | not counted |"), "{table}");
}

#[test]
fn a_record_past_its_fresh_time_is_stale() {
    let r = record(1000);
    assert!(!queue::line::stale(&r, 1600));
    assert!(queue::line::stale(&r, 1601));
    assert_eq!(
        r.queue,
        Some(Queue {
            read_at: 970,
            slots: Slots {
                lanes: 4,
                allowed: Some(3),
                busy: 2,
                busy_unsure: false,
            },
            counts: queue::line::counts(&view()),
            oldest_approval: Some(1000),
        })
    );
}

#[test]
fn the_table_has_a_column_per_factory_and_says_what_is_stale() {
    let columns = vec![
        ("tehas".to_owned(), Ok(record(1000))),
        ("lab".to_owned(), Err("no line record read".to_owned())),
    ];
    let table = queue::line::table(&columns, 1700);
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(lines[0], "| | tehas | lab |");
    assert_eq!(lines[1], "|---|---|---|");
    assert_eq!(
        lines[2],
        "| Recorded | 11 min ago, stale | no record: no line record read |"
    );
    assert!(table.contains("| Slots allowed | 3 of 4 |"), "{table}");
    assert!(table.contains("| Slots busy | 2 |"), "{table}");
    assert!(table.contains("| NeedsApproval | 2 |"), "{table}");
    assert!(
        table.contains("| Oldest NeedsApproval | 16 min |"),
        "{table}"
    );
    assert!(table.contains("| Queue read | 12 min ago |"), "{table}");
    assert!(
        table.contains("| Shift | 30 min, context 52k at start, peak 201k |"),
        "{table}"
    );
    assert!(table.contains("| Last shift ended on | hours |"), "{table}");
    assert!(
        table.contains("| Guard holds | 212 on 2026-11-04 |"),
        "{table}"
    );
    assert_eq!(lines.len(), 2 + 13);
}

/// A record written before tehas 2.0 dropped the millwright's grant carries
/// the feed it was given. It still reads, and the feed is not kept.
#[test]
fn a_record_with_the_feed_of_before_2_0_still_reads() {
    let mut v = serde_json::to_value(record(1000)).unwrap();
    v["feed"] = serde_json::json!({ "on": true, "from": "settings" });
    let r: Record = serde_json::from_value(v).unwrap();
    assert_eq!(r, record(1000));
    assert!(serde_json::to_value(&r).unwrap().get("feed").is_none());
}

#[test]
fn a_record_reads_back_from_its_json() {
    let r = record(1000);
    let text = serde_json::to_string(&r).unwrap();
    assert_eq!(serde_json::from_str::<Record>(&text).unwrap(), r);
}

#[test]
fn a_record_from_before_the_hold_count_reads_with_none() {
    let mut old = serde_json::to_value(record(1000)).unwrap();
    old.as_object_mut().unwrap().remove("holds");
    let r: Record = serde_json::from_value(old).unwrap();
    assert_eq!(r.holds, None);
    // And one with none writes no field, as before the count.
    let none = Record { holds: None, ..r };
    assert!(serde_json::to_value(&none).unwrap().get("holds").is_none());
}

#[test]
fn counts_from_before_held_and_in_review_still_read() {
    // A workshop before 1.0 wrote one count for both as "reserved".
    let old: Counts = serde_json::from_str(
        r#"{"can_start":1,"needs_approval":2,"waits":0,"stuck":0,"running":1,"reserved":3}"#,
    )
    .unwrap();
    assert_eq!((old.held, old.in_review, old.can_start), (0, 0, 1));
}

/// A count of a stale status is said as not sure, by the table too. A sure one, and a record
/// from before the word, are as they were.
#[test]
fn a_count_that_is_not_sure_says_so() {
    let mut r = record(1000);
    let sure = serde_json::to_value(&r).unwrap();
    assert!(sure["queue"]["slots"].get("busy_unsure").is_none());
    assert_eq!(serde_json::from_value::<Record>(sure).unwrap(), r);
    r.queue.as_mut().unwrap().slots.busy_unsure = true;
    let kept = serde_json::to_value(&r).unwrap();
    assert_eq!(kept["queue"]["slots"]["busy_unsure"], true);
    let table = queue::line::table(&[("tehas".into(), Ok(r))], 1000);
    assert!(table.contains("| Slots busy | 2 (not sure) |"), "{table}");
}
