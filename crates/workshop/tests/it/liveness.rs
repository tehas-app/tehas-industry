//! What workshop says of the loop's liveness check: each change in the chat,
//! once. The landing page's panel is the Interface's.

use serde_json::{Value, json};
use wire::Beat;
use wire::View;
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
