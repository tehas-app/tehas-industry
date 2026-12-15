//! `cargo xtask quick`: the light check for while a change is made. The
//! format and clippy over the workspace, a build of every test, then a run
//! of only the tests of the crates the change touches. `scripts/verify.sh`
//! stays the gate before a pull request: it runs every test, and so catches
//! what a change breaks in another crate's tests.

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
