//! `industry-patrol`: the night guard's commands (spec
//! `docs/specs/2026-11-08-night-guard.md`). The library holds the logic;
//! this reads the arguments, loads the settings and prints.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use patrol::copy::Copy;
use patrol::fetch::Https;
use patrol::next::{self, Target};
use patrol::provenance::{Outcome, Tools};
use patrol::record::{self, Scan, Store};
use patrol::sandbox::{self, Sandbox};
use patrol::scan::{Options, Report};
use patrol::{clone, copy, crates, provenance, scan, targets};
use web_kit::now;

const USAGE: &str =
    "usage: industry-patrol sync [--target OWNER/NAME --clone DIR] [--dir DIR] [--settings DIR]
       industry-patrol scan OWNER/NAME --clone DIR [--json] [--dir DIR] [--settings DIR]
       industry-patrol next [--clone OWNER/NAME=DIR]... [--dir DIR] [--settings DIR]
       industry-patrol done OWNER/NAME COPY-DATE LOCKFILE=SHA256... [BACKLOG#N]...
                            [--dir DIR] [--settings DIR]
       industry-patrol sandbox [--env NAME=VALUE]... -- PROGRAM [ARG]...

  sync    bring the advisory copy up to date, and the pinned scanner when
          its pin changed; prints the copy's age. With --target, also fetch
          the crates the target's Rust build needs at the tag a scan reads,
          from the clone, so the scan can build it offline; nothing is
          built. Needs the network, no credentials.
  scan    the target's lockfiles at its newest release tag (its default
          branch without one), read from the clone, against the copy, in a
          sandbox with no network; prints the candidates and whether our
          code reaches each, from a build of a Rust target in the same
          sandbox, with the severity to file it at, and records what it
          read. Unknown counts as reached.
  next    prints the target to patrol next, or nothing when none is due;
          why goes to stderr. Each --clone is read for that target's
          lockfiles at its newest tag; a target without one counts as
          changed.
  done    records a finished patrol of the target: the copy's sync time
          and the lockfiles as its last scan gave them, and the backlog
          items it filed.
  sandbox run PROGRAM in the scan's sandbox. The scan starts it through
          sudo, as root: it drops to patrol-scan before PROGRAM runs.

  --dir       the patrol's folder (default /var/lib/industry-patrol)
  --settings  the folder that holds industry.toml (default: the folder
              /var/lib/industry-patrol/settings-dir names, which
              workshop create writes, else
              /var/lib/industry-workshop/settings)

Exit: 0 done, 1 stopped before it reported anything, 64 a bad argument.
sandbox exits with PROGRAM's code, or 125 when the sandbox cannot be made.";

struct Args {
    verb: String,
    words: Vec<String>,
    /// `sync`'s target, whose crates it fetches from the one `--clone`.
    target: Option<String>,
    clones: Vec<String>,
    json: bool,
    dir: PathBuf,
    settings: PathBuf,
}

fn args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let verb = it.next().ok_or("no command")?;
    let mut a = Args {
        verb,
        words: Vec::new(),
        target: None,
        clones: Vec::new(),
        json: false,
        dir: PathBuf::from(patrol::DIR),
        settings: patrol::default_settings(Path::new(patrol::SETTINGS_FILE)),
    };
    while let Some(x) = it.next() {
        let mut value = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match x.as_str() {
            "--clone" => a.clones.push(value("--clone")?),
            "--dir" => a.dir = PathBuf::from(value("--dir")?),
            "--settings" => a.settings = PathBuf::from(value("--settings")?),
            "--json" => a.json = true,
            "--target" if a.verb == "sync" => a.target = Some(value("--target")?),
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            s => a.words.push(s.to_owned()),
        }
    }
    let (words, clones, json) = (a.words.len(), a.clones.len(), a.json);
    match a.verb.as_str() {
        "sync" if words > 0 || json => {
            Err("sync takes only --target, --clone, --dir and --settings".to_owned())
        }
        "sync" if clones > 1 => Err("sync takes one --clone DIR".to_owned()),
        "sync" if a.target.is_some() != (clones == 1) => {
            Err("sync --target and --clone go together".to_owned())
        }
        "sync" => Ok(a),
        "scan" if words == 0 => Err("scan needs a target, OWNER/NAME".to_owned()),
        "scan" if words > 1 => Err(format!("one target only, not also {}", a.words[1])),
        "scan" if clones != 1 => Err("scan needs one --clone DIR".to_owned()),
        "scan" => Ok(a),
        "next" if words > 0 || json => {
            Err("next takes only --clone, --dir and --settings".to_owned())
        }
        "next" => Ok(a),
        "done" if clones > 0 || json => {
            Err("done takes only its words, --dir and --settings".to_owned())
        }
        "done" if words < 3 => {
            Err("done needs a target, the copy date and at least one LOCKFILE=SHA256".to_owned())
        }
        "done" => Ok(a),
        v => Err(format!("unknown command {v}")),
    }
}

/// `done`'s words: the target, the copy's sync time, the lockfiles and
/// the items filed. Anything else is a bad argument.
struct Done {
    target: String,
    copy_synced_at: i64,
    lockfiles: BTreeMap<String, String>,
    filed: Vec<String>,
}

fn done_args(words: &[String]) -> Result<Done, String> {
    let [target, date, rest @ ..] = words else {
        return Err("done needs a target and the copy date".to_owned());
    };
    let copy_synced_at = record::copy_date(date)?;
    let mut lockfiles = BTreeMap::new();
    let mut filed = Vec::new();
    for w in rest {
        if let Some(item) = record::filed_arg(w) {
            filed.push(item);
            continue;
        }
        let (path, sha) = record::lockfile_arg(w)?;
        if lockfiles.insert(path.clone(), sha).is_some() {
            return Err(format!("lockfile {path} is given twice"));
        }
    }
    if lockfiles.is_empty() {
        return Err("done needs at least one LOCKFILE=SHA256".to_owned());
    }
    Ok(Done {
        target: target.clone(),
        copy_synced_at,
        lockfiles,
        filed,
    })
}

/// `next`'s `--clone OWNER/NAME=DIR`s, by target.
fn next_clones(clones: &[String]) -> Result<BTreeMap<String, PathBuf>, String> {
    let mut out = BTreeMap::new();
    for c in clones {
        let (target, dir) = c
            .split_once('=')
            .filter(|(t, d)| t.contains('/') && !d.is_empty())
            .ok_or_else(|| format!("--clone {c:?} is not OWNER/NAME=DIR"))?;
        if out.insert(target.to_owned(), PathBuf::from(dir)).is_some() {
            return Err(format!("--clone of {target} is given twice"));
        }
    }
    Ok(out)
}

fn main() -> ExitCode {
    let raw: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    match raw.first().and_then(|v| v.to_str()) {
        Some("sandbox") => return ExitCode::from(sandbox::outer(&raw[1..])),
        Some("sandbox-inside") => return ExitCode::from(sandbox::inside(&raw[1..])),
        _ => {}
    }
    let parsed = args().and_then(|a| {
        let extra = match a.verb.as_str() {
            "done" => Some(Extra::Done(done_args(&a.words)?)),
            "next" => Some(Extra::Next(next_clones(&a.clones)?)),
            _ => None,
        };
        Ok((a, extra))
    });
    let (a, extra) = match parsed {
        Ok(p) => p,
        Err(why) => {
            eprintln!("industry-patrol: {why}\n{USAGE}");
            return ExitCode::from(64);
        }
    };
    let done = match (a.verb.as_str(), extra) {
        ("sync", _) => sync(&a),
        (_, Some(Extra::Done(d))) => done_cmd(&a, &d),
        (_, Some(Extra::Next(c))) => next_cmd(&a, &c),
        _ => scan_cmd(&a),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("industry-patrol: {why}");
            ExitCode::FAILURE
        }
    }
}

enum Extra {
    Done(Done),
    Next(BTreeMap<String, PathBuf>),
}

fn when(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .map(|d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_else(|| t.to_string())
}

fn hours(secs: i64) -> String {
    format!("{} hours", secs.max(0) / 3600)
}

fn settings(a: &Args) -> Result<settings::Settings, String> {
    let s = settings::load(&a.settings).map_err(|p| format!("settings:\n{p}"))?;
    for n in &s.notes {
        eprintln!("industry-patrol: note: {n}");
    }
    Ok(s)
}

fn sync(a: &Args) -> Result<(), String> {
    let s = settings(a)?;
    targets::patrol(&s)?;
    // A target, and the toolchain to fetch its crates with, are checked
    // before anything is downloaded.
    let fetch_for = match (&a.target, a.clones.first()) {
        (Some(target), Some(clone)) => {
            let clone = std::path::Path::new(clone);
            targets::check(&s, target)?;
            let toolchain =
                s.patrol.as_ref().and_then(|p| p.toolchain.clone()).ok_or(
                    "no [patrol] toolchain in industry.toml: the crates cannot be fetched",
                )?;
            Some((target, clone, toolchain))
        }
        _ => None,
    };
    let old_age = |e: String| match Copy::open(&a.dir) {
        Ok(c) => format!("{e}\nthe copy there stays, {} old", hours(c.age(now()))),
        Err(_) => e,
    };
    let fetch = Https::new()?;
    let tools = Tools::pinned(std::env::consts::ARCH)?;
    let scanner = provenance::sync_scanner(&a.dir, &tools, &fetch).map_err(old_age)?;
    let c = copy::sync(&a.dir, &fetch, now()).map_err(old_age)?;
    let m = c.meta();
    for (eco, list) in &m.advisories {
        println!("{eco}: {} advisories", list.len());
    }
    println!(
        "scanner: {} {}",
        tools.tag,
        match scanner {
            Outcome::Kept => "already in place",
            Outcome::Replaced => "downloaded, its sha256 and provenance checked",
        }
    );
    println!(
        "the copy was synced at {}; it is {} old",
        when(c.synced_at()),
        hours(c.age(now()))
    );
    if let Some((target, clone, toolchain)) = fetch_for {
        match crates::fetch(target, clone, &a.dir, &toolchain, now())? {
            Some(f) => println!(
                "crates: fetched for {target} at {} ({})",
                f.reference,
                f.commit.get(..12).unwrap_or(&f.commit)
            ),
            None => println!("crates: {target} has no Cargo.lock to build; nothing to fetch"),
        }
    }
    Ok(())
}

fn scan_cmd(a: &Args) -> Result<(), String> {
    let target = a.words.first().map(String::as_str).unwrap_or_default();
    let clone = a
        .clones
        .first()
        .map_or(std::path::Path::new("."), std::path::Path::new);
    let s = settings(a)?;
    targets::check(&s, target)?;
    let o = Options {
        dir: a.dir.clone(),
        scanner: patrol::scanner(&a.dir)?,
        sandbox: Sandbox::workshop(),
        now: now(),
        toolchain: s.patrol.as_ref().and_then(|p| p.toolchain.clone()),
    };
    let r = scan::scan(target, clone, &o)?;
    Store::open(&a.dir)?.save_scan(&Scan {
        target: r.target.clone(),
        tag: r.reference.clone(),
        commit: r.commit.clone(),
        copy_synced_at: r.copy_synced_at,
        lockfiles: r
            .lockfiles
            .iter()
            .map(|l| (l.path.clone(), l.sha256.clone()))
            .collect(),
        packages: r.packages.clone(),
        not_covered: r
            .not_covered
            .iter()
            .map(|l| (l.path.clone(), l.sha256.clone()))
            .collect(),
    })?;
    if a.json {
        let text = serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?;
        println!("{text}");
    } else {
        print!("{}", table(&r));
    }
    Ok(())
}

fn next_cmd(a: &Args, clones: &BTreeMap<String, PathBuf>) -> Result<(), String> {
    let s = settings(a)?;
    let names = targets::patrolled(&s)?;
    for t in clones.keys() {
        if let Err(why) = targets::check(&s, t) {
            eprintln!("industry-patrol: note: --clone of {t} is not read: {why}");
        }
    }
    let copy = Copy::open(&a.dir)?;
    let records = Store::open(&a.dir)?.records()?;
    let list: Vec<Target> = names
        .into_iter()
        .map(|name| {
            let lockfiles = match clones.get(&name) {
                None => None,
                Some(dir) => match clone::lockfile_hashes(dir) {
                    Ok(h) => Some(h),
                    Err(e) => {
                        eprintln!("industry-patrol: note: {name}'s lockfiles are not read: {e}");
                        None
                    }
                },
            };
            Target { name, lockfiles }
        })
        .collect();
    match next::due(&list, &records, &copy.index()) {
        Some(d) => {
            println!("{}", d.target);
            eprintln!("industry-patrol: {} is due: {}", d.target, d.why());
        }
        None => eprintln!("industry-patrol: nothing is due"),
    }
    Ok(())
}

fn done_cmd(a: &Args, d: &Done) -> Result<(), String> {
    let s = settings(a)?;
    targets::check(&s, &d.target)?;
    let r =
        Store::open(&a.dir)?.done(&d.target, d.copy_synced_at, &d.lockfiles, &d.filed, now())?;
    println!(
        "recorded: {} at {} against the copy of {}, {} lockfiles, {} filed",
        r.target,
        r.tag,
        when(r.copy_synced_at),
        r.lockfiles.len(),
        r.filed.len()
    );
    Ok(())
}

fn table(r: &Report) -> String {
    let short = r.commit.get(..12).unwrap_or(&r.commit);
    let mut out = format!(
        "{} at {} ({short}), against the copy of {}\n",
        r.target,
        r.reference,
        when(r.copy_synced_at)
    );
    let read: Vec<&str> = r.lockfiles.iter().map(|l| l.path.as_str()).collect();
    out.push_str(&format!("read: {}\n", read.join(", ")));
    for n in &r.not_covered {
        out.push_str(&format!(
            "not covered: {}, the scanner does not read it\n",
            n.path
        ));
    }
    if let Some(n) = &r.reach_note {
        out.push_str(&format!("reach: unknown for the Rust candidates: {n}\n"));
    }
    if r.candidates.is_empty() {
        out.push_str("no candidates\n");
        return out;
    }
    let rows: Vec<[String; 7]> = r
        .candidates
        .iter()
        .map(|c| {
            [
                c.advisory.clone(),
                c.package.clone(),
                c.version.clone(),
                c.fixed.clone().unwrap_or_else(|| "-".to_owned()),
                c.reach.as_str().to_owned(),
                c.severity.as_str().to_owned(),
                c.lockfile.clone(),
            ]
        })
        .collect();
    let head = [
        "ADVISORY",
        "DEPENDENCY",
        "VERSION",
        "FIXED",
        "REACH",
        "SEVERITY",
        "LOCKFILE",
    ]
    .map(str::to_owned);
    let mut width = [0usize; 7];
    for row in std::iter::once(&head).chain(rows.iter()) {
        for (w, cell) in width.iter_mut().zip(row) {
            *w = (*w).max(cell.len());
        }
    }
    for row in std::iter::once(&head).chain(rows.iter()) {
        let line: Vec<String> = row
            .iter()
            .zip(width)
            .map(|(cell, w)| format!("{cell:w$}"))
            .collect();
        out.push_str(line.join("  ").trim_end());
        out.push('\n');
    }
    out
}
