//! A matter, one thing a manager wants to do, and what becomes of it.

use crate::record::{Stage, stands};
use crate::{Action, Holds, Manager, MatterNo, Mode, Now, Reason, RecordNo, Subject};

/// How far a matter has come. A `Decided` one can still be undone; from
/// every state after that nothing leads on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatterState {
    /// A person is asked.
    Proposed,
    Decided(RecordNo),
    Refused(RecordNo),
    /// Its subject changed before anyone answered. The manager may propose
    /// again.
    Stale,
    /// The manager took it back, or its subject is gone.
    Withdrawn,
    Undone(RecordNo),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matter {
    pub no: MatterNo,
    pub manager: Manager,
    pub action: Action,
    pub on: Subject,
    pub why: Reason,
    pub state: MatterState,
}

/// What happens to a matter.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::large_enum_variant,
    reason = "an event is looked at once and never kept"
)]
pub enum Event {
    /// Its subject was read, or was not to be read.
    Read(Now),
    /// A person agreed, in this record.
    Agreed(RecordNo),
    /// A person said no, in this record.
    Refused(RecordNo),
    /// The manager took it back.
    TakenBack,
    /// The decision was undone, in this record.
    Undone(RecordNo),
}

/// What comes of something a manager wants to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    /// The manager may not do it, and nothing is kept.
    Refuse,
    /// A person is asked.
    Ask,
    /// The manager decides.
    Decide,
}

/// What a manager's wish comes to in the mode in force.
pub fn open(mode: Mode) -> Opening {
    match mode {
        Mode::Off => Opening::Refuse,
        Mode::Propose => Opening::Ask,
        Mode::Decide => Opening::Decide,
    }
}

/// The state of `m` after `e`, or None when nothing changes.
pub fn step(m: &Matter, e: &Event) -> Option<MatterState> {
    match (m.state, e) {
        (MatterState::Proposed, Event::Read(now)) => match stands(&m.on, now, Stage::Proposed) {
            Holds::Moved => Some(MatterState::Stale),
            Holds::Gone => Some(MatterState::Withdrawn),
            // Not read is no change: the question waits for the next reading.
            _ => None,
        },
        (MatterState::Proposed, Event::Agreed(no)) => Some(MatterState::Decided(*no)),
        (MatterState::Proposed, Event::Refused(no)) => Some(MatterState::Refused(*no)),
        (MatterState::Proposed, Event::TakenBack) => Some(MatterState::Withdrawn),
        (MatterState::Decided(_), Event::Undone(no)) => Some(MatterState::Undone(*no)),
        _ => None,
    }
}
