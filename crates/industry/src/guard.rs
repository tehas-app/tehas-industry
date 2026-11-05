//! What the host disk guard does at a given reading (issue #449): the
//! thresholds, the percent a probe's two numbers make, which container to
//! pause, and which step follows.
//!
//! A pure function, as AGENTS.md rule 4 asks of a decision: nothing here
//! reads a file, a clock or a factory. The caller runs the probe, passes the
//! bytes, the factories and the held state in, and carries the action out.
//! The state is the guard's memory of what it did last turn, kept in its own
//! state directory, so a step taken is taken once and a step undone is undone
//! on its own when the disk comes back under the line.
//!
//! The lines are settings (`[disk]` in industry.toml); the defaults are the
//! numbers the issue names. Their order is not a matter of taste: room is
//! made before cycles are held, and cycles are held before one is paused, so
//! the guard always tries the step that costs nothing first. `settings::load`
//! refuses lines that do not rise.

use serde::{Deserialize, Serialize};
use settings::Disk;

/// Unix time, or a duration, in seconds. The guard keeps one clock, its own,
/// and it is passed in.
pub type Seconds = i64;

/// One factory's running cycle at the last reading, and what it held. The
/// name is the container the machine reports; `issue` is the cycle the
/// factory itself named, which is what a person reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cycle {
    /// The factory the cycle belongs to.
    pub factory: String,
    /// The issue its cycle is working on, as the factory reported it.
    pub issue: u64,
    /// The container that runs it, as the machine names it.
    pub container: String,
    /// Bytes its process tree held at that reading.
    pub bytes: u64,
}

/// What the guard did last turn, and what it knew then. Saved in the guard's
/// state directory between runs of the timer, so an episode that outlives one
/// process is still one episode: a hold is said once, and a pause is lifted
/// by the guard that made it rather than by a person.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    /// The clock of the turn that wrote this. None before the first turn.
    pub at: Option<Seconds>,
    /// The cycle the guard paused, if it has one paused. One at a time: the
    /// guard pauses the biggest grower, and pausing two at once when the
    /// first has not had a minute to free anything is two cycles lost for one
    /// file system.
    pub paused: Option<Cycle>,
    /// Whether every factory's limit is held at 0 by the guard.
    pub holding: bool,
    /// The last reading's cycles, the largest first: what the next reading is
    /// compared with to find what grew.
    pub cycles: Vec<Cycle>,
    /// The last finding said about a disk that has nothing growing in it, so
    /// it is said once while it lasts and not every minute.
    pub said: Option<String>,
}

/// A step the guard takes. Each names its own factory, so the caller runs it
/// and says what came of it, and the tests can name a step without a host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// Prune what the host can make again: the build cache, every sandbox
    /// image but the `keep` newest, and the work dirs of closed issues. The
    /// first two are Docker's, the third is tehas's.
    Prune { factory: String, keep: u32 },
    /// Tell every factory its limit is 0, with this reason. The loop is the
    /// one that sets limits, so the guard tells it rather than reaching past
    /// it: see [`crate::status`], where the finding is kept.
    Hold,
    /// Give the factories back to the loop.
    Unhold,
    /// Stop the processes of one cycle's container. The guard does not stop a
    /// cycle: AGENTS.md rule 3.
    Pause { cycle: Cycle },
    /// Start again what the guard stopped.
    Resume { cycle: Cycle },
}

/// Why the guard says it is holding the factories: one sentence, for the
/// factory's own hold reason, `status`, foreman and the journal.
pub const HOLD_WHY: &str = "industry: the host disk is above the guard's line";

/// The percent `total` and `free` make: the part of the file system in use,
/// rounded down. A file system with nothing in it is 0; one that could not be
/// read, so says nothing of its size, is 100, because a guard that cannot read
/// the disk must not call it empty (AGENTS.md rule 2).
pub fn percent(total: u64, free: u64) -> u8 {
    if total == 0 {
        return 100;
    }
    let used = total.saturating_sub(free);
    // Widened before the multiply: a tehas host's file system is around 158G,
    // and `used * 100` of that overflows a 64-bit number on a release build
    // and wraps, so a 97% disk would have read as 94% and the guard would
    // have watched the wrong number on the day that mattered.
    let percent = ((used as u128 * 100) / total as u128) as u64;
    u8::try_from(percent.min(100)).unwrap_or(100)
}

/// A reading of the host's disk, and the host's own name for the file system
/// it was taken from. The name goes in every line the guard says, so a journal
/// entry from a host says which host it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// The host, as `hostname` says it. The guard reads it; the caller passes it.
    pub host: String,
    /// The file system the probe was pointed at, as `df` names it: `/`, or
    /// Docker's root when that is somewhere else.
    pub mount: String,
    pub total: u64,
    pub free: u64,
}

impl Reading {
    /// The percent in use, of this file system.
    pub fn percent(&self) -> u8 {
        percent(self.total, self.free)
    }

    /// Whether the guard should be doing something about this disk.
    pub fn above(&self, line: u8) -> bool {
        self.percent() > line
    }
}

/// The reading in one line of a `df -P`, as the guard's probe prints it:
/// `fs <path> <free bytes> <total bytes> <mount>`.
///
/// A line that is not of this shape is no reading, and the guard keeps what it
/// knew rather than deciding the disk is empty because one line was odd.
pub fn parse_df(line: &str) -> Option<(u64, u64, String)> {
    let mut words = line.split_whitespace();
    if words.next()? != "fs" {
        return None;
    }
    // The path may be anything; free and total are the next two words.
    words.next()?;
    let free: u64 = words.next()?.parse().ok()?;
    let total: u64 = words.next()?.parse().ok()?;
    let mount = words.next()?.to_owned();
    Some((free, total, mount))
}

/// The reading in one line of the guard's probe: `cycle <factory> <issue>
/// <container> <bytes>`, one per running cycle. A line that is not of this
/// shape is none, and a container name that could not be a container's is
/// none too: the name reaches the journal and foreman's page.
pub fn parse_cycle(line: &str) -> Option<Cycle> {
    let mut words = line.split_whitespace();
    if words.next()? != "cycle" {
        return None;
    }
    let factory = words.next()?;
    let issue: u64 = words.next()?.parse().ok()?;
    let container = words.next()?;
    let bytes: u64 = words.next()?.parse().ok()?;
    if words.next().is_some() {
        return None;
    }
    let ok = |s: &str| {
        !s.is_empty()
            && s.len() <= 128
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    };
    if !ok(factory) || !ok(container) {
        return None;
    }
    Some(Cycle {
        factory: factory.to_owned(),
        issue,
        container: container.to_owned(),
        bytes,
    })
}

/// The cycle whose bytes rose by the most since the last reading: the one to
/// pause. None when nothing rose, which is a full disk whose room went to
/// something the guard cannot stop. Pausing a cycle then would lose work and
/// free nothing, so the guard says the finding instead.
///
/// A cycle not in the last reading counts as having grown from nothing: one
/// that started in the last minute is exactly what the guard is for. Ties go
/// to the container named last, so the same disk gives the same answer twice.
pub fn grew_most<'a>(previous: &[Cycle], now: &'a [Cycle]) -> Option<&'a Cycle> {
    let was = |c: &Cycle| {
        previous
            .iter()
            .find(|p| p.container == c.container && p.factory == c.factory)
            .map_or(0, |p| p.bytes)
    };
    now.iter()
        .filter_map(|c| {
            let grew = c.bytes.saturating_sub(was(c));
            (grew > 0).then_some((grew, &c.container, c))
        })
        // Ties go to the container named last, so one disk gives one answer.
        .max_by(|(a_grew, a_name, _), (b_grew, b_name, _)| {
            a_grew.cmp(b_grew).then(a_name.cmp(b_name))
        })
        .map(|(_, _, c)| c)
}

/// What one turn decided: the acts, in the order the guard takes them, and the
/// lines for the journal, one per act and per finding. `next` is what the
/// following turn starts from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Every factory is pruned before any factory is held: the guard tries the
    /// step that costs nothing on the whole host before it stops a cycle
    /// anywhere. Then the hold, then one pause.
    pub acts: Vec<Act>,
    pub lines: Vec<String>,
    pub next: Held,
    /// The file system the decision was made on, which is the one the page
    /// names: one reading both decides and reports, so the two cannot disagree.
    pub reading: Option<Reading>,
}

/// The one reading a turn is decided and reported by: see [`plan`]. Ties go to
/// the later line, which is the probe's read of Docker's root.
pub fn fullest(readings: &[Reading]) -> Option<&Reading> {
    readings.iter().max_by_key(|reading| reading.percent())
}

pub fn sorted(mut cycles: Vec<Cycle>) -> Vec<Cycle> {
    cycles.sort_by(|a, b| {
        b.bytes
            .cmp(&a.bytes)
            .then_with(|| b.container.cmp(&a.container))
    });
    cycles
}

/// One turn of the guard at `now`: `usage` from the host's own `df`, and
/// `cycles` from every factory, against what the guard did last in `held`.
///
/// A step is taken above its line and undone when the disk is back under it. A
/// guard that only ever tightened would need a person to loosen it, which is
/// the thing the issue asks not to have to do.
pub fn plan(
    settings: &Disk,
    readings: &[Reading],
    factories: &[&str],
    cycles: &[Cycle],
    held: &Held,
    now: Seconds,
) -> Plan {
    // The fullest of what the probe read, since the file system nearer full is
    // the one that stops everything. An even reading goes to the later line,
    // which is the probe's read of Docker's root: the one that holds the
    // images, the containers and the build cache, and the one worth naming when
    // `/` and the pool read the same. `df` has changed the order it prints in,
    // so the choice is made here and not left to the probe.
    let Some(reading) = fullest(readings) else {
        return Plan {
            acts: Vec::new(),
            lines: Vec::new(),
            next: held.clone(),
            reading: None,
        };
    };
    let mut acts = Vec::new();
    let mut lines = Vec::new();
    let mut next = held.clone();
    next.at = Some(now);
    next.cycles = cycles.to_vec();

    let percent = reading.percent();
    let prune = reading.above(settings.prune_above);
    let hold = reading.above(settings.hold_above);

    // Back under the hold line: undo, most recent step first. Nothing is held
    // or frozen on a disk with room in it, and the guard says so only when it
    // had said the opposite. Below the hold line but above its own, the prune
    // still runs: 80% is where room is made, and a hold at 85% that let 80%
    // pass would find no room left when it arrives.
    if !hold {
        if let Some(cycle) = next.paused.take() {
            acts.push(Act::Resume {
                cycle: cycle.clone(),
            });
        }
        if held.holding || held.paused.is_some() {
            lines.push(format!(
                "host disk at {percent}% is under the guard's lines: cycles are given back"
            ));
        }
        next.holding = false;
        next.said = None;
        // The undo is this turn's whole work: pruning is a step against the
        // lines above, and a cycle brought back is not pruned in the same
        // minute it starts running again.
        if !acts.is_empty() {
            return Plan {
                acts,
                lines,
                next,
                reading: Some(reading.clone()),
            };
        }
    }

    // Prune first, in every factory above the prune line: the step that costs a
    // factory nothing, and the cache and the images come back between minutes,
    // so the minute the disk needs room is the minute it must have it. One act
    // per factory, so a factory that cannot be reached is said as itself and
    // does not stop the others being pruned.
    if prune {
        for factory in factories {
            acts.push(Act::Prune {
                factory: (*factory).to_owned(),
                keep: settings.keep_images,
            });
        }
    }
    // Nothing above any line at all: a disk with room in it is quiet.
    if !prune && !hold && acts.is_empty() {
        return Plan {
            acts,
            lines,
            next,
            reading: Some(reading.clone()),
        };
    }

    if !held.holding {
        acts.push(Act::Hold);
        lines.push(format!(
            "host disk at {percent}% above the hold line: no factory starts a new cycle ({HOLD_WHY})"
        ));
        next.holding = true;
    }

    // The pause. Only ever one cycle, and only one that can be shown to be the
    // one that grew.
    if reading.above(settings.pause_above) {
        if held.paused.is_none() {
            if let Some(c) = grew_most(&held.cycles, cycles) {
                acts.push(Act::Pause { cycle: c.clone() });
                lines.push(format!(
                    "host disk at {percent}% above the pause line: {}'s cycle of issue {} is paused, it grew the most",
                    c.factory, c.issue
                ));
                next.paused = Some(c.clone());
            } else {
                let line = format!(
                    "host disk at {percent}% above the pause line and no cycle grew: nothing to pause, the room is held by something else"
                );
                if held.said.as_deref() != Some(line.as_str()) {
                    lines.push(line.clone());
                    next.said = Some(line);
                }
            }
        }
    } else if let Some(cycle) = next.paused.take() {
        acts.push(Act::Resume {
            cycle: cycle.clone(),
        });
        lines.push(format!(
            "host disk at {percent}% is under the pause line: {}'s cycle of issue {} runs again",
            cycle.factory, cycle.issue
        ));
    }

    Plan {
        acts,
        lines,
        next,
        reading: Some(reading.clone()),
    }
}
