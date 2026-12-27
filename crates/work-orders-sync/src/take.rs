//! Taking the tickets of one project in.

use std::collections::BTreeSet;

use tehas_ports::{At, WorkOrderId};
use work_orders::{
    Error, HeldRef, Minted, Relation, RemoteRef, Role, State, Store, Typed, WorkOrder,
};

/// A ticket as its latest read said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The ticket. Without the site's own id it is only counted: a key names
    /// another ticket once its project has another name.
    pub remote: RemoteRef,
    /// Its type. A word that is missing says that the read did not ask, so a
    /// read that asked and found no mark gives a word for that.
    pub typed: Typed,
    /// Whether it is open.
    pub open: bool,
    /// The ticket it is a part of.
    pub parent: Parent,
    /// When it was filed.
    pub created: At,
    /// When the read was.
    pub read_at: At,
}

/// The ticket above another one, as far as a read says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parent {
    /// It has none.
    None,
    /// It may have one: which, the read does not say.
    Unknown,
    /// It has one that no project here holds.
    Outside,
    /// This one.
    Is(RemoteRef),
}

/// What [`take_in`] did, and what it leaves for a person. A ticket is named
/// by its place in the list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// How many tickets got a work order.
    pub made: usize,
    /// How many work orders that were there changed.
    pub changed: usize,
    /// How many tickets have no id of the site, and so no work order.
    pub without_id: usize,
    /// How many tickets wait for an answer.
    pub held_back: usize,
    /// Tickets whose key another work order holds with no id beside it.
    /// Whether the two are one is a person's to say.
    pub twins: Vec<(usize, WorkOrderId)>,
    /// Tickets that the store refused in part or whole, and why.
    pub refused: Vec<(usize, Error)>,
}

/// The key of ticket `number` of the project `repo`, as `acme/web#12`. The
/// names of projects are one in capital and small letters, and the store
/// compares keys as they are written, so every key is made here.
pub fn key(repo: &str, number: u64) -> String {
    format!("{}#{number}", repo.trim().to_ascii_lowercase())
}

/// Brings the work orders up to the tickets of one project, all of them: a
/// ticket with no work order gets one, and only a difference is written. So
/// a pass that was cut short leaves nothing to remember.
///
/// Those in `held_back` wait for a later pass. `holds_parts` are the types a
/// parent may have. `by` is who changes a state in the log. What the store
/// refuses for one ticket is in the report. An error is a store that does not
/// answer, and stops the pass.
pub fn take_in(
    store: &mut Store,
    seen: &[Seen],
    held_back: &BTreeSet<usize>,
    holds_parts: &BTreeSet<String>,
    by: &str,
    now: At,
) -> Result<Report, Error> {
    let mut report = Report::default();
    let mut changed = BTreeSet::new();
    let mut made = BTreeSet::new();
    // The tickets that speak for their work orders, with what those are now.
    let mut speak = Vec::new();
    let mut order: Vec<usize> = (0..seen.len()).collect();
    order.sort_by_key(|&n| (seen[n].created.secs(), n));
    for n in order {
        if seen[n].remote.stable_id.is_none() {
            report.without_id += 1;
        } else if held_back.contains(&n) {
            report.held_back += 1;
        } else {
            let took = one(store, &seen[n], by, now);
            let Some(took) = report.or_refused(n, took)? else {
                continue;
            };
            if took.made {
                made.insert(n);
            } else if took.changed {
                changed.insert(n);
            }
            report.twins.extend(took.twin.map(|twin| (n, twin)));
            speak.extend(took.speaks_for.map(|of| (n, of)));
        }
    }
    // The parents come last, when every ticket has its work order and type,
    // and those that go come before those that are set: two tickets that
    // change places are no loop.
    let mut to_set = Vec::new();
    for (n, of) in speak {
        let Some(above) = above(store, &seen[n].parent, &of, holds_parts)? else {
            continue;
        };
        let was = match &of.parent {
            Some((_, Relation::SplitFrom)) => continue,
            was => was.as_ref().map(|(id, _)| id),
        };
        if was == above.as_ref() {
            continue;
        }
        if was.is_some() {
            let cleared = store.clear_parent(&of.id, now);
            if report.or_refused(n, cleared)?.is_none() {
                continue;
            }
            changed.insert(n);
        }
        to_set.extend(above.map(|above| (n, of.id, above)));
    }
    for (n, of, above) in to_set {
        let set = store.set_parent(&of, &above, now);
        if report.or_refused(n, set)?.is_some() {
            changed.insert(n);
        }
    }
    report.made = made.len();
    report.changed = changed.difference(&made).count();
    Ok(report)
}

impl Report {
    /// What the store gave for ticket `n`, or nothing when it refused it.
    /// Only an error that the next ticket would meet too goes on.
    fn or_refused<T>(&mut self, n: usize, gave: Result<T, Error>) -> Result<Option<T>, Error> {
        match gave {
            Ok(gave) => Ok(Some(gave)),
            Err(
                e @ (Error::Busy { .. }
                | Error::Sql { .. }
                | Error::NotOurs { .. }
                | Error::NoRandom
                | Error::Damaged(_)),
            ) => Err(e),
            Err(e) => {
                self.refused.push((n, e));
                Ok(None)
            }
        }
    }
}

/// What became of one ticket.
struct Took {
    made: bool,
    changed: bool,
    twin: Option<WorkOrderId>,
    /// Its work order, when the ticket is the live origin of it.
    speaks_for: Option<WorkOrder>,
}

/// Gives a ticket its work order, or brings that up to it, all but the parent.
fn one(store: &mut Store, seen: &Seen, by: &str, now: At) -> Result<Took, Error> {
    let known = held(store, &seen.remote)?;
    let made = known.is_none();
    let write = known.is_none_or(|(of, held)| differs(seen, &of, &held));
    let mut twin = None;
    if write
        && let Minted::Known { twin: found, .. } =
            store.mint(&seen.remote, &seen.typed, seen.read_at)?
    {
        twin = found;
    }
    let mut took = Took {
        made,
        changed: write,
        twin,
        speaks_for: None,
    };
    let Some((mut of, _)) = held(store, &seen.remote)?.filter(|(_, held)| speaks(held)) else {
        return Ok(took);
    };
    // Any other state was put there by a person or a rule.
    let to = match (of.state, seen.open) {
        (State::Closed, true) => Some(State::Open),
        (State::Open, false) => Some(State::Closed),
        _ => None,
    };
    if let Some(to) = to {
        store.set_state(&of.id, to, by, now)?;
        of.state = to;
        took.changed = true;
    }
    took.speaks_for = Some(of);
    Ok(took)
}

/// The work order of a ticket, with the ticket as the store has it.
fn held(store: &Store, remote: &RemoteRef) -> Result<Option<(WorkOrder, HeldRef)>, Error> {
    let Some(found) = store.holder(remote)? else {
        return Ok(None);
    };
    let of = found.work_order;
    let refs = store.refs(&of.id)?;
    let is = |held: &HeldRef| {
        let has = &held.remote;
        let by_id = has.stable_id == remote.stable_id;
        let by_key = has.stable_id.is_none() && has.display_key == remote.display_key;
        has.system == remote.system && has.site == remote.site && (by_id || by_key)
    };
    Ok(refs.into_iter().find(is).map(|held| (of, held)))
}

/// Whether the ticket says what its work order is: an old address and an
/// object that is only linked do not.
fn speaks(held: &HeldRef) -> bool {
    held.role == Role::Origin && held.live
}

/// Whether [`Store::mint`] would write more than the time of this read.
fn differs(seen: &Seen, of: &WorkOrder, held: &HeldRef) -> bool {
    let had = &held.remote;
    if had.stable_id.is_none() {
        return true;
    }
    if seen.read_at.secs() < held.verified_at.secs() {
        return false;
    }
    let read = &seen.remote;
    let page = read.url.is_some() && read.url != had.url;
    // A read with no word did not ask, and the name is a person's once set.
    let asked = seen.typed.word.is_some() || of.type_word.is_none();
    let name = of.type_set_by.is_none() && seen.typed.name != of.type_name;
    let typed = speaks(held) && asked && (name || seen.typed.word != of.type_word);
    read.display_key != had.display_key || page || typed
}

/// The work order that should be above `of`, which may be none. Nothing when
/// that cannot be said yet.
fn above(
    store: &Store,
    parent: &Parent,
    of: &WorkOrder,
    holds_parts: &BTreeSet<String>,
) -> Result<Option<Option<WorkOrderId>>, Error> {
    let parent = match parent {
        Parent::None | Parent::Outside => return Ok(Some(None)),
        Parent::Unknown => return Ok(None),
        Parent::Is(remote) => store.holder(remote)?,
    };
    Ok(parent.map(|found| {
        let over = found.work_order;
        // A merge can have made the two one.
        (over.id != of.id && holds_parts.contains(&over.type_name)).then_some(over.id)
    }))
}
