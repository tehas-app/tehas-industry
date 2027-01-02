//! `usage.db`: the totals kept beside the records file, read a piece at a
//! time, each record counted once whatever happens to a call.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeZone, Utc};
use gateway::records::{Record, Tokens};
use gateway::usage::Usage;
use industry_loop::usage::Group;
use industry_loop::{MAX_READ_BYTES, Store, UsageDbReading, answer_at};
use rusqlite::Connection;
use serde_json::json;
use testing::TestDir;

fn dir() -> TestDir {
    TestDir::new("industry-usage-db")
}

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 1, 12, 0, 7).unwrap()
}

fn line_at(time: DateTime<Utc>, model: &str, input: u64) -> String {
    let line = serde_json::to_string(&Record {
        time,
        caller: "acme-web".to_owned(),
        project: None,
        issue: None,
        pool: "main".to_owned(),
        model: Some(model.to_owned()),
        status: 200,
        stream: false,
        tokens: Tokens::Counted(Usage {
            input,
            output: 1,
            cached: None,
        }),
        ended: None,
    })
    .unwrap();
    format!("{line}\n")
}

fn line(input: u64) -> String {
    line_at(now(), "m", input)
}

fn append(path: &Path, text: &str) {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
}

fn today(d: &TestDir) -> Group {
    let mut days = Store::open(&d.join("usage.db"))
        .unwrap()
        .stored(now(), "acme-web")
        .unwrap()
        .days;
    // The row of the factory's own work, which is what nearly every test here
    // counts: a person's rows and the rows that name an issue sit beside it.
    days.retain(|g| g.person == "-" && g.issue.is_none());
    assert!(days.len() <= 1, "{days:?}");
    days.into_iter().next().expect("a row for the day")
}

#[test]
fn a_first_read_counts_every_whole_line_and_a_second_adds_nothing() {
    let d = dir();
    append(
        &d.join("records.jsonl"),
        &format!("{}{}", line(10), line(20)),
    );
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    let read = store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(read.behind_bytes, 0);
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    let day = today(&d);
    assert_eq!((day.requests, day.input, day.output), (2, 30, 2));
}

#[test]
fn only_the_new_bytes_are_read() {
    let d = dir();
    append(&d.join("records.jsonl"), &line(10));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    append(&d.join("records.jsonl"), &line(5));
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(today(&d).input, 15);
}

#[test]
fn a_partial_last_line_waits_for_the_next_call() {
    let d = dir();
    let second = line(20);
    let (head, tail) = second.split_at(second.len() / 2);
    append(&d.join("records.jsonl"), &format!("{}{head}", line(10)));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    let read = store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(read.unreadable, 0, "half a line is not a bad line");
    assert_eq!(
        read.behind_bytes, 0,
        "a line being written is not catching up"
    );
    assert_eq!(today(&d).requests, 1);

    append(&d.join("records.jsonl"), tail);
    let read = store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(read.unreadable, 0);
    let day = today(&d);
    assert_eq!((day.requests, day.input), (2, 30));
}

#[test]
fn a_line_without_ended_falls_in_the_span_of_its_time() {
    let d = dir();
    let earlier = Utc.with_ymd_and_hms(2026, 11, 1, 11, 58, 0).unwrap();
    let ended = Utc.with_ymd_and_hms(2026, 11, 1, 12, 0, 1).unwrap();
    let with = serde_json::to_string(&Record {
        ended: Some(ended),
        ..serde_json::from_str(line_at(earlier, "m", 1).trim()).unwrap()
    })
    .unwrap();
    append(
        &d.join("records.jsonl"),
        &format!("{}{with}\n", line_at(earlier, "m", 1)),
    );
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    let stored = store.stored(now(), "acme-web").unwrap();
    let hours: Vec<(&str, u64)> = stored
        .hours
        .iter()
        .map(|g| (g.at.as_str(), g.requests))
        .collect();
    assert_eq!(hours, [("2026-11-01T11", 1), ("2026-11-01T12", 1)]);
}

#[test]
fn unreadable_lines_are_counted_once_and_the_first_is_kept() {
    let d = dir();
    append(&d.join("records.jsonl"), &format!("not json\n{}", line(1)));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    let read = store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(read.unreadable, 1);
    let first = read.first_error.clone().unwrap();
    assert!(first.starts_with("byte 0:"), "{first}");

    append(&d.join("records.jsonl"), "also not\n");
    let read = store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(read.unreadable, 2);
    assert_eq!(read.first_error, Some(first));
    let read = store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(read.unreadable, 2, "kept, not counted again");
}

// --- One record, one count ----------------------------------------------------

/// The rows go in first: this makes the offset fail after them, as a call
/// that dies halfway does.
const DIE_ON_THE_OFFSET: &str = "
    CREATE TRIGGER die_i BEFORE INSERT ON kv WHEN NEW.key = 'offset'
        BEGIN SELECT RAISE(ABORT, 'died'); END;
    CREATE TRIGGER die_u BEFORE UPDATE ON kv WHEN NEW.key = 'offset'
        BEGIN SELECT RAISE(ABORT, 'died'); END;";

#[test]
fn a_call_that_dies_before_it_commits_counts_nothing() {
    let d = dir();
    append(&d.join("records.jsonl"), &line(10));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    let side = Connection::open(d.join("usage.db")).unwrap();
    side.execute_batch(DIE_ON_THE_OFFSET).unwrap();
    let e = store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap_err();
    assert!(e.contains("died"), "{e}");
    assert!(
        store.stored(now(), "acme-web").unwrap().days.is_empty(),
        "rows rolled back"
    );

    side.execute_batch("DROP TRIGGER die_i; DROP TRIGGER die_u;")
        .unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(today(&d).requests, 1);
}

#[test]
fn two_calls_at_once_count_each_record_once() {
    let d = dir();
    let lines = 2000;
    let text: String = (0..lines).map(|_| line(1)).collect();
    append(&d.join("records.jsonl"), &text);
    let cap = 4096;
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                let mut store = Store::open(&d.join("usage.db")).unwrap();
                while store
                    .catch_up(&d.join("records.jsonl"), cap, now())
                    .unwrap()
                    .behind_bytes
                    > 0
                {}
            });
        }
    });
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    while store
        .catch_up(&d.join("records.jsonl"), cap, now())
        .unwrap()
        .behind_bytes
        > 0
    {}
    assert_eq!(today(&d).requests, lines);
}

#[test]
fn first_calls_on_a_new_database_all_open() {
    for _ in 0..200 {
        let d = dir();
        let start = std::sync::Barrier::new(6);
        std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| {
                    start.wait();
                    Store::open(&d.join("usage.db")).unwrap();
                });
            }
        });
    }
}

/// Each call holds the lock a while, as a large read does, so a call that
/// asks for it while another holds it finds it held nearly always.
const SLOW_ON_THE_OFFSET: &str = "
    CREATE TABLE slow (x INTEGER);
    WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 1500)
        INSERT INTO slow SELECT x FROM n;
    CREATE TRIGGER slow_i AFTER INSERT ON kv WHEN NEW.key = 'offset'
        BEGIN SELECT count(*) FROM slow a, slow b; END;
    CREATE TRIGGER slow_u AFTER UPDATE ON kv WHEN NEW.key = 'offset'
        BEGIN SELECT count(*) FROM slow a, slow b; END;";

/// Issue #1796: a caller that calls again the moment its last call commits
/// left the lock free for only microseconds at a time, and a call waiting
/// for it ran out its wait and failed with "database is locked".
#[test]
fn a_call_takes_its_turn_behind_a_caller_that_calls_again_at_once() {
    let d = dir();
    let records = d.join("records.jsonl");
    append(&records, &line(1));
    let mut first = Store::open(&d.join("usage.db")).unwrap();
    Connection::open(d.join("usage.db"))
        .unwrap()
        .execute_batch(SLOW_ON_THE_OFFSET)
        .unwrap();
    let waited = AtomicBool::new(false);
    let answer = std::thread::scope(|s| {
        let looping = s.spawn(|| {
            let started = Instant::now();
            // Longer than a call waits, so a call that never finds the lock
            // free fails before this stops.
            while !waited.load(Ordering::Relaxed) && started.elapsed() < Duration::from_secs(20) {
                first.catch_up(&records, MAX_READ_BYTES, now()).unwrap();
            }
        });
        // The loop holds the lock before the second call asks for it.
        std::thread::sleep(Duration::from_millis(200));
        // No bound on the time it takes: on a busy host each call is slow.
        // On the store as it was, with SQLite's wait and no turn, the call
        // failed with "locked". Either half of the fix alone lets it pass
        // most of the time, so the two tests below pin one half each.
        let answer = Store::open(&d.join("usage.db"))
            .and_then(|mut store| store.catch_up(&records, MAX_READ_BYTES, now()));
        waited.store(true, Ordering::Relaxed);
        looping.join().unwrap();
        answer
    });
    answer.unwrap();
    assert_eq!(today(&d).requests, 1);
}

/// The wait for a call that holds the lock is a real one, not only a turn
/// between calls.
#[test]
fn a_call_waits_for_a_long_one_to_commit() {
    let d = dir();
    append(&d.join("records.jsonl"), &line(1));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    let mut side = Connection::open(d.join("usage.db")).unwrap();
    let held = std::sync::Barrier::new(2);
    std::thread::scope(|s| {
        s.spawn(|| {
            let tx = side
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .unwrap();
            held.wait();
            std::thread::sleep(Duration::from_millis(500));
            tx.commit().unwrap();
        });
        held.wait();
        let started = Instant::now();
        store
            .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
            .unwrap();
        assert!(started.elapsed() >= Duration::from_millis(400));
    });
    assert_eq!(today(&d).requests, 1);
}

/// A store that calls again at once leaves the lock free for 10 ms after each
/// commit, timed from the commit. The clock starts before the first commit,
/// so twenty calls in a row take at least nineteen turns, however slow the
/// host. Without the turn they take a few milliseconds.
#[test]
fn calls_in_a_row_leave_the_lock_free_between_them() {
    let d = dir();
    let records = d.join("records.jsonl");
    append(&records, &line(1));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    let started = Instant::now();
    for _ in 0..20 {
        store.catch_up(&records, MAX_READ_BYTES, now()).unwrap();
    }
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(190), "took {took:?}");
    assert_eq!(today(&d).requests, 1);
}

/// A call that has waited a while still looks for the lock often enough to
/// find a short gap. The test holds the lock, frees it for 5 ms four times,
/// 100 ms apart, and then for good. SQLite's own wait looks only every 100 ms
/// by then, at 428, 528, 628 and 728 ms, in the middle of the holds, so it
/// would find the lock only once it is free for good.
#[test]
fn a_call_that_has_waited_a_while_finds_a_short_gap() {
    let d = dir();
    let records = d.join("records.jsonl");
    append(&records, &line(1));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    let side = Connection::open(d.join("usage.db")).unwrap();
    // The test's own retake waits for the store's call, if it took a gap.
    side.busy_timeout(Duration::from_secs(15)).unwrap();
    let held = std::sync::Barrier::new(2);
    let done = AtomicBool::new(false);
    let free_for_good = AtomicBool::new(false);
    std::thread::scope(|s| {
        let (held, done, free_for_good) = (&held, &done, &free_for_good);
        s.spawn(move || {
            side.execute_batch("BEGIN IMMEDIATE").unwrap();
            held.wait();
            let started = Instant::now();
            // Times from the start, so the gaps do not drift as sleeps run
            // long.
            let at = |ms: u64| {
                let when = started + Duration::from_millis(ms);
                std::thread::sleep(when.saturating_duration_since(Instant::now()));
            };
            for gap in [375, 475, 575, 675] {
                at(gap);
                side.execute_batch("COMMIT").unwrap();
                // From here and not to a time from the start: a thread that wakes
                // late, where the whole machine stood still, would close the gap at
                // once and leave none to find.
                std::thread::sleep(Duration::from_millis(5));
                side.execute_batch("BEGIN IMMEDIATE").unwrap();
                if done.load(Ordering::SeqCst) {
                    side.execute_batch("COMMIT").unwrap();
                    return;
                }
            }
            at(775);
            free_for_good.store(true, Ordering::SeqCst);
            side.execute_batch("COMMIT").unwrap();
        });
        held.wait();
        store.catch_up(&records, MAX_READ_BYTES, now()).unwrap();
        done.store(true, Ordering::SeqCst);
        assert!(
            !free_for_good.load(Ordering::SeqCst),
            "the call found none of the gaps"
        );
    });
    assert_eq!(today(&d).requests, 1);
}

// --- Catching up --------------------------------------------------------------

#[test]
fn a_file_far_larger_than_one_call_catches_up() {
    let d = dir();
    // Long model names make a big file of few lines, so this tests the real
    // cap without a million parses.
    let model = "m".repeat(1024 * 1024);
    let one = line_at(now(), &model, 1);
    let lines = (2 * MAX_READ_BYTES + MAX_READ_BYTES / 2) / one.len() as u64;
    let mut file = std::fs::File::create(d.join("records.jsonl")).unwrap();
    for _ in 0..lines {
        file.write_all(one.as_bytes()).unwrap();
    }
    drop(file);
    let size = std::fs::metadata(d.join("records.jsonl")).unwrap().len();
    assert!(size > 2 * MAX_READ_BYTES);

    let mut store = Store::open(&d.join("usage.db")).unwrap();
    let mut behind = Vec::new();
    loop {
        let read = store
            .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
            .unwrap();
        behind.push(read.behind_bytes);
        if read.behind_bytes == 0 {
            break;
        }
        assert!(behind.len() < 5, "{behind:?}");
    }
    assert_eq!(behind.len(), 3, "{behind:?}");
    assert!(behind[0] > behind[1], "{behind:?}");
    assert!(behind[0] >= size - MAX_READ_BYTES, "{behind:?}");
    assert_eq!(today(&d).requests, lines);
}

#[test]
fn a_call_commits_what_it_read_before_it_answers() {
    let d = dir();
    let text: String = (0..100).map(|_| line(1)).collect();
    append(&d.join("records.jsonl"), &text);
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    let read = store
        .catch_up(&d.join("records.jsonl"), 1024, now())
        .unwrap();
    assert!(read.behind_bytes > 0);
    let first = today(&d).requests;
    assert!(first > 0 && first < 100, "{first}");
    drop(store);
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), 1024, now())
        .unwrap();
    assert!(
        today(&d).requests > first,
        "the next call starts where it stopped"
    );
}

#[test]
fn a_line_longer_than_a_call_cannot_stop_the_read() {
    let d = dir();
    let cap = 1024;
    append(
        &d.join("records.jsonl"),
        &format!("{}\n{}", "x".repeat(10 * 1024), line(1)),
    );
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    let mut calls = 0;
    let read = loop {
        let read = store
            .catch_up(&d.join("records.jsonl"), cap, now())
            .unwrap();
        if read.behind_bytes == 0 {
            break read;
        }
        calls += 1;
        assert!(calls < 100, "stuck at {} behind", read.behind_bytes);
    };
    assert!(read.unreadable >= 1);
    assert_eq!(today(&d).requests, 1);
}

// --- A replaced file ----------------------------------------------------------

#[test]
fn a_shorter_records_file_adds_nothing_and_is_reported() {
    let d = dir();
    append(
        &d.join("records.jsonl"),
        &format!("{}{}", line(10), line(20)),
    );
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();

    std::fs::write(d.join("records.jsonl"), line(99)).unwrap();
    for _ in 0..2 {
        let read = store
            .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
            .unwrap();
        let e = read.first_error.expect("reported");
        assert!(e.contains("usage.db"), "names what the owner decides: {e}");
        assert_eq!(read.behind_bytes, 0);
    }
    let day = today(&d);
    assert_eq!((day.requests, day.input), (2, 30), "the totals are kept");
    assert!(d.join("usage.db").exists(), "never deleted");
}

#[test]
fn a_shorter_file_that_grows_past_the_offset_stays_replaced() {
    let d = dir();
    let (one, two) = (line(10), line(20));
    append(&d.join("records.jsonl"), &format!("{one}{two}"));
    let read_at_first = (one.len() + two.len()) as u64;
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();

    std::fs::write(d.join("records.jsonl"), line(99)).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    drop(store);

    // The gateway keeps appending to the new file. Each call opens the
    // database anew, as the gate does.
    while std::fs::metadata(d.join("records.jsonl")).unwrap().len() <= read_at_first {
        append(&d.join("records.jsonl"), &line(1000));
    }
    for _ in 0..2 {
        let mut store = Store::open(&d.join("usage.db")).unwrap();
        let read = store
            .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
            .unwrap();
        let e = read.first_error.expect("still reported");
        assert!(e.contains("usage.db"), "{e}");
        assert_eq!((read.unreadable, read.behind_bytes), (0, 0));
    }
    let day = today(&d);
    assert_eq!(
        (day.requests, day.input),
        (2, 30),
        "the files are not mixed"
    );

    for name in ["usage.db", "usage.db-wal", "usage.db-shm"] {
        let _ = std::fs::remove_file(d.path().join(name));
    }
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    let read = store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(read.first_error, None, "the owner decided");
    assert!(today(&d).input >= 99 + 1000, "rebuilt from the new file");
}

#[test]
fn a_shorter_file_is_reported_over_an_earlier_unreadable_line() {
    let d = dir();
    append(&d.join("records.jsonl"), &format!("not json\n{}", line(10)));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    std::fs::write(d.join("records.jsonl"), "").unwrap();
    let read = store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(read.unreadable, 1);
    assert!(read.first_error.unwrap().contains("usage.db"));
}

#[test]
fn a_records_file_that_went_away_is_a_shorter_one() {
    let d = dir();
    append(&d.join("records.jsonl"), &line(10));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    std::fs::remove_file(d.join("records.jsonl")).unwrap();
    let read = store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert!(read.first_error.unwrap().contains("usage.db"));
    assert_eq!(today(&d).requests, 1);
}

#[test]
fn deleting_the_database_rebuilds_from_the_file_there_is() {
    let d = dir();
    append(
        &d.join("records.jsonl"),
        &format!("{}{}", line(10), line(20)),
    );
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    drop(store);
    std::fs::write(d.join("records.jsonl"), line(7)).unwrap();
    for name in ["usage.db", "usage.db-wal", "usage.db-shm"] {
        let _ = std::fs::remove_file(d.path().join(name));
    }
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    let read = store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(read.first_error, None);
    assert_eq!(today(&d).input, 7);
}

#[test]
fn a_call_that_fails_leaves_the_database_where_it_is() {
    let d = dir();
    std::fs::write(
        d.join("usage.db"),
        "this is not a database, and it is the owner's",
    )
    .unwrap();
    assert!(Store::open(&d.join("usage.db")).is_err());
    assert_eq!(
        std::fs::read_to_string(d.join("usage.db")).unwrap(),
        "this is not a database, and it is the owner's"
    );
}

// --- What is kept -------------------------------------------------------------

#[test]
fn minutes_last_a_day_hours_400_days_and_days_for_ever() {
    let d = dir();
    let long_ago = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
    let last_year = now() - chrono::TimeDelta::days(399);
    let two_days = now() - chrono::TimeDelta::days(2);
    let an_hour = now() - chrono::TimeDelta::hours(1);
    let text: String = [long_ago, last_year, two_days, an_hour]
        .map(|t| line_at(t, "m", 1))
        .concat();
    append(&d.join("records.jsonl"), &text);
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    drop(store);

    let side = Connection::open(d.join("usage.db")).unwrap();
    let count = |span: &str| -> i64 {
        side.query_row("SELECT COUNT(*) FROM totals WHERE span = ?1", [span], |r| {
            r.get(0)
        })
        .unwrap()
    };
    assert_eq!(count("minute"), 1, "only the last day's");
    assert_eq!(count("hour"), 3, "not the one of 2024");
    assert_eq!(count("day"), 4, "every one");

    let later = now() + chrono::TimeDelta::days(2);
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, later)
        .unwrap();
    assert_eq!(count("minute"), 0, "a call with nothing new still prunes");
}

#[test]
fn a_totals_row_reads_past_the_range_of_the_database_as_the_largest_count() {
    let d = dir();
    let text = format!("{}{}", line(u64::MAX), line(u64::MAX));
    append(&d.join("records.jsonl"), &text);
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    append(&d.join("records.jsonl"), &line(i64::MAX as u64));
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(today(&d).input, i64::MAX as u64);
}

#[test]
fn a_count_below_zero_refuses_its_row_by_name() {
    let d = dir();
    append(&d.join("records.jsonl"), &line(5));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    Connection::open(d.join("usage.db"))
        .unwrap()
        .execute("UPDATE totals SET input = -1 WHERE span = 'day'", [])
        .unwrap();
    let err = store.stored(now(), "acme-web").unwrap_err();
    assert!(
        err.contains("input -1 of acme-web main m 2026-11-01 is below zero"),
        "{err}"
    );
    let err = store.spent_since("2026-11-01").unwrap_err();
    assert!(
        err.contains("input -1 of acme-web main 2026-11-01"),
        "{err}"
    );
}

// --- The schema ---------------------------------------------------------------

#[test]
fn the_database_has_the_designs_tables_wal_and_a_version() {
    let d = dir();
    Store::open(&d.join("usage.db")).unwrap();
    let side = Connection::open(d.join("usage.db")).unwrap();
    let version: i64 = side
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 4);
    let mode: String = side
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    side.execute(
        "INSERT INTO totals (span, at, factory, person, issue, pool, model, requests, unknown, input, output, cached, timed, rate_sum)
         VALUES ('day', '2026-11-01', 'f', 'alice', '-', 'p', 'm', 1, 0, 0, 0, 0, 0, 0)",
        [],
    )
    .unwrap();
    side.execute("INSERT INTO kv (key, value) VALUES ('k', 'v')", [])
        .unwrap();
}

#[test]
fn a_database_from_a_later_version_does_not_open() {
    let d = dir();
    Store::open(&d.join("usage.db")).unwrap();
    Connection::open(d.join("usage.db"))
        .unwrap()
        .pragma_update(None, "user_version", 5)
        .unwrap();
    let e = Store::open(&d.join("usage.db")).err().expect("refused");
    assert!(e.contains("version"), "{e}");
}

#[test]
fn a_database_of_version_1_moves_up_and_keeps_every_total() {
    let d = dir();
    {
        let old = Connection::open(d.join("usage.db")).unwrap();
        old.execute_batch(
            "CREATE TABLE totals (
               span TEXT NOT NULL, at TEXT NOT NULL, factory TEXT NOT NULL,
               pool TEXT NOT NULL, model TEXT NOT NULL,
               requests INTEGER NOT NULL, unknown INTEGER NOT NULL,
               input INTEGER NOT NULL, output INTEGER NOT NULL, cached INTEGER NOT NULL,
               PRIMARY KEY (span, at, factory, pool, model));
             CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO totals VALUES ('day', '2026-11-01', 'acme-web', 'main', 'm', 3, 1, 40, 5, 2);
             INSERT INTO kv VALUES ('offset', '0');
             PRAGMA user_version = 1;",
        )
        .unwrap();
    }
    let day = today(&d);
    assert_eq!(
        (
            day.factory.as_str(),
            day.person.as_str(),
            day.requests,
            day.unknown,
            day.input,
            day.output,
            day.cached
        ),
        ("acme-web", "-", 3, 1, 40, 5, 2)
    );
    let version: i64 = Connection::open(d.join("usage.db"))
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 4);
    // Reading on adds to the same row.
    append(&d.join("records.jsonl"), &line(10));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(today(&d).input, 50);
}

#[test]
fn a_database_of_version_2_keeps_every_total_and_has_no_speed_before() {
    let d = dir();
    {
        let old = Connection::open(d.join("usage.db")).unwrap();
        old.execute_batch(
            "CREATE TABLE totals (
               span TEXT NOT NULL, at TEXT NOT NULL, factory TEXT NOT NULL,
               person TEXT NOT NULL DEFAULT '-', pool TEXT NOT NULL, model TEXT NOT NULL,
               requests INTEGER NOT NULL, unknown INTEGER NOT NULL,
               input INTEGER NOT NULL, output INTEGER NOT NULL, cached INTEGER NOT NULL,
               PRIMARY KEY (span, at, factory, person, pool, model));
             CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO totals VALUES ('day', '2026-11-01', 'acme-web', '-', 'main', 'm', 3, 1, 40, 5, 2);
             INSERT INTO kv VALUES ('offset', '0');
             PRAGMA user_version = 2;",
        )
        .unwrap();
    }
    let day = today(&d);
    assert_eq!(
        (day.requests, day.input, day.cached, day.timed, day.rate_sum),
        (3, 40, 2, 0, 0)
    );
    append(&d.join("records.jsonl"), &streamed(now(), 100, 2_000));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    let day = today(&d);
    assert_eq!((day.requests, day.timed, day.rate_sum), (4, 1, 50_000));
}

/// A streamed answer of `output` tokens whose headers came `ms` before it
/// ended at `ended`.
fn streamed(ended: DateTime<Utc>, output: u64, ms: i64) -> String {
    let line = serde_json::to_string(&Record {
        time: ended - chrono::TimeDelta::milliseconds(ms),
        caller: "acme-web".to_owned(),
        project: None,
        issue: None,
        pool: "main".to_owned(),
        model: Some("m".to_owned()),
        status: 200,
        stream: true,
        tokens: Tokens::Counted(Usage {
            input: 10,
            output,
            cached: Some(4),
        }),
        ended: Some(ended),
    })
    .unwrap();
    format!("{line}\n")
}

#[test]
fn each_streamed_request_adds_its_own_speed() {
    let d = dir();
    // 100 tokens in 2 s and 300 in 1 s: a mean of 175 per second, where the
    // tokens over the time would say 133.
    append(&d.join("records.jsonl"), &streamed(now(), 100, 2_000));
    append(&d.join("records.jsonl"), &streamed(now(), 300, 1_000));
    // A whole answer has no speed.
    append(&d.join("records.jsonl"), &line(10));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    let day = today(&d);
    assert_eq!((day.requests, day.timed, day.rate_sum), (3, 2, 350_000));
}

#[test]
fn a_persons_record_is_kept_under_the_project_and_apart() {
    let d = dir();
    let theirs = line(7).replace(
        "\"caller\":\"acme-web\"",
        "\"caller\":\"alice\",\"project\":\"acme-web\"",
    );
    append(&d.join("records.jsonl"), &format!("{}{theirs}", line(10)));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    let days = store.stored(now(), "acme-web").unwrap().days;
    let rows: Vec<(&str, &str, u64)> = days
        .iter()
        .map(|g| (g.factory.as_str(), g.person.as_str(), g.input))
        .collect();
    assert_eq!(rows, [("acme-web", "-", 10), ("acme-web", "alice", 7)]);
}

#[test]
fn a_database_of_something_else_does_not_open() {
    let d = dir();
    Connection::open(d.join("usage.db"))
        .unwrap()
        .execute_batch("CREATE TABLE totals (x)")
        .unwrap();
    assert!(Store::open(&d.join("usage.db")).is_err());
}

#[test]
fn a_broken_offset_fails_rather_than_counting_again() {
    let d = dir();
    append(&d.join("records.jsonl"), &line(1));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    Connection::open(d.join("usage.db"))
        .unwrap()
        .execute("UPDATE kv SET value = 'lots' WHERE key = 'offset'", [])
        .unwrap();
    assert!(
        store
            .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
            .is_err()
    );
    assert_eq!(today(&d).requests, 1);
}

#[test]
fn a_database_of_version_3_keeps_every_total_and_has_no_issue_before() {
    let d = dir();
    {
        let old = Connection::open(d.join("usage.db")).unwrap();
        old.execute_batch(
            "CREATE TABLE totals (
               span TEXT NOT NULL, at TEXT NOT NULL, factory TEXT NOT NULL,
               person TEXT NOT NULL DEFAULT '-', pool TEXT NOT NULL, model TEXT NOT NULL,
               requests INTEGER NOT NULL, unknown INTEGER NOT NULL,
               input INTEGER NOT NULL, output INTEGER NOT NULL, cached INTEGER NOT NULL,
               timed INTEGER NOT NULL DEFAULT 0, rate_sum INTEGER NOT NULL DEFAULT 0,
               PRIMARY KEY (span, at, factory, person, pool, model));
             CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO totals VALUES ('day', '2026-11-01', 'acme-web', '-', 'main', 'm', 3, 1, 40, 5, 2, 1, 50000);
             INSERT INTO totals VALUES ('day', '2026-11-01', 'acme-web', 'alice', 'main', 'm', 2, 0, 7, 1, 0, 0, 0);
             INSERT INTO kv VALUES ('offset', '0');
             PRAGMA user_version = 2;",
        )
        .unwrap();
        // A database of version 3: the column is there, the primary key does
        // not take it, and the version says so.
        old.execute_batch("ALTER TABLE totals ADD COLUMN issue INTEGER; PRAGMA user_version = 3;")
            .unwrap();
        let schema: String = old
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = 'totals'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(schema.contains("issue INTEGER"), "{schema}");
        assert!(
            !schema.contains("issue, pool"),
            "the key of version 3, which the migration is there to change: {schema}"
        );
    }
    let day = today(&d);
    assert_eq!(
        (
            day.factory.as_str(),
            day.person.as_str(),
            day.issue,
            day.requests,
            day.unknown,
            day.input,
            day.output,
            day.cached,
            day.timed,
            day.rate_sum,
        ),
        ("acme-web", "-", None, 3, 1, 40, 5, 2, 1, 50_000),
        "every total of the row kept, and no issue known for it"
    );
    let version: i64 = Connection::open(d.join("usage.db"))
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 4);
    // Reading on adds to the row that is there, and makes a row of its own
    // for the issue the new record names.
    append(&d.join("records.jsonl"), &line(10));
    append(&d.join("records.jsonl"), &issue_line(now(), 378, 100, 20));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(today(&d).input, 50, "the row of no issue");
    let rows = issue_rows(&store, "acme-web");
    assert_eq!(rows.len(), 1, "the new record's row");
    assert_eq!(
        (rows[0].issue, rows[0].input, rows[0].output),
        (Some(378), 100, 20)
    );
}

/// Version 3 as 0.8.x made it, with no `issue` column at all: the shape of
/// a host that had token use before 0.9.0. Its move to 4 failed with "no
/// such column: issue" until the copy asked what the table holds.
#[test]
fn a_database_of_version_3_as_released_keeps_every_total() {
    let d = dir();
    {
        let old = Connection::open(d.join("usage.db")).unwrap();
        old.execute_batch(
            "CREATE TABLE totals (
               span TEXT NOT NULL, at TEXT NOT NULL, factory TEXT NOT NULL,
               person TEXT NOT NULL DEFAULT '-', pool TEXT NOT NULL, model TEXT NOT NULL,
               requests INTEGER NOT NULL, unknown INTEGER NOT NULL,
               input INTEGER NOT NULL, output INTEGER NOT NULL, cached INTEGER NOT NULL,
               timed INTEGER NOT NULL DEFAULT 0, rate_sum INTEGER NOT NULL DEFAULT 0,
               PRIMARY KEY (span, at, factory, person, pool, model));
             CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO totals VALUES ('day', '2026-11-01', 'acme-web', '-', 'main', 'm', 3, 1, 40, 5, 2, 1, 50000);
             INSERT INTO kv VALUES ('offset', '0');
             PRAGMA user_version = 3;",
        )
        .unwrap();
    }
    let day = today(&d);
    assert_eq!(
        (
            day.issue,
            day.requests,
            day.input,
            day.cached,
            day.timed,
            day.rate_sum
        ),
        (None, 3, 40, 2, 1, 50_000)
    );
    let version: i64 = Connection::open(d.join("usage.db"))
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 4);
    append(&d.join("records.jsonl"), &line(10));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(today(&d).input, 50);
}

// --- The rows of an issue -----------------------------------------------------

/// A factory's own counted record of `input` and `output` tokens on issue
/// `issue`, at `time`.
fn issue_line(time: DateTime<Utc>, issue: u64, input: u64, output: u64) -> String {
    let line = serde_json::to_string(&Record {
        time,
        caller: "acme-web".to_owned(),
        project: None,
        issue: Some(issue),
        pool: "main".to_owned(),
        model: Some("m".to_owned()),
        status: 200,
        stream: false,
        tokens: Tokens::Counted(Usage {
            input,
            output,
            cached: None,
        }),
        ended: None,
    })
    .unwrap();
    format!("{line}\n")
}

/// The day rows of `factory` that name an issue, as the answer reads them
/// before `by_issue` adds them up.
fn issue_rows(store: &Store, factory: &str) -> Vec<Group> {
    let days = store.stored(now(), factory).unwrap().days;
    days.into_iter().filter(|g| g.issue.is_some()).collect()
}

#[test]
fn a_records_issue_makes_its_own_row_and_two_of_them_add_up() {
    let d = dir();
    append(&d.join("records.jsonl"), &line(10));
    append(&d.join("records.jsonl"), &issue_line(now(), 378, 100, 20));
    append(&d.join("records.jsonl"), &issue_line(now(), 378, 1, 2));
    append(&d.join("records.jsonl"), &issue_line(now(), 101, 5, 6));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    // The row of no issue keeps the factory's rows that name none, and is not
    // the sum of the issues: a record that names none belongs to no ticket.
    assert_eq!((today(&d).input, today(&d).issue), (10, None));
    let rows = issue_rows(&store, "acme-web");
    let got: Vec<(u64, u64, u64)> = rows
        .iter()
        .map(|g| (g.issue.unwrap(), g.input, g.output))
        .collect();
    assert_eq!(got, [(101, 5, 6), (378, 101, 22)]);
}

#[test]
fn a_persons_record_never_becomes_a_row_of_an_issue() {
    let d = dir();
    // A person's key with a header: the gateway keeps no issue for one, and
    // `rows_of` drops one that arrives in the file anyway, so the row is
    // the person's and of no issue.
    let theirs = issue_line(now(), 378, 7, 1).replace(
        "\"caller\":\"acme-web\"",
        "\"caller\":\"alice\",\"project\":\"acme-web\"",
    );
    append(&d.join("records.jsonl"), &theirs);
    append(&d.join("records.jsonl"), &issue_line(now(), 378, 10, 2));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    let rows = issue_rows(&store, "acme-web");
    assert_eq!(
        rows.iter()
            .map(|g| (g.person.as_str(), g.issue.unwrap(), g.input))
            .collect::<Vec<_>>(),
        [("-", 378, 10)],
        "the person's tokens count toward their project and no ticket"
    );
    let days = store.stored(now(), "acme-web").unwrap().days;
    assert_eq!(
        days.iter()
            .map(|g| (g.person.as_str(), g.issue, g.input))
            .collect::<Vec<_>>(),
        [("-", Some(378), 10), ("alice", None, 7)],
    );
}

#[test]
fn the_issue_rows_of_one_factory_name_no_other() {
    let d = dir();
    // The records of a mesh hold every caller that used the gateway, so the
    // other factory's issue rows are there to be read. A query that takes no
    // factory would answer with both, which is what `by_issue` must never do.
    let other =
        issue_line(now(), 7, 40, 5).replace("\"caller\":\"acme-web\"", "\"caller\":\"acme-api\"");
    append(&d.join("records.jsonl"), &other);
    append(&d.join("records.jsonl"), &issue_line(now(), 9, 3, 4));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    let rows = issue_rows(&store, "acme-web");
    assert_eq!(
        rows.iter()
            .map(|g| (g.factory.as_str(), g.issue.unwrap(), g.input))
            .collect::<Vec<_>>(),
        [("acme-web", 9, 3)],
        "no row of the factory that was not asked for"
    );
    let rows = issue_rows(&store, "acme-api");
    assert_eq!(
        rows.iter()
            .map(|g| (g.factory.as_str(), g.issue.unwrap(), g.input))
            .collect::<Vec<_>>(),
        [("acme-api", 7, 40)],
        "and the other name gets its own rows"
    );
}

// --- The whole call -----------------------------------------------------------

#[test]
fn an_answer_of_a_state_directory_with_no_records_file_is_empty() {
    let d = dir();
    let a = answer_at(&d.join("records.jsonl"), now(), "acme-web").unwrap();
    assert_eq!(
        (a.behind_bytes, a.hours.len(), a.days.len(), a.unreadable),
        (0, 0, 0, 0)
    );
    assert_eq!(a.in_flight, None);
    assert_eq!(a.first_error, None);
}

#[test]
fn an_answer_reads_the_live_file_beside_the_records() {
    let d = dir();
    append(&d.join("records.jsonl"), &line(10));
    std::fs::write(
        d.path().join("live.json"),
        r#"{"at":"2026-11-01T12:00:05Z","in_flight":[{"caller":"acme-web","pool":"main","model":"m","requests":3}]}"#,
    )
    .unwrap();
    let a = answer_at(&d.join("records.jsonl"), now(), "acme-web").unwrap();
    assert_eq!(a.live_at.as_deref(), Some("2026-11-01T12:00:05Z"));
    assert_eq!(a.in_flight.unwrap()[0].requests, 3);
    assert_eq!(a.last_5m[0].input, 10);
    assert_eq!(a.hours[0].at, "2026-11-01T12");
    assert_eq!(a.days[0].at, "2026-11-01");
}

#[test]
fn an_answer_names_no_factory_the_caller_did_not_ask_about() {
    let d = dir();
    // The records of a mesh hold every caller that used the gateway, so the
    // other factory's rows are there to be printed. None of them is.
    let other = line(10).replace("\"caller\":\"acme-web\"", "\"caller\":\"acme-api\"");
    let of_other =
        issue_line(now(), 7, 40, 5).replace("\"caller\":\"acme-web\"", "\"caller\":\"acme-api\"");
    append(&d.join("records.jsonl"), &format!("{}{}", other, of_other));
    append(&d.join("records.jsonl"), &line(10));
    append(&d.join("records.jsonl"), &issue_line(now(), 9, 3, 4));
    std::fs::write(
        d.path().join("live.json"),
        r#"{"at":"2026-11-01T12:00:05Z","in_flight":[{"caller":"acme-api","pool":"main","model":"m","requests":3},{"caller":"acme-web","pool":"main","model":"m","requests":1}]}"#,
    )
    .unwrap();
    let a = answer_at(&d.join("records.jsonl"), now(), "acme-web").unwrap();
    // The rows the answer is made of are the factory's, which is the setting
    // the request is about. What is in flight comes from the gateway's own
    // live file, which names the whole mesh, so it is not narrowed here: the
    // caller reads it of its own factories.
    let without_flight = {
        let mut v = serde_json::to_value(&a).unwrap();
        v.as_object_mut().unwrap().remove("in_flight");
        serde_json::to_string(&v).unwrap()
    };
    assert!(
        !without_flight.contains("acme-api"),
        "the other factory is nowhere in the totals: {without_flight}"
    );
    assert_eq!(a.last_5m.len(), 1, "one factory's flow");
    assert_eq!(
        a.days.len(),
        2,
        "its rows, the issue's and the factory's own"
    );
    assert!(
        a.days.iter().all(|g| g.factory == "acme-web"),
        "its day rows"
    );
    assert_eq!(
        serde_json::to_value(&a.by_issue).unwrap(),
        json!({"acme-web": {"9": {"input": 3, "output": 4}}}),
        "and its tokens by issue are its own, not the other factory's 7"
    );
}

#[test]
fn a_request_with_unknown_usage_stays_apart_through_the_whole_call() {
    let d = dir();
    let unknown = serde_json::to_string(&Record {
        tokens: Tokens::Unknown { reason: None },
        ..serde_json::from_str(line(0).trim()).unwrap()
    })
    .unwrap();
    append(
        &d.join("records.jsonl"),
        &format!("{unknown}\n{}", line(10)),
    );
    // The second call adds to rows that are already there.
    for (requests, unknowns) in [(2, 1), (3, 2)] {
        let a = answer_at(&d.join("records.jsonl"), now(), "acme-web").unwrap();
        let flow = &a.last_5m[0];
        let want = (requests, unknowns, 10);
        assert_eq!((flow.requests, flow.unknown, flow.input), want);
        for g in [&a.hours[0], &a.days[0]] {
            assert_eq!((g.requests, g.unknown, g.input), want, "{}", g.at);
        }
        append(&d.join("records.jsonl"), &format!("{unknown}\n"));
    }
}

#[test]
fn a_missing_state_directory_is_a_failure() {
    let d = dir();
    let e = answer_at(&d.path().join("gone/records.jsonl"), now(), "acme-web").unwrap_err();
    assert!(e.contains("gone"), "{e}");
    assert!(
        !d.path().join("gone").exists(),
        "nothing is made in its place"
    );
}

#[test]
fn a_records_path_that_is_a_directory_is_a_failure() {
    let d = dir();
    std::fs::create_dir(d.join("records.jsonl")).unwrap();
    assert!(answer_at(&d.join("records.jsonl"), now(), "acme-web").is_err());
}

/// A line of its own time, as each of the gateway's is: `input` sets it
/// apart, so no two files start alike.
fn unique(input: u64) -> String {
    line_at(
        now() - chrono::TimeDelta::milliseconds(input as i64),
        "m",
        input,
    )
}

fn catch_up(d: &TestDir) -> UsageDbReading {
    Store::open(&d.join("usage.db"))
        .unwrap()
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap()
}

/// The gateway's rotation: the file is renamed, and a new one started.
fn rotate(d: &TestDir, name: &str) {
    std::fs::rename(d.join("records.jsonl"), d.path().join(name)).unwrap();
    append(&d.join("records.jsonl"), "");
}

#[test]
fn a_rotated_file_is_read_to_its_end_and_then_the_new_one() {
    let d = dir();
    append(&d.join("records.jsonl"), &unique(1));
    catch_up(&d);
    // More is written, then the file is rotated before the gate reads it.
    append(&d.join("records.jsonl"), &unique(10));
    rotate(&d, "records-20261101T115900.000Z.jsonl");
    append(&d.join("records.jsonl"), &unique(100));

    let r = catch_up(&d);
    assert_eq!(today(&d).input, 11, "the rest of the rotated file");
    assert_eq!(
        r.behind_bytes,
        unique(100).len() as u64,
        "the new file is behind"
    );
    let r = catch_up(&d);
    assert_eq!(today(&d).input, 111);
    assert_eq!(r.behind_bytes, 0);
    assert_eq!(r.first_error, None);
    // And nothing twice.
    catch_up(&d);
    assert_eq!(today(&d).input, 111);
}

#[test]
fn two_rotations_between_reads_skip_no_file() {
    let d = dir();
    append(&d.join("records.jsonl"), &unique(1));
    catch_up(&d);
    append(&d.join("records.jsonl"), &unique(10));
    rotate(&d, "records-20261101T115800.000Z.jsonl");
    append(&d.join("records.jsonl"), &unique(100));
    rotate(&d, "records-20261101T115900.000Z.jsonl");
    append(&d.join("records.jsonl"), &unique(1000));
    for _ in 0..3 {
        catch_up(&d);
    }
    assert_eq!(today(&d).input, 1111);
}

#[test]
fn a_rotated_file_gone_before_it_was_read_is_a_replacement() {
    let d = dir();
    append(&d.join("records.jsonl"), &unique(1));
    catch_up(&d);
    append(&d.join("records.jsonl"), &unique(10));
    rotate(&d, "records-20261101T115900.000Z.jsonl");
    std::fs::remove_file(d.path().join("records-20261101T115900.000Z.jsonl")).unwrap();
    append(&d.join("records.jsonl"), &unique(100));
    let r = catch_up(&d);
    assert!(
        r.first_error.as_deref().unwrap().contains("is gone"),
        "{r:?}"
    );
    assert_eq!(today(&d).input, 1, "nothing is added");
}

#[test]
fn a_new_file_larger_than_the_offset_is_a_replacement_too() {
    let d = dir();
    append(&d.join("records.jsonl"), &unique(1));
    catch_up(&d);
    // A new file, not a rotation: nothing beside it has the old inode.
    std::fs::remove_file(d.join("records.jsonl")).unwrap();
    append(&d.join("records.jsonl"), &unique(10));
    append(&d.join("records.jsonl"), &unique(100));
    let r = catch_up(&d);
    assert!(r.first_error.is_some(), "{r:?}");
    assert_eq!(today(&d).input, 1);
}

#[test]
fn a_database_from_before_rotation_takes_the_file_it_finds() {
    let d = dir();
    append(&d.join("records.jsonl"), &unique(1));
    catch_up(&d);
    Connection::open(d.join("usage.db"))
        .unwrap()
        .execute("DELETE FROM kv WHERE key = 'head'", [])
        .unwrap();
    append(&d.join("records.jsonl"), &unique(10));
    let r = catch_up(&d);
    assert_eq!(r.first_error, None);
    assert_eq!(today(&d).input, 11);
}

#[test]
fn a_line_cut_off_at_rotation_is_counted_as_unreadable() {
    let d = dir();
    append(&d.join("records.jsonl"), &unique(1));
    catch_up(&d);
    append(&d.join("records.jsonl"), "{\"time\":");
    rotate(&d, "records-20261101T115900.000Z.jsonl");
    append(&d.join("records.jsonl"), &unique(10));
    catch_up(&d);
    let r = catch_up(&d);
    assert_eq!(r.unreadable, 1, "{r:?}");
    assert!(r.first_error.unwrap().contains("rotated"));
    assert_eq!(today(&d).input, 11);
}

// --- What industry 1.0.0 left on disk ----------------------------------------

/// A database made from `sql`, a dump of what industry v1.0.0 left on disk,
/// made by running that code in a checkout of the tag.
fn left_by_1_0_0(sql: &str) -> TestDir {
    let d = dir();
    Connection::open(d.join("usage.db"))
        .unwrap()
        .execute_batch(sql)
        .unwrap();
    d
}

/// Industry 2.0 updates from 1.0.x. A file v1.0.0 made opens as it is,
/// keeps its totals and its place, and reads on.
#[test]
fn a_database_as_1_0_0_made_it_opens_and_reads_on() {
    let d = left_by_1_0_0(include_str!("../fixtures/usage-1.0.0-new.sql"));
    assert_eq!(today(&d).input, 10);
    // The record v1.0.0 read, which its offset is past, and one more.
    append(&d.join("records.jsonl"), &line(10));
    append(&d.join("records.jsonl"), &streamed(now(), 100, 2_000));
    let r = catch_up(&d);
    assert_eq!((r.first_error, r.unreadable), (None, 0));
    let day = today(&d);
    assert_eq!(
        (day.requests, day.input, day.timed, day.rate_sum),
        (2, 20, 1, 50_000),
        "the first record is not counted again"
    );
}

/// And one an older release made, which v1.0.0 moved up when it opened it:
/// the totals it carried are there, and a new record adds to them.
#[test]
fn a_database_1_0_0_moved_up_opens_and_keeps_every_total() {
    let d = left_by_1_0_0(include_str!("../fixtures/usage-1.0.0-grown.sql"));
    let day = today(&d);
    assert_eq!(
        (
            day.factory.as_str(),
            day.person.as_str(),
            day.issue,
            day.requests,
            day.unknown,
            day.input,
            day.output,
            day.cached
        ),
        ("acme-web", "-", None, 3, 1, 40, 5, 2)
    );
    append(&d.join("records.jsonl"), &line(10));
    append(&d.join("records.jsonl"), &issue_line(now(), 378, 100, 20));
    let mut store = Store::open(&d.join("usage.db")).unwrap();
    store
        .catch_up(&d.join("records.jsonl"), MAX_READ_BYTES, now())
        .unwrap();
    assert_eq!(today(&d).input, 50, "the row of no issue");
    let rows = issue_rows(&store, "acme-web");
    assert_eq!(
        rows.iter()
            .map(|g| (g.issue, g.input, g.output))
            .collect::<Vec<_>>(),
        [(Some(378), 100, 20)]
    );
}
