//! Millwright: decides on parked issues from outside the factories (spec,
//! "Millwright"). It reads GitHub and its own tickets index, asks a model
//! through the gateway, and acts on GitHub as its own account. Every start it
//! asks for is the factory's `tehas start`, on a person's approval.
//!
//! The rules are the script's, in pure functions with their own tests:
//! [`facts::read`] says what millwright may decide on an issue, and
//! [`check::check`] holds the model's answer to that.
//!
//! The crate also builds `industry-millwright`, the millwright skill's
//! helper: the verbs that hold logic for the skill's scripts (`factory`,
//! `overlap`, `stuck`, `titles`, `stale`, `held`,
//! `approvals`, `file-issue`, `reserved`, `release`, `audit-agent`), and the
//! memory's verbs,
//! all of `mw-mem` (`mem`). It starts no cycle;
//! the factory's dispatcher does.

pub mod approvals;
pub mod audit_agent;
pub mod bounded;
pub mod check;
pub mod comment;
// The process environment as text (IND-G10 N8-1).
mod environment;
pub mod factory;
pub mod facts;
pub mod file_issue;
pub mod hold;
pub mod marker;
pub mod mem;
pub mod overlap;
pub mod pseudonym;
pub mod pulls;
pub mod release;
pub mod reserved;
pub mod run;
// How millwright reaches GitHub through tehas's ports (I4 slice 14).
mod site;
pub mod stale;
pub mod sweep;
pub mod tickets;

pub use environment::{NotUnicode, process_vars, setting, unicode_vars};
pub use site::{
    API_SETTING, BATCH, OPERATOR, Operator, Said, read_hold, runtime as site_runtime,
    say as say_once,
};
