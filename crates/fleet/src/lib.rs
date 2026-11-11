//! industry-fleet: the laptop program that moves one industry, its
//! factories and its settings forward from one press.
//!
//! This much of it is the approval: the plan as canonical bytes, the file
//! the laptop writes them to on the host before it asks, the per-industry
//! key that never leaves the laptop, and the ticket that proves a person
//! said yes to exactly those bytes. The report reads each industry of
//! `[fleet]` and says what a rollout would do, changing nothing. Nothing
//! here reads a clock: `now` is always a parameter.
//!
//! Then the rollout's frame on the host: the lock one rollout of an
//! industry holds for its whole run, and the steps it runs under it. The
//! rollout runs on the host as one transient unit per industry, started
//! from the laptop and left running when the laptop goes away. And the
//! way out of it by hand: an unlock voids the ticket so a live rollout stops
//! between steps, and clears what a run that died left, never killing one.
//!
//! The crate does not depend on the `industry` crate. It carries its own
//! layout and its own runner, so no crate in the workspace depends back on
//! `industry`.

pub mod approval;
pub mod control;
pub mod github;
pub mod hex;
pub mod keys;
pub mod layout;
pub mod lock;
pub mod plan;
pub mod pull_request;
pub mod push;
pub mod releases;
pub mod report;
pub mod rollout;
pub mod run;
pub mod ticket;
pub mod unit;
pub mod unlock;

/// Seconds since the epoch, as the laptop's clock gives them.
pub type Seconds = i64;
