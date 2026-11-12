//! The issues that wait for a person's approval, in the order the queue would
//! start them once approved (issue #407). The millwright asks the owner about
//! the first few of these in one message a pass, so the order has to be the
//! queue's own and not the order the issues were read in.

use std::collections::BTreeSet;

use crate::pick::{Order, Pin, State, View};

/// Every issue in `NeedsApproval`, once each, in start order: the pins of
/// priority first (an epic pin gives its parts in chain order), then the
/// epics in their order, then the loose issues in theirs, both in release
/// order ([`View::by_release`]). That is the order
/// `pick` walks. `pick` keeps one lane for a loose issue when there are
/// lanes to spare; that turns on what runs at the time of the start, not on
/// the approval, so it is left out here.
pub fn awaiting(order: &Order, view: &View) -> Vec<u64> {
    let order = &view.by_release(order);
    let needs = |n: &u64| view.state(*n) == Some(&State::NeedsApproval);
    let parts = |e: u64| {
        view.epics
            .get(&e)
            .into_iter()
            .flat_map(|epic| &epic.parts)
            .map(|p| p.issue)
    };
    let mut found = Vec::new();
    for pin in &order.priority {
        match *pin {
            Pin::Issue(n) => found.push(n),
            Pin::Epic(e) => found.extend(parts(e)),
        }
    }
    for &e in &order.epics {
        found.extend(parts(e));
    }
    found.extend(order.loose.iter().copied());
    let mut seen = BTreeSet::new();
    found
        .into_iter()
        .filter(|n| needs(n) && seen.insert(*n))
        .collect()
}
