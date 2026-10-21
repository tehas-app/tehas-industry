//! `industry status` (spec, "Commands"): the pools, the factories, their
//! allowances and why each is held, as the loop left them on its last turn.
//! The loop writes a snapshot each turn; the command only reads it, so it
//! asks no factory anything and works while the loop holds its lock.

use decision::{Priority, Seconds};
use serde::{Deserialize, Serialize};
use settings::Settings;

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

/// What the loop knows after a turn at `now`.
pub fn snapshot(settings: &Settings, memory: &Memory, now: Seconds) -> Snapshot {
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
    Snapshot { at: now, pools }
}

/// The snapshot for a person, read at `now`. With `totals`, the gateway's
/// token totals are added below the pools, as `usage::render` lays them out.
pub fn render(s: &Snapshot, now: Seconds) -> String {
    render_with(s, now, None)
}

/// The snapshot for a person, read at `now`, and the gateway's token totals
/// for the day and the hour of `now` when the records file was read.
pub fn render_with(s: &Snapshot, now: Seconds, totals: Option<&usage::Totals>) -> String {
    let mut out = Vec::new();
    let age = now - s.at;
    out.push(format!("last turn {age} s ago"));
    if age > STOPPED_AFTER {
        out.push(
            "the loop may have stopped: limits it set have expired, and factories start nothing"
                .to_owned(),
        );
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
            if let Some(problem) = &f.problem {
                out.push(format!("  {:width$}  {problem}", ""));
            }
        }
    }
    if let Some(totals) = totals {
        out.push(String::new());
        out.push(usage::render(totals, width));
    }
    out.join("\n")
}
