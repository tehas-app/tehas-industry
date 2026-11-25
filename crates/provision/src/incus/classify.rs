//! How Incus's answers read, and nothing else reads them: its state JSON,
//! the words of its refusals, and the numbers the guest prints for a
//! question the adapter asks.

use std::io;
use std::net::Ipv4Addr;
use std::time::Duration;

use serde::Deserialize;

use crate::backend::Output;
use crate::machines::{Fault, Op, Presence, Refusal, Said, Sent, Version};

/// The part of `query /1.0/instances/<n>/state` the adapter reads.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct State {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    disk: Option<Disks>,
}

#[derive(Debug, Default, Deserialize)]
struct Disks {
    #[serde(default)]
    root: Option<Disk>,
}

#[derive(Debug, Default, Deserialize)]
struct Disk {
    #[serde(default)]
    usage: Option<u64>,
}

/// The state document, or why it does not read.
pub(crate) fn parse_state(stdout: &[u8]) -> Result<State, String> {
    serde_json::from_slice(stdout).map_err(|e| e.to_string())
}

impl State {
    /// Running or stopped; any other status does not read, so it is never
    /// taken for either.
    pub(crate) fn presence(&self) -> Result<Presence, String> {
        match self.status.as_deref() {
            Some("Running") => Ok(Presence::Running),
            Some("Stopped") => Ok(Presence::Stopped),
            other => Err(format!("{other:?} is neither running nor stopped")),
        }
    }

    /// What the root disk holds, in bytes.
    pub(crate) fn root_usage(&self) -> Option<u64> {
        self.disk.as_ref()?.root.as_ref()?.usage
    }
}

/// A call that got no answer, or could not be made.
pub(crate) fn io(op: Op, e: &io::Error, bound: Duration) -> Fault {
    let said = Said::new(&e.to_string());
    if e.kind() == io::ErrorKind::TimedOut {
        return Fault::NoAnswer {
            op,
            bound,
            sent: if op.writes() { Sent::Maybe } else { Sent::No },
            said,
        };
    }
    Fault::Unreachable(said)
}

/// What the local daemon says when it cannot be reached.
fn unreachable(stderr: &str) -> bool {
    stderr.contains("connect to local daemon")
        || stderr.contains("unix.socket")
        || stderr.contains("permission denied")
}

/// An Incus command that exited non-zero, read by what it said. Anything
/// unknown is a refusal of the request, never a missing machine.
pub(crate) fn failed(out: &Output) -> Fault {
    let said = Said::new(&out.failure());
    let e = out.stderr.as_str();
    if unreachable(e) {
        Fault::Unreachable(said)
    } else if e.contains("not found") {
        Fault::NotFound(said)
    } else if e.contains("already exists") {
        Fault::Refused(Refusal::Exists, said)
    } else if e.contains("is not running") {
        Fault::NotRunning(said)
    } else if e.contains("is currently running") || e.contains("is running") {
        Fault::Refused(Refusal::Running, said)
    } else if e.contains("in use") {
        Fault::Refused(Refusal::InUse, said)
    } else {
        Fault::Refused(Refusal::Invalid, said)
    }
}

/// A start of a machine that runs, or a stop of one that is stopped: what
/// was asked for holds.
pub(crate) fn already(out: &Output) -> bool {
    out.stderr.contains("already running") || out.stderr.contains("already stopped")
}

/// Incus's own refusal of an `exec`, told apart from a guest command that
/// exits 1 and prints an `Error:` line of its own: exit 1, an `Error:` line,
/// and one of the few things Incus refuses an exec for. Anything else is the
/// guest's answer.
pub(crate) fn exec_refused(out: &Output) -> Option<Fault> {
    let e = out.stderr.as_str();
    if out.status != Some(1) || !e.starts_with("Error: ") {
        return None;
    }
    let incus =
        e == "Error: Instance not found" || e == "Error: Instance is not running" || unreachable(e);
    incus.then(|| failed(out))
}

/// `cat`'s own word for a file that is not there. `incus exec` failing for
/// any other reason is not a missing file.
pub(crate) fn missing_file(out: &Output) -> bool {
    out.status == Some(1)
        && out.stderr.starts_with("cat:")
        && out.stderr.ends_with("No such file or directory")
}

/// The first line of an answer, trimmed.
pub(crate) fn line(stdout: &[u8]) -> String {
    crate::backend::first_line(stdout)
}

pub(crate) fn number<T: std::str::FromStr>(stdout: &[u8]) -> Option<T> {
    String::from_utf8_lossy(stdout).trim().parse().ok()
}

/// `limits.memory` in MiB: whole MiB only.
pub(crate) fn memory_mib(value: &str) -> Option<u32> {
    let bytes = crate::create::memory_bytes(value)?;
    if !bytes.is_multiple_of(1 << 20) {
        return None;
    }
    u32::try_from(bytes >> 20).ok()
}

/// `incus --version`: `7.2`, or the client's line of a longer answer.
pub(crate) fn version(text: &str) -> Option<Version> {
    let v = match text.lines().find(|l| l.starts_with("Client version:")) {
        Some(line) => line.split(':').nth(1)?.trim(),
        None => text.trim(),
    };
    let mut parts = v.split('.');
    let major = parts.next()?.trim().parse().ok()?;
    let minor = parts
        .next()?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()?;
    Some(Version { major, minor })
}

/// `a.b.c.d/p`, the bridge's `ipv4.address`.
pub(crate) fn address(text: &str) -> Option<(Ipv4Addr, u8)> {
    let (ip, prefix) = text.trim().split_once('/')?;
    let prefix: u8 = prefix.parse().ok()?;
    (prefix <= 32).then_some(())?;
    Some((ip.parse().ok()?, prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(status: i32, stderr: &str) -> Output {
        Output {
            status: Some(status),
            stdout: Vec::new(),
            stderr: stderr.to_owned(),
        }
    }

    #[test]
    fn a_refusal_reads_by_its_words() {
        let f = failed(&out(1, "Error: Instance not found"));
        assert!(matches!(f, Fault::NotFound(_)));
        assert_eq!(f.to_string(), "exit 1: Error: Instance not found");
        assert!(matches!(
            failed(&out(1, "Error: Failed to connect to local daemon")),
            Fault::Unreachable(_)
        ));
        assert!(matches!(
            failed(&out(
                1,
                "Error: The instance is currently running, stop it first"
            )),
            Fault::Refused(Refusal::Running, _)
        ));
        assert!(matches!(
            failed(&out(1, "Error: something new")),
            Fault::Refused(Refusal::Invalid, _)
        ));
    }

    #[test]
    fn a_guest_error_line_is_the_guest_s() {
        assert!(exec_refused(&out(1, "Error: Instance is not running")).is_some());
        assert!(exec_refused(&out(1, "Error: the guest's own words")).is_none());
        assert!(exec_refused(&out(3, "Error: Instance not found")).is_none());
        assert!(exec_refused(&out(1, "cat: /x: No such file or directory")).is_none());
    }

    #[test]
    fn only_cat_says_a_file_is_missing() {
        assert!(missing_file(&out(1, "cat: /a: No such file or directory")));
        assert!(!missing_file(&out(1, "Error: Instance not found")));
    }

    #[test]
    fn numbers_and_versions_read_or_fail() {
        assert_eq!(memory_mib("8GiB"), Some(8192));
        assert_eq!(memory_mib("512MiB"), Some(512));
        assert_eq!(memory_mib("lots"), None);
        assert_eq!(
            version("Client version: 7.2\nServer version: 7.2\n"),
            Some(Version { major: 7, minor: 2 })
        );
        assert_eq!(version("6.0.4\n"), Some(Version { major: 6, minor: 0 }));
        assert_eq!(version("seven"), None);
        assert_eq!(
            address("192.0.2.1/24"),
            Some((Ipv4Addr::new(192, 0, 2, 1), 24))
        );
        assert_eq!(address("192.0.2.1/33"), None);
    }

    #[test]
    fn a_state_reads_or_says_why() {
        let s = parse_state(br#"{"status":"Running","disk":{"root":{"usage":7}}}"#).unwrap();
        assert_eq!(s.presence(), Ok(Presence::Running));
        assert_eq!(s.root_usage(), Some(7));
        let s = parse_state(br#"{"status":"Frozen"}"#).unwrap();
        assert_eq!(
            s.presence(),
            Err("Some(\"Frozen\") is neither running nor stopped".to_owned())
        );
        assert!(parse_state(b"not json").is_err());
    }
}
