//! The factory's adapter row (#2506): the vendored kit ships it, the
//! plugin of kind `adapter` in the answer of `tehas plugin --json` (tehas
//! `api/plugin.schema.json`): what the read takes as a row, what it says
//! holds none, and what it refuses with a reason. The vendored samples
//! carry the row of their own, so the answers written here are built from
//! those samples with the row replaced.

use crate::factory::{Factory, ReadFailure};
use crate::tests::factory::{answers, now};
use crate::{AdapterRow, AdapterState, plugin_args};
use serde_json::{Value, json};

const PLUGIN_SAMPLE: &str = include_str!("../../../../vendor/tehas/api/plugin.sample.json");
const PLUGIN_EMPTY: &str = include_str!("../../../../vendor/tehas/api/plugin.empty.json");

/// One asset digest and one component digest, as tehas prints them:
/// sixty-four lower hex characters each.
const ASSET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const COMPONENT: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// What the kit's own samples print of their row: refused, not installed,
/// at the pin the release names.
const SAMPLE_TAG: &str = "v1.0.0-rc.5";
const SAMPLE_ASSET: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SAMPLE_COMPONENT: &str = "ca58606aaa70d3a19ee787de5b8a93483818d28feb9ceb2af86f64deab0d24c1";

/// A ready row as the kit prints it, every field of tehas's schema,
/// held as its text so that the helpers below name no untyped value in
/// what they take or give back.
fn row() -> String {
    json!({
        "name": "github",
        "kind": "adapter",
        "url": null,
        "commit": COMMIT,
        "tag": "v0.9.0",
        "asset_sha256": ASSET,
        "component_sha256": COMPONENT,
        "grants": [],
        "state": "ready",
        "refusal": null,
        "manifest_sha256": null,
        "package_sha256": null,
        "vetted_serial": null,
        "standing": "none",
        "standing_why": null,
        "last_run": null,
        "tokens_today": 0,
    })
    .to_string()
}

/// What `tehas plugin --json` prints with the adapter row `row`: `None`
/// leaves the answer with no plugin of kind `adapter` at all, which is
/// what a factory that reports no row says. The kit's sample carries its
/// own row; it is taken out first, so the answer prints only the row the
/// test names.
fn answer(row: Option<&str>) -> String {
    let mut v: Value = serde_json::from_str(PLUGIN_SAMPLE).unwrap();
    let plugins = v["plugins"].as_array_mut().unwrap();
    assert!(
        plugins.iter().any(|p| p["kind"] == json!("adapter")),
        "the kit's sample carries an adapter row"
    );
    plugins.retain(|p| p["kind"] != json!("adapter"));
    if let Some(text) = row {
        plugins.push(serde_json::from_str(text).unwrap());
    }
    v.to_string()
}

/// The row of the kit's own samples, as the release prints it.
fn sample_row() -> AdapterRow {
    AdapterRow {
        kind: "adapter".to_owned(),
        tag: SAMPLE_TAG.to_owned(),
        commit: COMMIT.to_owned(),
        asset_sha256: SAMPLE_ASSET.to_owned(),
        component_sha256: SAMPLE_COMPONENT.to_owned(),
        state: AdapterState::Refused,
    }
}

#[test]
fn the_arguments_are_the_plugin_read_the_kit_lists() {
    assert_eq!(plugin_args(), ["plugin", "--json"]);
}

/// The kit's samples carry the row the release ships: the read takes it
/// from the answer as it prints it, the plugins list beside it and the
/// picked name above it saying nothing of it. An answer with no plugins at
/// all beside the row reads its row the same.
#[test]
fn the_vendored_samples_carry_the_row_the_release_ships() {
    assert_eq!(
        AdapterRow::parse(PLUGIN_SAMPLE).unwrap(),
        Some(sample_row())
    );
    assert_eq!(
        AdapterRow::parse(PLUGIN_EMPTY).unwrap(),
        Some(sample_row()),
        "the answer with no plugins but the row reads its row"
    );
}

/// The row is the plugin of kind `adapter`, read whole: its tag, pin and
/// digests are the row's, its state one of the two the kit prints, and
/// the bytes read as the text does, the way every typed answer of a
/// factory is taken in.
#[test]
fn the_adapter_row_is_the_plugin_of_adapter_kind() {
    let got = AdapterRow::parse(&answer(Some(&row())))
        .unwrap()
        .expect("the row reads");
    assert_eq!(got.tag, "v0.9.0");
    assert_eq!(got.commit, COMMIT);
    assert_eq!(got.asset_sha256, ASSET);
    assert_eq!(got.component_sha256, COMPONENT);
    assert_eq!(got.state, AdapterState::Ready);
    assert_eq!(got.state.word(), "ready");
    assert_eq!(AdapterState::Refused.word(), "refused");
    // An answer with no plugins at all beside the row reads it the same.
    let mut empty: Value = serde_json::from_str(PLUGIN_EMPTY).unwrap();
    let plugins = empty["plugins"].as_array_mut().unwrap();
    plugins.retain(|p| p["kind"] != json!("adapter"));
    plugins.push(serde_json::from_str(&row()).unwrap());
    assert_eq!(AdapterRow::parse(&empty.to_string()).unwrap(), Some(got));
    // Bytes read as the text does, the way every typed answer of a factory
    // is taken in.
    let bytes = AdapterRow::read("tehas plugin", answer(Some(&row())).as_bytes())
        .unwrap()
        .unwrap();
    assert_eq!(bytes.tag, "v0.9.0");
}

/// An answer that prints no plugin of kind `adapter` says no row: it is
/// not a refusal, and the read gives back no reason.
#[test]
fn an_answer_with_no_adapter_row_says_no_row() {
    assert_eq!(AdapterRow::parse(&answer(None)).unwrap(), None);
}

/// The top-level `adapter` names the adapter the release's selector picks
/// (tehas `api/plugin.schema.json`): the read does not look at it. The
/// row reads whether the answer prints a name, prints the default's empty
/// one, or prints none at all.
#[test]
fn the_picked_adapter_name_says_nothing_of_the_row() {
    for name in [json!("floorplan"), json!("")] {
        let mut v: Value = serde_json::from_str(PLUGIN_SAMPLE).unwrap();
        v["adapter"] = name;
        assert_eq!(
            AdapterRow::parse(&v.to_string()).unwrap(),
            Some(sample_row())
        );
    }
    let mut v: Value = serde_json::from_str(PLUGIN_SAMPLE).unwrap();
    v.as_object_mut().unwrap().remove("adapter");
    assert_eq!(
        AdapterRow::parse(&v.to_string()).unwrap(),
        Some(sample_row())
    );
}

#[test]
fn an_adapter_row_with_an_unknown_state_does_not_read() {
    let why = AdapterRow::parse(&answer(Some(
        &json!({
            "name": "github",
            "kind": "adapter",
            "url": null,
            "tag": "v0.9.0",
            "commit": COMMIT,
            "asset_sha256": ASSET,
            "component_sha256": COMPONENT,
            "grants": [],
            "state": "booting",
            "refusal": null,
            "manifest_sha256": null,
            "package_sha256": null,
            "vetted_serial": null,
            "standing": "none",
            "standing_why": null,
            "last_run": null,
            "tokens_today": 0,
        })
        .to_string(),
    )))
    .expect_err("an unknown state read");
    assert!(why.to_string().contains("booting"), "{why}");
}

/// A field industry does not know is passed over, `external` of the 2.3
/// line and any other (#3360).
#[test]
fn an_adapter_row_reads_past_a_field_nobody_knows() {
    let plain = AdapterRow::parse(&answer(Some(&row()))).unwrap();
    assert!(plain.is_some());
    for (field, value) in [
        ("external", json!(false)),
        ("external", json!(true)),
        ("nobody_knows", json!({"it": ["yet"]})),
    ] {
        let mut more: Value = serde_json::from_str(&row()).unwrap();
        more[field] = value;
        let read = AdapterRow::parse(&answer(Some(&more.to_string())));
        assert_eq!(read.expect(field), plain, "{field}");
    }
}

/// A row reads by the fields industry uses: without one of them, or with one
/// in another form, it does not read. The others may go (#3360).
#[test]
fn an_adapter_row_needs_the_fields_that_are_used() {
    let used = ["tag", "commit", "asset_sha256", "component_sha256", "state"];
    let whole: Value = serde_json::from_str(&row()).unwrap();
    let plain = AdapterRow::parse(&answer(Some(&row()))).unwrap();
    for field in whole.as_object().unwrap().keys().filter(|f| *f != "kind") {
        let mut less = whole.clone();
        less.as_object_mut().unwrap().remove(field);
        let read = AdapterRow::parse(&answer(Some(&less.to_string())));
        if used.contains(&field.as_str()) {
            assert!(read.is_err(), "without {field}: {read:?}");
        } else {
            assert_eq!(read.expect(field), plain, "without {field}");
        }
    }
    for field in used {
        for other in [json!(7), json!(["ready"]), json!(null)] {
            let mut v = whole.clone();
            v[field] = other;
            let read = AdapterRow::parse(&answer(Some(&v.to_string())));
            assert!(read.is_err(), "{field}: {read:?}");
        }
    }
}

/// The row's pin and its digests must be hex of their length, and a field
/// that is used but comes as no string stops the row too. A plugin that is not of
/// the adapter kind is one of the plugins, not the row: such an answer
/// says no row.
#[test]
fn a_row_that_is_no_hex_does_not_read_and_a_plugin_is_not_the_row() {
    let refused = |change: fn(&mut Value)| {
        let mut v: Value = serde_json::from_str(&row()).unwrap();
        change(&mut v);
        AdapterRow::parse(&answer(Some(&v.to_string())))
            .expect_err("the row read")
            .to_string()
    };
    assert!(refused(|v| v["commit"] = json!("01234567")).contains("commit"));
    assert!(refused(|v| v["asset_sha256"] = json!(COMMIT)).contains("asset"));
    assert!(refused(|v| v["component_sha256"] = json!(ASSET.to_uppercase())).contains("component"));
    // A field that is used and comes as no string stops the
    // row too: the reason names what tehas printed, which is enough to
    // tell a person the row did not read.
    assert!(refused(|v| v["tag"] = json!(7)).contains("integer"));
    // A plugin that says another kind is not the row: the answer prints
    // the sample's plugins and none of them is the row.
    let mut v: Value = serde_json::from_str(&row()).unwrap();
    v["kind"] = json!("plugin");
    assert_eq!(
        AdapterRow::parse(&answer(Some(&v.to_string()))).unwrap(),
        None
    );
}

/// The exit is the read's to say: every released factory today exits 78
/// under the plugins hold, and a kit too old knows no such command. Both
/// are the factory's true answer, not a fault of the loop, and each says
/// which command and which exit it was.
#[test]
fn a_plugin_read_that_fails_says_why() {
    for (code, word) in [(78, "exit 78"), (64, "exit 64")] {
        let a = answers(code, "");
        let e = now(Factory::new(&a, "acme-web").plugin_read()).expect_err("a failed exit read");
        assert!(
            matches!(e, ReadFailure::Failed { .. }),
            "the exit is a failure: {e}"
        );
        let words = e.to_string();
        assert!(words.starts_with("tehas plugin: "), "{words}");
        assert!(words.contains(word), "{words}");
        assert_eq!(*a.1.lock().unwrap(), [plugin_args()], "the read asks once");
    }
    // An exit 0 that prints no row to read does not read either, and
    // names its command.
    let a = answers(0, "the plugins hold is on");
    let e = now(Factory::new(&a, "acme-web").plugin_read()).expect_err("no answer read");
    assert!(
        matches!(e, ReadFailure::Unreadable { .. }),
        "the answer is unreadable: {e}"
    );
    assert!(e.to_string().starts_with("tehas plugin: "), "{e}");
    // The row, read through the handle, is the row the sample says.
    let a = answers(0, &answer(Some(&row())));
    let got = now(Factory::new(&a, "acme-web").plugin_read())
        .unwrap()
        .expect("the handle reads the row");
    assert_eq!(
        got,
        AdapterRow::parse(&answer(Some(&row()))).unwrap().unwrap()
    );
    // And an answer with no row is no row, read whole.
    let a = answers(0, &answer(None));
    assert_eq!(
        now(Factory::new(&a, "acme-web").plugin_read()).unwrap(),
        None
    );
}

/// An answer that does not read names its command once, as every other
/// typed read of a factory's answer does: the reason is the command, then
/// what does not read.
#[test]
fn an_answer_that_does_not_read_names_its_command_once() {
    let a = answers(0, "the plugins hold is on");
    let e = now(Factory::new(&a, "acme-web").plugin_read()).expect_err("no answer read");
    assert_eq!(
        e.to_string(),
        "tehas plugin: unreadable factory answer: \"expected ident at line 1 column 2\""
    );
    let mut off: Value = serde_json::from_str(&row()).unwrap();
    off["state"] = json!("off");
    let a = answers(0, &answer(Some(&off.to_string())));
    let words = now(Factory::new(&a, "acme-web").plugin_read())
        .expect_err("an unknown state read")
        .to_string();
    assert!(
        words.starts_with(
            "tehas plugin: unreadable factory answer: \"unknown variant `off`, expected `ready` or `refused`"
        ),
        "{words}"
    );
    assert_eq!(words.matches("tehas plugin").count(), 1, "{words}");
}

/// A row that names no tag does not read: the tag is what a person reads
/// of the row, and an empty one says nothing. A null tag is the release's
/// own way of a pin it cannot read: the row it belongs to names nothing
/// either.
#[test]
fn an_adapter_row_with_an_empty_tag_does_not_read() {
    for tag in [json!(""), json!(null)] {
        let mut v: Value = serde_json::from_str(&row()).unwrap();
        v["tag"] = tag;
        let why = AdapterRow::parse(&answer(Some(&v.to_string())))
            .expect_err("an empty tag read")
            .to_string();
        assert!(why.contains("tag"), "{why}");
    }
}

#[test]
fn an_adapter_row_with_a_tag_of_whitespace_does_not_read() {
    for tag in [" ", "   ", "\t"] {
        let mut v: Value = serde_json::from_str(&row()).unwrap();
        v["tag"] = json!(tag);
        let why = AdapterRow::parse(&answer(Some(&v.to_string())))
            .expect_err("a tag of whitespace read")
            .to_string();
        assert!(why.contains("names no tag"), "{tag:?}: {why}");
    }
}
