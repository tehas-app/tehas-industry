//! The crates a Rust target's build needs, for the scan's call analysis
//! (#678). The scan builds the target in the sandbox, which has no
//! network, so `industry-patrol sync --target` fetches them first: it
//! checks out the target's tree at the tag a scan reads and runs `cargo
//! vendor --locked` on it. That downloads the crates its lockfiles name,
//! and builds nothing, so no `build.rs` runs with the network. Its
//! environment holds only PATH, HOME and a CARGO_HOME of its own: no
//! credentials.
//!
//! The crates go to `crates/<owner>/<name>/<commit>/vendor` in the
//! patrol's folder, with `fetched.json` beside them naming the commit and
//! the cargo configuration that points a build at them. The scan uses them
//! only for that commit.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::output;
use crate::scan::{self, Work};

/// The crates fetched for a target.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fetched {
    /// The commit they were fetched at.
    pub commit: String,
    /// The tag or branch the commit was read from.
    pub reference: String,
    /// A cargo configuration that builds offline from them.
    pub config: String,
}

/// The target's folder of crates in the patrol's folder `dir`.
pub fn folder(dir: &Path, target: &str) -> PathBuf {
    dir.join("crates").join(target)
}

/// The crates last fetched for `target`. None when there are none; an
/// error when the record does not read.
pub fn fetched(dir: &Path, target: &str) -> Result<Option<Fetched>, String> {
    let at = folder(dir, target).join("fetched.json");
    match std::fs::read(&at) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("{}: {e}", at.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", at.display())),
    }
}

/// The `Cargo.lock`s among a tree's paths that cargo can build from: the
/// lockfiles with a `Cargo.toml` beside them.
pub fn workspaces(paths: &[String]) -> Vec<String> {
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    scan::lockfiles(&refs)
        .into_iter()
        .filter(|p| scan::is_cargo_lock(p))
        .filter(|p| {
            let manifest = Path::new(p).with_file_name("Cargo.toml");
            paths.iter().any(|q| Path::new(q) == manifest)
        })
        .collect()
}

/// Fetches the crates of `target`, from its clone at `clone`, with the
/// toolchain in `toolchain`, into the patrol's folder `dir`. None when the
/// target has no `Cargo.lock` to build from at the tag a scan reads. A
/// failed fetch keeps the crates fetched before.
pub fn fetch(
    target: &str,
    clone: &Path,
    dir: &Path,
    toolchain: &Path,
    now: i64,
) -> Result<Option<Fetched>, String> {
    let (reference, commit) = scan::resolve(clone)?;
    let paths = scan::tree(clone, &commit)?;
    let locks = workspaces(&paths);
    if locks.is_empty() {
        return Ok(None);
    }
    let cargo = toolchain.join("bin/cargo");
    if !cargo.is_file() {
        return Err(format!("{}: missing", cargo.display()));
    }
    let work = Work::new(dir, "fetch", now);
    let src = work.0.join("src");
    scan::checkout(clone, &commit, &src)?;
    let home = work.0.join("home");
    std::fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;

    let mine = folder(dir, target);
    let at = mine.join(&commit);
    let _ = std::fs::remove_dir_all(&at);
    scan::readable_dir(&at)?;
    let vendor = at.join("vendor");
    let mut cmd = Command::new(&cargo);
    cmd.args(["vendor", "--locked", "--versioned-dirs", "--manifest-path"])
        .arg(manifest(&src, &locks[0]));
    for l in &locks[1..] {
        cmd.arg("--sync").arg(manifest(&src, l));
    }
    cmd.arg(&vendor)
        .current_dir(&work.0)
        .env_clear()
        .env("PATH", crate::sandbox::path(Some(&toolchain.join("bin"))))
        .env("HOME", &home)
        .env("CARGO_HOME", work.0.join("cargo"))
        .stdin(Stdio::null());
    let out = output(&mut cmd).map_err(|e| format!("{}: {e}", cargo.display()))?;
    if !out.status.success() {
        let _ = std::fs::remove_dir_all(&at);
        let err = String::from_utf8_lossy(&out.stderr);
        let why = err
            .lines()
            .find(|l| l.starts_with("error"))
            .or_else(|| err.lines().rev().find(|l| !l.trim().is_empty()))
            .unwrap_or("")
            .trim()
            .to_owned();
        return Err(format!("cargo vendor for {target} at {reference}: {why}"));
    }
    scan::group_readable(&at)?;
    // What cargo vendor prints is the configuration that builds from the
    // crates; with no dependency it prints none, and none is needed.
    let mut config = String::from_utf8_lossy(&out.stdout).into_owned();
    config.push_str("\n[net]\noffline = true\n");
    let f = Fetched {
        commit: commit.clone(),
        reference,
        config,
    };
    let record = mine.join("fetched.json");
    let new = mine.join("fetched.json.new");
    let text = serde_json::to_string_pretty(&f).map_err(|e| e.to_string())?;
    std::fs::write(&new, text).map_err(|e| format!("{}: {e}", new.display()))?;
    std::fs::rename(&new, &record).map_err(|e| format!("{}: {e}", record.display()))?;
    // The crates of other commits are no longer used.
    if let Ok(list) = std::fs::read_dir(&mine) {
        for e in list.flatten() {
            if e.file_name() != commit.as_str() && e.path().is_dir() {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    Ok(Some(f))
}

fn manifest(src: &Path, lock: &str) -> PathBuf {
    src.join(lock).with_file_name("Cargo.toml")
}
