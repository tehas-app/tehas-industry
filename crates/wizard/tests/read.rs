use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use wizard::read::{NotHere, file, search};

/// A test directory, removed when the test ends.
struct Tmp(PathBuf);

impl std::ops::Deref for Tmp {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Tmp {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "wizard-read-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

fn put(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

#[test]
fn a_path_with_dot_dot_is_not_here() {
    let base = dir();
    let root = base.join("repo");
    put(&root, "a.txt", "inside");
    put(&base, "secret.txt", "outside");
    assert_eq!(file(&root, "../secret.txt", 1, 10), Err(NotHere));
    assert_eq!(file(&root, "x/../a.txt", 1, 10), Err(NotHere));
    assert_eq!(file(&root, "a.txt", 1, 10).unwrap(), "inside");
}

#[test]
fn an_absolute_path_is_not_here() {
    let root = dir();
    put(&root, "a.txt", "inside");
    let abs = root.join("a.txt");
    assert_eq!(file(&root, abs.to_str().unwrap(), 1, 10), Err(NotHere));
}

#[test]
fn a_symlink_out_of_the_checkout_is_not_here() {
    let base = dir();
    let root = base.join("repo");
    put(&root, "a.txt", "inside");
    put(&base, "secret.txt", "outside");
    symlink(base.join("secret.txt"), root.join("link.txt")).unwrap();
    symlink(&*base, root.join("up")).unwrap();
    assert_eq!(file(&root, "link.txt", 1, 10), Err(NotHere));
    assert_eq!(file(&root, "up/secret.txt", 1, 10), Err(NotHere));
    // Search does not follow it either.
    assert!(search(&root, "outside", false).is_empty());
}

#[test]
fn file_gives_a_slice_of_at_most_200_lines() {
    let root = dir();
    let text: String = (1..=300).map(|i| format!("line {i}\n")).collect();
    put(&root, "long.txt", &text);
    let got = file(&root, "long.txt", 10, 1000).unwrap();
    assert_eq!(got.lines().count(), 200);
    assert!(got.starts_with("line 10\n"));
    assert_eq!(file(&root, "long.txt", 3, 2).unwrap(), "line 3\nline 4");
    assert_eq!(file(&root, "nope.txt", 1, 2), Err(NotHere));
    assert_eq!(file(&root, ".", 1, 2), Err(NotHere));
}

#[test]
fn search_skips_target_and_git() {
    let root = dir();
    put(&root, "src/a.rs", "needle here");
    put(&root, "target/debug/b.rs", "needle there");
    put(&root, ".git/config", "needle in git");
    put(&root, "bin.dat", "needle\0binary");
    put(
        &root,
        "big.txt",
        &format!("needle {}", "x".repeat(300 << 10)),
    );
    let hits = search(&root, "needle", false);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "src/a.rs");
    assert_eq!(hits[0].line, 1);
    assert_eq!(hits[0].text, "needle here");
}

#[test]
fn search_returns_at_most_20() {
    let root = dir();
    let text: String = (0..50).map(|i| format!("needle {i}\n")).collect();
    put(&root, "a.txt", &text);
    put(&root, "b.txt", &text);
    assert_eq!(search(&root, "needle", false).len(), 20);
}

#[test]
fn search_puts_lines_with_more_of_the_words_first() {
    let root = dir();
    put(&root, "a.txt", "alpha\nalpha beta\n");
    let hits = search(&root, "Alpha BETA", false);
    assert_eq!(hits[0].line, 2);
    assert_eq!(hits[1].line, 1);
}

#[test]
fn docs_only_reads_markdown() {
    let root = dir();
    put(&root, "README.md", "needle readme");
    put(&root, "docs/spec.txt", "needle spec");
    put(&root, "src/a.rs", "needle code");
    let mut paths: Vec<String> = search(&root, "needle", true)
        .into_iter()
        .map(|h| h.path)
        .collect();
    paths.sort();
    assert_eq!(paths, ["README.md", "docs/spec.txt"]);
    assert_eq!(search(&root, "needle", false).len(), 3);
}

#[test]
fn a_symlink_into_dot_git_is_not_here() {
    let root = dir();
    put(&root, ".git/config", "secret");
    symlink(root.join(".git"), root.join("g")).unwrap();
    assert_eq!(file(&root, "g/config", 1, 10), Err(NotHere));
    assert_eq!(file(&root, ".git/config", 1, 10), Err(NotHere));
}
