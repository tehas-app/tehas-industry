//! The built `industry-workshop`, as every test here runs it.

use std::path::Path;
use std::process::Command;

/// `industry-workshop` with `home` as its HOME. `serve` writes pi's settings
/// under HOME, so a run that inherited the test runner's would change the
/// user's real ones. Every spawn of the program goes through here.
pub fn workshop(home: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_industry-workshop"));
    c.env("HOME", home);
    c
}

/// `industry-workshop` as the agent's unit starts it: under
/// `setpriv --no-new-privs`, so it and all it starts can gain no privilege,
/// as `NoNewPrivileges=yes` makes it. The agent's verb reads that of its own
/// process and starts no pi without it.
pub fn workshop_fenced(home: &Path) -> Command {
    let mut c = Command::new("setpriv");
    c.args(["--no-new-privs", env!("CARGO_BIN_EXE_industry-workshop")]);
    c.env("HOME", home);
    c
}
