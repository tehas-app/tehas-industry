//! The machine port (IND-G1): the machines industry makes and runs things
//! in, and the host they are on, in industry's terms. It is std-only, with
//! `settings` for the service containers' names, and names no supplier: the
//! adapter behind it is the one module that knows the host's machine tools.
//! A fake world behind the `fakes` feature answers it in tests.

mod call_bounds;
mod fault;
mod names;
mod traits;
mod values;

#[cfg(feature = "fakes")]
pub(crate) mod fake;

pub(crate) use call_bounds::HISTORY_MAX;
pub use call_bounds::{ANSWER_MAX, ASK_BOUND, USER_BOUND};
pub(crate) use call_bounds::{
    DELETE_BOUND, LAUNCH_BOUND, NIC_BOUND, PROBE_LAUNCH_BOUND, PROGRAM_MOVE_BOUND,
    PROGRAM_PUSH_BOUND, PUSH_BOUND, RESIZE_BOUND, SHOW_BOUND, SHUTDOWN, STOP_BOUND, WriteBound,
    put_bound,
};
pub use fault::{
    Boot, Did, Ended, Fault, Got, Op, Presence, Refusal, SAID_MAX, Said, Sent, Status,
};
pub use names::{
    EnvName, GuestPath, HostName, HostPath, Image, Invalid, MachineName, NameSuffix, ProgramName,
    Service, Target, UserName,
};
pub use traits::{BridgeProbe, MachineHost, MachineState, Machines};
pub(crate) use values::GIB;
pub use values::{
    Bound, Bridge, BridgeSpec, CpuLimit, Force, GUEST_KILL_AFTER, GuestCommand, GuestFile,
    HostCommand, Ids, Keep, Kind, Lease, Limits, MachineSpec, MemoryLimit, Mode, Nic, Note,
    OfSetup, OwnNic, Owner, Pool, PutFile, Ran, Reach, RootDisk, RootUsage, Run, Secret, Size,
    Version, Who,
};
