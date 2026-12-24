//! `industry-interface`: the Interface's program (tehas-app/tehas-interface),
//! which runs in the workshop's container as the user `interface`. All of it is
//! the library's; this makes it a program of industry's release, built from the
//! tag `Cargo.toml` pins and signed with the others.

use std::process::ExitCode;

fn main() -> ExitCode {
    interface_program::run()
}
