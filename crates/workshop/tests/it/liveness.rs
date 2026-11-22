//! What workshop shows of the loop's liveness check: the landing page's panel
//! and each change in the chat, once.

use serde_json::{Value, json};
use testing::TestDir;
use wire::status::View;
use workshop::liveness_panel::panel;
use workshop_sessions::session::Beat;
use workshop_sync::liveness::{due, noted_path, read_mark, write_mark};

const T: i64 = 1_763_000_000;

fn factories() -> Vec<String> {
    vec!["acme-web".to_owned(), "acme-api".to_owned()]
}

/// The loop reads what the session writes: `crates/industry/tests` reads
/// the same file.
#[test]
fn the_session_writes_the_file_the_loop_reads() {
    let fixture: Value =
        serde_json::from_str(include_str!("../fixtures/liveness-beat.json")).unwrap();
    let written = serde_json::to_value(Beat {
        started: T,
        pass: Some(T + 600),
        waiting: None,
    })
    .unwrap();
    assert_eq!(written, fixture);
}

fn status() -> View {
    serde_json::from_value(json!({
        "api": 1,
        "at": T,
        "pools": [],
        "liveness": [
            {"name": "workshop", "factory": null, "failing_since": null, "why": null},
            {"name": "acme-web millwright", "factory": "acme-web",
             "failing_since": T - 600, "why": "no pass finished for 40 min, more than <30 min>"}
        ],
        "alerts": [
            {"at": T - 900, "part": "relay", "factory": null, "failing": true,
             "text": "relay: failing: industry-workshop-relay.service is not active"},
            {"at": T - 600, "part": "acme-web millwright", "factory": "acme-web", "failing": true,
             "text": "acme-web millwright: failing: no pass finished for 40 min"},
            {"at": T - 300, "part": "relay", "factory": null, "failing": false,
             "text": "relay: working again after 10 min"},
            {"at": T - 300, "part": "acme-shop chat", "factory": "acme-shop", "failing": false,
             "text": "acme-shop chat: working again after 1 min"}
        ]
    }))
    .expect("a status")
}

#[test]
fn the_panel_shows_each_part_and_how_long_it_has_failed() {
    let html = panel(Some(&status()), T);
    assert!(html.contains("id=\"liveness\""), "{html}");
    assert!(html.contains("<h2>Liveness</h2>"), "{html}");
    assert!(html.contains("1 of 2 failing"), "{html}");
    assert!(
        html.contains("<tr><td>workshop</td><td>working</td></tr>"),
        "{html}"
    );
    assert!(
        html.contains("failing for 10 min: no pass finished for 40 min, more than &lt;30 min&gt;"),
        "escaped: {html}"
    );
}

#[test]
fn no_parts_is_no_panel() {
    assert_eq!(panel(None, T), "");
    let empty: View = serde_json::from_value(json!({"api": 1, "at": T, "pools": []})).unwrap();
    assert_eq!(panel(Some(&empty), T), "");
}

#[test]
fn the_landing_page_carries_the_panel() {
    let opts = workshop::pages::Landing {
        obeya: None,
        now: T,
        domain: None,
        usage: String::new(),
        activity: String::new(),
        achievements: String::new(),
        login: None,
    };
    let known = workshop_sync::board::Known::default();
    let html = workshop::pages::landing(Some(&status()), &known, &[], &opts);
    assert!(html.contains("<h2>Liveness</h2>"), "{html}");
    assert!(html.contains("href=\"#liveness\""), "a tab for it: {html}");
}

#[test]
fn each_change_after_the_mark_goes_to_the_chat_it_is_about() {
    let (notes, mark) = due(&status(), T - 900, &factories());
    assert_eq!(mark, T - 300);
    assert_eq!(
        notes,
        [
            (
                "acme-web".to_owned(),
                "Liveness: acme-web millwright: failing: no pass finished for 40 min. A person needs to look at it."
                    .to_owned()
            ),
            (
                "acme-web".to_owned(),
                "Liveness: relay: working again after 10 min.".to_owned()
            ),
            (
                "acme-api".to_owned(),
                "Liveness: relay: working again after 10 min.".to_owned()
            ),
        ]
    );
    // Read again, nothing is said twice.
    let (again, same) = due(&status(), mark, &factories());
    assert!(again.is_empty(), "{again:?}");
    assert_eq!(same, mark);
}

#[test]
fn the_mark_survives_a_restart_and_starts_at_now() {
    let d = TestDir::new("workshop-liveness");
    let path = noted_path(d.path());
    assert_eq!(read_mark(&path, T), T, "a first start says nothing old");
    write_mark(&path, T - 300).unwrap();
    assert_eq!(read_mark(&path, T + 3600), T - 300);
}

#[test]
fn a_restart_carries_the_last_pass_the_wait_and_a_start_with_no_pass() {
    use workshop_sessions::session::carried;
    let fresh = Beat {
        started: T,
        pass: None,
        waiting: None,
    };
    assert_eq!(carried(None, T), fresh);
    let passed = Beat {
        started: T - 7200,
        pass: Some(T - 3600),
        waiting: Some(T - 1800),
    };
    assert_eq!(
        carried(Some(passed), T),
        Beat {
            started: T,
            ..passed
        }
    );
    let never = Beat {
        started: T - 7200,
        pass: None,
        waiting: None,
    };
    assert_eq!(carried(Some(never), T), never);
}
