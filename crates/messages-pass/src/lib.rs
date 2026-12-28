//! One pass over the messages between factories, through tehas's ports. The
//! rules are in the crate messages, and what is kept in messages-store.
//!
//! A pass waits on the network, so it is no async function: its caller runs
//! it on the blocking pool. A caller that gives it up does not stop it, and
//! the store's lock stays with it until its last answer is saved.

mod answers;
mod file;
mod look;
mod pass;
mod world;

pub use pass::{CALLS, Report, Unread, Waits, once};
pub use world::{Clock, Factory, OnQueue, Queue, World};
