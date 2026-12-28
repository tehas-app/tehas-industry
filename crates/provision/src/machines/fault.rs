//! What the port answers: the outcomes of a call, and why one failed.

use std::fmt;
use std::time::Duration;

/// A call's answer, or why there is none.
pub type Got<T> = Result<T, Fault>;
/// A change made, or why not.
pub type Did = Result<(), Fault>;

/// The kind of operation a call is, for its bound and for a fault that
/// names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Op {
    State,
    Launch,
    Start,
    Stop,
    Delete,
    WaitBooted,
    Size,
    Resize,
    Nic,
    SetNic,
    /// The folder of the host that a machine is shown.
    Shown,
    /// The addresses that the host gave to machines.
    Leases,
    /// A folder of the host shown in a machine, read only.
    Show,
    Note,
    SetNote,
    ClearNote,
    Exec,
    RunFed,
    Push,
    Put,
    InstallProgram,
    Read,
    /// A file or folder of a machine taken away, running or stopped
    /// (#2528).
    Remove,
    Pull,
    Ids,
    RootDiskUsed,
    Version,
    Project,
    Pool,
    PoolSource,
    InitStorage,
    Bridge,
    BridgeNames,
    CreateBridge,
    SetBridgeNames,
    ProfileOnBridge,
    AttachProfile,
    Reach,
}

impl Op {
    /// Whether the operation changes a machine or the host. A write is
    /// never asked again.
    pub fn writes(self) -> bool {
        !matches!(
            self,
            Op::State
                | Op::WaitBooted
                | Op::Size
                | Op::Nic
                | Op::Shown
                | Op::Leases
                | Op::Note
                | Op::Read
                | Op::Ids
                | Op::RootDiskUsed
                | Op::Version
                | Op::Project
                | Op::Pool
                | Op::PoolSource
                | Op::Bridge
                | Op::BridgeNames
                | Op::ProfileOnBridge
        )
    }
}

/// Whether a call that got no answer may still have been carried out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    /// Nothing was changed: a read.
    No,
    /// A write that timed out, or whose answer was lost, may have happened.
    Maybe,
}

/// What was said about a failure, as it is shown: the operation it was
/// about (`what`, such as `the hold note: incus config set`), then one line
/// of what ended it, at most 256 characters: what is kept of standard error
/// with the exit in front. Shown as `<what>: <text>`, or
/// the text alone, the way each caller of today words it.
#[derive(Clone, PartialEq, Eq)]
pub struct Said {
    what: Option<String>,
    text: String,
}

/// The most of a [`Said`]'s text kept.
pub const SAID_MAX: usize = 256;

fn one_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or("");
    line.chars().take(SAID_MAX).collect()
}

impl Said {
    pub fn new(text: &str) -> Said {
        Said {
            what: None,
            text: one_line(text),
        }
    }

    /// `text`, about the operation `what`.
    pub fn about(what: Option<&str>, text: &str) -> Said {
        Said {
            what: what.map(one_line),
            text: one_line(text),
        }
    }

    pub fn what(&self) -> Option<&str> {
        self.what.as_deref()
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.what {
            Some(w) => write!(f, "{w}: {}", self.text),
            None => f.write_str(&self.text),
        }
    }
}

impl fmt::Debug for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.to_string(), f)
    }
}

/// What a machine refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It is there already.
    Exists,
    /// It runs, and the change needs it stopped.
    Running,
    /// Something else holds it.
    InUse,
    /// Another step on a factory's files holds them ([`super::Run::alone`]).
    Held,
    /// A `tehas setup` is at work in the machine ([`super::OfSetup`]).
    Setup,
    /// The request was not taken.
    Invalid,
}

/// Why a call failed. Each keeps what was said, and shows it as the commands
/// of today did, so a message reads the same through the port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// No answer within `bound`.
    NoAnswer {
        op: Op,
        bound: Duration,
        sent: Sent,
        said: Said,
    },
    /// The call was made and its answer lost on the way back: a pipe or a
    /// wait that failed, or an answer that is not text. A write may have
    /// happened.
    Lost {
        op: Op,
        sent: Sent,
        said: Said,
    },
    /// The host's machine tools could not be reached: not installed, the
    /// daemon down, no permission.
    Unreachable(Said),
    /// No such machine.
    NotFound(Said),
    /// The machine is stopped.
    NotRunning(Said),
    Refused(Refusal, Said),
    /// An answer that does not read: bad JSON, an unknown state, not a
    /// number. Read as a failure, never as a default.
    Unread {
        op: Op,
        why: Said,
    },
}

impl Fault {
    pub fn said(&self) -> &Said {
        match self {
            Fault::NoAnswer { said, .. }
            | Fault::Lost { said, .. }
            | Fault::Unreachable(said)
            | Fault::NotFound(said)
            | Fault::NotRunning(said)
            | Fault::Refused(_, said)
            | Fault::Unread { why: said, .. } => said,
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.said(), f)
    }
}

impl std::error::Error for Fault {}

/// Whether a machine is there, and whether it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Missing,
    Stopped,
    Running,
}

/// A machine's state as the host says it. A status the port does not name
/// is kept by the host's word, never taken for running or stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Missing,
    Stopped,
    Running,
    Other(String),
}

/// How a boot ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boot {
    Running,
    /// Booted with a unit failed.
    Degraded,
}

/// How a run in a machine ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Exit(i32),
    /// Ended by its limit in the machine.
    GuestLimit,
    /// Ended by a signal.
    Signal,
}

impl Ended {
    pub fn ok(self) -> bool {
        self == Ended::Exit(0)
    }
}
