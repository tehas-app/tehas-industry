//! `cargo xtask config-check --settings <path>`: proves on real settings
//! that a 1.0.x configuration loads in 2.0 once `industry upgrade` has
//! rewritten it (plan `docs/plans/2026-11-22-clean-house.md`, "The config
//! check").
//!
//! Each instance directory under the path, one that holds an
//! `industry.toml`, is copied whole to a scratch folder. The copy is
//! rewritten with `settings::rewrite`, the upgrade's own rewrite, and loaded
//! with `settings::load`, which checks every factory of it. The path itself
//! is only read. An instance is named by its directory under the path.

use std::path::{Path, PathBuf};

/// What the check found: its lines, in order, and whether any instance
/// failed.
#[derive(Debug, Default)]
pub struct Checked {
    pub lines: Vec<String>,
    pub failed: bool,
}

/// Check every instance under `settings`, copying each into `scratch`,
/// which must not be inside `settings`. A tree with no instance fails: the
/// check never passes on nothing.
pub fn config_check(settings: &Path, scratch: &Path) -> Checked {
    let mut out = Checked::default();
    let fail = |out: &mut Checked, name: &str, why: &str| {
        out.lines.push(format!("fail {name}: {why}"));
        out.failed = true;
    };
    let whole = settings.display().to_string();
    if scratch.starts_with(settings) {
        fail(
            &mut out,
            &whole,
            "the scratch folder is inside the settings",
        );
        return out;
    }
    let found = match instances(settings) {
        Ok(found) => found,
        Err(e) => {
            fail(&mut out, &whole, &e);
            return out;
        }
    };
    if found.is_empty() {
        fail(
            &mut out,
            &whole,
            "no instance directory (one with industry.toml) under it",
        );
        return out;
    }
    for (i, dir) in found.iter().enumerate() {
        let name = instance_name(settings, dir);
        let copy = scratch.join(i.to_string());
        match check_one(dir, &copy) {
            Ok(changes) => {
                for c in changes {
                    out.lines.push(format!("changed {name}: {c}"));
                }
                out.lines.push(format!("pass {name}"));
            }
            Err((changes, why)) => {
                for c in changes {
                    out.lines.push(format!("changed {name}: {c}"));
                }
                fail(&mut out, &name, &why);
            }
        }
    }
    out
}

type Failed = (Vec<settings::Change>, String);

/// Copy `dir` to `copy`, rewrite the copy and load it: the changes, or the
/// changes made before the reason it fails.
fn check_one(dir: &Path, copy: &Path) -> Result<Vec<settings::Change>, Failed> {
    copy_tree(dir, copy).map_err(|e| (Vec::new(), format!("cannot copy it: {e}")))?;
    let rewrite = settings::rewrite(copy).map_err(|e| (Vec::new(), e))?;
    rewrite
        .write()
        .map_err(|e| (Vec::new(), format!("cannot write the copy: {e}")))?;
    match settings::load(copy) {
        Ok(_) => Ok(rewrite.changes),
        Err(p) => Err((rewrite.changes, one_line(&p.to_string()))),
    }
}

fn one_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}

/// The name of the instance at `dir`: its path under `settings`, or the
/// last part of `settings` when it is the instance itself.
fn instance_name(settings: &Path, dir: &Path) -> String {
    match dir.strip_prefix(settings) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.display().to_string(),
        _ => settings
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| settings.display().to_string()),
    }
}

/// Every directory under `settings`, itself included, that holds an
/// `industry.toml`, in path order. A directory found is not searched
/// further, and `.git` is never searched.
pub fn instances(settings: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    walk(settings, &mut found)?;
    found.sort();
    Ok(found)
}

fn walk(dir: &Path, found: &mut Vec<PathBuf>) -> Result<(), String> {
    if dir.join("industry.toml").is_file() {
        found.push(dir.to_owned());
        return Ok(());
    }
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = e.path();
        if e.file_name() != ".git" && path.is_dir() {
            walk(&path, found)?;
        }
    }
    Ok(())
}

/// Copy every file under `from` to `to`, but `.git`.
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?;
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", from.display()))?;
        if e.file_name() == ".git" {
            continue;
        }
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        }
    }
    Ok(())
}
