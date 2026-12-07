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
//!
//! Five modules stay public: the factory made ([`create`]), its machine
//! drained, upgraded, started and stopped ([`lifecycle`]), the host's
//! layout ([`layout`], with the answers `init` keeps, the release names
//! and the system units named there), the GitHub reads of an install
//! ([`github`]) and the disk guard ([`disk`]). The others are
//! crate-private, the factory API's backend over Incus with them, and
//! every item a reader names from them has a name here at the root. Where
//! two of them declare the same name, or one of them and the root, the
//! root spells it with its module's word (`ANALYTICS_REASON_MAX` and
//! `HOLD_REASON_MAX`, `analytics_answer_of` and `history_answer_of`,
//! `AnalyticsRefusal` beside the port's `Refusal`,
//! `archive_lock` and `history_lock`, `history_read` and `hold_read`,
//! `hold_write` and `journal_write`); each keeps its declared name in its
//! own module.

pub mod create;
pub mod disk;
pub mod github;
pub mod layout;
pub mod lifecycle;

mod adopt;
mod analytics;
mod archive;
mod bounds;
mod downloads;
mod git;
mod history;
mod hold;
mod incus;
mod journal;
mod machines;
mod systemd;

pub use adopt::{
    STOPPED, adopt, adopt_steps, after_steps, enabled_units, store_report, valid_source,
};
pub use analytics::{
    Answer, FEATURE, KEY_ENV, POST_MAX_TIME, Post, REASON_MAX as ANALYTICS_REASON_MAX,
    Refusal as AnalyticsRefusal, SAYS_OFF, SETTINGS, answer_of as analytics_answer_of, key, note,
    pending, pending_at, pending_dir, pending_name, read_json, read_note, read_state,
};
pub use archive::{
    COPY_BOUND, CURSOR, CYCLES, Cursor, FIRST_CURSOR, HISTORY_DIR_MODE, Job, LOCK, Unready,
    archive, check_dir, cursor_path, cycles_dir, history_dir, lock as archive_lock,
};
pub use bounds::{APT_BOUND, SETUP_BOUND, STEP_BOUND, guest_limit};
pub use history::{
    KEEP, Kept, Read, answer_of as history_answer_of, lines_cursor_path, lines_path,
    lock as history_lock, no_answer, read as history_read,
};
pub use hold::{
    CHAT, Hold, REASON_MAX as HOLD_REASON_MAX, check_reason, clear, read as hold_read, shown, who,
    write as hold_write,
};
/// The factory API's backend over Incus: its place is the adapter's
/// (`incus::factory`, IND-G1 slice 12), and these are its names for the
/// callers that run a factory's own commands: industry, industry-host,
/// service-containers and this crate's own modules.
pub use incus::factory::{Backend, Factory, Incus, Output, RUN_TIMEOUT, first_line, read_disk};
pub use journal::{FACTORY, GATE, args, line, write as journal_write};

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
/// the crate: a unit verb's words with `systemd_argv` (service-containers,
/// industry-host, fleet's ssh line), a verb with no unit's with
/// `systemd_argv_no_unit`, a verb over several units with
/// `systemd_argv_units` (the industry binary, for the loop's liveness
/// probe) and the user manager's verbs with `systemd_user_argv`. The module stays private and these re-exports
/// carry them, so the tests-reach check holds: the module holds the fns
/// and their unit tests, and no integration test names a public module
/// for them.
pub use systemd::{
    argv as systemd_argv, argv_no_unit as systemd_argv_no_unit, argv_units as systemd_argv_units,
    user_argv as systemd_user_argv,
};
