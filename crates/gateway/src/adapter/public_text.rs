//! What the workshop's chat may send to a public repository while its
//! workshop also holds a private one ([`super::mint::Minter::shut`]): the
//! reads, and a mark of industry's own put on or taken off. It is a list of
//! what goes, so a write that is new is not on it. And what it sends to no
//! repository: a change of a comment ([`on_a_comment`]).

use hyper::{Method, StatusCode};
use tehas_ports::json::{Word, read};

use super::forward::{Failure, Outgoing};
use super::gate::{self, percent_decoded};

/// The cause on the record's line of a request refused here.
pub(super) const CAUSE: &str = "public-text";

/// Where the gateway has from whether the repository is public, on the
/// record's line of each write of the chat: the answer to the mint, a
/// question of its own, or nowhere.
pub(super) const MINT: &str = "mint";
pub(super) const ASKED: &str = "asked";
pub(super) const UNKNOWN: &str = "unknown";

/// The refusal. The adapter host takes the word for a plain no, so a write
/// ends as one that was not sent.
pub(super) const SHUT: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "scope",
    "the repository is public, or not known to be private, and its workshop also holds one that is private, or not known to be public: the chat reads there, sets labels of industry's own, and writes nothing else",
);

/// The cause on the record's line of a request [`COMMENT`] refuses.
pub(super) const COMMENT_CAUSE: &str = "comment";

/// The refusal of a write on a comment that stands, or on code.
pub(super) const COMMENT: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "scope",
    "the chat changes and deletes no comment and writes none on code; it writes a new one on an issue or a pull request",
);

/// Whether a request of `method` on `path` writes on a comment that stands,
/// whoever wrote it, or on code: a comment of an issue, a commit or a pull
/// request's lines, and a review. A new comment on an issue or a pull request
/// is none of them. The name of a commit may hold slashes. Each segment is
/// compared decoded and in any case, and one that does not decode is taken for
/// the word.
pub(super) fn on_a_comment(method: &Method, path: &str) -> bool {
    let past: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).skip(3).collect();
    let is = |at: usize, word: &str| {
        let decoded = past.get(at).map(|s| percent_decoded(s.as_bytes()));
        decoded.is_some_and(|s| s.is_none_or(|s| s.eq_ignore_ascii_case(word.as_bytes())))
    };
    let pulls = is(0, "pulls");
    let on_one = is(0, "comments")
        || ((is(0, "issues") || pulls) && is(1, "comments"))
        || (is(0, "commits") && (2..past.len()).any(|at| is(at, "comments")))
        || (pulls && (is(2, "comments") || is(2, "reviews")));
    on_one && ![Method::GET, Method::HEAD].contains(method)
}

/// Whether `out` is a read.
pub(super) fn reads(out: &Outgoing) -> bool {
    [Method::GET, Method::HEAD].contains(&out.method)
}

/// Whether `out`, with `body`, puts on or takes off marks of industry's own
/// and does nothing else: the port method says so, the request is the one
/// the plugin makes for it, and each name is ours, `components` being the
/// ones the settings name.
pub(super) fn marks(out: &Outgoing, body: &[u8], components: &[String]) -> bool {
    let ours = |label: &str| queue::ticket::ours(label, components);
    let method = out.headers.get(gate::PORT_METHOD);
    let method = method.and_then(|v| v.to_str().ok()).unwrap_or_default();
    let path: Vec<&str> = out.path.split('/').collect();
    let ["", "repos", _, _, "issues", no, "labels", name @ ..] = path.as_slice() else {
        return false;
    };
    if out.query.is_some() || no.is_empty() || !no.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    match (method.replace('_', "-").as_str(), &out.method, name) {
        ("ticket-writes.mark" | "code-host-writes.mark-change", &Method::POST, []) => {
            let Some(Word::Object(fields)) = read(body) else {
                return false;
            };
            let [(key, Word::Array(names))] = fields.as_slice() else {
                return false;
            };
            let named = |name: &Word| matches!(name, Word::Text(label) if ours(label));
            key == "labels" && !names.is_empty() && names.iter().all(named)
        }
        ("ticket-writes.unmark" | "code-host-writes.unmark-change", &Method::DELETE, [name]) => {
            let name = percent_decoded(name.as_bytes()).and_then(|n| String::from_utf8(n).ok());
            body.is_empty() && name.is_some_and(|label| ours(&label))
        }
        _ => false,
    }
}
