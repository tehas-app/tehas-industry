//! `industry status` (spec, "Commands"): the pools, the factories, their
//! allowances and why each is held, as the loop left them on its last turn.
//! The loop writes a snapshot each turn; the command only reads it, so it
//! asks no factory anything and works while the loop holds its lock.

use decision::{Priority, Seconds};
use serde::{Deserialize, Serialize};
use settings::Settings;

use crate::disk::Finding;
use crate::tick::{Memory, why_text};
use crate::usage;

/// The snapshot's file in the loop's state directory.
pub const STATUS: &str = "status.json";

/// A snapshot older than this says the loop may have stopped: its limits
/// last three periods.
pub const STOPPED_AFTER: Seconds = 3 * control::PERIOD;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The turn's clock.
    pub at: Seconds,
    pub pools: Vec<Pool>,
    /// What the host disk guard last had to say, read from its own state
    /// directory each turn. None when the guard has nothing outstanding: a
    /// disk with room in it is quiet, and a stale finding would be shown as a
    /// fact. `#[serde(default)]` so a snapshot written before the guard
    /// existed still loads.
    #[serde(default)]
    pub disk: Option<Finding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pool {
    pub name: String,
    pub ceiling: u32,
    pub max_wait: Seconds,
    pub factories: Vec<Factory>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Factory {
    pub name: String,
    pub priority: String,
    /// The tag its `factory.toml` held when the loop read the settings.
    pub tag: String,
    /// What the factory last reported it runs, from `tehas api --json`.
    /// None when it never answered, reports no tag, or reported something
    /// industry will not keep. The answer is only as fresh as the loop's
    /// five-minute question about what the factory runs.
    pub installed: Option<String>,
    pub running: u32,
    /// The allowance; none before the factory's first decision.
    pub cycles: Option<u32>,
    pub plan: Option<bool>,
    pub why: Option<String>,
    /// Seconds held for priority.
    pub held: Seconds,
    /// The last problem logged, while it lasts.
    pub problem: Option<String>,
    /// When its limit was last set.
    pub limit_at: Option<Seconds>,
}

fn priority_word(p: Priority) -> &'static str {
    match p {
        Priority::High => "high",
        Priority::Normal => "normal",
        Priority::Low => "low",
    }
}

/// What the loop knows after a turn at `now`. `disk` is what the host disk
/// guard left, read from its state directory by the caller: the loop does not
/// watch the disk itself, it carries the guard's words so that one sentence is
/// said by the journal, `industry status` and foreman both.
pub fn snapshot(
    settings: &Settings,
    memory: &Memory,
    now: Seconds,
    disk: Option<Finding>,
) -> Snapshot {
    let pools = settings
        .pools
        .iter()
        .map(|(name, pool)| {
            let state = memory.saved.pools.get(name);
            let factories = settings
                .factories
                .values()
                .filter(|f| &f.pool == name)
                .map(|f| {
                    let allowed = memory.allowed.get(&f.name);
                    Factory {
                        name: f.name.clone(),
                        priority: priority_word(f.priority).to_owned(),
                        tag: f.tag.clone(),
                        installed: memory.saved.installed.get(&f.name).cloned(),
                        running: memory.saved.running.get(&f.name).copied().unwrap_or(0),
                        cycles: allowed.map(|a| a.cycles),
                        plan: allowed.map(|a| a.plan),
                        why: allowed.map(|a| why_text(a.why).to_owned()),
                        held: state
                            .and_then(|s| s.factories.get(&f.name))
                            .map_or(0, |s| s.held),
                        problem: memory.problem.get(&f.name).cloned(),
                        limit_at: memory.sent.get(&f.name).map(|s| s.at),
                    }
                })
                .collect();
            Pool {
                name: name.clone(),
                ceiling: pool.ceiling,
                max_wait: pool.max_wait,
                factories,
            }
        })
        .collect();
    Snapshot {
        at: now,
        pools,
        disk,
    }
}

/// The snapshot for a person, read at `now`. With `usage`, the token totals
/// are added below the pools in a block of their own, laid out by
/// `usage::render`; the snapshot's own view does not depend on them.
pub fn render(s: &Snapshot, now: Seconds, usage: Option<&usage::Totals>) -> String {
    let mut out = Vec::new();
    let age = now - s.at;
    out.push(format!("last turn {age} s ago"));
    if age > STOPPED_AFTER {
        out.push(
            "the loop may have stopped: limits it set have expired, and factories start nothing"
                .to_owned(),
        );
    }
    // The host's disk before the pools: a full disk explains everything below
    // it, and is the one thing the loop cannot fix by giving room.
    if let Some(disk) = &s.disk {
        out.push(disk.line());
    }
    let width = s
        .pools
        .iter()
        .flat_map(|p| &p.factories)
        .map(|f| f.name.len())
        .max()
        .unwrap_or(0);
    for p in &s.pools {
        let running: u32 = p.factories.iter().map(|f| f.running).sum();
        out.push(format!(
            "pool {}: {running} of {} cycles running, max wait {} s",
            p.name, p.ceiling, p.max_wait
        ));
        for f in &p.factories {
            let allowed = match (f.cycles, f.plan, &f.why) {
                (Some(c), Some(plan), Some(why)) => format!(
                    "allowed {c}, plan {}: {why}",
                    if plan { "on" } else { "off" }
                ),
                _ => "not decided yet".to_owned(),
            };
            let held = if f.held > 0 {
                format!(" (held {} s)", f.held)
            } else {
                String::new()
            };
            out.push(format!(
                "  {:width$}  {:6}  {} running  {allowed}{held}",
                f.name, f.priority, f.running
            ));
            // The same sentence the loop logs, so a person who read one
            // knows the other.
            if let Some(runs) = f.installed.as_deref()
                && runs != f.tag
            {
                out.push(format!(
                    "  {:width$}  last reported running {runs}, factory.toml says {}: industry factory upgrade {}",
                    "", f.tag, f.name
                ));
            }
            if let Some(problem) = &f.problem {
                out.push(format!("  {:width$}  {problem}", ""));
            }
        }
    }
    if let Some(totals) = usage {
        out.push(String::new());
        out.push(usage::render(totals, width));
    }
    out.join("\n")
}
