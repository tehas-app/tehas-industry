//! The seam between industry's programs and tehas's ports: what a program
//! needs to run a pass over a `Site` it holds as `Arc<dyn Site>`, with no
//! adapter of any provider behind it. In [`pass`] the blocking runner and
//! the pass's `Handles`, in [`callers`] the names the meter counts
//! industry's passes under, in [`targets`] the reading and writing of a
//! milestone's number in a target's id, in [`rows`] the rows file that
//! names the repositories with a host, and in [`sites`] the sites of one
//! program: the rows read, the sockets of their rows reached, and the
//! host's words kept. In [`entry`] the seam's reader of the release's
//! vetted entry: the one adapter the release carries, with the label,
//! docs, origins and reach its programs read from it. In [`testing`]
//! (feature `testing`, for dev-dependencies alone) a site stands behind
//! real sockets, so a test drives a program as a host drives it.

pub mod callers;
pub mod entry;
pub mod pass;
pub mod rows;
pub mod sites;
pub mod targets;

#[cfg(feature = "testing")]
pub mod testing;
