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

/// Every reason the row keeps is one line a person reads: each control
/// character (C0, DEL, C1), each format character and each line or
/// paragraph separator is shown as its escape, never kept, so no byte a
/// factory printed can forge a line of a status or a log.
#[test]
fn an_unreadable_reason_shows_its_control_characters() {
    let why = AdapterRow::unreadable(
        "a\nb\r\u{1b}[2Jc\u{7f}d\u{85}e\u{9b}f\u{2028}g\u{200b}h\u{202e}i\tj".to_owned(),
    )
    .why
    .unwrap();
    assert_eq!(
        why,
        "a\\nb\\r\\u{1b}[2Jc\\u{7f}d\\u{85}e\\u{9b}f\\u{2028}g\\u{200b}h\\u{202e}i\\tj"
    );
    // A reason that is already one clean line is kept as it is.
    let plain = "tehas plugin: exit 78: TEHAS_PLUGINS names no plugin";
    assert_eq!(
        AdapterRow::unreadable(plain.to_owned()).why.as_deref(),
        Some(plain)
    );
}

/// A reason is cut to two hundred characters, the cap industry puts on
/// the other factory reasons it prints, on a character boundary and with
/// an ellipsis that says it was cut.
#[test]
fn an_unreadable_reason_is_cut_to_its_cap() {
    let why = AdapterRow::unreadable("\u{e9}".repeat(1_000_000))
        .why
        .unwrap();
    assert_eq!(why.chars().count(), 200);
    assert!(why.ends_with('\u{2026}'), "{why}");
    assert!(why.starts_with("\u{e9}\u{e9}"), "{why}");
    // Exactly at the cap it is not cut.
    let at = "x".repeat(200);
    assert_eq!(AdapterRow::unreadable(at.clone()).why, Some(at));
    // The escapes count toward the cap, so the cut line is still short.
    let escaped = AdapterRow::unreadable("\u{1b}".repeat(1000)).why.unwrap();
    assert!(escaped.chars().count() <= 200, "{escaped}");
    assert!(!escaped.contains('\u{1b}'));
}

/// An escape is one unit: the cut falls between whole shown characters,
/// never inside an escape, and the ellipsis follows.
#[test]
fn an_unreadable_reason_is_never_cut_inside_an_escape() {
    // 195 characters, then an escape of six that would end past the cap.
    let why = AdapterRow::unreadable(format!("{}{}", "g".repeat(195), "\u{1b}".repeat(10)))
        .why
        .unwrap();
    assert_eq!(why, format!("{}\u{2026}", "g".repeat(195)));
    // 1000 escapes keep 33 whole ones, then the ellipsis.
    let escaped = AdapterRow::unreadable("\u{1b}".repeat(1000)).why.unwrap();
    assert_eq!(escaped, format!("{}\u{2026}", "\\u{1b}".repeat(33)));
}

/// A quote that the cut leaves open is closed behind the ellipsis, within the
/// cap, and one that is closed stays so.
#[test]
fn an_unreadable_reason_closes_the_quote_it_is_cut_in() {
    let of = |why: String| AdapterRow::unreadable(why).why.unwrap();
    let why = of(format!("it said \"a\\\"{}\"", "g".repeat(300)));
    assert_eq!(why.chars().count(), 200);
    assert!(why.ends_with("g\u{2026}\""), "{why}");
    let why = of(format!("it said \"a\" {}", "g".repeat(300)));
    assert!(why.ends_with("g\u{2026}"), "{why}");
}
