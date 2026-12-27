//! The priority decision (spec `docs/specs/2026-10-17-industry.md`,
//! "Priority"): what each factory in one pool may run.
//!
//! A pure function (AGENTS.md rule 4). The caller reads the factories, the
//! clock and the previous state, and keeps the state this returns for the
//! next call. Times are Unix seconds.
//!
//! A sandbox, a person's own session on a factory's line (epic #1843),
//! takes one cycle's room against the pool's ceiling: [`decide`] gives
//! cycles only the room the sandboxes leave, and [`place`] says whether
//! the pool has room for one more (#1848).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Unix time, or a duration, in seconds.
pub type Seconds = i64;

/// How long an ask the factory wrote or declined holds while nothing it
/// read changes. The factory's reasons hang on more than the head (a cycle
/// that starts, a second pull request, GitHub still computing), and the
/// scan industry replaced looked again every 10 minutes. The loop asks a
/// refresh again after it, and the snapshot counts an ask as asked for
/// twice it: both read it here.
pub const RECHECK: Seconds = 600;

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
    /// How long a factory may have room, issues it could start, and start
    /// nothing before it is reported stuck.
    pub stuck_after: Seconds,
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
    /// The host's disk guard holds every factory: the disk is over its hold
    /// line, or could not be shown not to be. The factory gets a limit of
    /// 0, so it starts nothing new; what runs keeps running (AGENTS.md rule
    /// 3), since a limit never stops a cycle.
    pub disk_held: Option<DiskHold>,
    /// Its work-in-progress cap from `factory.toml`: the most cycles running
    /// and pull requests waiting for review it may have at once. None sets
    /// no cap.
    pub wip: Option<u32>,
    /// Its pull requests waiting for review, as the loop read them from
    /// GitHub. None when they were not read: with a `wip` set, unknown counts
    /// as full (AGENTS.md rule 2).
    pub waiting_review: Option<u32>,
    /// Sandboxes running on it. Each takes one cycle's room against the
    /// pool's ceiling, as a cycle does, and none is a cycle of its limit.
    pub sandboxes: u32,
    /// The limit it holds when somebody else set it and it ends by itself:
    /// the loop leaves it until then. The factory gets no slot here, and
    /// what it may start counts against the ceiling, so the others get only
    /// the room it leaves.
    pub theirs: Option<Theirs>,
}

/// Why the host's disk guard holds every factory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskHold {
    /// The disk is over its hold line.
    Full,
    /// The guard has not reported for so long that it may have stopped
    /// (`provision::disk::STALE_AFTER`), whatever it said last.
    Silent,
    /// The disk, or what the guard wrote of it, could not be read.
    Unread,
}

/// What a factory may do under a limit industry did not set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theirs {
    /// The new cycles it may start before the next call.
    pub starts: u32,
    pub plan: bool,
}

impl Factory {
    /// The new cycles its `wip` leaves room for, or None when it sets no
    /// cap. Running cycles and pull requests waiting for review both count
    /// against it.
    pub fn wip_room(&self) -> Option<u32> {
        let cap = self.wip?;
        Some(match self.waiting_review {
            Some(waiting) => cap.saturating_sub(waiting).saturating_sub(self.running),
            None => 0,
        })
    }
}

/// What a factory that answered says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Paused by a person, locally or by label.
    pub paused: bool,
    /// Issues in line: accepted for work, whether or not they can start.
    pub waiting: u32,
    /// Of those, the issues the factory could start now if there were room.
    /// An issue that waits on a person is in line and not startable.
    pub startable: u32,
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
    /// How long the factory has had room by its own caps, issues it could
    /// start and every slot it could use, and started nothing. Not `held`:
    /// that is time lost to other factories, this is time lost to nothing
    /// industry holds. Default, so a state saved before this existed loads.
    #[serde(default)]
    pub stuck_for: Seconds,
    /// The stuck clock runs until the next call.
    #[serde(default)]
    pub stuck_clock: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub allowances: BTreeMap<String, Allowance>,
    pub state: State,
    /// The factories whose `stuck_for` is past the pool's `stuck_after`.
    pub stuck: BTreeSet<String>,
}

/// What a factory may run: `tehas limit set --cycles N --plan on|off`. The
/// `cycles` already hold the factory's `wip`, so the one limit carries it.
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
    /// Its cycles running and pull requests waiting for review fill its
    /// `wip`, or the pull requests could not be read.
    WipFull,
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
    /// The host's disk guard holds every factory: a limit of 0, and what
    /// runs keeps running.
    DiskHeld(DiskHold),
    /// Under a limit industry did not set, which stands until it ends.
    NotOurs,
}

impl Why {
    /// Every one of them.
    pub const ALL: [Why; 14] = [
        Why::Down,
        Why::Paused,
        Why::NothingWaiting,
        Why::AtOwnLimit,
        Why::WipFull,
        Why::Given,
        Why::WaitingLimit,
        Why::Priority,
        Why::PoolFull,
        Why::BudgetSpent,
        Why::DiskHeld(DiskHold::Full),
        Why::DiskHeld(DiskHold::Silent),
        Why::DiskHeld(DiskHold::Unread),
        Why::NotOurs,
    ];

    /// Whether a limit's `reason` is one industry writes, word for word. No
    /// release since 2.0 writes another, and a person who begins one of
    /// their own with `industry: ` keeps their limit. A reason that is
    /// changed or taken out here makes the limits of the release before
    /// look like a person's until they expire, 90 seconds at most.
    pub fn wrote(reason: &str) -> bool {
        Why::ALL.iter().any(|w| w.reason() == reason)
    }

    /// Why in a few words: what `industry status` and the log say.
    pub fn word(self) -> &'static str {
        match self {
            Why::Down => "down",
            Why::Paused => "paused",
            Why::NothingWaiting => "nothing waiting",
            Why::AtOwnLimit => "at its own limits",
            Why::WipFull => "wip full",
            Why::Given => "given",
            Why::WaitingLimit => "given after the waiting limit",
            Why::Priority => "held for priority",
            Why::PoolFull => "the pool is full",
            Why::BudgetSpent => "token budget spent",
            Why::DiskHeld(_) => "held by the disk guard",
            Why::NotOurs => "under a limit industry did not set",
        }
    }

    /// Why as the hold reason the factory shows, from the industry's side.
    pub fn reason(self) -> &'static str {
        match self {
            Why::Down => "industry: no fresh status from this factory",
            Why::Paused => "industry: paused",
            Why::NothingWaiting => "industry: nothing waiting",
            Why::AtOwnLimit => "industry: at its own limits",
            Why::WipFull => "industry: cycles and pull requests awaiting review fill its wip",
            Why::Given => "industry: room given",
            Why::WaitingLimit => "industry: room given after the waiting limit",
            Why::Priority => "industry: held for a higher-priority project",
            Why::PoolFull => "industry: the pool is full",
            Why::BudgetSpent => "industry: token budget spent",
            Why::DiskHeld(DiskHold::Full) => "industry: the host's disk is over its hold line",
            // With no age: tehas takes a limit with another reason for a new one.
            Why::DiskHeld(DiskHold::Silent) => {
                "industry: the host's disk guard has not reported for over five minutes, \
                 see systemctl status industry-disk.timer"
            }
            Why::DiskHeld(DiskHold::Unread) => {
                "industry: how full the host's disk is could not be read"
            }
            Why::NotOurs => "industry: a limit industry did not set stands",
        }
    }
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
            if s.stuck_clock {
                s.stuck_for += elapsed;
            }
            if let Some(start) = f.report.as_ref().and_then(|r| r.last_start)
                && s.last_start.is_none_or(|seen| start > seen)
            {
                s.held = 0;
                s.stuck_for = 0;
                s.passed_over = false;
                s.last_start = Some(start);
            }
            s
        })
        .collect();

    // How many slots each factory could use now, whoever gets them. None at
    // its budget: what runs still counts against the ceiling, and no new
    // cycle may start, so it asks for nothing and no slot is wasted on it.
    let could_use: Vec<u32> = factories
        .iter()
        .map(|f| match &f.report {
            Some(r)
                if !r.paused && !f.budget_spent && f.disk_held.is_none() && f.theirs.is_none() =>
            {
                r.waiting
                    .min(r.startable)
                    .min(r.room.unwrap_or(u32::MAX))
                    .min(f.wip_room().unwrap_or(u32::MAX))
            }
            _ => 0,
        })
        .collect();

    let mut free = u64::from(pool.ceiling).saturating_sub(taken(factories) + theirs(factories));

    let mut given = vec![0u32; factories.len()];
    let mut by_waiting_limit = vec![false; factories.len()];
    // A slot given counts as a start for the ties and the waiting limit, and
    // among slots given at the same time fewer goes first, so equals take
    // turns within one call too.
    let mut tie_start: Vec<Option<Seconds>> = states.iter().map(|s| s.last_start).collect();
    let mut over_limit: Vec<bool> = states.iter().map(|s| s.held > pool.max_wait).collect();

    while free > 0 {
        let open = (0..factories.len()).filter(|&i| could_use[i] > given[i]);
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
    let mut stuck = BTreeSet::new();
    for (i, f) in factories.iter().enumerate() {
        let others_got = total_given > given[i];
        let wanted_more = could_use[i] > given[i];
        let s = &mut states[i];
        if wanted_more && others_got {
            s.passed_over = true;
        }
        let why = match (&f.report, f.disk_held) {
            (None, _) => Why::Down,
            // Nothing below reaches it: the loop sends it no limit.
            _ if f.theirs.is_some() => Why::NotOurs,
            // The host's disk, before anything the factory says: it holds
            // every factory alike, and is what a person must fix first.
            (_, Some(hold)) => Why::DiskHeld(hold),
            (Some(r), _) if r.paused => Why::Paused,
            _ if f.budget_spent => Why::BudgetSpent,
            // In line and waiting on a person is nothing to start.
            (Some(r), _) if r.waiting == 0 || r.startable == 0 => Why::NothingWaiting,
            (Some(r), _) if r.room == Some(0) => Why::AtOwnLimit,
            (Some(_), _) if f.wip_room() == Some(0) => Why::WipFull,
            (Some(_), _) if by_waiting_limit[i] => Why::WaitingLimit,
            (Some(_), _) if !wanted_more => Why::Given,
            (Some(_), _) if others_got => Why::Priority,
            (Some(_), _) => Why::PoolFull,
        };
        // The clock stops while the factory is down, paused, at its own
        // limits, or has nothing waiting.
        let can_wait = matches!(
            why,
            Why::Given | Why::WaitingLimit | Why::Priority | Why::PoolFull
        );
        s.clock = s.passed_over && can_wait;
        // The stuck clock runs only while nothing industry decides keeps the
        // factory from starting: it was given every slot it could use, and
        // it has room by its own caps and an issue it could start. A factory
        // held for others is held, not stuck.
        let has_room = f
            .report
            .as_ref()
            .is_some_and(|r| r.room.is_some_and(|n| n > 0) && r.startable > 0)
            && f.wip_room() != Some(0);
        s.stuck_clock = has_room && matches!(why, Why::Given | Why::WaitingLimit);
        // Stuck while it lasts: a factory paused or held since is not.
        if s.stuck_clock && s.stuck_for > pool.stuck_after {
            stuck.insert(f.name.clone());
        }
        // A disk hold is a limit of 0, not of what runs: a cycle that ends
        // under it is not replaced, and the hold stops planning too.
        // Under a limit industry did not set, the cycles are those running
        // and those it may still start, which can be fewer than that limit's,
        // and the plan is that limit's.
        let (cycles, plan) = match f.theirs {
            Some(t) => (f.running.saturating_add(t.starts), t.plan),
            None if f.disk_held.is_some() => (0, false),
            None => (f.running.saturating_add(given[i]), true),
        };
        allowances.insert(
            f.name.clone(),
            Allowance {
                cycles,
                plan,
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
        stuck,
    }
}

/// The room the pool's factories take: their cycles running and their
/// sandboxes, one place each.
fn taken(factories: &[Factory]) -> u64 {
    factories
        .iter()
        .map(|f| u64::from(f.running) + u64::from(f.sandboxes))
        .sum()
}

/// The new cycles the pool's factories may start under limits industry did
/// not set.
fn theirs(factories: &[Factory]) -> u64 {
    factories
        .iter()
        .filter_map(|f| f.theirs)
        .map(|t| u64::from(t.starts))
        .sum()
}

/// Whether one more sandbox may start on a factory of the pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The pool has room for it.
    Room,
    /// The cycles and sandboxes running take every place: the person
    /// waits, and the numbers say why.
    Full {
        ceiling: u32,
        cycles: u32,
        sandboxes: u32,
    },
    /// The host's disk guard holds every factory: nothing new starts.
    DiskHeld(DiskHold),
    /// The factory is not one of the pool's.
    NotInPool,
}

/// Place a sandbox on `factory`, one of `factories`, the pool's: room when
/// the cycles running and the sandboxes of every factory leave a place
/// under the ceiling. A factory that did not answer still counts what
/// runs, as [`decide`] counts it. A slot the last decision gave and no
/// cycle has taken yet is not held against a sandbox: the next decision
/// counts the sandbox and gives the rest.
pub fn place(pool: &Pool, factories: &[Factory], factory: &str) -> Place {
    let Some(f) = factories.iter().find(|f| f.name == factory) else {
        return Place::NotInPool;
    };
    if let Some(hold) = f.disk_held {
        return Place::DiskHeld(hold);
    }
    if taken(factories) < u64::from(pool.ceiling) {
        return Place::Room;
    }
    let sum = |count: fn(&Factory) -> u32| {
        factories
            .iter()
            .fold(0u32, |n, f| n.saturating_add(count(f)))
    };
    Place::Full {
        ceiling: pool.ceiling,
        cycles: sum(|f| f.running),
        sandboxes: sum(|f| f.sandboxes),
    }
}
