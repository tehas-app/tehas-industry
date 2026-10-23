//! The host industry runs on: its layout, the system units, the secrets,
//! and `init`, `bootstrap` and `upgrade`, which set it up and keep it
//! (docs/specs/2026-10-23-install.md). Each part returns the commands to run,
//! as `create` does, so the tests run them against a fake.

pub mod creds;
pub mod layout;
pub mod machine;
pub mod preflight;
pub mod units;
