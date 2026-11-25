//! One view of the settings per consumer: a narrow type built from a loaded
//! [`Settings`](crate::Settings) that holds only what that consumer reads
//! (plan `2026-11-21-coding-standard-v2.md`, I7 step 16). A consumer loads
//! the settings, says their notes, builds its view and reads nothing else.
//!
//! A section has its loaded type here too, in the module of the consumer
//! that reads it whole. `Settings` still names it in a public field until
//! every consumer is on a view and the fields close. Another crate that asks
//! only whether the section is there asks an accessor of `Settings`
//! ([`Settings::engineer_on`](crate::Settings::engineer_on),
//! [`Settings::obeya_on`](crate::Settings::obeya_on)), which stays when the
//! fields close.

pub mod archive;
pub mod disk;
pub mod engineer;
pub mod fleet;
pub mod names;
pub mod obeya;
pub mod push;
pub mod workshop;
