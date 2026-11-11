//! The scores name the release that scored them. A release is tagged with the
//! industry crate's version (`release.yml` checks it), not this crate's, so
//! the engineer reads it from there and the binary carries it.

use std::fs;

fn main() {
    let path = "../industry/Cargo.toml";
    println!("cargo:rerun-if-changed={path}");
    let toml = fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    // The first `version = "..."` line, as release.yml reads it.
    let version = toml
        .lines()
        .find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"'))
        .unwrap_or_else(|| panic!("{path} has no version line"));
    println!("cargo:rustc-env=INDUSTRY_VERSION={version}");
}
