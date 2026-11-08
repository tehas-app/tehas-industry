//! What a pi's tools started and left running once that pi is gone: a
//! server started in the background, a command its shell's bound did not
//! reach. Each pi starts with a mark in its environment, which everything
//! it starts inherits, and once it has stopped every process of this user
//! that still carries the mark is killed. A process that cleared its
//! environment escapes this; the next start of the container ends it.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

/// The variable that marks a pi and all it starts.
pub const MARK_ENV: &str = "INDUSTRY_WORKSHOP_PI";

/// How many times the processes are looked for and killed: one may start
/// another while the first round kills it.
const ROUNDS: usize = 3;

/// A new mark for one pi: this service, the factory and a count of the
/// marks made, so neither another pi nor the next start of this one carries
/// it.
pub fn mark(factory: &str) -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}.{factory}.{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// The processes under `proc` (`/proc`) whose environment holds
/// `MARK_ENV=mark`, leaving out `skip`. One whose environment cannot be read,
/// another user's or one gone meanwhile, is left out too.
pub fn marked(proc: &Path, mark: &str, skip: u32) -> Vec<u32> {
    let entry = format!("{MARK_ENV}={mark}");
    let Ok(dir) = std::fs::read_dir(proc) else {
        return Vec::new();
    };
    let mut pids: Vec<u32> = dir
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| *pid != skip)
        .filter(|pid| {
            std::fs::read(proc.join(pid.to_string()).join("environ"))
                .is_ok_and(|env| env.split(|b| *b == 0).any(|e| e == entry.as_bytes()))
        })
        .collect();
    pids.sort_unstable();
    pids
}

/// Kills every process that carries `mark`, and says how many it found.
/// One still dying when the next round looks is counted once.
pub fn kill(mark: &str) -> usize {
    let mut found = BTreeSet::new();
    for _ in 0..ROUNDS {
        let pids = marked(Path::new("/proc"), mark, std::process::id());
        if pids.is_empty() {
            break;
        }
        found.extend(pids.iter().copied());
        // bash's own `kill`, as a `kill` program may not be there. A process
        // gone meanwhile is no error worth a line.
        let _ = Command::new("bash")
            .args(["-c", "kill -KILL -- \"$@\" 2>/dev/null", "bash"])
            .args(pids.iter().map(u32::to_string))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    found.len()
}
