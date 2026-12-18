//! The board: the one place the listener reads the body of a factory's
//! `POST` to the persisted document of the entry (tehas-app/tehas-industry#3096).
//! The host of the factory composes the body already — `query`,
//! `operationName` and `variables`, the release's queries among them —
//! and the entry of [`super::board`] names each released text by its
//! sha256. What stands is forwarded byte for byte as it was read, with
//! the factory's minted token; what does not is refused with `403` and
//! the fixed word `board`, whose reason holds no value of the request.
//! Nothing of a body is ever written to a record or a log: the bytes are
//! read to be judged, never to be kept.

use bytes::Bytes;
use http_body_util::{BodyExt, Limited};
use hyper::body::Incoming;
use hyper::{Method, StatusCode};
use serde::Deserialize;
use serde::de::{Error as _, MapAccess, SeqAccess, Visitor};
use sha2::{Digest, Sha256};
use tehas_ports::Search;

use super::{Failure, Reach};

/// The word of every refusal of the board, beside the `403`.
pub(crate) const BOARD: &str = "board";

/// The bound of a board body: what does not fit is refused unread. The
/// figure of the issue's paper, and the one place that names it.
const BODY_MAX: usize = 64 * 1024;

/// The one refusal of the board: its reason is fixed words and holds no
/// value of the request, whatever the shape that brought it.
const REFUSED: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    BOARD,
    "the body is not one released query of the entry on the factory's own project",
);

/// Whether a request is the board's own: a `POST` to the path the entry
/// names for its persisted document, on the origin the entry names for
/// it, at a listener that read the entry's operations. The judge needs
/// no body: what the body is, [`read`] says.
pub(crate) fn stands(reach: &Reach, method: &Method, host: &str, path: &str) -> bool {
    *method == Method::POST
        && reach.operations.is_some()
        && reach.table.as_ref().is_some_and(|table| {
            table.persisted.as_ref().is_some_and(|persisted| {
                persisted.path == path
                    && reach
                        .entry_origins
                        .as_ref()
                        .and_then(|origins| origins.get(host))
                        .is_some_and(|id| *id == persisted.origin)
            })
        })
}

/// The read and judged body of one board request, or the one refusal:
/// the address takes no query; the body is one JSON object with `query`,
/// `operationName` and `variables` each there exactly once and nothing
/// beside; `operationName` is a name of the entry and the sha256 of the
/// text is the entry's for it; `query` is the first word of the text;
/// and every variable holds the factory's own project alone, a search
/// held to it by the reach's own rule. On the green path the bytes go
/// out exactly as they were read.
pub(crate) async fn read(
    body: Incoming,
    query: Option<&str>,
    repo: &str,
    reach: &Reach,
) -> Result<Bytes, Failure> {
    // The persisted document stands at its address alone: no query.
    if query.is_some() {
        return Err(REFUSED);
    }
    let operations = reach.operations.as_ref().ok_or(REFUSED)?;
    let search = reach
        .table
        .as_ref()
        .and_then(|table| table.search.as_ref())
        .ok_or(REFUSED)?;
    let (owner, name) = repo.split_once('/').ok_or(REFUSED)?;
    // The body is read once, within the bound: what does not fit leaves
    // nothing behind, since the reader of it never keeps what it drops.
    let bytes = Limited::new(body, BODY_MAX)
        .collect()
        .await
        .map_err(|_| REFUSED)?
        .to_bytes();
    let Ok(call) = serde_json::from_slice::<Call>(&bytes) else {
        return Err(REFUSED);
    };
    // The name the entry knows, and its text byte for byte: no other
    // pairing of name and text stands.
    let Some(want) = operations.get(&call.operation) else {
        return Err(REFUSED);
    };
    let digest = Sha256::digest(call.query.as_bytes());
    let mut given = String::with_capacity(64);
    for byte in digest {
        given.push_str(&format!("{byte:02x}"));
    }
    if given != *want {
        return Err(REFUSED);
    }
    // The first word of the text says what the text is: a released
    // operation is a query, and no name makes a mutation one.
    if !starts_query(&call.query) {
        return Err(REFUSED);
    }
    // The variables hold the own project, by the reach's own rule; the
    // shape of them was read whole by [`Val`], which merged nothing.
    let searching = search.searched(&call.query).ok_or(REFUSED)?;
    let Val::Map(entries) = &call.variables else {
        return Err(REFUSED);
    };
    if !holds_own(entries, true, owner, name, repo, &searching, search) {
        return Err(REFUSED);
    }
    Ok(bytes)
}

/// Whether `text` opens with the word `query`, past leading space and
/// the comment lines a text may begin with. A mutation, a subscription
/// or anything else that speaks first is no query.
fn starts_query(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'#' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        break;
    }
    let start = i;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    &text[start..i] == "query"
}

/// Whether `s` reads as one locator: two name words joined by one slash,
/// as a project is written whole.
fn locator_shaped(s: &str) -> bool {
    let Some((head, tail)) = s.split_once('/') else {
        return false;
    };
    !head.is_empty()
        && !tail.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Whether every variable of a read `variables` holds the factory's own
/// project: each `owner` and `org` key the owner, each `name` and `repo`
/// key the name or the whole repository, each locator-shaped string the
/// repository, all in any case, and each top-level variable the reach
/// calls a search string one search of the repository by the reach's own
/// rule. Maps hold their keys once and hold only strings, maps and
/// lists, which [`Val`] read; the check asks nothing else of a name.
fn holds_own(
    entries: &[(String, Val)],
    top: bool,
    owner: &str,
    name: &str,
    repo: &str,
    searching: &[String],
    search: &Search,
) -> bool {
    entries.iter().all(|(key, value)| {
        let searched = top && searching.iter().any(|s| s == key);
        match value {
            Val::Text(s) => {
                if searched && !search.one_repository(s, repo) {
                    return false;
                }
                match key.as_str() {
                    "owner" | "org" if !s.eq_ignore_ascii_case(owner) => return false,
                    "name" | "repo"
                        if !s.eq_ignore_ascii_case(name) && !s.eq_ignore_ascii_case(repo) =>
                    {
                        return false;
                    }
                    _ => {}
                }
                !locator_shaped(s) || s.eq_ignore_ascii_case(repo)
            }
            Val::List(items) => {
                !searched
                    && !holds_name(key)
                    && items
                        .iter()
                        .all(|item| holds_own_item(item, owner, name, repo, search))
            }
            Val::Map(inner) => {
                !searched
                    && !holds_name(key)
                    && holds_own(inner, false, owner, name, repo, &[], search)
            }
        }
    })
}

/// One value among the items of a list: a locator-shaped string holds
/// the repository, and the keys under a map hold their own names.
fn holds_own_item(item: &Val, owner: &str, name: &str, repo: &str, search: &Search) -> bool {
    match item {
        Val::Text(s) => !locator_shaped(s) || s.eq_ignore_ascii_case(repo),
        Val::Map(inner) => holds_own(inner, false, owner, name, repo, &[], search),
        Val::List(items) => items
            .iter()
            .all(|item| holds_own_item(item, owner, name, repo, search)),
    }
}

/// Whether `key` is a name of the project: such a key must hold a text,
/// never a list or a map of other things.
fn holds_name(key: &str) -> bool {
    matches!(key, "owner" | "org" | "name" | "repo")
}

/// The body as the host composes it: `query` and `operationName` each
/// once as texts, `variables` once as one read value, and no field
/// beside them.
struct Call {
    query: String,
    operation: String,
    variables: Val,
}

impl<'de> Deserialize<'de> for Call {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Call, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Call;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("one JSON object with query, operationName and variables each once")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Call, A::Error> {
                let mut query = None;
                let mut operation = None;
                let mut variables = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "query" => {
                            if query.is_some() {
                                return Err(A::Error::custom("a field comes twice"));
                            }
                            query = Some(map.next_value::<String>()?);
                        }
                        "operationName" => {
                            if operation.is_some() {
                                return Err(A::Error::custom("a field comes twice"));
                            }
                            operation = Some(map.next_value::<String>()?);
                        }
                        "variables" => {
                            if variables.is_some() {
                                return Err(A::Error::custom("a field comes twice"));
                            }
                            variables = Some(map.next_value::<Val>()?);
                        }
                        _other => return Err(A::Error::custom("a field beside the three")),
                    }
                }
                Ok(Call {
                    query: query.ok_or_else(|| A::Error::custom("no query"))?,
                    operation: operation.ok_or_else(|| A::Error::custom("no operationName"))?,
                    variables: variables.ok_or_else(|| A::Error::custom("no variables"))?,
                })
            }
        }
        d.deserialize_any(V)
    }
}

/// One read value of the body: only strings, maps and lists stand, and
/// every map names each key once. A plain `serde_json::Value` would
/// merge a key named twice, letting the second answer for both, so the
/// shape is read whole here and counted.
enum Val {
    Text(String),
    List(Vec<Val>),
    Map(Vec<(String, Val)>),
}

impl<'de> Deserialize<'de> for Val {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Val, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Val;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a string, a list of them, or a map of them")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Val, E> {
                Ok(Val::Text(v.to_owned()))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Val, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element::<Val>()? {
                    items.push(item);
                }
                Ok(Val::List(items))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Val, A::Error> {
                let mut entries: Vec<(String, Val)> = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, Val>()? {
                    if entries.iter().any(|(held, _)| held == &key) {
                        return Err(A::Error::custom("a key comes twice"));
                    }
                    entries.push((key, value));
                }
                Ok(Val::Map(entries))
            }
        }
        d.deserialize_any(V)
    }
}
