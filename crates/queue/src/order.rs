use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{Order, Pin, State, View};

/// A change to the order, from a drag in the page or a request in the chat.
/// Both go through `apply`, so they cannot disagree. `at` counts from 0;
/// past the end means last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Move {
    Pin { pin: Pin, at: usize },
    Unpin { pin: Pin },
    Epic { epic: u64, at: usize },
    Loose { issue: u64, at: usize },
}

impl View {
    /// The epic this issue is a part of, if any.
    fn epic_of(&self, issue: u64) -> Option<u64> {
        self.epics
            .values()
            .find(|e| e.parts.iter().any(|p| p.issue == issue))
            .map(|e| e.epic)
    }

    fn has_pin(&self, pin: &Pin) -> bool {
        match *pin {
            Pin::Issue(n) => self.state(n).is_some(),
            Pin::Epic(e) => self.epics.contains_key(&e),
        }
    }

    /// Why `issue` cannot be taken as an epic, or `None` when it is one.
    fn not_an_epic(&self, issue: u64) -> Option<String> {
        if self.epics.contains_key(&issue) {
            None
        } else if self.state(issue).is_some() {
            Some(format!("#{issue} is not an epic."))
        } else {
            Some(not_open(issue))
        }
    }
}

fn not_open(issue: u64) -> String {
    format!("#{issue} is not open, or the factory does not have it.")
}

/// `list` with `id` taken out and put back at `at`, or last when `at` is
/// past the end.
fn place<T: PartialEq + Clone>(list: &[T], id: T, at: usize) -> Vec<T> {
    let mut out: Vec<T> = list.iter().filter(|x| **x != id).cloned().collect();
    out.insert(at.min(out.len()), id);
    out
}

/// The order after `m`, or why `m` cannot be made, in a sentence for the
/// chat. Pure: the caller stores the result.
pub fn apply(order: &Order, view: &View, m: &Move) -> Result<Order, String> {
    let mut out = order.clone();
    match m {
        Move::Pin { pin, at } => {
            if let Pin::Epic(e) = *pin
                && let Some(why) = view.not_an_epic(e)
            {
                return Err(why);
            }
            if !view.has_pin(pin) {
                let (Pin::Issue(n) | Pin::Epic(n)) = *pin;
                return Err(not_open(n));
            }
            out.priority = place(&order.priority, pin.clone(), *at);
        }
        // Not pinned is not an error: a drag and a chat change may race, and
        // the last one wins.
        Move::Unpin { pin } => out.priority.retain(|p| p != pin),
        Move::Epic { epic, at } => {
            if let Some(why) = view.not_an_epic(*epic) {
                return Err(why);
            }
            out.epics = place(&order.epics, *epic, *at);
        }
        Move::Loose { issue, at } => {
            if view.epics.contains_key(issue) {
                return Err(format!("#{issue} is an epic: move it among the epics."));
            }
            if let Some(e) = view.epic_of(*issue) {
                return Err(format!(
                    "#{issue} is a part of epic #{e}, which keeps its chain order."
                ));
            }
            if !view.loose.contains_key(issue) {
                return Err(not_open(*issue));
            }
            out.loose = place(&order.loose, *issue, *at);
        }
    }
    Ok(out)
}

/// `kept` without ids `has` refuses or repeats, then every id of `all` not
/// yet in it, in the order `all` gives (ascending, from a `BTreeMap`).
fn merge(kept: &[u64], all: impl Iterator<Item = u64>, has: impl Fn(u64) -> bool) -> Vec<u64> {
    let mut seen = BTreeSet::new();
    let mut out: Vec<u64> = kept
        .iter()
        .copied()
        .filter(|&n| has(n) && seen.insert(n))
        .collect();
    out.extend(all.filter(|n| seen.insert(*n)));
    out
}

/// The order in step with what GitHub has now: ids the view no longer has
/// leave, new epics and loose issues join the bottom of their column in
/// ascending number.
pub fn reconcile(order: &Order, view: &View) -> Order {
    let mut priority: Vec<Pin> = Vec::new();
    for p in &order.priority {
        if view.has_pin(p) && !priority.contains(p) {
            priority.push(p.clone());
        }
    }
    Order {
        priority,
        epics: merge(&order.epics, view.epics.keys().copied(), |n| {
            view.epics.contains_key(&n)
        }),
        loose: merge(&order.loose, view.loose.keys().copied(), |n| {
            view.loose.contains_key(&n)
        }),
    }
}

/// Priority with what it no longer holds back taken off: an issue once it
/// runs or is gone, an epic once none of its parts is still to start
/// (CanStart, Waits or NeedsApproval).
pub fn settle(order: &Order, view: &View) -> Order {
    let keep = |p: &Pin| match *p {
        Pin::Issue(n) => view.state(n).is_some_and(|s| *s != State::Running),
        Pin::Epic(e) => view.epics.get(&e).is_some_and(|epic| {
            epic.parts.iter().any(|part| {
                matches!(
                    part.state,
                    State::CanStart | State::Waits(_) | State::NeedsApproval
                )
            })
        }),
    };
    Order {
        priority: order.priority.iter().filter(|p| keep(p)).cloned().collect(),
        epics: order.epics.clone(),
        loose: order.loose.clone(),
    }
}

fn name(pin: &Pin) -> String {
    match *pin {
        Pin::Issue(n) => format!("#{n}"),
        Pin::Epic(e) => format!("epic #{e}"),
    }
}

/// The note the chat shows for `m`. Places count from 1. A place past the
/// end of a column is named as the last place the view has.
pub fn describe(m: &Move, view: &View) -> String {
    match m {
        Move::Pin { pin, at: 0 } => {
            let next = match pin {
                Pin::Issue(_) => "it goes next",
                Pin::Epic(_) => "its parts go next",
            };
            format!("Moved {} to Priority: {next}", name(pin))
        }
        Move::Pin { pin, at } => format!("Moved {} to place {} in Priority", name(pin), at + 1),
        Move::Unpin { pin } => format!("Took {} out of Priority", name(pin)),
        Move::Epic { epic, at } => {
            let last = view.epics.len().max(1);
            format!(
                "Moved epic #{epic} to place {} in Epics",
                (at + 1).min(last)
            )
        }
        Move::Loose { issue, at } => {
            let last = view.loose.len().max(1);
            format!(
                "Moved #{issue} to place {} in Bugs and chores",
                (at + 1).min(last)
            )
        }
    }
}
