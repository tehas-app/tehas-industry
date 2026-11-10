//! The crates' tests use this crate's scratch directory and free port, not
//! private copies of them: a copy drifts, and the last one that forgot to
//! remove its directory filled a runner's `/tmp`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Every tracked test source under crates/, by path and text.
fn test_sources() -> Vec<(PathBuf, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new("git")
        .args(["ls-files", "crates/*/tests/*.rs", "crates/*/tests/**/*.rs"])
        .current_dir(&root)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git ls-files failed");
    let files: Vec<PathBuf> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(PathBuf::from)
        .collect();
    assert!(files.len() > 20, "git tracks too few test files");
    files
        .into_iter()
        .filter_map(|f| {
            // A file staged for deletion is still listed until committed.
            let text = std::fs::read_to_string(root.join(&f)).ok()?;
            Some((f, text))
        })
        .collect()
}

/// A line that declares a type of its own for a scratch directory, the
/// shapes the copies had.
fn declares_a_dir(line: &str) -> bool {
    let line = line.trim_start();
    ["Dir", "Tmp", "TmpDir", "TempDir", "Scratch"]
        .iter()
        .any(|name| line.starts_with(&format!("struct {name}(")))
}

#[test]
fn no_test_declares_its_own_scratch_directory() {
    let copies: Vec<String> = test_sources()
        .iter()
        .flat_map(|(path, text)| {
            text.lines()
                .enumerate()
                .filter(|(_, l)| declares_a_dir(l))
                .map(move |(n, _)| format!("{}:{}", path.display(), n + 1))
        })
        .collect();
    assert!(copies.is_empty(), "use testing::TestDir: {copies:?}");
}

#[test]
fn no_test_declares_its_own_free_port() {
    let copies: Vec<String> = test_sources()
        .iter()
        .filter(|(_, text)| {
            text.lines()
                .any(|l| l.trim_start().starts_with("fn free_port("))
        })
        .map(|(path, _)| path.display().to_string())
        .collect();
    assert!(copies.is_empty(), "use testing::free_port: {copies:?}");
}

#[test]
fn the_check_sees_a_copy() {
    assert!(declares_a_dir("struct Dir(PathBuf);"));
    assert!(declares_a_dir("    struct Tmp(std::path::PathBuf);"));
    assert!(!declares_a_dir("pub struct TestDir(PathBuf);"));
    assert!(!declares_a_dir("struct Directory { path: PathBuf }"));
}
