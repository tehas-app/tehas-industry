//! The host industry runs on: the secrets, and `init`, `bootstrap` and
//! `upgrade`, which set it up and keep it, on the host's layout
//! ([`provision::layout`]; docs/specs/2026-10-23-install.md). Each part returns
//! the commands to run, as `create` does, so the tests run them against a
//! fake. The binary's `host::cli` parses the commands and runs them here,
//! and gives the parts what only it has, such as this program's version.

pub mod bootstrap;
pub mod check;
pub mod creds;
pub mod front;
pub mod github_setup;
pub mod init;
pub mod machine;
/// The factory commands, as `industry factory <op>` names them: the
/// binary's main.rs parses them and its `host::cli` takes its host command
/// set from the same list (`host::cli::factory_ops`).
pub mod ops;
pub mod preflight;
pub mod prompt;
pub mod release;
pub mod settings_phase;
pub mod skill_repos;
pub mod upgrade;

use provision::create::{Runner, System};
use provision::{BridgeProbe, IncusMachines, Local, MachineHost};

/// provision's runner, with the host's side of the machine port: its tools,
/// storage, bridge and profile, and the probe on the bridge. [`System`]
/// passes the Incus adapter in; a test gives a fake world, or the adapter
/// over its own runner.
pub trait HostRunner: Runner {
    fn host(&self) -> impl MachineHost + BridgeProbe + '_
    where
        Self: Sized;
}

impl HostRunner for System {
    fn host(&self) -> impl MachineHost + BridgeProbe + '_ {
        IncusMachines::new(Local)
    }
}

impl HostRunner for provision::create::OnProject {
    fn host(&self) -> impl MachineHost + BridgeProbe + '_ {
        IncusMachines::new(Local).with_project(self.project.clone())
    }
}
