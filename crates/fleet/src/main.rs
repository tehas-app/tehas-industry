//! industry-fleet, on the laptop. So far: `init-keys`, `unlock` and
//! `status`.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};

use fleet::approval::{self, Made};
use fleet::rollout::{self, Answer};
use fleet::{Output, Runner};

const USAGE: &str = "usage: industry-fleet init-keys <industry>
       industry-fleet unlock [--force] <industry>
       industry-fleet status <industry>

  init-keys <industry>   make the industry's approval key when it has none,
                         under $XDG_CONFIG_HOME/industry-fleet/keys (or
                         ~/.config/industry-fleet/keys), readable by you only
  unlock <industry>      void the approval ticket on the industry's host, so
                         a running rollout ends itself before its next step,
                         as on expiry, and no step is cut short. --force also
                         clears the lock a run that died left; a live holder
                         is left alone
  status <industry>      the rollout unit and how to follow it, the ticket
                         and when it expires, and the lock and who holds it";

/// The programs as they are, on this laptop.
struct System;

fn output(o: std::process::Output) -> Output {
    Output {
        status: o.status.code(),
        stdout: o.stdout,
        stderr: String::from_utf8_lossy(&o.stderr)
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned(),
    }
}

impl Runner for System {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map(output)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let status = Command::new(program).args(args).status()?;
        Ok(Output {
            status: status.code(),
            stdout: Vec::new(),
            stderr: String::new(),
        })
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut s) = child.stdin.take() {
            s.write_all(stdin)?;
        }
        child.wait_with_output().map(output)
    }
}

fn answered(a: Result<Answer, String>) -> ExitCode {
    match a {
        Ok(a) => {
            a.lines.iter().for_each(|l| println!("{l}"));
            ExitCode::from(a.code)
        }
        Err(e) => {
            eprintln!("industry-fleet: {e}");
            ExitCode::from(1)
        }
    }
}

fn config() -> Result<PathBuf, String> {
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    absolute("XDG_CONFIG_HOME")
        .or_else(|| absolute("HOME").map(|h| h.join(".config")))
        .ok_or_else(|| "neither XDG_CONFIG_HOME nor HOME is set to an absolute path".to_owned())
}

fn init_keys(industry: &str) -> Result<Made, String> {
    let dir = approval::key_dir(&config()?);
    let here = std::env::current_dir().map_err(|e| format!("the current directory: {e}"))?;
    approval::init_key(&dir, industry, approval::key_repository(&here).as_deref())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["init-keys", industry] => match init_keys(industry) {
            Ok(Made::Made(p)) => {
                println!("made {}", p.display());
                ExitCode::SUCCESS
            }
            Ok(Made::Kept(p)) => {
                println!("kept {}", p.display());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("industry-fleet: {e}");
                ExitCode::from(1)
            }
        },
        ["unlock", industry] => answered(rollout::unlock_on_host(&System, industry, false)),
        ["unlock", "--force", industry] => {
            answered(rollout::unlock_on_host(&System, industry, true))
        }
        ["status", industry] => answered(rollout::status(&System, industry)),
        ["help" | "--help" | "-h"] => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
