//! Releases as Obeya plans them (tehas-obeya `docs/decisions.md`, "Releases
//! and the work order"): current, next and the backlog; every ticket is in
//! one of them; an epic ships as one; current and next hold at most [`CAP`]
//! open tickets.
//!
//! The words are Obeya's. Its live release is the milestone industry calls
//! current (the latest released minor, which takes the patches). Its
//! current is the first open milestone after that, its next the second and
//! its backlog the last ([`slots`]).
//!
//! Pure (AGENTS.md rule 4): the caller reads GitHub and the store, and
//! writes the milestones and the order a [`Plan`] names.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::milestone::{Standing, Version, fnv};
use crate::ticket::Ticket as Now;
use crate::{Order, Pin, State, View, reconcile};

/// The most open tickets current and next each take.
pub const CAP: usize = 10;

/// One of the three releases a person plans with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Slot {
    Current,
    Next,
    Backlog,
}

impl Slot {
    pub const ALL: [Slot; 3] = [Slot::Current, Slot::Next, Slot::Backlog];

    /// Current and next are capped; the backlog takes any number.
    pub fn capped(self) -> bool {
        self != Slot::Backlog
    }

    /// The other of current and next, for the waves.
    fn other(self) -> Slot {
        match self {
            Slot::Current => Slot::Next,
            _ => Slot::Current,
        }
    }
}

/// The milestones behind the slots, by version (the key `View::releases`
/// uses). From [`slots`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slots {
    /// The last release made, when its milestone is open.
    pub live: Option<Version>,
    pub current: Version,
    pub next: Version,
    pub backlog: Version,
}

impl Slots {
    pub fn version(&self, s: Slot) -> Version {
        match s {
            Slot::Current => self.current,
            Slot::Next => self.next,
            Slot::Backlog => self.backlog,
        }
    }

    /// The slot a milestone is. None: live, or one between next and the
    /// backlog.
    pub fn slot_of(&self, v: Version) -> Option<Slot> {
        Slot::ALL
            .into_iter()
            .find(|s| self.version(*s) == v.milestone())
    }
}

/// Where one ticket stands, for the release rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// Not started, or stopped and waiting on a person: it may move.
    Open,
    /// In review, or reserved: Auto release leaves it where it is, and a
    /// person may still move it.
    Review,
    /// Being planned or built, a refresh of its pull request included:
    /// frozen, so nothing moves it or its epic.
    Underway,
    /// Closed as completed.
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub issue: u64,
    pub stage: Stage,
    pub urgent: bool,
}

/// What moves as one: a loose ticket, or an epic with all its tickets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    pub pin: Pin,
    /// A loose ticket: itself. An epic: its parts, finished ones included;
    /// the epic's own issue is not a ticket here.
    pub tickets: Vec<Ticket>,
    /// A Priority pin names it, or one of its tickets: the administrator or
    /// the millwright put it first. It ranks first and takes no room under
    /// the cap (Obeya's A14), so a pin never pushes other work out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

impl Unit {
    /// Tickets that count toward the cap: every one not finished. A unit
    /// with no tickets counts as one, so an empty epic still takes room. A
    /// pinned unit counts as none.
    pub fn weight(&self) -> usize {
        if self.pinned {
            return 0;
        }
        if self.tickets.is_empty() {
            return 1;
        }
        self.tickets
            .iter()
            .filter(|t| t.stage != Stage::Finished)
            .count()
    }

    /// Any ticket under way, in review or finished: Auto release leaves it
    /// where it is, whole.
    pub fn fixed(&self) -> bool {
        self.tickets.iter().any(|t| t.stage != Stage::Open)
    }

    /// Any ticket urgent.
    pub fn urgent(&self) -> bool {
        self.tickets.iter().any(|t| t.urgent)
    }

    /// Every issue a milestone write sets: the epic's own and its parts', or
    /// the ticket.
    pub fn issues(&self) -> Vec<u64> {
        let mut out = Vec::new();
        if let Pin::Epic(e) = self.pin {
            out.push(e);
        }
        for t in &self.tickets {
            if !out.contains(&t.issue) {
                out.push(t.issue);
            }
        }
        out
    }

    /// Whether `pin` names this unit: the unit itself, one of its tickets,
    /// or an epic named by its issue.
    fn holds(&self, pin: &Pin) -> bool {
        match *pin {
            Pin::Epic(_) => self.pin == *pin,
            Pin::Issue(n) => {
                self.pin == *pin
                    || self.pin == Pin::Epic(n)
                    || self.tickets.iter().any(|t| t.issue == n)
            }
        }
    }
}

/// The three releases, each its units in work order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Board {
    pub current: Vec<Unit>,
    pub next: Vec<Unit>,
    pub backlog: Vec<Unit>,
}

impl Board {
    pub fn get(&self, s: Slot) -> &[Unit] {
        match s {
            Slot::Current => &self.current,
            Slot::Next => &self.next,
            Slot::Backlog => &self.backlog,
        }
    }

    pub fn get_mut(&mut self, s: Slot) -> &mut Vec<Unit> {
        match s {
            Slot::Current => &mut self.current,
            Slot::Next => &mut self.next,
            Slot::Backlog => &mut self.backlog,
        }
    }

    /// Open tickets in `s`: the sum of its units' weights.
    pub fn load(&self, s: Slot) -> usize {
        self.get(s).iter().map(Unit::weight).sum()
    }

    /// Where a unit is, by its own pin.
    pub fn slot_of(&self, pin: &Pin) -> Option<Slot> {
        Slot::ALL
            .into_iter()
            .find(|s| self.get(*s).iter().any(|u| u.pin == *pin))
    }

    /// Every ticket, slot by slot in work order.
    pub fn tickets(&self) -> Vec<(Slot, Ticket)> {
        Slot::ALL
            .into_iter()
            .flat_map(|s| {
                self.get(s)
                    .iter()
                    .flat_map(move |u| u.tickets.iter().map(move |t| (s, *t)))
            })
            .collect()
    }

    fn find(&self, pin: &Pin) -> Option<(Slot, usize)> {
        Slot::ALL.into_iter().find_map(|s| {
            self.get(s)
                .iter()
                .position(|u| u.holds(pin))
                .map(|i| (s, i))
        })
    }
}

/// One unit a plan moves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub pin: Pin,
    pub from: Slot,
    pub to: Slot,
    /// How many tickets move with it.
    pub tickets: usize,
    pub urgent: bool,
}

/// A plan: the board after it, and what moved. Nothing is written until the
/// caller applies it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub board: Board,
    pub moves: Vec<Moved>,
    /// The board it was made from, as [`basis`] gives it: an apply of a
    /// plan made on another board is refused.
    pub basis: String,
}

impl Plan {
    /// Tickets whose release changes, and how many of them are urgent: what
    /// a person reads before applying it.
    pub fn counts(&self) -> (usize, usize) {
        let mut moved = 0;
        let mut urgent = 0;
        for m in &self.moves {
            let unit = self.board.get(m.to).iter().find(|u| u.pin == m.pin);
            for t in unit.into_iter().flat_map(|u| &u.tickets) {
                moved += 1;
                urgent += usize::from(t.urgent);
            }
        }
        (moved, urgent)
    }
}

/// The plan that turns `before` into `after`: each unit whose slot changed,
/// in `after`'s order.
fn plan(before: &Board, after: Board) -> Plan {
    let mut moves = Vec::new();
    for to in Slot::ALL {
        for u in after.get(to) {
            if let Some(from) = before.slot_of(&u.pin)
                && from != to
            {
                moves.push(Moved {
                    pin: u.pin.clone(),
                    from,
                    to,
                    tickets: u.tickets.len(),
                    urgent: u.urgent(),
                });
            }
        }
    }
    Plan {
        basis: basis(before),
        board: after,
        moves,
    }
}

/// Auto release: units with any ticket under way, in review or finished
/// stay where they are, whole, at the front of their release; the rest move as units.
/// Urgent units go first, in board order, each to the earliest of current
/// and next with room, else to the front of the backlog's movable part. The
/// rest follow in board order, dealt in waves: each tries the release after
/// the one that took the last unit (current first), then the other. A
/// capped release has room for a unit when its load plus the unit's weight
/// is at most `cap`, or when its load is 0, so an epic bigger than the room
/// goes only where nothing else is. What fits nowhere goes to the backlog in
/// board order.
///
/// This is the prototype's `autoPlan` (tehas-obeya `prototype/index.html`)
/// step for step, in units.
pub fn auto(board: &Board, cap: usize) -> Plan {
    let mut fixed: BTreeMap<Slot, Vec<Unit>> = BTreeMap::new();
    let mut units: Vec<&Unit> = Vec::new();
    for s in Slot::ALL {
        let (stay, go): (Vec<&Unit>, Vec<&Unit>) = board.get(s).iter().partition(|u| u.fixed());
        fixed.insert(s, stay.into_iter().cloned().collect());
        units.extend(go);
    }
    let mut placed: BTreeMap<Slot, Vec<Unit>> =
        Slot::ALL.into_iter().map(|s| (s, Vec::new())).collect();
    let used = |placed: &BTreeMap<Slot, Vec<Unit>>, s: Slot| -> usize {
        fixed[&s].iter().chain(&placed[&s]).map(Unit::weight).sum()
    };
    let fits = |placed: &BTreeMap<Slot, Vec<Unit>>, s: Slot, u: &Unit| {
        let used = used(placed, s);
        s.capped() && (used + u.weight() <= cap || used == 0)
    };
    let mut front = Vec::new();
    for u in units.iter().filter(|u| u.urgent()) {
        match [Slot::Current, Slot::Next]
            .into_iter()
            .find(|s| fits(&placed, *s, u))
        {
            Some(s) => placed.entry(s).or_default().push((*u).clone()),
            None => front.push((*u).clone()),
        }
    }
    let mut back = Vec::new();
    let mut wave = Slot::Current;
    for u in units.iter().filter(|u| !u.urgent()) {
        match [wave, wave.other()]
            .into_iter()
            .find(|s| fits(&placed, *s, u))
        {
            Some(s) => {
                placed.entry(s).or_default().push((*u).clone());
                wave = s.other();
            }
            None => back.push((*u).clone()),
        }
    }
    let mut take = |s: Slot| {
        let mut list = fixed.remove(&s).unwrap_or_default();
        list.extend(placed.remove(&s).unwrap_or_default());
        list
    };
    let mut after = Board {
        current: take(Slot::Current),
        next: take(Slot::Next),
        backlog: take(Slot::Backlog),
    };
    after.backlog.extend(front);
    after.backlog.extend(back);
    plan(board, after)
}

/// A stable fingerprint of `board`: every slot's units and tickets with
/// their stage and urgency, in order. FNV-1a, in hex.
pub fn basis(board: &Board) -> String {
    let mut text = String::new();
    for s in Slot::ALL {
        text.push_str(&format!("{s:?}:"));
        for u in board.get(s) {
            match u.pin {
                Pin::Issue(n) => text.push_str(&format!("i{n}(")),
                Pin::Epic(e) => text.push_str(&format!("e{e}(")),
            }
            for t in &u.tickets {
                text.push_str(&format!("{}{:?}{},", t.issue, t.stage, u8::from(t.urgent)));
            }
            text.push(')');
        }
        text.push(';');
    }
    format!("{:016x}", fnv(&text))
}

/// Open milestones after the latest release, sorted, each once.
fn after_live(open: &[Version], latest: Version) -> Vec<Version> {
    let mut after: Vec<Version> = open
        .iter()
        .map(|v| v.milestone())
        .filter(|v| *v > latest.milestone())
        .collect();
    after.sort();
    after.dedup();
    after
}

/// The slots among the open industry milestones after the latest release:
/// the first is current, the second next, the last the backlog. None when
/// fewer than three are open after live: they are not made yet. A milestone
/// between next and the backlog is no slot.
pub fn slots(open: &[Version], latest: Version) -> Option<Slots> {
    let after = after_live(open, latest);
    if after.len() < 3 {
        return None;
    }
    let live = latest.milestone();
    Some(Slots {
        live: open.iter().any(|v| v.milestone() == live).then_some(live),
        current: after[0],
        next: after[1],
        backlog: after[after.len() - 1],
    })
}

/// The milestones to make so there are live, current, next and a backlog:
/// live if missing, then minors after the last open one until three are
/// open after live. Before any release tag there is no live one, and the
/// three after 0.0 are 0.1, 0.2 and 0.3. Right after a release, [`roll`]
/// runs first, so the backlog keeps its place and its name.
pub fn to_make(open: &[Version], latest: Standing) -> Vec<Version> {
    let mut made = Vec::new();
    if let Some(live) = latest.live()
        && !open.iter().any(|v| v.milestone() == live)
    {
        made.push(live);
    }
    let base = latest.base();
    let after = after_live(open, base);
    let mut last = after.last().copied().unwrap_or(base.milestone());
    for _ in after.len()..3 {
        last = last.next_minor();
        made.push(last);
    }
    made
}

/// What a release changes so the backlog keeps its name and its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Roll {
    /// The backlog's retitle, (from, to). Its name is kept.
    pub backlog: (Version, Version),
    /// The new next's version, the backlog's old one. It takes a fresh name.
    pub next: Version,
}

/// After current is released, the old next is current; the backlog moves
/// one minor later with the same name, and a new next is made at the
/// backlog's old version. Retitle the backlog first, then make the next.
/// None unless exactly two milestones are open after live: before the
/// release there were three.
pub fn roll(open: &[Version], latest: Version) -> Option<Roll> {
    match after_live(open, latest).as_slice() {
        [_, backlog] => Some(Roll {
            backlog: (*backlog, backlog.next_minor()),
            next: *backlog,
        }),
        _ => None,
    }
}

/// Facts the queue's view does not hold, read by the caller.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// Each open epic's parts closed as completed.
    pub finished: BTreeMap<u64, Vec<u64>>,
    /// The issues the caller found urgent ([`urgent`]).
    pub urgent: BTreeSet<u64>,
}

/// Whether a ticket is being planned or built: it runs, a planning turn
/// runs on it, or a cycle works on its pull request. Such work is frozen.
pub fn underway(view: &View, issue: u64) -> bool {
    matches!(view.state(issue), Some(State::Running | State::Planning))
        || view.working.contains(&issue)
        || view.refreshing.contains_key(&issue)
}

/// Whether a ticket is in review or reserved, and not being built. A
/// stopped pull request (`State::Stuck`) is not: it waits on a person, as
/// the prototype's stopped stage does, and may move.
pub fn in_review(view: &View, issue: u64) -> bool {
    !underway(view, issue) && view.state(issue) == Some(&State::Reserved)
}

/// Whether a ticket is urgent: a problem (a bug), a paused or stopped run,
/// a wait on a person other than for approval, or the label `urgent`. A
/// ticket waiting only for approval is not urgent: every new one does.
pub fn urgent(now: &Now, state: &State, labels: &BTreeSet<&str>, issue_type: Option<&str>) -> bool {
    if *now == Now::Done {
        return false;
    }
    let problem =
        labels.contains("bug") || issue_type.is_some_and(|t| t.eq_ignore_ascii_case("bug"));
    problem
        || labels.contains("urgent")
        || matches!(now, Now::Question | Now::NeedsPerson | Now::Held(_))
        || matches!(state, State::Stuck(_))
}

/// The board from the order and the view. An open issue's release is its
/// milestone in `view.releases`; an epic's is its own, else the earliest of
/// its parts'. An issue in none is in the backlog, after the backlog's own
/// units. Within a release, units take the order's Priority pins first,
/// then its epics, then its loose issues. Units in live or in a milestone
/// that is no slot are left out: no plan moves them.
pub fn board(order: &Order, view: &View, slots: &Slots, facts: &Facts) -> Board {
    let order = reconcile(order, view);
    let ticket = |issue: u64, finished: bool| Ticket {
        issue,
        stage: if finished {
            Stage::Finished
        } else if underway(view, issue) {
            Stage::Underway
        } else if in_review(view, issue) {
            Stage::Review
        } else {
            Stage::Open
        },
        urgent: !finished && facts.urgent.contains(&issue),
    };
    let unit = |pin: &Pin| -> Option<Unit> {
        match *pin {
            Pin::Epic(e) => {
                let epic = view.epics.get(&e)?;
                let done = facts.finished.get(&e).into_iter().flatten();
                let mut tickets: Vec<Ticket> = done.map(|n| ticket(*n, true)).collect();
                tickets.extend(epic.parts.iter().map(|p| ticket(p.issue, false)));
                Some(Unit {
                    pin: pin.clone(),
                    tickets,
                    pinned: false,
                })
            }
            Pin::Issue(n) => view.loose.contains_key(&n).then(|| Unit {
                pin: pin.clone(),
                tickets: vec![ticket(n, false)],
                pinned: false,
            }),
        }
    };
    let release = |pin: &Pin| match *pin {
        Pin::Epic(e) => view.epic_release(e),
        Pin::Issue(n) => view.releases.get(&n).copied(),
    };
    let mut seq: Vec<Pin> = Vec::new();
    let pinned: Vec<Pin> = order
        .priority
        .iter()
        .map(|p| match *p {
            Pin::Issue(n) => match view.epic_of(n) {
                Some(e) => Pin::Epic(e),
                None => p.clone(),
            },
            Pin::Epic(_) => p.clone(),
        })
        .collect();
    let rest = order
        .epics
        .iter()
        .map(|e| Pin::Epic(*e))
        .chain(order.loose.iter().map(|n| Pin::Issue(*n)));
    for p in pinned.iter().cloned().chain(rest) {
        if !seq.contains(&p) {
            seq.push(p);
        }
    }
    let mut out = Board::default();
    let mut strays = Vec::new();
    for p in &seq {
        let Some(mut u) = unit(p) else { continue };
        u.pinned = pinned.contains(p);
        match release(p) {
            None => strays.push(u),
            Some(v) => {
                if let Some(s) = slots.slot_of(v) {
                    out.get_mut(s).push(u);
                }
            }
        }
    }
    out.backlog.extend(strays);
    out
}

/// Whether the next release is refilled now: it holds no ticket at all, and
/// no ticket a person chose for it is in it.
pub fn wants_refill(board: &Board, chosen_in_next: usize) -> bool {
    chosen_in_next == 0 && board.next.iter().all(|u| u.tickets.is_empty())
}

/// How many tickets a refill takes: as many as the completed release
/// shipped, within 1 to [`CAP`].
pub fn refill_size(shipped: usize) -> usize {
    shipped.clamp(1, CAP)
}

/// The refill: up to `size` tickets (within 1 to [`CAP`]) from the backlog
/// into the empty next, by Auto release's rules: urgent units first, then
/// the rest, each in backlog order, epics whole, fixed units staying. A unit
/// is taken when the load plus its weight is at most `size`, or the load is
/// 0; one that does not fit is passed over and the scan goes on. None when
/// [`wants_refill`] is false or nothing can move.
pub fn refill(board: &Board, chosen_in_next: usize, size: usize) -> Option<Plan> {
    if !wants_refill(board, chosen_in_next) {
        return None;
    }
    let size = size.clamp(1, CAP);
    let movable = |u: &&Unit| !u.fixed();
    let urgent = board.backlog.iter().filter(movable).filter(|u| u.urgent());
    let rest = board.backlog.iter().filter(movable).filter(|u| !u.urgent());
    let mut taken: Vec<Pin> = Vec::new();
    let mut load = 0;
    for u in urgent.chain(rest) {
        if load + u.weight() <= size || load == 0 {
            load += u.weight();
            taken.push(u.pin.clone());
        }
    }
    if taken.is_empty() {
        return None;
    }
    let mut after = board.clone();
    after.backlog.retain(|u| !taken.contains(&u.pin));
    for p in &taken {
        if let Some(u) = board.backlog.iter().find(|u| u.pin == *p) {
            after.next.push(u.clone());
        }
    }
    Some(plan(board, after))
}

/// How many of `tickets` a person chose for the milestone `number`, given
/// each issue's last milestone a person put it in, by milestone number.
pub fn chosen_in(tickets: &[u64], chosen: &BTreeMap<u64, u64>, number: u64) -> usize {
    tickets
        .iter()
        .filter(|n| chosen.get(n) == Some(&number))
        .count()
}

/// One milestone write: set `issue` to the milestone of version `to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Write {
    pub issue: u64,
    pub to: Version,
}

/// The writes that put every open ticket in a release: an issue in no open
/// industry milestone goes to the backlog, and an epic's parts all go to
/// the epic's release (its own, else the earliest of its parts'), so a part
/// filed into an epic, or one moved elsewhere, joins it. An epic and parts
/// in none go to the backlog together. An epic in live or in a milestone
/// that is no slot is left alone.
pub fn strays(view: &View, slots: &Slots) -> Vec<Write> {
    let mut out = Vec::new();
    for (e, epic) in &view.epics {
        let to = match view.epic_release(*e) {
            None => slots.backlog,
            Some(v) if slots.slot_of(v).is_some() => v.milestone(),
            Some(_) => continue,
        };
        for n in std::iter::once(*e).chain(epic.parts.iter().map(|p| p.issue)) {
            if view.releases.get(&n).map(|v| v.milestone()) != Some(to) {
                out.push(Write { issue: n, to });
            }
        }
    }
    for n in view.loose.keys() {
        if !view.releases.contains_key(n) {
            out.push(Write {
                issue: *n,
                to: slots.backlog,
            });
        }
    }
    out
}

/// The writes a plan needs: each moved unit's issues to its new slot's
/// milestone, in the plan's order.
pub fn writes(plan: &Plan, slots: &Slots) -> Vec<Write> {
    let mut out = Vec::new();
    for m in &plan.moves {
        let Some(u) = plan.board.get(m.to).iter().find(|u| u.pin == m.pin) else {
            continue;
        };
        let to = slots.version(m.to);
        out.extend(u.issues().into_iter().map(|issue| Write { issue, to }));
    }
    out
}

/// A person's move of a unit to `to`, at `at` among its units (past the
/// end: last). A ticket of an epic moves the whole epic. Refused, in a
/// sentence for the person, while any of its tickets is being planned or
/// built. One in review or finished may still be moved by a person, as in
/// the prototype.
pub fn place(board: &Board, pin: &Pin, to: Slot, at: usize) -> Result<Board, String> {
    let Some((from, i)) = board.find(pin) else {
        let (Pin::Issue(n) | Pin::Epic(n)) = *pin;
        return Err(format!("#{n} is not in a release the board shows."));
    };
    let unit = &board.get(from)[i];
    if let Some(t) = unit.tickets.iter().find(|t| t.stage == Stage::Underway) {
        let whose = match *pin {
            Pin::Issue(n) if n == t.issue => "it stays".to_owned(),
            Pin::Issue(_) => "its epic stays".to_owned(),
            Pin::Epic(e) => format!("epic #{e} stays"),
        };
        return Err(format!(
            "#{} is being worked on, so {whose} where it is.",
            t.issue
        ));
    }
    let mut after = board.clone();
    let unit = after.get_mut(from).remove(i);
    let list = after.get_mut(to);
    list.insert(at.min(list.len()), unit);
    Ok(after)
}

/// The order after a plan: the Priority pins kept, and the epics and loose
/// issues in the plan's order, slot by slot, so the queue starts work in the
/// order the releases show. Those the board leaves out keep their order,
/// after it. An epic with a part being planned or built, a refresh
/// included, keeps its index among the epics: the queue's own move refuses
/// to shift it (`apply`'s busy rule), and a release plan does not either.
pub fn order_after(order: &Order, plan: &Plan) -> Order {
    let mut epics = Vec::new();
    let mut loose = Vec::new();
    let mut busy = BTreeSet::new();
    for s in Slot::ALL {
        for u in plan.board.get(s) {
            match u.pin {
                Pin::Epic(e) => {
                    epics.push(e);
                    if u.tickets.iter().any(|t| t.stage == Stage::Underway) {
                        busy.insert(e);
                    }
                }
                Pin::Issue(n) => loose.push(n),
            }
        }
    }
    let rest = |list: &[u64], have: &[u64]| -> Vec<u64> {
        list.iter().copied().filter(|n| !have.contains(n)).collect()
    };
    let more_epics = rest(&order.epics, &epics);
    let more_loose = rest(&order.loose, &loose);
    epics.extend(more_epics);
    loose.extend(more_loose);
    Order {
        priority: order.priority.clone(),
        epics: keep_busy(&order.epics, epics, &busy),
        loose,
    }
}

/// `planned` with each epic of `busy` put back at its index in `before`.
/// A busy epic `before` does not hold has no index to keep and follows the
/// plan. `planned` holds every id of `before`, so each index fits.
fn keep_busy(before: &[u64], planned: Vec<u64>, busy: &BTreeSet<u64>) -> Vec<u64> {
    let mut seen = BTreeSet::new();
    let held: BTreeMap<usize, u64> = before
        .iter()
        .enumerate()
        .filter(|(_, e)| busy.contains(e) && seen.insert(**e))
        .map(|(i, e)| (i, *e))
        .collect();
    let mut free = planned
        .iter()
        .copied()
        .filter(|e| !held.values().any(|h| h == e));
    (0..planned.len())
        .filter_map(|i| held.get(&i).copied().or_else(|| free.next()))
        .collect()
}

/// What a milestones pass of a factory with Obeya does about the latest
/// release, from [`due`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Due {
    /// The first pass with Obeya: the latest release is taken as handled,
    /// with no roll and no refill, since nothing completed under Obeya.
    Start,
    /// The latest release is handled already, or is a patch of it.
    Nothing,
    /// A release completed since the last one handled: roll, then refill.
    Released,
}

/// Whether the latest release still needs its roll and refill. `handled`
/// is the release the last pass handled; a patch of it is the same
/// release, since a patch moves no milestone.
pub fn due(handled: Option<Version>, latest: Version) -> Due {
    match handled {
        None => Due::Start,
        Some(h) if h.milestone() >= latest.milestone() => Due::Nothing,
        Some(_) => Due::Released,
    }
}

/// [`strays`], leaving out every issue in `skip`: the factory's control
/// issue, a release's tracking issue, or one in a milestone of the
/// project's own. An epic's own issue in `skip` leaves its parts alone too.
pub fn strays_except(view: &View, slots: &Slots, skip: &BTreeSet<u64>) -> Vec<Write> {
    strays(view, slots)
        .into_iter()
        .filter(|w| !skip.contains(&w.issue))
        .filter(|w| {
            view.epics
                .iter()
                .find(|(_, e)| e.parts.iter().any(|p| p.issue == w.issue))
                .is_none_or(|(e, _)| !skip.contains(e))
        })
        .collect()
}

/// The tickets a plan moved, open ones only, in the plan's order: what a
/// refill tells the people who own them.
pub fn moved_tickets(plan: &Plan) -> Vec<u64> {
    let mut out = Vec::new();
    for m in &plan.moves {
        let Some(u) = plan.board.get(m.to).iter().find(|u| u.pin == m.pin) else {
            continue;
        };
        for t in &u.tickets {
            if t.stage != Stage::Finished && !out.contains(&t.issue) {
                out.push(t.issue);
            }
        }
    }
    out
}
