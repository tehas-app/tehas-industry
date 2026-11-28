//! A factory's machine and what industry keeps of it: the factory made
//! (`create`, with the `Runner` that runs each step and the `System` that
//! runs them on this host) or moved in (`adopt`), drained, upgraded, started
//! and stopped (`lifecycle`), its hold, its journal lines, its disk guard,
//! its archive, analytics and history, the Incus backend, the GitHub reads
//! of an install, the host's layout, and systemctl's and git's argv owners
//! (`systemd` and `git`, IND-G5). The industry binary passes in its
//! own version where an install writes it, so nothing here reads one of its
//! own (plan, I7 step 10).
//!
//! The machine port (IND-G1) and its Incus adapter are at the root: the
//! port's values, outcomes and traits, the adapter `IncusMachines` and its
//! transports, and with the `fakes` feature the fake world and the replay
//! of recorded samples. Their modules stay private, so the port adds no
//! module a test can reach.

pub mod adopt;
pub mod analytics;
pub mod archive;
mod bounds;
pub mod create;
pub mod disk;
pub mod github;
pub mod history;
pub mod hold;
pub mod journal;
pub mod layout;
pub mod lifecycle;

mod downloads;
mod git;
mod incus;
mod machines;
mod systemd;

pub use bounds::{APT_BOUND, SETUP_BOUND, STEP_BOUND, guest_limit};
/// The factory API's backend over Incus: its place is the adapter's
/// (`incus::factory`, IND-G1 slice 12), and this is its one path for the
/// callers that run a factory's own commands: industry, fleet,
/// industry-host, service-containers and this crate's own modules.
pub use incus::factory as backend;

/// The git argv owner's one fn, named here for its callers outside the
/// crate: service-containers and industry-host build a git command's
/// words with it. The module stays private and this re-export carries it,
/// so the tests-reach check holds: the module holds the fn and its unit
/// tests, and no integration test names a public module for it.
pub use git::argv as git_argv;
pub use incus::argv::{BRIDGE, Line, PUT_SH, host_as_user};
pub use incus::transport::{How, Local, Transport};
#[cfg(feature = "fakes")]
pub use incus::transport::{Replay, Sample};
pub use incus::{IncusMachines, over_runner};
#[cfg(feature = "fakes")]
pub use machines::fake::{
    BootStep, Call, FakeMachines, Files, LostAs, Times, odd, refuses, times_out,
};
pub use machines::{
    Boot, Bound, Bridge, BridgeProbe, BridgeSpec, CpuLimit, Did, Ended, EnvName, Fault, Force, Got,
    GuestCommand, GuestFile, GuestPath, HostCommand, HostPath, Ids, Image, Invalid, Keep, Kind,
    Limits, MachineHost, MachineName, MachineSpec, MachineState, Machines, MemoryLimit, Mode,
    NameSuffix, Nic, Note, Op, OwnNic, Owner, Pool, Presence, ProgramName, PutFile, Ran, Reach,
    Refusal, RootUsage, Run, SAID_MAX, Said, Secret, Sent, Service, Size, Status, Target, UserName,
    Version, Who,
};
/// The systemctl argv owner's fns, named here for their callers outside
/// the crate: service-containers builds a unit verb's words with
/// `systemd_argv`, industry-host a verb with no unit's with
/// `systemd_argv_no_unit`. The module stays private and these re-exports
/// carry them, so the tests-reach check holds: the module holds the fns
/// and their unit tests, and no integration test names a public module
/// for them.
pub use systemd::{argv as systemd_argv, argv_no_unit as systemd_argv_no_unit};
