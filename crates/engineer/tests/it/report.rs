//! The store read for people: the weekly trend and the status counts.

use std::collections::BTreeMap;
use std::path::Path;

use engineer::decide::{Pull, TOO_OLD_REASON};
use engineer::report::{self, Counts, ScoreRow, Waiting};
use engineer::store::Store;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use testing::TestDir;

const DAY: i64 = 86_400;
/// Monday 2026-11-02, 00:00 UTC.
const MONDAY: i64 = 1_793_577_600;

fn row(merged_at: i64, state: &str, score: Option<f64>, ctx: Value) -> ScoreRow {
    ScoreRow {
        factory: "tehas".to_owned(),
        rubric: "Efficiency".to_owned(),
        rubric_commit: "aaaa".to_owned(),
        merged_at,
        state: state.to_owned(),
        score,
        passed: score.map(|s| s >= 0.8),
        context: match ctx {
            Value::Object(m) => m.into_iter().collect(),
            _ => BTreeMap::new(),
        },
    }
}

#[test]
fn a_week_starts_on_monday_utc() {
    assert_eq!(report::week_of(MONDAY) * DAY, MONDAY);
    assert_eq!(report::week_of(MONDAY + 6 * DAY + DAY - 1) * DAY, MONDAY);
    assert_eq!(report::week_of(MONDAY - 1) * DAY, MONDAY - 7 * DAY);
}

#[test]
fn the_pass_rate_and_mean_count_checked_scores_only() {
    let c = json!({"tehas": "v0.25.5"});
    let rows = [
        row(MONDAY, "checked", Some(1.0), c.clone()),
        row(MONDAY + DAY, "checked", Some(0.4), c.clone()),
        row(MONDAY + 2 * DAY, "disputed", Some(0.2), c.clone()),
        row(MONDAY + 3 * DAY, "unscored", None, c.clone()),
    ];
    let t = report::trend(&rows);
    assert_eq!(t.len(), 1);
    let w = &t[0].weeks[0];
    assert_eq!((w.checked, w.passed, w.disputed, w.unscored), (2, 1, 1, 1));
    assert!((w.mean.unwrap() - 0.7).abs() < 1e-9);
    assert!(w.changed.is_empty(), "the first week marks nothing");
}

#[test]
fn a_change_in_context_is_marked_in_the_week_it_shows() {
    let rows = [
        row(
            MONDAY,
            "checked",
            Some(1.0),
            json!({"tehas": "v0.25.4", "traits_at_scoring": "lang=rust"}),
        ),
        row(
            MONDAY + 7 * DAY,
            "checked",
            Some(1.0),
            json!({"tehas": "v0.25.4", "traits_at_scoring": "lang=rust"}),
        ),
        row(
            MONDAY + 14 * DAY,
            "checked",
            Some(0.4),
            json!({"tehas": "v0.25.5", "traits_at_scoring": "lang=rust"}),
        ),
    ];
    let weeks = &report::trend(&rows)[0].weeks;
    assert_eq!(weeks.len(), 3);
    assert!(weeks[1].changed.is_empty());
    assert_eq!(
        weeks[2].changed,
        vec![(
            "tehas".to_owned(),
            "v0.25.4".to_owned(),
            "v0.25.5".to_owned()
        )]
    );
    let text = report::render(&report::trend(&rows));
    assert!(text.contains("changed tehas: v0.25.4 -> v0.25.5"), "{text}");
    assert!(text.contains("2026-11-16"), "{text}");
}

#[test]
fn a_changed_rubric_starts_a_new_series() {
    let mut a = row(MONDAY, "checked", Some(1.0), json!({}));
    let mut b = row(MONDAY + DAY, "checked", Some(0.4), json!({}));
    a.rubric_commit = "1111".to_owned();
    b.rubric_commit = "2222".to_owned();
    let t = report::trend(&[a, b]);
    assert_eq!(t.len(), 2);
    assert_eq!(t[0].weeks[0].passed, 1);
    assert_eq!(t[1].weeks[0].passed, 0);
}

#[test]
fn a_week_with_nothing_checked_shows_no_rate() {
    let text = report::render(&report::trend(&[row(
        MONDAY,
        "disputed",
        Some(0.2),
        json!({}),
    )]));
    assert!(
        text.contains("2026-11-02        0          -     -"),
        "{text}"
    );
    assert_eq!(report::render(&[]), "no scores yet\n");
}

#[test]
fn the_status_lines_say_what_waits_and_since_when() {
    let c = Counts {
        found: 2,
        queued: 3,
        scored: 10,
        unscored: 1,
        too_old: 4,
        waiting: vec![Waiting {
            factory: "tehas".to_owned(),
            cycles: 2,
            since: MONDAY,
            why: "the factory did not answer: refused".to_owned(),
        }],
    };
    assert_eq!(
        report::status_lines(&c),
        vec![
            "scoring: 5 waiting (2 for their factory, 3 to be scored), 10 scored, 1 unscored, 4 too old",
            "  tehas: 2 waiting since 2026-11-02T00:00:00Z: the factory did not answer: refused",
        ]
    );
}

fn pull(n: u64, merged_at: i64) -> (Pull, u64) {
    (
        Pull {
            number: n,
            url: format!("https://github.com/acme/web/pull/{n}"),
            head: format!("tehas/issue-{n}"),
            author: "tehas-bot[bot]".to_owned(),
            merged_at,
        },
        n,
    )
}

/// A store with six cycles of `tehas` and one of `other`, two scores.
fn seeded(path: &Path) {
    let mut s = Store::open(path).unwrap();
    let kept: Vec<_> = (1..=6).map(|n| pull(n, MONDAY + n as i64)).collect();
    s.record_read("tehas", &kept, MONDAY + 10, MONDAY + 10)
        .unwrap();
    s.record_read("other", &[pull(7, MONDAY)], MONDAY, MONDAY)
        .unwrap();
    s.queue("tehas", 1, "s-1").unwrap();
    s.queue("tehas", 2, "s-2").unwrap();
    s.unscored("tehas", 3, TOO_OLD_REASON).unwrap();
    s.unscored("tehas", 4, "no cycle opened it").unwrap();
    s.wait("tehas", 5, "a run has not ended", MONDAY + 100)
        .unwrap();
    s.wait(
        "tehas",
        6,
        "the factory did not answer: refused",
        MONDAY + 200,
    )
    .unwrap();
    drop(s);
    // The scoring writes scores; until it lands, the test writes them.
    let db = Connection::open(path).unwrap();
    db.execute(
        "UPDATE cycles SET state = 'scored' WHERE factory = 'tehas' AND pr = 2",
        [],
    )
    .unwrap();
    for (rubric, score, ctx) in [
        ("Efficiency", 1.0, r#"{"tehas":"v0.25.5"}"#),
        ("Verbosity", 0.2, "{}"),
    ] {
        db.execute(
            "INSERT INTO scores (factory, pr, rubric, rubric_commit, label, score, passed, state,
                                 reason, context, scored_at)
             VALUES ('tehas', 2, ?1, 'abc', 'x', ?2, ?3, 'checked', 'r', ?4, ?5)",
            params![rubric, score, i64::from(score >= 0.8), ctx, MONDAY + 300],
        )
        .unwrap();
    }
}

#[test]
fn the_store_reads_its_counts_and_scores_read_only() {
    let d = TestDir::new("engineer-report");
    let path = d.path().join("engineer.db");
    seeded(&path);
    let s = Store::open_read(&path).unwrap();

    let c = s.status_counts().unwrap();
    assert_eq!((c.found, c.queued, c.scored), (3, 1, 1));
    assert_eq!((c.unscored, c.too_old), (1, 1));
    assert_eq!(
        c.waiting,
        vec![Waiting {
            factory: "tehas".to_owned(),
            cycles: 2,
            since: MONDAY + 100,
            why: "the factory did not answer: refused".to_owned(),
        }]
    );

    assert_eq!(s.score_rows(None, None).unwrap().len(), 2);
    let eff = s.score_rows(Some("tehas"), Some("efficiency")).unwrap();
    assert_eq!(eff.len(), 1);
    assert_eq!(eff[0].context["tehas"], json!("v0.25.5"));
    assert_eq!(eff[0].merged_at, MONDAY + 2);
    assert!(s.score_rows(Some("other"), None).unwrap().is_empty());
}

#[test]
fn a_missing_store_is_not_made_by_reading() {
    let d = TestDir::new("engineer-report");
    let path = d.path().join("engineer.db");
    assert!(Store::open_read(&path).is_err());
    assert!(!path.exists(), "reading made a store");
}

#[test]
fn a_file_with_no_schema_or_a_newer_one_is_refused() {
    let d = TestDir::new("engineer-report");
    let path = d.path().join("engineer.db");
    Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE TABLE x (y INTEGER);")
        .unwrap();
    let e = Store::open_read(&path).err().unwrap();
    assert!(e.contains("no schema"), "{e}");
    Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", 99)
        .unwrap();
    let e = Store::open_read(&path).err().unwrap();
    assert!(e.contains("newer"), "{e}");
}
