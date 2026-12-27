//! Undoing a decision. An undoing is a new record that names the old one.

use messages::TicketRef;
use queue::Order;

use crate::record::{founded, in_step};
use crate::{Action, By, Did, Now, Record, Refusal, Subject, same_order};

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
    AskPerson(&'static str),
}

/// Whether `who` may undo `r`: a person any decision, a manager only its own.
/// A decision a person agreed to is that person's. Each is undone once: what
/// somebody did since is not the decision's any more.
pub fn may_undo(who: &By, r: &Record, later: &[Record]) -> Result<(), Refusal> {
    if !matches!(r.did, Did::Action(_)) || !founded(r) {
        return Err(Refusal::NothingToUndo);
    }
    let own = matches!(who, By::Manager(_)) && *who == r.by;
    if !own && !who.is_person() {
        return Err(Refusal::NotItsOwn);
    }
    if later.iter().any(|l| l.did == Did::Undo(r.no)) {
        return Err(Refusal::UndoneBefore);
    }
    Ok(())
}

/// How `who` undoes `r`, with the records after it and what is there now. The
/// caller asks before it writes the undoing, and keeps the way with it: once
/// the undoing is among `later`, there is nothing more to undo.
pub fn undo(who: &By, r: &Record, later: &[Record], now: &Now) -> Result<UndoWay, Refusal> {
    may_undo(who, r, later)?;
    Ok(match &r.on {
        Subject::Order { before, after, .. } => match now {
            Now::Order(order, view) if same_order(after, order, view) => {
                UndoWay::SetOrder(in_step(before, view))
            }
            Now::Order(..) => UndoWay::AskPerson("the order was moved since"),
            _ => UndoWay::AskPerson("the order could not be read"),
        },
        // A ticket is told whatever its text says by now, and a declined one
        // is closed.
        Subject::Ticket { ticket, .. } if r.did == Did::Action(Action::DeclineRequest) => {
            UndoWay::Reopen(ticket.clone())
        }
        Subject::Ticket { ticket, .. } => UndoWay::Note(ticket.clone()),
        Subject::Between { .. } => {
            UndoWay::AskPerson("the record holds no plan from before this one")
        }
        Subject::Change { .. } | Subject::Mode { .. } | Subject::About(_) => {
            UndoWay::AskPerson("no program undoes this")
        }
    })
}
