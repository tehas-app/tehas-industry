//! Which state of a work order may follow which. Plain values, no store.

use crate::words::words;

words!(
    /// The state of a work order.
    State,
    "work order state",
    /// To be done, or being done.
    Open = "open",
    /// Done.
    Closed = "closed",
    /// Another work order took it over. It never changes again.
    Merged = "merged",
    /// Its parts took it over. It never changes again.
    Split = "split",
    /// Given up.
    Abandoned = "abandoned",
);

words!(
    /// What a work order is to its parent.
    Relation,
    "relation to a parent",
    /// A part of a larger work order.
    PartOf = "part-of",
    /// Made when the parent was split.
    SplitFrom = "split-from",
);

/// What setting a state does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnSet {
    /// The state changes.
    Changes,
    /// It is the state already.
    Stays,
    /// It may not be set from here.
    Refused,
}

impl State {
    /// What setting `to` does. `merged` and `split` are never set: only a
    /// merge and a split make them, and nothing leads out of them.
    pub fn on_set(self, to: State) -> OnSet {
        use State::{Abandoned, Closed, Merged, Open, Split};
        match (self, to) {
            (Merged | Split, _) | (_, Merged | Split) => OnSet::Refused,
            (Open, Open) | (Closed, Closed) | (Abandoned, Abandoned) => OnSet::Stays,
            (Open, Closed | Abandoned) | (Closed | Abandoned, Open) => OnSet::Changes,
            (Closed, Abandoned) | (Abandoned, Closed) => OnSet::Refused,
        }
    }

    /// Whether another work order may take this one over in a merge.
    pub fn may_be_merged(self) -> bool {
        matches!(self, State::Open | State::Closed | State::Abandoned)
    }

    /// Whether this one may take others over in a merge.
    pub fn may_survive(self) -> bool {
        self == State::Open
    }

    /// Whether this one may be split.
    pub fn may_be_split(self) -> bool {
        self == State::Open
    }
}
