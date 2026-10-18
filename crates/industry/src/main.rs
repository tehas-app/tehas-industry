//! The `industry` command. So far one subcommand: the loop that shares each
//! pool between its factories (spec, "The loop").

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use industry::backend::Incus;
use industry::tick::{Memory, tick};
use settings::{Backend, Settings};

const USAGE: &str = "usage: industry loop --repo DIR --state DIR [--once]

  loop     every 30 seconds, read each factory's status, decide each pool
           and set the factories' limits
  --repo   this repository: industry.toml and factories/
  --state  a directory of the loop's own: its lock and its held clocks
  --once   one turn, then exit";

struct Args {
    repo: PathBuf,
    state: PathBuf,
    once: bool,
}

fn args() -> Option<Args> {
    let mut it = std::env::args().skip(1);
    if it.next().as_deref() != Some("loop") {
        return None;
    }
    let (mut repo, mut state, mut once) = (None, None, false);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--repo" => repo = Some(PathBuf::from(it.next()?)),
            "--state" => state = Some(PathBuf::from(it.next()?)),
            "--once" => once = true,
            _ => return None,
        }
    }
    Some(Args {
        repo: repo?,
        state: state?,
        once,
    })
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn log(line: &str) {
    eprintln!("industry: {line}");
}

fn settings(repo: &Path) -> Result<Settings, String> {
    settings::load(repo).map_err(|p| p.to_string())
}

#[tokio::main]
async fn main() -> ExitCode {
    let Some(args) = args() else {
        eprintln!("{USAGE}");
        // 64: a bad argument, as in tehas.
        return ExitCode::from(64);
    };
    // 78: missing or malformed settings, as in tehas. Checked before
    // anything touches a factory.
    if let Err(problems) = settings(&args.repo) {
        for p in problems.lines() {
            log(p);
        }
        return ExitCode::from(78);
    }
    if let Err(e) = std::fs::create_dir_all(&args.state) {
        log(&format!("{}: {e}", args.state.display()));
        return ExitCode::from(78);
    }
    let _lock = match industry::lock(&args.state) {
        Ok(l) => l,
        Err(e) => {
            log(&e);
            return ExitCode::from(1);
        }
    };
    let mut memory = match industry::load(&args.state) {
        Ok(saved) => Memory {
            saved,
            ..Memory::default()
        },
        Err(e) => {
            log(&e);
            return ExitCode::from(78);
        }
    };

    let period = u64::try_from(control::PERIOD).unwrap_or(30);
    let mut interval = tokio::time::interval(Duration::from_secs(period));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = interval.tick() => {}
            _ = tokio::signal::ctrl_c() => {
                // The limits expire on their own; running cycles go on.
                log("stopped; the limits expire within 90 seconds");
                return ExitCode::SUCCESS;
            }
        }
        // The settings are read again each turn, so a merged change applies
        // without a restart. Malformed ones stop the turn: no limit is set,
        // and the ones held expire.
        let current = match settings(&args.repo) {
            Ok(s) => s,
            Err(problems) => {
                log("the settings are malformed; no limits set this turn:");
                for p in problems.lines() {
                    log(p);
                }
                if args.once {
                    return ExitCode::from(78);
                }
                continue;
            }
        };
        let Backend::Incus { user } = &current.backend;
        let backend = Incus { user: user.clone() };
        for line in tick(&backend, &current, &mut memory, now()).await {
            log(&line);
        }
        if let Err(e) = industry::save(&args.state, &memory.saved) {
            log(&format!("{}: {e}", args.state.display()));
        }
        if args.once {
            return ExitCode::SUCCESS;
        }
    }
}
