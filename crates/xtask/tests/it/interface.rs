//! The Interface is pinned by one tag. While a page is changed, a local
//! checkout may stand in for it through `.cargo/interface.toml`
//! (`docs/pages.md`), which git ignores. Nothing of that may be committed:
//! this fails on what it leaves in `Cargo.lock`, and on the other ways to
//! take the crates from anywhere but a tag.

use xtask::root;

use super::texts::texts;

const URL: &str = "https://github.com/tehas-app/tehas-interface";
const PREFIX: &str = "tehas-interface-";

fn table(name: &str, text: &str) -> toml::Table {
    text.parse().unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// What in `files`, each a path and its text, takes an Interface crate from
/// anywhere but the one tag of [`URL`]: the root manifest, the lock file
/// and cargo's settings.
fn strays(files: &[(&str, &str)]) -> Vec<String> {
    let mut out = Vec::new();
    let mut tags = std::collections::BTreeSet::new();
    let mut locked = Vec::new();
    for (path, text) in files {
        let doc = table(path, text);
        for key in ["patch", "replace", "paths", "source"] {
            if doc.contains_key(key) {
                out.push(format!("{path} has [{key}]"));
            }
        }
        let deps = doc
            .get("workspace")
            .and_then(|w| w.get("dependencies"))
            .and_then(toml::Value::as_table);
        for (name, dep) in deps.into_iter().flatten() {
            let of = |key: &str| dep.get(key).and_then(toml::Value::as_str);
            if !of("package").unwrap_or(name).starts_with(PREFIX) {
                continue;
            }
            match (of("git"), of("tag")) {
                (Some(URL), Some(tag)) if of("path").is_none() => {
                    tags.insert(tag.to_owned());
                }
                _ => out.push(format!("{path}: {name} is not a tag of {URL}")),
            }
        }
        for package in doc
            .get("package")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
        {
            let of = |key: &str| package.get(key).and_then(toml::Value::as_str);
            if let Some(name) = of("name").filter(|n| n.starts_with(PREFIX)) {
                locked.push((name.to_owned(), of("source").unwrap_or("").to_owned()));
            }
        }
    }
    let tags: Vec<String> = tags.into_iter().collect();
    let [tag] = tags.as_slice() else {
        out.push(format!("one tag for every Interface crate, not {tags:?}"));
        return out;
    };
    let want = format!("git+{URL}?tag={tag}#");
    if locked.is_empty() {
        out.push("Cargo.lock holds no Interface crate".to_owned());
    }
    for (name, source) in locked {
        if !source.starts_with(&want) {
            out.push(format!(
                "Cargo.lock: {name} is from {source:?}, not {tag}: remove \
                 .cargo/interface.toml and run git checkout Cargo.lock (docs/pages.md)"
            ));
        }
    }
    out
}

#[test]
fn the_interface_is_taken_by_one_tag_alone() {
    let files = texts(
        &["ls-files", "-z", "Cargo.toml", "Cargo.lock", ".cargo"],
        |_| true,
    );
    let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        paths,
        [".cargo/config.toml", "Cargo.lock", "Cargo.toml"],
        "a local checkout's .cargo/interface.toml is never committed"
    );
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    assert_eq!(strays(&files), [""; 0]);
}

#[test]
fn the_local_checkout_s_file_is_read_and_ignored() {
    let read = |path: &str| std::fs::read_to_string(root().join(path)).unwrap();
    let config = table("config", &read(".cargo/config.toml"));
    assert_eq!(
        config["include"].to_string(),
        r#"[{ optional = true, path = "interface.toml" }]"#
    );
    assert!(
        read(".gitignore")
            .lines()
            .any(|l| l == "/.cargo/interface.toml")
    );
}

#[test]
fn anything_but_one_tag_is_a_stray() {
    let dep = |from: &str| {
        format!("[workspace.dependencies]\ni = {{ package = \"{PREFIX}pages\", {from} }}\n")
    };
    let lock = |source: &str| format!("[[package]]\nname = \"{PREFIX}pages\"\n{source}");
    let good = dep(&format!("git = \"{URL}\", tag = \"v1\""));
    let held = lock(&format!("source = \"git+{URL}?tag=v1#ab\"\n"));
    let count = |manifest: &str, lock: &str| {
        strays(&[("Cargo.toml", manifest), ("Cargo.lock", lock)]).len()
    };
    assert_eq!(count(&good, &held), 0);

    let patched = format!("{good}[patch.\"{URL}\"]\n{PREFIX}pages = {{ path = \"../i\" }}\n");
    let two =
        format!("{good}j = {{ package = \"{PREFIX}site\", git = \"{URL}\", tag = \"v2\" }}\n");
    for manifest in [
        patched,
        two,
        dep("path = \"../interface/crates/pages\""),
        dep(&format!("git = \"{URL}\", branch = \"main\"")),
        dep(&format!("git = \"{URL}\", rev = \"ab\"")),
        dep("git = \"https://example.org/fork\", tag = \"v1\""),
    ] {
        assert_ne!(count(&manifest, &held), 0, "{manifest}");
    }
    // What a build with a local checkout in place writes: no source.
    for source in ["", "source = \"git+https://example.org/fork?tag=v1#ab\"\n"] {
        assert_ne!(count(&good, &lock(source)), 0, "{source}");
    }
    assert_ne!(
        count(&good, &lock(&format!("source = \"git+{URL}?tag=v2#ab\"\n"))),
        0,
        "the tag moved and the lock file did not"
    );
}
