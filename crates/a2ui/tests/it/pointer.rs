//! The pointer as the crate hands it out: lookup, set and remove over
//! `Json`, with the `~0` and `~1` unescaping of RFC 6901.

use a2ui::{Json, lookup, remove, set};

fn datum(text: &str) -> Json {
    serde_json::from_str(text).expect("the test datum parses")
}

#[test]
fn the_empty_pointer_names_the_whole_document() {
    let data = datum(r#"{"a":1}"#);
    assert_eq!(lookup(&data, ""), Some(&data));
}

#[test]
fn tokens_unescape_after_the_slash_rule() {
    let data = datum(r#"{"~x":1,"a/b":2,"~1":3,"c~d":4}"#);
    assert!(matches!(lookup(&data, "/~0x"), Some(Json::Number(_))));
    assert!(matches!(lookup(&data, "/a~1b"), Some(Json::Number(_))));
    // `~01` unescapes to `~1`, not to `/`: the order of the two is the
    // rule of the RFC.
    assert!(matches!(lookup(&data, "/~01"), Some(Json::Number(_))));
    assert!(matches!(lookup(&data, "/c~d"), Some(Json::Number(_))));
}

#[test]
fn a_pointer_steps_into_arrays_and_off_the_data_finds_nothing() {
    let data = datum(r#"{"items":[{"n":7}],"a":1}"#);
    assert!(matches!(lookup(&data, "/items/0/n"), Some(Json::Number(_))));
    assert!(lookup(&data, "/items/1/n").is_none());
    assert!(lookup(&data, "/a/b").is_none());
    assert!(lookup(&data, "a").is_none());
}

#[test]
fn set_writes_at_a_place_that_exists() {
    let mut data = datum(r#"{"a":{},"items":[1,2]}"#);
    set(&mut data, "/a/key", Json::Bool(true)).expect("a key of an object");
    assert!(matches!(lookup(&data, "/a/key"), Some(Json::Bool(true))));
    set(&mut data, "/items/1", Json::Number(9.0)).expect("an element in place");
    assert!(matches!(lookup(&data, "/items/1"), Some(Json::Number(v)) if *v == 9.0));
    set(&mut data, "", Json::Number(0.0)).expect("the whole document");
    assert!(matches!(lookup(&data, ""), Some(Json::Number(_))));
}

#[test]
fn set_refuses_a_missing_way_and_a_far_index() {
    let mut data = datum(r#"{"items":[1]}"#);
    assert!(set(&mut data, "/deep/key", Json::Null).is_err());
    assert!(set(&mut data, "/items/3", Json::Null).is_err());
    assert!(set(&mut data, "/items/x", Json::Null).is_err());
}

#[test]
fn remove_takes_a_key_or_an_element_and_nothing_else() {
    let mut data = datum(r#"{"gone":1,"items":[1,2,3]}"#);
    remove(&mut data, "/gone").expect("a key");
    remove(&mut data, "/items/1").expect("an element");
    assert!(lookup(&data, "/gone").is_none());
    let list = "items";
    assert_eq!(data.get(list).and_then(Json::as_array).unwrap().len(), 2);
    assert!(remove(&mut data, "/gone").is_err());
    assert!(remove(&mut data, "/items/9").is_err());
    assert!(
        remove(&mut data, "").is_err(),
        "the whole is not a removable key"
    );
}
