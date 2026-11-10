//! The workspace lists its member crates by name, so an untracked folder
//! under crates/ does not change what cargo builds. This keeps that list
//! the same as the crates git tracks.

use std::path::Path;
use std::process::Command;

#[test]
fn the_workspace_members_are_the_tracked_crates() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(
        !manifest.contains("\"crates/*\""),
        "members must name each crate, not glob crates/*"
    );
    let mut members: Vec<String> = manifest
        .lines()
        .map(str::trim)
        .filter_map(|l| l.strip_prefix("\"crates/"))
        .filter_map(|l| l.strip_suffix("\","))
        .map(String::from)
        .collect();
    members.sort();

    let out = Command::new("git")
        .args(["ls-files", "crates/*/Cargo.toml"])
        .current_dir(&root)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git ls-files failed");
    let mut tracked: Vec<String> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|l| l.strip_prefix("crates/"))
        .filter_map(|l| l.strip_suffix("/Cargo.toml"))
        .filter(|name| !name.contains('/'))
        .map(String::from)
        .collect();
    tracked.sort();

    assert!(!tracked.is_empty(), "git tracks no crate under crates/");
    assert_eq!(
        members, tracked,
        "Cargo.toml members and tracked crates differ"
    );
}
