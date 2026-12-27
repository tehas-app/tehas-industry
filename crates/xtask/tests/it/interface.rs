//! The Interface is pinned by one tag. While a page is changed, a local
//! checkout may stand in for it through `.cargo/interface.toml`
//! (`docs/pages.md`), which git ignores. Nothing of that may be committed:
//! this fails on what it leaves in `Cargo.lock`, and on the other ways to
//! take the crates from anywhere but a tag. It also asks cargo where the
//! crates of this build come from, and its copy of the repository which
//! commit the tag is.

use std::path::{Path, PathBuf};
use std::process::Command;

use testing::node::tell;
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
    let sources: std::collections::BTreeSet<_> = locked.iter().map(|(_, s)| s).collect();
    if sources.len() > 1 {
        out.push(format!("Cargo.lock: one commit for all, not {sources:?}"));
    }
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

/// What `program` prints with `args`, run at the root, or what it said.
fn asked(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .current_dir(root())
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// The Interface's crates as cargo resolves them here: name, source and
/// folder. Cargo reads its settings files for it, so a `paths` in one, which
/// leaves `Cargo.lock` as it was, shows as a crate with no source.
fn resolved() -> Vec<(String, String, PathBuf)> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let rustc = asked("rustc", &["-vV"]).unwrap();
    let host = rustc.lines().find_map(|l| l.strip_prefix("host: "));
    let args = ["metadata", "--locked", "--format-version", "1"];
    // This host's crates alone, which the build has fetched.
    let args = [&args[..], &["--filter-platform", host.unwrap()]].concat();
    let text = asked(&cargo, &args).unwrap_or_else(|e| panic!("cargo metadata: {e}"));
    let doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    let packages = doc["packages"].as_array().unwrap().iter();
    packages
        .filter_map(|p| {
            let name = p["name"].as_str()?;
            name.starts_with(PREFIX).then(|| {
                let source = p["source"].as_str().unwrap_or("a local folder");
                let manifest = Path::new(p["manifest_path"].as_str().unwrap());
                let folder = manifest.parent().unwrap().canonicalize().unwrap();
                (name.to_owned(), source.to_owned(), folder)
            })
        })
        .collect()
}

/// Set where the tag was fetched before the tests (verify.yml): not knowing
/// the tag's commit is then a failure.
const MUST: &str = "INDUSTRY_TEST_PIN";

/// Cargo.lock names the commit beside the tag, and `cargo update --precise`
/// changes the commit alone. A build with `--locked` in an empty CARGO_HOME
/// fetches that commit and no tag, so there the tag's commit is not known
/// without the network, and the test says so.
#[test]
fn this_build_s_interface_is_the_tag_s_commit() {
    let crates = resolved();
    // The four that industry is built of, and the program with the five it
    // brings, which the workshop's tests start.
    assert_eq!(crates.len(), 10, "{crates:?}");
    let source = format!("git+{URL}?tag=");
    for (name, from, folder) in &crates {
        assert!(
            from.starts_with(&source),
            "{name} is from {from}, {}, not the pinned tag (docs/pages.md)",
            folder.display()
        );
        assert_eq!(*from, crates[0].1, "{name}: one commit for all");
    }
    let (tag, commit) = crates[0].1[source.len()..].split_once('#').unwrap();

    let pages = crates.iter().find(|c| c.0.ends_with("-pages")).unwrap();
    let built = Path::new(workshop::ASSETS_DIR).canonicalize().unwrap();
    assert_eq!(built, pages.2.join("assets"), "the pages this build drew");

    // <CARGO_HOME>/git/checkouts/<repository>/<commit>/crates/pages, and the
    // repository itself is <CARGO_HOME>/git/db/<repository>.
    let checkout = pages.2.ancestors().nth(2).unwrap();
    let git = |dir: &Path, rev: &str| {
        let dir = dir.to_str().unwrap();
        let rev = format!("{rev}^{{commit}}");
        asked(
            "git",
            &["-C", dir, "rev-parse", "--verify", "--quiet", &rev],
        )
    };
    assert_eq!(git(checkout, "HEAD").as_deref(), Ok(commit), "its checkout");
    let repository = checkout.parent().unwrap();
    let db = repository.ancestors().nth(2).unwrap().join("db");
    let db = db.join(repository.file_name().unwrap());
    // Cargo keeps a tag it fetched alone under the first name, and under the
    // second after it fetched everything, as `--precise` makes it.
    let tagged: Vec<String> = ["refs/remotes/origin/tags", "refs/tags"]
        .iter()
        .filter_map(|at| git(&db, &format!("{at}/{tag}")).ok())
        .collect();
    for tagged in &tagged {
        assert_eq!(commit, tagged, "Cargo.lock's commit is not {tag}'s");
    }
    if tagged.is_empty() {
        let line = format!(
            "SKIPPED the Interface's pin: cargo has not fetched {tag} here, so whether \
                 {commit} is its commit was not checked and the gate is not whole. \
                 cargo update -p {PREFIX}pages --dry-run fetches it.\n"
        );
        assert!(std::env::var_os(MUST).is_none(), "{line}");
        tell(&line);
    }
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
    let other = held.replace("pages", "site").replace("#ab", "#cd");
    assert_ne!(count(&good, &format!("{held}{other}")), 0, "two commits");
    assert_ne!(
        count(&good, &lock(&format!("source = \"git+{URL}?tag=v2#ab\"\n"))),
        0,
        "the tag moved and the lock file did not"
    );
}
