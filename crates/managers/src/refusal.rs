//! Why something is refused.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The decision is another's. A manager undoes only its own.
    NotItsOwn,
    /// The record did nothing that can be undone.
    NothingToUndo,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Refusal::NotItsOwn => "a manager undoes only its own decisions",
            Refusal::NothingToUndo => "this record holds nothing to undo",
        })
    }
}

impl std::error::Error for Refusal {}
