//! A matter, one thing a manager wants to do, and what becomes of it.

use crate::record::{Stage, founded, stands};
use crate::{
    Action, By, Did, Holds, Manager, MatterNo, Mode, Now, Reason, Record, RecordNo, Subject,
};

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
pub enum Event {
    /// Its subject was read, or was not to be read.
    Read(Now),
    /// This was recorded: a person's yes or no to it, or an undoing.
    Recorded(Record),
    /// The manager took it back.
    TakenBack,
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
        (MatterState::Proposed, Event::Recorded(r)) if answers(m, r) => match r.did {
            Did::Action(_) => Some(MatterState::Decided(r.no)),
            Did::Refuse(_) => Some(MatterState::Refused(r.no)),
            _ => None,
        },
        (MatterState::Proposed, Event::TakenBack) => Some(MatterState::Withdrawn),
        (MatterState::Decided(no), Event::Recorded(r)) if r.did == Did::Undo(no) => {
            let may = r.by.is_person() || r.by == By::Manager(m.manager.clone());
            may.then_some(MatterState::Undone(r.no))
        }
        _ => None,
    }
}

/// Whether `r` is a person's answer to `m` as it was proposed.
fn answers(m: &Matter, r: &Record) -> bool {
    r.by.is_person()
        && r.proposed_by.as_ref() == Some(&m.manager)
        && matches!(r.did, Did::Action(a) | Did::Refuse(a) if a == m.action)
        && r.on == m.on
        && founded(r)
}
