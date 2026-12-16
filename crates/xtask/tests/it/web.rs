//! What `cargo xtask web` writes of a crate's scripts and styles: a changed
//! script gets a new name. The pages' own `assets.rs` is the Interface's and
//! is held to its files there.

use xtask::root;
use xtask::web::{
    File, HASH_LEN, Source, Target, constant, generate, hashed_name, imports, kind, plain_graph,
    relative, resolve, rustfmt, target_files,
};

#[test]
fn a_shared_file_is_included_from_its_own_crate() {
    assert_eq!(
        relative("crates/workshop/src", "crates/workshop/assets"),
        "../assets"
    );
    assert_eq!(
        relative("crates/other/src", "crates/workshop/assets"),
        "../../workshop/assets"
    );
}

#[test]
fn a_named_file_that_is_missing_stops_the_step() {
    let target = Target {
        generated: "crates/other/src/assets.rs",
        prefix: "/assets/",
        sources: &[Source {
            dir: "vendor/tehas/host/fun",
            only: &["gone.js"],
            pick: &[],
            keep_path: false,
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
fn long_names_are_written_as_rustfmt_writes_them() {
    // Names long enough that a constant, a pair or a list no longer fits a
    // line: the generated file is rustfmt's, so the format check holds.
    let mut files = Vec::new();
    for name in ["an-island-with-a-long-name", "x-y"] {
        files.push(module(
            "crates/workshop/assets",
            &format!("{name}.render.js"),
            "export const A = 1;\n",
        ));
        files.push(module(
            "crates/workshop/assets",
            &format!("{name}.js"),
            &format!(
                "import {{ A }} from \"./{name}.render.js\";\nimport {{ B }} from \"./x-y.js\";\n"
            ),
        ));
    }
    let raw = generate("/", &files).unwrap();
    let text = rustfmt(&root(), &raw).unwrap();
    assert_ne!(raw, text);
    assert!(
        text.contains("    (\n        \"/an-island-with-a-long-name.render.js\",\n"),
        "{text}"
    );
    assert_eq!(rustfmt(&root(), &text).unwrap(), text);
}

#[test]
fn the_order_does_not_depend_on_the_folder() {
    let a = vec![File::local("kit.js", b"1"), File::local("chat.css", b"2")];
    let b: Vec<_> = a.iter().rev().cloned().collect();
    assert_eq!(generate("/", &a).unwrap(), generate("/", &b).unwrap());
}

/// A script in the folder `dir`.
fn module(dir: &str, name: &str, text: &str) -> File {
    File {
        name: name.to_owned(),
        dir: dir.to_owned(),
        include: format!("../../{dir}/{name}"),
        bytes: text.as_bytes().to_vec(),
        keep_path: dir.starts_with("vendor/"),
    }
}

#[test]
fn the_paths_a_script_imports_are_read_from_its_statements() {
    let text = "// import \"./not.js\";\n\
        import { Kit } from \"./kit.js\";\n\
        import {\n  a,\n  b,\n} from '../x/y.js';\n\
        import \"./side.js\";\n\
        const s = \"import x from 'no.js'\";\n\
        //   load: () => import(\"./in-a-comment.render.js\"),\n\
        island(\"x-y\", { load: () => import(\"./x-y.render.js\") });\n";
    assert_eq!(
        imports(text).unwrap(),
        ["./kit.js", "../x/y.js", "./side.js", "./x-y.render.js"]
    );
    assert!(imports("import { a } from \"./a.js\"\n").is_err());
    assert!(imports("import { a } from b;\n").is_err());
    for named_by_a_value in [
        "load(import(name));",
        "import(`./a.js`);",
        "import(\"./a.js\" + b);",
    ] {
        assert!(imports(named_by_a_value).is_err(), "{named_by_a_value}");
    }
}

#[test]
fn a_path_resolves_as_a_browser_resolves_it() {
    assert_eq!(resolve("/", "./kit.js"), "kit.js");
    assert_eq!(
        resolve("/assets/", "../../workshop/assets/kit.js"),
        "workshop/assets/kit.js"
    );
    assert_eq!(
        resolve("crates/other/assets", "../../workshop/assets/kit.js"),
        "crates/workshop/assets/kit.js"
    );
    assert_eq!(resolve("/host/", "./a/../b.js"), "host/b.js");
}

#[test]
fn each_import_is_answered_where_a_browser_asks() {
    let solid = module(
        "vendor/tehas/host/fun/kit/vendor",
        "solid.js",
        "export const html = 1;\n",
    );
    let island = module(
        "vendor/tehas/host/fun/kit",
        "island.js",
        "import { html } from \"./vendor/solid.js\";\n",
    );
    let element = module(
        "crates/workshop/assets",
        "x-y.js",
        "import { island } from \"../../../vendor/tehas/host/fun/kit/island.js\";\n\
         island(\"x-y\", { load: () => import(\"./x-y.render.js\") });\n",
    );
    let render = module(
        "crates/workshop/assets",
        "x-y.render.js",
        "import { html } from \"../../../vendor/tehas/host/fun/kit/vendor/solid.js\";\n",
    );
    let page = module(
        "crates/workshop/assets",
        "page.js",
        "import \"./x-y.js\";\n",
    );
    let all = [&solid, &island, &element, &render, &page];
    let graph = plain_graph("/", &all).unwrap();
    let map: Vec<(&str, &str)> = graph
        .map
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    // The page's entry script is at the root by its hashed name; what it
    // imports is asked for from there, and the kit asks for Solid beside
    // itself, so both of Solid's importers land on one path.
    assert_eq!(
        map,
        [
            ("/vendor/tehas/host/fun/kit/island.js", "ISLAND_JS"),
            ("/vendor/tehas/host/fun/kit/vendor/solid.js", "SOLID_JS"),
            ("/x-y.js", "X_Y_JS"),
            ("/x-y.render.js", "X_Y_RENDER_JS"),
        ]
    );
    let text = generate("/", &[solid, island, element, render, page]).unwrap();
    assert!(
        text.contains("pub const PLAIN: [(&str, &str); 4]"),
        "{text}"
    );
    // The page preloads the paths its imports ask for, not the hashed
    // names, which no import would use.
    assert!(
        text.contains(
            "pub const PAGE_JS_IMPORTS: [&str; 4] = [\n    \"/vendor/tehas/host/fun/kit/island.js\",\n    \
             \"/vendor/tehas/host/fun/kit/vendor/solid.js\",\n    \"/x-y.js\",\n    \"/x-y.render.js\",\n];"
        ),
        "{text}"
    );
}

#[test]
fn an_import_that_misses_its_file_stops_the_step() {
    // Solid is served at the site's root, but the kit asks for it beside
    // the kit, where a browser looks.
    let solid = module(
        "vendor/tehas/host/fun/kit/vendor",
        "solid.js",
        "export const html = 1;\n",
    );
    let island = module(
        "vendor/tehas/host/fun/kit",
        "island.js",
        "import { html } from \"./vendor/solid.js\";\n",
    );
    let moved = File {
        keep_path: false,
        ..solid.clone()
    };
    let err = plain_graph("/", &[&moved, &island]).unwrap_err();
    assert!(
        err.contains("/vendor/tehas/host/fun/kit/vendor/solid.js") && err.contains("/solid.js"),
        "{err}"
    );
    assert!(plain_graph("/", &[&solid, &island]).is_ok());
}

#[test]
fn a_script_that_imports_what_the_site_does_not_serve_stops_the_step() {
    let page = module(
        "crates/other/assets",
        "other.js",
        "import { Swap } from \"../../workshop/assets/swap.js\";\n",
    );
    let err = plain_graph("/assets/", &[&page]).unwrap_err();
    assert!(err.contains("does not serve"), "{err}");

    let bare = module(
        "crates/other/assets",
        "other.js",
        "import { Kit } from \"kit\";\n",
    );
    let err = plain_graph("/assets/", &[&bare]).unwrap_err();
    assert!(err.contains("relative path"), "{err}");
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
