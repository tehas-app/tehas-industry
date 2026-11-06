use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Where an issue stands, as the factory reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Running,
    /// A planning turn runs on it (`tehas:planning`): work going on, as a
    /// run is.
    Planning,
    CanStart,
    /// Waits for these issues to close first.
    Waits(Vec<u64>),
    /// tehas holds it (`tehas:blocked`) on no blocker industry can name,
    /// for this reason. For the fields it stands as a wait does.
    Unnamed(Unnamed),
    /// Held by a blocked marker that does not read: tehas holds it, and
    /// nobody can see on what. For the fields it stands as a wait does.
    Unreadable,
    NeedsApproval,
    /// Held by someone (`MW_RESERVED`, or in review): never marked.
    Reserved,
    /// In review with a cycle stopped: this pull request needs someone. As
    /// Reserved, never marked.
    Stuck(u64),
}

/// Why a held issue names no blocker. Each is one path through the reading
/// of its markers, so a person knows where to look. A counted marker that
/// does not read is `State::Unreadable`, not one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unnamed {
    /// No wrapped comment marker from an account the dispatcher counts.
    NoMarker,
    /// The newest counted marker was edited by an account other than its
    /// author.
    Edited,
    /// The only marker is in the issue body, which tehas does not read.
    InBody,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub issue: u64,
    pub title: String,
    pub state: State,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Epic {
    pub epic: u64,
    pub title: String,
    /// In chain order.
    pub parts: Vec<Item>,
}

/// What the administrator dragged into Priority. In JSON, `{"issue":9}` or
/// `{"epic":1}`, as the page sends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pin {
    Issue(u64),
    Epic(u64),
}

/// The administrator's order of the queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub priority: Vec<Pin>,
    pub epics: Vec<u64>,
    pub loose: Vec<u64>,
}

/// The factory's open work, by issue number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub epics: BTreeMap<u64, Epic>,
    pub loose: BTreeMap<u64, Item>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub add: Vec<u64>,
    pub remove: Vec<u64>,
}

impl View {
    pub fn state(&self, issue: u64) -> Option<&State> {
        if let Some(item) = self.loose.get(&issue) {
            return Some(&item.state);
        }
        self.epics
            .values()
            .flat_map(|e| &e.parts)
            .find(|p| p.issue == issue)
            .map(|p| &p.state)
    }

    pub(crate) fn startable_parts(&self, epic: u64) -> impl Iterator<Item = u64> + '_ {
        self.epics
            .get(&epic)
            .into_iter()
            .flat_map(|e| &e.parts)
            .filter(|p| p.state == State::CanStart)
            .map(|p| p.issue)
    }

    fn loose_can_start(&self, issue: u64) -> bool {
        self.loose
            .get(&issue)
            .is_some_and(|i| i.state == State::CanStart)
    }
}

/// The issues to carry `tehas:next`, at most `lanes - running`, in the order
/// they should start. An id in the order but missing from the view is
/// skipped.
pub fn pick(order: &Order, view: &View, lanes: u32, running: u32) -> Vec<u64> {
    let mut candidates = Vec::new();
    let mut epic_pinned = false;

    for pin in &order.priority {
        match *pin {
            Pin::Issue(n) => {
                if view.state(n) == Some(&State::CanStart) {
                    candidates.push(n);
                }
            }
            Pin::Epic(e) => {
                let before = candidates.len();
                candidates.extend(view.startable_parts(e));
                epic_pinned |= candidates.len() > before;
            }
        }
    }

    // With more than one lane, one is kept for a loose issue (a bug), unless
    // a pinned epic asks for every lane or a loose issue already runs.
    let loose_running = view.loose.values().any(|i| i.state == State::Running);
    if lanes > 1
        && !epic_pinned
        && !loose_running
        && let Some(&n) = order.loose.iter().find(|&&n| view.loose_can_start(n))
    {
        candidates.push(n);
    }

    for &e in &order.epics {
        candidates.extend(view.startable_parts(e));
    }
    candidates.extend(
        order
            .loose
            .iter()
            .copied()
            .filter(|&n| view.loose_can_start(n)),
    );

    let free = lanes.saturating_sub(running) as usize;
    let mut seen = BTreeSet::new();
    candidates
        .into_iter()
        .filter(|n| seen.insert(*n))
        .take(free)
        .collect()
}

/// What to add and remove so that exactly `want` carries `tehas:next`.
/// `marked` are the open issues carrying it now, whoever set it: a label a
/// person set on an issue the rule did not pick is removed too.
pub fn labels(want: &[u64], marked: &BTreeSet<u64>) -> Changes {
    let wanted: BTreeSet<u64> = want.iter().copied().collect();
    let mut seen = BTreeSet::new();
    Changes {
        add: want
            .iter()
            .copied()
            .filter(|n| !marked.contains(n) && seen.insert(*n))
            .collect(),
        remove: marked.difference(&wanted).copied().collect(),
    }
}
