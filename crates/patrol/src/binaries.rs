//! Whether a Cargo workspace builds a binary, read from the `Cargo.toml`
//! files of the checked-out tree. Nothing is run.
//!
//! The scanner's call analysis says which advisory functions the programs
//! it built call. For a library, its own callers reach it through its
//! public API, which the analysis does not see: a function a library
//! does not call itself can still be reached. So an analysis that covered
//! only libraries says nothing about not reached.
//!
//! The reading leans towards no binary. A binary is counted only when the
//! files plainly say one is built by `cargo build --workspace
//! --all-targets` without features: a `[[bin]]` with no
//! `required-features`, or `src/main.rs` or `src/bin/` under auto
//! discovery. A member pattern it does not follow, or a file it cannot
//! read, is an error, and the caller treats it as no binary.

use std::path::Path;

/// Whether the workspace whose `Cargo.lock` is in `dir` builds a binary.
/// An error says why it cannot tell.
pub fn has_binary(dir: &Path) -> Result<bool, String> {
    let root = read(dir)?;
    let mut packages = Vec::new();
    if root.contains_key("package") {
        packages.push(dir.to_path_buf());
    }
    if let Some(ws) = root.get("workspace") {
        let ws = ws
            .as_table()
            .ok_or_else(|| format!("{}: [workspace] is not a table", shown(dir)))?;
        let exclude = strings(ws.get("exclude"), dir, "workspace.exclude")?;
        for m in strings(ws.get("members"), dir, "workspace.members")? {
            for p in members(dir, &m)? {
                let excluded = exclude.iter().any(|e| same(&dir.join(e), &p));
                if !excluded && !packages.contains(&p) {
                    packages.push(p);
                }
            }
        }
    }
    for p in &packages {
        if package_has_binary(p)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The package folders a `members` entry names: a plain path, or one
/// whose last part is `*`. Any other pattern is an error.
fn members(dir: &Path, member: &str) -> Result<Vec<std::path::PathBuf>, String> {
    let glob = |s: &str| s.contains(['*', '?', '[', ']']);
    if !glob(member) {
        return Ok(vec![dir.join(member)]);
    }
    let Some(prefix) = member.strip_suffix("/*").filter(|p| !glob(p)) else {
        return Err(format!(
            "{}: the workspace member pattern {member:?} is not followed",
            shown(dir)
        ));
    };
    let parent = dir.join(prefix);
    let entries = std::fs::read_dir(&parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let mut found = Vec::new();
    for e in entries {
        let p = e.map_err(|e| format!("{}: {e}", parent.display()))?.path();
        if p.join("Cargo.toml").is_file() {
            found.push(p);
        }
    }
    found.sort();
    Ok(found)
}

fn package_has_binary(dir: &Path) -> Result<bool, String> {
    let t = read(dir)?;
    let Some(package) = t.get("package").and_then(toml::Value::as_table) else {
        return Err(format!("{}: no [package]", shown(dir)));
    };
    let bins = match t.get("bin") {
        None => Vec::new(),
        Some(v) => v
            .as_array()
            .ok_or_else(|| format!("{}: [[bin]] is not a list", shown(dir)))?
            .clone(),
    };
    let gated = |b: &toml::Value| b.get("required-features").is_some();
    if bins.iter().any(|b| !gated(b)) {
        return Ok(true);
    }
    // A gated [[bin]] may be the one auto discovery would find; it is not
    // built without its features, so discovery is not trusted then.
    let auto = package
        .get("autobins")
        .map_or(Some(true), toml::Value::as_bool)
        .ok_or_else(|| format!("{}: package.autobins is not true or false", shown(dir)))?;
    if !auto || !bins.is_empty() {
        return Ok(false);
    }
    if dir.join("src/main.rs").is_file() {
        return Ok(true);
    }
    let Ok(entries) = std::fs::read_dir(dir.join("src/bin")) else {
        return Ok(false);
    };
    for e in entries.flatten() {
        let p = e.path();
        if (p.is_file() && p.extension().is_some_and(|x| x == "rs")) || p.join("main.rs").is_file()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn read(dir: &Path) -> Result<toml::Table, String> {
    let path = dir.join("Cargo.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", shown(&path)))?;
    text.parse::<toml::Table>()
        .map_err(|e| format!("{}: {}", shown(&path), e.message()))
}

fn strings(v: Option<&toml::Value>, dir: &Path, key: &str) -> Result<Vec<String>, String> {
    let Some(v) = v else {
        return Ok(Vec::new());
    };
    let bad = || format!("{}: {key} is not a list of paths", shown(dir));
    v.as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|s| s.as_str().map(str::to_owned).ok_or_else(bad))
        .collect()
}

/// Whether two paths name the same folder, `.` parts left out.
fn same(a: &Path, b: &Path) -> bool {
    let cur = |c: &std::path::Component| matches!(c, std::path::Component::CurDir);
    a.components()
        .filter(|c| !cur(c))
        .eq(b.components().filter(|c| !cur(c)))
}

fn shown(p: &Path) -> String {
    p.display().to_string()
}
