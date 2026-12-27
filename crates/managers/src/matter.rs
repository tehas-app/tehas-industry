//! A matter, one thing a manager wants to do, and what becomes of it.

use std::collections::BTreeSet;

use crate::record::{Stage, founded, stands};
use crate::{
    Action, By, Charter, Did, Grounds, Holds, Manager, MatterNo, Mode, Now, QuestionNo, Reason,
    Record, RecordNo, Subject, fits, holds, in_force,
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
    /// The question a person is asked about it. None when the manager decides
    /// it by itself.
    pub question: Option<QuestionNo>,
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

/// What it comes to that `who` wants to do `action` on `on`: refused when it
/// may not do it on that at all, else as the mode in force says. A person is
/// asked where the manager may not decide by itself, whatever the mode.
pub fn open(
    charter: &Charter,
    stepped_back: &BTreeSet<(Manager, Action)>,
    who: &Manager,
    action: Action,
    on: &Subject,
) -> Opening {
    if !fits(who, action, on) {
        return Opening::Refuse;
    }
    let mode = in_force(charter, stepped_back, who, action);
    match mode.min(action.at_most()) {
        Mode::Off => Opening::Refuse,
        Mode::Propose => Opening::Ask,
        Mode::Decide => Opening::Decide,
    }
}

/// The matter that is there already for `who` doing `action` on `on`: one that
/// is open, or whose decision still holds. Then no other is opened. A decision
/// whose subject is not read counts as holding: nothing says that it does not.
/// One that ended in another way leaves room for a new one.
pub fn known<'a>(
    matters: &'a [Matter],
    records: &[Record],
    (who, action, on): (&Manager, Action, &Subject),
    now: &Now,
) -> Option<&'a Matter> {
    let there = |m: &&Matter| match m.state {
        MatterState::Proposed => true,
        MatterState::Decided(no) => records.iter().find(|r| r.no == no).is_some_and(|r| {
            let later: Vec<Record> = records.iter().filter(|l| l.no > no).cloned().collect();
            matches!(holds(r, &later, now), Holds::Yes | Holds::NotRead)
        }),
        _ => false,
    };
    matters
        .iter()
        .filter(|m| m.manager == *who && m.action == action && m.on == *on)
        .find(there)
}

/// The state of `m` after `e`, or None when nothing changes. `later` is the
/// records after the one in `e`: one that was undone moves nothing.
pub fn step(m: &Matter, e: &Event, later: &[Record]) -> Option<MatterState> {
    match (m.state, e) {
        (MatterState::Proposed, Event::Read(now)) => match stands(&m.on, now, Stage::Proposed) {
            Holds::Moved => Some(MatterState::Stale),
            Holds::Gone => Some(MatterState::Withdrawn),
            // Not read is no change: the question waits for the next reading.
            _ => None,
        },
        (MatterState::Proposed, Event::Recorded(r)) if answers(m, r, later) => match r.did {
            Did::Action(_) => Some(MatterState::Decided(r.no)),
            Did::Refuse(_) => Some(MatterState::Refused(r.no)),
            _ => None,
        },
        (MatterState::Proposed, Event::TakenBack) => Some(MatterState::Withdrawn),
        (MatterState::Decided(no), Event::Recorded(r)) if r.did == Did::Undo(no) => {
            let may =
                r.by.is_person() || m.question.is_none() && r.by == By::Manager(m.manager.clone());
            may.then_some(MatterState::Undone(r.no))
        }
        _ => None,
    }
}

/// Whether `r` is a person's answer to `m` as it was proposed, given on its
/// own question and not undone since.
fn answers(m: &Matter, r: &Record, later: &[Record]) -> bool {
    let Grounds::Press { question, .. } = &r.grounds else {
        return false;
    };
    r.by.is_person()
        && r.proposed_by.as_ref() == Some(&m.manager)
        && matches!(r.did, Did::Action(a) | Did::Refuse(a) if a == m.action)
        && r.on == m.on
        && question.is_some()
        && *question == m.question
        && founded(r)
        && !later.iter().any(|l| l.did == Did::Undo(r.no))
}
