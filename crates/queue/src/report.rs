//! Why a factory's queue stands still (#1410): the issues that only a person
//! can free.
//!
//! Pure (AGENTS.md rule 4).

use std::collections::{BTreeMap, BTreeSet};

use crate::pick::{State, Unnamed, View};
use crate::plan::Why;

/// The issues of `view` that something else than an edge holds, each with
/// why: what [`crate::plan`] has to be told. `questions` are the issues that
/// carry the question label; one that is not in `view` is left out.
///
/// An issue that waits on named issues is not here, as its edges say it. A
/// part of two epics is read in both: it is held when either says so.
pub fn held_without_edge(view: &View, questions: &BTreeSet<u64>) -> BTreeMap<u64, Why> {
    let mut held = BTreeMap::new();
    let mut waits = BTreeSet::new();
    let parts = view.epics.values().flat_map(|e| &e.parts);
    for item in view.loose.values().chain(parts) {
        let why = match &item.state {
            State::Held => Why::Person,
            State::Stuck(_) => Why::Stopped,
            State::NeedsApproval if questions.contains(&item.issue) => Why::Question,
            State::NeedsApproval => Why::Approval,
            State::Unnamed(Unnamed::Linked) => Why::Elsewhere,
            State::Unnamed(Unnamed::NoMarker | Unnamed::Edited | Unnamed::InBody)
            | State::Unreadable => Why::Unreadable,
            // It names no issue, so no edge says that it waits.
            State::Waits(on) if on.is_empty() => Why::Unreadable,
            State::Waits(_) => {
                waits.insert(item.issue);
                continue;
            }
            State::Running
            | State::Planning
            | State::Phase(_)
            | State::CanStart
            | State::InReview => continue,
        };
        held.entry(item.issue).or_insert(why);
    }
    held.retain(|issue, _| !waits.contains(issue));
    held
}
