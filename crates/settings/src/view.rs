//! One view of the settings per consumer: a narrow type built from a loaded
//! [`Settings`](crate::Settings) that holds only what that consumer reads
//! (plan `2026-11-21-coding-standard-v2.md`, I7 step 16). A consumer loads
//! the settings, says their notes, builds its view and reads nothing else.
//!
//! A section only one consumer reads has its loaded type here too, in that
//! consumer's module. `Settings` still names it in a public field until
//! every consumer is on a view and the fields close.

pub mod engineer;
pub mod fleet;
