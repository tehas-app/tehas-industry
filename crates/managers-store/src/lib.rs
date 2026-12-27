//! The managers' file. The rules are in the crate managers: this keeps what
//! they decide, and asks them again inside each transaction, on what the
//! file holds at that moment.
//!
//! `store` is the file and what can be done with it.
//!
//! `rows` is how a value stands in a column.

mod error;
mod rows;
mod store;

pub use error::Error;
pub use store::{Asked, NewMatter, NewQuestion, Opened, Pass, Proposal, Store};
