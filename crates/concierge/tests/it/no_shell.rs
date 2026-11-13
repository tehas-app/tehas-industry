//! The limit on what the service can do is what is in it, so the source is
//! read: a visitor's words must have no path to a process.

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn source_text() -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    sources(&root().join("src"), &mut files);
    assert!(!files.is_empty());
    files
        .into_iter()
        .map(|p| {
            let text = fs::read_to_string(&p).unwrap();
            (p, text)
        })
        .collect()
}

fn manifest() -> String {
    fs::read_to_string(root().join("Cargo.toml")).unwrap()
}

#[test]
fn the_crate_runs_no_process() {
    for (path, text) in source_text() {
        for word in ["process::Command", "tokio::process", "Command::new"] {
            assert!(!text.contains(word), "{} holds {word}", path.display());
        }
    }
    assert!(!manifest().contains("\"process\""));
}

#[test]
fn the_crate_does_not_depend_on_the_chat() {
    for line in manifest().lines() {
        let name = line.split('=').next().unwrap_or("").trim();
        assert_ne!(name, "chat", "{line}");
        assert!(!line.contains("../chat"), "{line}");
    }
}

#[test]
fn the_crate_takes_the_workspace_lints() {
    // The workspace forbids unsafe only for a crate that takes its lints.
    assert!(manifest().contains("[lints]\nworkspace = true"));
    for (path, text) in source_text() {
        assert!(!text.contains("allow(unsafe"), "{}", path.display());
    }
}

#[test]
fn the_factory_s_published_files_are_never_read() {
    for (path, text) in source_text() {
        for word in ["/live/", "live/", "/live"] {
            assert!(!text.contains(word), "{} holds {word}", path.display());
        }
    }
}
