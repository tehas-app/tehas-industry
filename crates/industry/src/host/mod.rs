//! The host's commands as the binary parses and runs them (`cli`): the
//! host's parts are industry-host's, and cli gives them what only the
//! binary has, such as this program's version.

mod attended;
pub mod cli;
mod reads;

pub use attended::{Attended, attend, told};
