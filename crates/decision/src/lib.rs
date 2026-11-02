//! The priority decision (spec `docs/specs/2026-10-17-industry.md`,
//! "Priority"): what each factory in one pool may run.
//!
//! A pure function (AGENTS.md rule 4). The caller reads the factories, the
//! clock and the previous state, and keeps the state this returns for the
//! next call. Times are Unix seconds.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Unix time, or a duration, in seconds.
pub type Seconds = i64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    Low,
    #[default]
    Normal,
    High,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pool {
    /// The most cycles running at once across the pool's factories.
    pub ceiling: u32,
    /// How long a factory may be held for priority before it goes first.
    pub max_wait: Seconds,
}

/// One factory of the pool as the loop saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Factory {
    pub name: String,
    pub priority: Priority,
    /// Cycles running. Counted against the ceiling even when the factory is
    /// down, because its cycles may still be using the model servers.
    pub running: u32,
    /// None when the factory did not answer or answered `stale`.
    pub report: Option<Report>,
    /// The factory has spent its token budget, or cannot be shown it has
    /// not: the loop read the gateway's totals (or failed to, with a budget
    /// set) and passes the answer in. A factory at its budget starts nothing
    /// new; what runs keeps running.
    pub budget_spent: bool,
}

/// What a factory that answered says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Paused by a person, locally or by label.
    pub paused: bool,
    pub all_hands: bool,
    /// Issues that would start now if there were room.
    pub waiting: u32,
    /// The most new cycles the factory's own caps leave room for. None when
    /// it did not say.
    pub room: Option<u32>,
    /// When the newest running cycle started.
    pub last_start: Option<Seconds>,
}

/// What the decision keeps between calls. The loop saves it, so a
/// restarted loop keeps the held clocks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// The clock of the call that made this state.
    pub at: Option<Seconds>,
    pub factories: BTreeMap<String, FactoryState>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactoryState {
    /// How long the factory has been held for priority.
    pub held: Seconds,
    /// A slot it could have used went to another factory since its last
    /// start.
    pub passed_over: bool,
    /// The held clock runs until the next call.
    pub clock: bool,
    /// The newest start seen.
    pub last_start: Option<Seconds>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub allowances: BTreeMap<String, Allowance>,
    pub state: State,
}

/// What a factory may run: `tehas limit set --cycles N --plan on|off`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allowance {
    pub cycles: u32,
    pub plan: bool,
    /// New cycles this decision gave it.
    pub slots: u32,
    pub why: Why,
}

/// Why a factory got the allowance it did, for `industry status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Did not answer, or answered stale.
    Down,
    Paused,
    NothingWaiting,
    /// Its own caps leave no room.
    AtOwnLimit,
    /// Another factory in the pool is all-hands.
    AllHands,
    /// Got every slot it could use.
    Given,
    /// Got the slot because it was held longer than the pool's `max_wait`.
    WaitingLimit,
    /// Wanted more, and slots went to other factories.
    Priority,
    /// Wanted more, and the pool had no room left.
    PoolFull,
    /// At its token budget: no new cycle, and what runs keeps running
    /// (spec, "Limits, later").
    BudgetSpent,
}

/// Decide the allowances of one pool's factories at `now`.
pub fn decide(pool: &Pool, factories: &[Factory], previous: &State, now: Seconds) -> Decision {
    let elapsed = match previous.at {
        Some(at) if now > at => now - at,
        _ => 0,
    };

    // The held clocks run over the time since the last call, then a start
    // sets a factory's clock back to zero.
    let mut states: Vec<FactoryState> = factories
        .iter()
        .map(|f| {
            let mut s = previous.factories.get(&f.name).cloned().unwrap_or_default();
            if s.clock {
                s.held += elapsed;
            }
            if let Some(start) = f.report.as_ref().and_then(|r| r.last_start)
                && s.last_start.is_none_or(|seen| start > seen)
            {
                s.held = 0;
                s.passed_over = false;
                s.last_start = Some(start);
            }
            s
        })
        .collect();

    let all_hands = factories
        .iter()
        .any(|f| f.report.as_ref().is_some_and(|r| r.all_hands));

    // How many slots each factory could use now, whoever gets them. None at
    // its budget: what runs still counts against the ceiling, and no new
    // cycle may start, so it asks for nothing and no slot is wasted on it.
    let could_use: Vec<u32> = factories
        .iter()
        .map(|f| match &f.report {
            Some(r) if !r.paused && !f.budget_spent => r.waiting.min(r.room.unwrap_or(u32::MAX)),
            _ => 0,
        })
        .collect();
    // Under all-hands only the all-hands factories may take them.
    let want: Vec<u32> = factories
        .iter()
        .zip(&could_use)
        .map(|(f, &n)| {
            let in_all_hands = f.report.as_ref().is_some_and(|r| r.all_hands);
            if all_hands && !in_all_hands { 0 } else { n }
        })
        .collect();

    let running: u64 = factories.iter().map(|f| u64::from(f.running)).sum();
    let mut free = u64::from(pool.ceiling).saturating_sub(running);

    let mut given = vec![0u32; factories.len()];
    let mut by_waiting_limit = vec![false; factories.len()];
    // A slot given counts as a start for the ties and the waiting limit, and
    // among slots given at the same time fewer goes first, so equals take
    // turns within one call too.
    let mut tie_start: Vec<Option<Seconds>> = states.iter().map(|s| s.last_start).collect();
    let mut over_limit: Vec<bool> = states
        .iter()
        .map(|s| !all_hands && s.held > pool.max_wait)
        .collect();

    while free > 0 {
        let open = (0..factories.len()).filter(|&i| want[i] > given[i]);
        let longest_held = open.clone().filter(|&i| over_limit[i]).max_by_key(|&i| {
            (
                states[i].held,
                Reverse(tie_start[i]),
                Reverse(&factories[i].name),
            )
        });
        let pick = longest_held.or_else(|| {
            open.max_by_key(|&i| {
                (
                    factories[i].priority,
                    Reverse(tie_start[i]),
                    Reverse(given[i]),
                    Reverse(&factories[i].name),
                )
            })
        });
        let Some(i) = pick else { break };
        if over_limit[i] {
            by_waiting_limit[i] = true;
            over_limit[i] = false;
        }
        given[i] += 1;
        tie_start[i] = Some(now);
        free -= 1;
    }

    let total_given: u32 = given.iter().sum();
    let mut allowances = BTreeMap::new();
    let mut kept = BTreeMap::new();
    for (i, f) in factories.iter().enumerate() {
        let others_got = total_given > given[i];
        let wanted_more = could_use[i] > given[i];
        let s = &mut states[i];
        if wanted_more && others_got && !all_hands {
            s.passed_over = true;
        }
        let why = match &f.report {
            None => Why::Down,
            Some(r) if r.paused => Why::Paused,
            // The all-hands gate first of the reasons that hold a factory at
            // what runs: it already took the slots away, so a budget that
            // holds the same factory says nothing the operator would act
            // on, while an escalation nobody asked for is the fact to show.
            Some(r) if all_hands && !r.all_hands => Why::AllHands,
            // The budget next: it is the reason the owner set, and it holds
            // whatever else the factory has to say about itself.
            _ if f.budget_spent => Why::BudgetSpent,
            Some(r) if r.waiting == 0 => Why::NothingWaiting,
            Some(r) if r.room == Some(0) => Why::AtOwnLimit,
            Some(_) if by_waiting_limit[i] => Why::WaitingLimit,
            Some(_) if !wanted_more => Why::Given,
            Some(_) if others_got => Why::Priority,
            Some(_) => Why::PoolFull,
        };
        // The clock stops while the factory is down, paused, at its own
        // limits, has nothing waiting, or anyone is all-hands.
        let can_wait = matches!(
            why,
            Why::Given | Why::WaitingLimit | Why::Priority | Why::PoolFull
        );
        s.clock = s.passed_over && can_wait;
        let in_all_hands = f.report.as_ref().is_some_and(|r| r.all_hands);
        allowances.insert(
            f.name.clone(),
            Allowance {
                cycles: f.running.saturating_add(given[i]),
                plan: in_all_hands || !all_hands,
                slots: given[i],
                why,
            },
        );
        kept.insert(f.name.clone(), s.clone());
    }

    Decision {
        allowances,
        state: State {
            at: Some(now),
            factories: kept,
        },
    }
}
