//! `industry disk`: the host disk guard, one turn (issue #449).
//!
//! One timer on the host, every minute, that knows every factory and the one
//! file system they share (`[disk]` in industry.toml, and
//! [`crate::guard`] for the decision). Each turn does four things, in this
//! order:
//!
//! 1. Read the host's own disk: `df -P` of `/`, and of Docker's root when that
//!    is another file system. The host's numbers, not a factory's: the
//!    factories, pi-rukas and foreman share one dir pool with no quota
//!    between them.
//! 2. Read each factory's running cycles through its factory API: which run,
//!    on what issue. The container of each is the machine's own name for the
//!    cycle, and its bytes are what Docker says its processes hold.
//! 3. Ask [`crate::guard::plan`], which is pure, what to do.
//! 4. Do it: prune what the host can make again, tell the loop to hold every
//!    factory, pause one cycle's container, and undo each of those on its own
//!    when the disk comes back under its line.
//!
//! What it decided is kept in its state directory in `held.json`, and the
//! finding it leaves for `industry status` and foreman in `disk.json` beside
//! it: see [`Finding`] and [`crate::status`].
//!
//! Nothing here stops a running cycle (AGENTS.md rule 3): the pause freezes a
//! container and is reversible, and nothing removes a container or its work.
//! The tehas verb that removes closed issues' work dirs is the factory's own
//! decision about whose lock is held; industry only asks.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use settings::Settings;

use crate::backend::{
    GUARD_TIMEOUT, Output, as_factory_user, as_root, as_root_step, first_meaningful,
};
use crate::create::Runner;
use crate::guard::{self, Cycle, Held, Plan, Reading};

/// The lock that lets only one guard turn run at a time.
pub const LOCK: &str = "disk.lock";
/// What the guard keeps between turns.
pub const HELD: &str = "held.json";
/// The finding `industry status` and foreman read.
pub const FINDING: &str = "disk.json";

/// How long one step of the guard may take: [`GUARD_TIMEOUT`], the bound the
/// runner puts on the `incus` child and the number `timeout` prints inside the
/// factory's machine. Both are asked of one constant, so a step that ignores
/// the TERM is ended by the caller rather than hanging the timer, and neither
/// bound is shorter than the other and truncates it.
pub const STEP_BOUND: Duration = GUARD_TIMEOUT;

/// The probe's first line, as a test names it, and as the guard's probe prints
/// it: the guard asks the host one `bash -c` of this and a factory a `bash -c`
/// of its own, so a test that answered the shorter of the two would answer
/// both. Kept as a literal, and used by the probe's own text, so the two are
/// one fact.
/// The probe asked the way the guard asks it, as one line: the program, then
/// its one argument. A test keys an answer by this and the library's ask is
/// checked against it, so a probe whose command changed is caught here rather
/// than in a turn that silently asked something else.
pub fn probe_ask() -> String {
    format!("bash -c {PROBE}")
}

/// The first line of the probe's own text, which is what the fake runner in the
/// tests matches: the guard asks the host a `bash -c` of the probe and a factory
/// a `bash -c` of its own, so naming the probe by its own first line keeps a
/// test's answer for one from being taken for the other.
pub fn probe_first_line() -> &'static str {
    PROBE
        .lines()
        .find(|line| !line.trim().is_empty())
        .expect("the probe has a line to name it")
}

/// The host's own reading, asked as one fixed text: where the Docker daemon
/// keeps its root, and one `df -Pk` of every file system that names. Each file
/// system comes back as `fs <path> <free bytes> <total bytes> <mount>`, the
/// shape [`guard::parse_df`] reads, and the guard acts on the fullest of them
/// ([`guard::fullest`]).
///
/// Two file systems are read because one disk can be reported twice: on
/// 2026-11-05 `/` and Docker's root were the same pool, and a guard that read
/// only `/` watched 82% while the part of the pool that held every image, every
/// container and the whole build cache was at 97%.
///
/// Nothing is interpolated into this text: it goes to `bash -c` as its own
/// argument, so nothing a factory wrote can reach a shell. And it reads: no
/// cleaning is here, since cleaning is the acts' work and belongs to the
/// minutes the disk asked for it.
/// The whole probe: the line that names it, then what it runs.
pub const PROBE: &str = r#"
# industry: the host disk guard reads the host's own file system
root=$(timeout 10 docker info --format '{{.DockerRootDir}}' 2>/dev/null)
df1() { df -Pk -- "$1" 2>/dev/null | awk -v p="$1" 'NR == 2 { printf "fs %s %.0f %.0f %s\n", p, $4 * 1024, $2 * 1024, $6 }'; }
out=$(df1 /)
if [ -n "$root" ] && [ "$root" != / ]; then out="$out
$(df1 "$root")"; fi
printf '%s\n' "$out" | sed '/^$/d'
"#;

/// What one turn read and decided, returned to `main` to log and to the tests
/// to assert on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    /// The one file system the guard acted on, or None when the probe gave
    /// nothing to read. The guard then does nothing that would need undoing,
    /// and says so: a disk it cannot read is not an empty one (AGENTS.md rule
    /// 2). Chosen by the plan, so the page and the acts agree.
    pub reading: Option<Reading>,
    /// Each factory's cycles, as they were read, largest first.
    pub cycles: Vec<Cycle>,
    /// What the guard decided.
    pub plan: Plan,
    /// What each act gave back, one line each, worded for the journal.
    pub said: Vec<String>,
    /// What the next turn starts from.
    pub next: Held,
}

/// Why a turn could not be taken: a setting that cannot be used (78), or a
/// host that could not be asked at all (1). A factory that did not answer is
/// not a failed turn; it is one line inside one.
#[derive(Debug)]
pub enum Stop {
    Settings(String),
    Failed(String),
}

/// The guard's clock, read once a turn. The timer starts a process a minute
/// apart, so this is the only clock the guard has.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// What the guard kept, or nothing when there is no file. A file that does not
/// parse is refused rather than replaced: it holds the hold and the pause the
/// guard owes an undo to.
pub fn load_held(dir: &Path) -> Result<Held, String> {
    let path = dir.join(HELD);
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| {
            format!(
                "{}: {e}; move it away to make the guard forget what it did",
                path.display()
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Held::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Save what the guard did: whole, or not at all.
pub fn save_held(dir: &Path, held: &Held) -> std::io::Result<()> {
    let path = dir.join(HELD);
    let tmp = dir.join(format!("{HELD}.tmp"));
    let text = serde_json::to_vec_pretty(held).expect("the guard's state is JSON");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path)
}

/// Read the finding the guard last left, if it left one. `industry status`
/// reads it, and never writes it.
pub fn load_finding(dir: &Path) -> Result<Option<Finding>, String> {
    let path = dir.join(FINDING);
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Save the finding, or remove it when there is nothing to say: a stale
/// finding is worse than none, because foreman shows it as a fact.
pub fn save_finding(dir: &Path, finding: Option<&Finding>) -> std::io::Result<()> {
    let path = dir.join(FINDING);
    let Some(finding) = finding else {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        };
    };
    let tmp = dir.join(format!("{FINDING}.tmp"));
    let text = serde_json::to_vec_pretty(finding).expect("a finding is JSON");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path)
}

/// One turn: the host's reading, every factory's cycles, the decision, and the
/// acts carried out. `runner` is the host's own; the guard runs as `industry`,
/// which is in incus-admin, which is root on the host.
pub fn turn<R: Runner>(
    r: &R,
    settings: &Settings,
    host: &str,
    held: &Held,
    at: i64,
) -> Result<Turn, Stop> {
    let factories: Vec<&str> = settings.factories.keys().map(String::as_str).collect();
    let readings = match host_readings(r, host) {
        Ok(readings) => readings,
        Err(e) => {
            let line = format!("{host}: the host's disk could not be read: {e}");
            return Ok(Turn {
                reading: None,
                cycles: held.cycles.clone(),
                plan: Plan {
                    acts: Vec::new(),
                    lines: vec![line.clone()],
                    next: held.clone(),
                    reading: None,
                },
                said: Vec::new(),
                next: held.clone(),
            });
        }
    };

    let mut said = Vec::new();
    let cycles = read_cycles(r, settings, &factories, &mut said);
    // The readings are given to the decision whole, which chooses the one it
    // acts on and returns it: the same reading decides and is reported, so what
    // the page says and what was acted on cannot disagree.
    let plan = guard::plan(&settings.disk, &readings, &factories, &cycles, held, at);

    for act in &plan.acts {
        said.push(match do_act(r, settings, act) {
            Ok(line) => line,
            Err(e) => format!("{}: {e}", act_name(act)),
        });
    }

    Ok(Turn {
        reading: plan.reading.clone(),
        cycles,
        said,
        next: plan.next.clone(),
        plan,
    })
}

/// The name of an act, for the line that says what failed.
fn act_name(act: &guard::Act) -> String {
    match act {
        guard::Act::Prune { factory, .. } => format!("prune {factory}"),
        guard::Act::Hold => "hold".to_owned(),
        guard::Act::Unhold => "unhold".to_owned(),
        guard::Act::Pause { cycle } => format!("pause {}", cycle.container),
        guard::Act::Resume { cycle } => format!("resume {}", cycle.container),
    }
}

/// The host's own readings: one per file system the probe printed, in the
/// order the probe printed them. The guard's rule lives in [`fullest`], not
/// here, and is tested on its own: `df` has printed its lines in an order that
/// changed between releases, and a turn that acted on the first of them would
/// have watched `/` at 82% on 2026-11-05 while the pool that held every image
/// and the whole build cache was at 97%.
fn host_readings<R: Runner>(r: &R, host: &str) -> Result<Vec<Reading>, String> {
    let out = ask(r, "bash", &["-c".to_owned(), PROBE.to_owned()])?;
    if !out.ok() {
        return Err(out.failure());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((free, total, mount)) = guard::parse_df(line) else {
            continue;
        };
        out.push(Reading {
            host: host.to_owned(),
            mount,
            total,
            free,
        });
    }
    if out.is_empty() {
        return Err("no file system could be read".to_owned());
    }
    Ok(out)
}

/// Every factory's running cycles, each from its own machine. A factory that
/// did not answer is said and skipped: one machine that will not answer is not
/// a reason to stop pruning the others or watching the disk.
fn read_cycles<R: Runner>(
    r: &R,
    settings: &Settings,
    factories: &[&str],
    said: &mut Vec<String>,
) -> Vec<Cycle> {
    let user = settings::user(settings);
    let home = format!("/home/{user}");
    let mut all = Vec::new();
    for factory in factories {
        let issues = match factory_issues(r, &user, &home, factory) {
            Ok(issues) => issues,
            Err(e) => {
                said.push(format!("{factory}: no cycles: {e}"));
                continue;
            }
        };
        let containers = match cycle_containers(r, factory) {
            Ok(containers) => containers,
            Err(e) => {
                said.push(format!("{factory}: no containers: {e}"));
                continue;
            }
        };
        for (issue, container, bytes) in join(issues, containers) {
            all.push(Cycle {
                factory: (*factory).to_owned(),
                issue,
                container,
                bytes,
            });
        }
    }
    guard::sorted(all)
}

/// The issues a factory says are running, from its own `tehas status --json`.
/// Nothing here is guessed at: what the factory does not say, the guard does
/// not know, and a cycle the factory did not name is not paused.
fn factory_issues<R: Runner>(
    r: &R,
    user: &str,
    home: &str,
    factory: &str,
) -> Result<Vec<u64>, String> {
    let args = as_factory_user(factory, user, home, &["tehas", "status", "--json"]);
    let out = ask(r, "incus", &args).map_err(|e| format!("incus: {e}"))?;
    if !out.ok() {
        return Err(out.failure());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let status = factory_api::Status::parse(&text).map_err(|e| e.to_string())?;
    Ok(status.running.iter().map(|c| c.issue).collect())
}

/// The machine's own running containers, with the bytes each holds. `docker ps`
/// gives the names; `docker stats` the memory, which is the number that says
/// which cycle filled the disk.
fn cycle_containers<R: Runner>(r: &R, factory: &str) -> Result<Vec<(String, u64)>, String> {
    let out = root(
        r,
        factory,
        &[
            "docker",
            "ps",
            "--format",
            "{{.Names}}\t{{.Size}}",
            "--no-trunc",
        ],
    )?;
    if !out.ok() {
        return Err(out.failure());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let held = docker_stats(r, factory).unwrap_or_default();
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((name, _)) = line.split_once('\t') else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        out.push((
            name.to_owned(),
            held.iter()
                .find(|(n, _)| n == name)
                .map_or(0, |(_, held)| *held),
        ));
    }
    Ok(out)
}

/// What each container holds, in bytes, from `docker stats --no-stream`. A
/// daemon that will not answer gives no numbers, and then nothing can be shown
/// to have grown: the guard says so rather than pausing a cycle at random.
fn docker_stats<R: Runner>(r: &R, factory: &str) -> Result<Vec<(String, u64)>, String> {
    let out = root(
        r,
        factory,
        &[
            "docker",
            "stats",
            "--no-stream",
            "--format",
            "{{.Name}} {{.MemUsage}}",
        ],
    )?;
    if !out.ok() {
        return Err(out.failure());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text
        .lines()
        .filter_map(|l| {
            let (name, usage) = l.split_once(' ')?;
            let used = usage.split('/').next()?.trim();
            Some((name.to_owned(), bytes(used)?))
        })
        .collect())
}

/// A Docker size such as `12.34GiB` or `512MiB`, in bytes. Only the units
/// Docker's own format uses; anything else is no size.
pub fn bytes(text: &str) -> Option<u64> {
    let (number, unit) = text
        .strip_suffix("GiB")
        .map(|n| (n, 1024_u64.pow(3)))
        .or_else(|| text.strip_suffix("MiB").map(|n| (n, 1024_u64.pow(2))))
        .or_else(|| text.strip_suffix("KiB").map(|n| (n, 1024)))
        .or_else(|| text.strip_suffix("B").map(|n| (n, 1)))?;
    let whole: f64 = number.trim().parse().ok()?;
    u64::try_from((whole * unit as f64) as u128).ok()
}

/// Pair each running issue with the container that runs it, and its bytes.
///
/// A factory's cycles are its own; the containers are the machine's, and a
/// machine holds other containers besides. A container whose name carries the
/// issue number is that cycle's, which is what tehas names them. One the guard
/// cannot name is not paused: pausing the wrong container stops someone
/// else's work, which is worse than leaving a full disk for a minute more.
fn join(issues: Vec<u64>, containers: Vec<(String, u64)>) -> Vec<(u64, String, u64)> {
    let mut out = Vec::new();
    for issue in issues {
        let tag = format!("issue-{issue}");
        if let Some((name, bytes)) = containers
            .iter()
            .find(|(name, _)| name.contains(&tag))
            .cloned()
        {
            out.push((issue, name, bytes));
        }
    }
    out
}

/// Carry one act out, and say what came of it for the journal.
fn do_act<R: Runner>(r: &R, settings: &Settings, act: &guard::Act) -> Result<String, String> {
    let user = settings::user(settings);
    let home = format!("/home/{user}");
    match act {
        guard::Act::Prune { factory, keep } => {
            let mut said = Vec::new();
            // The build cache first: it is the biggest one thing a busy
            // factory's machine holds, and nothing on it is missed.
            said.push(one(
                "cache",
                &root(r, factory, &["docker", "builder", "prune", "-f"])?,
            ));
            // Then the images, keeping the `keep` newest: the current one and
            // the one before it, for a rollback. An agent image is 11.5G and a
            // tag move leaves the old one behind, so this is the rule that
            // matters most. Never an image a running container uses: `docker
            // image rm` refuses one, and the refusal is said, not forced.
            let images = list_images(r, factory)?;
            let keep: Vec<String> = images
                .iter()
                .rev()
                .take(*keep as usize)
                .map(|i| i.to_owned())
                .collect();
            let mut removed = 0;
            for id in images.iter().filter(|i| !keep.contains(i)) {
                let out = root(r, factory, &["docker", "image", "rm", id])?;
                if out.ok() {
                    removed += 1;
                } else {
                    said.push(one("image", &out));
                }
            }
            said.push(format!("{removed} images removed, {} kept", keep.len()));
            // Then the work dirs of issues the factory has closed. Whether an
            // issue is closed and whose lock is held are the factory's own
            // answers, so tehas makes them: industry only asks, and a release
            // without the verb is said rather than worked around.
            // The clean runs as the factory's user, but as a step: `nice`
            // and `timeout` in front of it as the root steps have them. It is
            // the one step whose whole job is removing work dirs from the
            // machine that is already full and giving `disk I/O error`, so it
            // is the last thing that should run at normal priority.
            let args = as_root_step(
                factory,
                &user,
                &home,
                &[
                    "tehas",
                    "clean",
                    "--closed-work",
                    "--min-free-bytes",
                    &settings.disk.min_free_bytes.to_string(),
                ],
            );
            let out = ask(r, "incus", &args)?;
            // A release without the verb answers 64 (EX_USAGE). Say what was
            // not done and that its cause may be the tehas of this release:
            // one line, not two, and never a failure of the guard's own.
            said.push(if out.status == Some(64) {
                format!(
                    "work dirs: tehas refused the ask ({}): it may not have the verb",
                    out.failure()
                )
            } else {
                one("work dirs", &out)
            });
            Ok(format!("{factory}: pruned; {}", said.join("; ")))
        }
        // The loop sets every factory's limit; the guard does not reach past
        // it. What the guard does is leave the finding, which the loop reads
        // from its state directory and answers with a limit of 0 for every
        // factory, HOLD_WHY for its reason; `status` and foreman show the same
        // finding, so one sentence is said in all three places.
        guard::Act::Hold => Ok(format!(
            "the loop is told to hold every factory at 0: {}",
            guard::HOLD_WHY
        )),
        guard::Act::Unhold => Ok("the loop is told the disk is back under its line".to_owned()),
        // Freeze the container: its processes stop where they are, its files,
        // its work and its place are kept, and `unpause` puts it back. Stopping
        // or removing it would end the cycle, which the guard must not do.
        guard::Act::Pause { cycle } => {
            let out = root(r, &cycle.factory, &["docker", "pause", &cycle.container])?;
            if out.ok() {
                Ok(format!(
                    "{}: {} is frozen, its work kept",
                    cycle.factory, cycle.container
                ))
            } else {
                Err(format!(
                    "{}: could not freeze {}: {}",
                    cycle.factory,
                    cycle.container,
                    out.failure()
                ))
            }
        }
        guard::Act::Resume { cycle } => {
            let out = root(r, &cycle.factory, &["docker", "unpause", &cycle.container])?;
            if out.ok() {
                Ok(format!("{}: {} runs again", cycle.factory, cycle.container))
            } else {
                Err(format!(
                    "{}: could not thaw {}: {}",
                    cycle.factory,
                    cycle.container,
                    out.failure()
                ))
            }
        }
    }
}

/// One command as root inside a factory's machine: `timeout` bounds it inside,
/// the runner bounds `incus` outside at the same number (see [`STEP_BOUND`]).
fn root<R: Runner>(r: &R, factory: &str, cmd: &[&str]) -> Result<Output, String> {
    ask(r, "incus", &as_root(factory, cmd))
}

/// A step's answer in one line for the journal: what it said, or that it said
/// nothing and what its exit was.
fn one(what: &str, out: &Output) -> String {
    if !out.ok() {
        return format!("{what}: {}", out.failure());
    }
    let line = first_meaningful(&out.stdout);
    if line.is_empty() {
        format!("{what}: done")
    } else {
        format!("{what}: {line}")
    }
}

/// The factory's sandbox images, oldest first, by id: the agent images are
/// what fills a factory's disk, and tehas names them `tehas/pi-rukas`.
fn list_images<R: Runner>(r: &R, factory: &str) -> Result<Vec<String>, String> {
    let out = root(
        r,
        factory,
        &[
            "docker",
            "images",
            "--format",
            "{{.ID}} {{.CreatedAt}}",
            "tehas/pi-rukas",
        ],
    )?;
    if !out.ok() {
        return Err(out.failure());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut rows: Vec<(String, String)> = text
        .lines()
        .filter_map(|l| {
            let (id, at) = l.split_once(' ')?;
            (!id.is_empty()).then(|| (id.to_owned(), at.to_owned()))
        })
        .collect();
    // Oldest first, so keeping the last `keep` keeps the newest.
    rows.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    Ok(rows.into_iter().map(|(id, _)| id).collect())
}

/// Ask a program and hand back what it gave, or why it could not be asked.
/// Every ask of the guard is bounded by [`STEP_BOUND`], not by the runner's
/// default bound: the boot probe's 25 s is written for a question about a
/// container that has just booted, and a `docker builder prune -f` on a host
/// whose build cache is 30G is not that question.
fn ask<R: Runner>(r: &R, program: &str, args: &[String]) -> Result<Output, String> {
    r.ask_bound(program, args, STEP_BOUND)
        .map_err(|e| format!("{program}: {e}"))
}

/// What the guard leaves for `industry status`, foreman and the owner: what it
/// read, what it did, and when. Written each turn it has something to say, and
/// removed when it has nothing left to say, so a page never shows an
/// outstanding hold that the guard has already lifted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// The host the guard runs on.
    pub host: String,
    /// The file system it watched.
    pub mount: String,
    /// Percent in use when this was written.
    pub percent: u8,
    /// Bytes free then.
    pub free: u64,
    /// The clock of the turn that wrote it.
    pub at: i64,
    /// Whether the guard holds every factory's limit at 0.
    pub holding: bool,
    /// The cycle it has frozen, as `factory#issue`.
    pub paused: Option<String>,
    /// What the guard said, one line per act and per finding, newest last. Cut
    /// to the last few, so the file a page reads stays small.
    pub lines: Vec<String>,
}

/// The most recent lines a finding keeps.
const LINES_KEPT: usize = 12;

impl Finding {
    /// The finding this turn leaves, or None when there is nothing to report: a
    /// disk under every line, with no hold and no freeze outstanding, is quiet.
    pub fn after(turn: &Turn) -> Option<Finding> {
        let reading = turn.reading.as_ref()?;
        let holding = turn.next.holding;
        let paused = turn
            .next
            .paused
            .as_ref()
            .map(|c| format!("{}#{}", c.factory, c.issue));
        if !holding && paused.is_none() && turn.plan.lines.is_empty() && turn.said.is_empty() {
            return None;
        }
        let mut lines: Vec<String> = turn.plan.lines.clone();
        lines.extend(turn.said.iter().cloned());
        let start = lines.len().saturating_sub(LINES_KEPT);
        Some(Finding {
            host: reading.host.clone(),
            mount: reading.mount.clone(),
            percent: reading.percent(),
            free: reading.free,
            at: turn.next.at.unwrap_or(0),
            holding,
            paused,
            lines: lines[start..].to_vec(),
        })
    }

    /// The finding as one line of `industry status`.
    pub fn line(&self) -> String {
        let mut out = format!(
            "host disk {} at {}% ({} bytes free): {}",
            self.mount,
            self.percent,
            self.free,
            if self.holding {
                "no factory starts a new cycle"
            } else {
                "watching"
            }
        );
        if let Some(c) = &self.paused {
            out.push_str(&format!(", {c} is frozen"));
        }
        out
    }
}
