use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::milestone::Version;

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
    /// tehas holds it (`tehas:blocked`, or a "blocked by" link) on no
    /// blocker industry can name, for this reason. For the fields it stands
    /// as a wait does.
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
    /// A "blocked by" link holds it on an issue in another repository, or
    /// its links did not all read.
    Linked,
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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub epics: BTreeMap<u64, Epic>,
    pub loose: BTreeMap<u64, Item>,
    /// The version of the open industry milestone each issue is in, epics
    /// included. An issue in none is not here.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub releases: BTreeMap<u64, Version>,
    /// The issues a cycle works on now, by their labels: the issue carries
    /// `tehas:running`, or its pull request `tehas:refreshing`. The overlap
    /// hold counts them as running whatever their state, because an issue in
    /// review reads as Reserved while a refresh of its pull request changes
    /// its paths, and the factory's `--only` never holds a refresh.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub working: BTreeSet<u64>,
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

    /// Where an epic stands in release order: its own milestone, else the
    /// earliest of its parts'. None: in no milestone.
    fn epic_release(&self, epic: u64) -> Option<Version> {
        self.releases.get(&epic).copied().or_else(|| {
            self.epics
                .get(&epic)?
                .parts
                .iter()
                .filter_map(|p| self.releases.get(&p.issue).copied())
                .min()
        })
    }

    /// `order` with its epics and loose issues in release order: the
    /// earliest milestone's first, the work in none last. Within one
    /// milestone the order is kept, and the Priority pins are left as they
    /// are (spec `docs/specs/2026-11-12-release-target.md`).
    pub fn by_release(&self, order: &Order) -> Order {
        let rank = |v: Option<Version>| (v.is_none(), v);
        let mut epics = order.epics.clone();
        epics.sort_by_key(|&e| rank(self.epic_release(e)));
        let mut loose = order.loose.clone();
        loose.sort_by_key(|n| rank(self.releases.get(n).copied()));
        Order {
            priority: order.priority.clone(),
            epics,
            loose,
        }
    }

    fn loose_can_start(&self, issue: u64) -> bool {
        self.loose
            .get(&issue)
            .is_some_and(|i| i.state == State::CanStart)
    }
}

/// The first `lanes - running` issues of the ranking, in the order they
/// should start: the Priority pins, then the rest in release order
/// ([`View::by_release`]), with no overlap held. Where a ticket stands in
/// line, and the issues to carry `tehas:next` on a factory without
/// `start-order`. An id in the order but missing from the view is skipped.
pub fn pick(order: &Order, view: &View, lanes: u32, running: u32) -> Vec<u64> {
    rank(order, view, lanes, &BTreeMap::new()).first(lanes, running)
}

/// Why an issue that could start is held: it names a path that running work,
/// or an issue ranked ahead of it, names too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overlap {
    /// The issue it would meet: the lowest running or planned one, else the
    /// first ranked ahead of it.
    pub with: u64,
    /// Whether `with` is running or being planned, not only ranked.
    pub busy: bool,
    /// The paths where the two meet.
    pub shared: Vec<String>,
}

/// What [`rank`] chose.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picked {
    /// Every issue the rule would start, in the order it should start: the
    /// start order the factory gets. What the overlap hold, the epic chain
    /// order and blockers hold back is not in it.
    pub ranked: Vec<u64>,
    /// Each issue the rule would have ranked but holds, and why.
    pub held: BTreeMap<u64, Overlap>,
}

impl Picked {
    /// The first `lanes - running` of the ranking: what starts next when
    /// the factory has that many lanes free.
    pub fn first(&self, lanes: u32, running: u32) -> Vec<u64> {
        let free = lanes.saturating_sub(running) as usize;
        self.ranked.iter().take(free).copied().collect()
    }
}

/// The queue rule's whole ranking, with industry's overlap hold. `lanes` is
/// the factory's size, which decides whether a lane is kept for a loose
/// issue. `paths` are the paths each issue says it changes
/// ([`crate::paths::paths`] of its body). An issue that could start is held,
/// and left out of the ranking, when one of its paths meets a path of an
/// issue that is running or being planned (a refresh of its pull request
/// included, [`View::working`]), or of one ranked ahead of it. So two issues
/// that change the same files are never handed to the factory together. An
/// issue that names no paths is never held: nothing can be compared, as in
/// the factory's own hold.
pub fn rank(order: &Order, view: &View, lanes: u32, paths: &BTreeMap<u64, Vec<String>>) -> Picked {
    let busy: Vec<u64> = view
        .loose
        .values()
        .chain(view.epics.values().flat_map(|e| &e.parts))
        .filter(|i| matches!(i.state, State::Running | State::Planning))
        .map(|i| i.issue)
        .chain(view.working.iter().copied())
        .collect::<BTreeSet<u64>>()
        .into_iter()
        .collect();
    let named = |n: u64| paths.get(&n).map(Vec::as_slice).unwrap_or(&[]);
    let meet = |n: u64, m: u64| crate::paths::shared(named(n), named(m));

    let mut out = Picked::default();
    let mut seen = BTreeSet::new();
    for n in candidates(order, view, lanes) {
        if !seen.insert(n) {
            continue;
        }
        let ahead = busy
            .iter()
            .map(|&m| (m, true))
            .chain(out.ranked.iter().map(|&m| (m, false)));
        let hit = ahead.filter(|&(m, _)| m != n).find_map(|(m, is_busy)| {
            let shared = meet(n, m);
            (!shared.is_empty()).then_some(Overlap {
                with: m,
                busy: is_busy,
                shared,
            })
        });
        match hit {
            Some(o) => {
                out.held.insert(n, o);
            }
            None => out.ranked.push(n),
        }
    }
    out
}

/// Every issue the rule would start, in order, repeats included.
fn candidates(order: &Order, view: &View, lanes: u32) -> Vec<u64> {
    let order = &view.by_release(order);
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
    candidates
}

/// What to add and remove so that exactly `want` carries `tehas:next`.
/// `marked` are the open issues carrying it now, whoever set it: a label a
/// person set on an issue the rule did not pick is removed too. Only for a
/// factory without `start-order`, which gets its order by this label; it
/// goes once the lowest tehas industry manages has that feature.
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
