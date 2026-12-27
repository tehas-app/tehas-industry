//! The step back: a kind of decision that people keep reversing goes back to
//! propose, until a person gives it back. The charter is a file a person
//! writes, so the step back is a record beside it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use messages::Login;
use tehas_ports::At;

use crate::{Action, By, Did, Manager, Record, RecordNo, Refusal, Rights, Subject, answers_for};

/// The reversals that step an action back.
pub const REVERSALS: usize = 2;
/// The time they fall in, in seconds: 30 days.
pub const REVERSALS_WITHIN: i64 = 30 * 24 * 60 * 60;

/// The actions that are stepped back now, of all records. Only a person's
/// restore ends a step back.
pub fn stepped_back(records: &[Record]) -> BTreeSet<(Manager, Action)> {
    let mut back = BTreeSet::new();
    for r in in_turn(records) {
        if r.did == Did::StepBack {
            back.extend(mode_of(r));
        } else if let Some(of) = restored(r) {
            back.remove(&of);
        }
    }
    back
}

/// The actions that must step back, of all records: a person reversed
/// [`REVERSALS`] decisions that the manager made itself, within
/// [`REVERSALS_WITHIN`] of each other. A restore starts the count again.
pub fn step_back_due(records: &[Record]) -> Vec<(Manager, Action)> {
    let own: HashMap<RecordNo, (&Manager, Action)> = records
        .iter()
        .filter_map(|r| match (&r.by, r.did) {
            (By::Manager(manager), Did::Action(action)) => Some((r.no, (manager, action))),
            _ => None,
        })
        .collect();
    let mut seen = HashSet::new();
    let mut reversed: BTreeMap<(Manager, Action), Vec<At>> = BTreeMap::new();
    for r in in_turn(records) {
        if let Some(of) = restored(r) {
            reversed.remove(&of);
        }
        if let Did::Undo(no) = r.did
            && r.by.is_person()
            && let Some(&(manager, action)) = own.get(&no)
            && seen.insert(no)
        {
            let of = (manager.clone(), action);
            reversed.entry(of).or_default().push(r.at);
        }
    }
    let back = stepped_back(records);
    reversed
        .into_iter()
        .filter(|(of, at)| !back.contains(of) && close(at.clone()))
        .map(|(of, _)| of)
        .collect()
}

/// Whether `who` may give `action` back to `manager`, with all records: a
/// person who could have answered for that manager, once it stepped back.
pub fn may_restore(
    who: &Login,
    rights: &Rights,
    manager: &Manager,
    action: Action,
    records: &[Record],
) -> Result<(), Refusal> {
    if !answers_for(who, rights, manager) {
        return Err(Refusal::MayNotUndo);
    }
    if !stepped_back(records).contains(&(manager.clone(), action)) {
        return Err(Refusal::NothingToRestore);
    }
    Ok(())
}

/// Whether [`REVERSALS`] of these times fall within [`REVERSALS_WITHIN`].
fn close(mut times: Vec<At>) -> bool {
    times.sort_unstable();
    times.windows(REVERSALS).any(|w| {
        let (first, last) = (w[0].secs(), w[REVERSALS - 1].secs());
        last.saturating_sub(first) <= REVERSALS_WITHIN
    })
}

/// The records by their numbers. The clock may have been set back.
fn in_turn(records: &[Record]) -> Vec<&Record> {
    let mut turn: Vec<&Record> = records.iter().collect();
    turn.sort_unstable_by_key(|r| r.no);
    turn
}

/// The action a person's restore gives back.
fn restored(r: &Record) -> Option<(Manager, Action)> {
    mode_of(r).filter(|_| r.did == Did::Restore && r.by.is_person())
}

fn mode_of(r: &Record) -> Option<(Manager, Action)> {
    match &r.on {
        Subject::Mode { manager, action } => Some((manager.clone(), *action)),
        _ => None,
    }
}
