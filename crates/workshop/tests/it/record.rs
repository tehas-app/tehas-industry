//! The line's record: one pass read from a fixed queue fixture writes the
//! expected record, the app puts the status and the sync together, and the
//! landing page shows a stale record as stale.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use queue::line::{Feed, Holds, Pass, Record, Shift, Slots};
use serde_json::{Value, json};
use testing::TestDir;
use tokio::sync::broadcast;
use wire::status::View;
use workshop::web::App;
use workshop_sessions::pacer::Input;
use workshop_sessions::session::Sink;
use workshop_sync::store::Store;

const FACTORY: &str = "tehas";
/// 2026-11-04T18:00:00Z.
const NOW: i64 = 1_793_815_200;

fn dir() -> TestDir {
    TestDir::new("workshop-record")
}

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/line")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The open issues, each with no "blocked by" links, as GitHub answers the
/// queue's read of them.
fn issues() -> Vec<Value> {
    let mut issues = fixture("issues.json").as_array().unwrap().clone();
    for i in &mut issues {
        i["blockedBy"] = serde_json::json!({"totalCount": 0, "nodes": []});
    }
    issues
}

fn created(issues: &[Value]) -> BTreeMap<u64, i64> {
    issues
        .iter()
        .map(|i| {
            (
                i["number"].as_u64().unwrap(),
                workshop_sync::github::created(i).unwrap(),
            )
        })
        .collect()
}

fn feed() -> Feed {
    Feed {
        on: false,
        from: "TEHAS_MILLWRIGHT_FEED unset in factories/tehas/instance.env".to_owned(),
    }
}

#[test]
fn one_pass_over_a_fixed_queue_writes_the_expected_record() {
    let issues = issues();
    let view =
        workshop_sync::github::view(&issues, "acme/acme-web", &BTreeSet::new(), &BTreeSet::new());
    let created = created(&issues);
    let slots = Slots {
        lanes: 3,
        allowed: Some(2),
        busy: 1,
    };
    let record = queue::line::record(Pass {
        factory: FACTORY,
        at: NOW,
        fresh_for: 1800,
        read: Some((&view, NOW - 120, slots)),
        created: &created,
        shift: Some(Shift {
            started: NOW - 3600,
            minutes: 60,
            start_context: Some(50_000),
            peak: 120_000,
            last_end: Some("context".to_owned()),
        }),
        feed: feed(),
        holds: Some(Holds {
            day: "2026-11-04".to_owned(),
            count: 350,
        }),
    });
    let d = dir();
    workshop::record::write(d.path(), &record).unwrap();
    let dir = workshop::record::dir(d.path());
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("tehas.json")).unwrap()).unwrap();
    assert_eq!(written, fixture("record.json"));

    // The next pass replaces the latest and adds to the history.
    workshop::record::write(d.path(), &record).unwrap();
    let history = std::fs::read_to_string(dir.join("tehas.jsonl")).unwrap();
    assert_eq!(history.lines().count(), 2, "{history}");
    for l in history.lines() {
        let r: Record = serde_json::from_str(l).unwrap();
        assert_eq!(r, record);
    }
}

struct Nothing;

impl Sink for Nothing {
    fn input(&self, _: Input) {}
}

#[tokio::test]
async fn the_app_takes_the_allowance_from_the_status_and_the_slots_from_the_sync() {
    let d = dir();
    let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(16);
    let sink: Arc<dyn Sink> = Arc::new(Nothing);
    let app = App::new(store, notify, vec![(FACTORY.to_owned(), sink)]);

    let before = app.line_record(FACTORY, NOW, 1800, 3, None, feed());
    assert_eq!(before.queue, None, "no sync read the queue yet");
    assert_eq!(before.feed, feed());

    app.set_status(snapshot(json!({
        "api": 2,
        "at": NOW,
        "pools": [{ "name": "main", "ceiling": 4, "max_wait": 3600, "factories": [
            { "name": "other", "priority": "normal", "tag": "v1", "running": 0, "held": 0,
              "cycles": 5 },
            { "name": FACTORY, "priority": "normal", "tag": "v1", "running": 0, "held": 0,
              "cycles": 2 },
        ] }],
    })));
    let issues = issues();
    let view =
        workshop_sync::github::view(&issues, "acme/acme-web", &BTreeSet::new(), &BTreeSet::new());
    app.synced(FACTORY, view, Vec::new()).await.unwrap();
    app.board().line_read(FACTORY, created(&issues), 1);
    let r = app.line_record(FACTORY, NOW, 1800, 3, None, feed());
    let q = r.queue.expect("the sync read the queue");
    assert_eq!(
        q.slots,
        Slots {
            lanes: 3,
            allowed: Some(2),
            busy: 1,
        }
    );
    assert_eq!(q.counts.needs_approval, 3);
    assert_eq!(q.oldest_approval, Some(16 * 86_400));
    assert_eq!(r.shift, None);
}

fn snapshot(v: Value) -> View {
    serde_json::from_value(v).expect("a status")
}

fn status_with(record: &Value) -> View {
    snapshot(json!({
        "api": 2,
        "at": NOW,
        "pools": [],
        "lines": [
            { "factory": FACTORY, "record": record, "problem": null },
            { "factory": "lab", "record": null, "problem": "no line record read: cat: no such file" },
        ],
    }))
}

#[test]
fn the_landing_page_shows_each_record_and_a_stale_one_as_stale() {
    let record = fixture("record.json");
    let fresh = workshop::record::panel(Some(&status_with(&record)), NOW + 60);
    assert!(fresh.contains("<h2>Line</h2>"), "{fresh}");
    assert!(fresh.contains("<th>tehas</th><th>lab</th>"), "{fresh}");
    assert!(fresh.contains("<td>60 s ago</td>"), "{fresh}");
    assert!(fresh.contains("<td>16 days</td>"), "{fresh}");
    assert!(fresh.contains("no record: no line record read"), "{fresh}");
    assert!(!fresh.contains("stale</span>"), "{fresh}");

    let stale = workshop::record::panel(Some(&status_with(&record)), NOW + 1801);
    assert!(
        stale.contains("<span class=\"problem\">30 min ago, stale</span>"),
        "{stale}"
    );
    assert!(stale.contains("1 stale, 1 missing"), "{stale}");
}

#[test]
fn a_status_without_records_draws_no_panel() {
    assert_eq!(workshop::record::panel(None, NOW), "");
    assert_eq!(
        workshop::record::panel(
            Some(&snapshot(json!({ "api": 2, "at": NOW, "pools": [] }))),
            NOW
        ),
        ""
    );
}
