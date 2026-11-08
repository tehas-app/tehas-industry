//! The scan's sandbox (spec, "The scan"): no network, no credentials, an
//! environment of four variables, the inputs read-only and a scratch
//! folder the only place it writes.
//!
//! It runs as a user of its own, [`USER`], which owns nothing and cannot
//! enter the workshop's state (the spec's decided question 3). The
//! workshop's user starts it through one sudo rule, [`sudoers`], for one
//! program: `industry-patrol sandbox`. [`USER`] cannot make a network
//! namespace by itself: the container denies it the user namespace that
//! would take. So the rule runs the program as root, and root does only
//! this, with programs from `/usr/bin` and an empty environment:
//!
//! 1. `unshare --net --mount`: a network with nothing but loopback, and
//!    mounts of its own.
//! 2. Over the places anyone may write ([`SHARED`]), an empty read-only
//!    tmpfs. Over [`USER`]'s home, a fresh tmpfs it owns: the scratch.
//! 3. `setpriv` to [`USER`], with no capabilities and no way to gain any,
//!    then `env -i` with PATH, HOME, TMPDIR and the variables the caller
//!    named, then the scanner. PATH is the system's, after the one folder
//!    the caller may put first: a Rust toolchain's, for the build the
//!    scanner's call analysis makes.
//!
//! Nothing the caller names runs before the drop to [`USER`]. The inputs
//! are read-only because they are the workshop user's files, which
//! [`USER`] may read through its group but not change.
//!
//! A sandbox that cannot be made stops the run with [`NOT_MADE`]; there is
//! no fall back to a run without it.

use std::ffi::{OsStr, OsString};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The user the scanner runs as.
pub const USER: &str = "patrol-scan";
/// [`USER`]'s home. Each run mounts its scratch over it.
pub const HOME: &str = "/var/lib/patrol-scan";
/// `industry-patrol`, where the workshop's setup puts it, owned by root.
pub const PROGRAM: &str = "/usr/local/bin/industry-patrol";
pub const SUDO: &str = "/usr/bin/sudo";
const UNSHARE: &str = "/usr/bin/unshare";
const MOUNT: &str = "/usr/bin/mount";
const SETPRIV: &str = "/usr/bin/setpriv";
const ENV: &str = "/usr/bin/env";

/// The PATH inside: the system's programs only.
pub const PATH: &str = "/usr/bin:/bin";

/// The places any user may write. Each is hidden under an empty read-only
/// tmpfs, so the scratch is the one place left.
pub const SHARED: [&str; 4] = ["/tmp", "/var/tmp", "/dev/shm", "/run/lock"];

/// The scratch's size. It is memory.
const SCRATCH_SIZE: &str = "256m";

/// The exit code of a sandbox that could not be made. The scanner never
/// exits with it.
pub const NOT_MADE: u8 = 125;

/// The variables the sandbox sets itself.
const OWN: [&str; 3] = ["PATH", "HOME", "TMPDIR"];

/// PATH inside: `first`, when given, before the system's.
pub fn path(first: Option<&Path>) -> OsString {
    match first {
        Some(dir) => {
            let mut p = dir.as_os_str().to_owned();
            p.push(":");
            p.push(PATH);
            p
        }
        None => PATH.into(),
    }
}

/// The sudoers drop-in that lets `user`, the workshop's user, start the
/// sandbox, and nothing else.
pub fn sudoers(user: &str) -> String {
    format!(
        "# Written by industry workshop create: {user} may start the patrol's scan\n\
         # sandbox, which drops to {USER} before it runs anything it is given.\n\
         {user} ALL = (root) NOPASSWD: {PROGRAM} sandbox *\n"
    )
}

/// How a scan starts the sandbox.
#[derive(Clone, Debug)]
pub struct Sandbox {
    /// sudo, or a stand-in in a test.
    pub sudo: PathBuf,
    /// `industry-patrol` as the sudo rule names it.
    pub program: PathBuf,
}

/// What one sandboxed run runs.
pub struct Run<'a> {
    pub program: &'a Path,
    pub args: Vec<OsString>,
    /// Its environment beside PATH, HOME and TMPDIR.
    pub env: Vec<(&'static str, OsString)>,
    /// A folder put before the system's on PATH.
    pub path: Option<&'a Path>,
}

fn assign(k: &str, v: &OsStr) -> OsString {
    let mut s = OsString::from(k);
    s.push("=");
    s.push(v);
    s
}

impl Sandbox {
    /// The workshop's sandbox.
    pub fn workshop() -> Sandbox {
        Sandbox {
            sudo: PathBuf::from(SUDO),
            program: PathBuf::from(PROGRAM),
        }
    }

    /// The command for `run`. Its environment is cleared, so nothing of
    /// the caller's reaches the program.
    pub fn command(&self, run: &Run) -> Command {
        let mut c = Command::new(&self.sudo);
        c.arg("-n").arg(&self.program).arg("sandbox");
        for (k, v) in &run.env {
            c.arg("--env").arg(assign(k, v));
        }
        if let Some(p) = run.path {
            c.arg("--path").arg(p);
        }
        c.arg("--").arg(run.program).args(&run.args);
        c.env_clear().env("PATH", PATH).stdin(Stdio::null());
        c
    }
}

/// What `industry-patrol sandbox` was asked to run.
#[derive(Debug, PartialEq, Eq)]
pub struct Spec {
    pub env: Vec<(String, String)>,
    /// The folder put before the system's on PATH.
    pub path: Option<PathBuf>,
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

impl Spec {
    /// `[--env NAME=VALUE]... [--path DIR] -- PROGRAM [ARG]...`. A name
    /// that is not upper case letters, digits and `_`, or is one the
    /// sandbox sets, a second `--path` or one that is not an absolute path
    /// without `:`, and a program that is not an absolute path or has a
    /// `=`, are refused.
    pub fn parse(args: &[OsString]) -> Result<Spec, String> {
        let mut env = Vec::new();
        let mut path = None;
        let mut it = args.iter();
        loop {
            match it.next().map(|a| a.to_str()) {
                Some(Some("--env")) => {
                    let (name, value) = it
                        .next()
                        .and_then(|kv| kv.to_str())
                        .and_then(|kv| kv.split_once('='))
                        .ok_or("--env needs NAME=VALUE")?;
                    if !is_name(name) || OWN.contains(&name) {
                        return Err(format!("--env {name}: not a name the sandbox passes"));
                    }
                    env.push((name.to_owned(), value.to_owned()));
                }
                Some(Some("--path")) => {
                    let dir = PathBuf::from(it.next().ok_or("--path needs a folder")?);
                    if path.is_some()
                        || !dir.is_absolute()
                        || dir.as_os_str().as_encoded_bytes().contains(&b':')
                    {
                        return Err(format!(
                            "--path {}: one absolute path without :",
                            dir.display()
                        ));
                    }
                    path = Some(dir);
                }
                Some(Some("--")) => break,
                Some(a) => {
                    return Err(format!(
                        "unknown option {}",
                        a.unwrap_or("that is not text")
                    ));
                }
                None => return Err("no -- PROGRAM".to_owned()),
            }
        }
        let program = PathBuf::from(it.next().ok_or("no program after --")?);
        if !program.is_absolute() || program.as_os_str().as_encoded_bytes().contains(&b'=') {
            return Err(format!(
                "{}: the program must be an absolute path without =",
                program.display()
            ));
        }
        Ok(Spec {
            env,
            path,
            program,
            args: it.cloned().collect(),
        })
    }

    fn to_args(&self) -> Vec<OsString> {
        let mut out = Vec::new();
        for (k, v) in &self.env {
            out.extend([OsString::from("--env"), assign(k, OsStr::new(v))]);
        }
        if let Some(p) = &self.path {
            out.extend([OsString::from("--path"), p.clone().into_os_string()]);
        }
        out.push("--".into());
        out.push(self.program.clone().into_os_string());
        out.extend(self.args.iter().cloned());
        out
    }
}

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
}

/// Step 1, as root: the namespaces, then `industry-patrol
/// sandbox-inside` in them with the same request.
pub fn namespaces(this: &Path, spec: &Spec) -> Command {
    let mut c = Command::new(UNSHARE);
    c.args(["--net", "--mount", "--propagation", "private", "--"])
        .arg(this)
        .arg("sandbox-inside")
        .args(spec.to_args());
    c.env_clear().env("PATH", PATH).stdin(Stdio::null());
    c
}

/// Step 2, as root in the namespaces: the arguments of each mount.
/// `exists` says which of [`SHARED`] the machine has; `owner` is the uid
/// and gid of [`USER`]'s home.
pub fn mounts(exists: impl Fn(&Path) -> bool, owner: (u32, u32)) -> Vec<Vec<OsString>> {
    let tmpfs = |options: String, at: &Path| -> Vec<OsString> {
        vec![
            "-t".into(),
            "tmpfs".into(),
            "-o".into(),
            options.into(),
            "tmpfs".into(),
            at.into(),
        ]
    };
    let mut out: Vec<Vec<OsString>> = SHARED
        .iter()
        .map(Path::new)
        .filter(|p| exists(p))
        .map(|p| tmpfs("ro,nosuid,nodev,noexec,size=4k".to_owned(), p))
        .collect();
    out.push(tmpfs(
        format!(
            "mode=0700,uid={},gid={},nosuid,nodev,noexec,size={SCRATCH_SIZE}",
            owner.0, owner.1
        ),
        Path::new(HOME),
    ));
    out
}

/// Step 3: the drop to `owner`, then the run in `scratch` with only
/// PATH, HOME, TMPDIR and the variables asked for. setpriv itself runs with an empty environment, so
/// nothing the caller passed reaches a program that runs as root.
pub fn run(spec: &Spec, owner: (u32, u32), scratch: &Path) -> Command {
    let mut c = Command::new(SETPRIV);
    c.arg(format!("--reuid={}", owner.0))
        .arg(format!("--regid={}", owner.1))
        .args([
            "--clear-groups",
            "--inh-caps=-all",
            "--ambient-caps=-all",
            "--bounding-set=-all",
            "--no-new-privs",
            "--",
            ENV,
            "-i",
        ])
        .arg(assign("PATH", &path(spec.path.as_deref())))
        .arg(assign("HOME", scratch.join("home").as_os_str()))
        .arg(assign("TMPDIR", scratch.join("tmp").as_os_str()));
    for (k, v) in &spec.env {
        c.arg(assign(k, OsStr::new(v)));
    }
    c.arg(&spec.program).args(&spec.args);
    c.env_clear().current_dir(scratch).stdin(Stdio::null());
    c
}

/// `industry-patrol sandbox`: step 1, waited for. Its exit code is the
/// scanner's, or [`NOT_MADE`].
pub fn outer(args: &[OsString]) -> u8 {
    let made = || -> Result<u8, String> {
        let spec = Spec::parse(args)?;
        if effective_uid()? != 0 {
            return Err("not root: it is started through sudo".to_owned());
        }
        let this = std::env::current_exe().map_err(|e| format!("this program: {e}"))?;
        let status = namespaces(&this, &spec)
            .status()
            .map_err(|e| format!("{UNSHARE}: {e}"))?;
        Ok(code(status))
    };
    made().unwrap_or_else(|e| {
        eprintln!("industry-patrol sandbox: the sandbox cannot be made: {e}");
        NOT_MADE
    })
}

/// `industry-patrol sandbox-inside`: steps 2 and 3. It returns only when
/// the sandbox could not be made.
pub fn inside(args: &[OsString]) -> u8 {
    let made = || -> Result<std::io::Error, String> {
        let spec = Spec::parse(args)?;
        let home = Path::new(HOME);
        let m = std::fs::symlink_metadata(home).map_err(|e| format!("{HOME}: {e}"))?;
        if !m.is_dir() || m.uid() == 0 {
            return Err(format!("{HOME}: not a folder of {USER}'s own"));
        }
        let owner = (m.uid(), m.gid());
        for a in mounts(Path::is_dir, owner) {
            let out = Command::new(MOUNT)
                .args(&a)
                .env_clear()
                .stdin(Stdio::null())
                .output()
                .map_err(|e| format!("{MOUNT}: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "mount {}: {}",
                    a.last().map(|p| p.to_string_lossy()).unwrap_or_default(),
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        }
        // The tmpfs is new and in this mount namespace only, so nothing
        // else can have put anything in it.
        for d in ["home", "tmp"] {
            let at = home.join(d);
            std::fs::create_dir(&at).map_err(|e| format!("{}: {e}", at.display()))?;
            std::os::unix::fs::lchown(&at, Some(owner.0), Some(owner.1))
                .map_err(|e| format!("{}: {e}", at.display()))?;
        }
        Ok(run(&spec, owner, home).exec())
    };
    let why = match made() {
        Ok(e) => format!("{SETPRIV}: {e}"),
        Err(e) => e,
    };
    eprintln!("industry-patrol sandbox: the sandbox cannot be made: {why}");
    NOT_MADE
}

/// This process's effective uid, from `/proc/self/status`.
fn effective_uid() -> Result<u32, String> {
    let status = std::fs::read_to_string("/proc/self/status")
        .map_err(|e| format!("/proc/self/status: {e}"))?;
    status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|ids| ids.split_whitespace().nth(1))
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| "/proc/self/status: no Uid".to_owned())
}

fn code(status: std::process::ExitStatus) -> u8 {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(c), _) => u8::try_from(c).unwrap_or(NOT_MADE),
        (None, Some(s)) => u8::try_from(128 + s).unwrap_or(NOT_MADE),
        _ => NOT_MADE,
    }
}
