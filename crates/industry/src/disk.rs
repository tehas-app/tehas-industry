//! `industry disk guard --once`: read the host's disk, say what each line
//! calls for, and take the first step when it is on (issue #449, parts 1 to
//! 3). The first step is the safe action, [`act`]: each factory runs its own
//! cleaner, `tehasbot clean`, which prunes its build cache and keeps its two
//! newest sandbox images by the factory's own rules (issue #828). Industry
//! says when; what goes is the factory's. The second, the hold,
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
//! 3. What each running cycle writes, which names the writer. Each factory
//!    is asked `tehas api` once a turn, and the answer is kept for [`act`]
//!    and [`guard`]. A factory that lists `cycle-writes` is asked `tehas disk
//!    --cycles --json` as its user, through the factory API: the containers
//!    `tehas-work-<issue>`, each with its issue, its writable layer and what
//!    it has written. One that does not, tehas v0.25.1 to v0.27.x, is still
//!    read with `docker ps --size` and `docker stats` inside its machine,
//!    until the supported range starts at v0.28.0 (issue #1010). A factory
//!    whose `tehas api` cannot be read is asked nothing more: it is unread,
//!    with no fallback to Docker.
//!
//! Then [`steps`], which is pure, says which step each line calls for, with
//! the last finding's steps for the hysteresis, and [`lines`] says it. The
//! finding is printed and written to `disk.json` in the state directory,
//! where the later parts and the workshop read it. A finding carries its
//! time, so a stale one is told from a quiet host by [`Finding::fresh`].
//!
//! A reading that cannot be had is said as such and never read as room: the
//! steps of an unread disk are `unknown`, not `off`, and a factory whose
//! containers or writes could not be read has no writer, not a writer that
//! wrote nothing. On the `cycle-writes` path a cycle whose writes tehas could
//! not read leaves its factory's top writer unknown, so that factory names
//! none.
//!
//! [`moves`], which is pure, says what to freeze and thaw. Only a writer that
//! is a cycle's is frozen: its issue comes from tehas's answer, or on the
//! Docker path from its container's name, [`cycle_issue`]. Any other writer,
//! or none known, freezes nothing. A pause step that is unknown keeps
//! what is frozen. A thaw goes only to what this guard froze, which each
//! finding carries to the next in `frozen`, as `acted` is carried.
//!
//! The cleaner runs only when the prune step is on, never when it is unknown,
//! and only in a factory whose `tehas api` lists the feature `clean`. It is
//! bounded by [`STEP_TIMEOUT`] inside the factory's machine and by
//! [`STEP_BOUND`] on the `incus` call that carries it, not by the bound on a
//! question. A run that fails is said, and the next factory still cleans.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use settings::{Disk, DiskLine, Settings};
pub use wire::disk::{Frozen, Fs, Hold, State};

use factory_api::{Api, CLEAN, CYCLE_WRITES, Cycles, DiskCycles, FREEZE, Freeze};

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
/// line however often the factories clean.
pub const ACT_AGAIN: i64 = 3600;

/// What `tehas disk --cycles --json` is given. tehas bounds each of its own
/// calls by `TEHAS_DISK_WAIT`, 10 s unless set: up to four `df` and three
/// Docker calls, 70 s at worst, with room for the transport.
pub const CYCLES_BOUND: Duration = Duration::from_secs(90);

/// How tehas names a cycle's Docker container: `tehas-work-<issue>`, read on
/// the Docker path only, where tehas gives no issue: `console/cycle/src/work.rs`
/// at v0.25.4, `format!("tehas-work-{n}")`. Goes with the Docker path, #1010.
pub const CYCLE_PREFIX: &str = "tehas-work-";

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
    /// Its writable layer, or None when it could not be read. A finding
    /// written before #828 has a bare number here.
    #[serde(default)]
    pub size: Option<u64>,
    /// What it has written since it started. None when it was not named or
    /// could not be read.
    pub written: Option<u64>,
    /// The cycle's issue, as tehas names it. None on the Docker path, where
    /// the container's name says it.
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
    /// `docker ps --size` and `docker stats` inside its machine, for a
    /// factory without `cycle-writes`. Goes with #1010. A finding written
    /// before #828 has no `via` and was read this way.
    #[default]
    Docker,
    /// `tehas disk --cycles --json`, through the factory API.
    Cycles,
    /// Nothing: its `tehas api` could not be read, so it was asked nothing
    /// more.
    Api,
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
    /// Whether the containers were listed. Without it they are not known,
    /// so neither is who writes, however the rest answered.
    pub ps_read: bool,
    /// Whether what each container wrote was read. Without it nothing is
    /// known of who writes, which is not the same as nobody writing.
    pub stats_read: bool,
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
            // The Docker wording goes with the Docker path, #1010.
            Via::Docker => match (self.ps_read, self.stats_read) {
                (true, true) => None,
                (false, true) => Some("docker ps could not be read".to_owned()),
                (true, false) => Some("docker stats could not be read".to_owned()),
                (false, false) => Some("docker ps and docker stats could not be read".to_owned()),
            },
            Via::Api => Some("its tehas api could not be read, so it was asked nothing".to_owned()),
            Via::Cycles if !(self.ps_read && self.stats_read) => {
                Some("tehas disk --cycles could not be read".to_owned())
            }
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

    /// Whether this factory's top writer can be named: on the cycles path
    /// every cycle's writes must be known, since the unknown one may be the
    /// top one. On the Docker path a container the stats did not name is
    /// left out, as it always was.
    fn writers_known(&self) -> bool {
        match self.via {
            Via::Docker => true,
            Via::Api => false,
            Via::Cycles => {
                self.ps_read
                    && self.stats_read
                    && self.containers.iter().all(|c| c.written.is_some())
            }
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
    /// The cycle's issue, as tehas named it. None on the Docker path.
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

/// The safe action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Act {
    /// `tehasbot clean` as the factory's user: the factory's own cleaner,
    /// which prunes its build cache and keeps its two newest sandbox images
    /// by its own rules (tehas host/docs/api.md, "tehasbot clean").
    Clean,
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
    /// container, so nothing is frozen. Only the Docker path sees such a
    /// container, so this goes with it, #1010.
    NotACycle { factory: String, container: String },
}

/// The issue of a cycle's container, by [`CYCLE_PREFIX`] and nothing else.
/// Any other name is no cycle's, and gives None. The Docker path's, #1010.
pub fn cycle_issue(container: &str) -> Option<u64> {
    let n = container.strip_prefix(CYCLE_PREFIX)?;
    if n.is_empty() || n.starts_with('0') || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    n.parse().ok()
}

/// What to freeze and thaw at one reading. Pure.
///
/// - A frozen cycle that its factory's listing of containers no longer
///   names has ended, and a freeze ends with its cycle: it is thawed, which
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
            x.name == f.factory
                && x.ps_read
                && !x.containers.iter().any(|c| match c.issue {
                    Some(n) => n == f.issue,
                    None => c.name == f.container,
                })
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
        match w.issue.or_else(|| cycle_issue(&w.container)) {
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
/// The Docker path's, #1010.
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
/// the first number is the container's own. The Docker path's, #1010.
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
/// no numbers for yet shows `--`, and has none here. The Docker path's,
/// #1010.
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
            Act::Clean => "clean (tehasbot clean)",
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
        ps_read: false,
        stats_read: false,
        via: Via::Api,
        api: Asked(Some(api.clone())),
    };
    match api {
        Err(e) => unread.push(format!("{name}: {e}")),
        Ok(a) if a.has(CYCLE_WRITES) => {
            f.via = Via::Cycles;
            read_cycles(r, incus, &mut f, unread);
        }
        Ok(_) => {
            f.via = Via::Docker;
            read_docker(r, incus, &mut f, unread);
        }
    }
    f
}

/// What each running cycle writes, by `tehas disk --cycles --json` at
/// [`CYCLES_BOUND`]. An answer that is unreadable, or does not parse, reads
/// nothing, and no Docker call is made in its place.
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
            f.ps_read = true;
            f.stats_read = true;
        }
        Ok(Cycles::Unreadable { why }) => {
            unread.push(format!(
                "{}: {shown}: the cycles are unreadable: {why}",
                f.name
            ));
        }
        Err(e) => unread.push(format!("{}: {e}", f.name)),
    }
}

/// `docker ps --size` and `docker stats` inside the machine, for a factory
/// whose tehas has no `cycle-writes`. Goes once the supported range starts
/// at v0.28.0, #1010.
fn read_docker<R: Runner>(r: &R, incus: &Incus, f: &mut Factory, unread: &mut Vec<String>) {
    let name = f.name.clone();
    let docker = |args: &[&str]| -> Result<String, String> {
        let mut cmd = vec!["docker"];
        cmd.extend_from_slice(args);
        ask(r, "incus", &incus.command_args(&name, &cmd))
    };
    f.ps_read = true;
    f.containers = match docker(&[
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
                size: Some(size),
                written: None,
                issue: None,
                why: None,
            })
            .collect(),
        Err(e) => {
            unread.push(format!("{name}: docker ps: {e}"));
            f.ps_read = false;
            Vec::new()
        }
    };
    f.stats_read = match docker(&[
        "stats",
        "--no-stream",
        "--no-trunc",
        "--format",
        "{{.Name}}\t{{.BlockIO}}",
    ])
    .and_then(|t| parse_stats(&t))
    {
        Ok(rows) => {
            for c in &mut f.containers {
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
    let home = incus.home();
    let env_home = format!("HOME={home}");
    let bin = format!("{home}/tehas/bin/tehasbot");
    // `runuser` keeps root's `HOME`, and the cleaner reads its settings from
    // under the factory user's.
    let cmd = ["env", env_home.as_str(), bin.as_str(), "clean"];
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

/// The safe action on every factory, when [`due`]: its own cleaner, in a
/// factory whose `tehas api`, as the read asked it, lists `clean`. One that does not is said and
/// left; one whose `tehas api` cannot be read is a failure. Each factory has
/// its own Docker, so one that fails does not stop the next. Industry makes
/// no Docker call here. Each run is put in the finding, and the turn's time
/// in `acted`. Gives whether every run that was due was done.
pub fn act<R: Runner>(r: &R, s: &Settings, finding: &mut Finding) -> bool {
    if !due(&finding.steps, finding.acted, finding.at) {
        return true;
    }
    let settings::Backend::Incus { user, .. } = &s.backend;
    let incus = Incus { user: user.clone() };
    let mut ok = true;
    let mut actions = Vec::new();
    for f in &finding.factories {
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
        actions.push(Action {
            factory: f.name.clone(),
            act: Act::Clean,
            outcome,
        });
    }
    finding.acted = Some(finding.at);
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
    let args = ["api", "--json"].map(str::to_owned);
    let text = tehas(r, incus, factory, &args)?;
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
/// `tehas freeze` and `tehas thaw`, and nothing else. Each factory's `tehas
/// api` is the one the read asked, or asked once here for a factory the read
/// did not ask; one that does not list `freeze` gets no command and a line. A freeze is recorded in the finding's `frozen` only when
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
    let asked: BTreeMap<String, Result<Api, String>> = finding
        .factories
        .iter()
        .filter_map(|f| f.api.0.clone().map(|a| (f.name.clone(), a)))
        .collect();
    let mut ok = true;
    let mut out = Vec::new();
    for m in planned {
        let (factory, container, issue, hand) = match &m {
            // Only the Docker path names a writer that is no cycle, #1010.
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
    let text = serde_json::to_vec_pretty(finding).map_err(std::io::Error::other)?;
    settings::write_atomic(&dir.join(FINDING), &text, 0o666)
}
