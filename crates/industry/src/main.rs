//! The `industry` command. Nothing is wired up yet: see
//! `docs/specs/2026-10-17-industry.md` for what it will do.

use std::process::ExitCode;

const USAGE: &str = "usage: industry <command>\n\nNo commands yet.";

fn main() -> ExitCode {
    eprintln!("{USAGE}");
    // 64: a bad argument, as in tehas.
    ExitCode::from(64)
}
