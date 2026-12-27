//! What a tehas factory answers over its read interface (HTTPS and JSON,
//! tehas `docs/specs/2026-12-24-read-interface.md`): the types alone, read
//! from bytes. No network is here and no TLS.
//!
//! The facts are those of the factory's MCP server, so the answers are
//! read into the types of [`factory_api::mcp`]. What differs is written
//! here: the envelopes of `runs`, `run` and a log's part, the refusals,
//! and what the commands print that set a reader up.
//!
//! A text in an answer is the factory's, as given: whoever prints it takes
//! its control signs out. The errors and refusals of this crate are safe
//! to print.

mod answers;
mod commands;
mod refusal;
mod time;

pub use answers::{Body, Unread};
pub use commands::{
    Cert, CertMade, CertShow, CertSwitched, Key, KeyGone, KeyList, KeyMade, KeyRow, KeyState,
    KeysRemoved, Pin, Place,
};
pub use refusal::{Kind, Refusal};
pub use time::running_id;

/// The feature word of a release that has the interface. It does not say
/// that the factory has it switched on.
pub const FEATURE: &str = "read-interface";

/// The factory's host setting that switches the interface on.
pub const SETTING: &str = "TEHAS_READ_SERVER";

/// The port it answers on.
pub const PORT: u16 = 8083;

/// Its unit, one of the factory's user.
pub const UNIT: &str = "tehas-read.service";
