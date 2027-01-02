//! The services' containers on the host: the workshop's and Obeya's, each
//! made or brought up to date by its `create`, with its units; the
//! toolchain the workshop's container pins (`Toolchain`, from the factory's
//! versions); and the host's names, the Caddy routes to them
//! (`names::write`). Each container's steps are provision's. The host's records (the skills repositories) and industry's
//! version are read by the caller and passed in, so nothing here reads one
//! of its own.

mod annex;
mod annex_key;
mod chat_keys;
mod fence;
mod gone;
mod machine;
pub mod names;
pub mod obeya;
mod public_text;
mod read;
mod service;
pub mod toolchain;
mod whose;
pub mod workshop;

pub use annex_key::{first as first_annex_key, off as annex_key_off};
pub use chat_keys::chat_keys_left;
pub use fence::{
    NFTABLES_BOUND, fence_problem, nftables_first, nftables_unavailable, records_shut,
    runs as workshop_runs,
};

// The annex recipe stays a private module: the binary and the tests name
// these items at the root, by a named list and no glob, and read the entry
// of the registry beside them (#2527 A2).
pub use annex::{
    ANSWER_RETRIES as ANNEX_ANSWER_RETRIES, KeptPlugin as AnnexKeptPlugin, Machine as AnnexMachine,
    Pair as AnnexPair, clear_kept as annex_clear_kept, clear_view as annex_clear_view,
    container_steps as annex_container_steps, create as annex_create,
    kept_plugins as annex_kept_plugins, listed_refused as annex_listed_refused,
    names_problems as annex_names_problems, not_run as annex_not_run, refused as annex_refused,
    releases as annex_releases, start_steps as annex_start_steps, steps as annex_steps,
};

pub use gone::apply as annex_gone;

// Asked by the tests at the root until an apply of a second annex can show
// them (#3224).
pub use gone::launched as annex_launched;
pub use public_text::notes as public_text_notes;
/// How the host keeps the factories' reads, and the workshop's part in them.
pub use read::{
    Ask as ReadAsk, But as ReadListBut, Commands as ReadCommands, ContainerKeys,
    NO_MARK as READ_NO_MARK, Pass as ReadPass, SHOWN as READ_SHOWN, Waits as ReadWaits,
    doctor as reads_doctor, first_records, gone as reads_gone, is_here as reads_are_here, is_https,
    is_left_over as read_is_left_over, keys_folder as read_keys_folder, leave as leave_reads,
    led_back as reads_led_back, moved_back, over_https, pass as reads_pass,
    write_list as write_read_list,
};
pub use whose::{held as annex_address_held, not_its_own as annex_machine_refused};
