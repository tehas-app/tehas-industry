//! `tehas state check --json`: the arguments, and what reads as a store that
//! checked. tehas's sample is read as tehas prints it.

use crate::store::{StoreCheck, store_check_args};

const SAMPLE: &str = include_str!("../../../../vendor/tehas/api/state-check.sample.json");

#[test]
fn the_arguments_ask_for_the_object() {
    assert_eq!(store_check_args(), ["state", "check", "--json"]);
}

#[test]
fn tehas_sample_reads() {
    let s = StoreCheck::parse(SAMPLE).unwrap();
    assert!(s.schema >= 1);
    assert!(!s.rows.is_empty());
}

#[test]
fn a_store_that_checked_reads_its_schema_and_rows() {
    let s = StoreCheck::read(
        "tehas state check --json",
        br#"{"api":1,"verb":"check","ok":true,"schema":9,"integrity":"ok","rows":{"issues":3,"meta":6}}
"#,
    )
    .unwrap();
    assert_eq!(s.schema, 9);
    assert_eq!(s.rows.get("issues"), Some(&3));
    assert_eq!(s.rows.get("meta"), Some(&6));
}

/// tehas prints no object for a store that fails its check, so an object
/// that says otherwise is not a store that checked.
#[test]
fn anything_but_a_store_that_checked_is_refused() {
    let good = r#"{"api":1,"verb":"check","ok":true,"schema":9,"integrity":"ok","rows":{"a":1}}"#;
    for (bad, why) in [
        (good.replace(r#""api":1"#, r#""api":2"#), "api 2"),
        (
            good.replace(r#""verb":"check""#, r#""verb":"copy""#),
            "another verb",
        ),
        (good.replace(r#""ok":true"#, r#""ok":false"#), "not ok"),
        (
            good.replace(r#""integrity":"ok""#, r#""integrity":"page 3 is corrupt""#),
            "integrity failed",
        ),
        (good.replace(r#""schema":9,"#, ""), "no schema"),
        (good.replace(r#","rows":{"a":1}"#, ""), "no rows"),
        (good.replace(r#""a":1"#, r#""a":-1"#), "a negative count"),
        (String::new(), "nothing"),
    ] {
        assert!(StoreCheck::parse(&bad).is_err(), "{why}: {bad}");
    }
    let err = StoreCheck::read("tehas state check --json", b"").unwrap_err();
    assert!(err.starts_with("tehas state check --json: "), "{err}");
}
