//! The message rules (spec `docs/specs/2026-11-07-messages.md`): what one
//! part of an industry may say to another.
//!
//! Pure functions (AGENTS.md rule 4). The caller keeps the messages, reads
//! the clock and the code host, and carries out what these decide. Nothing
//! here gives a message's text the force of a permission.
//!
//! `names` is who and what a message can name.
//!
//! `body` is what each kind of message says, and [`check_body`].

mod body;
mod names;

pub use body::{ANSWER_MAX, Body, DoneWhen, NOTE_MAX, REQUEST_MAX, Refusal, check_body};
pub use names::{FactoryName, Id, Kind, Login, TicketRef};
