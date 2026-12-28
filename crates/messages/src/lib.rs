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
//!
//! `put` is a message as it is put, and `request` a request that was filed.
//!
//! `item` tells one ticket from another one with its name and number.
//!
//! `again` says whether a message was put before.
//!
//! `circle` finds requests that come back, and tickets that wait on each
//! other.
//!
//! `within` holds the limits.
//!
//! `way` decides whether a message goes: the table of who may say what, what
//! the visibility of the two sides says, and the owner's answers.
//!
//! `filing` writes to the code host once: what to do with a write whose
//! answer was lost.
//!
//! `text` writes the issue and the comments, and `says` what a refusal says.
//!
//! `seen` makes one reading of what the ports answered, and `step` says how a
//! reading of the asked factory moves a request on.

mod again;
mod body;
mod circle;
mod filing;
mod item;
mod names;
mod put;
mod request;
mod says;
mod seen;
mod step;
mod text;
mod verdict;
mod way;
mod within;

pub use again::{Again, Seen, again};
pub use body::{ANSWER_MAX, Body, DoneWhen, NOTE_MAX, REQUEST_MAX, Refusal, check_body};
pub use circle::{CHAIN_MAX, chain, circle, may_go_on};
pub use filing::{
    CALL, Came, Do, GIVE_UP, Hit, LOST_MAX, Look, Made, SETTLE, Start, Stop, Write, came, kept_out,
    next,
};
pub use item::{Asker, Item, Side, Sides};
pub use names::{FactoryName, Id, Kind, Login, TicketRef};
pub use put::{Key, Put, Receiver, Sender};
pub use request::{Landed, Request, State};
pub use says::says;
pub use seen::{AskedReads, Reads};
pub use step::{Asked, Issue, QUIET, Read, Reading, Step, UNCLEAR, Unclear, stands, step};
pub use text::{
    FILED_MAX, Filing, News, Token, Way, answer_text, names_private, request_text, request_title,
};
pub use verdict::{Verdict, Why};
pub use way::{
    Agents, Inbox, OnDone, Policy, Press, PrivateLine, Reach, Rights, Sending, TextSum, Visibility,
    may_cross, may_put, reaches, way,
};
pub use within::{Counts, Limit, NOTES_AN_HOUR, NOTES_WAITING, RequestLimits, Seconds, within};
