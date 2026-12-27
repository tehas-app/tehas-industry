//! `cargo xtask quick`: the light check for while a change is made. The
//! format and clippy over the workspace, a build of every test, then a run
//! of only the tests of the crates the change touches. `scripts/verify.sh
//! --changed` is the light check of a pull request: it adds the packages
//! that depend on the changed ones ([`gate_tests`]). The whole gate runs
//! every test.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Which tests the light check runs.
#[derive(Debug, PartialEq, Eq)]
pub enum Tests {
    /// No test: the change is only documentation.
    None,
    /// The tests of these packages.
    Packages(BTreeSet<String>),
    /// Every test: the change is outside one crate (the lock file, the
    /// vendored factory files, a script a test reads).
    All,
}

/// The tests for changed paths, relative to the repository root.
/// `package` names the package of a folder under crates/, or None when that
/// folder is no package.
pub fn tests_for(changed: &[String], package: impl Fn(&str) -> Option<String>) -> Tests {
    let mut packages = BTreeSet::new();
    for path in changed {
        if path.starts_with("docs/") {
            continue;
        }
        let Some(rest) = path.strip_prefix("crates/") else {
            return Tests::All;
        };
        let Some((dir, _)) = rest.split_once('/') else {
            return Tests::All;
        };
        match package(dir) {
            Some(name) => {
                packages.insert(name);
            }
            None => return Tests::All,
        }
    }
    if packages.is_empty() {
        Tests::None
    } else {
        Tests::Packages(packages)
    }
}

/// The package name in a crate's Cargo.toml: the `name` of its [package].
pub fn package_name(cargo_toml: &str) -> Option<String> {
    let mut in_package = false;
    for line in cargo_toml.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(value) = line.strip_prefix("name") {
            let value = value.trim_start().strip_prefix('=')?.trim();
            return Some(value.trim_matches('"').to_string());
        }
    }
    None
}

/// The package of the folder crates/<dir> under root, if it is one.
pub fn package_of(root: &Path, dir: &str) -> Option<String> {
    let text = std::fs::read_to_string(root.join("crates").join(dir).join("Cargo.toml")).ok()?;
    package_name(&text)
}

/// The build of every test, as the gate builds them: the same packages give
/// the same features, so it reuses the gate's build and the gate reuses it.
/// A build of a few packages alone would resolve tokio without industry's
/// test-util and compile everything above tokio a second time.
pub const BUILD: [&str; 6] = [
    "test",
    "--workspace",
    "--all-targets",
    "--locked",
    "--no-run",
    "--message-format=json-render-diagnostics",
];

/// A test executable cargo built, and the folder of the package it tests.
#[derive(Debug, PartialEq, Eq)]
pub struct Executable {
    pub package_dir: PathBuf,
    pub path: PathBuf,
}

/// The test executables in cargo's JSON messages, one message per line.
pub fn executables(messages: &str) -> Vec<Executable> {
    messages
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|m| m["reason"] == "compiler-artifact" && m["profile"]["test"] == true)
        .filter_map(|m| {
            let path = m["executable"].as_str()?;
            let manifest = Path::new(m["manifest_path"].as_str()?);
            Some(Executable {
                package_dir: manifest.parent()?.to_path_buf(),
                path: PathBuf::from(path),
            })
        })
        .collect()
}

/// The program `name` in cargo's JSON messages of [`BUILD`], which builds
/// each program beside the tests that run it.
pub fn program(messages: &str, name: &str) -> Option<PathBuf> {
    messages
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|m| m["reason"] == "compiler-artifact" && m["profile"]["test"] == false)
        .filter(|m| m["target"]["name"] == name && m["target"]["kind"][0] == "bin")
        .find_map(|m| m["executable"].as_str().map(PathBuf::from))
}

/// The packages whose tests read files under docs/: the workshop takes a
/// spec into a test with include_str!, and xtask's check of renamed names
/// scans the documents. A change in docs/ runs their tests in
/// the gate's selection, where the quick check runs none.
pub const DOCS_READERS: [&str; 2] = ["workshop", "xtask"];

/// The selection of `scripts/verify.sh --changed`, the light check of a pull
/// request: the tests [`tests_for`] names, and those of [`DOCS_READERS`] for
/// a change in docs/. nextest then runs the tests of each named package and
/// of every package that depends on one ([`selection_line`]).
pub fn gate_tests(changed: &[String], package: impl Fn(&str) -> Option<String>) -> Tests {
    let docs = changed.iter().any(|p| p.starts_with("docs/"));
    let readers = || DOCS_READERS.iter().map(|n| n.to_string());
    match tests_for(changed, package) {
        Tests::All => Tests::All,
        Tests::None if docs => Tests::Packages(readers().collect()),
        Tests::None => Tests::None,
        Tests::Packages(mut names) => {
            if docs {
                names.extend(readers());
            }
            Tests::Packages(names)
        }
    }
}

/// The line `cargo xtask changed` prints for the gate: `none`, `all`, or
/// `filter ` and a nextest filterset of the named packages and of every
/// package that depends on one of them.
pub fn selection_line(tests: &Tests) -> String {
    match tests {
        Tests::None => "none".into(),
        Tests::All => "all".into(),
        Tests::Packages(names) => {
            let set: Vec<String> = names.iter().map(|n| format!("rdeps(={n})")).collect();
            format!("filter {}", set.join(" | "))
        }
    }
}
