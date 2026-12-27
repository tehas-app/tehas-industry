//! The built `industry-workshop`, as every test here runs it.

use std::path::Path;
use std::process::Command;

use nix::errno::Errno;

/// `industry-workshop` with `home` as its HOME. `serve` writes pi's settings
/// under HOME, so a run that inherited the test runner's would change the
/// user's real ones. Every spawn of the program goes through here.
pub fn workshop(home: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_industry-workshop"));
    c.env("HOME", home);
    c
}

/// [`workshop`] for the queue command, which asks a workshop's own socket
/// before the address a test gives it. On a machine that runs one, the test
/// stops here and never reaches it.
pub fn queue(home: &Path) -> Command {
    // A folder of root's, which only such a machine has.
    let live = Path::new("/run/industry");
    assert!(
        !live.exists(),
        "a workshop runs on this machine ({} is there), and this test would ask it",
        live.display()
    );
    workshop(home)
}

/// `industry-workshop` as the agent's unit starts it in a container whose
/// fence is loaded: the processes of others are hidden from it, as
/// `ProtectProc=invisible` makes them; it and all it starts can gain no
/// privilege, as `NoNewPrivileges=yes` makes it, can make no user namespace, as
/// `RestrictNamespaces=yes` makes it, and a packet it sends to an address is
/// refused with EPERM, as the packet filter refuses it. The agent's verb asks
/// all four of its own process and starts no pi without them.
pub fn workshop_fenced(home: &Path) -> Command {
    workshop_answered(home, &[("sendto", Errno::EPERM as i32)])
}

/// The same with no fence around its network.
pub fn workshop_unfenced(home: &Path) -> Command {
    workshop_answered(home, &[])
}

/// `industry-workshop` that can gain no privilege, where each call of
/// `answers` ([`CALLS_ANSWERED`]) is answered with its errno, and 0 is the
/// answer that it was done. A user namespace is refused and the first process
/// hidden unless `answers` says otherwise: of two answers to one call the last
/// counts, so this holds in a container whose own filter refuses namespaces too.
pub fn workshop_answered(home: &Path, answers: &[(&str, i32)]) -> Command {
    let hidden = [("openat", Errno::ENOENT as i32)];
    let all: Vec<_> = hidden.iter().chain(answers).copied().collect();
    workshop_seeing(home, &all)
}

/// The same with this machine's `/proc` as it is, where the first process is
/// there, whose ever it is: what the agent looks at has no other place to be given.
pub fn workshop_seeing(home: &Path, answers: &[(&str, i32)]) -> Command {
    let mut c = Command::new("setpriv");
    c.args(["--no-new-privs", "python3", "-I", "-c", CALLS_ANSWERED]);
    let refused = [("unshare", Errno::EPERM as i32)];
    let all = refused.iter().chain(answers);
    c.args(all.map(|(call, errno)| format!("{call}={errno}")));
    c.arg(env!("CARGO_BIN_EXE_industry-workshop"));
    c.env("HOME", home);
    c
}

/// Runs its first argument without a `=`, and those after it, under a filter
/// of system calls for each `call=errno` before it. That call is answered
/// with the errno and the rest goes through: a `sendto` that names an address,
/// `bind`, `unshare` of the user namespace, `openat` that opens a place and
/// reads nothing, and `clone` and `clone3`, where they make a thread. A test
/// has no root to load a packet filter with.
const CALLS_ANSWERED: &str = r#"
import ctypes, os, platform, struct, sys
arm = platform.machine() == "aarch64"
ANY = 0xFFFFFFFF
# Each call's two numbers, where the low half of the argument asked about lies,
# and the bits of it of which one has to be set.
CALLS = {
    "sendto": ((44, 206), 48, ANY),          # the address
    "bind": ((49, 200), 24, ANY),            # the address
    "openat": ((257, 56), 32, 0x00200000),   # O_PATH
    "unshare": ((272, 97), 16, 0x10000000),  # CLONE_NEWUSER
    "clone": ((56, 220), 16, 0x00010000),    # CLONE_THREAD
    "clone3": ((435, 435), 16, ANY),         # its flags are in memory: any
}
LOAD, EQUAL, ANY_BIT, ANSWER = 0x20, 0x15, 0x45, 0x06
class Program(ctypes.Structure):
    _fields_ = [("len", ctypes.c_ushort), ("filter", ctypes.c_void_p)]
libc = ctypes.CDLL(None, use_errno=True)
program = sys.argv[1:]
while "=" in program[0]:
    call, errno = program.pop(0).split("=")
    number, low, bits = CALLS[call]
    steps = [
        (LOAD, 0, 0, 0),              # the call's number
        (EQUAL, 0, 3, number[arm]),
        (LOAD, 0, 0, low),
        (ANY_BIT, 0, 1, bits),
        (ANSWER, 0, 0, 0x00050000 | int(errno)),
        (ANSWER, 0, 0, 0x7FFF0000),   # allowed
    ]
    code = ctypes.create_string_buffer(b"".join(struct.pack("HBBI", *s) for s in steps))
    filtered = Program(len(steps), ctypes.addressof(code))
    if libc.prctl(22, 2, ctypes.byref(filtered), 0, 0):
        sys.exit(f"no filter: {os.strerror(ctypes.get_errno())}")
os.execv(program[0], program)
"#;
