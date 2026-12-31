//! The filling of the next release from the backlog (spec
//! `docs/specs/2026-11-12-release-target.md`, "The refill"). Which tickets it takes is
//! chosen once and kept in the store before the first of them moves, so a pass that is
//! cut off leaves a filling that the next one ends, and no ticket is chosen twice.
//!
//! What a person took out of a release stays where it is. Whether one did is read from
//! the ticket's history on the code host right before each move ([`Reach::out_of_backlog`]),
//! so it holds after a restart, and at every release to come.
//!
//! [`Reach::out_of_backlog`]: super::reach::Reach::out_of_backlog

use std::collections::BTreeSet;

use queue::milestone::Version;
use queue::release::{self, Board};
use queue::{Pin, View, WRITES_PER_PASS};
use serde::{Deserialize, Serialize};
use tehas_ports::TicketEvent;

use super::reach::{Heap, Turn};
use super::{Milestone, Pass, Refilled, Releases};

/// The passes that may fail on one ticket before the filling gives it up.
const TRIES: u32 = 3;

/// The most tickets whose history one pass reads to choose. A choice that comes to more
/// of them that stay is made by a later pass, which knows those already.
const LOOKS: usize = 20;

/// A filling, from its choice until the next one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filling {
    /// The next release: its milestone's number, its version and its title.
    pub into: u64,
    pub version: Version,
    pub release: String,
    /// The version of the backlog that the tickets come from.
    pub from: Version,
    /// What is still to be placed, in order, an epic's own issue before its parts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<Waiting>,
    /// The tickets that are in the release.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placed: Vec<Placed>,
    /// Those it would have taken and left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<Left>,
    /// The code host took a move of it: what it refuses after that is about the ticket.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worked: bool,
    /// Why no ticket at all can be moved for now. Each pass tries again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck: Option<Why>,
}

/// An issue whose turn has not come, or came to nothing yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    pub issue: u64,
    /// The epic it is a part of, or is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epic: Option<u64>,
    /// The passes in which the code host would not place it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub refused: u32,
}

/// A ticket that a filling put in the release.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    pub issue: u64,
    /// The epic it is a part of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epic: Option<u64>,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde gives a reference")]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A ticket that a filling did not place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Left {
    pub issue: u64,
    pub why: Why,
}

/// One event of a ticket's history, as the code host names it: by its id, or where it gave
/// none by its account and its own time. Our clock is not asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub at: i64,
    pub by: String,
}

impl Event {
    pub(super) fn of(e: &TicketEvent) -> Option<Event> {
        Some(Event {
            id: e.event_id.as_ref().map(|i| i.as_str().to_owned()),
            at: e.at?.secs(),
            by: e.by.as_ref()?.login.as_str().to_owned(),
        })
    }

    /// Whether `e` is this event. One id that differs, or is there in one read alone, is
    /// another event.
    pub(super) fn is(&self, e: &TicketEvent) -> bool {
        Event::of(e).as_ref() == Some(self)
    }
}

/// A ticket that an applied plan of Auto release moved to the backlog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Planned {
    /// The milestone it was planned out of, by number.
    pub out_of: u64,
    pub event: Event,
    /// When this was kept, by our clock: a sync that began before it can have read the
    /// ticket where the plan took it from.
    pub kept_at: i64,
}

/// Why, in our own words: what the code host said is in the log alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// This account took it out of a milestone.
    TakenBack(String),
    /// A plan of Auto release that this account applied moved it out of this release.
    Planned(String),
    /// Somebody did, and the code host does not say who.
    TakenBackByNobody,
    /// It was moved so often that who took it out last is not among what is read.
    LongHistory,
    Gone,
    Closed,
    /// It is in another milestone than the backlog, or in none.
    Moved,
    Refused,
    NotAllowed,
    Changed,
    Unread,
    /// Another release became the next one first.
    Late,
    /// Of an epic: it left the release before all its parts were in.
    EpicOut,
}

impl Why {
    /// Whether the ticket stays for good, and not for this filling alone.
    pub(super) fn stays(&self) -> bool {
        matches!(
            self,
            Why::TakenBack(_) | Why::TakenBackByNobody | Why::LongHistory
        )
    }

    /// The reason as a clause.
    pub fn said(&self) -> String {
        match self {
            Why::TakenBack(login) => format!("{login} took it out of a milestone"),
            Why::Planned(login) => {
                format!("the release plan that {login} applied moved it to the backlog")
            }
            Why::TakenBackByNobody => {
                "it was taken out of a milestone, and the code host does not say by whom".into()
            }
            Why::LongHistory => {
                "it was moved so often that who took it out of a milestone was not found".into()
            }
            Why::Gone => "it is gone".into(),
            Why::Closed => "it is closed".into(),
            Why::Moved => "it is not in the backlog any more".into(),
            Why::Refused => "the code host refused to move it".into(),
            Why::NotAllowed => "industry is not allowed to move it".into(),
            Why::Changed => "it changed while it was moved".into(),
            Why::Unread => "it could not be read whole".into(),
            Why::Late => "another release became the next one before its turn".into(),
            Why::EpicOut => "it is not in the release any more, and its parts stay with it".into(),
        }
    }
}

impl Filling {
    fn leave(&mut self, issue: u64, why: Why) {
        if !self.left.iter().any(|l| l.issue == issue) {
            self.left.push(Left { issue, why });
        }
    }

    /// Takes the issue at `at` off the list as one that stays, and with an epic's own
    /// issue its parts: they go where the epic is.
    fn drop_at(&mut self, at: usize, why: Why) {
        let gone = self.waiting.remove(at);
        self.leave(gone.issue, why);
        if gone.is_epic() {
            self.waiting.retain(|w| w.epic != gone.epic);
        }
    }

    /// The epic was taken out of the release after its turn: its parts that wait stay where
    /// they are, and those that are in go back to it as strays do, so none is told as placed.
    fn epic_out(&mut self, epic: u64) {
        self.waiting.retain(|w| w.epic != Some(epic));
        self.placed.retain(|p| p.epic != Some(epic));
        self.leave(epic, Why::EpicOut);
    }

    /// Every ticket still waiting left out: an epic stands for its parts.
    fn drop_all(&mut self, why: &Why) {
        while !self.waiting.is_empty() {
            self.drop_at(0, why.clone());
        }
    }

    /// What people are told of it: its end, or that it is `stuck`.
    fn note(&self) -> Option<Refilled> {
        let says = !self.placed.is_empty() || !self.left.is_empty() || self.stuck.is_some();
        says.then(|| Refilled {
            release: self.release.clone(),
            tickets: self.placed.iter().map(|p| p.issue).collect(),
            left: self.left.clone(),
            stuck: self.stuck.clone(),
        })
    }
}

impl Waiting {
    fn is_epic(&self) -> bool {
        self.epic == Some(self.issue)
    }
}

impl Pass<'_> {
    /// Chooses the filling of `into` from `board`, as many as `size` by the rules of
    /// [`release::refill`], and keeps it with the release `handled`: one choice a release.
    /// What a person took back has no place in it, so the next in line does. False where
    /// a later pass has to choose.
    pub(super) async fn choose(
        &self,
        board: &Board,
        slots: &release::Slots,
        into: &Milestone,
        size: usize,
        skip: &BTreeSet<u64>,
        handled: &str,
    ) -> Result<bool, String> {
        let factory = self.setup.factory.as_str();
        let Releases {
            mut stays, planned, ..
        } = self.store.releases(factory)?;
        let known = stays.len();
        let mut f = Filling {
            into: into.number,
            version: slots.next,
            release: into.title.clone(),
            from: slots.backlog,
            waiting: Vec::new(),
            placed: Vec::new(),
            left: Vec::new(),
            worked: false,
            stuck: None,
        };
        let mut skip = skip.clone();
        let mut fine = BTreeSet::new();
        let mut looks = 0;
        let keep_stays = |stays| {
            self.store.update_releases(factory, |r| {
                r.stays = stays;
                Ok(())
            })
        };
        while let Some(plan) = release::refill(board, 0, size, &skip) {
            let units = plan
                .moves
                .iter()
                .filter_map(|m| plan.board.get(m.to).iter().find(|u| u.pin == m.pin));
            let taken: Vec<Waiting> = units
                .flat_map(|u| {
                    let epic = match u.pin {
                        Pin::Epic(e) => Some(e),
                        Pin::Issue(_) => None,
                    };
                    u.issues().into_iter().map(move |issue| Waiting {
                        issue,
                        epic,
                        refused: 0,
                    })
                })
                .collect();
            let before = skip.len();
            for issue in taken.iter().map(|w| w.issue) {
                if fine.contains(&issue) {
                    continue;
                }
                let why = if let Some(why) = stays.get(&issue) {
                    Some(why.clone())
                } else if looks == LOOKS {
                    if stays.len() > known {
                        keep_stays(stays)?;
                        return Ok(false);
                    }
                    // The rest is read right before its move all the same.
                    None
                } else {
                    looks += 1;
                    let planned = planned.get(&issue).cloned();
                    match self.gh.taken_back(issue, into.number, planned).await {
                        Ok(why) => why,
                        Err(e) => match e.heap() {
                            Heap::Site => {
                                keep_stays(stays)?;
                                return Err(e.said);
                            }
                            Heap::App(_) => {
                                self.log(&e.said);
                                keep_stays(stays)?;
                                return Ok(false);
                            }
                            Heap::Ticket(why) => {
                                self.log(&e.said);
                                Some(why)
                            }
                        },
                    }
                };
                let Some(why) = why else {
                    fine.insert(issue);
                    continue;
                };
                if why.stays() {
                    stays.insert(issue, why.clone());
                }
                f.leave(issue, why);
                skip.insert(issue);
            }
            // Without those another unit may have the place.
            if skip.len() == before {
                f.waiting = taken;
                break;
            }
        }
        // In one step, before the first ticket moves.
        let note = f.note().filter(|_| f.waiting.is_empty());
        self.store.update_releases(factory, |r| {
            r.refilled = Some(handled.to_owned());
            r.stays = stays;
            r.unsaid.extend(note);
            r.filling = Some(f);
            Ok(())
        })?;
        Ok(true)
    }

    /// Goes on with the filling that is kept, if one is not at its end. Whether it moved
    /// a ticket. `skip` is what industry places nowhere now. An outage of the code host
    /// ends the pass; what it refuses of one ticket holds up no other. The store has what
    /// is left to do after each ticket, so nothing is lost where the program ends.
    pub(super) async fn go_on(&self, skip: Option<&BTreeSet<u64>>) -> Result<bool, String> {
        let factory = self.setup.factory.as_str();
        let Releases {
            filling, planned, ..
        } = self.store.releases(factory)?;
        let Some(mut f) = filling.filter(|f| !f.waiting.is_empty()) else {
            return Ok(false);
        };
        let open = |v| self.milestone(v).map(|m| m.number);
        // Let out, it is the current one, and the backlog has another version.
        let out = f.version.milestone() <= self.latest.milestone();
        if out || open(f.version) != Some(f.into) || open(f.from).is_none() {
            f.stuck = None;
            f.drop_all(&Why::Late);
            self.keep(&f, None)?;
            return Ok(false);
        }
        let (mut moved, mut tried, mut at) = (0, 0, 0);
        let mut of_app: Vec<(u64, Why)> = Vec::new();
        // Each turn takes one off the line or goes one on, so there are no more turns than
        // the line is long. A mistake in that is then a word in the log and no hang.
        for _ in 0..f.waiting.len() {
            if moved == WRITES_PER_PASS {
                break;
            }
            let Some(w) = f.waiting.get(at).cloned() else {
                break;
            };
            let epic_waits = !w.is_epic() && f.waiting.iter().any(|o| Some(o.issue) == w.epic);
            if epic_waits {
                at += 1;
                continue;
            }
            if skip.is_some_and(|s| s.contains(&w.issue)) {
                f.drop_at(at, Why::Moved);
                self.keep(&f, None)?;
                continue;
            }
            tried += 1;
            let mut stays = None;
            let planned = planned.get(&w.issue).cloned();
            // An epic goes before its parts, so that of a part is in the release by now.
            let with = w.epic.filter(|_| !w.is_epic());
            let turn = (self.gh).out_of_backlog(f.from, w.issue, f.into, planned, with);
            match turn.await {
                Ok(Turn::In { now }) => {
                    moved += usize::from(now);
                    f.worked = true;
                    f.stuck = None;
                    f.waiting.remove(at);
                    if !w.is_epic() {
                        f.placed.push(Placed {
                            issue: w.issue,
                            epic: w.epic,
                        });
                    }
                }
                Ok(Turn::Stays(Why::EpicOut)) => {
                    if let Some(epic) = with {
                        // Those of this epic that stand before it go too.
                        let others = |w: &&Waiting| w.epic != Some(epic);
                        at = f.waiting[..at].iter().filter(others).count();
                        f.epic_out(epic);
                    }
                }
                Ok(Turn::Stays(why)) => {
                    stays = why.stays().then(|| (w.issue, why.clone()));
                    f.drop_at(at, why);
                }
                Err(e) => {
                    let heap = e.heap();
                    if heap == Heap::Site {
                        return Err(e.said);
                    }
                    self.log(&e.said);
                    match heap {
                        Heap::Ticket(why) => at = f.count(at, why),
                        Heap::App(why) => {
                            of_app.push((w.issue, why));
                            at += 1;
                        }
                        Heap::Site => {}
                    }
                }
            }
            self.keep(&f, stays)?;
        }
        if moved < WRITES_PER_PASS && at < f.waiting.len() {
            self.log("the filling of the next release did not come to the end of its line");
        }
        // Not allowed to move any of them is industry's fault and no ticket's.
        if !f.worked && of_app.len() == tried {
            let now = of_app.into_iter().next().map(|(_, why)| why);
            if now.is_some() && f.stuck != now {
                f.stuck = now;
                let note = f.note();
                self.store.update_releases(factory, |r| {
                    r.unsaid.extend(note);
                    r.filling = Some(f);
                    Ok(())
                })?;
            }
            return Ok(moved > 0);
        }
        for (issue, why) in of_app {
            if let Some(at) = f.waiting.iter().position(|w| w.issue == issue) {
                f.count(at, why);
            }
        }
        self.keep(&f, None)?;
        Ok(moved > 0)
    }

    /// Keeps the filling as it is now, with what is told of it at its end, and a ticket
    /// that stays for good.
    fn keep(&self, f: &Filling, stays: Option<(u64, Why)>) -> Result<(), String> {
        self.store.update_releases(&self.setup.factory, |r| {
            let ended = |f: &Filling| f.waiting.is_empty();
            if ended(f) && !r.filling.as_ref().is_some_and(ended) {
                r.unsaid.extend(f.note());
            }
            r.stays.extend(stays);
            r.filling = Some(f.clone());
            Ok(())
        })
    }

    pub(super) fn log(&self, why: &str) {
        eprintln!("industry-workshop: {}: {why}", self.setup.factory);
    }
}

impl Filling {
    /// One more pass that failed on the issue at `at`: given up after the last. Where the
    /// next in line is.
    fn count(&mut self, at: usize, why: Why) -> usize {
        self.waiting[at].refused += 1;
        if self.waiting[at].refused < TRIES {
            return at + 1;
        }
        self.drop_at(at, why);
        at
    }
}

impl Releases {
    /// Forgets why a ticket is in the backlog once it is not there any more, by the `view`
    /// of a sync that began at `read_from`.
    pub(super) fn forget_moved(&mut self, view: &View, read_from: i64, backlog: Version) {
        let there = |n: &u64| {
            let part = |e: &queue::Epic| e.parts.iter().any(|p| p.issue == *n);
            let open = view.loose.contains_key(n)
                || view.epics.iter().any(|(e, epic)| e == n || part(epic));
            let at = view.releases.get(n);
            open && at.is_none_or(|v| v.milestone() == backlog.milestone())
        };
        self.stays.retain(|n, _| there(n));
        self.planned
            .retain(|n, p| read_from <= p.kept_at || there(n));
    }
}
