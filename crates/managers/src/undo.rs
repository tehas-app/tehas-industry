//! Undoing a decision. An undoing is a new record that names the old one.

use messages::TicketRef;
use queue::Order;

use crate::record::in_step;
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
/// A decision a person agreed to is that person's.
pub fn may_undo(who: &By, r: &Record) -> Result<(), Refusal> {
    if !matches!(r.did, Did::Action(_)) {
        return Err(Refusal::NothingToUndo);
    }
    match who {
        By::Person(_) => Ok(()),
        By::Manager(_) if *who == r.by => Ok(()),
        By::Manager(_) | By::Industry => Err(Refusal::NotItsOwn),
    }
}

/// How `r` is undone, with what is there now.
pub fn undo(r: &Record, now: &Now) -> UndoWay {
    let Did::Action(action) = r.did else {
        return UndoWay::AskPerson("the record did nothing that can be undone");
    };
    match &r.on {
        Subject::Order { before, after, .. } => match now {
            Now::Order(order, view) if same_order(after, order, view) => {
                UndoWay::SetOrder(in_step(before, view))
            }
            Now::Order(..) => UndoWay::AskPerson("the order was moved since"),
            _ => UndoWay::AskPerson("the order could not be read"),
        },
        // A ticket is told whatever its text says by now, and a declined one
        // is closed.
        Subject::Ticket { ticket, .. } if action == Action::DeclineRequest => {
            UndoWay::Reopen(ticket.clone())
        }
        Subject::Ticket { ticket, .. } => UndoWay::Note(ticket.clone()),
        Subject::Between { .. } => {
            UndoWay::AskPerson("the record holds no plan from before this one")
        }
        Subject::Change { .. } | Subject::Mode { .. } | Subject::About(_) => {
            UndoWay::AskPerson("no program undoes this")
        }
    }
}
