//! What a tehas factory answers over its read interface (HTTPS and JSON,
//! tehas `docs/specs/2026-12-24-read-interface.md`), read from bytes into
//! types, and the [`Client`] that asks for it. [`Reads`] are the reads of a
//! factory by the one road that its [`Record`] names: this interface or its MCP
//! server.
//!
//! The facts are those of the factory's MCP server, so the answers are
//! read into the types of [`factory_api::mcp`]. What differs is written
//! here: what an answer must have before it is read into them, the refusals,
//! and what the commands print that set a reader up.
//!
//! A text in an answer is the factory's, as given: whoever prints it takes
//! its control signs out. The errors and refusals of this crate are safe
//! to print.

mod answers;
mod client;
mod commands;
mod host;
mod pages;
mod pin;
mod reads;
mod record;
mod refusal;
mod road;
mod shape;
mod ticket;
mod time;
mod writing;

pub use answers::{Body, Unread};
pub use client::{Ask, Client, Failure, Pin, Said};
pub use commands::{
    Cert, CertMade, CertPin, CertShow, CertSwitched, Closed, ClosedWord, Key, KeyGone, KeyId,
    KeyList, KeyMade, KeyName, KeyRow, KeyState, KeysRemoved, Place, PortState, PortWord, Unlisted,
    UnlistedWord,
};
pub use host::{
    Answer, Asked, COMMAND_TIME, Command, Did, Facts, Fault, First, Host, KeyFacts, KeyPlace,
    LastPass, Mark, Offer, Opening, PASS_TIME, Passed, PlaceFault, Port, ProbeFault, REMOVAL,
    REMOVALS, STAGED, Stood, Unasked, facts, remove_keys, takes,
};
pub use pages::{EventsPage, FactoryStatus, Hold, LogPart, RunFound, RunsPage};
pub use pin::{NotTaken, Pinned};
pub use reads::{Factory, ReadError, Reads};
pub use record::{Before, HttpsRoad, Keys, Reader, Record, RecordError, Road};
pub use refusal::{Kind, Refusal};
pub use road::{Choice, Features, LastRead, NoRoad, Recorded, choose};
pub use ticket::{Doubt, LastRun, TicketRuns};
pub use time::running_id;
pub use writing::{Writing, are_folders_sound};

/// The feature word of a release that has the interface. It does not say
/// that the factory has it switched on. It stands here while the interface is
/// being built: factory-api's public names are in the frozen list of names.
pub const FEATURE: &str = "read-interface";

/// The factory's host setting that switches the interface on.
pub const SETTING: &str = "TEHAS_READ_SERVER";

/// The port it answers on.
pub const PORT: u16 = 8083;

/// Its unit, one of the factory's user.
pub const UNIT: &str = "tehas-read.service";
