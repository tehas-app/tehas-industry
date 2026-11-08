//! `industry status` (spec, "Commands"): the pools, the factories, their
//! allowances and why each is held, as the loop left them on its last turn.
//! The loop writes a snapshot each turn; the command only reads it, so it
//! asks no factory anything and works while the loop holds its lock.

use decision::{Priority, Seconds};
use serde::{Deserialize, Serialize};
use settings::Settings;

use crate::hold::Hold;
use crate::line;
use crate::liveness;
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
    /// The workshop's parts as the liveness check found them this turn; empty
    /// without `[workshop]`. Default, so a snapshot written before this
    /// existed still reads.
    #[serde(default)]
    pub liveness: Vec<liveness::Part>,
    /// The check's latest changes, oldest first, which the workshop puts in the
    /// chat.
    #[serde(default)]
    pub alerts: Vec<liveness::Alert>,
    /// The optional parts the settings switch on, as
    /// [`Settings::features`] names them. Default, so a snapshot written
    /// before this existed still reads; empty then says nothing, not that
    /// everything is off.
    #[serde(default)]
    pub features: Vec<String>,
    /// Each factory of `[workshop]` with the line's record its last pass
    /// left. Default, so a snapshot written before this existed still reads.
    #[serde(default)]
    pub lines: Vec<line::Line>,
    /// Whether the disk guard holds every factory, as the loop read its
    /// finding this turn. None from a loop without `--state`. Default, so a
    /// snapshot written before this existed still reads.
    #[serde(default)]
    pub disk: Option<Disk>,
    /// The skills from other repositories the host has in place, as
    /// `industry upgrade` recorded them. The loop does not write them: the
    /// command reads the host's record when it shows the snapshot. Left out
    /// when there are none, so a snapshot without them reads as it did.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skill_repos: Vec<SkillRepo>,
}

/// A repository whose skills are in place, with the commit installed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRepo {
    pub repo: String,
    pub commit: String,
    #[serde(rename = "ref")]
    pub git_ref: String,
    pub skills: Vec<String>,
}

/// The disk guard's hold in the snapshot, with the host it is on. Every
/// field is written, null where it is not known, so a reader can tell a
/// field not known from a snapshot that lacks it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disk {
    /// The host's name as the loop read it, or None when it could not.
    pub host: Option<String>,
    #[serde(flatten)]
    pub hold: crate::disk::Hold,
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
    /// A slot it could have used went to another factory since its last
    /// start, which is how two factories of one priority take turns.
    /// Default, so a snapshot written before this existed still reads.
    #[serde(default)]
    pub passed_over: bool,
    /// Issues in line, as its last fresh answer said. None while it did not
    /// answer or answered stale.
    #[serde(default)]
    pub waiting: Option<u32>,
    /// Whether it said it is all-hands, from the same answer.
    #[serde(default)]
    pub all_hands: Option<bool>,
    /// Reported stuck: room, issues in line and every slot it could use,
    /// and no start for longer than the pool's `stuck_after`. Not held:
    /// nothing industry decides keeps it from starting. Default, so a
    /// snapshot written before this existed still reads.
    #[serde(default)]
    pub stuck: bool,
    /// Seconds with room and issues in line and no start.
    #[serde(default)]
    pub stuck_for: Seconds,
    /// What each issue in line waits on, as the factory says it. Empty
    /// while its tehas does not say: a stuck factory is still reported.
    #[serde(default)]
    pub blockers: Vec<String>,
    /// The last problem logged, while it lasts.
    pub problem: Option<String>,
    /// When its limit was last set.
    pub limit_at: Option<Seconds>,
    /// The note of a person's drain or stop, as the loop read it this
    /// turn: the factory is held on purpose. Default, so a snapshot
    /// written before this existed still reads.
    #[serde(default)]
    pub hold: Option<Hold>,
    /// What the analytics copy needs said: a copy older than seven days,
    /// copies that wait, the warehouse's refusal. None while all is well
    /// or without `[archive]`. Default, so a snapshot written before this
    /// existed still reads.
    #[serde(default)]
    pub analytics: Option<String>,
    /// tehas's release and the pi-rukas version its cycles run, each with
    /// the newest one and whether it is behind, from this turn's fresh
    /// status read. None when the factory did not answer, answered stale or
    /// runs a tehas that does not say; a value it does not know stays
    /// none. Default, so a snapshot written before this existed still reads.
    #[serde(default)]
    pub versions: Option<factory_api::Versions>,
    /// The alerts that hold, newest first (tehas-industry#470). Default, so
    /// a snapshot of an older loop still reads.
    #[serde(default)]
    pub alerts: Vec<crate::alerts::Alert>,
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
        skill_repos: Vec::new(),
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
    pub factory: Factory,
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
    let limit_until = f.limit_at.map(|at| at + Seconds::from(control::LIMIT_FOR));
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
        factory: f.clone(),
        held_since: (f.held > 0).then(|| s.at - f.held),
        limit_until,
        limit_expired: limit_until.is_some_and(|until| until <= now),
    })
}

impl Snapshot {
    /// The skills repositories the host's record, beside the skills in
    /// `skills`, says are in place.
    pub fn set_skill_repos(&mut self, skills: &std::path::Path) {
        self.skill_repos = crate::host::skill_repos::installed(skills)
            .into_iter()
            .map(|r| SkillRepo {
                repo: r.repo,
                commit: r.commit,
                git_ref: r.git_ref,
                skills: r.skills,
            })
            .collect();
    }

    /// Give each factory the hold note `read` finds for it.
    pub fn set_holds(&mut self, mut read: impl FnMut(&str) -> Option<Hold>) {
        for f in self.pools.iter_mut().flat_map(|p| &mut p.factories) {
            f.hold = read(&f.name);
        }
    }

    /// Give each factory what `read` says of its analytics copy.
    pub fn set_analytics(&mut self, mut read: impl FnMut(&str) -> Option<String>) {
        for f in self.pools.iter_mut().flat_map(|p| &mut p.factories) {
            f.analytics = read(&f.name);
        }
    }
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
