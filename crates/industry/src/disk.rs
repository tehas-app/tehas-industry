//! `industry disk guard --once`: read the host's disk, say what each line
//! calls for, and take the first step when it is on (issue #449, parts 1 to
//! 3). The first step is the two safe actions, [`act`]: prune each factory's
//! build cache and keep its two newest sandbox images. The second, the hold,
//! is the finding's `hold` step, which the loop reads each turn through
//! [`hold`]: while it is on, or unknown, every factory gets a limit of 0. The
//! guard itself sets no limit. The third, the pause, is [`guard`]: while the
//! pause step is on it freezes the cycle that writes most with `tehas
//! freeze`, and once the step is off it thaws what it froze with `tehas
//! thaw`, both as the factory's user through the factory API. The cycle is
//! held, never stopped: no `docker pause`, `stop` or `kill` is run here.
//!
//! One turn reads:
//!
//! 1. The file system that holds the Incus storage pool, by `incus storage
//!    get <pool> source` and `df` of that path, not of `/`: a host whose pool
//!    is on its own disk fills that disk, not the root one.
//! 2. How much each factory holds of it, from Incus's state of its machine.
//!    A dir pool without project quotas does not know, and then the finding
//!    says the share is unknown rather than guessing it.
//! 3. Inside each factory's machine, as its user: `docker ps --size` (the
//!    containers and their writable layers), `docker stats` (what each wrote,
//!    which names the writer) and `docker images` (what a prune could free).
//!
//! Then [`steps`], which is pure, says which step each line calls for, with
//! the last finding's steps for the hysteresis, and [`lines`] says it. The
//! finding is printed and written to `disk.json` in the state directory,
//! where the later parts and the workshop read it. A finding carries its
//! time, so a stale one is told from a quiet host by [`Finding::fresh`].
//!
//! A reading that cannot be had is said as such and never read as room: the
//! steps of an unread disk are `unknown`, not `off`, and a factory whose
//! `docker ps` or `docker stats` failed has no writer, not a writer that wrote
//! nothing.
//!
//! [`moves`], which is pure, says what to freeze and thaw. Only a writer whose
//! container tehas names as a cycle's, [`cycle_issue`], is frozen; any other
//! writer, or none known, freezes nothing. A pause step that is unknown keeps
//! what is frozen. A thaw goes only to what this guard froze, which each
//! finding carries to the next in `frozen`, as `acted` is carried.
//!
//! An action runs only when the prune step is on, never when it is unknown.
//! Each is bounded by [`STEP_TIMEOUT`] inside the factory's machine and by
//! [`STEP_BOUND`] on the `incus` call that carries it, not by the bound on a
//! question. An action that fails is said, and what came after it in that
//! factory does not run. Work directories are not touched: removing those
//! needs a tehas command (`tehas clean --closed`) that does not exist yet.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use chrono::DateTime;

use serde::{Deserialize, Serialize};
use settings::{Disk, DiskLine, Settings};

use factory_api::{Api, FREEZE, Freeze};

use crate::backend::{Incus, Output};
use crate::create::Runner;

/// The finding, in the guard's state directory.
pub const FINDING: &str = "disk.json";

/// A finding older than this is stale: the timer runs every minute, so five
/// missed turns is a guard that has stopped, not a quiet host.
pub const STALE_AFTER: i64 = 300;

/// What `timeout` gives one action inside a factory's machine. A prune of a
/// build cache of tens of GiB, or the removal of an image of many layers, on
/// a disk that is nearly full, takes minutes, not the seconds a question gets.
pub const STEP_TIMEOUT: Duration = Duration::from_secs(1500);

/// How long `timeout` waits after [`STEP_TIMEOUT`] before it kills a command
/// that ignored the TERM.
pub const STEP_KILL_AFTER: Duration = Duration::from_secs(30);

/// Industry's own bound on the `incus` call that carries one action: past
/// [`STEP_TIMEOUT`] and [`STEP_KILL_AFTER`], with room for the transport, so
/// the clock inside the machine ends the command first and says so. A wedged
/// daemon that never answers is ended by this one.
pub const STEP_BOUND: Duration = Duration::from_secs(1800);

/// The actions run again no sooner than this while the prune step stays on.
/// The timer runs every minute, and a disk another tenant fills stays over the
/// line however often the factories prune.
pub const ACT_AGAIN: i64 = 3600;

/// The sandbox image's repository in a factory's Docker.
pub const SANDBOX: &str = "tehas/pi-rukas";

/// How many sandbox images a factory keeps: the current one and the one
/// before, to go back to.
pub const KEEP_IMAGES: usize = 2;

/// How tehas names a cycle's Docker container: `tehas-work-<issue>`. The
/// factory API does not name containers, so this is read from tehas itself:
/// `console/cycle/src/work.rs` at v0.25.4, `format!("tehas-work-{n}")`.
pub const CYCLE_PREFIX: &str = "tehas-work-";

/// The file system that holds the pool, as `df` read it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fs {
    /// The pool's source path, the one `df` was asked about.
    pub source: String,
    /// Where that file system is mounted.
    pub mount: String,
    pub total: u64,
    pub free: u64,
}

impl Fs {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }

    /// Percent in use, rounded up: a disk at 75.2% is above a 75% line. A
    /// file system that says it has no size reads as full.
    pub fn percent(&self) -> u8 {
        if self.total == 0 {
            return 100;
        }
        let p = (u128::from(self.used()) * 100).div_ceil(u128::from(self.total));
        u8::try_from(p.min(100)).unwrap_or(100)
    }
}

/// Where a step stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    On,
    Off,
    /// The disk could not be read, so nobody knows. Never taken as off.
    Unknown,
}

/// The three steps, each as its lines call it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Steps {
    pub prune: State,
    pub hold: State,
    pub pause: State,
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
            pause: State::Unknown,
        };
    };
    let was = was.copied().unwrap_or(Steps {
        prune: State::Off,
        hold: State::Off,
        pause: State::Off,
    });
    Steps {
        prune: step(&disk.prune, fs, was.prune),
        hold: step(&disk.hold, fs, was.hold),
        pause: step(&disk.pause, fs, was.pause),
    }
}

/// One running container in a factory's machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Container {
    pub name: String,
    /// Its writable layer, from `docker ps --size`.
    pub size: u64,
    /// What it has written since it started, from `docker stats`. None when
    /// the stats did not name it or could not be read.
    pub written: Option<u64>,
}

/// One image in a factory's machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Image {
    pub repository: String,
    pub tag: String,
    pub id: String,
    pub created: String,
    pub bytes: u64,
}

/// What one factory holds, as read this turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Factory {
    pub name: String,
    /// Bytes its machine holds of the pool, when Incus knows.
    pub held: Option<u64>,
    pub containers: Vec<Container>,
    pub images: Vec<Image>,
    /// Whether `docker images` answered. Without it no image is removed.
    #[serde(default)]
    pub images_read: bool,
    /// Whether `docker ps` answered. Without it the containers are not
    /// known, so neither is who writes, however `docker stats` answered.
    pub ps_read: bool,
    /// Whether `docker stats` answered. Without it nothing is known of who
    /// writes, which is not the same as nobody writing.
    pub stats_read: bool,
}

impl Factory {
    /// What could not be read of who writes in this factory, or None when
    /// both `docker ps` and `docker stats` answered.
    fn writers_unread(&self) -> Option<&'static str> {
        match (self.ps_read, self.stats_read) {
            (true, true) => None,
            (false, true) => Some("docker ps"),
            (true, false) => Some("docker stats"),
            (false, false) => Some("docker ps and docker stats"),
        }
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
    /// What [`act`] did this turn, one entry per factory and action.
    #[serde(default)]
    pub actions: Vec<Action>,
    /// Unix time of the last turn that acted, this one or one before it.
    #[serde(default)]
    pub acted: Option<i64>,
    /// The cycles this guard froze and has not thawed, carried from turn to
    /// turn. Only these are ever thawed.
    #[serde(default)]
    pub frozen: Vec<Frozen>,
    /// What [`guard`] did this turn, one entry per freeze or thaw.
    #[serde(default)]
    pub freezes: Vec<Freezing>,
    /// The finding said, one line each.
    pub lines: Vec<String>,
}

/// The two safe actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Act {
    /// `docker builder prune --all --force`: all the build cache no build is
    /// using. Docker makes it again on the next build.
    Prune,
    /// Remove every sandbox image but the [`KEEP_IMAGES`] newest and those in
    /// use, by tag.
    Images,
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

/// A cycle the guard froze.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frozen {
    pub factory: String,
    pub issue: u64,
    /// Its container, by which the guard sees the cycle has ended.
    pub container: String,
    /// Unix time of the turn that froze it.
    pub at: i64,
}

/// Freeze or thaw.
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
    /// The cycle's issue, or None when the container is not a cycle's.
    pub issue: Option<u64>,
    pub hand: Hand,
    pub outcome: Outcome,
}

/// What the pause step calls for, as [`moves`] says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// Freeze the writer's cycle.
    Freeze {
        factory: String,
        container: String,
        issue: u64,
    },
    /// Thaw a cycle this guard froze: the pause step is off, or `ended`, its
    /// container is gone and the thaw only tidies up.
    Thaw { frozen: Frozen, ended: bool },
    /// The pause step is on, but what writes most is not a cycle's
    /// container, so nothing is frozen.
    NotACycle { factory: String, container: String },
}

/// The issue of a cycle's container, by [`CYCLE_PREFIX`] and nothing else.
/// Any other name is no cycle's, and gives None.
pub fn cycle_issue(container: &str) -> Option<u64> {
    let n = container.strip_prefix(CYCLE_PREFIX)?;
    if n.is_empty() || n.starts_with('0') || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    n.parse().ok()
}

/// What to freeze and thaw at one reading. Pure.
///
/// - A frozen cycle whose container its factory's `docker ps` no longer
///   lists has ended, and a freeze ends with its cycle: it is thawed, which
///   tehas answers with nothing to do, and so forgotten.
/// - The pause step off thaws every cycle in `frozen`, and nothing else.
/// - The pause step on freezes the writer's cycle, when the writer is a
///   cycle's container and not frozen already. A writer that is no cycle's
///   is said and frozen not. No writer known freezes nothing.
/// - The pause step unknown keeps what is frozen and freezes nothing.
pub fn moves(
    pause: State,
    writer: Option<&Writer>,
    frozen: &[Frozen],
    factories: &[Factory],
) -> Vec<Move> {
    let ended = |f: &Frozen| {
        factories.iter().any(|x| {
            x.name == f.factory && x.ps_read && !x.containers.iter().any(|c| c.name == f.container)
        })
    };
    let mut out: Vec<Move> = frozen
        .iter()
        .filter_map(|f| {
            let ended = ended(f);
            (ended || pause == State::Off).then(|| Move::Thaw {
                frozen: f.clone(),
                ended,
            })
        })
        .collect();
    if pause == State::On
        && let Some(w) = writer
    {
        match cycle_issue(&w.container) {
            Some(issue)
                if !frozen
                    .iter()
                    .any(|f| f.factory == w.factory && f.issue == issue) =>
            {
                out.push(Move::Freeze {
                    factory: w.factory.clone(),
                    container: w.container.clone(),
                    issue,
                });
            }
            Some(_) => {}
            None => out.push(Move::NotACycle {
                factory: w.factory.clone(),
                container: w.container.clone(),
            }),
        }
    }
    out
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

/// One cycle the guard holds frozen, in a line.
pub fn frozen_line(f: &Frozen) -> String {
    format!(
        "{}: #{} ({}) is frozen by the disk guard since {}",
        f.factory,
        f.issue,
        f.container,
        crate::alerts::stamp(f.at)
    )
}

impl Finding {
    /// Whether the finding is recent enough to stand for the host now.
    pub fn fresh(&self, now: i64) -> bool {
        now.saturating_sub(self.at) <= STALE_AFTER
    }
}

/// A Docker size, such as `11.5GB`, `0B`, `512MiB` or `1.2kB`, in bytes.
/// Docker writes both decimal and binary units; anything else is no size.
pub fn bytes(text: &str) -> Option<u64> {
    let text = text.trim();
    let split = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let unit: u64 = match unit.trim() {
        "B" => 1,
        "kB" | "KB" => 1000,
        "MB" => 1000_u64.pow(2),
        "GB" => 1000_u64.pow(3),
        "TB" => 1000_u64.pow(4),
        "PB" => 1000_u64.pow(5),
        "KiB" => 1024,
        "MiB" => 1024_u64.pow(2),
        "GiB" => 1024_u64.pow(3),
        "TiB" => 1024_u64.pow(4),
        _ => return None,
    };
    let n: f64 = number.parse().ok()?;
    if !n.is_finite() || n < 0.0 {
        return None;
    }
    let b = (n * unit as f64).round();
    (b < u64::MAX as f64).then_some(b as u64)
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

/// `docker ps --size --format '{{.Names}}\t{{.Size}}'`: each running
/// container and its writable layer. The size reads `12MB (virtual 1.2GB)`;
/// the first number is the container's own.
pub fn parse_ps(text: &str) -> Result<Vec<(String, u64)>, String> {
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let parsed = line.split_once('\t').and_then(|(name, size)| {
            let own = size.split(" (").next()?;
            Some((name.trim().to_owned(), bytes(own)?))
        });
        match parsed {
            Some((name, size)) if !name.is_empty() => out.push((name, size)),
            _ => return Err(format!("docker ps line not understood: {line:?}")),
        }
    }
    Ok(out)
}

/// `docker stats --no-stream --format '{{.Name}}\t{{.BlockIO}}'`: what each
/// container wrote, the second of `read / written`. A container Docker has
/// no numbers for yet shows `--`, and has none here.
pub fn parse_stats(text: &str) -> Result<Vec<(String, Option<u64>)>, String> {
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let Some((name, io)) = line.split_once('\t') else {
            return Err(format!("docker stats line not understood: {line:?}"));
        };
        let name = name.trim();
        let written = match io.split_once('/') {
            Some((_, w)) if w.trim() == "--" => None,
            Some((_, w)) => match bytes(w) {
                Some(b) => Some(b),
                None => return Err(format!("docker stats line not understood: {line:?}")),
            },
            None if io.trim() == "--" => None,
            None => return Err(format!("docker stats line not understood: {line:?}")),
        };
        if name.is_empty() {
            return Err(format!("docker stats line not understood: {line:?}"));
        }
        out.push((name.to_owned(), written));
    }
    Ok(out)
}

/// `docker images --format
/// '{{.Repository}}\t{{.Tag}}\t{{.ID}}\t{{.CreatedAt}}\t{{.Size}}'`.
pub fn parse_images(text: &str) -> Result<Vec<Image>, String> {
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let words: Vec<&str> = line.split('\t').collect();
        let [repository, tag, id, created, size] = words.as_slice() else {
            return Err(format!("docker images line not understood: {line:?}"));
        };
        let Some(b) = bytes(size) else {
            return Err(format!("docker images line not understood: {line:?}"));
        };
        out.push(Image {
            repository: (*repository).to_owned(),
            tag: (*tag).to_owned(),
            id: (*id).to_owned(),
            created: (*created).to_owned(),
            bytes: b,
        });
    }
    Ok(out)
}

/// `incus query /1.0/instances/<name>/state`: the root disk's usage, when
/// the pool reports one. A dir pool without project quotas does not.
pub fn parse_usage(text: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    v.get("disk")?.get("root")?.get("usage")?.as_u64()
}

/// The container that wrote most since `previous`, or since it started when
/// the last reading did not have it. Ties go to the name last in order, so one
/// reading gives one answer. Nothing that wrote is no writer.
pub fn writer(factories: &[Factory], previous: Option<&Finding>) -> Option<Writer> {
    let was = |factory: &str, container: &str| {
        let p = previous?;
        let f = p.factories.iter().find(|f| f.name == factory)?;
        let c = f.containers.iter().find(|c| c.name == container)?;
        Some((c.written?, p.at))
    };
    factories
        .iter()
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
        ("pause", &disk.pause, finding.steps.pause),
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
    for f in &finding.factories {
        if !f.images.is_empty() {
            let b: u64 = f.images.iter().map(|i| i.bytes).sum();
            out.push(format!(
                "{}: {} images, {}",
                f.name,
                f.images.len(),
                human(b)
            ));
        }
    }
    let blind: Vec<(&str, &str)> = finding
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
        out.push(format!(
            "who writes is unknown in {name}: {what} could not be read"
        ));
    }
    match finding.steps.pause {
        State::On if finding.writer.is_none() => {
            out.push("pause: nothing is frozen: no writer is known".to_owned())
        }
        State::Unknown if !finding.frozen.is_empty() => out.push(
            "pause: the disk could not be read, so what the guard froze stays frozen".to_owned(),
        ),
        _ => {}
    }
    out.extend(finding.frozen.iter().map(frozen_line));
    out.extend(
        finding
            .unread
            .iter()
            .map(|u| format!("could not read: {u}")),
    );
    for a in &finding.actions {
        let act = match a.act {
            Act::Prune => "prune the build cache",
            Act::Images => "keep two sandbox images",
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
    let docker = |args: &[&str]| -> Result<String, String> {
        let mut cmd = vec!["docker"];
        cmd.extend_from_slice(args);
        ask(r, "incus", &incus.command_args(name, &cmd))
    };
    let mut ps_read = true;
    let mut containers: Vec<Container> = match docker(&[
        "ps",
        "--size",
        "--no-trunc",
        "--format",
        "{{.Names}}\t{{.Size}}",
    ])
    .and_then(|t| parse_ps(&t))
    {
        Ok(rows) => rows
            .into_iter()
            .map(|(name, size)| Container {
                name,
                size,
                written: None,
            })
            .collect(),
        Err(e) => {
            unread.push(format!("{name}: docker ps: {e}"));
            ps_read = false;
            Vec::new()
        }
    };
    let stats_read = match docker(&[
        "stats",
        "--no-stream",
        "--no-trunc",
        "--format",
        "{{.Name}}\t{{.BlockIO}}",
    ])
    .and_then(|t| parse_stats(&t))
    {
        Ok(rows) => {
            for c in &mut containers {
                c.written = rows
                    .iter()
                    .find(|(n, _)| *n == c.name)
                    .and_then(|(_, w)| *w);
            }
            true
        }
        Err(e) => {
            unread.push(format!("{name}: docker stats: {e}"));
            false
        }
    };
    let mut images_read = true;
    let images = match docker(&[
        "images",
        "--no-trunc",
        "--format",
        "{{.Repository}}\t{{.Tag}}\t{{.ID}}\t{{.CreatedAt}}\t{{.Size}}",
    ])
    .and_then(|t| parse_images(&t))
    {
        Ok(images) => images,
        Err(e) => {
            unread.push(format!("{name}: docker images: {e}"));
            images_read = false;
            Vec::new()
        }
    };
    Factory {
        name: name.to_owned(),
        held,
        containers,
        images,
        images_read,
        ps_read,
        stats_read,
    }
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
        pause: State::Unknown,
    };
    let (previous, was) = match last {
        Ok(p) => (p, p.map(|p| p.steps)),
        Err(e) => {
            unread.push(format!(
                "the last finding: {e}; what the guard froze before is not known, so it is \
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
        lines: Vec::new(),
    };
    finding.lines = lines(&s.disk, &finding);
    finding
}

/// Whether this turn takes the actions: only when the prune step is on, and
/// not again within [`ACT_AGAIN`] of the last turn that did. Pure.
pub fn due(steps: &Steps, acted: Option<i64>, at: i64) -> bool {
    steps.prune == State::On && acted.is_none_or(|t| at.saturating_sub(t) >= ACT_AGAIN)
}

/// Which sandbox tags to remove from one factory's `images`, given the ids
/// its containers, running or stopped, were made from. Pure.
///
/// Each image id of [`SANDBOX`] counts once, however many tags it has. The
/// [`KEEP_IMAGES`] newest stay, and so does any a container was made from or
/// a `uid` tag names, since that tag is the one tehas runs. Every tag of the
/// rest is given, by name, for `docker image rm` without force. An image whose
/// time does not read stops the whole answer: which are the newest is then a
/// guess.
pub fn removals(images: &[Image], held: &[String]) -> Result<Vec<String>, String> {
    let mut by_id: BTreeMap<&str, (i64, Vec<&str>)> = BTreeMap::new();
    for i in images.iter().filter(|i| i.repository == SANDBOX) {
        let created = created(&i.created).ok_or_else(|| {
            format!(
                "the time of {SANDBOX}:{} does not read: {:?}",
                i.tag, i.created
            )
        })?;
        let entry = by_id.entry(i.id.as_str()).or_insert((created, Vec::new()));
        if i.tag != "<none>" {
            entry.1.push(i.tag.as_str());
        }
    }
    let mut ids: Vec<(&str, i64, Vec<&str>)> = by_id
        .into_iter()
        .map(|(id, (t, tags))| (id, t, tags))
        .collect();
    ids.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(a.0)));
    let mut out = Vec::new();
    for (n, (id, _, tags)) in ids.iter().enumerate() {
        let kept = n < KEEP_IMAGES
            || held.iter().any(|h| h == id)
            || tags.iter().any(|t| t.starts_with("uid"));
        if !kept {
            out.extend(tags.iter().map(|t| format!("{SANDBOX}:{t}")));
        }
    }
    out.sort();
    Ok(out)
}

/// Docker's `CreatedAt`, such as `2026-11-04 10:00:00 +0000 UTC`, in Unix
/// time.
fn created(text: &str) -> Option<i64> {
    let words: Vec<&str> = text.split_whitespace().take(3).collect();
    DateTime::parse_from_str(&words.join(" "), "%Y-%m-%d %H:%M:%S %z")
        .ok()
        .map(|t| t.timestamp())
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

/// One action's command, bounded by [`STEP_BOUND`]: its last line, or why
/// it did not finish.
fn run_step<R: Runner>(
    r: &R,
    incus: &Incus,
    factory: &str,
    cmd: &[&str],
) -> Result<String, String> {
    let shown = cmd.join(" ");
    let out = r
        .ask_within("incus", &step_args(incus, factory, cmd), STEP_BOUND)
        .map_err(|e| format!("{shown}: {e}"))?;
    match out.status {
        Some(0) => Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim()
            .to_owned()),
        Some(c) if TIMED_OUT.contains(&c) => Err(format!(
            "{shown}: did not finish in {} s",
            STEP_TIMEOUT.as_secs()
        )),
        _ => Err(format!("{shown}: {}", out.failure())),
    }
}

/// The image ids the factory's containers, running or stopped, were made
/// from. Read at the bound on a question: it is a read.
fn images_held<R: Runner>(r: &R, incus: &Incus, factory: &str) -> Result<Vec<String>, String> {
    let ids = ask(
        r,
        "incus",
        &incus.command_args(factory, &["docker", "ps", "-aq", "--no-trunc"]),
    )
    .map_err(|e| format!("docker ps -aq: {e}"))?;
    let ids: Vec<&str> = ids.split_whitespace().collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut cmd = vec!["docker", "inspect", "--format", "{{.Image}}"];
    cmd.extend(ids.iter().copied());
    let text = ask(r, "incus", &incus.command_args(factory, &cmd))
        .map_err(|e| format!("docker inspect: {e}"))?;
    let held: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
    if held.len() != ids.len() {
        return Err(format!(
            "docker inspect named {} images for {} containers",
            held.len(),
            ids.len()
        ));
    }
    Ok(held)
}

/// Keep the two newest sandbox images of one factory.
fn keep_images<R: Runner>(r: &R, incus: &Incus, f: &Factory) -> Outcome {
    if !f.images_read {
        return Outcome::NotRun("docker images could not be read".to_owned());
    }
    let held = match images_held(r, incus, &f.name) {
        Ok(h) => h,
        Err(e) => return Outcome::Failed(format!("which images its containers use: {e}")),
    };
    let gone = match removals(&f.images, &held) {
        Ok(g) => g,
        Err(e) => return Outcome::Failed(e),
    };
    if gone.is_empty() {
        return Outcome::Done("no sandbox image to remove".to_owned());
    }
    let mut removed = Vec::new();
    for tag in &gone {
        if let Err(e) = run_step(r, incus, &f.name, &["docker", "image", "rm", tag]) {
            let before = if removed.is_empty() {
                String::new()
            } else {
                format!(" after removing {}", removed.join(", "))
            };
            return Outcome::Failed(format!("{e}{before}; the rest were left"));
        }
        removed.push(tag.as_str());
    }
    Outcome::Done(format!("removed {}", removed.join(", ")))
}

/// The two safe actions on every factory, when [`due`]: prune its build
/// cache, then keep its two newest sandbox images. A factory whose prune
/// failed has its images left alone, and the next factory is still pruned:
/// each has its own Docker. Nothing removes a work directory, a volume or a
/// container. Each action is put in the finding, and the turn's time in
/// `acted`. Gives whether every action that was due was done.
pub fn act<R: Runner>(r: &R, s: &Settings, finding: &mut Finding) -> bool {
    if !due(&finding.steps, finding.acted, finding.at) {
        return true;
    }
    let settings::Backend::Incus { user, .. } = &s.backend;
    let incus = Incus { user: user.clone() };
    let mut actions = Vec::new();
    for f in &finding.factories {
        let prune = match run_step(
            r,
            &incus,
            &f.name,
            &["docker", "builder", "prune", "--all", "--force"],
        ) {
            Ok(line) if line.is_empty() => Outcome::Done("docker said nothing".to_owned()),
            Ok(line) => Outcome::Done(line),
            Err(e) => Outcome::Failed(e),
        };
        let pruned = matches!(prune, Outcome::Done(_));
        actions.push(Action {
            factory: f.name.clone(),
            act: Act::Prune,
            outcome: prune,
        });
        let images = if pruned {
            keep_images(r, &incus, f)
        } else {
            Outcome::NotRun("the prune before it failed".to_owned())
        };
        actions.push(Action {
            factory: f.name.clone(),
            act: Act::Images,
            outcome: images,
        });
    }
    finding.acted = Some(finding.at);
    finding.actions = actions;
    finding.lines = lines(&s.disk, finding);
    finding.actions.iter().all(Action::ok)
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

/// Whether the factory has `tehas freeze`: Ok, or the line that says why
/// not and whether that is a failure to read (true) or a factory without it.
fn can_freeze<R: Runner>(r: &R, incus: &Incus, factory: &str) -> Result<(), (bool, String)> {
    let args = ["api", "--json"].map(str::to_owned);
    let text = tehas(r, incus, factory, &args).map_err(|e| (true, e))?;
    let api = Api::parse(&text).map_err(|e| (true, format!("tehas api --json: {e}")))?;
    if api.has(FREEZE) {
        Ok(())
    } else {
        Err((
            false,
            format!(
                "its tehas does not list the feature {FREEZE:?} in tehas api, so it was not asked"
            ),
        ))
    }
}

/// `tehas freeze <issue> --json` or `tehas thaw <issue> --json`, and its
/// answer, which must be about the issue asked.
fn freeze_call<R: Runner>(
    r: &R,
    incus: &Incus,
    factory: &str,
    hand: Hand,
    issue: u64,
) -> Result<Freeze, String> {
    let args = match hand {
        Hand::Freeze => factory_api::freeze_args(issue),
        Hand::Thaw => factory_api::thaw_args(issue),
    }
    .ok_or_else(|| format!("#{issue} is no issue"))?;
    let shown = format!("tehas {}", args.join(" "));
    let text = tehas(r, incus, factory, &args)?;
    let reply = Freeze::parse(&text).map_err(|e| format!("{shown}: {e}"))?;
    if reply.issue != issue {
        return Err(format!("{shown}: it answered for #{}", reply.issue));
    }
    Ok(reply)
}

/// The pause step's moves, as [`moves`] gives them, as each factory's user:
/// `tehas freeze` and `tehas thaw`, and nothing else. Each factory is first
/// asked `tehas api` once; one that does not list `freeze` gets no command
/// and a line. A freeze is recorded in the finding's `frozen` only when
/// tehas answered that a cycle runs and the freeze is asked; a thaw drops it
/// only when tehas answered that no freeze is asked. Anything else keeps
/// what was, for the next turn to try again. Gives whether nothing failed.
pub fn guard<R: Runner>(r: &R, s: &Settings, finding: &mut Finding) -> bool {
    let planned = moves(
        finding.steps.pause,
        finding.writer.as_ref(),
        &finding.frozen,
        &finding.factories,
    );
    if planned.is_empty() {
        return true;
    }
    let settings::Backend::Incus { user, .. } = &s.backend;
    let incus = Incus { user: user.clone() };
    let mut checked: BTreeMap<String, Result<(), (bool, String)>> = BTreeMap::new();
    let mut ok = true;
    let mut out = Vec::new();
    for m in planned {
        let (factory, container, issue, hand) = match &m {
            Move::NotACycle { factory, container } => {
                out.push(Freezing {
                    factory: factory.clone(),
                    container: container.clone(),
                    issue: None,
                    hand: Hand::Freeze,
                    outcome: Outcome::NotRun(format!(
                        "it writes most, but it is not a cycle's container ({CYCLE_PREFIX}<issue>), \
                         so nothing is frozen"
                    )),
                });
                continue;
            }
            Move::Freeze {
                factory,
                container,
                issue,
            } => (factory.clone(), container.clone(), *issue, Hand::Freeze),
            Move::Thaw { frozen, .. } => (
                frozen.factory.clone(),
                frozen.container.clone(),
                frozen.issue,
                Hand::Thaw,
            ),
        };
        let can = checked
            .entry(factory.clone())
            .or_insert_with(|| can_freeze(r, &incus, &factory))
            .clone();
        let outcome = match can {
            Err((true, e)) => {
                ok = false;
                Outcome::Failed(e)
            }
            Err((false, e)) => Outcome::NotRun(e),
            Ok(()) => match (freeze_call(r, &incus, &factory, hand, issue), hand) {
                (Err(e), _) => {
                    ok = false;
                    Outcome::Failed(e)
                }
                (Ok(a), Hand::Freeze) if !a.running => Outcome::Done(format!(
                    "no cycle of #{issue} is running, so nothing was frozen"
                )),
                (Ok(a), Hand::Freeze) if !a.asked => {
                    ok = false;
                    Outcome::Failed("tehas answered that no freeze is asked".to_owned())
                }
                (Ok(a), Hand::Freeze) => {
                    finding.frozen.push(Frozen {
                        factory: factory.clone(),
                        issue,
                        container: container.clone(),
                        at: finding.at,
                    });
                    Outcome::Done(if a.frozen {
                        "frozen".to_owned()
                    } else {
                        "asked: the cycle's watch pauses it on its next look".to_owned()
                    })
                }
                (Ok(a), Hand::Thaw) if a.asked => {
                    ok = false;
                    Outcome::Failed("tehas answered that the freeze is still asked".to_owned())
                }
                (Ok(_), Hand::Thaw) => {
                    finding
                        .frozen
                        .retain(|f| !(f.factory == factory && f.issue == issue));
                    let ended = matches!(m, Move::Thaw { ended: true, .. });
                    Outcome::Done(if ended {
                        "its cycle has ended, and the freeze with it".to_owned()
                    } else {
                        "thawed: the disk is back under the pause's undo line".to_owned()
                    })
                }
            },
        };
        out.push(Freezing {
            factory,
            container,
            issue: Some(issue),
            hand,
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

/// Whether the disk guard holds every factory, as the loop read it this
/// turn, and why. It goes to `status.json`, where `industry status` and the
/// workshop show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    /// Every factory gets a limit of 0. Running cycles go on.
    pub holding: bool,
    /// Why, in one line.
    pub why: String,
    /// When the finding read was made, or None when there was none to read.
    pub at: Option<i64>,
    /// The finding is older than [`STALE_AFTER`]: the guard may have stopped,
    /// so what it says is the disk as it last was, not as it is.
    pub stale: bool,
    /// The pool's file system as the finding read it, or None when it could
    /// not be read or there was no finding.
    pub fs: Option<Fs>,
    /// The cycles the guard holds frozen. Default, so a status written
    /// before the pause still reads.
    #[serde(default)]
    pub frozen: Vec<Frozen>,
    /// What the guard's last turn froze and thawed, one line each.
    #[serde(default)]
    pub freezes: Vec<String>,
    /// The finding's pause step, so the workshop can say it is on before
    /// anything is frozen. None with no finding to read. Default, so a status
    /// written before this existed still reads.
    #[serde(default)]
    pub pause: Option<State>,
}

/// What the loop does with the last finding at `now`. Pure.
///
/// The hold step on, or unknown, holds: a disk that could not be read is not
/// room. A finding that does not read holds too. A stale finding keeps what
/// it said, and says it is stale: a hold the guard set stays until the guard
/// reads the disk under its undo line, which is when it lifts on its own, and
/// a guard that stopped while the disk had room does not make room into a
/// hold. No finding at all, as on a host whose guard has not run, holds
/// nothing.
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
                pause: Some(State::Unknown),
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
                pause: None,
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
            "{why}, as the disk guard last read it {} s ago: it may have stopped",
            now.saturating_sub(f.at)
        );
    }
    Hold {
        holding,
        why,
        at: Some(f.at),
        stale,
        fs: f.fs.clone(),
        frozen: f.frozen.clone(),
        freezes: f.freezes.iter().map(freeze_line).collect(),
        pause: Some(f.steps.pause),
    }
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
    let tmp = dir.join(format!("{FINDING}.tmp"));
    let text = serde_json::to_vec_pretty(finding).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, dir.join(FINDING))
}
