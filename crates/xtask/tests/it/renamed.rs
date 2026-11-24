//! tehas's repository was renamed, and GitHub redirects the old name only
//! until the name is used again. This fails when the old name comes back as
//! a live name anywhere in the tree: the old name not followed by `-` or a
//! letter, so the names that only start with it (`tehas-industry`,
//! `tehas-obeya`, the new name) pass.
//!
//! Left out, each for a reason:
//! - `vendor/`: tehas's own files, written by `cargo xtask tehas pull` and
//!   never by hand. A fresh pull brings tehas's own text.
//! - `AGENTS.md`: its wording is the owner's.
//! - `docs/plans`, `docs/specs`, `docs/handover` and `docs/drafts`: dated
//!   records of what was true when they were written.
//! - A line that names the new name too: it tells of the rename, as the
//!   contract's "Changed in 2.0" does.
//! - The refusal's constant in the settings, the one place that writes the
//!   old name, so that `settings check` can refuse it. Tests, this file
//!   among them, make it from the new name without its suffix.

use std::process::Command;

use xtask::root;

/// The one line that writes the old name, by its file.
const REFUSAL: (&str, &str) = ("crates/settings/src/lib.rs", "const RELEASE_REPO_RENAMED");

/// The old name: the new one without its suffix.
fn old() -> &'static str {
    settings::RELEASE_REPO_DEFAULT
        .strip_suffix("-factory")
        .expect("the new name ends in -factory")
}

fn left_out(path: &str) -> bool {
    path == "AGENTS.md"
        || [
            "vendor/",
            "docs/plans/",
            "docs/specs/",
            "docs/handover/",
            "docs/drafts/",
        ]
        .iter()
        .any(|p| path.starts_with(p))
}

/// Whether `line` names the old repository as a live name, in any case,
/// as GitHub reads it.
fn names_old(line: &str) -> bool {
    let old = old();
    // ASCII lowercasing keeps every byte offset.
    let line = line.to_ascii_lowercase();
    if line.contains(settings::RELEASE_REPO_DEFAULT) {
        return false;
    }
    line.match_indices(old).any(|(at, _)| {
        !line[at + old.len()..]
            .chars()
            .next()
            .is_some_and(|c| c == '-' || c.is_alphabetic())
    })
}

fn hits(path: &str, text: &str) -> Vec<String> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| names_old(line))
        .filter(|(_, line)| !(path == REFUSAL.0 && line.starts_with(REFUSAL.1)))
        .map(|(i, line)| format!("{path}:{}: {}", i + 1, line.trim()))
        .collect()
}

/// Every file git tracks or would add, so a new file is read before its
/// commit.
fn files() -> Vec<String> {
    let out = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(root())
        .output()
        .unwrap();
    assert!(out.status.success(), "git ls-files failed");
    String::from_utf8(out.stdout)
        .unwrap()
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_old_repository_name_is_not_used() {
    let root = root();
    let mut found = Vec::new();
    for path in files().iter().filter(|p| !left_out(p)) {
        // A file deleted in the working tree but still in the index.
        let Ok(bytes) = std::fs::read(root.join(path)) else {
            continue;
        };
        // Images and fonts hold no names.
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        found.extend(hits(path, &text));
    }
    assert!(
        found.is_empty(),
        "the old name of tehas's repository; it is {} now:\n{}",
        settings::RELEASE_REPO_DEFAULT,
        found.join("\n")
    );
}

#[test]
fn the_refusal_is_still_where_the_guard_leaves_it() {
    let text = std::fs::read_to_string(root().join(REFUSAL.0)).unwrap();
    let defined: Vec<&str> = text.lines().filter(|l| l.starts_with(REFUSAL.1)).collect();
    assert_eq!(defined.len(), 1, "{defined:?}");
    assert!(names_old(defined[0]), "{}", defined[0]);
}

#[test]
fn only_the_old_name_itself_is_refused() {
    let old = old();
    for live in [
        format!("repo = \"{old}\""),
        format!("{old}#1927"),
        format!("https://github.com/{old}/releases"),
        format!("{old}.git"),
        old.to_owned(),
        old.to_uppercase(),
        format!("https://github.com/{}", old.to_uppercase()),
    ] {
        assert!(names_old(&live), "{live}");
    }
    for other in [
        format!("{old}-industry"),
        format!("{old}-obeya"),
        format!("{old}x"),
        settings::RELEASE_REPO_DEFAULT.to_owned(),
        format!("{old}, now {}", settings::RELEASE_REPO_DEFAULT),
        format!(
            "{}, now {}",
            old.to_uppercase(),
            settings::RELEASE_REPO_DEFAULT.to_uppercase()
        ),
    ] {
        assert!(!names_old(&other), "{other}");
    }
    assert!(left_out("vendor/tehas/host/labels.tsv"));
    assert!(left_out("docs/plans/2026-11-21-coding-standard-v2.md"));
    assert!(!left_out("docs/contract.md"));
    assert!(!left_out("skills/millwright/adapters/tehas/README.md"));
}
