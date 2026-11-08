//! `industry-patrol`: the night guard's commands (spec
//! `docs/specs/2026-11-08-night-guard.md`). The library holds the logic;
//! this reads the arguments, loads the settings and prints.

use std::path::PathBuf;
use std::process::ExitCode;

use patrol::copy::Copy;
use patrol::fetch::Https;
use patrol::provenance::{Outcome, Tools};
use patrol::sandbox::{self, Sandbox};
use patrol::scan::{Options, Report};
use patrol::{copy, crates, provenance, scan, targets};

const USAGE: &str =
    "usage: industry-patrol sync [--target OWNER/NAME --clone DIR] [--dir DIR] [--settings DIR]
       industry-patrol scan OWNER/NAME --clone DIR [--json] [--dir DIR] [--settings DIR]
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
          sandbox. Unknown counts as reached.
  sandbox run PROGRAM in the scan's sandbox. The scan starts it through
          sudo, as root: it drops to patrol-scan before PROGRAM runs.

  --dir       the patrol's folder (default /var/lib/industry-patrol)
  --settings  the folder that holds industry.toml
              (default /var/lib/industry-workshop/settings)

Exit: 0 done, 1 stopped before it reported anything, 64 a bad argument.
sandbox exits with PROGRAM's code, or 125 when the sandbox cannot be made.";

struct Args {
    verb: String,
    target: Option<String>,
    clone: Option<PathBuf>,
    json: bool,
    dir: PathBuf,
    settings: PathBuf,
}

fn args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let verb = it.next().ok_or("no command")?;
    let mut a = Args {
        verb,
        target: None,
        clone: None,
        json: false,
        dir: PathBuf::from(patrol::DIR),
        settings: PathBuf::from(patrol::SETTINGS),
    };
    while let Some(x) = it.next() {
        let mut value = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match x.as_str() {
            "--clone" => a.clone = Some(PathBuf::from(value("--clone")?)),
            "--dir" => a.dir = PathBuf::from(value("--dir")?),
            "--settings" => a.settings = PathBuf::from(value("--settings")?),
            "--json" => a.json = true,
            "--target" if a.verb == "sync" => a.target = Some(value("--target")?),
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            s if a.target.is_none() => a.target = Some(s.to_owned()),
            s => return Err(format!("one target only, not also {s}")),
        }
    }
    match a.verb.as_str() {
        "sync" if a.json => Err("sync takes no --json".to_owned()),
        "sync" if a.target.is_some() != a.clone.is_some() => {
            Err("sync --target and --clone go together".to_owned())
        }
        "sync" => Ok(a),
        "scan" if a.target.is_none() => Err("scan needs a target, OWNER/NAME".to_owned()),
        "scan" if a.clone.is_none() => Err("scan needs --clone DIR".to_owned()),
        "scan" => Ok(a),
        v => Err(format!("unknown command {v}")),
    }
}

fn main() -> ExitCode {
    let raw: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    match raw.first().and_then(|v| v.to_str()) {
        Some("sandbox") => return ExitCode::from(sandbox::outer(&raw[1..])),
        Some("sandbox-inside") => return ExitCode::from(sandbox::inside(&raw[1..])),
        _ => {}
    }
    let a = match args() {
        Ok(a) => a,
        Err(why) => {
            eprintln!("industry-patrol: {why}\n{USAGE}");
            return ExitCode::from(64);
        }
    };
    let done = match a.verb.as_str() {
        "sync" => sync(&a),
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

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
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
    let fetch_for = match (&a.target, &a.clone) {
        (Some(target), Some(clone)) => {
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
    let target = a.target.as_deref().unwrap_or_default();
    let clone = a.clone.as_deref().unwrap_or(std::path::Path::new("."));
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
    if a.json {
        let text = serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?;
        println!("{text}");
    } else {
        print!("{}", table(&r));
    }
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
        out.push_str(&format!("not covered: {n}, the scanner does not read it\n"));
    }
    if let Some(n) = &r.reach_note {
        out.push_str(&format!("reach: unknown for the Rust candidates: {n}\n"));
    }
    if r.candidates.is_empty() {
        out.push_str("no candidates\n");
        return out;
    }
    let rows: Vec<[String; 6]> = r
        .candidates
        .iter()
        .map(|c| {
            [
                c.advisory.clone(),
                c.package.clone(),
                c.version.clone(),
                c.fixed.clone().unwrap_or_else(|| "-".to_owned()),
                c.reach.as_str().to_owned(),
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
        "LOCKFILE",
    ]
    .map(str::to_owned);
    let mut width = [0usize; 6];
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
