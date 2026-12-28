//! `industry status` (spec, "Commands"): the pools, the factories, their
//! allowances and why each is held, as the loop left them on its last turn.
//! The loop writes a snapshot each turn; the command only reads it, so it
//! asks no factory anything and works while the loop holds its lock.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use decision::{Priority, Seconds};
use settings::Settings;
use wire::EVENTS_KEPT;
use wire::events::{Builder, Envelope, Heard};
pub use wire::{
    API, AdapterRead, AdapterRow, AdapterState, Disk, Factory, Pool, SkillRepo, Snapshot, View,
};

use crate::control::refresh::{self, Outcome};
use crate::line;
use crate::liveness;
use crate::tick::Memory;
use crate::usage;
use wire::refreshes::{
    Ask as RefreshAsk, AskOutcome, Held as RefreshHeld, Hold as RefreshHold, Refreshes,
};

/// The snapshot's file in the loop's state directory.
pub const STATUS: &str = "status.json";

/// A snapshot older than this says the loop may have stopped: its limits
/// last three periods.
pub const STOPPED_AFTER: Seconds = 3 * crate::control::PERIOD;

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
                        why: allowed.map(|a| a.why.word().to_owned()),
                        held: kept.map_or(0, |s| s.held),
                        passed_over: kept.is_some_and(|s| s.passed_over),
                        waiting: reported.map(|r| r.waiting),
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
                        adapter: memory.adapter.get(&f.name).cloned().unwrap_or_default(),
                    }
                })
                .collect();
            Pool {
                name: name.clone(),
                ceiling: pool.decision(memory.cpus).ceiling,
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
        events: Vec::new(),
    }
}

/// The events the loop raised lately, for the snapshot: a listener of the
/// loop's dispatcher keeps the newest [`EVENTS_KEPT`], oldest first. The
/// snapshot is the one way they leave the loop: the gate passes the view to
/// the workshop, whose `/annex/obeya` stream relays them. Kept in memory only, so
/// a restarted loop starts with none, which raises nothing twice.
#[derive(Clone, Default)]
pub struct Recent(Arc<Mutex<VecDeque<Envelope>>>);

impl Recent {
    /// The listener's id. It runs right after the log, at the highest
    /// priority a listener gets, so a listener registered after it cannot
    /// hide an event from the pages with a stop.
    const LISTENER: &'static str = "status";

    /// Listen to every event `b` raises.
    pub fn listen(&self, b: &mut Builder) {
        let kept = self.clone();
        b.on_any(Self::LISTENER, i16::MAX - 1, move |e| {
            kept.keep(e.clone());
            Heard::Go
        });
    }

    fn keep(&self, e: Envelope) {
        let mut kept = self.0.lock().unwrap_or_else(|p| p.into_inner());
        kept.push_back(e);
        while kept.len() > EVENTS_KEPT {
            kept.pop_front();
        }
    }

    /// The events kept, oldest first.
    pub fn envelopes(&self) -> Vec<Envelope> {
        let kept = self.0.lock().unwrap_or_else(|p| p.into_inner());
        kept.iter().cloned().collect()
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
                Outcome::Asked => (AskOutcome::Asked, None),
                Outcome::Declined { why } => (AskOutcome::Declined, Some(why.clone())),
                Outcome::Retry { why, .. } => (AskOutcome::Retry, Some(why.clone())),
            };
            RefreshAsk {
                pr: *pr,
                head_sha: r.head_sha.clone(),
                since: r.since(),
                at: r.at,
                outcome,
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
            // A failed ask's reason has its own quotes, a refusal is all words.
            let refusal = bounded::quoted(why);
            match a.outcome {
                AskOutcome::Asked => format!("asked #{} at {at} {ago} ago", a.pr),
                AskOutcome::Declined => format!("declined #{} at {at}: {refusal}", a.pr),
                AskOutcome::Retry => format!("ask of #{} at {at} failed: {why}", a.pr),
            }
        })
        .collect();
    parts.extend(r.held.iter().map(|h| h.why.clone()));
    if let Some(h) = &r.hold {
        parts.push(format!("held: {}", bounded::quoted(&h.text)));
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

/// A factory's adapter row in one line (#2506): the tag and pin the
/// factory named with its state; no row, said as none; a read that did
/// not answer, with the reason. A factory the loop never asked says
/// nothing: the status never guesses a row.
fn adapter_line(a: &AdapterRow) -> Option<String> {
    match a.read {
        AdapterRead::Row => {
            let tag = a.tag.as_deref().unwrap_or("unknown");
            let pin = a
                .commit
                .as_deref()
                .map(|c| c.chars().take(12).collect::<String>())
                .unwrap_or_else(|| "unknown".to_owned());
            let state = a.state.map(|s| s.word()).unwrap_or("unknown");
            Some(format!("adapter {tag} at {pin}, {state}"))
        }
        AdapterRead::None => Some("no adapter row".to_owned()),
        AdapterRead::Unreadable => Some(format!(
            "adapter not read: {}",
            a.why.as_deref().unwrap_or("no reason")
        )),
        AdapterRead::NotAsked => None,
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

/// One annex in the text status, read at `now` (#2272): the factories it
/// is on for, its release, its embedded plugins beside that release
/// (#2527), whether it answered and the age of its view list, in that
/// order. A plugin that has been delivered is marked as such; the rest
/// carry no mark, as none is delivered today. An annex with no plugins
/// says no plugins words: nothing to say. A kept set that does not read
/// says so in the plugins' place, with its fault, so the line tells it
/// from a release that embeds nothing.
fn annex_line(a: &wire::Annex, now: Seconds) -> String {
    let on = if a.factories.is_empty() {
        "on for no factory".to_owned()
    } else {
        format!("on for {}", a.factories.join(", "))
    };
    let release = match &a.release {
        Some(tag) => format!("release {tag}"),
        None => "no release run here".to_owned(),
    };
    let plugins = if let Some(fault) = &a.plugins_fault {
        format!("; plugins not known, the kept vouched set does not read: {fault}")
    } else if a.plugins.is_empty() {
        String::new()
    } else {
        let names: Vec<String> = a
            .plugins
            .iter()
            .map(|p| {
                if p.delivered {
                    format!("{} (delivered)", p.name)
                } else {
                    p.name.clone()
                }
            })
            .collect();
        format!("; plugins {}", names.join(", "))
    };
    let fault = a.fault.as_deref();
    let reached = match (a.reachable, fault) {
        (Some(true), None) => "reachable".to_owned(),
        (Some(true), Some(f)) => format!("reachable, its last ask {f}"),
        (Some(false), f) => format!("not reachable: {}", f.unwrap_or("no answer")),
        (None, Some(f)) => format!("reachable not known: {f}"),
        (None, None) => "reachable not known".to_owned(),
    };
    let list = match a.view_list_at {
        Some(at) => format!("view list {} old", ago(now - at)),
        None => "no view list read".to_owned(),
    };
    let door = match &a.door_fault {
        Some(why) => format!("; door shut: {why}"),
        None => String::new(),
    };
    format!(
        "{}: {on}; {release}{plugins}; {reached}; {list}{door}",
        a.name
    )
}

/// The view for a person, read at `now`: the same view `--json` prints.
/// With `usage`, the token totals are added below the pools in a block of
/// their own, laid out by `usage::render`; the view does not depend on them.
/// The parts' view lists, which the caller reads at the command edge, say
/// one line per entry at the foot.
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
            if let Some(a) = adapter_line(&f.adapter) {
                out.push(format!("  {:width$}  {a}", ""));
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
                    bounded::quoted(&h.text)
                ));
            }
            for a in &f.alerts {
                out.push(format!(
                    "  {:width$}  alert {} since {}: {}",
                    "",
                    a.kind.word(),
                    wire::stamp(a.since),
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
    if !s.view_lists.is_empty() {
        out.push("view lists:".to_owned());
        for e in &s.view_lists {
            let held = match e.views.len() {
                0 => "no views".to_owned(),
                1 => "1 view".to_owned(),
                n => format!("{n} views"),
            };
            let mut line = format!("  {}: {held}", e.part);
            if let Some(at) = e.at {
                line.push_str(&format!(", last read {}", wire::stamp(at)));
            }
            if let Some(fault) = &e.fault {
                line.push_str(&format!(", {fault}"));
            }
            out.push(line);
        }
    }
    if !s.annexes.is_empty() {
        out.push("annexes:".to_owned());
        for a in &s.annexes {
            out.push(format!("  {}", annex_line(a, now)));
        }
    }
    if let Some(totals) = usage {
        out.push(String::new());
        out.push(usage::render(totals, width));
    }
    out.join("\n")
}
