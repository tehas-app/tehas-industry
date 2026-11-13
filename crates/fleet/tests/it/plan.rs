//! The canonical plan bytes: one serialiser, a fixed key order, absent
//! equal to empty, and a golden fixture that fails loudly on any change.

use fleet::hex::hex;
use fleet::keys::Key;
use fleet::plan::{Factory, Move, Plan, canonical};
use fleet::ticket;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

/// The plan the fixtures were made from; `tests/fixtures/SOURCE` names it.
fn fixture_plan() -> Plan {
    Plan {
        industry: "tehas".to_owned(),
        settings: Some("0123456789abcdef0123456789abcdef01234567".to_owned()),
        release: Some(Move {
            from: "v0.9.2".to_owned(),
            to: "v0.9.3".to_owned(),
        }),
        factories: vec![
            Factory {
                name: "tehas".to_owned(),
                from: "v0.24.0".to_owned(),
                to: "v0.25.0".to_owned(),
            },
            Factory {
                name: "acme-web".to_owned(),
                from: "v0.24.0".to_owned(),
                to: "v0.25.0".to_owned(),
            },
        ],
    }
}

/// The fixture key: the bytes 0 to 31.
fn fixture_key() -> Key {
    let bytes: Vec<u8> = (0u8..32).collect();
    Key::from_bytes(&bytes).unwrap()
}

#[test]
fn the_canonical_bytes_are_the_golden_fixture() {
    let want = std::fs::read(format!("{FIXTURES}/plan.bin")).unwrap();
    let got = canonical(&fixture_plan());
    assert_eq!(
        got,
        want,
        "the serialiser changed: got {}",
        String::from_utf8_lossy(&got)
    );
}

#[test]
fn the_tag_over_the_golden_bytes_is_the_golden_hex() {
    let bytes = std::fs::read(format!("{FIXTURES}/plan.bin")).unwrap();
    let want = std::fs::read_to_string(format!("{FIXTURES}/plan.hex")).unwrap();
    assert_eq!(hex(&ticket::tag(&fixture_key(), &bytes)), want.trim());
}

#[test]
fn one_plan_gives_the_same_bytes_every_time() {
    let plan = fixture_plan();
    let first = canonical(&plan);
    for _ in 0..10 {
        assert_eq!(canonical(&plan.clone()), first);
    }
}

#[test]
fn the_keys_come_in_the_declared_order() {
    let text = String::from_utf8(canonical(&fixture_plan())).unwrap();
    let at = |k: &str| text.find(&format!("\"{k}\":")).unwrap();
    assert_eq!(at("format"), 1);
    assert!(at("format") < at("industry"));
    assert!(at("industry") < at("settings"));
    assert!(at("settings") < at("release"));
    assert!(at("release") < at("factories"));
    let tehas = text.find("{\"name\":\"tehas\",\"from\":\"v0.24.0\",\"to\":\"v0.25.0\"}");
    let acme = text.find("{\"name\":\"acme-web\"");
    assert!(tehas.unwrap() < acme.unwrap(), "{text}");
}

#[test]
fn an_absent_field_and_an_empty_one_give_the_same_bytes() {
    let absent = Plan {
        industry: "tehas".to_owned(),
        settings: None,
        release: None,
        factories: vec![],
    };
    let empty = Plan {
        settings: Some(String::new()),
        release: Some(Move::default()),
        ..absent.clone()
    };
    assert_eq!(canonical(&absent), canonical(&empty));
    assert_eq!(
        String::from_utf8(canonical(&absent)).unwrap(),
        r#"{"format":1,"industry":"tehas","settings":"","release":{"from":"","to":""},"factories":[]}"#
    );
}

#[test]
fn text_is_escaped_so_it_cannot_add_a_field() {
    let plan = Plan {
        industry: "tehas\",\"settings\":\"x".to_owned(),
        ..Plan::default()
    };
    let text = String::from_utf8(canonical(&plan)).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["industry"], "tehas\",\"settings\":\"x");
    assert_eq!(v["settings"], "");
}

#[test]
fn the_bytes_are_json_with_every_field() {
    let v: serde_json::Value = serde_json::from_slice(&canonical(&fixture_plan())).unwrap();
    assert_eq!(v["format"], 1);
    assert_eq!(v["release"]["to"], "v0.9.3");
    assert_eq!(v["factories"][1]["name"], "acme-web");
}
