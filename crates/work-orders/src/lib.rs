//! Work orders: one id of the industry's own for a piece of work, with
//! references to the tickets, blueprints and changes it stands for in other
//! systems.
//!
//! Being built and switched off (tehas-app/tehas-industry#2398): no program
//! links this crate, and `crates/xtask/tests/it/work_orders.rs` holds that.
//!
//! `id` holds the prefix and the short form, `TA-1042`. `remote` says what a
//! reference to an outside object is. `rules` says which state may follow
//! which. All three are pure.

mod id;
mod remote;
mod rules;
mod words;

pub use id::{Name, Prefix, Short};
pub use remote::{HeldRef, Kind, RemoteRef, Role};
pub use rules::{OnSet, Relation, State};
