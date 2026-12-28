//! The port's values: files, sizes, runs and what the host has. Each is
//! checked when it is built and refuses what it cannot hold.

use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use super::names::{EnvName, GuestPath, HostName, Image, Invalid, NameSuffix, UserName, no_nul};

/// A user's numeric ids in a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ids {
    pub uid: u32,
    pub gid: u32,
}

/// Who owns a file put in a machine: root, a user and its group of the same
/// name, or root with a group that reads it. A user's file is written as
/// that user.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    Root,
    User(UserName),
    Group(UserName),
}

/// A file's mode, at most `0o7777`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Mode(u32);

impl Mode {
    pub fn new(mode: u32) -> Result<Mode, Invalid> {
        if mode > 0o7777 {
            return Err(Invalid::new(
                "a mode",
                &format!("{mode:o}"),
                "is above 7777",
            ));
        }
        Ok(Mode(mode))
    }

    pub fn bits(self) -> u32 {
        self.0
    }
}

/// Where a pushed file goes in a machine, and whose it is there: with no
/// owner, the ids it has on the host. A push is root's or a user's, and a
/// file that is a user's names its mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestFile {
    pub path: GuestPath,
    pub owner: Option<Owner>,
    pub mode: Option<Mode>,
    /// As [`Run::alone`], for a user's file.
    pub alone: bool,
    /// Not written while a `tehas setup` is at work
    /// ([`OfSetup::After`]).
    pub after_setup: bool,
}

/// Where a file put from a body goes, whose it is and its mode, both of
/// which the write needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PutFile {
    pub path: GuestPath,
    pub owner: Owner,
    pub mode: Mode,
    /// As [`Run::alone`].
    pub alone: bool,
}

/// A machine's size: CPUs and memory, each at least 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    cpus: u16,
    memory_mib: u32,
}

impl Size {
    pub fn new(cpus: u16, memory_mib: u32) -> Result<Size, Invalid> {
        if cpus == 0 {
            return Err(Invalid::new("a size", "0 CPUs", "needs at least 1 CPU"));
        }
        if memory_mib == 0 {
            return Err(Invalid::new("a size", "0 MiB", "needs some memory"));
        }
        Ok(Size { cpus, memory_mib })
    }

    pub fn cpus(self) -> u16 {
        self.cpus
    }

    pub fn memory_mib(self) -> u32 {
        self.memory_mib
    }
}

/// A machine's CPU limit, as its host has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CpuLimit {
    /// None set: every CPU of the host.
    None,
    /// At most this many CPUs.
    Count(u16),
    /// Pinned to these CPUs: a range (`0-3`) or a list (`0,2`), as written.
    Pinned(String),
}

impl CpuLimit {
    /// The limit as the host's tools write it; empty for none.
    pub fn parse(text: &str) -> Option<CpuLimit> {
        let text = text.trim();
        if text.is_empty() {
            return Some(CpuLimit::None);
        }
        if text.bytes().all(|b| b.is_ascii_digit()) {
            let n: u16 = text.parse().ok()?;
            return (n > 0).then_some(CpuLimit::Count(n));
        }
        let cpu = |c: &str| !c.is_empty() && c.bytes().all(|b| b.is_ascii_digit());
        let part = |p: &str| match p.split_once('-') {
            Some((a, b)) => cpu(a) && cpu(b),
            None => cpu(p),
        };
        text.split(',')
            .all(part)
            .then(|| CpuLimit::Pinned(text.to_owned()))
    }
}

impl fmt::Display for CpuLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CpuLimit::None => Ok(()),
            CpuLimit::Count(n) => write!(f, "{n}"),
            CpuLimit::Pinned(s) => f.write_str(s),
        }
    }
}

/// A machine's memory limit, as its host has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryLimit {
    /// None set: all of the host's memory.
    None,
    Bytes(u64),
    /// A share of the host's memory.
    Percent(u8),
}

pub(crate) const MIB: u64 = 1 << 20;
pub(crate) const GIB: u64 = 1 << 30;

impl MemoryLimit {
    /// The limit as the host's tools write it: a number with a unit of B,
    /// kB, MB, GB, TB, PB, EB, KiB, MiB, GiB, TiB, PiB or EiB, or ` bytes`,
    /// or a percentage; empty for none. A limit of nothing is no limit the
    /// host takes.
    pub fn parse(text: &str) -> Option<MemoryLimit> {
        let text = text.trim();
        if text.is_empty() {
            return Some(MemoryLimit::None);
        }
        if let Some(p) = text.strip_suffix('%') {
            let p: u8 = p.parse().ok()?;
            return (1..=100).contains(&p).then_some(MemoryLimit::Percent(p));
        }
        let text = text.strip_suffix(" bytes").unwrap_or(text);
        let split = text
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(text.len());
        let (number, unit) = text.split_at(split);
        let number: u64 = number.parse().ok()?;
        let scale: u64 = match unit {
            "" | "B" => 1,
            "kB" => 1000,
            "MB" => 1000u64.pow(2),
            "GB" => 1000u64.pow(3),
            "TB" => 1000u64.pow(4),
            "PB" => 1000u64.pow(5),
            "EB" => 1000u64.pow(6),
            "KiB" => 1 << 10,
            "MiB" => MIB,
            "GiB" => GIB,
            "TiB" => 1 << 40,
            "PiB" => 1 << 50,
            "EiB" => 1 << 60,
            _ => return None,
        };
        let bytes = number.checked_mul(scale)?;
        (bytes > 0).then_some(MemoryLimit::Bytes(bytes))
    }

    /// A limit of `size`'s memory.
    pub fn of(size: Size) -> MemoryLimit {
        MemoryLimit::Bytes(u64::from(size.memory_mib) * MIB)
    }
}

/// In the largest of GiB, MiB and bytes that it is a whole number of.
impl fmt::Display for MemoryLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            MemoryLimit::None => Ok(()),
            MemoryLimit::Bytes(b) if b % GIB == 0 => write!(f, "{}GiB", b / GIB),
            MemoryLimit::Bytes(b) if b % MIB == 0 => write!(f, "{}MiB", b / MIB),
            MemoryLimit::Bytes(b) => write!(f, "{b}B"),
            MemoryLimit::Percent(p) => write!(f, "{p}%"),
        }
    }
}

/// A machine's limits: what it may use of the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    pub cpu: CpuLimit,
    pub memory: MemoryLimit,
}

impl Limits {
    /// The limits a machine of `size` is given.
    pub fn of(size: Size) -> Limits {
        Limits {
            cpu: CpuLimit::Count(size.cpus),
            memory: MemoryLimit::of(size),
        }
    }
}

/// Whether a machine's network device was its own before it was set, or
/// still its profile's and made its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnNic {
    Had,
    Made,
}

/// What a machine's root disk holds, as its host reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootUsage {
    /// Bytes held.
    Known(u64),
    /// The pool does not say, as a dir pool without project quotas, or the
    /// state names no figure. Never 0, which would read as an
    /// empty disk; each caller says what it does without a figure.
    NotKnown,
}

/// What one look at a machine's state says of its root disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootDisk {
    pub used: RootUsage,
    /// Whether the same state says that the machine is stopped. Any other
    /// word, or none, is not that.
    pub stopped: bool,
}

/// An address on the bridge that the host gave to a machine or holds for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    /// The machine's name as the host has it, or the bridge's own.
    pub machine: String,
    pub at: Ipv4Addr,
}

/// A machine's own network device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nic {
    /// It reaches only the host and the outside, never another machine.
    pub port_isolated: bool,
    /// Its address, pinned.
    pub ipv4: Option<Ipv4Addr>,
    /// It may not take another address.
    pub ipv4_filtered: bool,
}

impl Nic {
    /// Whether it has each setting `want` asks for: isolation when asked,
    /// the address when one is named, and the filter when asked.
    pub fn covers(&self, want: &Nic) -> bool {
        (!want.port_isolated || self.port_isolated)
            && want.ipv4.is_none_or(|a| self.ipv4 == Some(a))
            && (!want.ipv4_filtered || self.ipv4_filtered)
    }
}

/// A secret on its way into a machine: redact's. It goes on a standard
/// input, never on a command line, and its Debug prints `Secret(..)`. No
/// record keeps more of it than its length.
pub use redact::Secret;

/// How long a run past its limit in the machine has to end once told to,
/// before the machine kills it.
pub const GUEST_KILL_AFTER: Duration = Duration::from_secs(30);

/// How long a call may take. Every call has a bound of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    Within(Duration),
}

/// A command run in a machine, built by the module that owns its words. The
/// port passes it on as it is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GuestCommand {
    program: String,
    args: Vec<String>,
}

impl GuestCommand {
    pub fn new(program: &str, args: &[&str]) -> Result<GuestCommand, Invalid> {
        if program.is_empty() {
            return Err(Invalid::new("a guest command", program, "names no program"));
        }
        no_nul("a guest command", program)?;
        for a in args {
            no_nul("a guest command's argument", a)?;
        }
        Ok(GuestCommand {
            program: program.to_owned(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
        })
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }
}

/// Who a command runs as in a machine.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Who {
    Root,
    /// A user. With `session`, the uid whose systemd user manager the
    /// command reaches (`XDG_RUNTIME_DIR` and the session bus).
    User {
        name: UserName,
        session: Option<u32>,
    },
}

/// What of a run's output is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// Its output, and the first line of its standard error; of a factory's
    /// `tehas`, the line that says why it ended.
    FirstLine,
    /// The same, with neither read further than one byte past so many: a run
    /// that prints more is ended there.
    UpTo(usize),
    /// Its standard error reaches the terminal, and its last line is kept.
    LastLine,
    /// Everything reaches the terminal, and nothing is kept.
    Stream,
}

/// How a run stands to a `tehas setup` in the same machine, which may outlive
/// the command that began it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfSetup {
    /// It is one: as long as it runs itself, no other one begins.
    Is,
    /// It is refused while one is at work, and does nothing then.
    After,
}

/// One command in a machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub who: Who,
    pub cwd: Option<GuestPath>,
    pub env: Vec<(EnvName, String)>,
    pub cmd: GuestCommand,
    pub stdin: Option<Secret>,
    pub within: Bound,
    /// A limit in the machine, kept by `timeout` there, past which the run
    /// is sent a TERM, then killed [`GUEST_KILL_AFTER`] later, and reads as
    /// [`super::Ended::GuestLimit`].
    pub guest_limit: Option<Duration>,
    /// It waits in the machine for the end of any other such step of the same
    /// user, one whose caller on the host is gone among them.
    pub alone: bool,
    pub setup: Option<OfSetup>,
    pub keep: Keep,
}

impl Run {
    /// `cmd` as `who`, kept as a question is ([`Keep::FirstLine`]), within
    /// `within`.
    pub fn new(who: Who, cmd: GuestCommand, within: Duration) -> Run {
        Run {
            who,
            cwd: None,
            env: Vec::new(),
            cmd,
            stdin: None,
            within: Bound::Within(within),
            guest_limit: None,
            alone: false,
            setup: None,
            keep: Keep::FirstLine,
        }
    }

    /// This run, ended in the machine at `limit`, a limit of its own rather
    /// than one [`crate::guest_limit`] derives from its bound.
    pub fn limited(self, limit: Duration) -> Run {
        Run {
            guest_limit: Some(limit),
            ..self
        }
    }

    /// `cmd` as `who`, its output on the terminal and nothing kept, ended
    /// at `within`.
    pub fn streamed(who: Who, cmd: GuestCommand, within: Duration) -> Run {
        Run {
            keep: Keep::Stream,
            ..Run::new(who, cmd, within)
        }
    }
}

/// What a run in a machine did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran {
    pub ended: super::Ended,
    pub stdout: Vec<u8>,
    /// The line of its standard error that `keep` kept.
    pub said: String,
}

impl Ran {
    /// Why it did not succeed, in a few words for the log. What the machine
    /// wrote is named as its own and stands in quotes ([`bounded::quoted`]).
    pub fn failure(&self) -> String {
        let ended = match self.ended {
            super::Ended::Exit(c) => format!("exit {c}"),
            super::Ended::GuestLimit => "ended by its limit".to_owned(),
            super::Ended::Signal => "ended by a signal".to_owned(),
        };
        if self.said.is_empty() {
            ended
        } else {
            format!("{ended}: the machine said {}", bounded::quoted(&self.said))
        }
    }
}

/// A note industry keeps on a machine, its own record of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Note {
    /// Held on purpose by a person, and why.
    Hold,
    /// The drain it holds is an upgrade's.
    Drain,
    /// The machine is the container of the annex it names, given at its
    /// launch and by nothing else ([`Kind::Annex`]).
    Annex,
    /// Which release's install was begun on it, and whether it ended.
    Install,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Force {
    No,
    Yes,
}

/// A factory's machine runs its own containers; a service container none. The
/// container of an annex the settings register carries [`Note::Annex`], its
/// name, from its launch on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Factory,
    Service,
    Annex,
}

/// What a machine is launched with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineSpec {
    pub image: Image,
    pub size: Size,
    /// Rules added to the machine's AppArmor profile.
    pub apparmor: Option<String>,
    pub nic: Nic,
    pub kind: Kind,
}

/// A shell line on the host whose output feeds a run in a machine, quoted
/// by the module that builds it. One line, not empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostCommand(String);

impl HostCommand {
    pub fn shell(line: &str) -> Result<HostCommand, Invalid> {
        if line.trim().is_empty() || line.contains(['\n', '\r', '\0']) {
            return Err(Invalid::new(
                "a host command",
                line,
                "is empty or more than one line",
            ));
        }
        Ok(HostCommand(line.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The version of the machine host's tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
}

/// The storage pool machines are made on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pool {
    pub name: String,
}

/// The bridge the machines are on, by its address as the host has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bridge {
    At(Ipv4Addr, u8),
    /// An address that is no IPv4 one written as the port writes one,
    /// `none` say: the host's words, to show.
    Other(String),
}

impl fmt::Display for Bridge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Bridge::At(ip, prefix) => write!(f, "{ip}/{prefix}"),
            Bridge::Other(text) => f.write_str(text),
        }
    }
}

/// The bridge to make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeSpec {
    pub at: Ipv4Addr,
    pub prefix: u8,
    pub names: Option<NameSuffix>,
}

/// What a throwaway machine on the bridge is asked to reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    /// A host of the code host's plugin, on https.
    CodeHost(HostName),
    Gateway(SocketAddr),
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::machines::*;

    #[test]
    fn a_run_s_failure_is_worded_as_a_command_s() {
        let ran = |ended, said: &str| Ran {
            ended,
            stdout: Vec::new(),
            said: said.to_owned(),
        };
        assert_eq!(
            ran(Ended::Exit(1), "rm: busy").failure(),
            "exit 1: the machine said \"rm: busy\""
        );
        assert_eq!(ran(Ended::Exit(2), "").failure(), "exit 2");
        assert_eq!(ran(Ended::Signal, "").failure(), "ended by a signal");
    }

    #[test]
    fn names_fail_closed() {
        assert!(MachineName::new("tehas").is_ok());
        for bad in ["", "Tehas", "1a", "a b", "a/b", "a..b", &"a".repeat(64)] {
            assert!(MachineName::new(bad).is_err(), "{bad}");
        }
        assert!(UserName::new("tehas").is_ok());
        assert!(UserName::new("root;rm").is_err());
        assert!(EnvName::new("PATH").is_ok());
        assert!(EnvName::new("A=B").is_err());
    }

    #[test]
    fn paths_fail_closed() {
        assert!(GuestPath::new("/var/tmp/").is_ok());
        for bad in ["var", "/a/../b", "/a\0", "/a\nb"] {
            assert!(GuestPath::new(bad).is_err(), "{bad:?}");
        }
        assert!(HostPath::new(Path::new("")).is_err());
    }

    #[test]
    fn values_fail_closed() {
        assert!(Size::new(0, 1024).is_err());
        assert!(Size::new(1, 0).is_err());
        assert!(Mode::new(0o10000).is_err());
        assert!(Image::new("-c").is_err());
        assert!(Image::new("images:debian/13").is_ok());
        assert!(GuestCommand::new("", &[]).is_err());
        assert!(GuestCommand::new("cat", &["a\0"]).is_err());
        assert!(HostCommand::shell("a\nb").is_err());
        assert!(NameSuffix::new("factories.example").is_ok());
        assert!(NameSuffix::new("a b").is_err());
    }

    /// Incus's own forms of a limit read; a limit not set is none; only a
    /// value Incus would not take fails.
    #[test]
    fn limits_read_in_incus_s_forms() {
        assert_eq!(CpuLimit::parse(""), Some(CpuLimit::None));
        assert_eq!(CpuLimit::parse("4\n"), Some(CpuLimit::Count(4)));
        assert_eq!(CpuLimit::parse("0-3"), Some(CpuLimit::Pinned("0-3".into())));
        assert_eq!(CpuLimit::parse("0,2"), Some(CpuLimit::Pinned("0,2".into())));
        assert_eq!(
            CpuLimit::parse("0-1,4"),
            Some(CpuLimit::Pinned("0-1,4".into()))
        );
        for bad in ["0", "lots", "1-", ",2", "99999", "-1"] {
            assert_eq!(CpuLimit::parse(bad), None, "{bad}");
        }
        assert_eq!(MemoryLimit::parse(""), Some(MemoryLimit::None));
        for (text, bytes) in [
            ("8GiB", 8u64 << 30),
            ("512MiB", 512 << 20),
            ("4KiB", 4 << 10),
            ("1TiB", 1 << 40),
            ("2GB", 2_000_000_000),
            ("3MB", 3_000_000),
            ("5kB", 5_000),
            ("1024B", 1024),
            ("1024", 1024),
            ("1024 bytes", 1024),
            ("2PB", 2_000_000_000_000_000),
            ("1EB", 1_000_000_000_000_000_000),
            ("3PiB", 3 << 50),
            ("1EiB", 1 << 60),
        ] {
            assert_eq!(
                MemoryLimit::parse(text),
                Some(MemoryLimit::Bytes(bytes)),
                "{text}"
            );
        }
        assert_eq!(MemoryLimit::parse("50%"), Some(MemoryLimit::Percent(50)));
        for bad in [
            "lots", "8gib", "0MiB", "0%", "101%", "8 GiB", "-1GiB", "20EiB", "bytes",
        ] {
            assert_eq!(MemoryLimit::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_memory_limit_says_its_largest_whole_unit() {
        let said = |t: &str| MemoryLimit::parse(t).unwrap().to_string();
        assert_eq!(said("4096MiB"), "4GiB");
        assert_eq!(said("1536MiB"), "1536MiB");
        assert_eq!(said("2GB"), "2000000000B");
        assert_eq!(said("50%"), "50%");
        assert_eq!(said(""), "");
        assert_eq!(CpuLimit::parse("0-3").unwrap().to_string(), "0-3");
    }
}
