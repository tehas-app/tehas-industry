//! The `industry` command: the loop that shares each pool between its
//! factories (spec, "The loop"), and making, upgrading, draining, starting,
//! stopping and destroying a factory's machine.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use industry::backend::Incus;
use industry::lifecycle;
use industry::tick::{Memory, tick};
use settings::{Backend, Settings};

const USAGE: &str = "usage: industry loop --repo DIR --state DIR [--once]
       industry status --state DIR [--json]
       industry factory create|upgrade <project> --repo DIR --secrets DIR
       industry factory drain|undrain|start|stop <project> --repo DIR
       industry factory destroy <project> --repo DIR --delete-disk

  loop            every 30 seconds, read each factory's status, decide each
                  pool and set the factories' limits
  status          the pools and factories as the loop left them on its last
                  turn: what each is allowed and why
  factory create  make the factory's machine, or bring it up to date: the
                  container, its instance directory and tokens, then tehas's
                  bootstrap.sh and install.sh. Safe to run again
  factory upgrade move the factory to the tag in its factory.toml: drain,
                  put a checkout at that tag in place, install again,
                  check the tag, undrain. A factory drained before stays
                  drained, and one that fails stays drained
  factory drain   start nothing more and wait until no cycle runs. The drain
                  holds until undrain, also if this command is stopped
  factory undrain clear the drain; the loop sets the factory's limits again
  factory start   start the factory's machine
  factory stop    stop the machine of a drained factory with no cycle running
  factory destroy delete a stopped machine, and with it its disk
  --repo          this repository: industry.toml and factories/
  --state         a directory of the loop's own: its lock and its held clocks
  --secrets       industry's tokens, outside this repository: <project>.env,
                  mode 600, becomes the factory's ~/.config/tehas/env
  --once          one turn, then exit
  --json          the snapshot as the loop wrote it";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Create,
    Upgrade,
    Drain,
    Undrain,
    Start,
    Stop,
    Destroy,
}

enum Args {
    Loop {
        repo: PathBuf,
        state: PathBuf,
        once: bool,
    },
    Status {
        state: PathBuf,
        json: bool,
    },
    Factory {
        op: Op,
        name: String,
        repo: PathBuf,
        secrets: Option<PathBuf>,
        delete_disk: bool,
    },
}

fn args() -> Option<Args> {
    let mut it = std::env::args().skip(1);
    let command = it.next()?;
    let factory = match command.as_str() {
        "loop" => None,
        "status" => {
            let (mut state, mut json) = (None, false);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--state" => state = Some(PathBuf::from(it.next()?)),
                    "--json" => json = true,
                    _ => return None,
                }
            }
            return Some(Args::Status {
                state: state?,
                json,
            });
        }
        "factory" => {
            let op = match it.next()?.as_str() {
                "create" => Op::Create,
                "upgrade" => Op::Upgrade,
                "drain" => Op::Drain,
                "undrain" => Op::Undrain,
                "start" => Op::Start,
                "stop" => Op::Stop,
                "destroy" => Op::Destroy,
                _ => return None,
            };
            Some((op, it.next()?))
        }
        _ => return None,
    };
    let op = factory.as_ref().map(|(op, _)| *op);
    let (mut repo, mut state, mut secrets, mut once, mut delete_disk) =
        (None, None, None, false, false);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--repo" => repo = Some(PathBuf::from(it.next()?)),
            "--state" if op.is_none() => state = Some(PathBuf::from(it.next()?)),
            "--once" if op.is_none() => once = true,
            "--secrets" if matches!(op, Some(Op::Create | Op::Upgrade)) => {
                secrets = Some(PathBuf::from(it.next()?))
            }
            "--delete-disk" if op == Some(Op::Destroy) => delete_disk = true,
            _ => return None,
        }
    }
    Some(match factory {
        None => Args::Loop {
            repo: repo?,
            state: state?,
            once,
        },
        Some((op, name)) => {
            if matches!(op, Op::Create | Op::Upgrade) && secrets.is_none() {
                return None;
            }
            Args::Factory {
                op,
                name,
                repo: repo?,
                secrets,
                delete_disk,
            }
        }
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
    match args {
        Args::Loop { repo, state, once } => run_loop(&repo, &state, once).await,
        Args::Status { state, json } => status(&state, json),
        Args::Factory {
            op,
            name,
            repo,
            secrets,
            delete_disk,
        } => factory(op, &name, &repo, secrets.as_deref(), delete_disk).await,
    }
}

/// Settings, or exit 78 as tehas does for missing or malformed ones: checked
/// before anything touches a factory.
fn first_settings(repo: &Path) -> Result<Settings, ExitCode> {
    settings(repo).map_err(|problems| {
        for p in problems.lines() {
            log(p);
        }
        ExitCode::from(78)
    })
}

async fn factory(
    op: Op,
    name: &str,
    repo: &Path,
    secrets: Option<&Path>,
    delete_disk: bool,
) -> ExitCode {
    let s = match first_settings(repo) {
        Ok(s) => s,
        Err(code) => return code,
    };
    if !s.factories.contains_key(name) {
        log(&format!(
            "no factory {name} in {}/factories",
            repo.display()
        ));
        return ExitCode::from(78);
    }
    let Backend::Incus { user, .. } = &s.backend;
    let backend = Incus { user: user.clone() };
    let runner = industry::create::System;
    let mut say = |line: &str| log(&format!("{name}: {line}"));
    let done = match op {
        Op::Create => {
            let secrets = secrets.unwrap_or(Path::new(""));
            industry::create::create(&runner, &s, repo, secrets, name, &mut say)
                .map(|()| say("installed; install.sh --check passed"))
        }
        Op::Upgrade => {
            let secrets = secrets.unwrap_or(Path::new(""));
            lifecycle::upgrade(&runner, &backend, &s, repo, secrets, name, &mut say).await
        }
        Op::Drain => lifecycle::drain(&backend, name, &mut say).await,
        Op::Undrain => lifecycle::undrain(&backend, name, &mut say).await,
        Op::Start => lifecycle::start(&runner, name, &mut say),
        Op::Stop => lifecycle::stop(&runner, &backend, name, &mut say).await,
        Op::Destroy => lifecycle::destroy(&runner, name, delete_disk, &mut say),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log(&format!("{name}: stopped: {e}"));
            ExitCode::from(1)
        }
    }
}

fn status(state: &Path, json: bool) -> ExitCode {
    let snapshot = match industry::load_status(state) {
        Ok(s) => s,
        Err(e) => {
            log(&e);
            return ExitCode::from(1);
        }
    };
    if json {
        match serde_json::to_string_pretty(&snapshot) {
            Ok(text) => println!("{text}"),
            Err(e) => {
                log(&e.to_string());
                return ExitCode::from(1);
            }
        }
    } else {
        println!("{}", industry::status::render(&snapshot, now()));
    }
    ExitCode::SUCCESS
}

async fn run_loop(repo: &Path, state: &Path, once: bool) -> ExitCode {
    if let Err(code) = first_settings(repo) {
        return code;
    }
    if let Err(e) = std::fs::create_dir_all(state) {
        log(&format!("{}: {e}", state.display()));
        return ExitCode::from(78);
    }
    let _lock = match industry::lock(state) {
        Ok(l) => l,
        Err(e) => {
            log(&e);
            return ExitCode::from(1);
        }
    };
    let mut memory = match industry::load(state) {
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
        let current = match settings(repo) {
            Ok(s) => s,
            Err(problems) => {
                log("the settings are malformed; no limits set this turn:");
                for p in problems.lines() {
                    log(p);
                }
                if once {
                    return ExitCode::from(78);
                }
                continue;
            }
        };
        let Backend::Incus { user, .. } = &current.backend;
        let backend = Incus { user: user.clone() };
        let t = now();
        for line in tick(&backend, &current, &mut memory, t).await {
            log(&line);
        }
        if let Err(e) = industry::save(state, &memory.saved) {
            log(&format!("{}: {e}", state.display()));
        }
        let snapshot = industry::status::snapshot(&current, &memory, t);
        if let Err(e) = industry::save_status(state, &snapshot) {
            log(&format!("{}: {e}", state.display()));
        }
        if once {
            return ExitCode::SUCCESS;
        }
    }
}
