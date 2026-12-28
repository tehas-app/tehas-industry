//! The managers' rules: what a project manager and the program manager may
//! decide, what stands of a decision, and what a person is asked.
//!
//! Pure functions (AGENTS.md rule 4). The caller keeps the records, reads
//! the clock and the code host, and carries out what these decide.
//!
//! `names` is who a manager is, and the numbers of what the caller keeps.
//!
//! `action` is what a manager can do, and what always goes to a person.
//!
//! `charter` is what the settings let each manager do.
//!
//! `caller` is the name each manager calls a model under.
//!
//! `record` is a decision, and whether it still counts.
//!
//! `undo` says who may undo a decision, and how.
//!
//! `step_back` lowers what people keep reversing.
//!
//! `matter` is what a manager wants to do, and its states.
//!
//! `pace` is silence, waking, rounds and what a manager may spend.
//!
//! `question` is what a person is asked about it, and who may answer.
//!
//! `shown` is what a page gets of the question that waits.

mod action;
mod caller;
mod charter;
mod matter;
mod names;
mod pace;
mod question;
mod record;
mod refusal;
mod shown;
mod step_back;
mod sum;
mod undo;

pub use action::{Action, Mode, NoAction, PersonOnly, action, belongs, fits};
pub use caller::{caller, of_caller};
pub use charter::{
    Charter, Pool, Problem, RawManagers, RawSeat, Seat, Wrong, charter, check_pools, in_force,
};
pub use matter::{Event, Matter, MatterState, Opening, known, open, step};
pub use names::{About, Manager, MatterNo, QuestionNo, RecordNo, is_person};
pub use pace::{
    Day, Figures, REQUEST_WAIT, ROUNDS, Round, Sign, Spent, figures, may_call, overdue, round,
    sign, wakes,
};
pub use question::{
    Audience, CHOICES, Press, Question, Rights, answers_for, check_question, chosen, disputed,
    may_answer, next,
};
pub use record::{
    By, Did, Grounds, Holds, Now, REASON_MAX, Reason, Record, Subject, holds, same_order,
    ticket_sums,
};
pub use refusal::Refusal;
pub use shown::{
    Also, Asking, Readable, Reads, Shown, ShownQuestion, Unread, factories, may_read, readable,
    readable_record, record_factories, shown,
};
pub use step_back::{REVERSALS, REVERSALS_WITHIN, may_restore, step_back_due, stepped_back};
pub use undo::{Doubt, UndoWay, may_undo, undo};
