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

mod action;
mod charter;
mod names;
mod sum;

pub use action::{Action, Mode, NoAction, PersonOnly, action, belongs};
pub use charter::{Charter, Problem, RawManagers, RawSeat, Seat, Wrong, charter, in_force};
pub use names::{About, Manager, MatterNo, QuestionNo, RecordNo};
