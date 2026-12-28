//! A factory's machine and what industry keeps of it: the factory made
//! (`create`, with the `Runner` that runs each step and the `System` that
//! runs them on this host) or moved in (`adopt`), drained, upgraded, started
//! and stopped (`lifecycle`), its hold, its journal lines, its disk guard,
//! its archive and analytics, the Incus backend, the GitHub reads
//! of an install and the host's layout; systemctl's and git's words it asks
//! of their owners in the argv-owners crate (#1978). The industry binary
//! passes in its own version where an install writes it, so nothing here reads one of its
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
//! every item a reader names from them has a name here at the root.
//! Among them the adapter rules (`adapter`: the certificate making and
//! renewal, the pin shape and the one run shift, the rules a rows file
//! must pass and the one writer of the machine's), the machine's own, which
//! its adapter hosts in industry-host and the workshop container's in
//! service-containers now call as one copy. Where
//! two of them declare the same name, or one of them and the root, the
//! root spells it with its module's word (`ANALYTICS_REASON_MAX` and
//! `HOLD_REASON_MAX`, `analytics_answer_of`, `AnalyticsRefusal` beside the
//! port's `Refusal`, `archive_lock`, `hold_read` and `install_read`,
//! `hold_write`, `install_write` and `journal_write`); each keeps its declared
//! name in its
//! own module.

pub mod create;
pub mod disk;
pub mod layout;
pub mod lifecycle;
pub mod releases;

mod adapter;
mod adopt;
mod analytics;
mod app_key;
mod archive;
mod bounds;
mod downloads;
mod hold;
mod incus;
mod installed;
mod journal;
mod machines;
mod plugin_at;
mod plugin_change;
mod plugin_clone;
mod plugin_pack;
mod plugin_pins;
mod plugin_yes;

pub use adapter::{
    ADAPTER_PIN, CertSpec, FactoryPin, Listener, Pin, ROWS_FOLDER, RowEntry, RowsDoc, cert_make,
    cert_names, cert_pin, cert_probe, change_rows, check_rows, ensure_cert, is_hex64, is_row_id,
    parse_pin, parse_rows, pin_of, read_rows, render_rows, rows_file, shift_pins, spki,
    stand_rows_folder, workshop_rows,
};
pub use adopt::{
    STOPPED, adopt, adopt_steps, after_steps, enabled_units, store_report, valid_source,
};
pub use analytics::{
    Answer, FEATURE, KEY_ENV, POST_MAX_TIME, Post, REASON_MAX as ANALYTICS_REASON_MAX,
    Refusal as AnalyticsRefusal, SAYS_OFF, SETTINGS, State as ArchiveState,
    answer_of as analytics_answer_of, key, note, pending, pending_at, pending_dir, pending_name,
    read_json, read_note, read_state, state_path, write_state,
};
/// Whether a factory's key of the adapter's app is the host's, and which file
/// its release reads.
pub use app_key::{
    Beside as AppKeyBeside, CONFIG_PLAIN_SH, KEY_NAMED_SH, KEY_SUM_SH, KEYS_PLAIN_SH,
    TOKENS_GONE_SH, beside as app_key_beside, read_at as app_key_read_at,
};
pub use archive::{
    COPY_BOUND, CURSOR, CYCLES, Cursor, EXPORT_BOUND, FIRST_CURSOR, HISTORY_BOUND,
    HISTORY_DIR_MODE, Job, LOCK, ROOM_LEFT, Unready, archive, check_dir, cursor_path, cycles_dir,
    history_dir, lock as archive_lock,
};
/// What a terminal may show of a text a machine gave, and how it is told.
pub use bounded::{entry, plain, plain_lines, tell};
pub use bounds::{
    AFTER_INTERRUPT, APT_BOUND, END_FOR, PUT_BACK_BOUND, SETUP_BOUND, STEP_BOUND, guest_limit,
};
/// The vendored kit's feature words, which `cargo xtask config-check`'s
/// push is held to as the install's is ([`create::plugin_push`],
/// [`create::upstream_push`]), never the live factory's `tehas api`, and
/// the word that opens the upstream's lines.
pub use factory_api::{ADAPTER_UPSTREAM, factory::quote, kit_words};
pub use hold::{
    CHAT, Hold, REASON_MAX as HOLD_REASON_MAX, check_reason, clear, read as hold_read, shown, who,
    write as hold_write,
};
/// The factory API's backend over Incus: its place is the adapter's
/// (`incus::factory`, IND-G1 slice 12), and these are its names for the
/// callers that run a factory's own commands: industry, industry-host,
/// service-containers and this crate's own modules.
pub use incus::factory::{Backend, Factory, Incus, Output, RUN_TIMEOUT, first_line, read_disk};
pub use installed::{Install, read as install_read, write as install_write};
pub use journal::{FACTORY, GATE, args, line, write as journal_write};

pub use plugin_change::{
    Order as PluginOrder, Stop as PluginStop, What as PluginWhat, change as change_plugin,
};
pub use plugin_pins::refused as plugin_versions_refused;

pub use incus::argv::{
    AFTER_SETUP_SH, ALONE_SH, BRIDGE, Line, PUT_AS_USER_SH, PUT_SH, SETUP_SH, at_work_in,
    host_as_user, look_in, past_a_setup, units_in,
};
#[cfg(feature = "fakes")]
pub use incus::guest::{roots_in, users_folders};
pub use incus::transport::{How, Local, Transport};
#[cfg(feature = "fakes")]
pub use incus::transport::{NoneRuns, Replay, Sample};
pub use incus::{IncusMachines, over_runner};
#[cfg(feature = "fakes")]
pub use machines::fake::{
    BootStep, Call, FakeMachines, Files, LostAs, Times, odd, refuses, times_out,
};
pub use machines::{
    Boot, Bound, Bridge, BridgeProbe, BridgeSpec, CpuLimit, Did, Ended, EnvName, Fault, Force, Got,
    GuestCommand, GuestFile, GuestPath, HostCommand, HostName, HostPath, Ids, Image, Invalid, Keep,
    Kind, Limits, MachineHost, MachineName, MachineSpec, MachineState, Machines, MemoryLimit, Mode,
    NameSuffix, Nic, Note, OfSetup, Op, OwnNic, Owner, Pool, Presence, ProgramName, PutFile, Ran,
    Reach, Refusal, RootDisk, RootUsage, Run, SAID_MAX, Said, Secret, Sent, Service, Size, Status,
    Target, UserName, Version, Who,
};
