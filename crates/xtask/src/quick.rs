//! `cargo xtask quick`: the light check for while a change is made. The
//! format and clippy over the workspace, then the tests of the crates the
//! change touches. `scripts/verify.sh` stays the gate before a pull request:
//! it runs every test, and so catches what a change breaks in another crate's
//! tests.

use std::collections::BTreeSet;
use std::path::Path;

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

/// The cargo arguments that run those tests, or None for no test.
pub fn test_args(tests: &Tests) -> Option<Vec<String>> {
    let mut args: Vec<String> = ["test", "--locked", "--all-targets"]
        .map(String::from)
        .to_vec();
    match tests {
        Tests::None => return None,
        Tests::All => args.push("--workspace".into()),
        Tests::Packages(names) => {
            for name in names {
                args.push("-p".into());
                args.push(name.clone());
            }
        }
    }
    Some(args)
}
