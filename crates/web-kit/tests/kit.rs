use std::os::unix::fs::PermissionsExt;

use hyper::StatusCode;
use hyper::header::{self, HeaderMap, HeaderValue};
use testing::TestDir;
use web_kit::{
    bearer, bearer_value, error, escape, group_mode_ok, hex, not_found, random_id, same, secret,
    segments,
};

#[test]
fn hex_is_lowercase_pairs() {
    assert_eq!(hex(&[0x00, 0x0f, 0xa0, 0xff]), "000fa0ff");
    assert_eq!(hex(&[]), "");
}

#[test]
fn same_compares_whole_values() {
    assert!(same(b"key", b"key"));
    assert!(!same(b"key", b"kez"));
    assert!(!same(b"key", b"key2"));
    assert!(!same(b"", b"k"));
    assert!(same(b"", b""));
}

#[test]
fn random_ids_are_hex_and_differ() {
    let (a, b) = (random_id().unwrap(), random_id().unwrap());
    assert_eq!(a.len(), 64);
    assert!(
        a.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    assert_ne!(a, b);
}

#[test]
fn now_is_after_the_epoch() {
    assert!(web_kit::now() > 1_700_000_000);
}

#[test]
fn bearer_takes_a_trimmed_key_and_refuses_an_empty_one() {
    let mut h = HeaderMap::new();
    assert_eq!(bearer(&h), None);
    h.insert(
        header::AUTHORIZATION,
        HeaderValue::from_static("Bearer  abc "),
    );
    assert_eq!(bearer(&h), Some("abc"));
    h.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer "));
    assert_eq!(bearer(&h), None);
    h.insert(header::AUTHORIZATION, HeaderValue::from_static("Basic abc"));
    assert_eq!(bearer(&h), None);
    assert_eq!(
        bearer_value(&HeaderValue::from_static("Bearer k")),
        Some("k")
    );
}

#[test]
fn escape_covers_text_and_attributes() {
    assert_eq!(
        escape(r#"<a href="x">'&'</a>"#),
        "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;"
    );
}

#[test]
fn error_is_json_with_the_status() {
    let r = error(StatusCode::NOT_FOUND, "gone");
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
    assert_eq!(r.headers()[header::CONTENT_TYPE], "application/json");
}

#[test]
fn secret_wants_mode_600_and_a_value() {
    let dir = TestDir::new("web-kit-secret");
    let f = dir.join("s");
    std::fs::write(&f, " v\n").unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(secret(&f).unwrap(), "v");
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o640)).unwrap();
    let e = secret(&f).unwrap_err();
    assert!(e.ends_with("a secret's file must be mode 600"), "{e}");

    std::fs::write(&f, "\n").unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(secret(&f).unwrap_err().ends_with(": empty"));
}

#[test]
fn group_secrets_may_be_roots_and_640() {
    assert!(group_mode_ok(0o100600, 1000));
    assert!(group_mode_ok(0o100640, 0));
    assert!(!group_mode_ok(0o100640, 1000));
    assert!(!group_mode_ok(0o100644, 0));
}

#[test]
fn not_found_is_plain_text() {
    let r = not_found();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        r.headers()[header::CONTENT_TYPE],
        "text/plain; charset=utf-8"
    );
}

#[test]
fn segments_split_after_the_one_leading_slash() {
    assert_eq!(segments("/"), [""]);
    assert_eq!(segments("/health"), ["health"]);
    assert_eq!(segments("/f/acme/lines"), ["f", "acme", "lines"]);
    // A trailing slash is a route of its own.
    assert_eq!(segments("/f/"), ["f", ""]);
    // A second leading slash is not dropped, so `//f/acme` matches no
    // route that `/f/acme` does.
    assert_eq!(segments("//f/acme"), ["", "f", "acme"]);
    // A path the server has already cut, with no slash in front.
    assert_eq!(segments("ticket/7"), ["ticket", "7"]);
}
