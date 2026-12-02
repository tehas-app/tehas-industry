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

use std::io;

use provision::backend::Output;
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

    /// Run `cmd` on the host as `user`, quietly, and return what it
    /// printed: the same outcome as [`Runner::ask`]. `cmd`'s first word is
    /// the program. The line it runs is the adapter's to write
    /// ([`provision::host_as_user`]): a caller asks who and what, never how
    /// (IND-G3 host rows S2).
    fn ask_as(&self, user: &str, cmd: &[String]) -> io::Result<Output> {
        let line = provision::host_as_user(user, cmd);
        self.ask(line.program, &line.args)
    }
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
