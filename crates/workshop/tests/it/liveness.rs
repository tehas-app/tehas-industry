//! What workshop shows of the loop's liveness check: the landing page's panel
//! and each change in the chat, once.

use serde_json::{Value, json};
use wire::Beat;
use wire::View;
use workshop::panel;
use workshop_sessions::carried;
use workshop_sync::due;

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
        "api": 2,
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
    let empty: View = serde_json::from_value(json!({"api": 2, "at": T, "pools": []})).unwrap();
    assert_eq!(panel(Some(&empty), T), "");
}

/// The health panel lists each annex after the parts (#2272): the
/// factories it is on for, its release, whether it answered and the age
/// of its view list, as the text status says them, its words escaped. One that did not answer counts as
/// failing; one whose answer cannot be told does not.
#[test]
fn the_panel_lists_each_annex() {
    let mut v = serde_json::to_value(status()).unwrap();
    v["annexes"] = json!([
        {"name": "obeya", "factories": ["acme-web", "acme-api"], "release": "v1.1.0",
         "reachable": true, "view_list_at": T - 600, "fault": null, "plugins": [], "plugins_fault": null},
        {"name": "yard", "factories": [], "release": null,
         "reachable": false, "view_list_at": null, "fault": "<timeout>", "plugins": [], "plugins_fault": null},
        {"name": "dock", "factories": ["acme-api"], "release": null,
         "reachable": null, "view_list_at": null, "fault": null, "plugins": [], "plugins_fault": null}
    ]);
    let s: View = serde_json::from_value(v).unwrap();
    let html = panel(Some(&s), T);
    assert!(html.contains("2 of 5 failing"), "{html}");
    for row in [
        "<tr><td>annex obeya</td><td>on for acme-web, acme-api; release v1.1.0; \
         reachable; view list 10 min old</td></tr>",
        "<tr><td>annex yard</td><td>on for no factory; no release run here; \
         <span class=\"problem\">not reachable: &lt;timeout&gt;</span>; no view list read</td></tr>",
        "<tr><td>annex dock</td><td>on for acme-api; no release run here; \
         reachable not known; no view list read</td></tr>",
    ] {
        assert!(html.contains(row), "{row} not in {html}");
    }
    // Annexes alone still make the panel.
    let alone: View = serde_json::from_value(json!({"api": 2, "at": T, "pools": [],
        "annexes": [{"name": "obeya", "factories": [], "release": null,
                     "reachable": true, "view_list_at": T, "fault": null, "plugins": [], "plugins_fault": null}]}))
    .unwrap();
    assert!(
        panel(Some(&alone), T).contains("every part working"),
        "{}",
        panel(Some(&alone), T)
    );
}

#[test]
fn the_landing_page_carries_the_panel() {
    let opts = workshop::pages::Landing {
        obeya: None,
        now: T,
        domain: None,
        reading: Default::default(),
        usage: String::new(),
        activity: String::new(),
        achievements: String::new(),
        login: None,
        shell: None,
    };
    let known = workshop_sync::Known::default();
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
fn a_restart_carries_the_last_pass_the_wait_and_a_start_with_no_pass() {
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
