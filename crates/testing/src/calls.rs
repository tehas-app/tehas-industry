//! A program that is answered by the kernel as a test says.

/// The words that start the program after them so that it can gain no
/// privilege, and each call of `answers` ([`CALLS_ANSWERED`]) is answered with
/// its errno, where 0 is the answer that it was done.
pub fn calls_answered(answers: &[(&str, i32)]) -> Vec<String> {
    let words = ["setpriv", "--no-new-privs", "python3", "-I", "-c"];
    let answers = answers
        .iter()
        .map(|(call, errno)| format!("{call}={errno}"));
    let words = words.into_iter().chain([CALLS_ANSWERED]);
    words.map(str::to_owned).chain(answers).collect()
}

/// Runs its first argument without a `=`, and those after it, under a filter
/// of system calls for each `call=errno` before it. That call is answered
/// with the errno and the rest goes through: a `sendto` that names an address,
/// `bind`, `unshare` of the user namespace, `openat` that opens a place and
/// reads nothing, `clone` and `clone3`, where they make a thread, and `getuid`
/// and `geteuid`, for which 0 is root. A test has no root to load a packet
/// filter with, nor to be another user.
const CALLS_ANSWERED: &str = r#"
import ctypes, os, platform, struct, sys
arm = platform.machine() == "aarch64"
ANY = 0xFFFFFFFF
# Each call's two numbers, where the low half of the argument asked about lies,
# and the bits of it of which one has to be set. With no bits it is always it.
CALLS = {
    "sendto": ((44, 206), 48, ANY),          # the address
    "bind": ((49, 200), 24, ANY),            # the address
    "openat": ((257, 56), 32, 0x00200000),   # O_PATH
    "unshare": ((272, 97), 16, 0x10000000),  # CLONE_NEWUSER
    "clone": ((56, 220), 16, 0x00010000),    # CLONE_THREAD
    "clone3": ((435, 435), 16, ANY),         # its flags are in memory: any
    "getuid": ((102, 174), 0, 0),
    "geteuid": ((107, 175), 0, 0),
}
LOAD, EQUAL, ANY_BIT, ANSWER = 0x20, 0x15, 0x45, 0x06
class Program(ctypes.Structure):
    _fields_ = [("len", ctypes.c_ushort), ("filter", ctypes.c_void_p)]
libc = ctypes.CDLL(None, use_errno=True)
program = sys.argv[1:]
while "=" in program[0]:
    call, errno = program.pop(0).split("=")
    number, low, bits = CALLS[call]
    asked = [(LOAD, 0, 0, low), (ANY_BIT, 0, 1, bits)] if bits else []
    steps = [
        (LOAD, 0, 0, 0),              # the call's number
        (EQUAL, 0, len(asked) + 1, number[arm]),
        *asked,
        (ANSWER, 0, 0, 0x00050000 | int(errno)),
        (ANSWER, 0, 0, 0x7FFF0000),   # allowed
    ]
    code = ctypes.create_string_buffer(b"".join(struct.pack("HBBI", *s) for s in steps))
    filtered = Program(len(steps), ctypes.addressof(code))
    if libc.prctl(22, 2, ctypes.byref(filtered), 0, 0):
        sys.exit(f"no filter: {os.strerror(ctypes.get_errno())}")
os.execv(program[0], program)
"#;
