//! RFC 6901 (JSON Pointer) over `Json`: the path the data model updates
//! arrive as. An empty pointer names the whole document; a pointer else
//! starts with a slash and steps token by token, `~1` unescaping to `/`
//! and `~0` to `~` (in that order, so `~01` becomes `~1`).

use crate::json::Json;

/// Why a pointer did not land on the data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PointerError {
    /// A token names a key or an index the data does not have.
    Missing(String),
    /// A token names a child of something that is neither object nor array.
    NotContainer(String),
}

impl std::fmt::Display for PointerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PointerError::Missing(path) => write!(f, "no value at {path}"),
            PointerError::NotContainer(path) => {
                write!(f, "{path} runs through something that is not a container")
            }
        }
    }
}

impl std::error::Error for PointerError {}

/// The tokens of a pointer, unescaped. A pointer that does not start with
/// a slash (and is not empty) is not one.
fn tokens(pointer: &str) -> Option<Vec<String>> {
    if pointer.is_empty() {
        return Some(Vec::new());
    }
    let rest = pointer.strip_prefix('/')?;
    Some(
        rest.split('/')
            .map(|token| token.replace("~1", "/").replace("~0", "~"))
            .collect(),
    )
}

/// The index of an array element, if the token is one: `0` or
/// `[1-9][0-9]*`, as RFC 6901 has it, so `+1` and `01` name no element.
fn index(token: &str) -> Option<usize> {
    let first = *token.as_bytes().first()?;
    if !first.is_ascii_digit() || (token.len() > 1 && first == b'0') {
        return None;
    }
    token.parse::<usize>().ok()
}

/// The value a pointer names, if the data has it. The reader sets and
/// removes through pointers and reads through the datum's own keys, so
/// the lookup stands with the tests until a consumer asks for it.
#[cfg(test)]
pub(crate) fn lookup<'a>(data: &'a Json, pointer: &str) -> Option<&'a Json> {
    let mut current = data;
    for token in tokens(pointer)? {
        current = match current {
            Json::Object(object) => object.get(&token)?,
            Json::Array(items) => items.get(index(&token)?)?,
            _ => return None,
        };
    }
    Some(current)
}

/// The container the leaf token of `parts` lives in, walking from `data`.
fn parent<'a>(
    data: &'a mut Json,
    parts: &[String],
    pointer: &str,
) -> Result<&'a mut Json, PointerError> {
    let mut current = data;
    for token in parts {
        let next = match current {
            Json::Object(object) => object.get_mut(token),
            Json::Array(items) => index(token).and_then(|at| items.get_mut(at)),
            _ => return Err(PointerError::NotContainer(pointer.to_string())),
        };
        current = next.ok_or_else(|| PointerError::Missing(pointer.to_string()))?;
    }
    Ok(current)
}

/// Set the value a pointer names. Every token above the last must already
/// name a container; a missing one is refused, not built. An array token
/// replaces an element in place; one past the end is refused.
pub(crate) fn set(data: &mut Json, pointer: &str, value: Json) -> Result<(), PointerError> {
    let parts = tokens(pointer).ok_or_else(|| PointerError::Missing(pointer.to_string()))?;
    if parts.is_empty() {
        *data = value;
        return Ok(());
    }
    let (leaf, path) = parts.split_last().expect("non-empty");
    let container = parent(data, path, pointer)?;
    match container {
        Json::Object(object) => {
            object.insert(leaf.clone(), value);
            Ok(())
        }
        Json::Array(items) => {
            let at = index(leaf).ok_or_else(|| PointerError::Missing(pointer.to_string()))?;
            if at < items.len() {
                items[at] = value;
                Ok(())
            } else {
                Err(PointerError::Missing(pointer.to_string()))
            }
        }
        _ => Err(PointerError::NotContainer(pointer.to_string())),
    }
}

/// Remove the value a pointer names. The whole document at once is not a
/// removable key: that removal is the reader's, not the pointer's.
pub(crate) fn remove(data: &mut Json, pointer: &str) -> Result<(), PointerError> {
    let parts = tokens(pointer).ok_or_else(|| PointerError::Missing(pointer.to_string()))?;
    if parts.is_empty() {
        return Err(PointerError::Missing(pointer.to_string()));
    }
    let (leaf, path) = parts.split_last().expect("non-empty");
    let container = parent(data, path, pointer)?;
    match container {
        Json::Object(object) => {
            if object.remove(leaf).is_none() {
                return Err(PointerError::Missing(pointer.to_string()));
            }
            Ok(())
        }
        Json::Array(items) => {
            let at = index(leaf).ok_or_else(|| PointerError::Missing(pointer.to_string()))?;
            if at < items.len() {
                items.remove(at);
                Ok(())
            } else {
                Err(PointerError::Missing(pointer.to_string()))
            }
        }
        _ => Err(PointerError::NotContainer(pointer.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::{PointerError, index, lookup, remove, set};
    use crate::json::Json;

    fn datum(text: &str) -> Json {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn the_whole_document_is_the_empty_pointer() {
        let data = datum(r#"{"a":1}"#);
        assert_eq!(lookup(&data, ""), Some(&data));
    }

    #[test]
    fn a_pointer_steps_through_objects_and_arrays() {
        let data = datum(r#"{"items":[{"n":7}],"~x":"tilde","a/b":"slash"}"#);
        assert_eq!(lookup(&data, "/items/0/n").and_then(Json::as_str), None);
        assert!(matches!(lookup(&data, "/items/0/n"), Some(Json::Number(_))));
        assert_eq!(lookup(&data, "/~0x").and_then(Json::as_str), Some("tilde"));
        assert_eq!(lookup(&data, "/a~1b").and_then(Json::as_str), Some("slash"));
    }

    #[test]
    fn a_pointer_off_the_data_finds_nothing() {
        let data = datum(r#"{"a":{"b":1}}"#);
        assert!(lookup(&data, "/a/c").is_none());
        assert!(lookup(&data, "/a/b/c").is_none());
        assert!(lookup(&data, "a").is_none());
    }

    #[test]
    fn only_a_plain_number_is_an_index_token() {
        assert_eq!(index("0"), Some(0));
        assert_eq!(index("10"), Some(10));
        assert_eq!(index("+1"), None);
        assert_eq!(index("01"), None);
        assert_eq!(index("-1"), None);
        assert_eq!(index(""), None);
        let data = datum(r#"{"items":[1,2]}"#);
        assert!(lookup(&data, "/items/01").is_none());
        assert!(lookup(&data, "/items/+1").is_none());
    }

    #[test]
    fn set_writes_at_the_pointer() {
        let mut data = datum(r#"{"a":{},"items":[1,2]}"#);
        set(&mut data, "/a/key", Json::Bool(true)).unwrap();
        assert!(matches!(lookup(&data, "/a/key"), Some(Json::Bool(true))));
        set(&mut data, "/items/1", Json::Number(9.0)).unwrap();
        assert!(matches!(lookup(&data, "/items/1"), Some(Json::Number(_))));
    }

    #[test]
    fn set_refuses_a_missing_way_and_a_far_index() {
        let mut data = datum(r#"{"items":[1]}"#);
        assert_eq!(
            set(&mut data, "/deep/key", Json::Null),
            Err(PointerError::Missing("/deep/key".to_string()))
        );
        assert_eq!(
            set(&mut data, "/items/5", Json::Null),
            Err(PointerError::Missing("/items/5".to_string()))
        );
    }

    #[test]
    fn remove_takes_the_key_or_the_element() {
        let mut data = datum(r#"{"gone":1,"items":[1,2,3]}"#);
        remove(&mut data, "/gone").unwrap();
        remove(&mut data, "/items/1").unwrap();
        assert!(lookup(&data, "/gone").is_none());
        let list = "items";
        assert_eq!(data.get(list).and_then(Json::as_array).unwrap().len(), 2);
        assert_eq!(
            remove(&mut data, "/gone"),
            Err(PointerError::Missing("/gone".to_string()))
        );
    }

    #[test]
    fn tilde_digits_unescape_in_order_and_the_whole_document_is_only_for_set() {
        // `~01` unescapes to `~1`, not to `/`: the order of the two is
        // the rule of the RFC.
        let data = datum(r#"{"~1":3}"#);
        assert!(matches!(lookup(&data, "/~01"), Some(Json::Number(_))));
        let mut data = datum(r#"{"a":1}"#);
        set(&mut data, "", Json::Number(0.0)).expect("the whole document");
        assert!(matches!(lookup(&data, ""), Some(Json::Number(_))));
        assert!(
            remove(&mut data, "").is_err(),
            "the whole is not a removable key"
        );
    }
}
