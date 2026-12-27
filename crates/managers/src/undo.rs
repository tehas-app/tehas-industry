//! Undoing a decision. An undoing is a new record that names the old one.

use messages::TicketRef;
use queue::Order;

use crate::record::{founded, in_step};
use crate::{Action, By, Did, Now, Record, Refusal, Rights, Subject, answers_for, same_order};

/// What undoing a decision comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoWay {
    /// The factory's order goes back to this one.
    SetOrder(Order),
    /// The ticket is opened again, with a note to who asked.
    Reopen(TicketRef),
    /// The ticket gets a note. What runs already goes on.
    Note(TicketRef),
    /// No program can tell what to do, for this reason.
    AskPerson(Doubt),
}

/// Why a person must say how a decision is undone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// The order was moved since.
    Moved,
    /// The order could not be read.
    NotRead,
    /// The record holds no plan from before the one it made.
    NoPlan,
    /// No program does what would undo it.
    NoProgram,
}

/// Whether `who` may undo `r`: a manager only its own, and a person
/// what they could have answered.
/// A decision a person agreed to is that person's. Each is undone once: what
/// somebody did since is not the decision's any more.
pub fn may_undo(who: &By, rights: &Rights, r: &Record, later: &[Record]) -> Result<(), Refusal> {
    if !matches!(r.did, Did::Action(_)) || !founded(r) {
        return Err(Refusal::NothingToUndo);
    }
    match who {
        By::Manager(_) if *who == r.by => {}
        By::Person(login) => {
            let of = match &r.by {
                By::Manager(manager) => Some(manager),
                _ => r.proposed_by.as_ref(),
            };
            if !of.is_some_and(|m| answers_for(login, rights, m)) {
                return Err(Refusal::MayNotUndo);
            }
        }
        By::Manager(_) | By::Industry => return Err(Refusal::NotItsOwn),
    }
    if later.iter().any(|l| l.did == Did::Undo(r.no)) {
        return Err(Refusal::UndoneBefore);
    }
    Ok(())
}

/// How `who` undoes `r`, with the records after it and what is there now. The
/// caller asks before it writes the undoing, and keeps the way with it: once
/// the undoing is among `later`, there is nothing more to undo.
pub fn undo(
    who: &By,
    rights: &Rights,
    r: &Record,
    later: &[Record],
    now: &Now,
) -> Result<UndoWay, Refusal> {
    may_undo(who, rights, r, later)?;
    Ok(match &r.on {
        Subject::Order { before, after, .. } => match now {
            Now::Order(order, view) if same_order(after, order, view) => {
                UndoWay::SetOrder(in_step(before, view))
            }
            Now::Order(..) => UndoWay::AskPerson(Doubt::Moved),
            _ => UndoWay::AskPerson(Doubt::NotRead),
        },
        // A ticket is told whatever its text says by now, and a declined one
        // is closed.
        Subject::Ticket { ticket, .. } if r.did == Did::Action(Action::DeclineRequest) => {
            UndoWay::Reopen(ticket.clone())
        }
        Subject::Ticket { ticket, .. } => UndoWay::Note(ticket.clone()),
        Subject::Between { .. } => UndoWay::AskPerson(Doubt::NoPlan),
        Subject::Change { .. } | Subject::Mode { .. } | Subject::About(_) => {
            UndoWay::AskPerson(Doubt::NoProgram)
        }
    })
}
