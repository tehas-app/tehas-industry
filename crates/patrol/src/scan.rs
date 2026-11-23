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
//!
//! Reach (#678): for a target with a `Cargo.lock`, the scanner's call
//! analysis builds the target, `build.rs` and all, so the build runs in
//! the sandbox too, offline, from the crates the sync fetched for that tag
//! ([`crate::crates`]). The scan checks out the whole tree at the tag for
//! it. No toolchain, no crates fetched for the tag, or a build that failed
//! or could not be read leaves every Rust candidate's reach unknown, and
//! the report says why. It is never not reached then. Nor is it for a
//! workspace with no binary, or one the scan cannot tell has one
//! ([`crate::binaries`]): the analysis then saw only libraries.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use serde::Serialize;

use crate::copy::Copy;
// What a scan reads beside the lockfiles: which targets may be scanned
// (targets.rs), the lockfiles' hashes without the scan (clone.rs), and a
// Rust target's crates and binaries for the call analysis (crates.rs,
// binaries.rs).
pub use crate::binaries::has_binary;
pub use crate::clone::lockfile_hashes;
use crate::crates;
pub use crate::crates::{Fetched, fetch, fetched, folder, workspaces};
use crate::sandbox::{NOT_MADE, Run, Sandbox};
pub use crate::targets::{NO_PATROL, check, patrol, patrolled};
use crate::{Binary, Candidate, MAX_AGE, Reach, output, parse, sha256_hex};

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

/// The lockfiles the scanner does not read, by file name. They are not
/// given to it, and are reported as not covered.
pub const UNREAD: [&str; 1] = ["bun.lockb"];

/// The flags of the build the call analysis makes: OSV-Scanner v2.7.0's
/// own (`RustFlagsEnv` in `internal/sourceanalysis/rust.go`) but `-Clto`,
/// then legacy symbol mangling. They go in `CARGO_ENCODED_RUSTFLAGS`,
/// which cargo reads before the scanner's `RUSTFLAGS`. Check them when the
/// scanner's pin changes.
///
/// - Its analysis matches function names in the legacy form. With the v0
///   mangling of current toolchains it misses every method of a generic
///   type, and would say not reached for code that is called.
/// - `-Clto` stops the build of any dependency that is also a dylib
///   ("lto can only be run for executables..."). Without it the programs
///   keep more functions, so the analysis finds more called: it errs
///   towards reached.
pub const RUSTFLAGS: [&str; 7] = [
    "-Copt-level=3",
    "-Cdebuginfo=1",
    "-Cembed-bitcode=yes",
    "-Ccodegen-units=1",
    "-Cstrip=none",
    "-Zunstable-options",
    "-Csymbol-mangling-version=legacy",
];

/// What a scan needs besides the target.
pub struct Options {
    /// The patrol's folder, which holds the copy.
    pub dir: PathBuf,
    pub scanner: Binary,
    pub sandbox: Sandbox,
    /// Seconds since the epoch.
    pub now: i64,
    /// The Rust toolchain's folder, `[patrol] toolchain`.
    pub toolchain: Option<PathBuf>,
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
    pub not_covered: Vec<Lockfile>,
    pub candidates: Vec<Candidate>,
    /// Why the Rust candidates' reach is unknown, when the call analysis
    /// did not run or its result cannot be trusted.
    pub reach_note: Option<String>,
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

/// Removes a scan's or a fetch's folder when dropped.
pub(crate) struct Work(pub(crate) PathBuf);

impl Work {
    /// A new folder of `kind` in the patrol's folder, which the sandbox's
    /// user may read through its group: not in the caller's temporary
    /// folder, which it may not.
    pub(crate) fn new(dir: &Path, kind: &str, now: i64) -> Work {
        static RUNS: AtomicU32 = AtomicU32::new(0);
        let w = Work(dir.join("work").join(format!(
            "{kind}-{}-{now}-{}",
            std::process::id(),
            RUNS.fetch_add(1, Ordering::SeqCst)
        )));
        let _ = std::fs::remove_dir_all(&w.0);
        w
    }
}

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

    let (reference, commit) = resolve(clone)?;
    let paths = tree(clone, &commit)?;
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let found = lockfiles(&refs);
    if found.is_empty() {
        return Err(format!(
            "{target} has no lockfile at {reference}; it cannot be patrolled"
        ));
    }
    let given: Vec<&String> = found.iter().filter(|p| !unread(p)).collect();
    if given.is_empty() {
        return Err(format!(
            "the scanner read none of {target}'s lockfiles ({})",
            found.join(", ")
        ));
    }

    let work = Work::new(&o.dir, "scan", o.now);
    let src = work.0.join("src");
    let cargo: Vec<&str> = given
        .iter()
        .map(|p| p.as_str())
        .filter(|p| is_cargo_lock(p))
        .collect();
    let plan = if cargo.is_empty() {
        None
    } else {
        Some(plan(target, &commit, o))
    };
    let build = match &plan {
        Some(Ok((bin, fetched))) => {
            checkout(clone, &commit, &src)?;
            Some(prepare(&work.0, &src, &cargo, bin.clone(), fetched)?)
        }
        _ => None,
    };
    let mut hashes = Vec::new();
    for path in &found {
        let bytes = blob(clone, &commit, path)?;
        if build.is_none() {
            let at = src.join(path);
            if let Some(parent) = at.parent() {
                readable_dir(parent)?;
            }
            std::fs::write(&at, &bytes).map_err(|e| format!("{}: {e}", at.display()))?;
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o640))
                .map_err(|e| format!("{}: {e}", at.display()))?;
        }
        hashes.push((path.clone(), sha256_hex(&bytes)));
    }

    {
        use std::os::unix::fs::MetadataExt;
        let gid = |p: &Path| {
            std::fs::metadata(p)
                .map(|m| m.gid())
                .map_err(|e| format!("{}: {e}", p.display()))
        };
        staging_group(gid(&o.dir)?, &work.0, gid(&work.0)?)?;
    }

    let db = copy.db();
    let mut args: Vec<OsString> = [
        "scan",
        "source",
        "--offline",
        "--all-packages",
        "--format",
        "json",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    let mut env = vec![(
        "OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY",
        db.clone().into_os_string(),
    )];
    if let Some(b) = &build {
        args.push("--call-analysis=rust".into());
        env.extend(b.env());
    }
    for p in &given {
        args.push("-L".into());
        args.push(src.join(p).into_os_string());
    }
    let run = Run {
        program: &o.scanner.path,
        args,
        env,
        path: build.as_ref().map(|b| b.bin.as_path()),
    };
    let out = output(&mut o.sandbox.command(&run));
    if let Some(b) = &build {
        // What the build wrote is the sandbox user's: only it can remove
        // it. A cleanup that fails leaves the folder, never a wrong result.
        let _ = output(&mut o.sandbox.command(&b.cleanup()));
    }
    let out = out.map_err(|e| format!("the sandbox cannot be made: {e}"))?;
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
    let mut reach_note = match plan {
        None => None,
        Some(Err(why)) => Some(why),
        Some(Ok(_)) => build_trouble(&String::from_utf8_lossy(&out.stderr)),
    };
    // Not reached holds only for a workspace whose analysis covered a
    // binary: a library's callers reach it through its public API, which
    // the analysis does not see.
    let mut with_binary = BTreeSet::new();
    if build.is_some() && reach_note.is_none() {
        let mut why = Vec::new();
        for lock in &cargo {
            let dir = src.join(lock);
            let dir = dir.parent().unwrap_or(&src);
            match crate::binaries::has_binary(dir) {
                Ok(true) => {
                    with_binary.insert((*lock).to_owned());
                }
                Ok(false) => why.push(format!(
                    "{lock}: the workspace has no binary, and a library's callers can reach what it does not call"
                )),
                Err(e) => why.push(format!(
                    "{lock}: cannot tell whether the workspace has a binary: {}",
                    e.replace(&prefix, "")
                )),
            }
        }
        if !why.is_empty() {
            reach_note = Some(why.join("; "));
        }
    }
    let mut candidates = parsed.candidates;
    for c in &mut candidates {
        c.lockfile = rel(&c.lockfile);
        c.severity_inputs.kev =
            kev.contains(&c.advisory) || c.aliases.iter().any(|a| kev.contains(a));
        // Without an analysis that ran whole and covered a binary of this
        // candidate's workspace, nothing is not reached.
        if c.reach == Reach::NotReached && !with_binary.contains(&c.lockfile) {
            c.reach = Reach::Unknown;
        }
        c.severity = crate::severity::of(c);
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
        not_covered: not_covered
            .into_iter()
            .map(|(path, sha256)| Lockfile { path, sha256 })
            .collect(),
        candidates,
        reach_note,
        packages: parsed.packages,
    })
}

/// What the build for the call analysis is given.
struct Build {
    /// The toolchain's `bin`, first on PATH.
    bin: PathBuf,
    /// A CARGO_HOME of the scan's own: the build takes cargo's locks in it.
    cargo_home: PathBuf,
    /// The folders the sandbox's user may write: the cargo home and each
    /// workspace's `target`.
    writable: Vec<PathBuf>,
}

impl Build {
    /// The build's variables. They reach cargo through the scanner, which
    /// passes its environment on.
    fn env(&self) -> Vec<(&'static str, OsString)> {
        vec![
            ("CARGO_HOME", self.cargo_home.clone().into_os_string()),
            ("CARGO_NET_OFFLINE", "true".into()),
            ("CARGO_ENCODED_RUSTFLAGS", RUSTFLAGS.join("\x1f").into()),
            // Lets a stable rustc take the legacy mangling flag.
            ("RUSTC_BOOTSTRAP", "1".into()),
        ]
    }

    /// Removes, as the sandbox's user, what the build wrote.
    fn cleanup(&self) -> Run<'static> {
        let mut args: Vec<OsString> = self
            .writable
            .iter()
            .map(|p| p.clone().into_os_string())
            .collect();
        args.extend(["-mindepth", "1", "-delete"].map(OsString::from));
        Run {
            program: Path::new("/usr/bin/find"),
            args,
            env: Vec::new(),
            path: None,
        }
    }
}

/// The toolchain's `bin` and the crates fetched for `commit`, or why the
/// build cannot run.
fn plan(target: &str, commit: &str, o: &Options) -> Result<(PathBuf, Fetched), String> {
    let toolchain = o
        .toolchain
        .as_deref()
        .ok_or("no Rust toolchain: [patrol] toolchain is not set in industry.toml")?;
    let bin = toolchain.join("bin");
    for p in ["cargo", "rustc"] {
        if !bin.join(p).is_file() {
            return Err(format!(
                "no Rust toolchain: {} is missing",
                bin.join(p).display()
            ));
        }
    }
    let short = commit.get(..12).unwrap_or(commit);
    let sync = format!("run industry-patrol sync --target {target} --clone DIR");
    match crates::fetched(&o.dir, target)? {
        Some(f) if f.commit == commit => Ok((bin, f)),
        Some(f) => Err(format!(
            "the crates were fetched for {}, not {short}: {sync}",
            f.commit.get(..12).unwrap_or(&f.commit)
        )),
        None => Err(format!("no crates fetched for {target}: {sync}")),
    }
}

/// The cargo home and the `target` folders of a build in `work`.
fn prepare(
    work: &Path,
    src: &Path,
    cargo: &[&str],
    bin: PathBuf,
    fetched: &Fetched,
) -> Result<Build, String> {
    let cargo_home = work.join("cargo");
    let mut writable = vec![cargo_home.clone()];
    for lock in cargo {
        let dir = Path::new(lock).parent().unwrap_or(Path::new(""));
        writable.push(src.join(dir).join("target"));
    }
    for w in &writable {
        std::fs::create_dir(w).map_err(|e| format!("{}: {e}", w.display()))?;
        std::fs::set_permissions(w, std::fs::Permissions::from_mode(0o2770))
            .map_err(|e| format!("{}: {e}", w.display()))?;
    }
    let config = cargo_home.join("config.toml");
    std::fs::write(&config, &fetched.config).map_err(|e| format!("{}: {e}", config.display()))?;
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o640))
        .map_err(|e| format!("{}: {e}", config.display()))?;
    Ok(Build {
        bin,
        cargo_home,
        writable,
    })
}

/// Why the call analysis cannot be trusted, from what the scanner wrote
/// on its error output: the build failed, or a program it made could not
/// be read, whose calls would then be missed. None when neither.
pub fn build_trouble(stderr: &str) -> Option<String> {
    let line = |needle: &str| stderr.lines().find(|l| l.contains(needle));
    if line("failed to build cargo/rust project").is_some() {
        let why = line("error: ")
            .or_else(|| line("failed to build cargo/rust project"))
            .unwrap_or("")
            .trim();
        return Some(format!("the build failed: {why}"));
    }
    line("failed to analyse '")
        .or_else(|| line("failed to read binary '"))
        .map(|l| format!("a program the build made could not be read: {}", l.trim()))
}

/// The tag a scan reads, the newest release (the default branch when there
/// is none), and its commit.
pub fn resolve(clone: &Path) -> Result<(String, String), String> {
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
    Ok((reference, commit))
}

/// The paths of the files at `commit`.
pub fn tree(clone: &Path, commit: &str) -> Result<Vec<String>, String> {
    let tree = git(clone, &["ls-tree", "-r", "-z", "--name-only", commit])?;
    Ok(tree
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Whether the scanner leaves a lockfile unread.
pub fn unread(path: &str) -> bool {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| UNREAD.contains(&n))
}

/// Whether a lockfile is Cargo's.
pub fn is_cargo_lock(path: &str) -> bool {
    Path::new(path)
        .file_name()
        .is_some_and(|n| n == "Cargo.lock")
}

/// Writes the files at `commit` into `to`, which must not exist, without
/// writing in the clone: the index is a file of its own beside `to`. The
/// files are made readable by their group, the sandbox's user.
pub fn checkout(clone: &Path, commit: &str, to: &Path) -> Result<(), String> {
    let mut index = to.as_os_str().to_owned();
    index.push(".index");
    let index = PathBuf::from(index);
    if let Some(parent) = to.parent() {
        readable_dir(parent)?;
    }
    let env = [("GIT_INDEX_FILE", index.as_os_str())];
    git_env(clone, &["read-tree", commit], &env)?;
    let mut prefix = to.as_os_str().to_owned();
    prefix.push("/");
    let prefix = format!("--prefix={}", prefix.to_string_lossy());
    let done = git_env(clone, &["checkout-index", "--all", &prefix], &env);
    let _ = std::fs::remove_file(&index);
    done?;
    group_readable(to)
}

/// Gives the group read on every file and folder under `at`, and search
/// on folders and programs, and takes everything from others.
pub fn group_readable(at: &Path) -> Result<(), String> {
    let m = std::fs::symlink_metadata(at).map_err(|e| format!("{}: {e}", at.display()))?;
    if m.file_type().is_symlink() {
        return Ok(());
    }
    let mode = m.permissions().mode() & 0o7777;
    let x = if m.is_dir() || mode & 0o100 != 0 {
        0o050
    } else {
        0o040
    };
    std::fs::set_permissions(at, std::fs::Permissions::from_mode((mode | x) & !0o007))
        .map_err(|e| format!("{}: {e}", at.display()))?;
    if m.is_dir() {
        for e in std::fs::read_dir(at).map_err(|e| format!("{}: {e}", at.display()))? {
            let e = e.map_err(|e| format!("{}: {e}", at.display()))?;
            group_readable(&e.path())?;
        }
    }
    Ok(())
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

/// The mode a folder the sandbox's user reads through its group is made
/// with. It is given to mkdir and never set after: Linux clears the setgid
/// bit on a chmod by a caller outside the folder's group, and the patrol's
/// caller is outside the sandbox's group. Made by mkdir under a setgid
/// parent, a folder takes the parent's group and its setgid bit, so the
/// patrol's folder passes the sandbox's group down to every folder a scan
/// stages.
const READABLE_DIR: u32 = 0o750;

/// Makes `dir` and the folders above it that are missing, each readable
/// by its group: the sandbox's user reads through it. An empty folder on the
/// way that lost the setgid bit its parent has (made by a release that set
/// its mode after mkdir) is made again, so a host's existing `work` heals;
/// the caller cannot put the bit back with a chmod. Anything else is left
/// as it is, and `staging_group` refuses a staging folder of the wrong
/// group.
pub(crate) fn readable_dir(dir: &Path) -> Result<(), String> {
    if dir.is_dir() {
        return remake_without_setgid(dir);
    }
    if let Some(parent) = dir.parent() {
        readable_dir(parent)?;
    }
    make_dir(dir)
}

fn make_dir(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    match std::fs::DirBuilder::new().mode(READABLE_DIR).create(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

fn setgid(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o2000 != 0)
}

/// Makes an empty folder again when its parent passes setgid down and it
/// lost the bit, so it takes the parent's group and bit as a new one would.
/// A folder with files in it, or under a parent without setgid, is left.
fn remake_without_setgid(dir: &Path) -> Result<(), String> {
    let Some(parent) = dir.parent() else {
        return Ok(());
    };
    if setgid(dir) || !setgid(parent) {
        return Ok(());
    }
    let empty = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .next()
        .is_none();
    if !empty {
        return Ok(());
    }
    std::fs::remove_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    make_dir(dir)
}

/// The staging folder must carry the patrol folder's group, the sandbox's
/// user's, or the scanner cannot enter it. Said as the setup fault it is,
/// before the scanner runs and fails on a path it cannot read.
pub(crate) fn staging_group(dir_gid: u32, staging: &Path, staging_gid: u32) -> Result<(), String> {
    if staging_gid == dir_gid {
        Ok(())
    } else {
        Err(format!(
            "setup: the staging folder {} has group {staging_gid}, not the patrol folder's group \
             {dir_gid}, so the sandbox's user cannot enter it; give the patrol folder and its \
             work folder that group with the setgid bit (mode 2750)",
            staging.display()
        ))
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
    git_env(clone, args, &[])
}

fn git_env(
    clone: &Path,
    args: &[&str],
    env: &[(&str, &std::ffi::OsStr)],
) -> Result<Vec<u8>, String> {
    let out = output(
        Command::new("git")
            .arg("-C")
            .arg(clone)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .envs(env.iter().copied()),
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

#[cfg(test)]
mod staging_tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    fn temp(name: &str) -> testing::TestDir {
        testing::TestDir::new(&format!("patrol-staging-{name}"))
    }

    fn mode(p: &Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn a_folder_it_makes_keeps_setgid_and_the_group() {
        let top = temp("make");
        std::fs::set_permissions(&top, std::fs::Permissions::from_mode(0o2750)).unwrap();
        let deep = top.join("work").join("scan-1").join("src");
        readable_dir(&deep).unwrap();
        for p in [
            top.join("work"),
            top.join("work").join("scan-1"),
            deep.clone(),
        ] {
            assert_eq!(mode(&p), 0o2750, "{}", p.display());
            assert_eq!(
                std::fs::metadata(&p).unwrap().gid(),
                std::fs::metadata(&top).unwrap().gid(),
                "{}",
                p.display()
            );
        }
    }

    #[test]
    fn an_existing_work_folder_without_setgid_is_put_right() {
        let top = temp("heal");
        let work = top.join("work");
        std::fs::create_dir(&work).unwrap();
        std::fs::set_permissions(&top, std::fs::Permissions::from_mode(0o2750)).unwrap();
        std::fs::set_permissions(&work, std::fs::Permissions::from_mode(0o750)).unwrap();
        readable_dir(&work.join("scan-2")).unwrap();
        assert_eq!(
            mode(&work),
            0o2750,
            "the broken, empty work folder is made again"
        );
        assert_eq!(mode(&work.join("scan-2")), 0o2750);
    }

    #[test]
    fn a_folder_with_files_or_under_a_plain_parent_is_left_alone() {
        let top = temp("leave");
        std::fs::set_permissions(&top, std::fs::Permissions::from_mode(0o2750)).unwrap();
        let work = top.join("work");
        std::fs::create_dir(&work).unwrap();
        std::fs::set_permissions(&work, std::fs::Permissions::from_mode(0o750)).unwrap();
        std::fs::write(work.join("kept"), b"x").unwrap();
        readable_dir(&work.join("scan-3")).unwrap();
        assert!(
            work.join("kept").exists(),
            "a folder with files is never made again"
        );
        assert_eq!(mode(&work) & 0o2000, 0);

        let plain = temp("plain");
        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o750)).unwrap();
        let inner = plain.join("work");
        std::fs::create_dir(&inner).unwrap();
        readable_dir(&inner.join("scan-4")).unwrap();
        assert_eq!(
            mode(&inner) & 0o2000,
            0,
            "no setgid to pass down, nothing remade"
        );
    }

    #[test]
    fn a_staging_folder_of_another_group_is_refused_as_a_setup_fault() {
        let at = Path::new("/var/lib/industry-patrol/work/scan-3");
        assert!(staging_group(985, at, 985).is_ok());
        let e = staging_group(985, at, 1001).unwrap_err();
        assert!(e.starts_with("setup: "), "{e}");
        assert!(
            e.contains("group 1001") && e.contains("985") && e.contains("2750"),
            "{e}"
        );
    }
}
