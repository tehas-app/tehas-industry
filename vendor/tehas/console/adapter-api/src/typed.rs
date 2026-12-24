//! The typed values of a call, in the profile's items (10.2): a port
//! method's arguments and its answer cross as the ports' own serde shapes,
//! written into the strict CBOR subset of `frame` (integers, booleans,
//! null, bytes, text, lists and maps with text keys) and read back the same
//! way at the other end. One rule for every method, so the caller's site
//! and the host's side cannot drift apart method by method.
//!
//! What the subset cannot carry is refused, never bent into a value: a
//! float, a map whose key is not text, or an integer past `i64`.

use std::fmt;

use serde::de::{self, DeserializeOwned, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use tehas_ports as p;

use crate::frame::Item;

impl Serialize for Item {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Item::Int(n) => s.serialize_i64(*n),
            Item::Bool(b) => s.serialize_bool(*b),
            Item::Null => s.serialize_unit(),
            Item::Bytes(b) => s.serialize_bytes(b),
            Item::Text(t) => s.serialize_str(t),
            Item::List(items) => {
                let mut seq = s.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Item::Map(entries) => {
                let mut map = s.serialize_map(Some(entries.len()))?;
                for (k, v) in entries {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}

/// Reads any serde value into the subset's items.
struct Items;

impl<'de> Visitor<'de> for Items {
    type Value = Item;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a value of the profile's CBOR subset")
    }

    fn visit_bool<E: de::Error>(self, b: bool) -> Result<Item, E> {
        Ok(Item::Bool(b))
    }

    fn visit_i64<E: de::Error>(self, n: i64) -> Result<Item, E> {
        Ok(Item::Int(n))
    }

    fn visit_u64<E: de::Error>(self, n: u64) -> Result<Item, E> {
        i64::try_from(n)
            .map(Item::Int)
            .map_err(|_| E::custom("an integer past the profile's range"))
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Item, E> {
        Err(E::custom("the profile carries no floats"))
    }

    fn visit_str<E: de::Error>(self, t: &str) -> Result<Item, E> {
        Ok(Item::Text(t.to_string()))
    }

    fn visit_string<E: de::Error>(self, t: String) -> Result<Item, E> {
        Ok(Item::Text(t))
    }

    fn visit_bytes<E: de::Error>(self, b: &[u8]) -> Result<Item, E> {
        Ok(Item::Bytes(b.to_vec()))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Item, E> {
        Ok(Item::Null)
    }

    fn visit_none<E: de::Error>(self) -> Result<Item, E> {
        Ok(Item::Null)
    }

    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Item, D::Error> {
        d.deserialize_any(Items)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Item, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element::<Item>()? {
            items.push(item);
        }
        Ok(Item::List(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Item, A::Error> {
        let mut entries = Vec::new();
        while let Some((k, v)) = map.next_entry::<String, Item>()? {
            entries.push((k, v));
        }
        Ok(Item::Map(entries))
    }
}

impl<'de> Deserialize<'de> for Item {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Item, D::Error> {
        d.deserialize_any(Items)
    }
}

/// A typed value as the profile's item, or why it cannot be one.
pub fn encode<T: Serialize + ?Sized>(value: &T) -> Result<Item, String> {
    let json = serde_json::to_value(value).map_err(|e| e.to_string())?;
    serde_json::from_value(json).map_err(|e| e.to_string())
}

/// The typed value an item holds, or why it holds none.
pub fn decode<T: DeserializeOwned>(item: &Item) -> Result<T, String> {
    let json = serde_json::to_value(item).map_err(|e| e.to_string())?;
    serde_json::from_value(json).map_err(|e| e.to_string())
}

/// A caller's name read back as the ports' `Caller`, a `&'static str`:
/// each name is kept once, and at most 64 of them, so a peer that
/// names a new caller on every call holds a bounded few bytes. Past
/// that, and for an empty name or one over 64 bytes, the caller is
/// `"caller"`.
pub fn caller(name: &str) -> p::Caller {
    static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = names.iter().find(|n| **n == name) {
        return p::Caller::new(known);
    }
    if names.len() >= 64 || name.is_empty() || name.len() > 64 {
        return p::Caller::new("caller");
    }
    let kept: &'static str = Box::leak(name.to_string().into_boxed_str());
    names.push(kept);
    p::Caller::new(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ports_value_crosses_and_comes_back_whole() {
        let step = tehas_ports::Step {
            note: Some("hello".into()),
            ..Default::default()
        };
        let item = encode(&step).expect("a step is in the subset");
        assert_eq!(decode::<tehas_ports::Step>(&item), Ok(step));
        let got: tehas_ports::Got<u64> =
            Err(tehas_ports::Outcome::Conflict(tehas_ports::Lost::Gone));
        let item = encode(&got).expect("an outcome is in the subset");
        assert_eq!(decode::<tehas_ports::Got<u64>>(&item), Ok(got));
    }

    /// What the code host's additions carry on the wire crosses whole:
    /// the merge ways, the arguments of `merge-as`, a subject or none, and
    /// its answer, a branch or none, and the arguments of `set-draft` and
    /// `diff`. A name that is no branch does not read as none.
    #[test]
    fn the_code_hosts_additions_cross_and_come_back_whole() {
        use tehas_ports as p;
        let mut ways = p::MergeWays::new();
        (ways.merge, ways.rebase) = (true, true);
        let got: p::Got<p::MergeWays> = Ok(ways);
        let item = encode(&got).expect("the merge ways are in the subset");
        assert_eq!(decode::<p::Got<p::MergeWays>>(&item), Ok(got));
        let no = p::ChangeNo::new(50).expect("a number");
        let head = p::CommitId::new("a".repeat(40)).expect("a commit");
        let base = p::Branch::new("main").expect("a branch");
        for subject in [Some("Land the work".to_string()), None] {
            let args = (
                no,
                head.clone(),
                base.clone(),
                p::MergeHow::Squash,
                subject,
                true,
            );
            let item = encode(&args).expect("merge-as's arguments are in the subset");
            type MergeAs = (
                p::ChangeNo,
                p::CommitId,
                p::Branch,
                p::MergeHow,
                Option<String>,
                bool,
            );
            assert_eq!(decode::<MergeAs>(&item), Ok(args));
        }
        type Left = p::Got<Option<p::Branch>>;
        let named: Left = Ok(Some(p::Branch::new("work").expect("a branch")));
        let none: Left = Ok(None);
        for answer in [named, none] {
            let item = encode(&answer).expect("merge-as's answer is in the subset");
            assert_eq!(decode::<Left>(&item), Ok(answer));
        }
        let bad: p::Got<&str> = Ok("a branch");
        assert!(decode::<Left>(&encode(&bad).expect("a text")).is_err());
        let item = encode(&(no, true)).expect("set-draft's arguments");
        assert_eq!(decode::<(p::ChangeNo, bool)>(&item), Ok((no, true)));
        let item = encode(&(no, 4096_u64)).expect("diff's arguments");
        assert_eq!(decode::<(p::ChangeNo, u64)>(&item), Ok((no, 4096)));
    }

    #[test]
    fn what_the_subset_cannot_carry_is_refused() {
        assert!(encode(&1.5_f64).is_err());
        assert!(encode(&u64::MAX).is_err());
        assert!(decode::<u32>(&Item::Text("7".into())).is_err());
    }
}
