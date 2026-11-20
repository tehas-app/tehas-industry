//! A page's JavaScript modules. The scripts import each other by relative
//! path. A page with no import map names its entry script by the name that
//! holds the hash of its bytes, and its server answers every other import
//! at the path it asks for, under the file's plain name ([`plain`]): the
//! page holds no script inside it, so its policy allows none. `cargo xtask
//! web` writes the pairs into each crate's `assets.rs`.
//!
//! With an import map, the map points each path a browser asks for at the
//! name that holds the hash of the file ([`import_map`]). The map is a
//! script inside the page, so the page's policy allows it by the hash of
//! its text and allows no other script inside the page
//! ([`allow_import_map`]). No page of industry's holds one now.

use base64::Engine as _;

/// How a page's import map starts. The page holds it in its head, before any
/// script.
pub const OPEN: &str = "<script type=\"importmap\">";

/// The import map of `imports`, pairs of the path a script is asked for at
/// and the path that holds its hash, each under `base`: `""` on a site's
/// root, `"/host"` where the ticket page lives under `/host/`. The text has
/// no space and no `<`, so it stays inside its script element.
pub fn import_map(base: &str, imports: &[(&str, &str)]) -> String {
    let map: serde_json::Map<String, serde_json::Value> = imports
        .iter()
        .map(|(from, to)| (format!("{base}{from}"), format!("{base}{to}").into()))
        .collect();
    serde_json::json!({ "imports": map })
        .to_string()
        .replace('<', "\\u003c")
}

/// The policy source that allows the script `text` alone: `'sha256-…'`.
pub fn hash_source(text: &str) -> String {
    let hash = ring::digest::digest(&ring::digest::SHA256, text.as_bytes());
    format!(
        "'sha256-{}'",
        base64::engine::general_purpose::STANDARD.encode(hash.as_ref())
    )
}

/// `policy` with its `script-src 'self'` also allowing the import map in
/// `page`, by its hash. A page with no map, or a policy that does not allow
/// the site's own scripts, keeps the policy as it is: the map is not allowed
/// then, and the page's modules do not run, which its tests see.
pub fn allow_import_map(policy: &str, page: &str) -> String {
    const SELF: &str = "script-src 'self'";
    let Some(start) = page.find(OPEN).map(|i| i + OPEN.len()) else {
        return policy.to_owned();
    };
    let Some(len) = page[start..].find("</script>") else {
        return policy.to_owned();
    };
    if !policy.contains(SELF) {
        return policy.to_owned();
    }
    let source = hash_source(&page[start..start + len]);
    policy.replacen(SELF, &format!("{SELF} {source}"), 1)
}

/// A script a site serves under the plain name an import asks for, on a
/// page with no import map: checked before each use (`no-cache`), with an
/// entity tag of its bytes, and a 304 with no body while the browser holds
/// the same bytes. `None` when `path` is not one of `plain`, the pairs of
/// the path an import asks for and the hashed path of the file, which
/// `file` gives as its type and bytes.
pub fn plain(
    path: &str,
    plain: &[(&str, &str)],
    file: impl Fn(&str) -> Option<(&'static str, bytes::Bytes)>,
    request: &hyper::HeaderMap,
) -> Option<hyper::Response<http_body_util::Full<bytes::Bytes>>> {
    use hyper::header::{self, HeaderValue};
    let (_, to) = plain.iter().find(|(p, _)| *p == path)?;
    let (kind, bytes) = file(to)?;
    let hash = ring::digest::digest(&ring::digest::SHA256, &bytes);
    let tag = format!(
        "\"{}\"",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&hash.as_ref()[..16])
    );
    let held = request
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|list| {
            list.split(',')
                .map(|t| t.trim().trim_start_matches("W/"))
                .any(|t| t == "*" || t == tag)
        });
    let mut r = if held {
        let mut r = hyper::Response::new(http_body_util::Full::new(bytes::Bytes::new()));
        *r.status_mut() = hyper::StatusCode::NOT_MODIFIED;
        r
    } else {
        crate::reply(hyper::StatusCode::OK, kind, bytes)
    };
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if let Ok(v) = HeaderValue::from_str(&tag) {
        h.insert(header::ETAG, v);
    }
    Some(r)
}
