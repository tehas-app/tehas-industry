//! The reader of a plugin's manifest, and the words `tehas plugin review`
//! says of it. tehas-core re-exports each module at the path it had there.
//! A tool outside this repository builds the crate from a release's source,
//! so it depends on no other crate of the workspace but `tehas-ports`, and
//! it opens no file and no network. Such a tool calls [`face`].

pub mod caps;
pub mod face;
// The fuzz body of #3352, for the workspace in ../../../fuzz, and its fixed
// corpus, which runs as a unit test. A build for shipping leaves it out.
#[cfg(any(feature = "fuzzing", test))]
#[doc(hidden)]
pub mod fuzz;
pub mod grant;
pub mod hosts;
pub mod manifest;
pub mod needs;
pub mod params;
pub mod review;
#[cfg(test)]
mod schema;
pub mod shapes;
pub mod shown;
pub mod unseen;

pub use caps::*;
use shown::{is_ask_shape, is_key, json_shown, quoted, shown, Keep};
#[cfg(test)]
use shown::{unruly, SHOWN_MAX};
