//! Work orders: one id of the industry's own for a piece of work, with
//! references to the tickets, blueprints and changes it stands for in other
//! systems.
//!
//! Being built and switched off (tehas-app/tehas-industry#2398): no program
//! links this crate, and `crates/xtask/tests/it/work_orders.rs` holds that.
//!
//! `id` holds the prefix and the short form, `TA-1042`. `remote` says what a
//! reference to an outside object is. `rules` says which state may follow
//! which. All three are pure. `store` keeps the work orders in one SQLite
//! file, whose tables and versions are `schema`'s. `copy` writes
//! that file to another place, and makes a store of such a copy.

mod copy;
mod error;
mod id;
mod remote;
mod rules;
mod schema;
mod store;
mod words;

pub use error::Error;
pub use id::{Name, Prefix, Short};
pub use remote::{HeldRef, Kind, RemoteRef, Role, Site};
pub use rules::{OnSet, Relation, State};
pub use store::{
    About, Appended, Change, Entry, Followed, Linked, Minted, Resolved, Store, Typed, WorkOrder,
};
