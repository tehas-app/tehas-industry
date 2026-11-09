//! `industry-engineer`, the industrial engineer (spec
//! `docs/specs/2026-11-09-cycle-scoring.md`). Its first job is cycle
//! scoring. This crate holds the part that needs no model: per factory, the
//! pull requests merged since a cursor, matched to the cycle that opened
//! each through the factory API, and kept in its own store as the queue the
//! scoring reads. A pull request with no cycle it can find is recorded as
//! `unscored` with the reason, never guessed.
//!
//! [`decide`] is the decision of what to score: pure, with its own tests
//! (AGENTS.md rule 4). [`finder`] reads GitHub and the factories through
//! traits, so its tests use fakes. [`store`] is the SQLite store.
//! [`config`] reads what the finder needs of each factory from the
//! settings. [`report`] reads the store for people: the weekly trend of
//! the scores and the counts `industry status` shows.

pub mod config;
pub mod decide;
pub mod finder;
pub mod report;
pub mod store;

/// The engineer's state directory: its store, kept across upgrades.
pub const STATE: &str = "/var/lib/industry-engineer";
/// The store's file in the state directory.
pub const STORE: &str = "engineer.db";
