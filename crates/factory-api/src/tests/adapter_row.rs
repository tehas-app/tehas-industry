//! The factory's adapter row, the top-level `adapter` of
//! `tehas plugin --json` (#2506): what the read takes as a row, what it
//! says holds none, and what it refuses with a reason. No vendored sample
//! carries the row yet, because the factory change that ships it has not
//! landed, so every answer here is built from the vendored plugin samples
//! with the `adapter` object inserted in code.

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

/// A ready row as tehas prints it, held as its text so that the helpers
/// below name no untyped value in what they take or give back.
fn row() -> String {
    json!({
        "kind": "adapter",
        "tag": "v0.9.0",
        "commit": COMMIT,
        "asset_sha256": ASSET,
        "component_sha256": COMPONENT,
        "state": "ready",
    })
    .to_string()
}

/// What `tehas plugin --json` prints with an adapter row, `adapter` the
/// row's own text: `null` for the field a factory prints empty. `None`
/// leaves the vendored sample as it is, which holds no `adapter` field at
/// all: that is what a factory that reports no row says today.
fn answer(adapter: Option<&str>) -> String {
    let mut v: Value = serde_json::from_str(PLUGIN_SAMPLE).unwrap();
    assert!(
        v.get("adapter").is_none(),
        "the sample holds no adapter row"
    );
    if let Some(a) = adapter {
        v["adapter"] = serde_json::from_str(a).unwrap();
    }
    v.to_string()
}

#[test]
fn the_arguments_are_the_plugin_read_the_kit_lists() {
    assert_eq!(plugin_args(), ["plugin", "--json"]);
}

#[test]
fn the_adapter_row_is_the_top_level_adapter_field() {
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
    // The row is the field of its own, beside `api` and `plugins`: the
    // plugins list says nothing of it, so an answer with no plugins at all
    // reads its row the same.
    let mut empty: Value = serde_json::from_str(PLUGIN_EMPTY).unwrap();
    empty["adapter"] = serde_json::from_str(&row()).unwrap();
    assert_eq!(AdapterRow::parse(&empty.to_string()).unwrap(), Some(got));
    // Bytes read as the text does, the way every typed answer of a factory
    // is taken in.
    let bytes = AdapterRow::read("tehas plugin", answer(Some(&row())).as_bytes())
        .unwrap()
        .unwrap();
    assert_eq!(bytes.tag, "v0.9.0");
}

#[test]
fn no_adapter_field_says_no_row() {
    assert_eq!(AdapterRow::parse(&answer(None)).unwrap(), None);
}

#[test]
fn a_null_adapter_says_no_row() {
    assert_eq!(
        AdapterRow::parse(&answer(Some("null"))).unwrap(),
        None,
        "a null field says the factory reports no adapter"
    );
}

#[test]
fn an_adapter_row_with_an_unknown_state_does_not_read() {
    let why = AdapterRow::parse(&answer(Some(
        &json!({
            "kind": "adapter",
            "tag": "v0.9.0",
            "commit": COMMIT,
            "asset_sha256": ASSET,
            "component_sha256": COMPONENT,
            "state": "booting",
        })
        .to_string(),
    )))
    .expect_err("an unknown state read");
    assert!(why.to_string().contains("booting"), "{why}");
}

#[test]
fn an_adapter_row_with_an_extra_field_does_not_read() {
    let mut extra: Value = serde_json::from_str(&row()).unwrap();
    extra["enabled"] = json!(true);
    let why =
        AdapterRow::parse(&answer(Some(&extra.to_string()))).expect_err("an extra field read");
    assert!(why.to_string().contains("enabled"), "{why}");
}

/// The row type is closed as tehas's own schema is: its kind marker must
/// say `adapter`, and its pin and its digests must be hex of their length.
/// A field the closed type knows but that comes as no string stops the
/// row too.
#[test]
fn a_row_that_is_not_the_adapter_or_is_no_hex_does_not_read() {
    let refused = |change: fn(&mut Value)| {
        let mut v: Value = serde_json::from_str(&row()).unwrap();
        change(&mut v);
        AdapterRow::parse(&answer(Some(&v.to_string())))
            .expect_err("the row read")
            .to_string()
    };
    assert!(refused(|v| v["kind"] = json!("plugin")).contains("kind"));
    assert!(refused(|v| v["commit"] = json!("01234567")).contains("commit"));
    assert!(refused(|v| v["asset_sha256"] = json!(COMMIT)).contains("asset"));
    assert!(refused(|v| v["component_sha256"] = json!(ASSET.to_uppercase())).contains("component"));
    // A field the closed type knows that comes as no string stops the
    // row too: the reason names what tehas printed, which is enough to
    // tell a person the row did not read.
    assert!(refused(|v| v["tag"] = json!(7)).contains("integer"));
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
    // And an answer with no field is no row, read whole.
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
        "tehas plugin: unreadable factory answer: expected ident at line 1 column 2"
    );
    let mut off: Value = serde_json::from_str(&row()).unwrap();
    off["state"] = json!("off");
    let a = answers(0, &answer(Some(&off.to_string())));
    let words = now(Factory::new(&a, "acme-web").plugin_read())
        .expect_err("an unknown state read")
        .to_string();
    assert!(
        words.starts_with(
            "tehas plugin: unreadable factory answer: unknown variant `off`, expected `ready` or `refused`"
        ),
        "{words}"
    );
    assert_eq!(words.matches("tehas plugin").count(), 1, "{words}");
}

/// A row that names no tag does not read: the tag is what a person reads
/// of the row, and an empty one says nothing.
#[test]
fn an_adapter_row_with_an_empty_tag_does_not_read() {
    let mut v: Value = serde_json::from_str(&row()).unwrap();
    v["tag"] = json!("");
    let why = AdapterRow::parse(&answer(Some(&v.to_string())))
        .expect_err("an empty tag read")
        .to_string();
    assert!(why.contains("tag"), "{why}");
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
