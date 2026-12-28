//! `rank` as it was before a blocker took the place of what waits on it, word
//! for word but for the two readings of a view that the crate keeps to
//! itself. `rank_props` holds the new one to it where nothing waits.

use std::collections::{BTreeMap, BTreeSet};

use queue::{Order, Overlap, Picked, Pin, State, View, shared};

fn startable_parts(view: &View, epic: u64) -> impl Iterator<Item = u64> + '_ {
    view.epics
        .get(&epic)
        .into_iter()
        .flat_map(|e| &e.parts)
        .filter(|p| p.state == State::CanStart)
        .map(|p| p.issue)
}

fn loose_can_start(view: &View, issue: u64) -> bool {
    view.loose
        .get(&issue)
        .is_some_and(|i| i.state == State::CanStart)
}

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
    let meet = |n: u64, m: u64| shared(named(n), named(m));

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

fn candidates(order: &Order, view: &View, lanes: u32, stalled: &BTreeMap<u64, String>) -> Vec<u64> {
    let order = &view.by_release(order);
    let starts = |n: &u64| !stalled.contains_key(n);
    let mut candidates = Vec::new();
    let mut epic_pinned = false;

    for pin in &order.priority {
        match *pin {
            Pin::Issue(n) => {
                if view.state(n) == Some(&State::CanStart) && starts(&n) {
                    candidates.push(n);
                }
            }
            Pin::Epic(e) => {
                let before = candidates.len();
                candidates.extend(startable_parts(view, e).filter(starts));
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
        && let Some(&n) = order
            .loose
            .iter()
            .find(|&&n| loose_can_start(view, n) && starts(&n))
    {
        candidates.push(n);
    }

    for &e in &order.epics {
        candidates.extend(startable_parts(view, e).filter(starts));
    }
    candidates.extend(
        order
            .loose
            .iter()
            .copied()
            .filter(|&n| loose_can_start(view, n) && starts(&n)),
    );
    candidates
}
