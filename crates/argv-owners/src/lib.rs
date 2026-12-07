//! The argv owners of systemctl and git (IND-G5, tehas-industry#1978):
//! the one place each program's words are written. A caller that runs
//! either program asks its owner for the words and spells none of them.
//!
//! The crate is std only and depends on no workspace crate, so every crate
//! may ask it: the loop, the host's commands, millwright, remanufacture and
//! the wizard alike. The modules stay private and these re-exports carry
//! their fns, so the tests-reach check holds: each module holds its fns and
//! their unit tests, where each caller's words are pinned byte for byte.

mod git;
mod systemd;

/// The git owner: `git_argv` writes the words of a git command with the
/// program first; `git_with_program` writes them after a program the
/// caller was given in its place (a setting that names another git, a
/// test's fake), and `GIT_PROGRAM` is the program a setting falls back to.
pub use git::{PROGRAM as GIT_PROGRAM, argv as git_argv, with_program as git_with_program};
/// The systemctl owner: a unit verb's words with `systemd_argv`, a verb
/// with no unit's with `systemd_argv_no_unit`, a verb over several units
/// with `systemd_argv_units` and the user manager's verbs with
/// `systemd_user_argv`.
pub use systemd::{
    argv as systemd_argv, argv_no_unit as systemd_argv_no_unit, argv_units as systemd_argv_units,
    user_argv as systemd_user_argv,
};
