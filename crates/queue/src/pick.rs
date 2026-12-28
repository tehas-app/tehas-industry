use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::graph::{By, Hard, Holds, TooMany};
use crate::milestone::Version;

/// Where an issue stands, as the factory reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Running,
    /// A planning turn runs on it (`tehas:planning`): work going on, as a
    /// run is.
    Planning,
    /// In a plugin's phase of the ticket flow (`tehas:p-<plugin>-<phase>`),
    /// by its label's name: the factory's to move on, never marked.
    Phase(String),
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
    /// Held for someone: the millwright reserves it (`MW_RESERVED`). Never
    /// marked.
    Held,
    /// A pull request that closes it is open: it is in review. Never
    /// marked.
    InReview,
    /// In review with a cycle stopped: this pull request needs someone. As
    /// InReview, never marked.
    Stuck(u64),
}

/// Why a held issue names no blocker. Each is one path through the reading
/// of its markers, so a person knows where to look. A counted marker that
/// does not read is `State::Unreadable`, not one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unnamed {
    /// No wrapped comment marker from an account the dispatcher counts: one
    /// named in `TEHAS_ALLOWED_LABELERS`, or its millwright
    /// (`TEHAS_MILLWRIGHT_LOGIN`, which is industry's app). A marker from the
    /// factory's own app, when it has one, is not counted.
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
    /// review reads as InReview while a refresh of its pull request changes
    /// its paths, and the factory's `--only` never holds a refresh.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub working: BTreeSet<u64>,
    /// The issues whose pull request a refresh is asked for or runs on, each
    /// with that pull request: its pull request carries `tehas:refreshing`,
    /// or industry asked for its refresh and the factory took the ask
    /// (#824). The overlap hold counts them as running, as it does
    /// [`View::working`], and says it holds for the refresh.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub refreshing: BTreeMap<u64, u64>,
    /// The open issues whose read failed, each with the epic here that
    /// names it as a part. None is an [`Item`], so none is shown or
    /// ranked; [`crate::keep`] holds their places in the stored order.
    /// Never on the wire.
    #[serde(skip)]
    pub unread: BTreeMap<u64, Option<u64>>,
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

    /// Every item of the view: one listed twice is here twice.
    pub(crate) fn items(&self) -> impl Iterator<Item = &Item> {
        self.epics
            .values()
            .flat_map(|e| &e.parts)
            .chain(self.loose.values())
    }

    /// Who waits on whom, from every item: [`View::state`] sees one of an
    /// issue that is listed twice, and the other may be the one that waits.
    /// The view does not say who wrote an edge.
    fn waits(&self) -> Vec<Hard> {
        let on = |i: &Item| match &i.state {
            State::Waits(on) => on.clone(),
            _ => Vec::new(),
        };
        self.items()
            .flat_map(|i| {
                on(i).into_iter().map(|on| Hard {
                    from: i.issue,
                    on,
                    by: By::UnknownLink,
                })
            })
            .collect()
    }

    /// `edges`, and one from each epic that they wait on to each open issue
    /// under it: its parts, and those that name it and did not read. An issue
    /// that waits on an epic waits until all of these close, and the epic is
    /// no item that could say so. An epic that nothing waits on gets none.
    pub fn follow_epics(&self, mut edges: Vec<Hard>) -> Vec<Hard> {
        let mut followed = BTreeSet::new();
        let mut at = 0;
        // The edges that this adds are gone through too: a part can be an
        // epic itself.
        while let Some(epic) = edges.get(at).map(|e| e.on) {
            at += 1;
            if !followed.insert(epic) {
                continue;
            }
            let unread = self.unread.iter().filter(|(_, of)| **of == Some(epic));
            let under = self.parts(epic).map(|i| i.issue);
            edges.extend(under.chain(unread.map(|(&n, _)| n)).map(|on| Hard {
                from: epic,
                on,
                by: By::Part,
            }));
        }
        edges
    }

    fn parts(&self, epic: u64) -> impl Iterator<Item = &Item> {
        self.epics.get(&epic).into_iter().flat_map(|e| &e.parts)
    }

    pub(crate) fn startable_parts(&self, epic: u64) -> impl Iterator<Item = u64> + '_ {
        self.parts(epic)
            .filter(|p| p.state == State::CanStart)
            .map(|p| p.issue)
    }

    /// Where an epic stands in release order: its own milestone, else the
    /// earliest of its parts'. None: in no milestone.
    pub fn epic_release(&self, epic: u64) -> Option<Version> {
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
}

/// The first `lanes - running` issues of the ranking, in the order they
/// should start: the Priority pins, then the rest in release order
/// ([`View::by_release`]), with no overlap held: where a ticket stands in
/// line. An id in the order but missing from the view is skipped.
pub fn pick(order: &Order, view: &View, lanes: u32, running: u32) -> Vec<u64> {
    rank(order, view, lanes, &BTreeMap::new(), &BTreeMap::new()).first(lanes, running)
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
    /// The pull request of `with` a refresh is asked for or runs on, when
    /// that is what holds it ([`View::refreshing`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<u64>,
    /// `with` is an open ticket whose read failed: it may name any path, or
    /// have a cycle or a refresh running on it, so the hold counts it as
    /// meeting every path this issue names (`shared`). Set by the workshop's
    /// sync, never by [`rank`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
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
    /// Each issue that could start but is stalled ([`crate::stall`]), with
    /// the dispatcher's reason: it is left out of the ranking and holds
    /// nothing behind it.
    pub skipped: BTreeMap<u64, String>,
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
/// asked or running included, [`View::working`] and
/// [`View::refreshing`]), or of one ranked ahead of it. So two issues
/// that change the same files are never handed to the factory together. An
/// issue that names no paths is never held: nothing can be compared, as in
/// the factory's own hold.
///
/// An issue in `stalled` (from [`crate::stall::Stalls::stalled`]) counts as
/// one that cannot start: it is left out of the ranking, keeps no lane for a
/// loose issue and holds no path, and [`Picked::skipped`] says why.
///
/// What others wait on is taken at the best place among its own and theirs
/// ([`places`]), after the pins and the lane kept for a loose issue. That
/// changes the order of what can start, never what can.
pub fn rank(
    order: &Order,
    view: &View,
    lanes: u32,
    paths: &BTreeMap<u64, Vec<String>>,
    stalled: &BTreeMap<u64, String>,
) -> Picked {
    let busy: Vec<u64> = view
        .loose
        .values()
        .chain(view.epics.values().flat_map(|e| &e.parts))
        .filter(|i| matches!(i.state, State::Running | State::Planning))
        .map(|i| i.issue)
        .chain(view.working.iter().copied())
        .chain(view.refreshing.keys().copied())
        .collect::<BTreeSet<u64>>()
        .into_iter()
        .collect();
    let named = |n: u64| paths.get(&n).map(Vec::as_slice).unwrap_or(&[]);
    let meet = |n: u64, m: u64| crate::paths::shared(named(n), named(m));

    let mut out = Picked {
        skipped: stalled
            .iter()
            .filter(|(n, _)| view.state(**n) == Some(&State::CanStart))
            .map(|(&n, why)| (n, why.clone()))
            .collect(),
        ..Picked::default()
    };
    let mut seen = BTreeSet::new();
    for n in candidates(order, view, lanes, stalled) {
        if !seen.insert(n) {
            continue;
        }
        let ahead = busy
            .iter()
            .map(|&m| (m, true))
            .chain(out.ranked.iter().map(|&m| (m, false)));
        let hit = ahead.filter(|&(m, _)| m != n).find_map(|(m, is_busy)| {
            let shared = meet(n, m);
            (!shared.is_empty()).then(|| Overlap {
                with: m,
                busy: is_busy,
                shared,
                refresh: is_busy.then(|| view.refreshing.get(&m).copied()).flatten(),
                unread: false,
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

/// The issues of the order that one reading takes, in the order they start,
/// repeats included.
pub(crate) struct Line {
    /// What a person pinned, in the order of the pins.
    pub(crate) pinned: Vec<u64>,
    /// The epics' parts and the loose issues, each at the best place among
    /// its own and those of all that wait on it ([`places`]).
    pub(crate) rest: Vec<u64>,
}

/// The line of the issues that `takes` takes, by number and state. A blocker
/// passes no issue that a person pinned: the pins are not sorted.
pub(crate) fn line(order: &Order, view: &View, takes: impl Fn(u64, &State) -> bool) -> Line {
    let order = &view.by_release(order);
    let taken = |i: &&Item| takes(i.issue, &i.state);
    let parts = |e: u64| view.parts(e).filter(taken).map(|i| i.issue);
    let mut pinned = Vec::new();
    for pin in &order.priority {
        match *pin {
            Pin::Issue(n) => pinned.extend(view.state(n).filter(|s| takes(n, s)).map(|_| n)),
            Pin::Epic(e) => pinned.extend(parts(e)),
        }
    }
    let loose = order.loose.iter().filter_map(|n| view.loose.get(n));
    let mut rest: Vec<u64> = order.epics.iter().flat_map(|&e| parts(e)).collect();
    rest.extend(loose.filter(taken).map(|i| i.issue));
    let places = places(order, view);
    rest.sort_by_key(|n| places.get(n).copied());
    Line { pinned, rest }
}

/// Every issue the rule would start, in order, repeats included. A stalled
/// issue is none of them.
fn candidates(order: &Order, view: &View, lanes: u32, stalled: &BTreeMap<u64, String>) -> Vec<u64> {
    let starts = |n: u64, s: &State| *s == State::CanStart && !stalled.contains_key(&n);
    let Line { pinned, rest } = line(order, view, starts);

    // With more than one lane, one is kept for a loose issue (a bug), unless
    // a pinned epic asks for every lane or a loose issue already runs. It is
    // the first by its own place: no blocker takes that lane.
    let epic_pinned = order.priority.iter().any(|pin| match *pin {
        Pin::Epic(e) => view.parts(e).any(|i| starts(i.issue, &i.state)),
        Pin::Issue(_) => false,
    });
    let loose_running = view.loose.values().any(|i| i.state == State::Running);
    let kept = (lanes > 1 && !epic_pinned && !loose_running)
        .then(|| view.by_release(order).loose)
        .and_then(|loose| {
            loose
                .into_iter()
                .find(|n| view.loose.get(n).is_some_and(|i| starts(*n, &i.state)))
        });

    pinned.into_iter().chain(kept).chain(rest).collect()
}

/// Whether more issues of `view` wait or are waited on than the graph takes:
/// then nobody inherits a place ([`places`]).
pub fn over(view: &View) -> Option<TooMany> {
    TooMany::of(&view.waits()).err()
}

/// Where an open issue stands among all of them, the first with the least:
/// by its best place, then by how many it waits on, then by its own place.
/// So a blocker stands before all that wait on it. On a cycle, where each is
/// a blocker of each, its own place decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Standing {
    /// The best place among its own and those of all that wait on it,
    /// directly or through others.
    pub best: u32,
    /// How many issues it waits on, directly or through others, epics too.
    pub waits_on: u32,
    /// Its place in the order, counted from 0, as if every issue could start.
    pub own: u32,
}

/// Where each open issue stands, whether it can start or not. The order is
/// read as [`rank`] reads it: the Priority pins, then the epics' parts and
/// the loose issues in release order. An issue the order lacks comes after
/// those, the lowest number first. An epic has no place, only its parts have:
/// what waits on the epic waits on each of them ([`View::follow_epics`]).
///
/// When the epics' parts make it more issues than the graph takes
/// ([`crate::MOST`]), epics are not followed. When more wait or are waited on
/// without them, nobody inherits: each stands at its own place.
pub fn places(order: &Order, view: &View) -> BTreeMap<u64, Standing> {
    let order = &view.by_release(order);
    let pinned = order.priority.iter().flat_map(|pin| match *pin {
        Pin::Issue(n) => view.state(n).map(|_| n).into_iter().collect(),
        Pin::Epic(e) => view.parts(e).map(|p| p.issue).collect::<Vec<u64>>(),
    });
    let parts = order.epics.iter().flat_map(|&e| view.parts(e));
    let loose = order.loose.iter().copied();
    let walk = pinned
        .chain(parts.map(|p| p.issue))
        .chain(loose.filter(|n| view.loose.contains_key(n)))
        .chain(view.items().map(|i| i.issue).collect::<BTreeSet<_>>());
    let mut own: BTreeMap<u64, u32> = BTreeMap::new();
    let mut next = 0;
    for n in walk {
        own.entry(n).or_insert_with(|| {
            next += 1;
            next - 1
        });
    }
    let waits = view.waits();
    let holds = Holds::build(&view.follow_epics(waits.clone()))
        .or_else(|_| Holds::build(&waits))
        .ok();
    let best = holds.as_ref().map(|h| h.inherited(&own));
    own.into_iter()
        .map(|(n, own)| {
            let standing = Standing {
                best: best.as_ref().and_then(|b| b.get(&n)).map_or(own, |&b| b),
                waits_on: holds.as_ref().map_or(0, |h| h.count(n)),
                own,
            };
            (n, standing)
        })
        .collect()
}
