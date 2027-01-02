//! What is in flight: the count, and the file the gate reads it from.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{TimeZone, Utc};
use gateway::live::{self, InFlight, Row, SECONDS, Seconds, SecondsRow};
use gateway::records::Health;
use serde_json::Value;
use testing::TestDir;
use tokio::time::timeout;

fn row(caller: &str, pool: &str, model: &str, requests: u64) -> Row {
    Row {
        caller: caller.into(),
        project: None,
        pool: pool.into(),
        model: model.into(),
        requests,
    }
}

#[test]
fn nothing_open_is_no_rows() {
    assert_eq!(InFlight::default().rows(), vec![]);
}

#[test]
fn a_request_counts_until_it_is_let_go() {
    let live = InFlight::default();
    let a = live.open("acme-web", None, "main", Some("m"));
    let b = live.open("acme-web", None, "main", Some("m"));
    assert_eq!(live.rows(), vec![row("acme-web", "main", "m", 2)]);
    drop(a);
    assert_eq!(live.rows(), vec![row("acme-web", "main", "m", 1)]);
    drop(b);
    assert_eq!(live.rows(), vec![]);
}

#[test]
fn caller_pool_and_model_are_counted_apart() {
    let live = InFlight::default();
    let _open = [
        live.open("b", None, "main", Some("m")),
        live.open("a", None, "main", Some("n")),
        live.open("a", None, "main", Some("m")),
        live.open("a", None, "other", Some("m")),
    ];
    assert_eq!(
        live.rows(),
        vec![
            row("a", "main", "m", 1),
            row("a", "main", "n", 1),
            row("a", "other", "m", 1),
            row("b", "main", "m", 1),
        ]
    );
}

#[test]
fn a_request_with_no_model_counts_under_the_mark_the_totals_use() {
    let live = InFlight::default();
    let _open = live.open("a", None, "main", None);
    assert_eq!(live.rows(), vec![row("a", "main", "-", 1)]);
}

#[test]
fn a_model_a_caller_made_up_leaves_nothing_behind() {
    let live = InFlight::default();
    drop(live.open("a", None, "main", Some("made-up")));
    let _open = live.open("a", None, "main", Some("m"));
    assert_eq!(live.rows(), vec![row("a", "main", "m", 1)]);
}

#[test]
fn a_persons_project_is_kept_apart_and_written() {
    let live = InFlight::default();
    let _open = [
        live.open("alice", Some("acme-web"), "main", Some("m")),
        live.open("acme-web", None, "main", Some("m")),
    ];
    let rows = live.rows();
    assert_eq!(rows.len(), 2);
    let text = live::render(
        Utc.with_ymd_and_hms(2026, 11, 2, 12, 0, 0).unwrap(),
        &rows,
        &no_seconds(),
        &Health::default(),
    );
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["in_flight"][0]["caller"], "acme-web");
    assert!(v["in_flight"][0].get("project").is_none(), "{text}");
    assert_eq!(v["in_flight"][1]["caller"], "alice");
    assert_eq!(v["in_flight"][1]["project"], "acme-web");
}

// --- The last seconds ----------------------------------------------------------

fn no_seconds() -> Seconds {
    Seconds {
        end: "2026-11-01T12:00:04Z".into(),
        rows: vec![],
    }
}

fn at(s: i64, ms: u32) -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 3, 12, 0, 0).unwrap()
        + chrono::TimeDelta::seconds(s)
        + chrono::TimeDelta::milliseconds(i64::from(ms))
}

/// The last `n` seconds of the only row, oldest first.
fn last(s: &Seconds, n: usize) -> Vec<u64> {
    assert_eq!(s.rows.len(), 1, "{s:?}");
    s.rows[0].tokens[SECONDS - n..].to_vec()
}

#[test]
fn an_answer_is_spread_over_its_seconds_and_adds_up() {
    let live = InFlight::default();
    // Four seconds from 10.5 to 14.5: half, whole, whole, whole, half.
    live.open("a", None, "main", Some("m"))
        .spent(at(10, 500), at(14, 500), 800);
    let s = live.seconds(at(20, 0));
    assert_eq!(s.end, "2026-11-03T12:00:19Z");
    assert_eq!(s.rows[0].tokens.len(), SECONDS);
    assert_eq!(last(&s, 10), vec![100, 200, 200, 200, 100, 0, 0, 0, 0, 0]);
}

#[test]
fn the_rounding_goes_to_the_last_second() {
    let live = InFlight::default();
    live.open("a", None, "main", Some("m"))
        .spent(at(10, 0), at(13, 0), 10);
    let s = live.seconds(at(14, 0));
    assert_eq!(last(&s, 4), vec![3, 3, 3, 1]);
    assert_eq!(s.rows[0].tokens.iter().sum::<u64>(), 10);
}

#[test]
fn an_answer_with_no_length_lands_in_its_end_second() {
    let live = InFlight::default();
    live.open("a", None, "main", Some("m"))
        .spent(at(10, 300), at(10, 300), 50);
    assert_eq!(last(&live.seconds(at(12, 0)), 2), vec![50, 0]);
}

#[test]
fn the_second_in_progress_is_not_written_yet() {
    let live = InFlight::default();
    live.open("a", None, "main", Some("m"))
        .spent(at(10, 0), at(10, 0), 50);
    assert_eq!(live.seconds(at(10, 900)).rows, vec![]);
    assert_eq!(last(&live.seconds(at(11, 0)), 1), vec![50]);
}

#[test]
fn seconds_past_the_window_are_let_go() {
    let live = InFlight::default();
    live.open("a", None, "main", Some("m"))
        .spent(at(0, 0), at(0, 0), 50);
    assert_eq!(live.seconds(at(300, 0)).rows.len(), 1);
    assert_eq!(live.seconds(at(301, 0)).rows, vec![]);
    // Gone for good, not only out of view.
    assert_eq!(live.seconds(at(300, 0)).rows, vec![]);
}

#[test]
fn a_very_long_answer_does_not_pile_onto_its_last_second() {
    let live = InFlight::default();
    // 1,000 seconds, 1 token a second.
    live.open("a", None, "main", Some("m"))
        .spent(at(0, 0), at(1000, 0), 1000);
    let s = live.seconds(at(1001, 0));
    // It ends on the second's edge, so the second it ended in has nothing.
    assert_eq!(s.rows[0].tokens[SECONDS - 1], 0);
    assert!(
        s.rows[0].tokens[..SECONDS - 1].iter().all(|n| *n == 1),
        "{s:?}"
    );
}

#[test]
fn callers_and_models_are_kept_apart_with_the_project() {
    let live = InFlight::default();
    live.open("b", None, "main", Some("m"))
        .spent(at(1, 0), at(1, 0), 1);
    live.open("alice", Some("acme"), "main", Some("n"))
        .spent(at(1, 0), at(1, 0), 2);
    let s = live.seconds(at(2, 0));
    let keys: Vec<_> = s
        .rows
        .iter()
        .map(|r: &SecondsRow| (r.caller.as_str(), r.project.as_deref(), r.model.as_str()))
        .collect();
    assert_eq!(keys, vec![("alice", Some("acme"), "n"), ("b", None, "m")]);
}

#[test]
fn nothing_spent_is_no_rows() {
    let live = InFlight::default();
    live.open("a", None, "main", Some("m"))
        .spent(at(1, 0), at(2, 0), 0);
    assert_eq!(live.seconds(at(5, 0)).rows, vec![]);
}

// --- The file -------------------------------------------------------------------

/// An empty directory for one test.
///
/// A writer may still be running when the test ends: an abort does not stop a
/// write already on the blocking pool, which can put a file back while the
/// directory goes. `TestDir` ignores that, as a removal here must.
fn dir(name: &str) -> TestDir {
    TestDir::new(&format!("gateway-live-{name}"))
}

const FAST: Duration = Duration::from_millis(5);

/// The bound on a wait for the writer. The wait returns the moment the file
/// reads right, so this only fails a test whose writer never writes. It is
/// wide on purpose: a busy host can delay the writer task far past five
/// seconds, and that is no fault of the code under test.
const WRITER_BOUND: Duration = Duration::from_secs(60);

/// Wait for `path` to hold something that passes `check`.
async fn until(path: &Path, check: impl Fn(&Value) -> bool) {
    let seen = timeout(WRITER_BOUND, async {
        loop {
            if let Ok(text) = std::fs::read_to_string(path)
                && check(&serde_json::from_str(&text).unwrap())
            {
                return;
            }
            tokio::time::sleep(FAST).await;
        }
    });
    assert!(seen.await.is_ok(), "{} never came right", path.display());
}

#[test]
fn the_file_has_the_agreed_shape() {
    let at = Utc.with_ymd_and_hms(2026, 11, 1, 12, 0, 5).unwrap();
    assert_eq!(
        live::render(
            at,
            &[row("acme-web", "main", "m", 3)],
            &no_seconds(),
            &Health::default()
        ),
        r#"{"at":"2026-11-01T12:00:05Z","in_flight":[{"caller":"acme-web","pool":"main","model":"m","requests":3}],"seconds":{"end":"2026-11-01T12:00:04Z","rows":[]},"records":{"lost":0}}"#
    );
}

/// The file reads back as what was written, in the types it was written from.
#[test]
fn the_file_reads_back_as_written() {
    let at = Utc.with_ymd_and_hms(2026, 11, 1, 12, 0, 5).unwrap();
    let mut row = row("alice", "main", "m", 3);
    row.project = Some("acme-web".to_owned());
    let seconds = live::Seconds {
        end: "2026-11-01T12:00:04Z".to_owned(),
        rows: vec![live::SecondsRow {
            caller: "acme-web".to_owned(),
            project: None,
            pool: "main".to_owned(),
            model: "-".to_owned(),
            tokens: vec![0, 7],
        }],
    };
    let records = Health {
        lost: 2,
        ..Health::default()
    };
    let text = live::render(at, std::slice::from_ref(&row), &seconds, &records);
    let file = live::read(&text).unwrap();
    assert_eq!((file.at, file.in_flight), (at, vec![row]));
    assert_eq!((file.seconds, file.records), (Some(seconds), Some(records)));
}

#[test]
fn nothing_in_flight_is_an_empty_list() {
    let at = Utc.with_ymd_and_hms(2026, 11, 1, 12, 0, 5).unwrap();
    assert_eq!(
        live::render(at, &[], &no_seconds(), &Health::default()),
        r#"{"at":"2026-11-01T12:00:05Z","in_flight":[],"seconds":{"end":"2026-11-01T12:00:04Z","rows":[]},"records":{"lost":0}}"#
    );
}

#[test]
fn the_file_sits_beside_the_records() {
    assert_eq!(
        live::path(Path::new("/var/lib/gw/records.jsonl")),
        Ok(PathBuf::from("/var/lib/gw/live.json"))
    );
    assert_eq!(
        live::path(Path::new("records.jsonl")),
        Ok(PathBuf::from("live.json"))
    );
}

#[test]
fn a_records_file_the_writer_would_replace_is_refused() {
    let records = "/var/lib/gw/live.json";
    let why = live::path(Path::new(records)).unwrap_err();
    assert!(why.contains(records), "{why}");
}

#[tokio::test]
async fn a_write_replaces_the_file_and_leaves_no_temporary() {
    let d = dir("replace");
    let path = d.join("live.json");
    live::write_once(&path, "first, and longer").await.unwrap();
    live::write_once(&path, "second").await.unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
    let names = std::fs::read_dir(&d).unwrap().count();
    assert_eq!(names, 1, "only live.json");
}

#[tokio::test]
async fn a_write_that_fails_says_so_and_leaves_no_temporary() {
    let d = dir("fails");
    // A directory where the file should be: the rename cannot replace it.
    let path = d.join("live.json");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("inside"), "").unwrap();
    assert!(live::write_once(&path, "next").await.is_err());
    let names = std::fs::read_dir(&d).unwrap().count();
    assert_eq!(names, 1, "only live.json");
}

#[tokio::test]
async fn the_writer_follows_the_count() {
    let d = dir("follows");
    let path = d.join("live.json");
    let count = InFlight::default();
    let writer = tokio::spawn(live::write(path.clone(), count.clone(), FAST));
    until(&path, |v| v["in_flight"] == serde_json::json!([])).await;
    let open = count.open("a", None, "main", Some("m"));
    until(&path, |v| v["in_flight"][0]["requests"] == 1).await;
    drop(open);
    until(&path, |v| v["in_flight"] == serde_json::json!([])).await;
    writer.abort();
}

#[tokio::test]
async fn the_writer_outlives_a_write_that_fails() {
    let d = dir("outlives");
    let path = d.join("not-yet").join("live.json");
    let writer = tokio::spawn(live::write(path.clone(), InFlight::default(), FAST));
    tokio::time::sleep(FAST * 4).await;
    assert!(!writer.is_finished());
    std::fs::create_dir(d.join("not-yet")).unwrap();
    until(&path, |v| v["in_flight"] == serde_json::json!([])).await;
    writer.abort();
}

#[tokio::test]
async fn a_reader_part_way_through_keeps_the_whole_of_the_old_file() {
    let d = dir("reader");
    let path = d.join("live.json");
    live::write_once(&path, "the whole of the first")
        .await
        .unwrap();
    let mut reader = std::fs::File::open(&path).unwrap();
    let mut start = [0; 4];
    reader.read_exact(&mut start).unwrap();
    live::write_once(&path, "second").await.unwrap();
    let mut rest = String::new();
    reader.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "whole of the first");
}
