//! The helpers the page scripts share live in `assets/kit.js` alone. The
//! workshop's pages, the ticket wizard and the concierge all load it, so a
//! second copy in any of their scripts would drift from it unnoticed.

use std::path::Path;

/// Every page script of the three sites, by name, with its text.
fn scripts() -> Vec<(String, String)> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut out = Vec::new();
    for site in ["workshop", "wizard", "concierge"] {
        let dir = crates.join(site).join("assets");
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "js") {
                let name = format!("{site}/{}", path.file_name().unwrap().to_string_lossy());
                out.push((name, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    out
}

#[test]
fn each_shared_helper_has_one_definition() {
    let scripts = scripts();
    assert!(
        scripts.len() >= 8,
        "{:?}",
        scripts.iter().map(|s| &s.0).collect::<Vec<_>>()
    );
    for (name, text) in &scripts {
        if name == "workshop/kit.js" {
            continue;
        }
        for copy in [
            "function el(",
            "function make(",
            "function ago(",
            "document.createElement(tag)",
            "#([1-9]",
            " min ago",
        ] {
            assert!(!text.contains(copy), "{name} has its own {copy:?}");
        }
    }
    let kit = &scripts.iter().find(|s| s.0 == "workshop/kit.js").unwrap().1;
    for one in ["function el(", "function linked(", "function ago("] {
        assert_eq!(kit.matches(one).count(), 1, "{one}");
    }
}

/// The helpers' behaviour, run in the helpers' own file, in Node
/// ([`testing::node`]).
#[test]
fn the_helpers_do_what_they_say() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let page = dir.join("kit_page.js");
    let Some(out) = testing::node::run(&dir, &[page.as_os_str()], "kit.js's tests") else {
        return;
    };
    assert!(
        out.status.success(),
        "kit.js:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
