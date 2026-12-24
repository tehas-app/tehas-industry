//! The board: the one place the listener judges the body of a factory's
//! `POST` to the persisted document of the entry (tehas-app/tehas-industry#3096).
//! The host of the factory composes the body already — `query`,
//! `operationName` and `variables`, the release's queries among them —
//! and the entry names each released text by its sha256. The body comes
//! whole on the shared reader of [`super::forward`], under the same
//! bound as every other request's; what the board judges stands is
//! forwarded byte for byte as it was read, with the factory's minted
//! token; what does not is refused with `403` and one of two fixed words,
//! neither of whose reasons holds a value of the request: `unknown-query`
//! for a query that is not of this release's list and whose variables name
//! no other project, so that a factory of a newer release can say what to
//! update, and `board` for variables that name another project and for
//! another form. Nothing of a body is ever written to a record or a log: the bytes are read to be judged, never to be kept.

use hyper::header::CONTENT_TYPE;
use hyper::{HeaderMap, Method, StatusCode};
use sha2::{Digest, Sha256};
use tehas_ports::Search;
use tehas_ports::json::{Word, read as read_json};

use super::forward;
use super::{Failure, Reach};

/// The word of the board's refusals, beside the `403`, but for the one of
/// [`UNKNOWN_QUERY`].
pub(crate) const BOARD: &str = "board";

/// The one refusal of the board: its reason is fixed words and holds no
/// value of the request, whatever the shape that brought it.
pub(crate) const REFUSED: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    BOARD,
    "the body is not one released query of the entry on the factory's own project",
);

/// The word for a query the list of this release does not hold, beside the
/// `403`.
pub(crate) const UNKNOWN_QUERY: &str = "unknown-query";

/// The refusal of a query whose form stands, whose variables name no other
/// project, and whose name or text the entry does not know: fixed words
/// again. The text itself is not judged for the project it names.
pub(crate) const UNKNOWN: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    UNKNOWN_QUERY,
    "the query is not of the release of the adapter industry has: industry is updated first, then the factories behind it",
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
                        .is_some_and(|origin| origin.id == persisted.origin)
            })
        })
}

/// The kind of body the entry speaks, pinned: JSON, named by one
/// `Content-Type` line of `application/json` or by none, as the adapter
/// host sends a stored query, and nothing but `identity` as an encoding.
/// Any other name, and a second line, is refused before a byte of the body
/// is read; what is read is judged by [`read`] alike, named or not.
pub(crate) fn speaks_json(headers: &HeaderMap) -> bool {
    let mut types = headers.get_all(CONTENT_TYPE).iter();
    let pinned = match (types.next(), types.next()) {
        (Some(value), None) => value
            .to_str()
            .is_ok_and(|v| v.trim().eq_ignore_ascii_case("application/json")),
        (None, _) => true,
        _ => false,
    };
    pinned && forward::identity_body(headers)
}

/// The read and judged body of one board request, or its refusal:
/// the address takes no query; the body is one JSON object with `query`,
/// `operationName` and `variables` each there exactly once and nothing
/// beside; `query` is the first word of the text; every variable holds
/// the factory's own project alone, a search held to it by the reach's
/// own rule; and last, `operationName` is a name of the entry and the
/// sha256 of the text is the entry's for it. Only that last one is
/// answered [`UNKNOWN`]: the word is said where the variables name no other
/// project, and tells nothing of one the text itself names. The body read whole by
/// `tehas_ports::json` keeps numbers, bools, nulls and doubled keys as
/// the host made them: a paged query's first cursor is a null, and it
/// stands. On the green path the bytes go out exactly as they came.
pub(crate) fn read(
    body: &[u8],
    query: Option<&str>,
    repo: &str,
    reach: &Reach,
) -> Result<(), Failure> {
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
    // The three fields the host composes, each exactly once and nothing
    // beside: the ports' own strict reader refuses a body that does not
    // read whole, and the pair below refuses a field that comes twice.
    let Some(Word::Object(fields)) = read_json(body) else {
        return Err(REFUSED);
    };
    let mut text = None;
    let mut operation = None;
    let mut variables = None;
    for (key, value) in fields.iter() {
        match (key.as_str(), value) {
            ("query", Word::Text(given)) if text.is_none() => text = Some(given),
            ("operationName", Word::Text(given)) if operation.is_none() => operation = Some(given),
            ("variables", Word::Object(entries)) if variables.is_none() => {
                variables = Some(entries)
            }
            _ => return Err(REFUSED),
        }
    }
    let (Some(text), Some(operation), Some(entries)) = (text, operation, variables) else {
        return Err(REFUSED);
    };
    // The first word of the text says what the text is: a released
    // operation is a query, and no name makes a mutation one.
    if !starts_query(text) {
        return Err(REFUSED);
    }
    // The variables hold the own project, by the reach's own rule; the
    // shape of them was read whole above, which merged nothing. A text
    // whose searches the rule can not read has none to hold here, and is
    // sent nowhere below.
    let searched = search.searched(text);
    let searching = searched.as_deref().unwrap_or_default();
    if !holds_own(entries, true, owner, name, repo, searching, search) {
        return Err(REFUSED);
    }
    // The name the entry knows, and its text byte for byte: no other
    // pairing of name and text stands.
    let digest = Sha256::digest(text.as_bytes());
    let mut given = String::with_capacity(64);
    for byte in digest {
        given.push_str(&format!("{byte:02x}"));
    }
    if operations.get(operation) != Some(&given) {
        return Err(UNKNOWN);
    }
    if searched.is_none() {
        return Err(REFUSED);
    }
    Ok(())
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

/// Whether every variable of a read `variables` holds the factory's own
/// project: each `owner` and `org` key the owner, each `name` and `repo`
/// key the name or the whole repository, all in any case, and each
/// top-level variable the reach calls a search string one search of the
/// repository by the reach's own rule. Every key of one object stands
/// once. A variable the rule names no name passes whatever its kind:
/// its text is the plugin's own, bound to the request by the hash of
/// that text; a name of the project, and a searched string, are no
/// number, no bool and no null.
fn holds_own(
    entries: &[(String, Word)],
    top: bool,
    owner: &str,
    name: &str,
    repo: &str,
    searching: &[String],
    search: &Search,
) -> bool {
    !doubled(entries)
        && entries.iter().all(|(key, value)| {
            let searched = top && searching.iter().any(|s| s == key);
            match value {
                Word::Text(s) => {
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
                    true
                }
                Word::Object(inner) => {
                    !searched
                        && !holds_name(key)
                        && holds_own(inner, false, owner, name, repo, &[], search)
                }
                Word::Array(items) => {
                    !searched
                        && !holds_name(key)
                        && items
                            .iter()
                            .all(|item| holds_item(item, owner, name, repo, search))
                }
                // A number, a bool or a null of a variable the rule
                // names no name: the host made it, the text is bound.
                _ => !searched && !holds_name(key),
            }
        })
}

/// One value among the items of a list: a map holds its own names, a
/// list its items, and any other thing the host made passes.
fn holds_item(item: &Word, owner: &str, name: &str, repo: &str, search: &Search) -> bool {
    match item {
        Word::Object(inner) => holds_own(inner, false, owner, name, repo, &[], search),
        Word::Array(items) => items
            .iter()
            .all(|item| holds_item(item, owner, name, repo, search)),
        _ => true,
    }
}

/// Whether `key` is a name of the project: such a key holds the
/// project's own text, never a number, a bool, a null, a list or a map.
fn holds_name(key: &str) -> bool {
    matches!(key, "owner" | "org" | "name" | "repo")
}

/// Whether one object names a key twice: a plain parse would merge the
/// pair and let the second answer for both.
fn doubled(entries: &[(String, Word)]) -> bool {
    entries
        .iter()
        .enumerate()
        .any(|(n, (key, _))| entries[..n].iter().any(|(held, _)| held == key))
}
