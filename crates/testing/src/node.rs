//! The runner of the page scripts' Node tests. Node is how those scripts
//! are checked without a browser. Under CI (`CI` set, as GitHub Actions
//! sets it) a Node that is not there fails the test: a pass there means the
//! scripts ran. Elsewhere, such as a laptop without Node, the test is
//! skipped and says so on stderr past cargo's capture and in the GitHub
//! Actions job summary.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Output};

/// `node` with `args`, run in `dir`. None when Node is not there and this is
/// not CI: the check is skipped, and said so, naming the checks `what`. A Node
/// that is missing under CI panics.
pub fn run(dir: &Path, args: &[&std::ffi::OsStr], what: &str) -> Option<Output> {
    match Command::new("node").args(args).current_dir(dir).output() {
        Ok(out) => Some(out),
        Err(e) => {
            if under_ci() {
                panic!("{what}: node will not run under CI ({e}), so they did not run");
            }
            skipped(what);
            None
        }
    }
}

/// Whether the tests run under CI: `CI` set to anything but empty or
/// `false`.
pub fn under_ci() -> bool {
    std::env::var("CI").is_ok_and(|v| !v.is_empty() && v != "false")
}

fn skipped(what: &str) {
    tell(&format!(
        "SKIPPED {what}: node is not installed, so they did not run and the gate is not whole.\n"
    ));
}

/// Says `line`, which ends in a newline, on stderr past cargo's capture and
/// in the GitHub Actions job summary: what a test could not check.
pub fn tell(line: &str) {
    let _ = std::io::stderr().write_all(line.as_bytes());
    if let Some(summary) = std::env::var_os("GITHUB_STEP_SUMMARY").filter(|v| !v.is_empty()) {
        let _ = std::fs::OpenOptions::new()
            .append(true)
            .open(summary)
            .and_then(|mut f| f.write_all(line.as_bytes()));
    }
}
