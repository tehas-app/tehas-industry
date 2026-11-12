//! `industry-engineer`, the industrial engineer (spec
//! `docs/specs/2026-11-09-cycle-scoring.md`). Its first job is cycle
//! scoring: per factory, the pull requests merged since a cursor, matched to
//! the cycle that opened each through the factory API, and kept in its own
//! store as the queue the scoring reads. A pull request with no cycle it can find is recorded as
//! `unscored` with the reason, never guessed.
//!
//! [`decide`] is the decision of what to score: pure, with its own tests
//! (AGENTS.md rule 4). [`finder`] reads GitHub and the factories through
//! traits, so its tests use fakes. [`store`] is the SQLite store.
//! [`config`] reads what the finder needs of each factory from the
//! settings. [`report`] reads the store for people: the weekly trend of
//! the scores and the counts `industry status` shows.
//!
//! [`tally`] parses the two models' answers and keeps the tally, pure.
//! [`score`] asks the models through [`model_client::Prompt`], so its tests use
//! fakes, and writes the scores to the store. [`record`] cuts what is read of
//! a cycle into the parts the models read, pure. [`scoring`] is the pass that
//! reads each queued cycle through the factory API and GitHub, behind traits,
//! and scores it against the shipped rubrics under the day's token limit.
//!
//! [`findings`] is its second job, cycle findings: the cycles that parked or
//! failed, read through the factory API, put to the model, and what is not
//! already tracked filed in the millwright's backlog through its one filing
//! route. It runs only while the factory's own improvement loop is held.

pub mod config;
pub mod decide;
pub mod finder;
pub mod findings;
pub mod record;
pub mod report;
pub mod score;
pub mod scoring;
pub mod store;
pub mod tally;

/// The engineer's state directory: its store, kept across upgrades.
pub const STATE: &str = "/var/lib/industry-engineer";
/// The store's file in the state directory.
pub const STORE: &str = "engineer.db";
