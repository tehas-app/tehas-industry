//! Why a read behind the landing page gave nothing. The reads know it: the
//! gate's token use and millwright's memory. The page and the Interface's
//! program are told the kind and the time and never the text, which can name
//! a path or quote what somebody wrote. The text is for the workshop's log.

use std::fmt;

use gate_client::UsageFault;

/// What kept a read from its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    /// Nothing came, or not in time: the gate is down or refuses.
    NoAnswer,
    /// Something came that does not read.
    Unreadable,
    /// Somebody else holds it.
    Locked,
    /// Anything else, which the log says.
    Other,
}

/// The last try of a read, when it failed: all of it that is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    /// When the try began, in seconds since the epoch.
    pub at: i64,
}

/// A read that failed, with its text for the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadError {
    pub kind: FailureKind,
    why: String,
}

impl ReadError {
    pub fn new(kind: FailureKind, why: String) -> ReadError {
        ReadError { kind, why }
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.why)
    }
}

impl From<UsageFault> for ReadError {
    fn from(fault: UsageFault) -> ReadError {
        match fault {
            UsageFault::NoAnswer(why) => ReadError::new(FailureKind::NoAnswer, why),
            UsageFault::Unreadable(why) => ReadError::new(FailureKind::Unreadable, why),
        }
    }
}
