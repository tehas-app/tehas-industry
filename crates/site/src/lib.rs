//! What the industry's web servers share, so each piece has one
//! definition: the reply helpers, bearer parsing, the path segments a
//! server routes on, the address a sign-in comes back to and HTML escaping, in [`theme`] the factory's theme,
//! fonts and favicon, in [`gzip`] the compressed form of the scripts and
//! styles, in [`modules`] how the pages' scripts are found, and in
//! [`markdown`] the one Markdown renderer. The connector and the clock are
//! net's; the secret readers, hex, the constant-time compare and random
//! bytes are `settings::secrets`.

pub mod gzip;
pub mod markdown;
pub mod modules;
pub mod theme;

use askama::filters::Escaper as _;
use bytes::Bytes;
use http_body_util::Full;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Response, StatusCode};
use serde::Serialize;
use serde_json::Value;

/// A reply of `status` and content type `kind`, with no other header.
pub fn reply(
    status: StatusCode,
    kind: &'static str,
    body: impl Into<Bytes>,
) -> Response<Full<Bytes>> {
    let mut r = Response::new(Full::new(body.into()));
    *r.status_mut() = status;
    r.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    r
}

/// `v` as a JSON reply.
pub fn json(status: StatusCode, v: &Value) -> Response<Full<Bytes>> {
    reply(status, "application/json", v.to_string())
}

/// The content type of the one error shape.
pub const PROBLEM_JSON: &str = "application/problem+json";

/// `v` as a reply of `status`: an answer as `application/json`, a refusal
/// (a status of 400 or more) as `application/problem+json`, the one error
/// shape, its body a [`Problem`].
pub fn answer(status: StatusCode, v: &impl Serialize) -> Response<Full<Bytes>> {
    let text = serde_json::to_string(v).unwrap_or_default();
    if status.is_client_error() || status.is_server_error() {
        reply(status, PROBLEM_JSON, text)
    } else {
        reply(status, "application/json", text)
    }
}

/// The head of a refusal's `type`: the namespace every kind lives in,
/// written once here. `cargo xtask api-versions` reads it from this file,
/// so the `obeya` record names the prefix a reader must see before it
/// reads a title (#2497).
const TYPE_PREFIX: &str = "urn:tehas:industry:";

/// The one error shape, RFC 9457: `{"type", "title", "status"}` as
/// `application/problem+json`. `kind` names the refusal, the type being
/// `urn:tehas:industry:<kind>`; `title` is the refusal's sentence, said
/// once: the `error` member 2.0 wrote beside it is gone (#2187), and every
/// reader reads the title. For a route a program reads: a page a person
/// reads keeps its own answer.
pub fn problem(status: StatusCode, kind: &str, title: &str) -> Response<Full<Bytes>> {
    answer(status, &problem_body(status, kind, title, &()))
}

/// The body of a refusal, the one error shape: what [`problem`] sends.
#[derive(Clone, Debug, Serialize)]
pub struct Problem {
    #[serde(rename = "type")]
    kind: String,
    title: String,
    status: u16,
    /// The members of the refusal's own, as the millwright's `ask`.
    #[serde(flatten)]
    extra: serde_json::Map<String, Value>,
}

/// The text of [`problem`]'s body, its kind the status's own ([`kind_of`]),
/// for a server that refuses before it reads a request.
pub fn problem_text(status: StatusCode, title: &str) -> String {
    serde_json::to_string(&problem_body(status, kind_of(status), title, &())).unwrap_or_default()
}

/// [`problem`]'s body, with the members of `extra` (an object; anything
/// else adds none) beside the named ones, as the millwright's `ask` or the
/// chat's `holder`. An extension never renames the problem: a member of
/// `extra` named `type`, `title` or `status` is dropped, and so is one
/// named `error`, so no refusal says its sentence twice.
pub fn problem_body(
    status: StatusCode,
    kind: &str,
    title: &str,
    extra: &impl Serialize,
) -> Problem {
    let mut extra = match serde_json::to_value(extra) {
        Ok(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    for named in ["type", "title", "status", "error"] {
        extra.remove(named);
    }
    Problem {
        kind: format!("{TYPE_PREFIX}{kind}"),
        title: title.to_owned(),
        status: status.as_u16(),
        extra,
    }
}

/// The kind a refusal of `status` is named by when no sentence names its
/// own: one word per status class (#2093). A status no kind names takes
/// its family's: another 5xx is internal, another 4xx a bad request.
pub fn kind_of(status: StatusCode) -> &'static str {
    match status.as_u16() {
        401 => "sign-in",
        403 => "forbidden",
        404 => "not-found",
        409 => "conflict",
        413 => "too-large",
        429 => "too-many",
        502 => "bad-gateway",
        503 => "unavailable",
        500..=599 => "internal",
        _ => "bad-request",
    }
}

/// A plain 404, for a page or a call alike: a client goes by the status.
pub fn not_found() -> Response<Full<Bytes>> {
    reply(
        StatusCode::NOT_FOUND,
        "text/plain; charset=utf-8",
        "Not found.\n",
    )
}

/// The segments of a request's path, what a server routes on with
/// `match (method, segments(path).as_slice())`: `/` is `[""]`, `/a/b` is
/// `["a", "b"]` and `/a/` is `["a", ""]`, so a trailing slash is a route of
/// its own and never matches the route without it. A pattern match is the
/// route table: the compiler checks every arm, and a handler keeps the
/// request it owns, which a table of boxed handlers would not.
pub fn segments(path: &str) -> Vec<&str> {
    path.strip_prefix('/').unwrap_or(path).split('/').collect()
}

/// The value of `name` in a query string: the first `k=v` pair whose key is
/// `name`, as written. Nothing is decoded here: values are mostly ids and
/// numbers, and a caller that wants an encoded value decodes it on its own.
pub fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

/// The key of an `Authorization: Bearer <key>` header, trimmed, or None when
/// there is no such header or the key is empty.
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    bearer_value(headers.get(header::AUTHORIZATION)?)
}

/// [`bearer`] of one header value.
pub fn bearer_value(value: &HeaderValue) -> Option<&str> {
    let key = value.to_str().ok()?.strip_prefix("Bearer ")?.trim();
    (!key.is_empty()).then_some(key)
}

/// Where a person who signs in to the workshop on `origin` is sent back to:
/// the address the App registers and the workshop answers.
pub fn callback(origin: &str) -> String {
    format!("{}/auth/callback", origin.trim_end_matches('/'))
}

/// `s` as HTML text, safe in an element and in a quoted attribute.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    // Writing to a String cannot fail.
    let _ = Html.write_escaped_str(&mut out, s);
    out
}

/// The one HTML escape: [`escape`] for text built in code, and the escaper
/// of every page template, which `askama.toml` names in each crate that has
/// templates, so a template and a panel built with `format!` escape alike.
#[derive(Clone, Copy, Debug, Default)]
pub struct Html;

impl askama::filters::Escaper for Html {
    fn write_escaped_str<W: std::fmt::Write>(&self, mut dest: W, s: &str) -> std::fmt::Result {
        let mut rest = s;
        while let Some(at) = rest.find(['&', '<', '>', '"', '\'']) {
            dest.write_str(&rest[..at])?;
            let entity = match rest.as_bytes()[at] {
                b'&' => "&amp;",
                b'<' => "&lt;",
                b'>' => "&gt;",
                b'"' => "&quot;",
                _ => "&#39;",
            };
            dest.write_str(entity)?;
            rest = &rest[at + 1..];
        }
        dest.write_str(rest)
    }
}
