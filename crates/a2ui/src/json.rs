//! The data a stream carries, as a type of its own. The reader holds no
//! `serde_json` type across its interface (the R4 rule of the coding
//! standard): a message's data model, its bindings and the properties a
//! catalog defines for a component all come through here.

use std::collections::BTreeMap;

use serde::de::Deserializer;
use serde::ser::{SerializeMap, SerializeSeq, Serializer};
use serde::{Deserialize, Serialize};

/// A JSON datum, the shape the reader keeps and hands out. Numbers are
/// `f64`, which is what a drawing needs of them: an integer above 2^53 is
/// kept as the nearest value an `f64` can hold and is not refused, and a
/// whole number leaves as an integer, so a value that came in as `1.0`
/// leaves as `1`.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&BTreeMap<String, Json>> {
        match self {
            Json::Object(object) => Some(object),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        self.as_object()?.get(key)
    }
}

/// The shapes a datum can have, for the derive. A private wire form,
/// never a name of the crate.
#[derive(Deserialize)]
#[serde(untagged)]
enum Wire {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl From<Wire> for Json {
    fn from(wire: Wire) -> Json {
        match wire {
            Wire::Null => Json::Null,
            Wire::Bool(v) => Json::Bool(v),
            Wire::Number(v) => Json::Number(v),
            Wire::String(v) => Json::String(v),
            Wire::Array(items) => Json::Array(items),
            Wire::Object(object) => Json::Object(object),
        }
    }
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Json, D::Error> {
        Wire::deserialize(d).map(Json::from)
    }
}

impl Serialize for Json {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Json::Null => s.serialize_none(),
            Json::Bool(v) => s.serialize_bool(*v),
            // A number that came in as an integer leaves as one too: the
            // datum cannot tell `1` from `1.0` after the parse, but a
            // drawing handed back `1.0` for `1` has been changed.
            Json::Number(v)
                if v.fract() == 0.0 && *v >= i64::MIN as f64 && *v <= i64::MAX as f64 =>
            {
                s.serialize_i64(*v as i64)
            }
            Json::Number(v) => s.serialize_f64(*v),
            Json::String(v) => s.serialize_str(v),
            Json::Array(items) => {
                let mut seq = s.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Json::Object(object) => {
                let mut map = s.serialize_map(Some(object.len()))?;
                for (key, item) in object {
                    map.serialize_entry(key, item)?;
                }
                map.end()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Json;

    fn datum(text: &str) -> Json {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_datum_survives_the_round() {
        let text = r#"{"a":[1,"two",true,null,{"b":-2.5}],"c":{},"d":[]}"#;
        let parsed = datum(text);
        assert_eq!(serde_json::to_string(&parsed).unwrap(), text);
    }

    #[test]
    fn f64_holds_the_numbers_the_doc_promises() {
        // The nearest f64 is kept, nothing is refused.
        let big: Json = datum("12345678901234567891");
        assert!(
            matches!(big, Json::Number(v) if v == 12345678901234567891_f64),
            "12345678901234567891 did not come back as its nearest f64"
        );
        // After the parse there is no difference between 1 and 1.0, and a
        // whole number leaves as an integer.
        assert_eq!(serde_json::to_string(&datum("1.0")).unwrap(), "1");
    }

    #[test]
    fn an_object_reads_by_key() {
        let parsed = datum(r#"{"@path":"/answer","n":3}"#);
        assert_eq!(parsed.get("@path").and_then(Json::as_str), Some("/answer"));
        assert!(parsed.get("missing").is_none());
    }
}
