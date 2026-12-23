//! The socket systemd hands over: which descriptor it is, by the names of
//! `sd_listen_fds_with_names(3)`, and the user it is for.
//!
//! systemd says it in the environment of the process it starts, and to that
//! process alone: `LISTEN_PID` is its pid, `LISTEN_FDS` how many descriptors
//! follow the standard three, and `LISTEN_FDNAMES` their names. A process
//! these were not meant for, as any other start of the workshop, takes
//! nothing.

use std::os::unix::net::UnixListener;

use listenfd::ListenFd;
use nix::unistd::{User, close};

/// The descriptor's name: `FileDescriptorName=` of the socket's unit.
pub const PROGRAM_SOCKET: &str = "ui";

/// The user the Interface's program runs as, the only one answered.
pub const PROGRAM_USER: &str = "interface";

/// The program's socket, listening, and the uid that may ask on it.
pub struct ProgramSocket {
    pub listener: UnixListener,
    pub uid: u32,
}

/// The names of the descriptors handed to process `pid`, in their order, as
/// the environment `var` says. Words that do not agree are refused rather
/// than guessed at.
fn names(pid: u32, var: impl Fn(&str) -> Option<String>) -> Result<Vec<String>, String> {
    let (Some(of), Some(count)) = (var("LISTEN_PID"), var("LISTEN_FDS")) else {
        return Ok(Vec::new());
    };
    let of: u32 = of
        .parse()
        .map_err(|_| format!("LISTEN_PID {of:?} is no process"))?;
    if of != pid {
        return Ok(Vec::new());
    }
    let count: u16 = count
        .parse()
        .map_err(|_| format!("LISTEN_FDS {count:?} is no count"))?;
    let count = usize::from(count);
    let names: Vec<String> = match var("LISTEN_FDNAMES") {
        Some(names) if count > 0 => names.split(':').map(str::to_owned).collect(),
        // What systemd calls one with no name.
        _ => vec!["unknown".to_owned(); count],
    };
    if names.len() != count {
        return Err(format!(
            "LISTEN_FDNAMES names {} descriptors and LISTEN_FDS counts {count}",
            names.len()
        ));
    }
    Ok(names)
}

/// The socket named [`PROGRAM_SOCKET`], when systemd handed this process
/// one, for `user`. A descriptor of another name is closed, and this one is
/// marked, so no program the workshop starts inherits either. Err: what was
/// handed over cannot be served, or not to `user` alone, and the start must
/// stop.
///
/// Called first of all, while nothing else has a descriptor open.
pub fn program_socket(user: &str) -> Result<Option<ProgramSocket>, String> {
    let names = names(std::process::id(), |k| std::env::var(k).ok())?;
    if names.is_empty() {
        return Ok(None);
    }
    let mut fds = ListenFd::from_env();
    if fds.len() != names.len() {
        return Err("the descriptors handed over cannot be read".to_owned());
    }
    let mut found = None;
    for (at, name) in names.iter().enumerate() {
        if name != PROGRAM_SOCKET {
            eprintln!("industry-workshop: closed the descriptor {name:?}: it is not for us");
            if let Ok(Some(fd)) = fds.take_raw_fd(at) {
                close(fd).map_err(|e| format!("the descriptor {name:?}: {e}"))?;
            }
            continue;
        }
        let listener = fds
            .take_unix_listener(at)
            .map_err(|e| format!("the descriptor {PROGRAM_SOCKET:?}: {e}"))?;
        if found.is_some() {
            return Err(format!("two descriptors are called {PROGRAM_SOCKET:?}"));
        }
        found = listener;
    }
    let Some(listener) = found else {
        return Ok(None);
    };
    let uid = match User::from_name(user) {
        Ok(Some(u)) if !u.uid.is_root() => u.uid.as_raw(),
        Ok(Some(_)) => return Err(format!("the user {user:?} is root")),
        Ok(None) => {
            return Err(format!(
                "the socket {PROGRAM_SOCKET:?} is for {user:?}, no user here"
            ));
        }
        Err(e) => return Err(format!("the user {user:?}: {e}")),
    };
    Ok(Some(ProgramSocket { listener, uid }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(pid: &str, fds: &str, named: Option<&str>) -> Result<Vec<String>, String> {
        names(7, |k| match k {
            "LISTEN_PID" => Some(pid.to_owned()),
            "LISTEN_FDS" => Some(fds.to_owned()),
            "LISTEN_FDNAMES" => named.map(str::to_owned),
            _ => None,
        })
    }

    #[test]
    fn the_descriptors_are_this_process_s_alone() {
        assert_eq!(names(7, |_| None).unwrap(), [""; 0]);
        assert_eq!(of("8", "1", Some("ui")).unwrap(), [""; 0]);
        assert_eq!(of("7", "2", Some("ui:other")).unwrap(), ["ui", "other"]);
        assert_eq!(of("7", "1", None).unwrap(), ["unknown"]);
        assert_eq!(of("7", "0", Some("")).unwrap(), [""; 0]);
    }

    /// Set where the test below runs itself with descriptors handed over.
    const CHILD: &str = "INSIDE_HANDED_CHILD";

    /// This process's descriptor `fd` is open, and closes on an exec.
    fn marked(fd: u32) -> Option<bool> {
        let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{fd}")).ok()?;
        let flags = info.lines().find_map(|l| l.strip_prefix("flags:"))?;
        let flags = u32::from_str_radix(flags.trim(), 8).ok()?;
        Some(flags & 0o2_000_000 != 0)
    }

    /// A whole hand-over, as systemd does it: the socket is taken by its
    /// name wherever it stands, for the uid of the user, marked so that no
    /// child has it, and the other descriptor is closed.
    #[test]
    fn the_socket_is_taken_by_its_name_and_kept_from_children() {
        use std::io::Read as _;
        use std::os::fd::OwnedFd;
        use std::os::unix::net::UnixStream;
        use std::process::Command;

        if std::env::var_os(CHILD).is_some() {
            let own = User::from_uid(nix::unistd::getuid()).unwrap().unwrap();
            assert_eq!((marked(3), marked(4)), (Some(false), Some(false)));
            let got = program_socket(&own.name).unwrap().expect("the socket");
            assert_eq!(got.uid, own.uid.as_raw());
            assert_eq!((marked(3), marked(4)), (None, Some(true)));
            got.listener.accept().unwrap();
            return;
        }
        let dir = testing::TestDir::new("inside-handed");
        let path = dir.path().join("ui.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let mut asks = UnixStream::connect(&path).unwrap();
        let me = "inside::handed::tests::the_socket_is_taken_by_its_name_and_kept_from_children";
        let out = Command::new("sh")
            .arg("-c")
            .arg(
                "exec 4<&0 3</dev/null </dev/null; LISTEN_PID=$$; export LISTEN_PID; \
                 exec \"$0\" --exact \"$1\" --nocapture",
            )
            .arg(std::env::current_exe().unwrap())
            .arg(me)
            .env("LISTEN_FDS", "2")
            .env("LISTEN_FDNAMES", format!("other:{PROGRAM_SOCKET}"))
            .env(CHILD, "1")
            .stdin(OwnedFd::from(listener))
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{said}");
        assert!(said.contains("1 passed"), "{said}");
        // Taken in and let go by the child, not left waiting.
        assert_eq!(asks.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn words_that_do_not_agree_are_refused() {
        for (pid, fds, named) in [("x", "1", "ui"), ("7", "-1", "ui"), ("7", "2", "ui")] {
            assert!(of(pid, fds, Some(named)).is_err(), "{pid} {fds} {named}");
        }
    }
}
