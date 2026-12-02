//! A part's view list, held to its schema and sample in `api/`: the sample
//! is valid, the typed reader round-trips it, and schema and reader refuse
//! what is not the list (`workshop::view_list`).

use serde_json::{Value, json};
use testing::schema::check;
use workshop::view_list::{Audience, LIST, PlaceKind, SourceKind, ViewList};

const SCHEMA: &str = include_str!("../../../../api/view-list.schema.json");
const SAMPLE: &str = include_str!("../../../../api/view-list.sample.json");

fn json(text: &str) -> Value {
    serde_json::from_str(text).expect("JSON")
}

fn valid(v: &Value) {
    let errors = check(&json(SCHEMA), v);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn the_sample_is_valid() {
    valid(&json(SAMPLE));
    assert_eq!(json(SAMPLE)["list"], LIST);
}

/// The check is not one that passes everything: a field the schema does not
/// name, another version, a missing field and a place kind outside the
/// closed set each fail it.
#[test]
fn the_schema_refuses_what_is_not_the_list() {
    let schema = json(SCHEMA);
    let mut extra = json(SAMPLE);
    extra["views"][0]["new"] = Value::Bool(true);
    let mut other = json(SAMPLE);
    other["list"] = 2.into();
    let mut lacks = json(SAMPLE);
    lacks["views"][0].as_object_mut().unwrap().remove("for");
    let mut kind = json(SAMPLE);
    kind["views"][0]["place"]["kind"] = "sidebar".into();
    let mut audience = json(SAMPLE);
    audience["views"][0]["for"] = "everyone signed in".into();
    for (what, v) in [
        ("extra", extra),
        ("other", other),
        ("lacks", lacks),
        ("kind", kind),
        ("audience", audience),
    ] {
        assert!(!check(&schema, &v).is_empty(), "{what} passed");
    }
}

/// Every field of the sample goes through the typed shape and comes out as
/// it went in.
#[test]
fn the_reader_round_trips_the_sample() {
    let list: ViewList = serde_json::from_str(SAMPLE).expect("a list");
    assert_eq!(list.part, "obeya");
    assert_eq!(list.views[0].place.kind, PlaceKind::FactoryTab);
    assert_eq!(list.views[0].source.kind, SourceKind::Surface);
    assert_eq!(list.views[0].audience, Audience::RepositoryReaders);
    assert_eq!(serde_json::to_value(&list).unwrap(), json(SAMPLE));
}

/// A reader takes only its version and its kinds, naming what it refused.
#[test]
fn a_reader_takes_only_what_it_knows() {
    for other in [0, 2] {
        let mut v = json(SAMPLE);
        v["list"] = other.into();
        let e = serde_json::from_value::<ViewList>(v)
            .unwrap_err()
            .to_string();
        assert!(e.contains(&format!("view-list list {other}")), "{e}");
    }
    for (what, value) in [
        ("kind", json!({"kind": "sidebar", "order": 1})),
        ("audience", json!("everyone signed in")),
    ] {
        let mut v = json(SAMPLE);
        if what == "kind" {
            v["views"][0]["place"] = value;
        } else {
            v["views"][0]["for"] = value;
        }
        let e = serde_json::from_value::<ViewList>(v)
            .unwrap_err()
            .to_string();
        assert!(!e.is_empty(), "{what} read");
    }
}
