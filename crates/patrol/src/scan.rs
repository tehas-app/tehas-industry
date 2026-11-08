//! One scan of a target (spec, "The scan"): its lockfiles at its newest
//! release tag, or its default branch when it has none, read from a local
//! clone without writing there, and run through the pinned scanner in the
//! sandbox against the local copy.
//!
//! It fails closed. A scanner that is missing or not the pinned one, a copy
//! that is missing or over [`MAX_AGE`](crate::MAX_AGE), no lockfile, no
//! lockfile the scanner reads, a sandbox that cannot be made, a scanner
//! error or output that does not read each stop it before it reports
//! anything. A lockfile the scanner does not read is reported by name as
//! not covered.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use serde::Serialize;

use crate::copy::Copy;
use crate::sandbox::{NOT_MADE, Run, Sandbox};
use crate::{Binary, Candidate, MAX_AGE, output, parse, sha256_hex};

/// The lockfiles looked for, by file name. The scanner reads all of them
/// but `bun.lockb`, Bun's old binary one, which is then not covered.
pub const LOCKFILES: [&str; 7] = [
    "Cargo.lock",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "bun.lock",
    "bun.lockb",
    "yarn.lock",
    "pnpm-lock.yaml",
];

/// What a scan needs besides the target.
pub struct Options {
    /// The patrol's folder, which holds the copy.
    pub dir: PathBuf,
    pub scanner: Binary,
    pub sandbox: Sandbox,
    /// Seconds since the epoch.
    pub now: i64,
}

/// What a scan found, when it could look.
#[derive(Debug, Serialize)]
pub struct Report {
    pub target: String,
    /// The tag read, or the default branch when there is no release tag.
    pub reference: String,
    pub commit: String,
    pub copy_synced_at: i64,
    /// The lockfiles the scanner read.
    pub lockfiles: Vec<Lockfile>,
    /// The lockfiles found that the scanner did not read.
    pub not_covered: Vec<String>,
    pub candidates: Vec<Candidate>,
    /// Every package the scanner read, for the record (`industry-patrol
    /// done`); left out of the JSON, which the session reads.
    #[serde(skip)]
    pub packages: std::collections::BTreeSet<String>,
}

#[derive(Debug, Serialize)]
pub struct Lockfile {
    pub path: String,
    pub sha256: String,
}

/// Removes the scan's folder when dropped.
struct Work(PathBuf);

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Scan `target` from its clone at `clone`.
pub fn scan(target: &str, clone: &Path, o: &Options) -> Result<Report, String> {
    o.scanner.check().map_err(|e| format!("the scanner: {e}"))?;
    let copy = Copy::open(&o.dir)?;
    let age = copy.age(o.now);
    if age > MAX_AGE {
        return Err(format!(
            "the advisory copy is {} days old, over the limit of {}: run industry-patrol sync",
            age / 86_400,
            MAX_AGE / 86_400
        ));
    }
    let kev = copy.kev()?;

    let tags = git(clone, &["tag", "--list"])?;
    let tags: Vec<&str> = tags.lines().collect();
    let reference = match newest_release(&tags) {
        Some(t) => t,
        None => default_branch(clone),
    };
    let commit = git(
        clone,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{reference}^{{commit}}"),
        ],
    )
    .map_err(|_| format!("{}: no commit at {reference}", clone.display()))?
    .trim()
    .to_owned();
    let tree = git(clone, &["ls-tree", "-r", "-z", "--name-only", &commit])?;
    let paths: Vec<&str> = tree.split('\0').filter(|p| !p.is_empty()).collect();
    let found = lockfiles(&paths);
    if found.is_empty() {
        return Err(format!(
            "{target} has no lockfile at {reference}; it cannot be patrolled"
        ));
    }

    // In the patrol's folder, which the sandbox's user may read through
    // its group: not in the caller's temporary folder, which it may not.
    static RUNS: AtomicU32 = AtomicU32::new(0);
    let work = Work(o.dir.join("work").join(format!(
        "scan-{}-{}-{}",
        std::process::id(),
        o.now,
        RUNS.fetch_add(1, Ordering::SeqCst)
    )));
    let _ = std::fs::remove_dir_all(&work.0);
    let src = work.0.join("src");
    let mut hashes = Vec::new();
    for path in &found {
        let bytes = blob(clone, &commit, path)?;
        let at = src.join(path);
        if let Some(parent) = at.parent() {
            readable_dir(parent)?;
        }
        std::fs::write(&at, &bytes).map_err(|e| format!("{}: {e}", at.display()))?;
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o640))
            .map_err(|e| format!("{}: {e}", at.display()))?;
        hashes.push((path.clone(), sha256_hex(&bytes)));
    }

    let db = copy.db();
    let run = Run {
        program: &o.scanner.path,
        args: [
            "scan",
            "source",
            "--offline",
            "--all-packages",
            "--format",
            "json",
            "--recursive",
        ]
        .into_iter()
        .map(OsString::from)
        .chain([src.clone().into_os_string()])
        .collect(),
        env: vec![(
            "OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY",
            db.clone().into_os_string(),
        )],
    };
    let out = output(&mut o.sandbox.command(&run))
        .map_err(|e| format!("the sandbox cannot be made: {e}"))?;
    let last = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .to_owned()
    };
    // 0 is nothing found, 1 something found; anything else is an error,
    // the scanner's or the sandbox's.
    match out.status.code() {
        Some(0 | 1) => {}
        Some(c) if c == i32::from(NOT_MADE) => {
            return Err(format!("the sandbox cannot be made: {}", last(&out.stderr)));
        }
        code => {
            return Err(format!(
                "the scan failed ({}): {}",
                code.map_or("killed".to_owned(), |c| format!("exit {c}")),
                last(&out.stderr)
            ));
        }
    }
    let parsed = parse::output(&out.stdout)
        .map_err(|e| format!("{e}; the scan said: {}", last(&out.stderr)))?;
    let prefix = format!("{}/", src.display());
    let rel = |p: &str| p.strip_prefix(&prefix).unwrap_or(p).to_owned();
    let read: BTreeSet<String> = parsed.sources.iter().map(|s| rel(s)).collect();
    let (lockfiles, not_covered): (Vec<_>, Vec<_>) =
        hashes.into_iter().partition(|(p, _)| read.contains(p));
    if lockfiles.is_empty() {
        return Err(format!(
            "the scanner read none of {target}'s lockfiles ({})",
            found.join(", ")
        ));
    }
    let mut candidates = parsed.candidates;
    for c in &mut candidates {
        c.lockfile = rel(&c.lockfile);
        c.severity_inputs.kev =
            kev.contains(&c.advisory) || c.aliases.iter().any(|a| kev.contains(a));
    }
    Ok(Report {
        target: target.to_owned(),
        reference,
        commit,
        copy_synced_at: copy.synced_at(),
        lockfiles: lockfiles
            .into_iter()
            .map(|(path, sha256)| Lockfile { path, sha256 })
            .collect(),
        not_covered: not_covered.into_iter().map(|(p, _)| p).collect(),
        candidates,
        packages: parsed.packages,
    })
}

/// The newest release tag: `vX.Y.Z` or `X.Y.Z`, pre-releases left out.
/// None when there is none.
pub fn newest_release(tags: &[&str]) -> Option<String> {
    tags.iter()
        .map(|t| t.trim())
        .filter(|t| {
            let core = t.strip_prefix('v').unwrap_or(t);
            let parts: Vec<&str> = core.split('.').collect();
            parts.len() == 3
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        })
        .max_by(|a, b| parse::compare(a, b).unwrap_or(std::cmp::Ordering::Equal))
        .map(str::to_owned)
}

/// The lockfiles among a tree's paths, in order. A path that is not a
/// plain relative one, or is under `node_modules`, is left out.
pub fn lockfiles(paths: &[&str]) -> Vec<String> {
    paths
        .iter()
        .filter(|p| {
            let path = Path::new(p);
            path.components().all(|c| matches!(c, Component::Normal(_)))
                && !path.components().any(|c| c.as_os_str() == "node_modules")
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| LOCKFILES.contains(&n))
        })
        .map(|p| (*p).to_owned())
        .collect()
}

/// Makes `dir` and the folders above it that are missing, each readable
/// by its group: the sandbox's user reads through it.
fn readable_dir(dir: &Path) -> Result<(), String> {
    if dir.is_dir() {
        return Ok(());
    }
    if let Some(parent) = dir.parent() {
        readable_dir(parent)?;
    }
    match std::fs::create_dir(dir) {
        Ok(()) => std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o750))
            .map_err(|e| format!("{}: {e}", dir.display())),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

/// The clone's default branch, as its remote names it, else its HEAD.
pub(crate) fn default_branch(clone: &Path) -> String {
    git(
        clone,
        &[
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
    )
    .ok()
    .map(|s| s.trim().to_owned())
    .filter(|s| !s.is_empty())
    .unwrap_or_else(|| "HEAD".to_owned())
}

pub(crate) fn git(clone: &Path, args: &[&str]) -> Result<String, String> {
    let out = git_bytes(clone, args)?;
    String::from_utf8(out).map_err(|_| format!("git {}: not text", args.join(" ")))
}

pub(crate) fn blob(clone: &Path, commit: &str, path: &str) -> Result<Vec<u8>, String> {
    git_bytes(clone, &["cat-file", "blob", &format!("{commit}:{path}")])
}

/// git, reading the clone only.
fn git_bytes(clone: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = output(
        Command::new("git")
            .arg("-C")
            .arg(clone)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0"),
    )
    .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{}: git {}: {}",
            clone.display(),
            args.first().copied().unwrap_or(""),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}
