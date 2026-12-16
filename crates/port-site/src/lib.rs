//! The seam between industry's programs and tehas's ports: what a program
//! needs to run a pass over a `Site` it holds as `Arc<dyn Site>`, with no
//! adapter of any provider behind it. In [`pass`] the blocking runner and
//! the pass's `Handles`, in [`callers`] the names the meter counts
//! industry's passes under, and in [`targets`] the reading and writing of
//! a milestone's number in a target's id.

pub mod callers;
pub mod pass;
pub mod targets;
