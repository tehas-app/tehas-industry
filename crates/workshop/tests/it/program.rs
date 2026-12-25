//! The built `industry-workshop`, as every test here runs it.

use std::path::Path;
use std::process::Command;

/// `industry-workshop` with `home` as its HOME. `serve` writes pi's settings
/// under HOME, so a run that inherited the test runner's would change the
/// user's real ones. Every spawn of the program goes through here.
pub fn workshop(home: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_industry-workshop"));
    c.env("HOME", home);
    c
}

/// `industry-workshop` as the agent's unit starts it in a container whose
/// fence is loaded: it and all it starts can gain no privilege, as
/// `NoNewPrivileges=yes` makes it, and a packet it sends to an address is
/// refused with EPERM, as the packet filter refuses it. The agent's verb asks
/// both of its own process and starts no pi without them.
pub fn workshop_fenced(home: &Path) -> Command {
    workshop_answered(home, "sendto", nix::errno::Errno::EPERM)
}

/// The same where the call `call`, `sendto` to an address or `bind`, is
/// answered with `errno`.
pub fn workshop_answered(home: &Path, call: &str, errno: nix::errno::Errno) -> Command {
    let mut c = Command::new("setpriv");
    c.args(["--no-new-privs", "python3", "-I", "-c", CALL_ANSWERED]);
    c.args([call, &(errno as i32).to_string()]);
    c.arg(env!("CARGO_BIN_EXE_industry-workshop"));
    c.env("HOME", home);
    c
}

/// The same with no fence around its network.
pub fn workshop_unfenced(home: &Path) -> Command {
    let mut c = Command::new("setpriv");
    c.args(["--no-new-privs", env!("CARGO_BIN_EXE_industry-workshop")]);
    c.env("HOME", home);
    c
}

/// Runs its arguments after the first two under a filter of system calls that
/// answers the one it is given, `bind` or a `sendto` that names an address,
/// with that error, and lets the rest through: a test has no root to load a
/// packet filter with.
const CALL_ANSWERED: &str = r#"
import ctypes, os, platform, struct, sys
call, errno, *program = sys.argv[1:]
arm = platform.machine() == "aarch64"
number = {"sendto": (44, 206), "bind": (49, 200)}[call][arm]
low = 48 if call == "sendto" else 24
LOAD, EQUAL, ANSWER = 0x20, 0x15, 0x06
steps = [
    (LOAD, 0, 0, 0),              # the call's number
    (EQUAL, 0, 3, number),
    (LOAD, 0, 0, low),            # the low half of the address it is given
    (EQUAL, 1, 0, 0),
    (ANSWER, 0, 0, 0x00050000 | int(errno)),
    (ANSWER, 0, 0, 0x7FFF0000),   # allowed
]
code = ctypes.create_string_buffer(b"".join(struct.pack("HBBI", *s) for s in steps))
class Program(ctypes.Structure):
    _fields_ = [("len", ctypes.c_ushort), ("filter", ctypes.c_void_p)]
filtered = Program(len(steps), ctypes.addressof(code))
libc = ctypes.CDLL(None, use_errno=True)
if libc.prctl(22, 2, ctypes.byref(filtered), 0, 0):
    sys.exit(f"no filter: {os.strerror(ctypes.get_errno())}")
os.execv(program[0], program)
"#;
