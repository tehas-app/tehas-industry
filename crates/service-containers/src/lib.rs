//! The services' containers on the host: the workshop's and Obeya's, each
//! made or brought up to date by its `create`, with its units; the
//! toolchain the workshop's container pins (`Toolchain`, from the factory's
//! versions); and the host's names, the Caddy routes to them (`names::apply`). Each container's steps are
//! provision's. The host's records (the skills repositories) and industry's
//! version are read by the caller and passed in, so nothing here reads one
//! of its own.

mod annex;
mod fence;
mod machine;
pub mod names;
pub mod obeya;
mod public_text;
mod service;
pub mod toolchain;
pub mod workshop;

pub use fence::{
    fence_problem, nftables_first, nftables_unavailable, records_shut, runs as workshop_runs,
};

// The annex recipe stays a private module: the binary and the tests name
// these items at the root, by a named list and no glob, and read the entry
// of the registry beside them (#2527 A2).
pub use annex::{
    KeptPlugin as AnnexKeptPlugin, Machine as AnnexMachine, Pair as AnnexPair,
    clear_kept as annex_clear_kept, clear_view as annex_clear_view,
    container_steps as annex_container_steps, create as annex_create,
    kept_plugins as annex_kept_plugins, listed_refused as annex_listed_refused,
    names_problems as annex_names_problems, releases as annex_releases,
    start_steps as annex_start_steps, steps as annex_steps,
};

pub use public_text::notes as public_text_notes;
