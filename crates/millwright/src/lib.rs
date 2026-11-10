//! Millwright: decides on parked issues from outside the factories (spec,
//! "Millwright"). It reads GitHub and its own tickets index, asks a model
//! through the gateway, and acts on GitHub as its own account within the
//! millwright's grant tehas gives it.
//!
//! The rules are the script's, in pure functions with their own tests:
//! [`facts::read`] says what millwright may decide on an issue, and
//! [`check::check`] holds the model's answer to that.
//!
//! The crate also builds `industry-millwright`, the millwright skill's
//! helper: the verbs that hold logic for the skill's scripts (`factory`,
//! `overlap`, `takeover`, `stuck`, `titles`, `stale`, `merges`, `held`,
//! `approvals`, `file-issue`, `reserved`, `release`), and the memory's verbs,
//! all of `mw-mem` (`mem`). It starts no cycle;
//! the factory's dispatcher does.

pub mod approvals;
pub mod bounded;
pub mod check;
pub mod comment;
pub mod factory;
pub mod facts;
pub mod file_issue;
pub mod github;
pub mod hold;
pub mod marker;
pub mod mem;
pub mod merge;
pub mod overlap;
pub mod pseudonym;
pub mod pulls;
pub mod release;
pub mod reserved;
pub mod run;
pub mod stale;
pub mod sweep;
pub mod takeover;
pub mod tickets;
