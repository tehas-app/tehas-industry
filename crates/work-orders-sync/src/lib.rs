//! What the tickets of a site do to the work orders: which get one, what
//! changes on one, and what is left for a person.
//!
//! Being built and switched off (tehas-app/tehas-industry#2398): no program
//! links this crate, and `crates/xtask/tests/it/work_orders.rs` holds that.
//!
//! It has the store and the values it is given. It reads no settings, asks no
//! site and has no clock.

mod take;

pub use take::{Parent, Report, Seen, key, take_in};
