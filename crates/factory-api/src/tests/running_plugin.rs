//! Which plugins a factory's `tehas plugin --json` says are in force, read
//! from the kit's own samples.

use crate::{PluginStand, RunningPlugin};

const READY: &str = include_str!("../../../../vendor/tehas/api/plugin.ready.json");
const OFF: &str = include_str!("../../../../vendor/tehas/api/plugin.off.json");
const REFUSED: &str = include_str!("../../../../vendor/tehas/api/plugin.refused.json");
const UNBUILT: &str = include_str!("../../../../vendor/tehas/api/plugin.sample.json");
const ADAPTER: &str = include_str!("../../../../vendor/tehas/api/plugin.adapter.json");

#[test]
fn a_ready_plugin_is_in_force_with_its_commit_and_its_grants() {
    let got = RunningPlugin::parse(READY).unwrap();
    let [plugin] = &got[..] else {
        panic!("{got:?}");
    };
    let answer: serde_json::Value = serde_json::from_str(READY).unwrap();
    let row = &answer["plugins"][0];
    assert_eq!(row["name"], plugin.name);
    assert_eq!(row["url"], plugin.repo);
    assert_eq!(row["commit"], plugin.commit);
    assert_eq!(row["grants"], serde_json::json!(plugin.grants));
}

#[test]
fn no_other_plugin_is_and_the_adapter_never() {
    for answer in [REFUSED, UNBUILT, ADAPTER] {
        let in_force = RunningPlugin::parse(answer).unwrap();
        assert!(in_force.iter().all(|p| p.off), "{in_force:?}");
    }
}

/// A move switches it off and leaves its code there.
#[test]
fn a_plugin_that_is_switched_off_is_in_force_and_says_so() {
    let of = |answer| RunningPlugin::parse(answer).unwrap().remove(0);
    assert!(of(OFF).off);
    assert!(!of(READY).off);
}

#[test]
fn a_plugin_that_is_not_ready_stands_with_the_factorys_reason_in_one_line() {
    let of = |answer: &str| PluginStand::parse(answer).unwrap();
    let [ready] = &of(READY)[..] else {
        panic!("one plugin, and no adapter");
    };
    assert_eq!(ready.why, None);
    let why = of(REFUSED).remove(0).why;
    assert_eq!(why.as_deref(), Some("the grants are for another commit"));
    let mut answer: serde_json::Value = serde_json::from_str(REFUSED).unwrap();
    answer["plugins"][0]["refusal"] = serde_json::json!("no\nall is well");
    let why = of(&answer.to_string()).remove(0).why;
    assert_eq!(why.as_deref(), Some("no all is well"));
    answer["plugins"][0]["refusal"] = serde_json::Value::Null;
    assert!(of(&answer.to_string()).remove(0).why.is_some());
}

/// A plugin that came in an annex has no address, and no entry names it.
#[test]
fn a_plugin_that_an_annex_brought_is_passed_over() {
    let mut answer: serde_json::Value = serde_json::from_str(READY).unwrap();
    let row = &mut answer["plugins"][0];
    row["annex"] = serde_json::json!("sample");
    row["url"] = serde_json::Value::Null;
    let answer = answer.to_string();
    assert_eq!(RunningPlugin::parse(&answer).unwrap(), []);
    assert_eq!(PluginStand::parse(&answer).unwrap(), []);
}

/// What is in force decides what stays, so half an answer is none.
#[test]
fn an_answer_that_lacks_a_field_of_a_ready_plugin_does_not_read() {
    for field in ["name", "url", "commit", "grants"] {
        let mut answer: serde_json::Value = serde_json::from_str(READY).unwrap();
        answer["plugins"][0].as_object_mut().unwrap().remove(field);
        assert!(
            RunningPlugin::parse(&answer.to_string()).is_err(),
            "{field}"
        );
    }
    for (field, bad) in [
        ("commit", serde_json::json!("v1.2.0")),
        ("grants", serde_json::json!(["view\nit is fine"])),
    ] {
        let mut answer: serde_json::Value = serde_json::from_str(READY).unwrap();
        answer["plugins"][0][field] = bad;
        assert!(
            RunningPlugin::parse(&answer.to_string()).is_err(),
            "{field}"
        );
    }
}
