//! `industry disk guard --once`: read the host's disk and say what the guard
//! would do, part 1 of the host disk guard (issue #449). It reads and acts on
//! nothing: no prune, no hold, no pause, no limit. Later parts act on the
//! finding this leaves.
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

use std::path::Path;

use serde::{Deserialize, Serialize};
use settings::{Disk, DiskLine, Settings};

use crate::backend::{Incus, Output};
use crate::create::Runner;

/// The finding, in the guard's state directory.
pub const FINDING: &str = "disk.json";

/// A finding older than this is stale: the timer runs every minute, so five
/// missed turns is a guard that has stopped, not a quiet host.
pub const STALE_AFTER: i64 = 300;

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
    /// The finding said, one line each.
    pub lines: Vec<String>,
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
    out.extend(
        finding
            .unread
            .iter()
            .map(|u| format!("could not read: {u}")),
    );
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
            Vec::new()
        }
    };
    Factory {
        name: name.to_owned(),
        held,
        containers,
        images,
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
            unread.push(format!("the last finding: {e}"));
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
        lines: Vec::new(),
    };
    finding.lines = lines(&s.disk, &finding);
    finding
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
