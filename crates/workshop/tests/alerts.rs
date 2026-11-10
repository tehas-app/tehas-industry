//! Industry's alerts on workshop's side (tehas-industry#470): the landing
//! page's banner, present for a factory with alerts and absent for one with
//! none, and the chat's line when an alert starts and when it ends.

use std::path::PathBuf;
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Value, json};
use tokio::sync::broadcast;
use wire::status::Snapshot;
use workshop::alerts;
use workshop::pacer::Input;
use workshop::pages::{self, Known};
use workshop::store::Store;
use workshop::web::{App, Sink};

const NOW: i64 = 1_793_280_000;

fn status(web: Value, api: Value) -> Snapshot {
    snapshot(json!({
        "at": NOW,
        "pools": [{"name": "main", "ceiling": 4, "max_wait": 86400, "factories": [
            {"name": "acme-web", "priority": "high", "tag": "v0.10.2", "running": 0,
             "held": 0, "alerts": web},
            {"name": "acme-api", "priority": "low", "tag": "v0.10.2", "running": 0,
             "held": 0, "alerts": api}
        ]}]
    }))
}

fn snapshot(v: Value) -> Snapshot {
    serde_json::from_value(v).expect("a status")
}

fn paused() -> Value {
    json!({"kind": "paused", "since": NOW - 7200,
           "text": "Takes no new work: draining. To end it: industry factory undrain acme-web.",
           "link": "https://acme-web.example.org/"})
}

fn held() -> Value {
    json!({"kind": "held-by-one", "since": NOW - 600,
           "text": "#9's cycle alone fills the slice <b>",
           "link": "https://github.com/acme/web/issues/9"})
}

fn landing(s: &Snapshot) -> String {
    pages::landing(
        Some(s),
        &Known::default(),
        &[],
        &pages::Landing {
            login: None,
            now: NOW,
            domain: Some("example.org".to_owned()),
            usage: String::new(),
            activity: String::new(),
            achievements: String::new(),
        },
    )
}

#[test]
fn a_factory_with_alerts_has_a_banner_newest_first() {
    let html = landing(&status(json!([paused(), held()]), json!([])));
    assert_eq!(html.matches("class=\"panel alerts\"").count(), 1, "{html}");
    assert!(html.contains("<h2>acme-web needs a look</h2>"));
    assert!(!html.contains("acme-api needs a look"));
    let newest = html.find("Held by one ticket").unwrap();
    let older = html.find("<b class=\"alert-kind\">Paused</b>").unwrap();
    assert!(newest < older, "newest first");
    assert!(html.contains("href=\"https://github.com/acme/web/issues/9\""));
    assert!(html.contains("href=\"https://acme-web.example.org/\""));
    assert!(html.contains("fills the slice &lt;b&gt;"), "escaped");
    assert!(html.contains("2 h ago"));
}

#[test]
fn no_alerts_no_banner() {
    for s in [
        status(json!([]), json!([])),
        // A loop before alerts says nothing of them.
        snapshot(
            json!({"at": NOW, "pools": [{"name": "main", "ceiling": 4, "max_wait": 3600,
            "factories": [{"name": "acme-web", "priority": "high", "tag": "v0.10.2",
                           "running": 0, "held": 0}]}]}),
        ),
    ] {
        let html = landing(&s);
        assert!(!html.contains("class=\"panel alerts\""), "{html}");
    }
    assert_eq!(alerts::banners(None, NOW), "");
}

#[test]
fn a_link_that_is_not_https_is_not_drawn() {
    let mut a = held();
    a["link"] = json!("javascript:alert(1)");
    let html = alerts::banners(Some(&status(json!([a]), json!([]))), NOW);
    assert!(!html.contains("javascript:"), "{html}");
    assert!(html.contains("Held by one ticket"));
}

#[test]
fn the_chat_is_told_once_when_an_alert_starts_and_when_it_ends() {
    let none = status(json!([]), json!([]));
    let one = status(json!([paused()]), json!([]));
    assert!(
        alerts::said(None, &one).is_empty(),
        "the first read is not news"
    );
    let started = alerts::said(Some(&none), &one);
    assert_eq!(
        started,
        [(
            "acme-web".to_owned(),
            "Alert, Paused: Takes no new work: draining. To end it: industry factory undrain acme-web."
                .to_owned()
        )]
    );
    // The same alert with a new text is not a new one.
    let mut again = one.clone();
    again.pools[0].factories[0].alerts[0].text = "changed".to_owned();
    assert!(alerts::said(Some(&one), &again).is_empty());
    assert_eq!(
        alerts::said(Some(&one), &none),
        [("acme-web".to_owned(), "Alert ended, Paused.".to_owned())]
    );
    let h = status(json!([]), json!([held()]));
    assert_eq!(
        alerts::said(Some(&h), &none),
        [(
            "acme-api".to_owned(),
            "Alert ended, Held by one ticket (https://github.com/acme/web/issues/9).".to_owned()
        )]
    );
}

struct Nothing;

impl Sink for Nothing {
    fn input(&self, _: Input) {}
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "workshop-alerts-{}-{}",
        process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

#[test]
fn a_status_read_puts_the_lines_in_the_factory_chat() {
    let d = dir();
    let store = Arc::new(Store::open(&d.0.join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(64);
    let sink: Arc<dyn Sink> = Arc::new(Nothing);
    // Only acme-web has a chat; acme-api's alert is on the page only.
    let app = App::new(
        Arc::clone(&store),
        notify,
        vec![("acme-web".to_owned(), sink)],
    );
    app.set_status(status(json!([]), json!([])));
    app.set_status(status(json!([paused()]), json!([held()])));
    app.set_status(status(json!([paused()]), json!([held()])));
    app.set_status(status(json!([]), json!([])));
    let lines: Vec<String> = store
        .recent("acme-web", 10)
        .unwrap()
        .into_iter()
        .map(|l| l.text)
        .collect();
    assert_eq!(
        lines,
        [
            "Alert, Paused: Takes no new work: draining. To end it: industry factory undrain acme-web.",
            "Alert ended, Paused."
        ]
    );
    assert!(store.recent("acme-api", 10).unwrap().is_empty());
}
