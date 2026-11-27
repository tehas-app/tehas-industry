//! The tracked-text scan the checks share: `git ls-files` with the caller's
//! arguments, filtered before anything is read, and read as text.

use std::process::Command;

use xtask::root;

/// The tracked text files: `git ls-files` with `args`, the paths `keep`
/// accepts, each read as one string.
pub(crate) fn texts(args: &[&str], keep: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    let root = root();
    let out = Command::new("git")
        .args(args)
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(out.status.success(), "git ls-files failed");
    String::from_utf8(out.stdout)
        .unwrap()
        .split('\0')
        .filter(|p| !p.is_empty() && keep(p))
        .filter_map(|p| {
            // A file deleted in the working tree but still in the index.
            let Ok(bytes) = std::fs::read(root.join(p)) else {
                return None;
            };
            // Images and fonts hold no names.
            let Ok(text) = String::from_utf8(bytes) else {
                return None;
            };
            Some((p.to_owned(), text))
        })
        .collect()
}
