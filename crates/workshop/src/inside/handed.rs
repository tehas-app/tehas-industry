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

use crate::user::user_named;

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
    let uid = asker(user, user_named(user))?;
    Ok(Some(ProgramSocket { listener, uid }))
}

/// The uid that may ask, of the system's answer for the name `user`. Err: why
/// there is none, and the start must stop.
fn asker(user: &str, found: nix::Result<Option<User>>) -> Result<u32, String> {
    match found {
        Ok(Some(u)) if !u.uid.is_root() => Ok(u.uid.as_raw()),
        Ok(Some(_)) => Err(format!("the user {user:?} is root")),
        Ok(None) => Err(format!(
            "the socket {PROGRAM_SOCKET:?} is for {user:?}, no user here"
        )),
        Err(e) => Err(format!("the user {user:?}: {e}")),
    }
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

    /// Set where a test below runs itself with descriptors handed over: the
    /// user it asks the socket for.
    const CHILD: &str = "INSIDE_HANDED_CHILD";

    /// Runs the test `me` of this module again as systemd starts a service:
    /// `listener` on descriptor 4, `third` of the shell on 3, called
    /// `named`, and [`CHILD`] for `user`. Gives back whether it passed, and
    /// all it said. It has 20 seconds: one that takes a wrong socket, or one
    /// it should refuse, may wait on it for ever.
    fn again(
        me: &str,
        listener: UnixListener,
        third: &str,
        named: &str,
        user: &str,
    ) -> (bool, String) {
        let out = std::process::Command::new("timeout")
            .args(["-k", "1", "20", "sh", "-c"])
            .arg(format!(
                "exec 4<&0 3<{third} </dev/null; LISTEN_PID=$$; export LISTEN_PID; \
                 exec \"$0\" --exact \"$1\" --nocapture"
            ))
            .arg(std::env::current_exe().unwrap())
            .arg(format!("inside::handed::tests::{me}"))
            .env("LISTEN_FDS", "2")
            .env("LISTEN_FDNAMES", named)
            .env(CHILD, user)
            .stdin(std::os::fd::OwnedFd::from(listener))
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        let ran = said.contains("1 passed");
        (
            out.status.success() && ran,
            format!("{}: {said}", out.status),
        )
    }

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
        use std::os::unix::net::UnixStream;

        let own = User::from_uid(nix::unistd::getuid()).unwrap().unwrap();
        if std::env::var_os(CHILD).is_some() {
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
        let limit = std::time::Duration::from_secs(20);
        asks.set_read_timeout(Some(limit)).unwrap();
        let me = "the_socket_is_taken_by_its_name_and_kept_from_children";
        let named = format!("other:{PROGRAM_SOCKET}");
        let (passed, said) = again(me, listener, "/dev/null", &named, &own.name);
        assert!(passed, "{said}");
        // Taken in and let go by the child, not left waiting.
        assert_eq!(asks.read(&mut [0]).unwrap(), 0);
    }

    /// Root is on every machine, and no machine has the last user.
    #[test]
    fn a_socket_for_root_or_nobody_and_two_of_one_name_are_refused() {
        if let Ok(user) = std::env::var(CHILD) {
            match program_socket(&user) {
                Ok(got) => println!("taken for uid {:?}", got.map(|s| s.uid)),
                Err(why) => println!("refused: {why}"),
            }
            return;
        }
        let own = User::from_uid(nix::unistd::getuid()).unwrap().unwrap();
        let one = format!("other:{PROGRAM_SOCKET}");
        let two = format!("{PROGRAM_SOCKET}:{PROGRAM_SOCKET}");
        for (third, named, user, why) in [
            ("/dev/null", &one, "root", "the user \"root\" is root"),
            ("/dev/null", &one, "no-such-user-here", "no user here"),
            ("&4", &two, &own.name, "two descriptors are called \"ui\""),
        ] {
            let dir = testing::TestDir::new("inside-refused");
            let listener = UnixListener::bind(dir.path().join("ui.sock")).unwrap();
            let me = "a_socket_for_root_or_nobody_and_two_of_one_name_are_refused";
            let (passed, said) = again(me, listener, third, named, user);
            assert!(passed, "{said}");
            let refused = said.lines().find(|l| l.contains("refused: "));
            assert!(refused.is_some_and(|l| l.contains(why)), "{said}");
        }
    }

    /// Each is a refusal, and so an end with 78: a lookup that says `ENOENT`
    /// found no such user, and any other error is named as it is.
    #[test]
    fn a_lookup_that_fails_is_refused_by_its_own_reason() {
        use crate::user::tests::where_the_lookup_says;
        use nix::errno::Errno;

        for (errno, why) in [
            (Errno::ENOENT, "no user here"),
            (Errno::EPERM, "EPERM"),
            (Errno::EIO, "EIO"),
        ] {
            let refused = asker("someone", where_the_lookup_says(errno)).unwrap_err();
            assert!(refused.contains(why), "{refused}");
        }
    }

    #[test]
    fn words_that_do_not_agree_are_refused() {
        for (pid, fds, named) in [("x", "1", "ui"), ("7", "-1", "ui"), ("7", "2", "ui")] {
            assert!(of(pid, fds, Some(named)).is_err(), "{pid} {fds} {named}");
        }
    }
}
