//! A script another imports is answered at the path the import asks for.

use web_kit::modules::plain;

/// A script under the plain name an import asks for is checked before each
/// use, and costs a 304 with no body while it reads the same.
#[test]
fn a_plain_path_is_answered_with_its_file_and_an_entity_tag() {
    use hyper::body::Body as _;
    use hyper::header::{CACHE_CONTROL, ETAG, IF_NONE_MATCH};
    let pairs = [("/kit.js", "/kit.0a1b2c3d.js")];
    let file = |p: &str| {
        (p == "/kit.0a1b2c3d.js")
            .then(|| ("text/javascript", bytes::Bytes::from_static(b"export {};")))
    };
    let none = hyper::HeaderMap::new();
    assert!(plain("/swap.js", &pairs, file, &none).is_none());
    assert!(plain("/kit.0a1b2c3d.js", &pairs, file, &none).is_none());
    let r = plain("/kit.js", &pairs, file, &none).unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()[CACHE_CONTROL], "no-cache");
    let tag = r.headers()[ETAG].clone();
    assert_eq!(r.body().size_hint().exact(), Some(10));
    let mut held = hyper::HeaderMap::new();
    held.insert(
        IF_NONE_MATCH,
        format!("W/{}", tag.to_str().unwrap()).parse().unwrap(),
    );
    let r = plain("/kit.js", &pairs, file, &held).unwrap();
    assert_eq!(r.status(), 304);
    assert_eq!(r.headers()[ETAG], tag);
    assert_eq!(r.body().size_hint().exact(), Some(0));
    held.insert(IF_NONE_MATCH, "\"other\"".parse().unwrap());
    assert_eq!(plain("/kit.js", &pairs, file, &held).unwrap().status(), 200);
}
