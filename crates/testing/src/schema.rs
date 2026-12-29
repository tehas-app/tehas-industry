//! A check of a JSON value against a JSON Schema, for the tests that hold
//! what industry prints to the schemas in `api/`. It reads the keywords
//! those schemas use and refuses any other, so a schema never passes on a
//! keyword the check skipped.

use serde_json::{Map, Value};

/// The keywords [`check`] reads. Those that only annotate are taken and
/// ignored.
const KNOWN: &[&str] = &[
    "$schema",
    "$id",
    "$defs",
    "$ref",
    "title",
    "description",
    "type",
    "const",
    "enum",
    "required",
    "properties",
    "additionalProperties",
    "items",
    "maxItems",
    "minimum",
    "pattern",
];

/// Whether `value` is valid under `schema`: every place it is not, one line
/// each, with its JSON pointer. `$ref` reads only `#/$defs/<name>` of the
/// same schema.
pub fn check(schema: &Value, value: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    at(schema, schema, value, "", &mut errors);
    errors
}

fn at(root: &Value, schema: &Value, value: &Value, path: &str, errors: &mut Vec<String>) {
    let Some(s) = schema.as_object() else {
        if schema != &Value::Bool(true) {
            errors.push(format!(
                "{path}: the schema here is not an object: {schema}"
            ));
        }
        return;
    };
    for key in s.keys() {
        if !KNOWN.contains(&key.as_str()) {
            errors.push(format!(
                "{path}: the check does not read the keyword {key:?}"
            ));
        }
    }
    if let Some(r) = s.get("$ref") {
        let target = r
            .as_str()
            .and_then(|r| r.strip_prefix("#/$defs/"))
            .and_then(|name| root.get("$defs")?.get(name));
        match target {
            Some(t) => at(root, t, value, path, errors),
            None => errors.push(format!("{path}: no definition for $ref {r}")),
        }
    }
    if let Some(t) = s.get("type") {
        let kinds: Vec<&str> = match t {
            Value::String(k) => vec![k.as_str()],
            Value::Array(ks) => ks.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        if !kinds.iter().any(|k| is(k, value)) {
            errors.push(format!("{path}: {value} is not of type {t}"));
            return;
        }
    }
    if let Some(c) = s.get("const")
        && c != value
    {
        errors.push(format!("{path}: {value} is not {c}"));
    }
    if let Some(Value::Array(options)) = s.get("enum")
        && !options.contains(value)
    {
        errors.push(format!("{path}: {value} is not one of {options:?}"));
    }
    if let Some(min) = s.get("minimum").and_then(Value::as_f64)
        && value.as_f64().is_some_and(|v| v < min)
    {
        errors.push(format!("{path}: {value} is under {min}"));
    }
    if let (Some(max), Some(items)) = (s.get("maxItems"), value.as_array())
        && max.as_u64().is_none_or(|max| items.len() as u64 > max)
    {
        errors.push(format!("{path}: {} items are over {max}", items.len()));
    }
    if let (Some(p), Some(text)) = (s.get("pattern"), value.as_str()) {
        match p.as_str().map(regex::Regex::new) {
            Some(Ok(p)) if p.is_match(text) => {}
            Some(Ok(_)) => errors.push(format!("{path}: {value} is not like {p}")),
            _ => errors.push(format!("{path}: the check does not read the pattern {p}")),
        }
    }
    if let Value::Object(o) = value {
        object(root, s, o, path, errors);
    }
    if let (Value::Array(items), Some(each)) = (value, s.get("items")) {
        for (i, item) in items.iter().enumerate() {
            at(root, each, item, &format!("{path}/{i}"), errors);
        }
    }
}

fn object(
    root: &Value,
    s: &Map<String, Value>,
    o: &Map<String, Value>,
    path: &str,
    errors: &mut Vec<String>,
) {
    for name in s
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(name) = name.as_str()
            && !o.contains_key(name)
        {
            errors.push(format!("{path}: lacks the required {name:?}"));
        }
    }
    let props = s.get("properties").and_then(Value::as_object);
    for (name, v) in o {
        let here = format!("{path}/{name}");
        match (
            props.and_then(|p| p.get(name)),
            s.get("additionalProperties"),
        ) {
            (Some(p), _) => at(root, p, v, &here, errors),
            (None, Some(Value::Bool(false))) => {
                errors.push(format!("{here}: a field the schema does not name"));
            }
            (None, Some(extra)) => at(root, extra, v, &here, errors),
            (None, None) => {}
        }
    }
}

/// JSON Schema's `type` names: an integer is a number with no fraction.
fn is(kind: &str, v: &Value) -> bool {
    match kind {
        "null" => v.is_null(),
        "boolean" => v.is_boolean(),
        "string" => v.is_string(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        "number" => v.is_number(),
        "integer" => v.is_i64() || v.is_u64(),
        _ => false,
    }
}
