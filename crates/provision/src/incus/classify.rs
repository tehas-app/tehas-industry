//! How Incus's answers read, and nothing else reads them: its state JSON,
//! the words of its refusals, and the numbers the guest prints for a
//! question the adapter asks.

use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use serde::Deserialize;

use super::argv::PROGRAM;
use super::factory::Output;
use crate::machines::{
    Fault, GuestPath, Lease, NameSuffix, Op, Presence, Refusal, RootDisk, RootUsage, Said, Sent,
    Status, Version,
};

/// The part of `query /1.0/instances/<n>/state` the adapter reads.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct State {
    #[serde(default)]
    status: Option<Lenient<String>>,
}

/// A part of the state that reads as `T`, or does not and reads as none: a
/// status that is not text, as today's reading of it does.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Lenient<T> {
    Known(T),
    Other(serde::de::IgnoredAny),
}

impl<T> Lenient<T> {
    fn known(&self) -> Option<&T> {
        match self {
            Lenient::Known(t) => Some(t),
            Lenient::Other(_) => None,
        }
    }
}

/// The part of a row of `network list-leases` the adapter reads.
#[derive(Debug, Deserialize)]
struct LeaseRow {
    hostname: String,
    address: String,
}

/// The IPv4 rows of `network list-leases`, or why they do not read. One row that
/// does not read spoils them all: an address in it would look like nobody's.
pub(crate) fn leases(stdout: &[u8]) -> Result<Vec<Lease>, String> {
    let rows: Vec<LeaseRow> = serde_json::from_slice(stdout).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        // What a device says that is to have no address.
        if row.address == "none" {
            continue;
        }
        let at = row.address.parse::<IpAddr>();
        match at.map_err(|_| format!("{:?} is no address", row.address))? {
            IpAddr::V4(at) => out.push(Lease {
                machine: row.hostname,
                at,
            }),
            IpAddr::V6(_) => {}
        }
    }
    Ok(out)
}

/// The part of the state the root disk's usage is read from. Read apart
/// from [`State`], and strictly: a part that is not there is no figure, one
/// of another shape does not read.
#[derive(Debug, Default, Deserialize)]
struct Usage {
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
    /// Bytes, or -1 when the pool does not say.
    #[serde(default)]
    usage: Option<Figure>,
}

/// A count of bytes, which may be past what an `i64` holds, or Incus's -1.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Figure {
    Bytes(u64),
    Signed(i64),
}

/// What the root disk holds, from the state document: Incus's -1 and a
/// figure that is not there are not known. A document or a figure that does
/// not read, a figure that is not a whole number or one below -1, is why.
pub(crate) fn root_usage(stdout: &[u8]) -> Result<RootUsage, String> {
    let doc: Usage = serde_json::from_slice(stdout).map_err(|e| e.to_string())?;
    match doc.disk.and_then(|d| d.root).and_then(|r| r.usage) {
        None => Ok(RootUsage::NotKnown),
        Some(Figure::Bytes(n)) => Ok(RootUsage::Known(n)),
        Some(Figure::Signed(-1)) => Ok(RootUsage::NotKnown),
        Some(Figure::Signed(n)) => Err(format!("a root disk usage of {n}")),
    }
}

/// [`root_usage`], and whether the same document says the machine is stopped.
pub(crate) fn root_disk(stdout: &[u8]) -> Result<RootDisk, String> {
    Ok(RootDisk {
        used: root_usage(stdout)?,
        stopped: parse_state(stdout)?.status() == Some(Status::Stopped),
    })
}

/// The state document, or why it does not read.
pub(crate) fn parse_state(stdout: &[u8]) -> Result<State, String> {
    serde_json::from_slice(stdout).map_err(|e| e.to_string())
}

impl State {
    /// Running or stopped; any other status does not read, so it is never
    /// taken for either.
    pub(crate) fn presence(&self) -> Result<Presence, String> {
        match self.word() {
            Some("Running") => Ok(Presence::Running),
            Some("Stopped") => Ok(Presence::Stopped),
            other => Err(format!("{other:?} is neither running nor stopped")),
        }
    }

    /// The status by its word; None when the state names none that reads.
    pub(crate) fn status(&self) -> Option<Status> {
        Some(match self.word()? {
            "Running" => Status::Running,
            "Stopped" => Status::Stopped,
            other => Status::Other(other.to_owned()),
        })
    }

    fn word(&self) -> Option<&str> {
        self.status
            .as_ref()
            .and_then(Lenient::known)
            .map(String::as_str)
    }
}

/// A call that got no answer, or could not be made, about `what`. Only a
/// program that could not be started is unreachable; an error after it
/// started lost the answer, and a write may have happened.
pub(crate) fn io(op: Op, e: &io::Error, bound: Duration, what: Option<&str>) -> Fault {
    let said = Said::about(what, &e.to_string());
    let sent = if op.writes() { Sent::Maybe } else { Sent::No };
    match e.kind() {
        io::ErrorKind::TimedOut => Fault::NoAnswer {
            op,
            bound,
            sent,
            said,
        },
        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied => Fault::Unreachable(said),
        io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported => {
            Fault::Refused(Refusal::Invalid, said)
        }
        io::ErrorKind::FileTooLarge if !op.writes() => Fault::Unread { op, why: said },
        _ => Fault::Lost { op, sent, said },
    }
}

/// Incus's own lines for a daemon it cannot reach, exactly as it starts them.
fn daemon_down(e: &str) -> bool {
    e.starts_with("Error: Failed to connect to local daemon")
        || e.starts_with("Error: Get \"http://unix.socket/")
        || e.starts_with("Error: Unable to connect to the local daemon")
}

/// What the local daemon says when it cannot be reached, for a command
/// whose standard error is Incus's alone.
fn unreachable(stderr: &str) -> bool {
    daemon_down(stderr) || stderr.contains("unix.socket") || stderr.contains("permission denied")
}

/// `incus list` that exited non-zero, in the words the 1.x concierge check
/// said it in: only a daemon it cannot reach is told apart, and anything
/// else is a refusal, never a machine that is not there.
pub(crate) fn list_failed(out: &Output) -> Fault {
    let why = match out.status {
        Some(c) => format!("exited {c}"),
        None => "ended on a signal".to_owned(),
    };
    let text = if out.stderr.is_empty() {
        format!("`{PROGRAM} list` {why}")
    } else {
        format!("`{PROGRAM} list` {why}: {}", out.stderr)
    };
    let said = Said::new(&text);
    if unreachable(&out.stderr) {
        Fault::Unreachable(said)
    } else {
        Fault::Refused(Refusal::Invalid, said)
    }
}

/// An Incus command that exited non-zero, read by what it said, about
/// `what`. Anything unknown is a refusal of the request, never a missing
/// machine.
pub(crate) fn failed(out: &Output, what: Option<&str>) -> Fault {
    let said = Said::about(what, &out.failure());
    let e = out.stderr.as_str();
    if unreachable(e) {
        Fault::Unreachable(said)
    } else if instance_not_found(e) {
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
/// exits 1 and prints an `Error:` line of its own: exit 1 and one of Incus's
/// own lines as the first line the runner keeps of standard error,
/// matched whole. A guest's `Error: ... permission denied` is the guest's
/// answer. Incus 7.8 exits 255 for a machine that is not running or not
/// there, as a guest's `ssh` does too: there its line has to be all that
/// was said, and the bytes counted beside it tell. A run that keeps its last
/// line counts none, so there 255 is the guest's.
pub(crate) fn exec_refused(out: &Output, what: Option<&str>) -> Option<Fault> {
    let e = super::factory::first_said(&out.stderr);
    let no_machine = instance_not_found(e) || e == "Error: Instance is not running";
    let incus = match out.status {
        Some(1) => no_machine || daemon_down(e),
        Some(255) => {
            let line = e.len()..=e.len() + "\r\n".len();
            no_machine && e == out.stderr && line.contains(&out.stderr_bytes)
        }
        _ => false,
    };
    incus.then(|| {
        let own = Output {
            status: out.status,
            stderr: e.to_owned(),
            ..Output::default()
        };
        failed(&own, what)
    })
}

/// The state query's answer for a machine that is not there: exit 1 and
/// one of Incus's own whole lines for the instance's absence. A line that
/// only holds the words, such as `Error: Project not found`, is not the
/// machine's own absence: the question faults on it, and the machine is
/// never called missing on it.
pub(crate) fn state_absent(out: &Output) -> bool {
    out.status == Some(1) && instance_not_found(&out.stderr)
}

/// Incus's own line for an instance that is not there, whole: the short
/// form, and the one Incus 7.6 says, which names the instance and its
/// project.
fn instance_not_found(e: &str) -> bool {
    e == "Error: Instance not found"
        || e.strip_prefix("Error: Failed to fetch instance \"")
            .and_then(|rest| rest.strip_suffix("\": Instance not found"))
            .and_then(|named| named.split_once("\" in project \""))
            .is_some_and(|(n, p)| {
                !n.is_empty() && !p.is_empty() && !n.contains('"') && !p.contains('"')
            })
}

/// A device setting asked of a machine whose device is still its profile's,
/// or that has no such device: Incus's own words for it. Any other failure
/// is not "not set".
pub(crate) fn no_device(out: &Output) -> bool {
    out.status == Some(1)
        && (out
            .stderr
            .contains("Device from profile(s) cannot be retrieved")
            || out.stderr.contains("Device doesn't exist"))
}

/// The suffix the bridge's `raw.dnsmasq` answers for, when the rules are
/// exactly the ones industry writes for `at`. Any other rules are none of
/// industry's.
pub(crate) fn names(text: &str, at: Ipv4Addr) -> Option<NameSuffix> {
    let text = text.trim();
    let rest = text.strip_prefix("address=/")?;
    let (n, _) = rest.split_once('/')?;
    let suffix = NameSuffix::new(n).ok()?;
    (super::argv::dnsmasq(&suffix, at) == text).then_some(suffix)
}

/// A guest command that failed, once `exec_refused` has said Incus did not
/// refuse it: its own words are never read as Incus's.
pub(crate) fn guest_failed(out: &Output, what: Option<&str>) -> Fault {
    Fault::Refused(Refusal::Invalid, Said::about(what, &out.failure()))
}

/// Incus's own line for a file of an instance that is not there, as its
/// file interface says it, whole. Any other failure is not "not there".
pub(crate) fn file_absent(out: &Output) -> bool {
    out.status == Some(1) && out.stderr.trim() == "Error: file does not exist"
}

/// [`file_absent`] for the delete of the one file `at`, whose line names the
/// path too in newer clients. Whole, so a parent that cannot be read or any
/// other failure is not "not there".
pub(crate) fn one_file_absent(out: &Output, at: &GuestPath) -> bool {
    let named = |path: &str| format!("Error: remove {path}: file does not exist");
    let at = at.as_str();
    file_absent(out)
        || (out.status == Some(1)
            && [named(at), named(at.trim_start_matches('/'))]
                .contains(&out.stderr.trim().to_owned()))
}

/// The delete of one file that failed, about `what`. The client says
/// `permission denied` of the file as of its daemon: only a line that names
/// the daemon or its socket is a daemon that does not answer.
pub(crate) fn one_file_failed(out: &Output, what: Option<&str>) -> Fault {
    let e = out.stderr.as_str();
    if e.contains("permission denied") && !daemon_down(e) && !e.contains("unix.socket") {
        return Fault::Refused(Refusal::Invalid, Said::about(what, &out.failure()));
    }
    failed(out, what)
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
    super::factory::first_line(stdout)
}

pub(crate) fn number<T: std::str::FromStr>(stdout: &[u8]) -> Option<T> {
    String::from_utf8_lossy(stdout).trim().parse().ok()
}

/// `incus --version`: `7.2`, or the client's line of a longer answer. The
/// first two numbers between dots and dashes, as the preflight read it.
pub(crate) fn version(text: &str) -> Option<Version> {
    let v = match text.lines().find(|l| l.starts_with("Client version:")) {
        Some(line) => line.split(':').nth(1)?.trim(),
        None => text.trim(),
    };
    let mut parts = v.split(['.', '-']);
    Some(Version {
        major: parts.next()?.parse().ok()?,
        minor: parts.next()?.parse().ok()?,
    })
}

/// The project the client has selected, from the table of
/// `incus project list`: the row whose name cell carries the `*` that marks
/// the selected one, its name without the mark. None when no row is marked
/// or the table does not read; a project name is never guessed.
pub(crate) fn current_project(text: &str) -> Option<String> {
    for line in text.lines().filter(|l| l.trim_start().starts_with('|')) {
        let Some(cell) = line.split('|').nth(1) else {
            continue;
        };
        let cell = cell.trim();
        if !cell.contains('*') {
            continue;
        }
        let name = cell.trim_matches(|c| c == '*' || c == ' ');
        if !name.is_empty() {
            return Some(name.to_owned());
        }
    }
    None
}

/// `a.b.c.d/p`, the bridge's `ipv4.address`, only when it is written as it
/// reads: init compared the text.
pub(crate) fn address(text: &str) -> Option<(Ipv4Addr, u8)> {
    let text = text.trim();
    let (ip, prefix) = text.split_once('/')?;
    let ip: Ipv4Addr = ip.parse().ok()?;
    let prefix: u8 = prefix.parse().ok()?;
    (prefix <= 32 && format!("{ip}/{prefix}") == text).then_some((ip, prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(status: i32, stderr: &str) -> Output {
        Output {
            status: Some(status),
            stdout: Vec::new(),
            stderr: stderr.to_owned(),
            stderr_bytes: 0,
        }
    }

    #[test]
    fn a_refusal_reads_by_its_words() {
        let f = failed(&out(1, "Error: Instance not found"), None);
        assert!(matches!(f, Fault::NotFound(_)));
        assert_eq!(
            f.to_string(),
            "exit 1: it said \"Error: Instance not found\""
        );
        assert!(matches!(
            failed(&out(1, "Error: Failed to connect to local daemon"), None),
            Fault::Unreachable(_)
        ));
        assert!(matches!(
            failed(
                &out(1, "Error: The instance is currently running, stop it first"),
                None
            ),
            Fault::Refused(Refusal::Running, _)
        ));
        assert!(matches!(
            failed(&out(1, "Error: something new"), None),
            Fault::Refused(Refusal::Invalid, _)
        ));
        let f = failed(&out(1, "Error: boom"), Some("incus start"));
        assert_eq!(
            f.to_string(),
            "incus start: exit 1: it said \"Error: boom\""
        );
    }

    /// The runner keeps a second line of a factory's `tehas` behind the
    /// first. Incus's own refusal is read from the first alone, whole.
    #[test]
    fn a_refused_exec_is_read_from_the_first_line_alone() {
        let gone = "Error: Instance not found";
        let f = exec_refused(&out(1, &format!("{gone} / more")), None);
        assert!(matches!(f, Some(Fault::NotFound(_))), "{f:?}");
        let f = exec_refused(&out(1, &format!("tehas: no / {gone}")), None);
        assert!(f.is_none(), "{f:?}");
    }

    /// Only Incus's own line for the instance's absence says the machine
    /// is not there. A "not found" that is another thing's, such as a
    /// project's, is a fault, never a machine that is gone.
    #[test]
    fn only_the_machine_s_own_absence_reads_as_gone() {
        let named = "Error: Failed to fetch instance \"a\" in project \"default\": \
                     Instance not found";
        assert!(state_absent(&out(1, "Error: Instance not found")));
        assert!(state_absent(&out(1, named)));
        assert!(!state_absent(&out(1, "Error: Project not found")));
        assert!(!state_absent(&out(
            1,
            "Error: not found, said something else"
        )));
        assert!(!state_absent(&out(0, "Error: Instance not found")));
        assert!(matches!(
            failed(&out(1, "Error: Project not found"), None),
            Fault::Refused(Refusal::Invalid, _)
        ));
        assert!(matches!(failed(&out(1, named), None), Fault::NotFound(_)));
    }

    #[test]
    fn only_a_spawn_that_failed_is_unreachable() {
        let spawn = io::Error::new(io::ErrorKind::NotFound, "incus: No such file");
        assert!(matches!(
            io(Op::SetNote, &spawn, Duration::from_secs(25), None),
            Fault::Unreachable(_)
        ));
        let pipe = io::Error::new(io::ErrorKind::BrokenPipe, "incus: Broken pipe");
        assert!(matches!(
            io(Op::SetNote, &pipe, Duration::from_secs(25), None),
            Fault::Lost {
                sent: Sent::Maybe,
                ..
            }
        ));
        assert!(matches!(
            io(Op::State, &pipe, Duration::from_secs(25), None),
            Fault::Lost { sent: Sent::No, .. }
        ));
    }

    #[test]
    fn only_incus_s_own_words_say_no_device() {
        assert!(no_device(&out(
            1,
            "Error: Device from profile(s) cannot be retrieved for individual instance"
        )));
        assert!(!no_device(&out(1, "Error: something new")));
    }

    #[test]
    fn the_bridge_s_names_are_industry_s_rules_only() {
        let at = Ipv4Addr::new(192, 0, 2, 1);
        let ours = "address=/f.example/192.0.2.1\nlocal=/f.example/";
        assert_eq!(
            names(ours, at).map(|n| n.as_str().to_owned()),
            Some("f.example".to_owned())
        );
        assert_eq!(names("", at), None);
        assert_eq!(
            names("address=/f.example/192.0.2.9\nlocal=/f.example/", at),
            None
        );
        assert_eq!(names("server=/x/1.1.1.1", at), None);
    }

    #[test]
    fn a_guest_error_line_is_the_guest_s() {
        let refused = |status, e| exec_refused(&out(status, e), None).is_some();
        assert!(refused(1, "Error: Instance is not running"));
        assert!(refused(1, "Error: Failed to connect to local daemon"));
        assert!(!refused(1, "Error: the guest's own words"));
        // Incus 7.6's words for an instance that is not there, recorded live.
        assert!(matches!(
            exec_refused(
                &out(
                    1,
                    "Error: Failed to fetch instance \"industry-record-x-gone\" in project \"default\": Instance not found"
                ),
                None
            ),
            Some(Fault::NotFound(_))
        ));
        assert!(!refused(
            1,
            "Error: Failed to fetch instance \"\" in project \"default\": Instance not found"
        ));
        assert!(!refused(
            1,
            "Error: Failed to fetch instance x: Instance not found"
        ));
        assert!(!refused(
            1,
            "Error: Failed to fetch instance \"a\" in project \"p\": Instance not found, said the guest"
        ));
        assert!(!refused(1, "Error: open /x: permission denied"));
        assert!(!refused(3, "Error: Instance not found"));
        assert!(!refused(1, "cat: /x: No such file or directory"));
    }

    /// An exec that ended with `status` after it wrote `e` alone, a line.
    fn refused_with(status: i32, e: &str) -> Option<Fault> {
        let kept = Output {
            stderr_bytes: e.len() + 1,
            ..out(status, e)
        };
        exec_refused(&kept, None)
    }

    const NOT_RUNNING: &str = "Error: Instance is not running";
    const NOT_FOUND: &str = "Error: Instance not found";
    const NOT_FOUND_NAMED: &str =
        "Error: Failed to fetch instance \"a\" in project \"default\": Instance not found";

    /// Incus says the same whole lines with exit 1 or, from 7.8 on, 255.
    #[test]
    fn a_machine_not_running_reads_so_with_exit_1_and_255() {
        for status in [1, 255] {
            let f = refused_with(status, NOT_RUNNING);
            assert!(matches!(f, Some(Fault::NotRunning(_))), "{status}: {f:?}");
        }
    }

    #[test]
    fn a_machine_not_there_reads_so_with_exit_1_and_255() {
        for status in [1, 255] {
            let f = refused_with(status, NOT_FOUND);
            assert!(matches!(f, Some(Fault::NotFound(_))), "{status}: {f:?}");
        }
    }

    #[test]
    fn a_machine_not_there_by_its_name_reads_so_with_exit_1_and_255() {
        for status in [1, 255] {
            let f = refused_with(status, NOT_FOUND_NAMED);
            assert!(matches!(f, Some(Fault::NotFound(_))), "{status}: {f:?}");
        }
    }

    /// A command in the machine may end with 255 itself, as `ssh` does. What
    /// it says stays its own, also where Incus's words are among it.
    #[test]
    fn a_guest_that_ends_with_255_is_the_guest_s() {
        for line in [NOT_RUNNING, NOT_FOUND] {
            for own in [
                String::new(),
                "ssh: connect to host a.invalid port 22: Connection refused".to_owned(),
                format!("{line}, said the guest"),
                format!("ssh: {line}"),
                "Error: Project not found".to_owned(),
            ] {
                let f = refused_with(255, &own);
                assert!(f.is_none(), "{own:?}: {f:?}");
            }
        }
    }

    /// Of a factory's `tehas` the runner keeps two lines, which tell by
    /// themselves, whatever was counted.
    #[test]
    fn a_guest_that_ends_with_255_after_two_kept_lines_is_the_guest_s() {
        let kept = Output {
            stderr_bytes: NOT_FOUND.len() + 1,
            ..out(255, &format!("{NOT_FOUND} / more"))
        };
        let f = exec_refused(&kept, None);
        assert!(f.is_none(), "{f:?}");
    }

    /// Of any other command it keeps the first line and counts all of them.
    #[test]
    fn a_guest_that_ends_with_255_after_more_than_is_kept_is_the_guest_s() {
        let kept = Output {
            stderr_bytes: NOT_FOUND.len() + "\nmore\n".len(),
            ..out(255, NOT_FOUND)
        };
        let f = exec_refused(&kept, None);
        assert!(f.is_none(), "{f:?}");
    }

    /// A run that keeps its last line alone does not know what came before it.
    #[test]
    fn a_guest_whose_last_line_is_incus_s_is_the_guest_s_with_255() {
        let ran = |exit| {
            let mut sh = std::process::Command::new("sh");
            let said =
                format!("echo 'the guest says more' >&2; echo '{NOT_FOUND}' >&2; exit {exit}");
            sh.args(["-c", &said]);
            crate::create::last_error("sh", sh, Duration::from_secs(20), &|| None).unwrap()
        };
        let out = ran(255);
        assert_eq!((out.status, &*out.stderr), (Some(255), NOT_FOUND));
        let f = exec_refused(&out, None);
        assert!(f.is_none(), "{f:?}");
        assert!(matches!(
            exec_refused(&ran(1), None),
            Some(Fault::NotFound(_))
        ));
    }

    /// The line of a daemon that does not answer is known by its start alone,
    /// so with 255 it is not told from a guest's.
    #[test]
    fn a_daemon_s_line_with_255_is_the_guest_s() {
        let line = "Error: Failed to connect to local daemon";
        assert!(matches!(refused_with(1, line), Some(Fault::Unreachable(_))));
        let f = refused_with(255, line);
        assert!(f.is_none(), "{f:?}");
    }

    #[test]
    fn only_cat_says_a_file_is_missing() {
        assert!(missing_file(&out(1, "cat: /a: No such file or directory")));
        assert!(!missing_file(&out(1, "Error: Instance not found")));
    }

    #[test]
    fn numbers_and_versions_read_or_fail() {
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

    /// As industry-host's preflight read `incus --version` at b76a24f5:
    /// the first two numbers between dots and dashes.
    #[test]
    fn a_version_reads_as_the_preflight_read_it() {
        let v = |major, minor| Some(Version { major, minor });
        assert_eq!(version("7.3-rc1\n"), v(7, 3));
        assert_eq!(version("7-2\n"), v(7, 2));
        assert_eq!(version("7.2rc1\n"), None);
        assert_eq!(version("Client version: 6.0.4\n"), v(6, 0));
        assert_eq!(version("7\n"), None);
    }

    /// Today no project reads from what Incus 7.8 prints: it says `(current)`
    /// after the name and has other borders than are looked for. So the
    /// preflight's warning of the client's project stays silent on such a host,
    /// until every command goes by one project.
    #[test]
    fn no_project_reads_from_the_table_of_incus_7_8() {
        let floor = include_str!("../../tests/samples/incus/floor.json");
        let samples = crate::Replay::parse(floor).unwrap();
        let list = ["incus", "project", "list"];
        let table = samples.iter().find(|s| s.argv == list).unwrap();
        assert!(table.stdout.contains(" default (current) "));
        assert_eq!(current_project(&table.stdout), None);
        assert_eq!(current_project(""), None);
        assert_eq!(current_project("|  |\n"), None);
    }

    /// An address that is written otherwise than it reads is none of
    /// industry's: init compared the text.
    #[test]
    fn an_address_reads_only_as_it_is_written() {
        assert_eq!(address("192.0.2.1/024"), None);
        assert_eq!(
            address(" 192.0.2.1/24\n"),
            Some((Ipv4Addr::new(192, 0, 2, 1), 24))
        );
        assert_eq!(address("none"), None);
    }

    #[test]
    fn a_state_reads_or_says_why() {
        let s = parse_state(br#"{"status":"Running","disk":{"root":{"usage":7}}}"#).unwrap();
        assert_eq!(s.presence(), Ok(Presence::Running));
        assert_eq!(
            root_usage(br#"{"status":"Running","disk":{"root":{"usage":7}}}"#),
            Ok(RootUsage::Known(7))
        );
        let s = parse_state(br#"{"status":"Frozen"}"#).unwrap();
        assert_eq!(
            s.presence(),
            Err("Some(\"Frozen\") is neither running nor stopped".to_owned())
        );
        assert!(parse_state(b"not json").is_err());
    }

    /// Incus's -1 is a figure it does not have, never 0; 0 is an empty disk.
    /// A figure that is not there is not known either; one that does not
    /// read is never taken for none.
    #[test]
    fn a_root_usage_of_minus_one_is_not_known() {
        let usage = |n: &str| {
            root_usage(
                format!(r#"{{"status":"Running","disk":{{"root":{{"usage":{n}}}}}}}"#).as_bytes(),
            )
        };
        assert_eq!(usage("-1"), Ok(RootUsage::NotKnown));
        assert_eq!(usage("0"), Ok(RootUsage::Known(0)));
        assert_eq!(usage("7340032"), Ok(RootUsage::Known(7_340_032)));
        assert_eq!(usage(&u64::MAX.to_string()), Ok(RootUsage::Known(u64::MAX)));
        assert_eq!(usage("null"), Ok(RootUsage::NotKnown));
        for absent in [
            r#"{"status":"Running"}"#,
            r#"{"disk":null}"#,
            r#"{"disk":{}}"#,
            r#"{"disk":{"root":null}}"#,
            r#"{"disk":{"root":{}}}"#,
        ] {
            assert_eq!(
                root_usage(absent.as_bytes()),
                Ok(RootUsage::NotKnown),
                "{absent}"
            );
        }
        for bad in ["-2", "1.5", r#""7""#, "true", "[1]"] {
            assert!(usage(bad).is_err(), "{bad}");
        }
        for bad in [
            r#"{"disk":"none"}"#,
            r#"{"disk":{"root":5}}"#,
            "[1]",
            "not json",
        ] {
            assert!(root_usage(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_disk_it_does_not_know_leaves_the_state_alone() {
        for doc in [
            r#"{"status":"Stopped","disk":{"root":{"usage":-2}}}"#,
            r#"{"status":"Stopped","disk":{"root":{"usage":1.5}}}"#,
            r#"{"status":"Stopped","disk":"none"}"#,
            r#"{"status":"Stopped","disk":null}"#,
        ] {
            let s = parse_state(doc.as_bytes()).unwrap();
            assert_eq!(s.presence(), Ok(Presence::Stopped), "{doc}");
        }
    }
}
