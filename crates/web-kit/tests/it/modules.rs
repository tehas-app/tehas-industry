//! A page's import map points each path at its hashed name, and the page's
//! policy allows that one map by its hash, and no other script inside it.

use web_kit::modules::{OPEN, allow_import_map, hash_source, import_map, plain};

const IMPORTS: [(&str, &str); 2] = [
    ("/kit.js", "/kit.0a1b2c3d.js"),
    ("/swap.js", "/swap.4e5f6a7b.js"),
];
const POLICY: &str = "default-src 'self'; script-src 'self'; frame-ancestors 'none'";

#[test]
fn the_map_points_each_path_at_its_hashed_name_under_the_base() {
    assert_eq!(
        import_map("", &IMPORTS),
        r#"{"imports":{"/kit.js":"/kit.0a1b2c3d.js","/swap.js":"/swap.4e5f6a7b.js"}}"#
    );
    assert_eq!(
        import_map("/host", &IMPORTS[..1]),
        r#"{"imports":{"/host/kit.js":"/host/kit.0a1b2c3d.js"}}"#
    );
    assert_eq!(import_map("", &[]), r#"{"imports":{}}"#);
    // Nothing in it can end its script element.
    assert!(!import_map("", &[("/</script>.js", "/x.js")]).contains('<'));
}

#[test]
fn the_policy_allows_the_pages_map_by_its_hash() {
    let map = import_map("", &IMPORTS);
    let page = format!("<head>\n{OPEN}{map}</script>\n</head><body><script>x</script>");
    let policy = allow_import_map(POLICY, &page);
    assert_eq!(
        policy,
        format!(
            "default-src 'self'; script-src 'self' {}; frame-ancestors 'none'",
            hash_source(&map)
        )
    );
    // The hash is of the map's text alone, as a browser takes it.
    assert_eq!(
        hash_source("alert(1)"),
        "'sha256-bhHHL3z2vDgxUt0W3dWQOrprscmda2Y5pLsLg4GF+pI='"
    );
}

#[test]
fn a_page_with_no_map_keeps_its_policy() {
    assert_eq!(allow_import_map(POLICY, "<p>no scripts</p>"), POLICY);
    assert_eq!(
        allow_import_map(POLICY, &format!("{OPEN}{{\"imports\":{{}}")),
        POLICY
    );
    // A policy that does not allow the site's scripts gets no map either.
    let none = "default-src 'none'";
    assert_eq!(
        allow_import_map(none, &format!("{OPEN}{{}}</script>")),
        none
    );
}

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
