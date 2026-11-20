//! Each crate's `assets.rs` is the one `cargo xtask web` writes from the
//! files now: a script changed without the step fails the gate, and a
//! changed script gets a new name.

use xtask::root;
use xtask::web::{
    File, HASH_LEN, Loading, Source, TARGETS, Target, constant, generate, generate_as, hashed_name,
    imports, kind, module_graph, plain_graph, relative, resolve, rustfmt, target_files, text,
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
            pick: &[],
            keep_path: false,
        }],
        loading: Loading::Map,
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
        resolve("crates/wizard/assets", "../../workshop/assets/kit.js"),
        "crates/workshop/assets/kit.js"
    );
    assert_eq!(resolve("/host/", "./a/../b.js"), "host/b.js");
}

#[test]
fn the_import_map_holds_each_path_a_browser_asks_for() {
    let kit = module(
        "crates/workshop/assets",
        "kit.js",
        "export const Kit = 1;\n",
    );
    let stream = module(
        "crates/workshop/assets",
        "stream.js",
        "import { Kit } from \"./kit.js\";\n",
    );
    let page = module(
        "crates/wizard/assets",
        "wizard.js",
        "import { Stream } from \"../../workshop/assets/stream.js\";\n",
    );
    let graph = module_graph("/assets/", &[&kit, &stream, &page]).unwrap();
    let map: Vec<(&str, &str)> = graph
        .map
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    // Every script is served from /assets/, so stream.js asks for kit.js
    // there, and the page asks for stream.js where its path points.
    assert_eq!(
        map,
        [
            ("/assets/kit.js", "KIT_JS"),
            ("/workshop/assets/stream.js", "STREAM_JS"),
        ]
    );
    let preload: Vec<&String> = graph.closure["wizard.js"].iter().collect();
    assert_eq!(preload, ["KIT_JS", "STREAM_JS"], "through stream.js too");
    assert!(!graph.closure.contains_key("kit.js"), "it imports nothing");

    let text = generate("/assets/", &[kit, stream, page]).unwrap();
    assert!(text.contains("(\"/assets/kit.js\", KIT_JS)"), "{text}");
    assert!(
        text.contains("pub const WIZARD_JS_IMPORTS: [&str; 2] = [KIT_JS, STREAM_JS];"),
        "{text}"
    );
}

#[test]
fn an_island_and_the_kit_it_loads_are_in_the_import_map() {
    let solid = module(
        "vendor/tehas/host/fun/kit/vendor",
        "solid.js",
        "export const html = 1;\n",
    );
    let island = module(
        "vendor/tehas/host/fun/kit",
        "island.js",
        "export const island = 1;\n",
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
    let graph = module_graph("/", &[&solid, &island, &element, &render]).unwrap();
    let map: Vec<(&str, &str)> = graph
        .map
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        map,
        [
            ("/vendor/tehas/host/fun/kit/island.js", "ISLAND_JS"),
            ("/vendor/tehas/host/fun/kit/vendor/solid.js", "SOLID_JS"),
            ("/x-y.render.js", "X_Y_RENDER_JS"),
        ]
    );
    // The page preloads the render module and the library too: the island
    // loads them as soon as it is on the page.
    let preload: Vec<&String> = graph.closure["x-y.js"].iter().collect();
    assert_eq!(preload, ["ISLAND_JS", "SOLID_JS", "X_Y_RENDER_JS"]);
}

#[test]
fn the_workshop_serves_the_kit_and_solid() {
    let text = text(&root(), &TARGETS[0]).unwrap();
    for name in [
        "ISLAND_JS",
        "FEED_JS",
        "STATE_JS",
        "PARTS_JS",
        "KIT_CSS",
        "SOLID_JS",
    ] {
        assert!(
            text.contains(&format!("pub const {name}: &str")),
            "{name}: {text}"
        );
    }
    // No import map: the kit's own modules ask for each other beside them,
    // at the kit's path in the repository, and the server answers there.
    assert!(!text.contains("pub const IMPORTS:"), "{text}");
    for want in [
        "(\"/vendor/tehas/host/fun/kit/state.js\", STATE_JS)",
        "(\"/vendor/tehas/host/fun/kit/vendor/solid.js\", SOLID_JS)",
        "(\"/kit.js\", KIT_JS)",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    assert!(!text.contains("(\"/state.js\""), "{text}");
}

#[test]
fn with_no_import_map_each_import_is_answered_where_a_browser_asks() {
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
    let text = generate_as(Loading::Plain, "/", &[solid, island, element, render, page]).unwrap();
    assert!(!text.contains("pub const IMPORTS:"), "{text}");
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
fn with_no_import_map_an_import_that_misses_its_file_stops_the_step() {
    // The kit asks for Solid as if it lay at the site's root: with no map,
    // a browser asks where the kit is, which is not where Solid is served.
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
        "crates/wizard/assets",
        "wizard.js",
        "import { Swap } from \"../../workshop/assets/swap.js\";\n",
    );
    let err = module_graph("/assets/", &[&page]).unwrap_err();
    assert!(err.contains("does not serve"), "{err}");

    let bare = module(
        "crates/wizard/assets",
        "wizard.js",
        "import { Kit } from \"kit\";\n",
    );
    let err = module_graph("/assets/", &[&bare]).unwrap_err();
    assert!(err.contains("relative path"), "{err}");
}

#[test]
fn two_files_asked_for_at_one_path_stop_the_step() {
    let own = module("crates/wizard/assets", "a.js", "export const A = 1;\n");
    let shared = module("crates/workshop/assets", "a.js", "export const A = 2;\n");
    let page = module(
        "crates/wizard/assets",
        "p.js",
        "import { A } from \"./a.js\";\n",
    );
    let lib = module(
        "crates/workshop/assets",
        "q.js",
        "import { A } from \"./a.js\";\n",
    );
    // Both ask for /assets/a.js, one meaning each file. (The constants
    // clash too, which `generate` refuses first.)
    let err = module_graph("/assets/", &[&own, &shared, &page, &lib]).unwrap_err();
    assert!(err.contains("/assets/a.js"), "{err}");
}

#[test]
fn every_site_serves_what_its_scripts_import() {
    for target in &TARGETS {
        let text = text(&root(), target).unwrap();
        let list = match target.loading {
            Loading::Map => "pub const IMPORTS:",
            Loading::Plain => "pub const PLAIN:",
        };
        assert!(text.contains(list), "{}", target.generated);
    }
    // The wizard and the concierge import the workshop's helpers from the
    // repository's root, so a browser asks for them there from `/assets/`,
    // and they load the kit and Solid at the kit's path, as the workshop's
    // pages do: none of the three sites holds an import map.
    for target in [&TARGETS[1], &TARGETS[2]] {
        assert_eq!(target.loading, Loading::Plain, "{}", target.generated);
        let text = text(&root(), target).unwrap();
        for want in [
            "(\"/crates/workshop/assets/kit.js\", KIT_JS)",
            "\"/crates/workshop/assets/industry-ask.render.js\",\n        INDUSTRY_ASK_RENDER_JS,",
            "(\"/vendor/tehas/host/fun/kit/feed.js\", FEED_JS)",
            "(\"/vendor/tehas/host/fun/kit/vendor/solid.js\", SOLID_JS)",
        ] {
            assert!(text.contains(want), "{want}: {text}");
        }
        assert!(!text.contains("pub const IMPORTS:"), "{text}");
    }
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

/// A stylesheet's top-level rules as their selector, spaces made single,
/// and their declarations.
fn rules(css: &str) -> Vec<(String, Vec<String>)> {
    let squeeze = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    web_kit::theme::top_level_rules(css)
        .unwrap()
        .into_iter()
        .map(|rule| {
            let (head, body) = rule.split_once('{').unwrap();
            let body = body.trim_end().trim_end_matches('}');
            let decls = body
                .split(';')
                .map(squeeze)
                .filter(|d| !d.is_empty())
                .collect();
            (squeeze(head), decls)
        })
        .collect()
}

/// The workshop's pages take the base, the top bar, the panels and the foot
/// from the factory's dashboard: no stylesheet of theirs sets again what a
/// shared rule already sets for the same selector.
#[test]
fn no_page_style_repeats_a_dashboard_rule() {
    let shared = rules(&web_kit::theme::business().unwrap());
    assert_eq!(shared.len(), web_kit::theme::SHARED.len());
    let assets = xtask::read_folder(&root().join("crates/workshop/assets")).unwrap();
    for (path, bytes) in &assets {
        if !path.ends_with(".css") {
            continue;
        }
        for (selector, decls) in rules(&String::from_utf8_lossy(bytes)) {
            let Some((_, theirs)) = shared.iter().find(|(s, _)| *s == selector) else {
                continue;
            };
            let again: Vec<&String> = decls.iter().filter(|d| theirs.contains(d)).collect();
            assert!(
                again.is_empty(),
                "crates/workshop/assets/{path}: {selector} sets {again:?} again"
            );
        }
    }
}

#[test]
fn the_workshop_serves_only_the_dashboard_rules_it_shares() {
    let workshop = TARGETS
        .iter()
        .find(|t| t.generated == "crates/workshop/src/assets.rs")
        .unwrap();
    let files = target_files(&root(), workshop).unwrap();
    let business = files.iter().find(|f| f.name == "business.css").unwrap();
    assert!(
        business
            .include
            .ends_with("vendor/tehas/host/fun/business.css"),
        "{}",
        business.include
    );
    // The name holds the hash of what is served, not of the whole file.
    assert_eq!(
        business.bytes,
        web_kit::theme::business().unwrap().into_bytes()
    );
    for other in TARGETS.iter().filter(|t| t.generated != workshop.generated) {
        let files = target_files(&root(), other).unwrap();
        assert!(
            !files.iter().any(|f| f.name == "business.css"),
            "{}",
            other.generated
        );
    }
}
