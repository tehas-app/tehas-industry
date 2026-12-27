//! The crates' tests use this crate's scratch directory, held port and fake
//! servers, not private copies of them: a copy drifts, and the last one that
//! forgot to remove its directory filled a runner's `/tmp`.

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
/// shapes the copies had, private or public.
fn declares_a_dir(line: &str) -> bool {
    let mut line = line.trim_start();
    for vis in ["pub(crate) ", "pub(super) ", "pub "] {
        if let Some(rest) = line.strip_prefix(vis) {
            line = rest;
            break;
        }
    }
    ["Dir", "Tmp", "TmpDir", "TempDir", "TestDir", "Scratch"]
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

/// A line that makes a scratch path under the temp dir by hand. A path built
/// so has no owner to remove it, and the copies that did it leaked.
fn builds_a_temp_path(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("let ") && line.contains("= std::env::temp_dir()")
}

#[test]
fn no_test_builds_its_own_temp_path() {
    let copies: Vec<String> = test_sources()
        .iter()
        .flat_map(|(path, text)| {
            text.lines()
                .enumerate()
                .filter(|(_, l)| builds_a_temp_path(l))
                .map(move |(n, _)| format!("{}:{}", path.display(), n + 1))
        })
        .collect();
    assert!(copies.is_empty(), "use testing::TestDir: {copies:?}");
}

/// The names of the scratch directories `text` forgets: nothing removes one
/// then, and a run of one test program left a thousand of them. It sees the
/// shape they had, a `let` of a `TestDir::new` and a forget of that name.
fn forgotten_dirs(text: &str) -> Vec<&str> {
    let made: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("TestDir::new("))
        .filter_map(|l| l.trim_start().strip_prefix("let ")?.split_once(" = "))
        .map(|(name, _)| name)
        .collect();
    text.lines()
        .filter_map(|l| l.split_once("mem::forget(")?.1.split_once(')'))
        .map(|(name, _)| name)
        .filter(|name| made.contains(name))
        .collect()
}

#[test]
fn no_test_forgets_a_scratch_directory() {
    let left: Vec<String> = test_sources()
        .iter()
        .filter(|(_, text)| !forgotten_dirs(text).is_empty())
        .map(|(path, _)| path.display().to_string())
        .collect();
    assert!(left.is_empty(), "use testing::keep: {left:?}");
}

#[test]
fn no_test_declares_its_own_free_port() {
    let copies: Vec<String> = test_sources()
        .iter()
        .filter(|(_, text)| {
            text.lines().any(|l| {
                let l = l.trim_start();
                ["fn ", "pub fn ", "pub(crate) fn "]
                    .iter()
                    .any(|p| l.starts_with(&format!("{p}free_port(")))
            })
        })
        .map(|(path, _)| path.display().to_string())
        .collect();
    assert!(copies.is_empty(), "use testing::Port: {copies:?}");
}

#[test]
fn no_test_finds_a_real_caddy_by_itself() {
    let by_hand = concat!("Command::new(", "\"caddy\")");
    let copies: Vec<String> = test_sources()
        .iter()
        .filter(|(_, text)| text.contains(by_hand))
        .map(|(path, _)| path.display().to_string())
        .collect();
    assert!(copies.is_empty(), "use testing::real_caddy: {copies:?}");
}

/// A line that pulls in a test file of another crate, the way the fakes were
/// shared before they lived here.
fn includes_another_crate_s_test(line: &str) -> bool {
    line.trim_start().starts_with("#[path = \"../../")
}

#[test]
fn no_test_includes_another_crate_s_test_file() {
    let copies: Vec<String> = test_sources()
        .iter()
        .flat_map(|(path, text)| {
            text.lines()
                .enumerate()
                .filter(|(_, l)| includes_another_crate_s_test(l))
                .map(move |(n, _)| format!("{}:{}", path.display(), n + 1))
        })
        .collect();
    assert!(copies.is_empty(), "use testing's fakes: {copies:?}");
}

/// A test source that serves HTTP and mints installation tokens is a fake
/// GitHub of its own.
fn serves_a_fake_github(text: &str) -> bool {
    text.contains("serve_connection") && text.contains("access_tokens")
}

#[test]
fn no_test_serves_its_own_fake_github() {
    let copies: Vec<String> = test_sources()
        .iter()
        .filter(|(path, _)| !path.starts_with("crates/testing"))
        .filter(|(_, text)| serves_a_fake_github(text))
        .map(|(path, _)| path.display().to_string())
        .collect();
    assert!(copies.is_empty(), "a fake GitHub of its own: {copies:?}");
}

/// A test source that keeps answers that hold until another command has run
/// is a copy of the fake host, the way fleet's was of industry's.
fn keeps_a_fake_host(text: &str) -> bool {
    text.lines()
        .any(|l| l.trim_start().starts_with("until: RefCell<"))
}

#[test]
fn no_test_keeps_its_own_fake_host() {
    let copies: Vec<String> = test_sources()
        .iter()
        .filter(|(path, _)| !path.starts_with("crates/testing"))
        .filter(|(_, text)| keeps_a_fake_host(text))
        .map(|(path, _)| path.display().to_string())
        .collect();
    assert!(copies.is_empty(), "use testing::fake_host: {copies:?}");
}

#[test]
fn the_check_sees_a_copy() {
    assert!(declares_a_dir("struct Dir(PathBuf);"));
    assert!(declares_a_dir("    struct Tmp(std::path::PathBuf);"));
    assert!(declares_a_dir("pub struct Tmp(PathBuf);"));
    assert!(declares_a_dir("pub struct Tmp(pub PathBuf);"));
    assert!(declares_a_dir("pub(crate) struct Dir(PathBuf);"));
    assert!(declares_a_dir("pub struct TestDir(PathBuf);"));
    assert!(!declares_a_dir("struct Directory { path: PathBuf }"));
    assert!(builds_a_temp_path(
        "    let d = std::env::temp_dir().join(format!(\"x-{}\", 1));"
    ));
    assert!(!builds_a_temp_path(
        "        assert!(parent.starts_with(std::env::temp_dir()));"
    ));
    assert_eq!(
        forgotten_dirs("    let d = testing::TestDir::new(\"x\");\n    std::mem::forget(d);"),
        ["d"]
    );
    assert!(
        forgotten_dirs("    let d = TestDir::new(\"x\");\n    std::mem::forget(s);").is_empty()
    );
    assert!(includes_another_crate_s_test(
        "#[path = \"../../mcp/tests/fake/mod.rs\"]"
    ));
    assert!(!includes_another_crate_s_test(
        "#[path = \"common/mod.rs\"]"
    ));
    assert!(serves_a_fake_github(
        "if path.ends_with(\"/access_tokens\") {}\n.serve_connection(io, service)"
    ));
    assert!(keeps_a_fake_host(
        "pub struct Host {\n    until: RefCell<Vec<(String, String, i32, String)>>,\n}"
    ));
    assert!(!keeps_a_fake_host(
        "h.until(\"git push\", \"git ls-remote\", 0, \"\");"
    ));
    assert!(!serves_a_fake_github(
        "assert_eq!(asked, \"POST /app/installations/1/access_tokens\");"
    ));
}
