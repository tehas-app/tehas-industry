//! `industry-workshop -c COMMAND`: the shell a millwright session's pi runs
//! its commands with. The session names it as pi's `shellPath`, so pi calls
//! it as it would call bash. It runs COMMAND with bash, but for no longer
//! than `MW_COMMAND_TIMEOUT` seconds: a command that never returns, such as
//! a server started in a command substitution, would hold the pass until a
//! person killed it.
//!
//! pi starts each command in a process group of its own and kills that
//! group when it aborts the call. The command stays in this process's
//! group, so that still reaches all of it. Past the bound this process says
//! why on stderr, which pi hands the session, and kills the group, itself
//! included.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

/// The variable that carries the bound to the shell, in seconds. The
/// session sets it in pi's environment from the factory's `millwright.env`.
pub const BOUND_ENV: &str = "MW_COMMAND_TIMEOUT";

/// How often the shell looks to see whether the command has exited.
const POLL: Duration = Duration::from_millis(50);

/// The bound from `BOUND_ENV` as the environment holds it: the default when
/// it is unset, and an error when it is not a value the settings allow.
pub fn bound(value: Option<&str>) -> Result<Duration, String> {
    let Some(v) = value else {
        return Ok(Duration::from_secs(
            settings::COMMAND_TIMEOUT_DEFAULT.into(),
        ));
    };
    settings::command_timeout_value(v)
        .map(|n| Duration::from_secs(n.into()))
        .ok_or_else(|| {
            format!(
                "{BOUND_ENV} {v:?} is not a whole number of seconds from {} to {}, so the command did not run",
                settings::COMMAND_TIMEOUT_MIN,
                settings::COMMAND_TIMEOUT_MAX
            )
        })
}

/// Whether `/proc/<pid>/stat`, as `stat`, says process `pid` leads its own
/// process group. The command name can hold spaces and parentheses, so the
/// fields are read after the last `)`: state, parent, group.
pub fn leads_group(stat: &str, pid: u32) -> bool {
    let Some((_, rest)) = stat.rsplit_once(')') else {
        return false;
    };
    rest.split_whitespace()
        .nth(2)
        .and_then(|g| g.parse::<u32>().ok())
        == Some(pid)
}

/// What the session reads when a command ran past `bound`.
pub fn stopped(bound: Duration) -> String {
    format!(
        "industry-workshop: this command ran for {} seconds, the most {BOUND_ENV} allows, and was killed with everything it started. \
         A command must return: start a server or a long wait in the background with a bound of its own, and stop it in the same command.",
        bound.as_secs()
    )
}

/// Runs `command` as `bash -c` does, within the bound, and gives the exit
/// code to exit with. A bound that does not read, or a process that does
/// not lead its own group, runs nothing: killing the group would then reach
/// whoever started this.
pub fn run(command: &str) -> u8 {
    let bound = match bound(std::env::var(BOUND_ENV).ok().as_deref()) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("industry-workshop: {e}");
            return 2;
        }
    };
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    if !leads_group(&stat, std::process::id()) {
        eprintln!(
            "industry-workshop: -c runs only as the leader of a process group of its own, as pi starts its shell, so the command did not run"
        );
        return 2;
    }
    let mut child = match Command::new("bash").arg("-c").arg(command).spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("industry-workshop: bash: {e}");
            return 127;
        }
    };
    let by = Instant::now() + bound;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return code(status),
            Ok(None) if Instant::now() < by => thread::sleep(POLL),
            Ok(None) => break,
            Err(e) => {
                eprintln!("industry-workshop: waiting for the command: {e}");
                break;
            }
        }
    }
    eprintln!("{}", stopped(bound));
    // bash's own `kill`, as in millwright's bounded runs: a `kill` program
    // may not be there. Group 0 is this one, so this process goes too.
    let _ = Command::new("bash").args(["-c", "kill -KILL 0"]).status();
    let _ = child.kill();
    let _ = child.wait();
    137
}

/// A shell's exit code for `status`: 128 and the signal for a killed
/// command, as bash gives it.
fn code(status: ExitStatus) -> u8 {
    use std::os::unix::process::ExitStatusExt;
    let n = status
        .code()
        .or_else(|| status.signal().map(|s| 128 + s))
        .unwrap_or(1);
    u8::try_from(n).unwrap_or(1)
}

/// Where pi reads its settings, and the shell they should name.
#[derive(Debug, Clone)]
pub struct PiShell {
    /// pi's `settings.json`, under its agent directory.
    pub settings: PathBuf,
    /// The program pi runs commands with: this one, which takes `-c`.
    pub program: PathBuf,
}

impl PiShell {
    /// Sets `shellPath` in pi's settings to `program`, keeping everything
    /// else they hold, before a pi starts. A file that is not a JSON object
    /// is an error: pi would then run its commands with no bound. Staged
    /// copies that killed writers left beside the file go first.
    pub fn install(&self) -> Result<(), String> {
        sweep_staged(&self.settings);
        let at = self.settings.display();
        let mut doc = match std::fs::read_to_string(&self.settings) {
            Ok(text) => serde_json::from_str::<Value>(&text)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(|| {
                    format!("{at}: not a JSON object, so pi's shellPath cannot be set in it")
                })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Object(Default::default()),
            Err(e) => return Err(format!("{at}: {e}")),
        };
        let program = self
            .program
            .to_str()
            .ok_or_else(|| format!("{}: not UTF-8", self.program.display()))?;
        if doc["shellPath"] == program {
            return Ok(());
        }
        doc["shellPath"] = Value::from(program);
        let text = serde_json::to_string_pretty(&doc).expect("a JSON object is JSON");
        write_whole(&self.settings, &text).map_err(|e| format!("{at}: {e}"))
    }
}

/// Removes the staged copies of `path` that a writer killed before its
/// rename left beside it: only files named `.<name>.tmp.<pid>.<n>`, as
/// `settings::write_atomic` names them, whose process is gone. A file of a
/// live process may still be renamed, and any other file is not this
/// write's, so both stay. Best effort: what cannot be read or removed stays.
fn sweep_staged(path: &Path) {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let prefix = format!(".{name}.tmp.");
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(pid) = file
            .to_str()
            .and_then(|f| f.strip_prefix(&prefix))
            .and_then(|rest| rest.split_once('.'))
            .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|(pid, _)| pid.parse::<u32>().ok().filter(|p| p.to_string() == pid))
        else {
            continue;
        };
        let is_file = entry.file_type().is_ok_and(|t| t.is_file());
        if is_file && !Path::new("/proc").join(pid.to_string()).exists() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Writes `path` into a file of its own, then moves it over the old one, so
/// a pi starting meanwhile reads the old file or the new one, whole.
fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    settings::write_atomic(path, format!("{text}\n").as_bytes(), 0o600)
}
