//! A page's JavaScript modules. The scripts import each other by relative
//! path. A page names its entry script by the name that holds the hash of
//! its bytes, and its server answers every other import at the path it asks
//! for, under the file's plain name ([`plain`]): the page holds no script
//! inside it, so its policy allows none. `cargo xtask web` writes the pairs
//! into each crate's `assets.rs`.

use base64::Engine as _;

/// A script a site serves under the plain name an import asks for: checked
/// before each use (`no-cache`), with an entity tag of its bytes, and a 304
/// with no body while the browser holds the same bytes. `None` when `path` is not one of `plain`, the pairs of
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
