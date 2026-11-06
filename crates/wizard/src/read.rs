//! Reading a checkout: search by words, and a slice of one file.

use std::fmt;
use std::path::{Component, Path};

const MAX_HITS: usize = 20;
const MAX_FILE: u64 = 256 << 10;
const MAX_LINES: u32 = 200;
const MAX_TEXT: usize = 240;
const SKIPPED_DIRS: [&str; 2] = [".git", "target"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Relative to the checkout, with `/`.
    pub path: String,
    /// From 1.
    pub line: u32,
    pub text: String,
}

/// The path is not a readable file of the checkout. The reason is not told:
/// a path outside the checkout and a path that is missing look the same.
#[derive(Debug, PartialEq, Eq)]
pub struct NotHere;

impl fmt::Display for NotHere {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("that file is not here")
    }
}

/// Lines holding any of `words`, the ones with the most words first, at most
/// 20. Symlinks are not followed. With `docs_only`, only `*.md` files and
/// files under a `docs` directory are read.
pub fn search(root: &Path, words: &str, docs_only: bool) -> Vec<Hit> {
    let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut files = Vec::new();
    walk(root, "", &mut files);
    let mut hits: Vec<(usize, Hit)> = Vec::new();
    for rel in files {
        if docs_only && !is_doc(&rel) {
            continue;
        }
        let Some(text) = read_text(&root.join(&rel)) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            let low = line.to_lowercase();
            let score = words.iter().filter(|w| low.contains(w.as_str())).count();
            if score > 0 {
                hits.push((
                    score,
                    Hit {
                        path: rel.clone(),
                        line: u32::try_from(i + 1).unwrap_or(u32::MAX),
                        text: cut(line.trim()),
                    },
                ));
            }
        }
    }
    // Stable, so equal scores stay in path and line order.
    hits.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    hits.into_iter().take(MAX_HITS).map(|(_, h)| h).collect()
}

/// `lines` lines of `path` from line `from` (counted from 1), at most 200.
pub fn file(root: &Path, path: &str, from: u32, lines: u32) -> Result<String, NotHere> {
    let rel = Path::new(path);
    let plain = rel
        .components()
        .all(|c| matches!(c, Component::Normal(n) if n != ".git"));
    if path.is_empty() || !plain {
        return Err(NotHere);
    }
    // Resolved, so a symlink that leaves the checkout is caught here.
    let root = root.canonicalize().map_err(|_| NotHere)?;
    let full = root.join(rel).canonicalize().map_err(|_| NotHere)?;
    if !full.starts_with(&root) || full.starts_with(root.join(".git")) {
        return Err(NotHere);
    }
    let text = read_text(&full).ok_or(NotHere)?;
    let skip = from.max(1) as usize - 1;
    let take = lines.clamp(1, MAX_LINES) as usize;
    Ok(text
        .lines()
        .skip(skip)
        .take(take)
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Relative paths of the files under `dir`, in order. Symlinks are left out.
fn walk(root: &Path, rel: &str, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(root.join(rel)) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let Ok(kind) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        let path = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if kind.is_dir() {
            if !SKIPPED_DIRS.contains(&name.as_str()) {
                walk(root, &path, out);
            }
        } else if kind.is_file() {
            out.push(path);
        }
    }
}

fn is_doc(rel: &str) -> bool {
    rel.ends_with(".md") || rel.split('/').any(|part| part == "docs")
}

/// The text of a file, or None when it is large, binary or not UTF-8.
fn read_text(path: &Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > MAX_FILE {
        return None;
    }
    let text = String::from_utf8(std::fs::read(path).ok()?).ok()?;
    (!text.contains('\0')).then_some(text)
}

fn cut(line: &str) -> String {
    match line.char_indices().nth(MAX_TEXT) {
        Some((at, _)) => line[..at].to_owned(),
        None => line.to_owned(),
    }
}
