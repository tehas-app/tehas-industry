//! `industry-millwright` run with no GitHub to reach: a `gh` on its PATH
//! that gives a token, and an API root on this machine where nothing
//! listens. A verb that reads GitHub then exits 2 having written nothing;
//! one that stops before any read exits as it always would.

use std::path::Path;
use std::process::Command;

use testing::TestDir;

/// A port nothing listens on.
pub const NOWHERE: &str = "http://127.0.0.1:9";

/// A scratch directory with the `gh` in it.
pub fn dir(name: &str) -> TestDir {
    crate::github_reach::dir(name)
}

/// The binary, with the `gh` of `dir` first on its PATH and [`NOWHERE`]
/// for GitHub.
pub fn command(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_industry-millwright"));
    cmd.env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .env(millwright::API_SETTING, NOWHERE);
    cmd
}
