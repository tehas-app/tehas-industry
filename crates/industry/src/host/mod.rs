//! The host industry runs on: its layout, the system units, the secrets,
//! and `init`, `bootstrap` and `upgrade`, which set it up and keep it
//! (docs/specs/2026-10-23-install.md). Each part returns the commands to run,
//! as `create` does, so the tests run them against a fake.

pub mod answers;
pub mod bootstrap;
pub mod check;
pub mod cli;
pub mod creds;
pub mod front;
pub mod github_setup;
pub mod init;
pub mod layout;
pub mod machine;
pub mod names;
pub mod preflight;
pub mod prompt;
pub mod release;
pub mod settings_phase;
pub mod skill_repos;
pub mod units;
pub mod upgrade;
