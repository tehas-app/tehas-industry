//! `industry-millwright industry status [industry]`: the industry sweep, for
//! `scripts/industry`. Which of an industry's factories need a millwright
//! pass now. It reads each factory's status and the memory; it makes no
//! model call and changes nothing on GitHub or a factory.
//!
//! What one factory's line says is [`verdict`], a pure function of what was
//! read. [`run`] does the reading: it loads each factory's settings with
//! `mw-env.sh`, runs the factory's `status --sweep` and `stale` (the adapter
//! as `scripts/factory`, or `MW_FACTORY_CMD` for tests), and reads and writes
//! the memory and the reserved list in this process.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::bounded::{self, Kill};
use crate::github;
use crate::mem;
use crate::reserved::{self, HoldRead};

pub const USAGE: &str = "usage: industry status [industry]
  status      one line per factory of the industry:
                <factory> <reason>... | <detail>
              reasons: held (a person drained or stopped it on purpose
              through industry; the line is then only the note, as
              `<factory> held | <note>`, with no other reason, and the
              sweep is not recorded), park (a stop newer than the last
              sweep), idle (a free slot and fewer queued than free slots
              plus one), health (a warn, fail or stale health line),
              unreadable (no status read at all: `| refused: <answer>`
              when the factory's server refused it, else `| no status
              (exit N: <first line on standard error>)`), disk (a file
              system under the floor, MW_DISK_FLOOR), stale (a ticket or an
              ask untouched for MW_STALE_HOURS), merges (a queue to clear,
              the factory's own pull requests waiting for a person in a
              number that queue cannot clear, and nothing merged in the
              window, so feeding it more only parks pull requests), or ok.";

/// Bad usage.
pub const BAD_USAGE: u8 = 64;
/// A setting missing or malformed.
pub const SETTINGS: u8 = 78;

/// How long one read of a factory may take. The adapter bounds each of its
/// own reads; this only keeps a hung one from holding the whole sweep.
const READ_BOUND: Duration = Duration::from_secs(900);

/// The refusal `industry-mcp` writes when the factory's server says no.
const REFUSED: &str = "the MCP server refused the request";

/// One `disk <mount> <free> <total> <floor>` line, sizes in bytes as written.
#[derive(Debug, Clone, PartialEq)]
pub struct Disk {
    pub mount: String,
    pub free: String,
    pub floor: String,
}

/// What a factory's `status --sweep` said, its lines read. Where a line comes
/// more than once, the first counts, except the merge counts, where the last
/// does.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    /// `held <note>`: a person drained or stopped it on purpose.
    pub held: Option<String>,
    pub health: Option<String>,
    /// `source <where>`: read from somewhere that names no stops.
    pub source: Option<String>,
    pub free: Option<u64>,
    pub queued: Option<u64>,
    /// `stopped <issue> <time>`, each as written.
    pub stops: Vec<(String, String)>,
    pub disks: Vec<Disk>,
    pub disk_unknown: bool,
    pub waiting: Option<f64>,
    pub merged: Option<f64>,
    pub merges_unknown: bool,
}

/// The value after `word ` on the first line that starts so, unless empty.
fn first(text: &str, word: &str) -> Option<String> {
    let lead = format!("{word} ");
    text.lines()
        .find_map(|l| l.strip_prefix(&lead))
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

/// `<word> <digits>` on the first line that is only that. Digits that are
/// not there, or too many to be a count, are no count.
fn count(text: &str, word: &str) -> Option<u64> {
    let lead = format!("{word} ");
    text.lines()
        .find_map(|l| {
            l.strip_prefix(&lead)
                .filter(|v| v.bytes().all(|b| b.is_ascii_digit()))
        })
        .and_then(|v| v.parse().ok())
}

/// A field as a number the way awk reads one: its leading number, else 0.
fn number(field: &str) -> f64 {
    let t = field.trim_start();
    let mut end = 0;
    let b = t.as_bytes();
    if end < b.len() && (b[end] == b'-' || b[end] == b'+') {
        end += 1;
    }
    let digits = |end: &mut usize| {
        while *end < b.len() && b[*end].is_ascii_digit() {
            *end += 1;
        }
    };
    digits(&mut end);
    if end < b.len() && b[end] == b'.' {
        end += 1;
        digits(&mut end);
    }
    t[..end].parse().unwrap_or(0.0)
}

/// Reads the lines of `status --sweep`.
pub fn read(text: &str) -> Reading {
    let mut r = Reading {
        held: first(text, "held"),
        health: first(text, "health"),
        source: first(text, "source"),
        free: count(text, "free"),
        queued: count(text, "queued"),
        disk_unknown: text.lines().any(|l| l.starts_with("disk unknown")),
        merges_unknown: text.lines().any(|l| l.starts_with("merges unknown")),
        ..Reading::default()
    };
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        match f.as_slice() {
            ["stopped", issue, rest @ ..] => {
                let at = rest.first().copied().unwrap_or("");
                r.stops.push(((*issue).to_owned(), at.to_owned()));
            }
            ["disk", mount, free, _total, floor] => r.disks.push(Disk {
                mount: (*mount).to_owned(),
                free: (*free).to_owned(),
                floor: (*floor).to_owned(),
            }),
            ["merges", "waiting", rest @ ..] => {
                r.waiting = Some(number(rest.first().copied().unwrap_or("")));
            }
            ["merges", "merged", rest @ ..] => {
                r.merged = Some(number(rest.first().copied().unwrap_or("")));
            }
            _ => {}
        }
    }
    r
}

/// One line of `factory stale`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stale {
    /// The issue or pull request, as `#<n>` names it, without the `#`.
    pub n: String,
    /// The issue whose reservation or ask covers it: the issue itself, or the
    /// one a pull request closes, when it says.
    pub covers: Option<String>,
    /// The millwright acted since anyone else touched it: it waits on
    /// someone else.
    pub acted: bool,
}

/// Reads the `stale issue` and `stale pull` lines of `factory stale`.
pub fn read_stale(text: &str) -> Vec<Stale> {
    let mut found = Vec::new();
    for line in text.lines() {
        let Some((kind, rest)) = line
            .strip_prefix("stale issue ")
            .map(|r| ("issue", r))
            .or_else(|| line.strip_prefix("stale pull ").map(|r| ("pull", r)))
        else {
            continue;
        };
        let rest = rest.trim_start();
        let (n, rest) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let rest = rest.trim();
        let n = n.strip_prefix('#').unwrap_or(n).to_owned();
        let spaced = format!(" {rest} ");
        let acted = !spaced.contains(" mw=- ") && spaced.contains(" mw=");
        let covers = if kind == "pull" {
            rest.strip_prefix("issue=")
                .and_then(|r| r.split_once(' '))
                .map(|(v, _)| v)
                .filter(|v| v.bytes().all(|b| b.is_ascii_digit()))
                .map(str::to_owned)
        } else {
            Some(n.clone())
        };
        found.push(Stale { n, covers, acted });
    }
    found
}

/// What a factory's read came to before its line is judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Held on purpose: the line, which a pass leaves alone.
    Held(String),
    /// No status: the line, saying why.
    Unreadable(String),
    /// A status to judge.
    Read,
}

/// Cuts `s` to at most `n` characters.
fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Whether `status --sweep` answered, from its exit code, its lines and
/// what it said on standard error.
pub fn answer(factory: &str, code: u8, r: &Reading, stderr: &str) -> Answer {
    if let Some(note) = &r.held {
        return Answer::Held(format!("{factory} held | {note}"));
    }
    if code == 0 && r.health.is_some() {
        return Answer::Read;
    }
    // A refusal is the factory's server answering, so it is named as that
    // and not as a factory that gave nothing; it can follow another line.
    if let Some(refused) = stderr.lines().find(|l| l.contains(REFUSED)) {
        return Answer::Unreadable(format!(
            "{factory} unreadable | refused: {}",
            cut(refused, 300)
        ));
    }
    let why = stderr.lines().next().unwrap_or("");
    let why = cut(why.strip_prefix("millwright: ").unwrap_or(why), 300);
    let why = if why.is_empty() {
        String::new()
    } else {
        format!(": {why}")
    };
    Answer::Unreadable(format!(
        "{factory} unreadable | no status (exit {code}{why})"
    ))
}

/// What the line of a factory that answered needs beyond its status.
pub struct Facts<'a> {
    /// When the last recorded sweep started; empty for none.
    pub last: &'a str,
    /// The issues an open ask holds.
    pub asked: &'a [String],
    /// What `factory stale` named, or its exit code when it failed.
    pub stale: Result<Vec<Stale>, u8>,
    /// The ids of the asks as old as MW_STALE_HOURS.
    pub stale_asks: &'a [String],
    /// Whether an issue is reserved, in the list or held by a person.
    pub reserved: &'a dyn Fn(&str) -> bool,
}

/// The awk way of printing a count: whole numbers without a point.
fn shown(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        n.to_string()
    }
}

/// The line of a factory that answered: its reasons for a pass, or ok, and
/// the detail.
pub fn verdict(factory: &str, r: &Reading, f: &Facts) -> String {
    // An issue a person holds, or one an open ask holds for the owner, is not
    // a pass's work.
    let left_alone = |n: &str| f.asked.iter().any(|a| a == n) || (f.reserved)(n);
    let mut reasons: Vec<&str> = Vec::new();
    let mut detail = String::new();
    // ISO times in UTC compare as strings.
    let parks: Vec<&str> = r
        .stops
        .iter()
        .filter(|(_, at)| at.as_str() > f.last)
        .map(|(n, _)| n.as_str())
        .filter(|n| !left_alone(n))
        .collect();
    if !parks.is_empty() {
        reasons.push("park");
        for n in &parks {
            if detail.is_empty() {
                detail.push_str("; stopped");
            }
            detail.push_str(&format!(" #{n}"));
        }
    }
    if let Some(source) = &r.source {
        detail.push_str(&format!("; stops not read, {source}"));
    }
    let (free, queued) = (r.free.unwrap_or(0), r.queued.unwrap_or(0));
    if free > 0 && queued < free.saturating_add(1) {
        reasons.push("idle");
    }
    let health = r.health.as_deref().unwrap_or("");
    if !health.starts_with("pass") {
        reasons.push("health");
        detail.push_str(&format!("; {health}"));
    }
    // Abandoned work, less what is reserved or an open ask holds, and the
    // asks themselves once they are as old. A line the millwright acted on
    // since anyone else touched it waits on someone else: the report lists
    // it, the sweep does not ask for a pass.
    match &f.stale {
        Ok(items) => {
            let mut old: Vec<String> = items
                .iter()
                .filter(|s| !s.acted)
                .filter(|s| s.covers.as_deref().is_none_or(|c| !left_alone(c)))
                .map(|s| format!("#{}", s.n))
                .collect();
            old.extend(f.stale_asks.iter().map(|id| format!("ask#{id}")));
            if !old.is_empty() {
                reasons.push("stale");
                detail.push_str(&format!("; stale {}", old.join(" ")));
            }
        }
        Err(code) => detail.push_str(&format!("; stale unknown (exit {code})")),
    }
    let gib = 1_073_741_824.0;
    let mut low = String::new();
    for d in &r.disks {
        let (free, floor) = (number(&d.free), number(&d.floor));
        if free < floor {
            low.push_str(&format!(
                "; disk {} {:.1} GiB free, floor {:.0}",
                d.mount,
                free / gib,
                floor / gib
            ));
        }
    }
    if !low.is_empty() {
        reasons.push("disk");
        detail.push_str(&low);
    }
    if r.disk_unknown {
        detail.push_str("; disk unknown");
    }
    // Blocked on merges: the factory's own pull requests wait for a person
    // in a number the queue cannot clear, and nothing of its own merged
    // within the window. A queue of none is no queue to block: labelling is
    // what fills it. `merges unknown` is named, not held against the
    // factory: the number is not the sweep's to invent.
    if r.waiting.is_some() || r.merged.is_some() {
        let (w, m) = (r.waiting.unwrap_or(0.0), r.merged.unwrap_or(0.0));
        let q = queued as f64;
        if q > 0.0 && w > 0.0 && w >= q && m == 0.0 {
            reasons.push("merges");
            detail.push_str(&format!(
                "; {} wait for a merge, none in the window",
                shown(w)
            ));
        }
    }
    if r.merges_unknown {
        detail.push_str("; merges unknown");
    }
    let reasons = if reasons.is_empty() {
        "ok".to_owned()
    } else {
        reasons.join(" ")
    };
    let n = |v: Option<u64>| v.map_or("?".to_owned(), |v| v.to_string());
    format!(
        "{factory} {reasons} | free {}, queued {}{detail}",
        n(r.free),
        n(r.queued)
    )
}

/// What the sweep records of the disk, `<mount>=<free>` each, when any.
pub fn disk_reading(r: &Reading) -> Option<String> {
    let all: Vec<String> = r
        .disks
        .iter()
        .map(|d| format!("{}={}", d.mount, d.free))
        .collect();
    (!all.is_empty()).then(|| all.join(" "))
}

/// The environment the sweep runs each factory's reads in: only that
/// factory's settings, so a value one factory sets and the next does not
/// never carries over. `MW_GITHUB_API` is the sweep's own, not a factory's:
/// a factory's read of GitHub (its stops) goes where the sweep's reads go.
fn as_factory(env: &HashMap<String, String>, file: &Path) -> HashMap<String, String> {
    let mut e: HashMap<String, String> = env
        .iter()
        .filter(|(k, _)| {
            !k.starts_with("MW_")
                || matches!(
                    k.as_str(),
                    "MW_MEMORY" | "MW_CONFIG_DIR" | "MW_FACTORY_CMD" | github::API_SETTING
                )
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    e.insert("MW_FACTORY_FILE".into(), file.display().to_string());
    e
}

/// A factory's settings as `mw_load` in `mw-env.sh` loads and checks them,
/// starting from `env`. Its complaint goes to standard error; the code is
/// its exit code.
fn load(scripts: &Path, env: &HashMap<String, String>) -> Result<HashMap<String, String>, u8> {
    let out = Command::new("bash")
        .arg("-c")
        .arg(r#". "$1" && mw_load >/dev/null && env -0"#)
        .arg("mw-load")
        .arg(scripts.join("mw-env.sh"))
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| {
            eprintln!("millwright: bash: {e}");
            SETTINGS
        })?;
    if !out.status.success() {
        return Err(out
            .status
            .code()
            .and_then(|c| u8::try_from(c).ok())
            .unwrap_or(SETTINGS));
    }
    Ok(out
        .stdout
        .split(|b| *b == 0)
        .filter_map(|kv| {
            let kv = String::from_utf8_lossy(kv);
            kv.split_once('=')
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
        })
        .collect())
}

/// What a read of the factory printed, said and exited with.
struct Ran {
    code: u8,
    stdout: String,
    stderr: String,
}

fn read_factory(cmd: &Path, env: &HashMap<String, String>, args: &[&str]) -> Ran {
    use std::os::unix::process::ExitStatusExt;
    let mut c = Command::new(cmd);
    c.args(args).env_clear().envs(env);
    let name = cmd.display().to_string();
    match bounded::run(&name, &mut c, None, READ_BOUND, Kill::Group) {
        Ok(ran) => Ran {
            code: match (ran.status.code(), ran.status.signal()) {
                (Some(c), _) => u8::try_from(c).unwrap_or(1),
                (None, Some(s)) => u8::try_from(128 + s).unwrap_or(1),
                _ => 1,
            },
            stdout: String::from_utf8_lossy(&ran.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&ran.stderr).into_owned(),
        },
        Err(fail) => {
            let mut stderr = String::from_utf8_lossy(&fail.stderr).into_owned();
            if stderr.is_empty() {
                stderr = format!("millwright: {}", fail.why);
            }
            Ran {
                code: if fail.timed_out { 1 } else { 127 },
                stdout: String::from_utf8_lossy(&fail.stdout).into_owned(),
                stderr,
            }
        }
    }
}

/// The time now, as the memory writes it.
fn now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    chrono::DateTime::from_timestamp(i64::try_from(secs).unwrap_or(0), 0)
        .map(|d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

/// The settings files of every factory this machine has, in name order.
fn factory_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".env") && !n.starts_with('.'))
        })
        .collect();
    files.sort();
    files
}

/// Whether issue `n` is reserved for this factory: in MW_RESERVED, or held
/// by a person on GitHub. Anything that cannot say so is not reserved, so
/// the stop is still seen.
fn is_reserved(settings: &HashMap<String, String>, held: &HoldRead, n: &str) -> bool {
    let Ok(n) = n.parse::<u64>() else {
        return false;
    };
    let var = |k: &str| settings.get(k).cloned();
    let Ok(s) = reserved::settings(var) else {
        return false;
    };
    if s.list.contains(&n) {
        return true;
    }
    match settings.get("MW_REPO").filter(|r| ::settings::is_repo(r)) {
        Some(repo) => matches!(held(repo, n), Ok(Some(_))),
        None => false,
    }
}

/// The memory of one factory, opened once for its reads and writes.
struct Memory {
    settings: mem::Settings,
    db: rusqlite::Connection,
}

impl Memory {
    fn open(loaded: &HashMap<String, String>) -> Result<Memory, String> {
        let settings = mem::Settings::read(|k| loaded.get(k).cloned()).map_err(|s| s.why)?;
        let db = mem::db::open(&settings.memory).map_err(|s| s.why)?;
        Ok(Memory { settings, db })
    }
}

/// `industry status [industry]` with the process environment `env`.
/// Returns the exit code: 0 it read at least one factory; 1 it read none;
/// 64 bad usage; 78 settings missing or malformed, the industry's or any
/// file's in the directory (the others are still swept).
pub fn run(args: &[String], env: &HashMap<String, String>, held: &HoldRead) -> u8 {
    let industry = match args {
        [verb] if verb == "status" => "",
        [verb, ind] if verb == "status" => ind.as_str(),
        _ => {
            eprintln!("{USAGE}");
            return BAD_USAGE;
        }
    };
    let Some(scripts) = env
        .get("MW_SCRIPTS_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
    else {
        eprintln!("millwright: MW_SCRIPTS_DIR is not set: run the sweep through scripts/industry");
        return SETTINGS;
    };
    let industry = if industry.is_empty() {
        match load(&scripts, env) {
            Ok(loaded) => loaded.get("MW_INDUSTRY").cloned().unwrap_or_default(),
            Err(code) => return code,
        }
    } else {
        industry.to_owned()
    };
    let get = |k: &str| env.get(k).filter(|v| !v.is_empty());
    let dir = match (get("MW_CONFIG_DIR"), get("HOME")) {
        (Some(d), _) => PathBuf::from(d),
        (None, Some(h)) => Path::new(h).join(".config/millwright"),
        (None, None) => PathBuf::from(".config/millwright"),
    };
    let factory_cmd = get("MW_FACTORY_CMD")
        .map(PathBuf::from)
        .unwrap_or_else(|| scripts.join("factory"));
    let (mut bad, mut seen, mut answered) = (false, false, false);
    for file in factory_files(&dir) {
        let clean = as_factory(env, &file);
        let loaded = load(&scripts, &clean).ok().and_then(|l| {
            let ind = l.get("MW_INDUSTRY").filter(|v| !v.is_empty())?.clone();
            let fac = l.get("MW_FACTORY").filter(|v| !v.is_empty())?.clone();
            Some((ind, fac, l))
        });
        let Some((ind, fac, loaded)) = loaded else {
            eprintln!("millwright: {} does not load; not swept", file.display());
            bad = true;
            continue;
        };
        if ind != industry {
            continue;
        }
        seen = true;
        let start = now_iso();
        let memory = Memory::open(&loaded);
        if let Err(why) = &memory {
            eprintln!("{why}");
        }
        let memory = memory.ok();
        let last = memory
            .as_ref()
            .and_then(|m| match mem::log::last(&m.db, &m.settings, "sweep") {
                Ok(v) => v,
                Err(stop) => {
                    eprintln!("{}", stop.why);
                    None
                }
            })
            .unwrap_or_default();
        let ran = read_factory(&factory_cmd, &clean, &["status", "--sweep"]);
        let reading = read(&ran.stdout);
        match answer(&fac, ran.code, &reading, &ran.stderr) {
            Answer::Held(line) => {
                // Held on purpose: a pass leaves it alone. Not recorded as
                // swept, so a stop from before the hold is still seen once it
                // lifts.
                println!("{line}");
                answered = true;
                continue;
            }
            Answer::Unreadable(line) => {
                // Not recorded as swept: its stops are still to be seen.
                println!("{line}");
                continue;
            }
            Answer::Read => answered = true,
        }
        let asked = memory
            .as_ref()
            .and_then(|m| mem::ask::open_issues(&m.db, &m.settings).ok())
            .unwrap_or_default();
        let st = read_factory(&factory_cmd, &clean, &["stale"]);
        let (stale, stale_asks) = if st.code == 0 {
            let asks = memory
                .as_ref()
                .and_then(|m| mem::ask::stale_ids(&m.db, &m.settings).ok())
                .unwrap_or_default();
            (Ok(read_stale(&st.stdout)), asks)
        } else {
            (Err(st.code), Vec::new())
        };
        let reserved = |n: &str| is_reserved(&loaded, held, n);
        let facts = Facts {
            last: &last,
            asked: &asked,
            stale,
            stale_asks: &stale_asks,
            reserved: &reserved,
        };
        println!("{}", verdict(&fac, &reading, &facts));
        // Every sweep's reading, so a pass can see the trend with
        // `observed disk`.
        let record = |key: &str, value: &str| {
            memory
                .as_ref()
                .is_some_and(|m| mem::log::observe(&m.db, &m.settings, key, value).is_ok())
        };
        if let Some(disk) = disk_reading(&reading)
            && !record("disk", &disk)
        {
            eprintln!("millwright: could not record the disk of {fac}");
        }
        // Read from the health page because the MCP server refused: the page
        // names no stops, so none are seen and the sweep is not recorded.
        if reading.source.is_none() && !record("sweep", &start) {
            eprintln!("millwright: could not record the sweep of {fac}");
        }
    }
    if !seen {
        eprintln!("millwright: no factory of {industry} in {}", dir.display());
    }
    if bad {
        return SETTINGS;
    }
    // A sweep that read no factory told nothing: a caller must not take its
    // silence for an industry with nothing to do.
    if !answered {
        eprintln!("millwright: no factory of {industry} was read");
        return 1;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts<'a>(asked: &'a [String], reserved: &'a dyn Fn(&str) -> bool) -> Facts<'a> {
        Facts {
            last: "2026-06-01T00:00:00Z",
            asked,
            stale: Ok(Vec::new()),
            stale_asks: &[],
            reserved,
        }
    }

    fn judge(sweep: &str) -> String {
        verdict("f", &read(sweep), &facts(&[], &|_| false))
    }

    #[test]
    fn each_reason() {
        assert_eq!(
            judge("health pass\nfree 0\nqueued 1\n"),
            "f ok | free 0, queued 1"
        );
        assert_eq!(
            judge("health pass\nfree 0\nqueued 1\nstopped 7 2026-07-01T00:00:00Z\n"),
            "f park | free 0, queued 1; stopped #7"
        );
        assert_eq!(
            judge("health pass\nfree 0\nqueued 1\nstopped 7 2026-05-01T00:00:00Z\n"),
            "f ok | free 0, queued 1",
            "a stop before the last sweep"
        );
        assert_eq!(
            judge("health pass\nfree 2\nqueued 2\n"),
            "f idle | free 2, queued 2"
        );
        assert_eq!(
            judge("health pass\nfree 2\nqueued 3\n"),
            "f ok | free 2, queued 3"
        );
        assert_eq!(
            judge("health stale no answer since noon\n"),
            "f health | free ?, queued ?; stale no answer since noon"
        );
        assert_eq!(
            judge("health pass\nfree 0\nqueued 1\ndisk / 10 100 20\ndisk /srv 30 100 20\n"),
            "f disk | free 0, queued 1; disk / 0.0 GiB free, floor 0"
        );
        assert_eq!(
            judge("health pass\nfree 0\nqueued 2\nmerges waiting 2 1,2\nmerges merged 0 -\n"),
            "f merges | free 0, queued 2; 2 wait for a merge, none in the window"
        );
    }

    #[test]
    fn stale_work_less_what_waits_on_others() {
        let asked = vec!["14".to_owned()];
        let reserved = |n: &str| n == "22";
        let mut f = facts(&asked, &reserved);
        f.stale = Ok(read_stale(
            "stale issue #21 last=x by=o for=1d mw=- t\n\
             stale pull #40 issue=22 last=x by=o for=1d mw=- draft=no t\n\
             stale pull #41 issue=23 last=x by=o for=1d mw=- draft=no t\n\
             stale issue #14 last=x by=o for=1d mw=- t\n\
             stale issue #23 last=x by=o for=1d mw=2026-01-01T05:00:00Z t\n\
             other line\n",
        ));
        let asks = vec!["3".to_owned()];
        f.stale_asks = &asks;
        assert_eq!(
            verdict("f", &read("health pass\nfree 0\nqueued 1\n"), &f),
            "f stale | free 0, queued 1; stale #21 #41 ask#3"
        );
        f.stale = Err(2);
        assert_eq!(
            verdict("f", &read("health pass\nfree 0\nqueued 1\n"), &f),
            "f ok | free 0, queued 1; stale unknown (exit 2)",
            "the old asks are not read when the stale read failed"
        );
    }

    #[test]
    fn a_held_factory_wins_over_a_failed_read() {
        let r = read("held stopped by tehas: moving\nhealth fail x\n");
        assert_eq!(
            answer("f", 1, &r, ""),
            Answer::Held("f held | stopped by tehas: moving".into())
        );
        assert_eq!(
            answer("f", 0, &read("held \nhealth pass\n"), ""),
            Answer::Read
        );
    }

    #[test]
    fn an_unreadable_line_says_why() {
        let r = read("");
        assert_eq!(
            answer("f", 1, &r, ""),
            Answer::Unreadable("f unreadable | no status (exit 1)".into())
        );
        assert_eq!(
            answer("f", 0, &r, "millwright: gone\nmore\n"),
            Answer::Unreadable("f unreadable | no status (exit 0: gone)".into()),
            "no health line is no status, whatever the exit"
        );
        let long = format!("x: {REFUSED}: {}", "y".repeat(400));
        let Answer::Unreadable(line) = answer("f", 77, &r, &format!("first\n{long}\n")) else {
            panic!("not unreadable");
        };
        assert_eq!(line, format!("f unreadable | refused: {}", cut(&long, 300)));
    }

    #[test]
    fn the_lines_read_as_awk_and_sed_read_them() {
        let r = read(
            "free \nfree 3\nqueued x\nqueued 4\nmerges waiting 2\nmerges waiting 5 a\n\
             disk / 1 2\ndisk /a 1 2 3\nstopped 9\n",
        );
        assert_eq!(r.free, None, "a first free line with no digits is no count");
        assert_eq!(r.queued, Some(4));
        assert_eq!(r.waiting, Some(5.0), "the last merge count counts");
        assert_eq!(r.disks.len(), 1, "a disk line of five fields only");
        assert_eq!(r.stops, [("9".to_owned(), String::new())]);
        assert_eq!(disk_reading(&r).as_deref(), Some("/a=1"));
        assert_eq!(number("12abc"), 12.0);
        assert_eq!(number("x"), 0.0);
    }

    #[test]
    fn only_the_factory_own_settings_go_to_its_reads() {
        let env: HashMap<String, String> = [
            ("PATH", "/bin"),
            ("MW_FACTORY", "f9"),
            ("MW_RESERVED", "1"),
            ("MW_MEMORY", "/m.db"),
            ("MW_CONFIG_DIR", "/c"),
            ("MW_FACTORY_CMD", "/stub"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let e = as_factory(&env, Path::new("/c/f1.env"));
        let mut keys: Vec<&str> = e.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "MW_CONFIG_DIR",
                "MW_FACTORY_CMD",
                "MW_FACTORY_FILE",
                "MW_MEMORY",
                "PATH"
            ]
        );
    }
}
