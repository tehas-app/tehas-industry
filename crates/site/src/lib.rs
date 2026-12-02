//! What the industry's web servers share, so each piece has one
//! definition: the reply helpers, bearer parsing, the path segments a
//! server routes on and HTML escaping, in [`theme`] the factory's theme,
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
use serde_json::{Value, json};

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

/// `{"error": why}` as a JSON reply.
pub fn error(status: StatusCode, why: &str) -> Response<Full<Bytes>> {
    json(status, &json!({ "error": why }))
}

/// The one error shape, RFC 9457: `{"type", "title", "status"}` as
/// `application/problem+json`. `kind` names the refusal, the type being
/// `urn:tehas:industry:<kind>`; `title` is the refusal's sentence. The
/// sentence is kept under `error` too while the readers move to `title`
/// (#2093); dropping it is the contraction. For a route a program reads:
/// a page a person reads keeps its own answer.
pub fn problem(status: StatusCode, kind: &str, title: &str) -> Response<Full<Bytes>> {
    problem_with(status, kind, title, &[])
}

/// [`problem`] with extension members beside the named ones, as the
/// wizard's `sign_in` and `version` (#2093). A named member is never
/// shadowed by an extension.
pub fn problem_with(
    status: StatusCode,
    kind: &str,
    title: &str,
    extra: &[(&str, Value)],
) -> Response<Full<Bytes>> {
    let mut body = json!({
        "type": format!("urn:tehas:industry:{kind}"),
        "title": title,
        "status": status.as_u16(),
        "error": title,
    });
    if let Some(map) = body.as_object_mut() {
        for (name, value) in extra {
            map.entry(*name).or_insert_with(|| value.clone());
        }
    }
    reply(status, "application/problem+json", body.to_string())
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
