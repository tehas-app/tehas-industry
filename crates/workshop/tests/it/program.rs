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
/// `answers` ([`testing::calls_answered`]) is answered with its errno, and 0 is the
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
    let refused = [("unshare", Errno::EPERM as i32)];
    let all: Vec<_> = refused.iter().chain(answers).copied().collect();
    let words = testing::calls_answered(&all);
    let mut c = Command::new(&words[0]);
    c.args(&words[1..]);
    c.arg(env!("CARGO_BIN_EXE_industry-workshop"));
    c.env("HOME", home);
    c
}
