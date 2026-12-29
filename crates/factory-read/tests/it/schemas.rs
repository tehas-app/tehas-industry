//! The factory's own schemas of the interface hold our samples and our
//! words.

use std::collections::BTreeMap;

use factory_read::{Kind, Refusal};
use serde_json::{Value, json};
use testing::check;

use crate::samples::{MOST, candidates, root};

/// The schemas by their route or command, `problem` for a refusal.
pub fn schemas() -> BTreeMap<String, Value> {
    let folder = root().join("vendor/tehas/api");
    let Ok(files) = std::fs::read_dir(folder) else {
        return BTreeMap::new();
    };
    files
        .filter_map(|f| {
            let path = f.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            let name = name.strip_suffix(".schema.json")?.to_owned();
            if !name.starts_with("read-") {
                return None;
            }
            Some((
                name,
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap(),
            ))
        })
        .collect()
}

/// The fields of `value` that `schema` does not name. A check alone passes
/// them where the schema leaves the object open.
fn unnamed(schema: &Value, value: &Value, at: &str, found: &mut Vec<String>) {
    for (key, inner) in value.as_object().into_iter().flatten() {
        let at = format!("{at}/{key}");
        match schema["properties"].get(key) {
            Some(s) => unnamed(s, inner, &at, found),
            None => found.push(at),
        }
    }
    for inner in value.as_array().into_iter().flatten() {
        unnamed(&schema["items"], inner, at, found);
    }
}

#[test]
fn every_sample_passes_its_schema_and_every_schema_has_one() {
    let mut schemas_left = schemas();
    let all = schemas();
    for (name, sample) in candidates() {
        let schema = match name.split_once('.').unwrap().0 {
            "refusal" => "read-problem".to_owned(),
            command if command.starts_with("read-") => command.to_owned(),
            route => format!("read-{route}"),
        };
        let errors = check(&all[&schema], &sample["answer"]);
        assert!(errors.is_empty(), "{name}: {errors:#?}");
        let mut none = Vec::new();
        unnamed(&all[&schema], &sample["answer"], "", &mut none);
        assert!(none.is_empty(), "{name}: the schema names no {none:?}");
        schemas_left.remove(&schema);
    }
    assert!(
        schemas_left.is_empty(),
        "no sample: {:?}",
        schemas_left.keys()
    );
}

#[test]
fn our_words_of_a_refusal_are_the_schemas() {
    let schema = &schemas()["read-problem"];
    let words = |at: &str| -> Vec<Value> {
        let words = schema.pointer(at).and_then(Value::as_array);
        words.unwrap_or_else(|| panic!("no words at {at}")).clone()
    };
    let ours: Vec<Value> = Kind::KNOWN
        .iter()
        .map(|k| json!(format!("urn:tehas:factory:{}", k.word())))
        .collect();
    assert_eq!(ours, words("/properties/type/enum"));

    let read = |member: &str, value: Value| {
        let mut body = json!({"type": "urn:tehas:factory:busy", "title": "t", "status": 503});
        body[member] = value;
        Refusal::read(503, body.to_string().as_bytes(), MOST)
    };
    for right in words("/properties/right/enum") {
        assert_eq!(json!(read("right", right.clone()).right), right);
    }
    for source in words("/properties/source/enum") {
        assert_eq!(json!(read("source", source.clone()).source), source);
    }
    let logs = words("/properties/logs/items/enum");
    assert_eq!(json!(read("logs", json!(logs)).logs), json!(logs));
}
