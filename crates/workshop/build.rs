//! The pages name the release they belong to. A release is tagged with the
//! industry crate's version (`release.yml` checks it), not this crate's, so
//! the chat build reads it from there and the binary carries it. The tag the
//! Interface is pinned at is read from the root's manifest the same way: the
//! workshop tells it to the Interface's program (`src/inside/`).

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

    let path = "../../Cargo.toml";
    println!("cargo:rerun-if-changed={path}");
    let toml = fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let tag = toml
        .lines()
        .find_map(|l| l.strip_prefix("interface-model = ")?.split_once("tag = \""))
        .and_then(|(_, rest)| Some(rest.split_once('"')?.0))
        .unwrap_or_else(|| panic!("{path} pins interface-model at no tag"));
    println!("cargo:rustc-env=INTERFACE_TAG={tag}");
}
