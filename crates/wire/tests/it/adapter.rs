//! The adapter row of a factory's status line (#2506): the closed shape
//! `industry status --json` prints for it, its four reads, and that a
//! snapshot written before the field reads as not asked.

use serde_json::{Value, json};
use wire::{AdapterRead, AdapterRow, AdapterState};

/// The row a factory named: its release, its pin, its two digests and its
/// state, as the factory reported them.
fn printed_row() -> Value {
    json!({
        "read": "row",
        "tag": "v0.9.0",
        "commit": "0123456789abcdef0123456789abcdef01234567",
        "asset_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "component_sha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
        "state": "refused",
        "why": null,
    })
}

/// Every field of the row is written, whatever the read: a reader tells a
/// field not known from a shape that lacks it, as it does across the view.
#[test]
fn adapter_row_writes_every_field() {
    let row = AdapterRow::row(
        "v0.9.0".to_owned(),
        "0123456789abcdef0123456789abcdef01234567".to_owned(),
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_owned(),
        "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210".to_owned(),
        AdapterState::Refused,
    );
    assert_eq!(serde_json::to_value(&row).unwrap(), printed_row());
    let read: AdapterRow = serde_json::from_value(printed_row()).expect("the row reads");
    assert_eq!(read, row);
    assert_eq!(read.read, AdapterRead::Row);
    assert_eq!(read.state, Some(AdapterState::Refused));
    // No row, unreadable and not asked each write the same seven fields.
    for (row, read, why) in [
        (AdapterRow::no_row(), AdapterRead::None, Value::Null),
        (
            AdapterRow::unreadable("tehas plugin: exit 78".to_owned()),
            AdapterRead::Unreadable,
            json!("tehas plugin: exit 78"),
        ),
        (AdapterRow::default(), AdapterRead::NotAsked, Value::Null),
    ] {
        let printed = serde_json::to_value(&row).unwrap();
        assert_eq!(printed["read"], json!(read_word(read)), "{printed}");
        assert_eq!(printed["why"], why);
        for field in ["tag", "commit", "asset_sha256", "component_sha256", "state"] {
            if read != AdapterRead::Row {
                assert_eq!(printed[field], Value::Null, "{field} spoken of: {printed}");
            }
        }
        assert_eq!(
            printed.as_object().unwrap().len(),
            7,
            "all seven fields, always"
        );
    }
}

fn read_word(read: AdapterRead) -> &'static str {
    match read {
        AdapterRead::Row => "row",
        AdapterRead::None => "none",
        AdapterRead::Unreadable => "unreadable",
        AdapterRead::NotAsked => "not_asked",
    }
}

/// The shape is closed as the annex row's: a field of its own is refused,
/// and so is a missing one.
#[test]
fn the_adapter_row_is_closed() {
    let mut extra = printed_row();
    extra["enabled"] = json!(true);
    assert!(
        serde_json::from_value::<AdapterRow>(extra).is_err(),
        "an extra field read"
    );
    let mut lacks = printed_row();
    lacks.as_object_mut().unwrap().remove("why");
    assert!(
        serde_json::from_value::<AdapterRow>(lacks).is_err(),
        "a row that left a field out read"
    );
    // And a read of a word the four are not, and a state of a word the
    // two are not.
    let mut other = printed_row();
    other["read"] = json!("maybe");
    assert!(
        serde_json::from_value::<AdapterRow>(other).is_err(),
        "an unknown read read"
    );
    let mut other = printed_row();
    other["state"] = json!("booting");
    assert!(
        serde_json::from_value::<AdapterRow>(other).is_err(),
        "an unknown state read"
    );
}

/// A snapshot written before this field, and a factory the loop has never
/// asked, both read as not asked: the view never guesses a row.
#[test]
fn factory_adapter_row_defaults_to_not_asked_in_an_old_snapshot() {
    let old = json!({
        "at": 1763000000u64,
        "pools": [{
            "name": "main",
            "ceiling": 4,
            "max_wait": 86_400,
            "factories": [{
                "name": "acme-web",
                "priority": "high",
                "tag": "v0.9.0",
                "installed": null,
                "running": 0,
                "cycles": null,
                "plan": null,
                "why": null,
                "held": 0,
                "problem": null,
                "limit_at": null,
            }],
        }],
    });
    let snapshot: wire::Snapshot =
        serde_json::from_value(old).expect("a snapshot from before the field reads");
    let factory = &snapshot.pools[0].factories[0];
    assert_eq!(factory.adapter, AdapterRow::default());
    assert_eq!(factory.adapter.read, AdapterRead::NotAsked);
    // The field prints its own word when the view comes back out.
    let printed = serde_json::to_value(&snapshot.pools[0].factories[0]).unwrap();
    assert_eq!(printed["adapter"]["read"], "not_asked");
}
