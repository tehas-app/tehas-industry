//! The issues that wait for a person's approval, in the order the queue would
//! start them once approved (issue #407). The millwright asks the owner about
//! the first few of these in one message a pass, so the order has to be the
//! queue's own and not the order the issues were read in.

use std::collections::BTreeSet;

use crate::pick::{Line, Order, State, View, line};

/// Every issue in `NeedsApproval`, once each, in start order: the line that
/// [`crate::rank`] goes through. The pins of priority come first (an epic pin
/// gives its parts in chain order), then the epics and the loose issues in
/// release order, each where the first of those that wait on it stands
/// ([`crate::places`]).
///
/// Three things turn on the time of the start and not on the approval, so
/// they are left out here. With lanes to spare one is kept for a loose issue,
/// which can then start before others listed ahead of it. An issue whose
/// paths meet running work, or work ranked ahead, is held. And one that the
/// dispatcher keeps refusing is passed over.
pub fn awaiting(order: &Order, view: &View) -> Vec<u64> {
    let Line { pinned, rest } = line(order, view, |_, state| *state == State::NeedsApproval);
    let mut seen = BTreeSet::new();
    pinned
        .into_iter()
        .chain(rest)
        .filter(|n| seen.insert(*n))
        .collect()
}
