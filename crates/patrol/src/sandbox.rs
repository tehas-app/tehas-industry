//! The scan's sandbox (spec, "The scan"): no network, no credentials, an
//! environment of four variables, the inputs read-only and a scratch
//! folder the only place it writes. bubblewrap adds PWD, the folder it
//! starts in: here the scratch folder.
//!
//! It is made with bubblewrap, which needs no root: a network namespace of
//! its own with nothing but loopback, the whole file system read-only, the
//! workshop's state, the caller's home, `/root`, `/run` and `/tmp` hidden
//! under empty folders, and only the inputs and the scratch folder shown
//! again on top. A sandbox that cannot be made fails the run; there is no
//! fall back to a run without it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// bubblewrap, as the distribution installs it.
pub const BWRAP: &str = "/usr/bin/bwrap";

/// The PATH inside: the system's programs only.
pub const PATH: &str = "/usr/bin:/bin";

/// How a sandboxed run is made.
#[derive(Clone, Debug)]
pub struct Sandbox {
    /// The program that makes it: bubblewrap, or a stand-in in a test.
    pub program: PathBuf,
    /// Hidden under an empty folder: what holds secrets or sockets.
    pub hide: Vec<PathBuf>,
}

/// What one sandboxed run reads, writes and runs.
pub struct Run<'a> {
    pub program: &'a Path,
    pub args: Vec<OsString>,
    /// Shown read-only.
    pub read_only: Vec<&'a Path>,
    /// The one folder it writes; also its home and its TMPDIR.
    pub scratch: &'a Path,
    /// Its environment beside PATH, HOME and TMPDIR.
    pub env: Vec<(&'static str, OsString)>,
}

impl Sandbox {
    /// The workshop's sandbox. `home` is the caller's home, hidden too.
    pub fn workshop(home: Option<PathBuf>) -> Sandbox {
        let state = Path::new(crate::DIR)
            .parent()
            .unwrap_or(Path::new(crate::DIR))
            .to_path_buf();
        let mut hide = vec![state, PathBuf::from("/root"), PathBuf::from("/run")];
        hide.extend(home.filter(|h| h.is_absolute() && h != Path::new("/")));
        Sandbox {
            program: PathBuf::from(BWRAP),
            hide,
        }
    }

    /// The command for `run`. Its environment is cleared and set here, so
    /// nothing of the caller's reaches the program.
    pub fn command(&self, run: &Run) -> Command {
        let mut c = Command::new(&self.program);
        c.args([
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--ro-bind",
            "/",
            "/",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--tmpfs",
            "/tmp",
        ]);
        for h in self.hide.iter().filter(|h| h.is_dir()) {
            c.arg("--tmpfs").arg(h);
        }
        // Shown after the hiding, so an input under a hidden folder is
        // still there.
        for r in &run.read_only {
            c.arg("--ro-bind").arg(r).arg(r);
        }
        c.arg("--bind").arg(run.scratch).arg(run.scratch);
        c.arg("--chdir").arg(run.scratch);
        c.arg("--").arg(run.program).args(&run.args);
        c.env_clear()
            .env("PATH", PATH)
            .env("HOME", run.scratch.join("home"))
            .env("TMPDIR", run.scratch.join("tmp"));
        for (k, v) in &run.env {
            c.env(k, v);
        }
        c
    }
}
