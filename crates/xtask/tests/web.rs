//! Each crate's `assets.rs` is the one `cargo xtask web` writes from the
//! files now: a script changed without the step fails the gate, and a
//! changed script gets a new name.

use xtask::root;
use xtask::web::{
    File, HASH_LEN, Source, TARGETS, Target, constant, generate, hashed_name, kind, relative,
    target_files, text,
};

#[test]
fn the_generated_files_are_current() {
    for target in &TARGETS {
        let want = text(&root(), target).unwrap();
        let have = std::fs::read_to_string(root().join(target.generated)).unwrap();
        assert!(
            have == want,
            "{} is stale: run cargo xtask web",
            target.generated
        );
    }
}

#[test]
fn a_shared_file_is_included_from_its_own_crate() {
    assert_eq!(
        relative("crates/workshop/src", "crates/workshop/assets"),
        "../assets"
    );
    assert_eq!(
        relative("crates/wizard/src", "crates/workshop/assets"),
        "../../workshop/assets"
    );
    let wizard = TARGETS
        .iter()
        .find(|t| t.generated == "crates/wizard/src/assets.rs")
        .unwrap();
    let files = target_files(&root(), wizard).unwrap();
    let kit = files.iter().find(|f| f.name == "kit.js").unwrap();
    assert_eq!(kit.include, "../../workshop/assets/kit.js");
    assert!(
        !files.iter().any(|f| f.name == "chat.js"),
        "only what it names"
    );
    let text = text(&root(), wizard).unwrap();
    assert!(
        text.contains(&format!(
            "pub const KIT_JS: &str = \"/assets/{}\";",
            hashed_name("kit.js", &kit.bytes)
        )),
        "{text}"
    );
}

#[test]
fn a_named_file_that_is_missing_stops_the_step() {
    let target = Target {
        generated: "crates/wizard/src/assets.rs",
        prefix: "/assets/",
        sources: &[Source {
            dir: "crates/workshop/assets",
            only: &["gone.js"],
        }],
    };
    assert!(
        target_files(&root(), &target)
            .unwrap_err()
            .contains("gone.js")
    );
}

#[test]
fn a_prefix_starts_and_ends_with_a_slash() {
    let files = vec![File::local("kit.js", b"1")];
    assert!(generate("/", &files).is_ok());
    assert!(generate("/assets/", &files).is_ok());
    for bad in ["", "assets/", "/assets"] {
        assert!(generate(bad, &files).is_err(), "{bad:?}");
    }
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

    let files = |body: &[u8]| vec![File::local("chat.js", body)];
    let a = generate("/", &files(b"1")).unwrap();
    let b = generate("/", &files(b"2")).unwrap();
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
        File::local("chat.html", b"<p>"),
        File::local("ticket.parts.test.js", b"1"),
        File::local("theme.css", b"a{}"),
    ];
    let text = generate("/", &files).unwrap();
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
    let clash = vec![File::local("a-b.js", b"1"), File::local("a_b.js", b"2")];
    assert!(generate("/", &clash).unwrap_err().contains("A_B_JS"));
    let odd = vec![File::local("a b.js", b"1")];
    assert!(generate("/", &odd).is_err());
}

#[test]
fn the_order_does_not_depend_on_the_folder() {
    let a = vec![File::local("kit.js", b"1"), File::local("chat.css", b"2")];
    let b: Vec<_> = a.iter().rev().cloned().collect();
    assert_eq!(generate("/", &a).unwrap(), generate("/", &b).unwrap());
}

/// The names the vendored theme gives its tokens: `--good`, `--font` and so on.
fn theme_tokens(css: &str) -> std::collections::BTreeSet<String> {
    css.lines()
        .filter_map(|l| l.trim_start().strip_prefix("--"))
        .filter_map(|l| l.split_once(':'))
        .map(|(name, _)| name.to_owned())
        .collect()
}

#[test]
fn no_theme_token_or_font_file_is_a_copy() {
    let fun = xtask::read_folder(&root().join("vendor/tehas/host/fun")).unwrap();
    let theme = String::from_utf8(fun["theme-beesknees26.css"].clone()).unwrap();
    let tokens = theme_tokens(&theme);
    assert!(
        tokens.contains("good") && tokens.contains("font"),
        "{tokens:?}"
    );
    let crates = xtask::read_folder(&root().join("crates")).unwrap();
    for (path, bytes) in &crates {
        for (name, original) in &fun {
            assert!(bytes != original, "crates/{path} is a copy of {name}");
        }
        for ext in [".woff2", ".woff", ".ttf", ".otf"] {
            assert!(
                !path.ends_with(ext),
                "crates/{path}: fonts come from the pull step"
            );
        }
        if path.ends_with(".css") || path.ends_with(".html") {
            let text = String::from_utf8_lossy(bytes);
            let own: Vec<String> = theme_tokens(&text)
                .into_iter()
                .filter(|t| tokens.contains(t))
                .collect();
            assert!(own.is_empty(), "crates/{path} sets the theme's {own:?}");
        }
    }
}

#[test]
fn every_page_wears_the_vendored_theme() {
    for target in &TARGETS {
        let files = target_files(&root(), target).unwrap();
        let theme = files
            .iter()
            .find(|f| f.name == "theme-beesknees26.css")
            .unwrap_or_else(|| panic!("{} serves no theme", target.generated));
        assert!(
            theme
                .include
                .ends_with("vendor/tehas/host/fun/theme-beesknees26.css"),
            "{}: {}",
            target.generated,
            theme.include
        );
        assert!(
            files.iter().any(|f| f.name == "theme-industry.css"),
            "{} serves the theme without industry's additions",
            target.generated
        );
    }
}
