//! How long a call of the port may take when its caller gives it no bound:
//! a question, and each write the adapter carries within a bound of its
//! own (a launch, the bridge probe's launch, a resize, a stop in any case, a delete, a change of the
//! network device, a push, a put of a file and a program's push and
//! move). The one owner of these figures: the adapter carries each call within its bound, the fake
//! world names the same bound when a call gets no answer, and create's
//! steps ask within the bound on a question. A run and a pull take the
//! bound their caller gives, from the install's figures in `crate::bounds`.
//! They sit in the port, with nothing of the crate imported, so the fake
//! world can name them and still depend on nothing outside the port.
//!
//! The write figures are not measured. A launch and a push keep the 30 min
//! the runner's flat bound gave them, and a delete has the same; the others are sized from what each
//! write does. IND-B1 measures them.

use std::time::Duration;

use super::{Owner, Target};

/// How long any one question waits: past what `timeout` gives the program
/// a question about the boot runs in the machine (create's `BOOT_ASK`, then
/// `BOOT_KILL` more to one that ignored the TERM), with room left for the
/// transport.
pub const ASK_BOUND: Duration = Duration::from_secs(25);

/// The most that is read of one answer, on either end of its output: of a
/// program in a machine, and of one on the host. A program in a factory's
/// machine may print without end.
pub const ANSWER_MAX: usize = 8 << 20;

/// The same of a factory's whole history and of the answer to an export,
/// which grow with the factory: a cycle is some 450 bytes, so [`ANSWER_MAX`]
/// is some 18,600 cycles, 90 days of a factory that ends two hundred a day,
/// and this is eight times as many.
pub const HISTORY_MAX: usize = 64 << 20;

/// A write carried within a bound of its own: how long it may take, and the
/// write a fault that names the bound says it is for, so two bounds of one
/// length still read apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WriteBound {
    pub(crate) within: Duration,
    of: &'static str,
}

impl WriteBound {
    /// `text`, the words of a write that got no answer, with its bound named.
    pub(crate) fn named(self, text: &str) -> String {
        format!("{text}, the bound on {}", self.of)
    }
}

/// A launch: the image downloaded on its first use, unpacked, and the
/// machine started. The 30 min of the runner's flat bound it rode, until
/// IND-B1 measures a first download.
pub(crate) const LAUNCH_BOUND: WriteBound = WriteBound {
    within: Duration::from_secs(30 * 60),
    of: "a launch",
};

/// The bridge probe's launch: Alpine's image is a few megabytes, and the
/// probe is a small ephemeral machine.
pub(crate) const PROBE_LAUNCH_BOUND: WriteBound = WriteBound {
    within: Duration::from_secs(5 * 60),
    of: "the bridge probe's launch",
};

/// A machine's CPU and memory limits set: a config write the daemon applies
/// at once; the rest is room for a busy daemon.
pub(crate) const RESIZE_BOUND: WriteBound = WriteBound {
    within: Duration::from_secs(2 * 60),
    of: "a resize",
};

/// How long a machine that is to stop in any case has to shut down cleanly.
pub(crate) const SHUTDOWN: Duration = Duration::from_secs(60);

/// A machine stopped in any case: its clean shutdown, and then by force. Each
/// is given the shutdown's time and room for a busy daemon.
pub(crate) const STOP_BOUND: WriteBound = WriteBound {
    within: Duration::from_secs(2 * 60),
    of: "a stop",
};

/// A machine deleted, its disk and each snapshot of it with it: the host's
/// storage takes them away before Incus answers, which takes minutes for a big
/// disk.
pub(crate) const DELETE_BOUND: WriteBound = WriteBound {
    within: Duration::from_secs(30 * 60),
    of: "a delete",
};

/// A machine's network device overridden or set: a config write, as a
/// resize is.
pub(crate) const NIC_BOUND: WriteBound = WriteBound {
    within: Duration::from_secs(2 * 60),
    of: "a change of the network device",
};

/// A folder of the host shown in a machine: a config write, and a mount in a
/// machine that runs.
pub(crate) const SHOW_BOUND: WriteBound = WriteBound {
    within: Duration::from_secs(2 * 60),
    of: "a folder shown",
};

/// A file or a tree, such as a release or a checkout, pushed into a machine
/// over the host's own socket. The 30 min of the runner's flat bound it
/// rode, until IND-B1 measures a large checkout's push.
pub(crate) const PUSH_BOUND: WriteBound = WriteBound {
    within: Duration::from_secs(30 * 60),
    of: "a push",
};

/// How long a short step for the factory's user may take: `useradd` with a new
/// home, or a file of some kilobytes, finishes in a second; this leaves room
/// for a loaded host and a slow disk.
pub const USER_BOUND: Duration = Duration::from_secs(120);

/// A file of a user written into a machine from memory.
const USER_PUT_BOUND: WriteBound = WriteBound {
    within: USER_BOUND,
    of: "a put of a user's file",
};

/// A file of root's written into a factory's machine from memory.
const ROOT_PUT_BOUND: WriteBound = WriteBound {
    within: USER_BOUND,
    of: "a put of a file of root's",
};

/// The bound of its own that a put of a file of `owner` in `t` has: root's in
/// a service's container has the one on a question.
pub(crate) fn put_bound(t: &Target, owner: &Owner) -> Option<WriteBound> {
    match (t, owner) {
        (_, Owner::User(_)) => Some(USER_PUT_BOUND),
        (Target::Factory(_), _) => Some(ROOT_PUT_BOUND),
        (Target::Service(_), _) => None,
    }
}

/// One program pushed into a machine: a single file of some tens of
/// megabytes.
pub(crate) const PROGRAM_PUSH_BOUND: WriteBound = WriteBound {
    within: Duration::from_secs(5 * 60),
    of: "a program's push",
};

/// The pushed program renamed over the one in use: one `mv` in the machine.
pub(crate) const PROGRAM_MOVE_BOUND: WriteBound = WriteBound {
    within: Duration::from_secs(2 * 60),
    of: "a program's move",
};
