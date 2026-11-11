//! The workshop's `assets.rs` is the one `cargo xtask web` writes from the
//! files in `assets/` now: a script changed without the step fails the gate,
//! and a changed script gets a new name.

use xtask::root;
use xtask::web::{HASH_LEN, WORKSHOP_GENERATED, constant, generate, hashed_name, kind, workshop};

#[test]
fn the_generated_file_is_current() {
    let want = workshop(&root()).unwrap();
    let have = std::fs::read_to_string(root().join(WORKSHOP_GENERATED)).unwrap();
    assert!(
        have == want,
        "{WORKSHOP_GENERATED} is stale: run cargo xtask web"
    );
}

#[test]
fn a_changed_script_gets_a_new_name() {
    let one = hashed_name("chat.js", b"let a = 1;\n");
    let two = hashed_name("chat.js", b"let a = 2;\n");
    assert_ne!(one, two);
    assert_eq!(one, hashed_name("chat.js", b"let a = 1;\n"));
    let (stem, rest) = one.split_once('.').unwrap();
    assert_eq!(stem, "chat");
    let (hash, ext) = rest.split_once('.').unwrap();
    assert_eq!(ext, "js");
    assert_eq!(hash.len(), HASH_LEN);
    assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()), "{hash}");

    let files = |body: &[u8]| vec![("chat.js".to_owned(), body.to_vec())];
    let a = generate(&files(b"1")).unwrap();
    let b = generate(&files(b"2")).unwrap();
    assert_ne!(a, b);
    assert!(
        a.contains(&format!(
            "pub const CHAT_JS: &str = \"/{}\";",
            hashed_name("chat.js", b"1")
        )),
        "{a}"
    );
}

#[test]
fn only_scripts_and_styles_are_named_by_hash() {
    assert_eq!(kind("chat.js"), Some("JS"));
    assert_eq!(kind("theme.css"), Some("CSS"));
    for other in [
        "chat.html",
        "chat.test.html",
        "ticket.parts.test.js",
        "favicon.svg",
    ] {
        assert_eq!(kind(other), None, "{other}");
    }
    let files = vec![
        ("chat.html".to_owned(), b"<p>".to_vec()),
        ("ticket.parts.test.js".to_owned(), b"1".to_vec()),
        ("theme.css".to_owned(), b"a{}".to_vec()),
    ];
    let text = generate(&files).unwrap();
    assert!(text.contains("THEME_CSS"), "{text}");
    assert!(
        !text.contains("chat.html") && !text.contains("parts"),
        "{text}"
    );
    assert!(text.contains("pub const FILES: [Asset; 1] = ["), "{text}");
}

#[test]
fn names_that_cannot_be_constants_are_refused() {
    assert_eq!(constant("ticket-page.js"), "TICKET_PAGE_JS");
    let clash = vec![
        ("a-b.js".to_owned(), b"1".to_vec()),
        ("a_b.js".to_owned(), b"2".to_vec()),
    ];
    assert!(generate(&clash).unwrap_err().contains("A_B_JS"));
    let odd = vec![("a b.js".to_owned(), b"1".to_vec())];
    assert!(generate(&odd).is_err());
}

#[test]
fn the_order_does_not_depend_on_the_folder() {
    let a = vec![
        ("kit.js".to_owned(), b"1".to_vec()),
        ("chat.css".to_owned(), b"2".to_vec()),
    ];
    let b: Vec<_> = a.iter().rev().cloned().collect();
    assert_eq!(generate(&a).unwrap(), generate(&b).unwrap());
}
