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

/// [`workshop`] for the queue command, which asks a workshop's own socket
/// before the address a test gives it. On a machine that runs one, the test
/// stops here and never reaches it.
pub fn queue(home: &Path) -> Command {
    let live = Path::new(workshop::MILL_PATH);
    assert!(
        !live.exists(),
        "a workshop runs on this machine ({} is there), and this test would ask it",
        live.display()
    );
    workshop(home)
}

/// `industry-workshop` as the agent's unit starts it: it and all it starts can
/// gain no privilege, as `NoNewPrivileges=yes` makes it, and can make no user
/// namespace, as `RestrictNamespaces=yes` makes it. The agent's verb asks both
/// of its own process and starts no pi without them.
pub fn workshop_fenced(home: &Path) -> Command {
    workshop_answered(home, 1)
}

/// The same where making a user namespace is answered with `errno`, and 0 is
/// the answer that one was made. The last filter's answer counts, so this
/// holds in a container whose own filter refuses namespaces too.
pub fn workshop_answered(home: &Path, errno: i32) -> Command {
    let mut c = Command::new("setpriv");
    c.args(["--no-new-privs", "python3", "-I", "-c", ANSWERS_UNSHARE]);
    c.arg(errno.to_string());
    c.arg(env!("CARGO_BIN_EXE_industry-workshop"));
    c.env("HOME", home);
    c
}

/// Runs its arguments after the first under a filter of system calls that
/// answers `unshare` of the user namespace with that errno and lets the rest
/// through.
const ANSWERS_UNSHARE: &str = r#"
import ctypes, os, platform, struct, sys
unshare = 97 if platform.machine() == "aarch64" else 272
LOAD, EQUAL, ANY_BIT, ANSWER = 0x20, 0x15, 0x45, 0x06
steps = [
    (LOAD, 0, 0, 0),              # the call's number
    (EQUAL, 0, 3, unshare),
    (LOAD, 0, 0, 16),             # its flags
    (ANY_BIT, 0, 1, 0x10000000),  # CLONE_NEWUSER
    (ANSWER, 0, 0, 0x00050000 | int(sys.argv[1])),
    (ANSWER, 0, 0, 0x7FFF0000),   # allowed
]
code = ctypes.create_string_buffer(b"".join(struct.pack("HBBI", *s) for s in steps))
class Program(ctypes.Structure):
    _fields_ = [("len", ctypes.c_ushort), ("filter", ctypes.c_void_p)]
filtered = Program(len(steps), ctypes.addressof(code))
libc = ctypes.CDLL(None, use_errno=True)
if libc.prctl(22, 2, ctypes.byref(filtered), 0, 0):
    sys.exit(f"no filter: {os.strerror(ctypes.get_errno())}")
os.execv(sys.argv[2], sys.argv[2:])
"#;
