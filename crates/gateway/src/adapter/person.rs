//! What a signed-in person reaches on the root of a project, beside the
//! exact rows of their own account (tehas-app/tehas-industry#3113).
//!
//! The workshop asks as the person who pressed, with that person's own
//! token, which is not narrowed to one project. So the gateway holds such a
//! request to the project of the workshop's row, as the reach's root does
//! for every class, and to more: the port methods of [`SERVED`], each with
//! the verbs its calls are made with; at the project's own address a read
//! alone, never a change of the project itself; and no search.
//!
//! The port method is the caller's own word. It holds against a fault in
//! the adapter host's tables and against its plugin, which does not write
//! that header, and not against one who holds the row's key: that one must
//! hold the person's token already, and gains nothing by the lie.

use super::gate::percent_decoded;
use super::{ReachAsk, ReachTable};

/// The port methods a person is served on the root, each with the verbs of
/// its calls: the tehas contract's own list of a person's methods
/// (`lend::PERSON_METHODS`) without the person's account, which stands on
/// an exact row, and without the three reads nobody asks as a person.
pub(super) const SERVED: [(&str, &[&str]); 9] = [
    ("code-host.facts", &["GET"]),
    ("ticket-writes.file", &["POST"]),
    ("ticket-writes.edit", &["GET", "PATCH"]),
    ("ticket-writes.apply", &["GET", "POST", "PATCH", "DELETE"]),
    ("ticket-writes.add-part", &["GET", "POST"]),
    ("ticket-writes.set-target", &["GET", "PATCH"]),
    ("ticket-writes.edit-target", &["PATCH"]),
    ("code-host-writes.propose", &["GET", "POST", "PATCH"]),
    ("code-host-writes.merge", &["GET", "PUT"]),
];

/// Whether the root opens to the person's request `ask`, which the reach
/// `table` has found to stand on the root of `origin` for the project of
/// its certificate.
pub(super) fn opens(table: &ReachTable, origin: &str, ask: &ReachAsk<'_>) -> bool {
    ask.bound.workshop
        && served(ask.port_method, ask.method)
        && past_the_root(table, origin, ask)
        && !searches(table, ask.query)
}

/// Whether `verb` is one of the port method `name`, whose words the host
/// parts by `_` or by `-`.
fn served(name: Option<&str>, verb: &str) -> bool {
    let Some(name) = name.map(|n| n.replace('_', "-")) else {
        return false;
    };
    SERVED
        .iter()
        .any(|(served, verbs)| *served == name && verbs.contains(&verb))
}

/// Whether the path may be asked by its verb: the project's own address is
/// read and not changed, and nothing past it is the reach's search. The
/// words of the address itself are the certificate's, and a project may
/// bear any name.
fn past_the_root(table: &ReachTable, origin: &str, ask: &ReachAsk<'_>) -> bool {
    let given = segments(ask.path);
    let field = table.search.as_ref().and_then(|s| s.field.as_deref());
    table
        .roots
        .iter()
        .filter(|root| root.origin == origin)
        .all(|root| {
            given.get(segments(&root.path).len()..).is_some_and(|past| {
                (ask.method == "GET" || !past.is_empty()) && !past.iter().any(|s| is_word(s, field))
            })
        })
}

/// Whether a key of the query is the one a search rides as.
fn searches(table: &ReachTable, query: Option<&str>) -> bool {
    let key = table.search.as_ref().and_then(|s| s.key.as_deref());
    query
        .unwrap_or_default()
        .split('&')
        .any(|pair| is_word(pair.split('=').next().unwrap_or_default(), key))
}

/// Whether the raw text `given` is `word` once its escapes are decoded, in
/// either case and with or without a `_`, as the adapter host reads the two
/// words of a search. An escape that does not decode is taken for the word.
fn is_word(given: &str, word: Option<&str>) -> bool {
    let fold = |text: &[u8]| -> Vec<u8> {
        text.iter()
            .filter(|b| **b != b'_')
            .map(u8::to_ascii_lowercase)
            .collect()
    };
    word.is_some_and(|word| {
        percent_decoded(given.as_bytes()).is_none_or(|got| fold(&got) == fold(word.as_bytes()))
    })
}

/// The segments of a path, without the empty ones.
fn segments(path: &str) -> Vec<&str> {
    path.split('/').filter(|s| !s.is_empty()).collect()
}
