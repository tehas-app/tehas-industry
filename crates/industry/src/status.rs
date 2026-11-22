//! `industry status` (spec, "Commands"): the pools, the factories, their
//! allowances and why each is held, as the loop left them on its last turn.
//! The loop writes a snapshot each turn; the command only reads it, so it
//! asks no factory anything and works while the loop holds its lock.

use decision::{Priority, Seconds};
use serde::Serialize;
use settings::Settings;
pub use wire::status::{API, Disk, Factory, Pool, SkillRepo, Snapshot, View};

use crate::line;
use crate::liveness;
use crate::tick::{Memory, why_text};
use crate::usage;
use industry_loop::control::refresh::{self, Outcome};
use wire::refreshes::{Ask as RefreshAsk, Held as RefreshHeld, Hold as RefreshHold, Refreshes};

/// The snapshot's file in the loop's state directory.
pub const STATUS: &str = "status.json";

/// A snapshot older than this says the loop may have stopped: its limits
/// last three periods.
pub const STOPPED_AFTER: Seconds = 3 * industry_loop::control::PERIOD;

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
                    let kept = state.and_then(|s| s.factories.get(&f.name));
                    let reported = memory.reported.get(&f.name);
                    Factory {
                        name: f.name.clone(),
                        priority: priority_word(f.priority).to_owned(),
                        tag: f.tag.clone(),
                        installed: memory.saved.installed.get(&f.name).cloned(),
                        running: memory.saved.running.get(&f.name).copied().unwrap_or(0),
                        cycles: allowed.map(|a| a.cycles),
                        plan: allowed.map(|a| a.plan),
                        why: allowed.map(|a| why_text(a.why).to_owned()),
                        held: kept.map_or(0, |s| s.held),
                        passed_over: kept.is_some_and(|s| s.passed_over),
                        waiting: reported.map(|r| r.waiting),
                        all_hands: reported.map(|r| r.all_hands),
                        stuck: memory.stuck.contains(&f.name),
                        stuck_for: kept.map_or(0, |s| s.stuck_for),
                        blockers: Vec::new(),
                        problem: memory.problem.get(&f.name).cloned(),
                        limit_at: memory.sent.get(&f.name).map(|s| s.at),
                        hold: None,
                        analytics: None,
                        versions: memory.versions.get(&f.name).cloned(),
                        alerts: memory
                            .saved
                            .alerts
                            .get(&f.name)
                            .map(|w| w.alerts.clone())
                            .unwrap_or_default(),
                        refreshes: refreshes_of(memory, &f.name, now),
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
        liveness: Vec::new(),
        alerts: Vec::new(),
        features: settings.features().into_iter().map(str::to_owned).collect(),
        lines: Vec::new(),
        disk: memory.disk.clone().map(|hold| Disk { host: None, hold }),
    }
}

/// What the snapshot says of `name`'s refreshes at `now`: the asks the
/// loop keeps, those the overlap hold keeps it from asking, and the
/// factory's hold with whether it has lasted
/// [`refresh::HOLD_WARN_AFTER`].
fn refreshes_of(memory: &Memory, name: &str, now: Seconds) -> Refreshes {
    let asks = memory
        .saved
        .refreshes
        .get(name)
        .into_iter()
        .flatten()
        .map(|(pr, r)| {
            let (outcome, why) = match &r.outcome {
                Outcome::Asked => ("asked", None),
                Outcome::Declined { why } => ("declined", Some(why.clone())),
                Outcome::Retry { why, .. } => ("retry", Some(why.clone())),
            };
            RefreshAsk {
                pr: *pr,
                head_sha: r.head_sha.clone(),
                since: r.since(),
                at: r.at,
                outcome: outcome.to_owned(),
                why,
            }
        })
        .collect();
    let hold = memory.saved.refresh_holds.get(name).map(|h| RefreshHold {
        text: h.text.clone(),
        since: h.since,
        lasts: now - h.since >= refresh::HOLD_WARN_AFTER,
    });
    let held = memory
        .refresh_held
        .get(name)
        .into_iter()
        .flatten()
        .map(|h| RefreshHeld {
            pr: h.pr,
            why: h.says(),
        })
        .collect();
    Refreshes { asks, hold, held }
}

/// The text status's line of a factory's refreshes, read at `now`, or none
/// when nothing was asked and nothing holds.
pub fn refreshes_line(r: &Refreshes, now: Seconds) -> Option<String> {
    let mut parts: Vec<String> = r
        .asks
        .iter()
        .map(|a| {
            let at = refresh::short(&a.head_sha);
            let ago = ago(now - a.at);
            let why = a.why.as_deref().unwrap_or("");
            match a.outcome.as_str() {
                "asked" => format!("asked #{} at {at} {ago} ago", a.pr),
                "declined" => format!("declined #{} at {at}: {why}", a.pr),
                _ => format!("ask of #{} at {at} failed: {why}", a.pr),
            }
        })
        .collect();
    parts.extend(r.held.iter().map(|h| h.why.clone()));
    if let Some(h) = &r.hold {
        parts.push(format!("held: {}", h.text));
    }
    (!parts.is_empty()).then(|| format!("refreshes: {}", parts.join("; ")))
}

/// A span of seconds as the text status says it: 45s, 4m, 2h.
fn ago(s: Seconds) -> String {
    let s = s.max(0);
    match s {
        0..60 => format!("{s}s"),
        60..3_600 => format!("{}m", s / 60),
        _ => format!("{}h", s / 3_600),
    }
}

/// One factory's place in the schedule, as `industry_schedule` answers it
/// (docs/mcp.md): its row of the snapshot, its pool, and what follows from
/// the two at the snapshot's own clock. Nothing here is new to the
/// scheduler: it is what the loop wrote on its last turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Schedule {
    /// The turn the snapshot was written at, and its age at `now`.
    pub at: Seconds,
    pub age: Seconds,
    /// The snapshot is older than [`STOPPED_AFTER`]: the loop may have
    /// stopped, and the limits it set have expired.
    pub stopped: bool,
    pub pool: SchedulePool,
    /// The factory's row of the snapshot. Not `factory`: the server writes
    /// that key with the factory's name on every answer, which would put the
    /// name where the row was.
    pub row: Factory,
    /// When the held clock started, while it holds anything.
    pub held_since: Option<Seconds>,
    /// When the last limit set runs out: `limit_at` and the
    /// `control::LIMIT_FOR` every limit is set for.
    pub limit_until: Option<Seconds>,
    /// The last limit set has run out at `now`.
    pub limit_expired: bool,
}

/// The pool of a [`Schedule`]: the factory's slots are shared with the rest
/// of it, so its ceiling and how much of it runs are what hold a factory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SchedulePool {
    pub name: String,
    pub ceiling: u32,
    pub max_wait: Seconds,
    /// Cycles running across the pool.
    pub running: u32,
}

/// `factory`'s place in the schedule of `s`, read at `now`, or none for a
/// factory the snapshot does not hold.
pub fn schedule(s: &Snapshot, factory: &str, now: Seconds) -> Option<Schedule> {
    let (pool, f) = s.pools.iter().find_map(|p| {
        p.factories
            .iter()
            .find(|f| f.name == factory)
            .map(|f| (p, f))
    })?;
    let limit_until = f
        .limit_at
        .map(|at| at + Seconds::from(industry_loop::control::LIMIT_FOR));
    let age = now - s.at;
    Some(Schedule {
        at: s.at,
        age,
        stopped: age > STOPPED_AFTER,
        pool: SchedulePool {
            name: pool.name.clone(),
            ceiling: pool.ceiling,
            max_wait: pool.max_wait,
            running: pool.factories.iter().map(|f| f.running).sum(),
        },
        row: f.clone(),
        held_since: (f.held > 0).then(|| s.at - f.held),
        limit_until,
        limit_expired: limit_until.is_some_and(|until| until <= now),
    })
}

/// What `industry status` shows of `snapshot`: its view, with `installed`,
/// the skills repositories the host's record says are in place. The caller
/// reads the record; on a machine that is no host there is none.
pub fn view(snapshot: Snapshot, installed: Vec<settings::InstalledSkillRepo>) -> View {
    let repos = installed
        .into_iter()
        .map(|r| SkillRepo {
            repo: r.repo,
            commit: r.commit,
            git_ref: r.git_ref,
            skills: r.skills,
        })
        .collect();
    View::new(snapshot, repos)
}

/// A factory's versions in one line: what it runs, then the newest and
/// whether it is behind. What the factory does not know reads as unknown.
pub fn versions_line(v: &factory_api::Versions) -> String {
    fn one(name: &str, runs: Option<&str>, latest: Option<&str>, behind: Option<bool>) -> String {
        let runs = runs.unwrap_or("unknown");
        let latest = latest.unwrap_or("unknown");
        match behind {
            Some(true) => format!("{name} {runs}, behind {latest}"),
            Some(false) => format!("{name} {runs}, the latest"),
            None => format!("{name} {runs}, latest {latest}, behind unknown"),
        }
    }
    let p = &v.platform;
    let r = &v.rukas;
    format!(
        "{}; {}",
        one("tehas", p.release.as_deref(), p.latest.as_deref(), p.behind),
        one(
            "pi-rukas",
            r.version.as_deref(),
            r.latest.as_deref(),
            r.behind
        )
    )
}

/// The view for a person, read at `now`: the same view `--json` prints.
/// With `usage`, the token totals are added below the pools in a block of
/// their own, laid out by `usage::render`; the view does not depend on them.
pub fn render(s: &View, now: Seconds, usage: Option<&usage::Totals>) -> String {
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
            // A stuck factory is not held for anyone, whatever its held
            // clock kept from before.
            let held = if f.stuck {
                format!(" (stuck {} s: nothing started)", f.stuck_for)
            } else if f.held > 0 {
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
            if let Some(v) = &f.versions {
                out.push(format!("  {:width$}  {}", "", versions_line(v)));
            }
            if let Some(h) = &f.hold {
                out.push(format!("  {:width$}  held: {}", "", h.line()));
            }
            if let Some(problem) = &f.problem {
                out.push(format!("  {:width$}  {problem}", ""));
            }
            if let Some(a) = &f.analytics {
                out.push(format!("  {:width$}  {a}", ""));
            }
            if let Some(l) = s.lines.iter().find(|l| l.factory == f.name) {
                out.push(format!("  {:width$}  {}", "", line::summary(l, now)));
            }
            if f.stuck {
                if f.blockers.is_empty() {
                    out.push(format!(
                        "  {:width$}  its tehas does not say what each issue waits on: tehas dispatch --dry-run does",
                        ""
                    ));
                }
                for b in &f.blockers {
                    out.push(format!("  {:width$}  {b}", ""));
                }
            }
            if let Some(l) = refreshes_line(&f.refreshes, now) {
                out.push(format!("  {:width$}  {l}", ""));
            }
            if let Some(h) = f.refreshes.hold.as_ref().filter(|h| h.lasts) {
                out.push(format!(
                    "  {:width$}  warning: the factory has held a refresh for {}: {}",
                    "",
                    ago((now - h.since).max(0)),
                    h.text
                ));
            }
            for a in &f.alerts {
                out.push(format!(
                    "  {:width$}  alert {} since {}: {}",
                    "",
                    a.kind.word(),
                    crate::alerts::stamp(a.since),
                    a.text
                ));
            }
        }
    }
    if let Some(d) = &s.disk {
        let on = d
            .host
            .as_deref()
            .map_or_else(String::new, |h| format!(" on {h}"));
        if d.hold.holding {
            out.push(format!(
                "disk{on}: held, every factory gets a limit of 0 and running cycles go on: {}",
                d.hold.why
            ));
        } else {
            out.push(format!("disk{on}: no hold: {}", d.hold.why));
        }
        for f in &d.hold.frozen {
            out.push(format!("disk{on}: {}", crate::disk::frozen_line(f)));
        }
        for l in &d.hold.freezes {
            out.push(format!("disk{on}: {l}"));
        }
    }
    for r in &s.skill_repos {
        out.push(format!(
            "skills of {} at {} ({}): {}",
            r.repo,
            r.commit,
            r.git_ref,
            r.skills.join(", ")
        ));
    }
    if !s.liveness.is_empty() {
        let failing: Vec<&liveness::Part> = s
            .liveness
            .iter()
            .filter(|p| p.failing_since.is_some())
            .collect();
        if failing.is_empty() {
            out.push(format!("workshop: all {} parts working", s.liveness.len()));
        }
        for p in failing {
            let since = p.failing_since.unwrap_or(s.at);
            out.push(format!(
                "failing for {} s: {}: {}",
                (now - since).max(0),
                p.name,
                p.why.as_deref().unwrap_or("")
            ));
        }
    }
    let behind: Vec<&str> = s
        .pools
        .iter()
        .flat_map(|p| &p.factories)
        .filter(|f| f.versions.as_ref().and_then(|v| v.rukas.behind) == Some(true))
        .map(|f| f.name.as_str())
        .collect();
    if !behind.is_empty() {
        out.push(format!(
            "behind pi-rukas, its image did not follow it: {}",
            behind.join(", ")
        ));
    }
    if !s.features.is_empty() {
        out.push(format!("features: {}", s.features.join(", ")));
    }
    if let Some(totals) = usage {
        out.push(String::new());
        out.push(usage::render(totals, width));
    }
    out.join("\n")
}
