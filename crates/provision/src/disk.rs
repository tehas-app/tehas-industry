//! `industry disk guard --once`: read the host's disk, say what each line
//! calls for, and take the first step when it is on (issue #449). The first
//! step is the safe action, [`act`]: each factory runs its own cleaner,
//! `tehasbot clean`, which prunes its build cache and keeps its two newest
//! sandbox images by the factory's own rules (issue #828). Industry says
//! when; what goes is the factory's. The second, the hold, is the finding's
//! `hold` step, which the loop reads each turn through [`hold`]: while it is
//! on, or unknown, every factory gets a limit of 0. The guard itself sets no
//! limit.
//!
//! There is no third step. On a disk that runs low the factory stops a cycle
//! itself: tehas ends the cycle whose scratch is the largest at the cap
//! `disk` (`TEHAS_CYCLE_STOP_FREE`, `TEHAS_SCRATCH_MAX`), and starts none
//! while its disk is under `TEHAS_CYCLE_MIN_FREE`. Industry's part is to
//! clean the factory after such a stop (the owner's decision on #828): each
//! turn reads what ended since the last one with `tehas history --json
//! --after <cursor>`, and a work line at the cap `disk` owes its factory a
//! run of its cleaner, which [`act`] gives on the same turn, whatever the
//! prune step says. The guard that froze the cycle writing most (the pause
//! step) is gone; what an earlier guard froze is thawed by [`thaw`] and
//! forgotten.
//!
//! The hold stays because it is another job than the factory's stop. It
//! reads the file system of the Incus pool that every factory and every other
//! tenant on the host shares, and holds every factory at once; a factory's
//! own lines read only its own machine's disk.
//!
//! One turn reads:
//!
//! 1. The file system that holds the Incus storage pool, by `incus storage
//!    get <pool> source` and `df` of that path, not of `/`: a host whose pool
//!    is on its own disk fills that disk, not the root one.
//! 2. How much each factory holds of it, from Incus's state of its machine.
//!    A dir pool without project quotas does not know, and then the finding
//!    says the share is unknown rather than guessing it.
//! 3. What each running cycle writes, which names the writer. Each factory
//!    is asked `tehas api` once a turn, and the answer is kept for [`act`]
//!    and [`thaw`]. A factory that lists `cycle-writes` is asked `tehas disk
//!    --cycles --json` as its user, through the factory API: the containers
//!    `tehas-work-<issue>`, each with its issue, its writable layer and what
//!    it has written. One whose `tehas api` cannot be read, or does not list
//!    it, is asked nothing more: who writes there is unknown. Industry makes
//!    no Docker call inside a factory to read it (issue #1010).
//! 4. What ended in each factory since the last turn, by `tehas history
//!    --json --after <cursor>` when its `tehas api` lists `history`. The
//!    cursor is kept per factory in the finding. A factory with no cursor
//!    yet, as on the first turn, is read whole once, and only a stop that
//!    ended within [`ACT_AGAIN`] of the turn counts, so an upgrade does not
//!    clean for every stop of the factory's life.
//!
//! Then [`steps`], which is pure, says which step each line calls for, with
//! the last finding's steps for the hysteresis, and [`lines`] says it. The
//! finding is printed and written to `disk.json` in the state directory,
//! where the loop and the workshop read it. A finding carries its time, so a
//! stale one is told from a quiet host by [`Finding::fresh`].
//!
//! A reading that cannot be had is said as such and never read as room: the
//! steps of an unread disk are `unknown`, not `off`, and a factory whose
//! containers or writes could not be read has no writer, not a writer that
//! wrote nothing. A history that could not be read keeps its cursor, so the
//! next turn asks for the same lines again.
//!
//! The prune step's cleaner runs only when the step is on, never when it is
//! unknown. Every run of the cleaner goes only to a factory whose `tehas api`
//! lists the feature `clean`. It is bounded by [`STEP_TIMEOUT`] inside the
//! factory's machine and by [`STEP_BOUND`] on the `incus` call that carries
//! it, not by the bound on a question. A run that fails is said, and the next
//! factory still cleans. A clean owed for a stop that fails is tried again no
//! sooner than [`ACT_AGAIN`] later.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use settings::{Disk, DiskLine, Settings};
pub use wire::disk::{Frozen, Fs, Hold, State};

use factory_api::{
    Api, CAP_DISK, CLEAN, CYCLE_WRITES, CycleKind, Cycles, DiskCycles, FREEZE, Freeze, HISTORY,
    History,
};

use crate::backend::{Incus, Output};
use crate::create::Runner;

/// The finding, in the guard's state directory.
pub const FINDING: &str = "disk.json";

/// A finding older than this is stale: the timer runs every minute, so five
/// missed turns is a guard that has stopped, not a quiet host.
pub const STALE_AFTER: i64 = 300;

/// What `timeout` gives one run of a factory's cleaner inside its machine. A
/// prune of a build cache of tens of GiB, or the removal of an image of many
/// layers, on a disk that is nearly full, takes minutes, not the seconds a
/// question gets.
pub const STEP_TIMEOUT: Duration = Duration::from_secs(1500);

/// How long `timeout` waits after [`STEP_TIMEOUT`] before it kills a command
/// that ignored the TERM.
pub const STEP_KILL_AFTER: Duration = Duration::from_secs(30);

/// Industry's own bound on the `incus` call that carries one action: past
/// [`STEP_TIMEOUT`] and [`STEP_KILL_AFTER`], with room for the transport, so
/// the clock inside the machine ends the command first and says so. A wedged
/// daemon that never answers is ended by this one.
pub const STEP_BOUND: Duration = Duration::from_secs(1800);

/// The cleaner runs again no sooner than this while the prune step stays on.
/// The timer runs every minute, and a disk another tenant fills stays over the
/// line however often the factories clean. A clean owed for a stop that failed
/// waits this long too, and a factory read with no cursor counts the stops of
/// this window.
pub const ACT_AGAIN: i64 = 3600;

/// What `tehas disk --cycles --json` is given. tehas bounds each of its own
/// calls by `TEHAS_DISK_WAIT`, 10 s unless set: up to four `df` and three
/// Docker calls, 70 s at worst, with room for the transport.
pub const CYCLES_BOUND: Duration = Duration::from_secs(90);

/// The two steps, each as its lines call it. A finding written before #828
/// also has `pause`, which is read past.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Steps {
    pub prune: State,
    pub hold: State,
}

/// One step at one reading. It fires above its line or under its floor,
/// whichever comes first. Once on, it stays on until the disk is at or under
/// its undo line and the free bytes are back over the floor by the same
/// margin, the undo line's points of the disk, so a cycle writing near a line
/// does not switch the step every minute. A step that was unknown keeps the
/// undo-line rule too: it may have been on, and a turn that could not read
/// the disk must not lift it early.
pub fn step(line: &DiskLine, fs: &Fs, was: State) -> State {
    let percent = fs.percent();
    if percent > line.above || fs.free < line.free_bytes {
        return State::On;
    }
    if was == State::Off {
        return State::Off;
    }
    let margin = u64::try_from(u128::from(fs.total) * u128::from(line.above - line.undo) / 100)
        .unwrap_or(u64::MAX);
    let room = fs.free >= line.free_bytes.saturating_add(margin);
    if percent <= line.undo && room {
        State::Off
    } else {
        State::On
    }
}

/// Every step at one reading, against the last finding's. No reading, no
/// answer: each step is unknown. No last finding at all, as on the first
/// turn, starts each step from off.
pub fn steps(disk: &Disk, fs: Option<&Fs>, was: Option<&Steps>) -> Steps {
    let Some(fs) = fs else {
        return Steps {
            prune: State::Unknown,
            hold: State::Unknown,
        };
    };
    let was = was.copied().unwrap_or(Steps {
        prune: State::Off,
        hold: State::Off,
    });
    Steps {
        prune: step(&disk.prune, fs, was.prune),
        hold: step(&disk.hold, fs, was.hold),
    }
}

/// One running container in a factory's machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Container {
    pub name: String,
    /// Its writable layer, or None when it could not be read. A finding
    /// written before #828 has a bare number here.
    #[serde(default)]
    pub size: Option<u64>,
    /// What it has written since it started. None when it was not named or
    /// could not be read.
    pub written: Option<u64>,
    /// The cycle's issue, as tehas names it. None only in a finding an
    /// earlier guard wrote, which read Docker itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<u64>,
    /// Why tehas could not read a figure of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// How a factory's containers were read this turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    /// `tehas disk --cycles --json`, through the factory API.
    Cycles,
    /// Nothing: its `tehas api` could not be read, so it was asked nothing
    /// more.
    Api,
    /// Nothing: its `tehas api` does not list `cycle-writes`.
    Feature,
    /// An earlier guard's own read of Docker, read back from a finding
    /// written before #1010, or before #828 with no `via` at all.
    #[default]
    #[serde(other)]
    Earlier,
}

/// What `tehas api --json` answered a factory this turn, kept for [`act`]
/// and [`guard`] so each factory is asked once a turn. It is not written to
/// `disk.json` and not compared: a finding read back is the same finding,
/// and one read back asks again.
#[derive(Clone, Debug, Default)]
pub struct Asked(Option<Result<Api, String>>);

impl PartialEq for Asked {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Asked {}

/// What one factory holds, as read this turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Factory {
    pub name: String,
    /// Bytes its machine holds of the pool, when Incus knows.
    pub held: Option<u64>,
    pub containers: Vec<Container>,
    /// Whether tehas listed the cycles. Without it they are not known, so
    /// neither is who writes, which is not the same as nobody writing.
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub via: Via,
    #[serde(skip)]
    pub api: Asked,
}

impl Factory {
    /// What could not be read of who writes in this factory, or None when
    /// all of it was read.
    fn writers_unread(&self) -> Option<String> {
        match self.via {
            Via::Earlier => Some("an earlier guard read it".to_owned()),
            Via::Api => Some("its tehas api could not be read, so it was asked nothing".to_owned()),
            Via::Feature => Some(format!(
                "its tehas api does not list {CYCLE_WRITES:?}, so it was asked nothing"
            )),
            Via::Cycles if !self.read => Some("tehas disk --cycles could not be read".to_owned()),
            Via::Cycles => {
                let unread: Vec<String> = self
                    .containers
                    .iter()
                    .filter(|c| c.written.is_none())
                    .map(|c| {
                        let what = match c.issue {
                            Some(n) => format!("#{n} ({})", c.name),
                            None => c.name.clone(),
                        };
                        match &c.why {
                            Some(why) => format!("what {what} wrote could not be read: {why}"),
                            None => format!("what {what} wrote could not be read"),
                        }
                    })
                    .collect();
                (!unread.is_empty()).then(|| unread.join("; "))
            }
        }
    }

    /// Whether this factory's top writer can be named: every cycle's writes
    /// must be known, since the unknown one may be the top one.
    fn writers_known(&self) -> bool {
        self.via == Via::Cycles && self.read && self.containers.iter().all(|c| c.written.is_some())
    }
}

/// The container that wrote most since the last reading.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Writer {
    pub factory: String,
    pub container: String,
    pub written: u64,
    /// The time of the reading it is counted from, or None when the
    /// container was not in the last one and the count is since it started.
    pub since: Option<i64>,
    /// The cycle's issue, as tehas named it. None only in a finding an
    /// earlier guard wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<u64>,
}

/// What one turn read, and what each line calls for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Unix time of the turn.
    pub at: i64,
    pub pool: String,
    /// The pool's file system, or None when it could not be read.
    pub fs: Option<Fs>,
    pub steps: Steps,
    pub factories: Vec<Factory>,
    pub writer: Option<Writer>,
    /// Everything that could not be read, one line each. Empty when the
    /// whole host answered.
    pub unread: Vec<String>,
    /// What [`act`] did this turn, one entry per factory.
    #[serde(default)]
    pub actions: Vec<Action>,
    /// Unix time of the last turn that acted, this one or one before it.
    #[serde(default)]
    pub acted: Option<i64>,
    /// The cycles an earlier guard froze, before #828, and this one has not
    /// yet thawed, carried from turn to turn. Only these are ever thawed.
    #[serde(default)]
    pub frozen: Vec<Frozen>,
    /// What [`thaw`] did this turn, one entry per thaw. A finding of an
    /// earlier guard may hold its freezes too.
    #[serde(default)]
    pub freezes: Vec<Freezing>,
    /// Each factory's `tehas history` cursor: where the next turn reads what
    /// ended from. Carried from turn to turn.
    #[serde(default)]
    pub cursors: BTreeMap<String, String>,
    /// The cycles this turn read as stopped by their factory for its disk.
    #[serde(default)]
    pub stops: Vec<Stop>,
    /// The factories a stop owes a run of the cleaner, carried until one is
    /// done.
    #[serde(default)]
    pub owed: Vec<Owed>,
    /// The finding said, one line each.
    pub lines: Vec<String>,
}

/// A cycle its factory stopped at the cap `disk`, as `tehas history` gave it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stop {
    pub factory: String,
    pub issue: u64,
    /// Unix time it ended, when the line said.
    pub ended: Option<i64>,
}

/// A factory that owes a run of its cleaner after a stop for its disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owed {
    pub factory: String,
    /// Unix time of the turn that read the first stop owed.
    pub since: i64,
    /// Unix time of the last run that failed, if one did.
    pub tried: Option<i64>,
}

impl Owed {
    /// Whether a run is due at `at`: never tried, or the last failure is
    /// [`ACT_AGAIN`] old.
    pub fn ready(&self, at: i64) -> bool {
        self.tried.is_none_or(|t| at.saturating_sub(t) >= ACT_AGAIN)
    }
}

/// The safe action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Act {
    /// `tehasbot clean` as the factory's user: the factory's own cleaner,
    /// which prunes its build cache and keeps its two newest sandbox images
    /// by its own rules (tehas host/docs/api.md, "tehasbot clean"), for the
    /// prune step.
    Clean,
    /// The same cleaner, owed by a cycle the factory stopped for its disk.
    #[serde(rename = "clean-after-stop")]
    AfterStop,
    /// An action a guard before #828 took itself, a prune or an image
    /// removal, read back from a finding it wrote.
    #[serde(other)]
    Earlier,
}

/// How one action ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "state", content = "line")]
pub enum Outcome {
    Done(String),
    Failed(String),
    /// It did not run, because something before it failed or could not be
    /// read.
    NotRun(String),
}

/// One action on one factory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    pub factory: String,
    pub act: Act,
    pub outcome: Outcome,
}

impl Action {
    pub fn ok(&self) -> bool {
        matches!(self.outcome, Outcome::Done(_))
    }
}

/// Freeze or thaw. This guard only thaws; a finding an earlier guard wrote
/// holds its freezes too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hand {
    Freeze,
    Thaw,
}

/// One freeze or thaw, and how it ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Freezing {
    pub factory: String,
    pub container: String,
    /// The cycle's issue. None only in a finding an earlier guard wrote,
    /// for a writer that was not a cycle's.
    pub issue: Option<u64>,
    pub hand: Hand,
    pub outcome: Outcome,
}

/// Whether the cycle `f` names has ended: its factory's listing of
/// containers was read this turn and no longer names it. Pure.
pub fn ended(f: &Frozen, factories: &[Factory]) -> bool {
    factories.iter().any(|x| {
        x.name == f.factory && x.read && !x.containers.iter().any(|c| c.issue == Some(f.issue))
    })
}

/// One freeze or thaw in a line.
pub fn freeze_line(f: &Freezing) -> String {
    let hand = match f.hand {
        Hand::Freeze => "freeze",
        Hand::Thaw => "thaw",
    };
    let what = match f.issue {
        Some(n) => format!("#{n} ({})", f.container),
        None => f.container.clone(),
    };
    let (word, line) = match &f.outcome {
        Outcome::Done(l) => ("done", l),
        Outcome::Failed(l) => ("failed", l),
        Outcome::NotRun(l) => ("not run", l),
    };
    format!("{}: {hand} {what}: {word}: {line}", f.factory)
}

impl Finding {
    /// Whether the finding is recent enough to stand for the host now.
    pub fn fresh(&self, now: i64) -> bool {
        now.saturating_sub(self.at) <= STALE_AFTER
    }
}

/// `df -Pk -- <source>`: the second line, `fs blocks used free use% mount`.
pub fn parse_df(source: &str, text: &str) -> Result<Fs, String> {
    let line = text
        .lines()
        .nth(1)
        .ok_or_else(|| "df printed no file system".to_owned())?;
    let words: Vec<&str> = line.split_whitespace().collect();
    let [_, blocks, _, free, _, mount @ ..] = words.as_slice() else {
        return Err(format!("df line not understood: {line:?}"));
    };
    let kib = |w: &str| w.parse::<u64>().ok().and_then(|n| n.checked_mul(1024));
    match (kib(blocks), kib(free), mount.is_empty()) {
        (Some(total), Some(free), false) => Ok(Fs {
            source: source.to_owned(),
            mount: mount.join(" "),
            total,
            free,
        }),
        _ => Err(format!("df line not understood: {line:?}")),
    }
}

/// `incus query /1.0/instances/<name>/state`: the root disk's usage, when
/// the pool reports one. A dir pool without project quotas does not.
pub fn parse_usage(text: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    v.get("disk")?.get("root")?.get("usage")?.as_u64()
}

/// The container that wrote most since `previous`, or since it started when
/// the last reading did not have it. Ties go to the name last in order, so one
/// reading gives one answer. Nothing that wrote is no writer, and a factory
/// whose top writer is unknown gives none.
pub fn writer(factories: &[Factory], previous: Option<&Finding>) -> Option<Writer> {
    let was = |factory: &str, container: &str| {
        let p = previous?;
        let f = p.factories.iter().find(|f| f.name == factory)?;
        let c = f.containers.iter().find(|c| c.name == container)?;
        Some((c.written?, p.at))
    };
    factories
        .iter()
        .filter(|f| f.writers_known())
        .flat_map(|f| f.containers.iter().map(move |c| (f, c)))
        .filter_map(|(f, c)| {
            let now = c.written?;
            let (written, since) = match was(&f.name, &c.name) {
                // Fewer bytes than last time: the container started again.
                Some((then, at)) if then <= now => (now - then, Some(at)),
                _ => (now, None),
            };
            (written > 0).then(|| Writer {
                factory: f.name.clone(),
                container: c.name.clone(),
                written,
                since,
                issue: c.issue,
            })
        })
        .max_by(|a, b| {
            (a.written, &a.factory, &a.container).cmp(&(b.written, &b.factory, &b.container))
        })
}

/// Bytes as a person reads them, in binary units.
pub fn human(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut n = b as f64;
    let mut unit = 0;
    while n >= 1024.0 && unit < UNITS.len() - 1 {
        n /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{b} B")
    } else {
        format!("{n:.1} {}", UNITS[unit])
    }
}

fn state_word(s: State) -> &'static str {
    match s {
        State::On => "on",
        State::Off => "off",
        State::Unknown => "unknown",
    }
}

/// The finding in lines, for the journal and the workshop. Pure: everything
/// it says is in `finding`.
pub fn lines(disk: &Disk, finding: &Finding) -> Vec<String> {
    let mut out = Vec::new();
    match &finding.fs {
        None => out.push(format!(
            "pool {}: the disk could not be read; every step is unknown, not off",
            finding.pool
        )),
        Some(fs) => out.push(format!(
            "pool {} on {} ({}): {}% in use, {} free of {}",
            finding.pool,
            fs.mount,
            fs.source,
            fs.percent(),
            human(fs.free),
            human(fs.total)
        )),
    }
    for (name, line, state) in [
        ("prune", &disk.prune, finding.steps.prune),
        ("hold", &disk.hold, finding.steps.hold),
    ] {
        out.push(format!(
            "{name}: {} (fires above {}% or under {} free, undone at {}%)",
            state_word(state),
            line.above,
            human(line.free_bytes),
            line.undo
        ));
    }
    if finding.steps.hold != State::Off {
        out.push(
            "the loop gives every factory a limit of 0 while the hold is on or unknown; \
             running cycles go on"
                .to_owned(),
        );
    }
    if let Some(fs) = &finding.fs {
        let unknown: Vec<&str> = finding
            .factories
            .iter()
            .filter(|f| f.held.is_none())
            .map(|f| f.name.as_str())
            .collect();
        if unknown.is_empty() {
            let held: u64 = finding.factories.iter().filter_map(|f| f.held).sum();
            let used = fs.used();
            out.push(format!(
                "the factories hold {} of the {} in use",
                human(held),
                human(used)
            ));
            if held.saturating_mul(2) < used {
                out.push(format!(
                    "most of the disk in use, {}, is held by tenants industry does not manage",
                    human(used - held)
                ));
            }
        } else {
            out.push(format!(
                "how much of the disk the factories hold is unknown: no usage for {}",
                unknown.join(", ")
            ));
        }
    }
    let blind: Vec<(&str, String)> = finding
        .factories
        .iter()
        .filter_map(|f| f.writers_unread().map(|what| (f.name.as_str(), what)))
        .collect();
    match &finding.writer {
        Some(w) => out.push(format!(
            "writing most: {}'s {}, {} {}",
            w.factory,
            w.container,
            human(w.written),
            if w.since.is_some() {
                "since the last reading"
            } else {
                "since it started"
            }
        )),
        None if blind.is_empty() => {
            out.push("no container wrote since the last reading".to_owned())
        }
        None => {}
    }
    for (name, what) in blind {
        out.push(format!("who writes is unknown in {name}: {what}"));
    }
    for f in &finding.factories {
        for c in f.containers.iter().filter(|c| c.size.is_none()) {
            let what = match c.issue {
                Some(n) => format!("#{n} ({})", c.name),
                None => c.name.clone(),
            };
            out.push(match &c.why {
                Some(why) => format!("{}: the writable layer of {what} is unknown: {why}", f.name),
                None => format!("{}: the writable layer of {what} is unknown", f.name),
            });
        }
    }
    for stop in &finding.stops {
        let when = stop
            .ended
            .map(|t| format!(" at {}", wire::stamp(t)))
            .unwrap_or_default();
        out.push(format!(
            "{}: #{} was stopped by its factory for its disk{when}",
            stop.factory, stop.issue
        ));
    }
    for o in finding.owed.iter().filter(|o| !o.ready(finding.at)) {
        if let Some(t) = o.tried {
            out.push(format!(
                "{}: the clean after a disk stop failed at {}; it is tried again {} s after",
                o.factory,
                wire::stamp(t),
                ACT_AGAIN
            ));
        }
    }
    out.extend(finding.frozen.iter().map(Frozen::line));
    out.extend(
        finding
            .unread
            .iter()
            .map(|u| format!("could not read: {u}")),
    );
    for a in &finding.actions {
        let act = match a.act {
            Act::Clean => "clean (tehasbot clean)",
            Act::AfterStop => "clean after a disk stop (tehasbot clean)",
            Act::Earlier => "an earlier guard's action",
        };
        let (word, line) = match &a.outcome {
            Outcome::Done(l) => ("done", l),
            Outcome::Failed(l) => ("failed", l),
            Outcome::NotRun(l) => ("not run", l),
        };
        out.push(format!("{}: {act}: {word}: {line}", a.factory));
    }
    out.extend(finding.freezes.iter().map(freeze_line));
    out
}

/// Ask, and give back what it printed or why it could not be had.
fn ask<R: Runner>(r: &R, program: &str, args: &[String]) -> Result<String, String> {
    let out: Output = r
        .ask(program, args)
        .map_err(|e| format!("{program}: {e}"))?;
    if !out.ok() {
        return Err(out.failure());
    }
    String::from_utf8(out.stdout).map_err(|_| "not UTF-8".to_owned())
}

/// [`ask`] at `bound` rather than the bound on a question.
fn ask_within<R: Runner>(
    r: &R,
    program: &str,
    args: &[String],
    bound: Duration,
) -> Result<String, String> {
    let out: Output = r
        .ask_within(program, args, bound)
        .map_err(|e| format!("{program}: {e}"))?;
    if !out.ok() {
        return Err(out.failure());
    }
    String::from_utf8(out.stdout).map_err(|_| "not UTF-8".to_owned())
}

fn strings(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

/// The pool's file system: its source, then `df` of it.
fn read_fs<R: Runner>(r: &R, pool: &str) -> Result<Fs, String> {
    let source = ask(r, "incus", &strings(&["storage", "get", pool, "source"]))
        .map_err(|e| format!("incus storage get {pool} source: {e}"))?;
    let source = source.trim();
    if source.is_empty() {
        return Err(format!("incus storage get {pool} source: no path"));
    }
    let text =
        ask(r, "df", &strings(&["-Pk", "--", source])).map_err(|e| format!("df {source}: {e}"))?;
    parse_df(source, &text)
}

/// One factory's machine, read as its user. Every failure is put in `unread`.
fn read_factory<R: Runner>(r: &R, incus: &Incus, name: &str, unread: &mut Vec<String>) -> Factory {
    let query = format!("/1.0/instances/{name}/state");
    let held = match ask(r, "incus", &strings(&["query", &query])) {
        Ok(text) => parse_usage(&text),
        Err(e) => {
            unread.push(format!("{name}: its machine's state: {e}"));
            None
        }
    };
    let api = api_of(r, incus, name);
    let mut f = Factory {
        name: name.to_owned(),
        held,
        containers: Vec::new(),
        read: false,
        via: Via::Api,
        api: Asked(Some(api.clone())),
    };
    match has(&api, CYCLE_WRITES) {
        Ok(()) => {
            f.via = Via::Cycles;
            read_cycles(r, incus, &mut f, unread);
        }
        Err((true, e)) => unread.push(format!("{name}: {e}")),
        Err((false, e)) => {
            f.via = Via::Feature;
            unread.push(format!("{name}: {e}"));
        }
    }
    f
}

/// What each running cycle writes, by `tehas disk --cycles --json` at
/// [`CYCLES_BOUND`]. An answer that is unreadable, or does not parse, reads
/// nothing.
fn read_cycles<R: Runner>(r: &R, incus: &Incus, f: &mut Factory, unread: &mut Vec<String>) {
    let args = factory_api::disk_cycles_args();
    let shown = format!("tehas {}", args.join(" "));
    let answer = ask_within(r, "incus", &incus.args(&f.name, &args), CYCLES_BOUND)
        .map_err(|e| format!("{shown}: {e}"))
        .and_then(|t| DiskCycles::parse(&t).map_err(|e| format!("{shown}: {e}")));
    match answer.map(|d| d.cycles) {
        Ok(Cycles::Read(list)) => {
            f.containers = list
                .into_iter()
                .map(|c| Container {
                    name: c.container,
                    size: c.writable_bytes,
                    written: c.block_written_bytes,
                    issue: Some(c.issue),
                    why: c.why,
                })
                .collect();
            f.read = true;
        }
        Ok(Cycles::Unreadable { why }) => {
            unread.push(format!(
                "{}: {shown}: the cycles are unreadable: {why}",
                f.name
            ));
        }
        // A state industry does not know says nothing of who writes.
        Ok(Cycles::Unknown { state }) => {
            unread.push(format!(
                "{}: {shown}: the cycles are in a state industry does not know: {state:?}",
                f.name
            ));
        }
        Ok(_) => unread.push(format!(
            "{}: {shown}: the cycles are in a state industry does not know",
            f.name
        )),
        Err(e) => unread.push(format!("{}: {e}", f.name)),
    }
}

/// The stops for the disk in one answer of `tehas history`: work lines at
/// the cap `disk`. With no cursor the answer is the factory's whole history,
/// and only a stop that ended within [`ACT_AGAIN`] of `at` counts. Pure.
pub fn disk_stops(factory: &str, h: &History, had_cursor: bool, at: i64) -> Vec<Stop> {
    h.cycles
        .iter()
        .filter(|c| c.kind == CycleKind::Work && c.cap.as_deref() == Some(CAP_DISK))
        .map(|c| Stop {
            factory: factory.to_owned(),
            issue: c.issue,
            ended: c.ended.map(|t| t.timestamp()),
        })
        .filter(|s| had_cursor || s.ended.is_some_and(|t| at.saturating_sub(t) <= ACT_AGAIN))
        .collect()
}

/// What ended in `f` since `cursor`, by `tehas history --json`, when its
/// `tehas api` lists `history`: its stops for the disk and the cursor to keep.
/// A read that fails is put in `unread` and keeps the cursor.
fn read_history<R: Runner>(
    r: &R,
    incus: &Incus,
    f: &Factory,
    cursor: Option<&String>,
    at: i64,
    unread: &mut Vec<String>,
) -> (Vec<Stop>, Option<String>) {
    let api = f
        .api
        .0
        .clone()
        .unwrap_or_else(|| Err("not asked".to_owned()));
    match has(&api, HISTORY) {
        Ok(()) => {}
        // An unreadable `tehas api` is already said by the read.
        Err((true, _)) => return (Vec::new(), cursor.cloned()),
        Err((false, e)) => {
            unread.push(format!("{}: {e}", f.name));
            return (Vec::new(), cursor.cloned());
        }
    }
    let args = match cursor {
        Some(c) => match factory_api::history_after(c) {
            Some(a) => a,
            None => {
                unread.push(format!(
                    "{}: the history cursor {c:?} is no cursor; it is read whole next turn",
                    f.name
                ));
                return (Vec::new(), None);
            }
        },
        None => factory_api::history_all(),
    };
    let shown = format!("tehas {}", args.join(" "));
    match tehas(r, incus, &f.name, &args)
        .and_then(|t| History::parse(&t).map_err(|e| format!("{shown}: {e}")))
    {
        Ok(h) => {
            let stops = disk_stops(&f.name, &h, cursor.is_some(), at);
            (stops, h.next.or_else(|| cursor.cloned()))
        }
        Err(e) => {
            unread.push(format!("{}: {e}", f.name));
            (Vec::new(), cursor.cloned())
        }
    }
}

/// The factories owed a clean after this turn's `stops`: what `was` owed,
/// with each factory that stopped and is not owed yet added at `at`. Pure.
pub fn owe(was: &[Owed], stops: &[Stop], at: i64) -> Vec<Owed> {
    let mut out = was.to_vec();
    for s in stops {
        if !out.iter().any(|o| o.factory == s.factory) {
            out.push(Owed {
                factory: s.factory.clone(),
                since: at,
                tried: None,
            });
        }
    }
    out
}

/// One turn: read the host and every factory, and make the finding. Nothing
/// here changes anything anywhere; `previous` is the last finding, for the
/// hysteresis and the writer's growth.
pub fn read<R: Runner>(r: &R, s: &Settings, at: i64, previous: Option<&Finding>) -> Finding {
    read_after(r, s, at, Ok(previous))
}

/// [`read`], after a last finding that may not have read. One that did not
/// read is said in the finding, and its steps count as unknown, not off: a
/// step that was on keeps its undo line. The writer starts over.
pub fn read_after<R: Runner>(
    r: &R,
    s: &Settings,
    at: i64,
    last: Result<Option<&Finding>, &str>,
) -> Finding {
    let settings::Backend::Incus { user, .. } = &s.backend;
    let incus = Incus { user: user.clone() };
    let mut unread = Vec::new();
    let lost = Steps {
        prune: State::Unknown,
        hold: State::Unknown,
    };
    let (previous, was) = match last {
        Ok(p) => (p, p.map(|p| p.steps)),
        Err(e) => {
            unread.push(format!(
                "the last finding: {e}; what an earlier guard froze is not known, so it is \
                 not thawed here: `tehas thaw <issue>` in the factory does it"
            ));
            (None, Some(lost))
        }
    };
    let fs = match read_fs(r, &s.disk.pool) {
        Ok(fs) => Some(fs),
        Err(e) => {
            unread.push(format!("pool {}: {e}", s.disk.pool));
            None
        }
    };
    let factories: Vec<Factory> = s
        .factories
        .keys()
        .map(|name| read_factory(r, &incus, name, &mut unread))
        .collect();
    let mut cursors = BTreeMap::new();
    let mut stops = Vec::new();
    for f in &factories {
        let was = previous.and_then(|p| p.cursors.get(&f.name));
        let (found, cursor) = read_history(r, &incus, f, was, at, &mut unread);
        stops.extend(found);
        if let Some(c) = cursor {
            cursors.insert(f.name.clone(), c);
        }
    }
    // A factory taken out of the settings owes nothing any more.
    let was_owed: Vec<Owed> = previous
        .map(|p| p.owed.clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|o| factories.iter().any(|f| f.name == o.factory))
        .collect();
    let owed = owe(&was_owed, &stops, at);
    let steps = steps(&s.disk, fs.as_ref(), was.as_ref());
    let writer = writer(&factories, previous);
    let mut finding = Finding {
        at,
        pool: s.disk.pool.clone(),
        fs,
        steps,
        factories,
        writer,
        unread,
        actions: Vec::new(),
        acted: previous.and_then(|p| p.acted),
        frozen: previous.map(|p| p.frozen.clone()).unwrap_or_default(),
        freezes: Vec::new(),
        cursors,
        stops,
        owed,
        lines: Vec::new(),
    };
    finding.lines = lines(&s.disk, &finding);
    finding
}

/// Whether this turn runs the cleaner: only when the prune step is on, and
/// not again within [`ACT_AGAIN`] of the last turn that did. Pure.
pub fn due(steps: &Steps, acted: Option<i64>, at: i64) -> bool {
    steps.prune == State::On && acted.is_none_or(|t| at.saturating_sub(t) >= ACT_AGAIN)
}

/// The arguments after `incus` for one action as the factory's user, with
/// `timeout` around it at [`STEP_TIMEOUT`].
pub fn step_args(incus: &Incus, factory: &str, cmd: &[&str]) -> Vec<String> {
    let kill = format!("--kill-after={}s", STEP_KILL_AFTER.as_secs());
    let limit = STEP_TIMEOUT.as_secs().to_string();
    let mut all = vec!["timeout", kill.as_str(), limit.as_str()];
    all.extend_from_slice(cmd);
    incus.command_args(factory, &all)
}

/// How `timeout` exits when it ended the command, by TERM or by KILL.
const TIMED_OUT: [i32; 2] = [124, 137];

/// How `tehasbot clean` exits when another run holds the cleaner's lock,
/// which changes nothing.
const CLEAN_HELD: i32 = 3;

/// One run of the factory's cleaner, bounded by [`STEP_BOUND`].
fn clean<R: Runner>(r: &R, incus: &Incus, factory: &str) -> Outcome {
    let cleaner = incus.cleaner(false);
    let cmd: Vec<&str> = cleaner.iter().map(String::as_str).collect();
    let shown = "tehasbot clean";
    let out = match r.ask_within("incus", &step_args(incus, factory, &cmd), STEP_BOUND) {
        Ok(out) => out,
        Err(e) => return Outcome::Failed(format!("{shown}: {e}")),
    };
    let last = String::from_utf8_lossy(&out.stdout)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_owned();
    match out.status {
        Some(0) if last.is_empty() => Outcome::Done("the cleaner said nothing".to_owned()),
        Some(0) => Outcome::Done(last),
        Some(CLEAN_HELD) => Outcome::Done(
            "another run of the factory's cleaner holds its lock, so this one changed nothing"
                .to_owned(),
        ),
        Some(c) if TIMED_OUT.contains(&c) => Outcome::Failed(format!(
            "{shown}: did not finish in {} s",
            STEP_TIMEOUT.as_secs()
        )),
        _ if last.is_empty() => Outcome::Failed(format!("{shown}: {}", out.failure())),
        _ => Outcome::Failed(format!("{shown}: {}: {last}", out.failure())),
    }
}

/// The safe action: every factory's own cleaner when [`due`], and the
/// cleaner of each factory a stop for its disk owes one whose run is
/// [`Owed::ready`], whatever the prune step says. Only a factory whose
/// `tehas api`, as the read asked it, lists `clean` is cleaned. One that does
/// not is said and left, and owes nothing more; one whose `tehas api` cannot
/// be read is a failure. Each factory has its own Docker, so one that fails
/// does not stop the next. Industry makes no Docker call here. Each run is put
/// in the finding, and the prune step's turn in `acted`. A run of a factory
/// that owes one, owed or the prune step's, settles what is owed when it is
/// done or cannot be; one that fails is tried again [`ACT_AGAIN`] later. Gives whether every run was done.
pub fn act<R: Runner>(r: &R, s: &Settings, finding: &mut Finding) -> bool {
    let all = due(&finding.steps, finding.acted, finding.at);
    let at = finding.at;
    let owed: Vec<String> = finding
        .owed
        .iter()
        .filter(|o| o.ready(at))
        .map(|o| o.factory.clone())
        .collect();
    if !all && owed.is_empty() {
        return true;
    }
    let settings::Backend::Incus { user, .. } = &s.backend;
    let incus = Incus { user: user.clone() };
    let mut ok = true;
    let mut actions = Vec::new();
    for f in &finding.factories {
        let after_stop = owed.contains(&f.name);
        if !all && !after_stop {
            continue;
        }
        let api = f
            .api
            .0
            .clone()
            .unwrap_or_else(|| api_of(r, &incus, &f.name));
        let outcome = match has(&api, CLEAN) {
            Ok(()) => clean(r, &incus, &f.name),
            Err((true, e)) => Outcome::Failed(e),
            Err((false, e)) => Outcome::NotRun(e),
        };
        ok &= !matches!(outcome, Outcome::Failed(_));
        // A clean of this factory settles what it owes, even one not yet
        // ready to be tried again, so a clean the prune step ran is not
        // run a second time later as owed.
        if finding.owed.iter().any(|o| o.factory == f.name) {
            let failed = matches!(outcome, Outcome::Failed(_));
            finding.owed.retain_mut(|o| {
                if o.factory != f.name {
                    return true;
                }
                o.tried = Some(at);
                failed
            });
        }
        actions.push(Action {
            factory: f.name.clone(),
            act: if after_stop && !all {
                Act::AfterStop
            } else {
                Act::Clean
            },
            outcome,
        });
    }
    if all {
        finding.acted = Some(at);
    }
    finding.actions = actions;
    finding.lines = lines(&s.disk, finding);
    ok
}

/// `tehas <args>` as the factory's user, at the bound on a question: its
/// output when it exited 0, or why not. tehas exits 1 when the request could
/// not be written, 64 on a bad argument and 78 without an instance.
fn tehas<R: Runner>(
    r: &R,
    incus: &Incus,
    factory: &str,
    args: &[String],
) -> Result<String, String> {
    let shown = format!("tehas {}", args.join(" "));
    ask(r, "incus", &incus.args(factory, args)).map_err(|e| format!("{shown}: {e}"))
}

/// `tehas api --json` as the factory's user, or the line that says why it
/// could not be read.
fn api_of<R: Runner>(r: &R, incus: &Incus, factory: &str) -> Result<Api, String> {
    let text = tehas(r, incus, factory, &factory_api::factory::api_args())?;
    Api::parse(&text).map_err(|e| format!("tehas api --json: {e}"))
}

/// Whether the factory's `tehas api` lists `feature`: Ok, or the line that
/// says why not and whether that is a failure to read (true) or a factory
/// without it.
fn has(api: &Result<Api, String>, feature: &str) -> Result<(), (bool, String)> {
    let api = api.as_ref().map_err(|e| (true, e.clone()))?;
    if api.has(feature) {
        Ok(())
    } else {
        Err((
            false,
            format!(
                "its tehas does not list the feature {feature:?} in tehas api, so it was not asked"
            ),
        ))
    }
}

/// `tehas thaw <issue> --json`, and its answer, which must be about the
/// issue asked.
fn thaw_call<R: Runner>(r: &R, incus: &Incus, factory: &str, issue: u64) -> Result<Freeze, String> {
    let args = factory_api::thaw_args(issue).ok_or_else(|| format!("#{issue} is no issue"))?;
    let shown = format!("tehas {}", args.join(" "));
    let text = tehas(r, incus, factory, &args)?;
    let reply = Freeze::parse(&text).map_err(|e| format!("{shown}: {e}"))?;
    if reply.issue != issue {
        return Err(format!("{shown}: it answered for #{}", reply.issue));
    }
    Ok(reply)
}

/// Thaw what an earlier guard froze, before the pause step was removed
/// (#828), as each factory's user with `tehas thaw`, and nothing else. Each
/// factory's `tehas api` is the one the read asked, or asked once here for a
/// factory the read did not ask; one that does not list `freeze` gets no
/// command and a line. A thaw drops the cycle from `frozen` only when tehas
/// answered that no freeze is asked. Anything else keeps it, for the next
/// turn to try again. Gives whether nothing failed.
pub fn thaw<R: Runner>(r: &R, s: &Settings, finding: &mut Finding) -> bool {
    if finding.frozen.is_empty() {
        return true;
    }
    let settings::Backend::Incus { user, .. } = &s.backend;
    let incus = Incus { user: user.clone() };
    let mut checked: BTreeMap<String, Result<(), (bool, String)>> = BTreeMap::new();
    let asked: BTreeMap<String, Result<Api, String>> = finding
        .factories
        .iter()
        .filter_map(|f| f.api.0.clone().map(|a| (f.name.clone(), a)))
        .collect();
    let mut ok = true;
    let mut out = Vec::new();
    for frozen in finding.frozen.clone() {
        let factory = frozen.factory.clone();
        let issue = frozen.issue;
        let can = checked
            .entry(factory.clone())
            .or_insert_with(|| {
                let api = asked
                    .get(&factory)
                    .cloned()
                    .unwrap_or_else(|| api_of(r, &incus, &factory));
                has(&api, FREEZE)
            })
            .clone();
        let outcome = match can {
            Err((true, e)) => {
                ok = false;
                Outcome::Failed(e)
            }
            Err((false, e)) => Outcome::NotRun(e),
            Ok(()) => match thaw_call(r, &incus, &factory, issue) {
                Err(e) => {
                    ok = false;
                    Outcome::Failed(e)
                }
                Ok(a) if a.asked => {
                    ok = false;
                    Outcome::Failed("tehas answered that the freeze is still asked".to_owned())
                }
                Ok(_) => {
                    finding
                        .frozen
                        .retain(|f| !(f.factory == factory && f.issue == issue));
                    Outcome::Done(if ended(&frozen, &finding.factories) {
                        "its cycle has ended, and the freeze with it".to_owned()
                    } else {
                        "thawed: the disk guard no longer freezes cycles".to_owned()
                    })
                }
            },
        };
        out.push(Freezing {
            factory,
            container: frozen.container.clone(),
            issue: Some(issue),
            hand: Hand::Thaw,
            outcome,
        });
    }
    finding.freezes = out;
    finding.lines = lines(&s.disk, finding);
    ok
}

/// The disk guard's state directory beside the loop's `--state`: the units
/// give each its own directory under one state directory, `loop` and `disk`.
pub fn dir_beside(loop_state: &Path) -> Option<std::path::PathBuf> {
    loop_state
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("disk"))
}

/// What the loop does with the last finding at `now`. Pure.
///
/// The hold step on, or unknown, holds: a disk that could not be read is not
/// room. A finding that does not read holds too. A stale finding holds
/// whatever it said, and says so: a guard that stopped reading cannot say
/// the disk has room now, so no new cycle starts until it reports again
/// (issue #1313). No finding at all, as on a host whose guard has not run,
/// holds nothing.
pub fn hold(last: Result<Option<&Finding>, &str>, now: i64) -> Hold {
    let f = match last {
        Err(e) => {
            return Hold {
                holding: true,
                why: format!(
                    "the disk guard's finding does not read ({e}), so no new cycle starts"
                ),
                at: None,
                stale: false,
                fs: None,
                frozen: Vec::new(),
                freezes: Vec::new(),
            };
        }
        Ok(None) => {
            return Hold {
                holding: false,
                why: "the disk guard has written no finding yet".to_owned(),
                at: None,
                stale: false,
                fs: None,
                frozen: Vec::new(),
                freezes: Vec::new(),
            };
        }
        Ok(Some(f)) => f,
    };
    let stale = !f.fresh(now);
    let (holding, mut why) = match (f.steps.hold, &f.fs) {
        (State::On, Some(fs)) => (
            true,
            format!(
                "the pool's disk is {}% in use with {} free, over the hold line",
                fs.percent(),
                human(fs.free)
            ),
        ),
        (State::On, None) => (true, "the disk guard holds".to_owned()),
        (State::Unknown, _) => (
            true,
            "the disk guard could not read the pool's disk, so no new cycle starts".to_owned(),
        ),
        (State::Off, _) => (false, "the pool's disk is under the hold line".to_owned()),
    };
    if stale {
        why = format!(
            "{why}, as the disk guard last read it {} s ago: it may have stopped, \
             so no new cycle starts until it reports again",
            now.saturating_sub(f.at)
        );
    }
    Hold {
        holding: holding || stale,
        why,
        at: Some(f.at),
        stale,
        fs: f.fs.clone(),
        frozen: f.frozen.clone(),
        freezes: f.freezes.iter().map(freeze_line).collect(),
    }
}

/// The hold at `now`, from the finding beside the loop's `loop_state`
/// (`dir_beside`), which the loop's caller passes into each turn. A
/// directory that cannot be found is a finding that does not read, which
/// holds.
pub fn hold_beside(loop_state: &Path, now: i64) -> Hold {
    let loaded = dir_beside(loop_state)
        .ok_or_else(|| format!("{}: no state directory above it", loop_state.display()))
        .and_then(|dir| load(&dir));
    hold(
        loaded.as_ref().map(Option::as_ref).map_err(String::as_str),
        now,
    )
}

/// The last finding, or None when there is none.
pub fn load(dir: &Path) -> Result<Option<Finding>, String> {
    let path = dir.join(FINDING);
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Write the finding whole, or not at all.
pub fn save(dir: &Path, finding: &Finding) -> std::io::Result<()> {
    let text = serde_json::to_vec_pretty(finding).map_err(std::io::Error::other)?;
    settings::write_atomic(&dir.join(FINDING), &text, 0o666)
}
