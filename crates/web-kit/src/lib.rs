//! What the industry's web servers and clients share, so each piece has one
//! definition: the HTTPS connector, the reply helpers, bearer parsing, the
//! path segments a server routes on, HTML escaping and the secret file
//! reader, in [`util`] hex, the constant-time compare, the clock and
//! random bytes, in [`theme`] the factory's theme, fonts and favicon, in
//! [`gzip`] the compressed form of the scripts and styles, and in
//! [`modules`] the import map of the pages' scripts.

pub mod gzip;
pub mod modules;
pub mod theme;
pub mod util;

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use askama::filters::Escaper as _;
use bytes::Bytes;
use http_body_util::Full;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Response, StatusCode};
use hyper_util::client::legacy::connect::HttpConnector;
use serde_json::{Value, json};

pub use util::{hex, now, random, random_id, same};

/// The connector every outbound client uses: TLS from the webpki roots,
/// HTTP/1.
pub type Https = hyper_rustls::HttpsConnector<HttpConnector>;

/// A connector for `https://` and, for the tests' fake servers, `http://`.
pub fn https() -> Https {
    let mut http = HttpConnector::new();
    http.enforce_http(false);
    https_over(http)
}

/// A connector that refuses `http://`: for downloads that must be TLS.
pub fn https_only() -> Https {
    let mut http = HttpConnector::new();
    http.enforce_http(false);
    hyper_rustls::HttpsConnectorBuilder::new()
        .with_webpki_roots()
        .https_only()
        .enable_http1()
        .wrap_connector(http)
}

/// [`https`] over a connector the caller has tuned (timeouts, nodelay, a
/// resolver). An `HttpConnector` must have had `enforce_http(false)`, or
/// `https://` fails.
pub fn https_over<H>(http: H) -> hyper_rustls::HttpsConnector<H> {
    hyper_rustls::HttpsConnectorBuilder::new()
        .with_webpki_roots()
        .https_or_http()
        .enable_http1()
        .wrap_connector(http)
}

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

/// A secret from its file: readable by its owner only, and not empty. The
/// error names the file, never what is in it.
pub fn secret(path: &Path) -> Result<String, String> {
    read_secret(path, |mode, _| mode & 0o077 == 0, "mode 600")
}

/// A secret a service reads through its group: mode 600, or 640 and root's,
/// as `concierge create` writes them, and not empty. The error names the
/// file, never what is in it.
pub fn group_secret(path: &Path) -> Result<String, String> {
    read_secret(path, group_mode_ok, "mode 600, or 640 and root's")
}

/// Whether a secret's file of `mode` owned by `uid` may be read: nobody but
/// its owner can read it, or it is root's and only its group can read it.
pub fn group_mode_ok(mode: u32, uid: u32) -> bool {
    mode & 0o077 == 0 || (uid == 0 && mode & 0o037 == 0)
}

fn read_secret(path: &Path, ok: fn(u32, u32) -> bool, rule: &str) -> Result<String, String> {
    let at = path.display();
    let meta = std::fs::metadata(path).map_err(|e| format!("{at}: {e}"))?;
    if !ok(meta.permissions().mode(), meta.uid()) {
        return Err(format!("{at}: a secret's file must be {rule}"));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{at}: {e}"))?;
    let value = text.trim();
    if value.is_empty() {
        return Err(format!("{at}: empty"));
    }
    Ok(value.to_owned())
}
