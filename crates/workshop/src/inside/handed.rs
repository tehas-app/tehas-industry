//! The sockets systemd hands over: which descriptor each is, by the names of
//! `sd_listen_fds_with_names(3)`, and the one user each is for.
//!
//! systemd says it in the environment of the process it starts, and to that
//! process alone: `LISTEN_PID` is its pid, `LISTEN_FDS` how many descriptors
//! follow the standard three, and `LISTEN_FDNAMES` their names. A process
//! these were not meant for, as any other start of the workshop, takes
//! nothing.

use std::os::unix::net::UnixListener;

use listenfd::ListenFd;
use nix::unistd::{User, close, getuid};
pub use port_site::sites::AGENT_USER;

use crate::user::user_named;

/// The name of the program's descriptor: `FileDescriptorName=` of the
/// socket's unit.
pub const PROGRAM_SOCKET: &str = "ui";

/// The name of the descriptor of the agent's way to the queue. Its user is
/// [`AGENT_USER`].
pub const MILL_SOCKET: &str = "mill";

/// The user the Interface's program runs as, the only one answered.
pub const PROGRAM_USER: &str = "interface";

/// The program's socket, listening, and the uid that may ask on it.
pub struct ProgramSocket {
    pub listener: UnixListener,
    pub uid: u32,
}

/// The socket of the agent's way to the queue, listening, and the uid that
/// may ask on it. A type of its own, so neither is served for the other.
pub struct MillSocket {
    pub listener: UnixListener,
    pub uid: u32,
}

/// What systemd handed this process. The workshop starts with both sockets or
/// with none ([`HandedSockets::served_by`]).
#[derive(Default)]
pub struct HandedSockets {
    pub program: Option<ProgramSocket>,
    pub mill: Option<MillSocket>,
}

/// Who answers people at `[workshop] listen`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServedBy {
    /// The workshop, which was handed no socket.
    Workshop,
    /// The Interface's program, which asks the workshop on its socket.
    Program,
}

impl HandedSockets {
    /// Who has the people's address, which these sockets alone say. Err: one
    /// of the two is missing. They go together: with the program at the
    /// address, the agent's one way to the queue is its own socket.
    fn served_by(&self) -> Result<ServedBy, String> {
        let alone = |here, missing| {
            Err(format!(
                "the socket {here:?} was handed over without {missing:?}: both or none"
            ))
        };
        match (&self.program, &self.mill) {
            (None, None) => Ok(ServedBy::Workshop),
            (Some(_), Some(_)) => Ok(ServedBy::Program),
            (Some(_), None) => alone(PROGRAM_SOCKET, MILL_SOCKET),
            (None, Some(_)) => alone(MILL_SOCKET, PROGRAM_SOCKET),
        }
    }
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

/// What the workshop starts with: the sockets of [`handed_sockets`], and who
/// has the people's address by them. Err: the start must stop.
///
/// Called first of all, while nothing else has a descriptor open.
pub fn sockets_to_serve(
    program: &str,
    agent: &str,
    own: Option<&str>,
) -> Result<(ServedBy, HandedSockets), String> {
    let handed = handed_sockets(program, agent, own)?;
    Ok((handed.served_by()?, handed))
}

/// The sockets named [`PROGRAM_SOCKET`], for the user `program`, and
/// [`MILL_SOCKET`], for the user `agent`, each when systemd handed this
/// process one. A descriptor of another name is closed, and these are
/// marked, so no program the workshop starts inherits any. Err: what was
/// handed over cannot be served, or not to its user alone, and the start
/// must stop.
///
/// `own` is the user the workshop becomes, or none where it stays who it is.
/// It, `program` and `agent` are to be users apart: of two with one uid, each
/// could ask as the other.
fn handed_sockets(program: &str, agent: &str, own: Option<&str>) -> Result<HandedSockets, String> {
    let names = names(std::process::id(), |k| std::env::var(k).ok())?;
    if names.is_empty() {
        return Ok(HandedSockets::default());
    }
    let mut fds = ListenFd::from_env();
    if fds.len() != names.len() {
        return Err("the descriptors handed over cannot be read".to_owned());
    }
    let (mut ui, mut mill) = (None, None);
    for (at, name) in names.iter().enumerate() {
        let found = match name.as_str() {
            PROGRAM_SOCKET => &mut ui,
            MILL_SOCKET => &mut mill,
            _ => {
                eprintln!("industry-workshop: closed the descriptor {name:?}: it is not for us");
                if let Ok(Some(fd)) = fds.take_raw_fd(at) {
                    close(fd).map_err(|e| format!("the descriptor {name:?}: {e}"))?;
                }
                continue;
            }
        };
        let listener = fds
            .take_unix_listener(at)
            .map_err(|e| format!("the descriptor {name:?}: {e}"))?;
        if found.is_some() {
            return Err(format!("two descriptors are called {name:?}"));
        }
        *found = listener;
    }
    let uid = |socket, user| asker(socket, user, user_named(user));
    let program = match ui {
        Some(listener) => Some(ProgramSocket {
            listener,
            uid: uid(PROGRAM_SOCKET, program)?,
        }),
        None => None,
    };
    let mill = match mill {
        Some(listener) => Some(MillSocket {
            listener,
            uid: uid(MILL_SOCKET, agent)?,
        }),
        None => None,
    };
    let handed = HandedSockets { program, mill };
    apart(&handed, own)?;
    Ok(handed)
}

/// Refuses two users of one uid among those of the sockets `handed` and the
/// workshop's `own`.
fn apart(handed: &HandedSockets, own: Option<&str>) -> Result<(), String> {
    let program = handed.program.as_ref().map(|s| s.uid);
    let mill = handed.mill.as_ref().map(|s| s.uid);
    if let (Some(uid), true) = (program, program == mill) {
        return Err(format!(
            "the sockets {PROGRAM_SOCKET:?} and {MILL_SOCKET:?} are for one uid, {uid}"
        ));
    }
    let own = match own.map(|name| (name, user_named(name))) {
        None => getuid(),
        Some((_, Ok(Some(user)))) => user.uid,
        Some((name, Ok(None))) => return Err(format!("no user {name:?}")),
        Some((name, Err(e))) => return Err(format!("the user {name:?}: {e}")),
    };
    for (socket, uid) in [(PROGRAM_SOCKET, program), (MILL_SOCKET, mill)] {
        if uid == Some(own.as_raw()) {
            return Err(format!(
                "the socket {socket:?} is for uid {own}, the workshop's own"
            ));
        }
    }
    Ok(())
}

/// The uid that may ask on `socket`, of the system's answer for the name
/// `user`. Err: why there is none, and the start must stop.
fn asker(socket: &str, user: &str, found: nix::Result<Option<User>>) -> Result<u32, String> {
    match found {
        Ok(Some(u)) if !u.uid.is_root() => Ok(u.uid.as_raw()),
        Ok(Some(_)) => Err(format!("the user {user:?} is root")),
        Ok(None) => Err(format!(
            "the socket {socket:?} is for {user:?}, no user here"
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
    /// users it asks the sockets for.
    const CHILD: &str = "INSIDE_HANDED_CHILD";

    /// The user the workshop is said to become where a test's own user is one
    /// that may ask. No machine is without it.
    const WORKSHOP: Option<&str> = Some("root");

    /// Another user every machine has, and no test runs as.
    const OTHER: &str = "daemon";

    /// Runs the test `me` of this module again as systemd starts a service:
    /// `listener` on descriptor 4, `third` of the shell on 3, called
    /// `named`, and [`CHILD`] for `users`. The shell has `other` as its 2,
    /// where there is one. Gives back whether it passed, and
    /// all it said. It has 20 seconds: one that takes a wrong socket, or one
    /// it should refuse, may wait on it for ever.
    fn again(
        me: &str,
        listener: UnixListener,
        other: Option<UnixListener>,
        third: &str,
        named: &str,
        users: &str,
    ) -> (bool, String) {
        let mut child = std::process::Command::new("timeout");
        if let Some(other) = other {
            child.stderr(std::os::fd::OwnedFd::from(other));
        }
        let out = child
            .args(["-k", "1", "20", "sh", "-c"])
            .arg(format!(
                "exec 4<&0 3<{third} 2>&1 </dev/null; LISTEN_PID=$$; export LISTEN_PID; \
                 exec \"$0\" --exact \"$1\" --nocapture"
            ))
            .arg(std::env::current_exe().unwrap())
            .arg(format!("inside::handed::tests::{me}"))
            .env("LISTEN_FDS", "2")
            .env("LISTEN_FDNAMES", named)
            .env(CHILD, users)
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
            // The other socket's user is looked up only for its own.
            let handed = handed_sockets(&own.name, "no-such-user-here", WORKSHOP).unwrap();
            assert!(handed.mill.is_none());
            let got = handed.program.expect("the socket");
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
        let (passed, said) = again(me, listener, None, "/dev/null", &named, &own.name);
        assert!(passed, "{said}");
        // Taken in and let go by the child, not left waiting.
        assert_eq!(asks.read(&mut [0]).unwrap(), 0);
    }

    /// Both at once, in the order the units do not promise: each is the
    /// socket of its own name and for its own user, and both are kept from
    /// children.
    #[test]
    fn both_sockets_are_told_apart_by_their_names() {
        use std::os::unix::net::UnixStream;

        let own = User::from_uid(nix::unistd::getuid()).unwrap().unwrap();
        if std::env::var_os(CHILD).is_some() {
            let got = handed_sockets(&own.name, OTHER, WORKSHOP).unwrap();
            let (ui, mill) = (got.program.unwrap(), got.mill.unwrap());
            let other = User::from_name(OTHER).unwrap().unwrap();
            assert_eq!((ui.uid, mill.uid), (own.uid.as_raw(), other.uid.as_raw()));
            let end = |l: &UnixListener| {
                let at = l.local_addr().unwrap();
                at.as_pathname().unwrap().file_name().unwrap().to_owned()
            };
            assert_eq!(
                (end(&ui.listener), end(&mill.listener)),
                ("ui.sock".into(), "mill.sock".into())
            );
            assert_eq!((marked(3), marked(4)), (Some(true), Some(true)));
            mill.listener.accept().unwrap();
            return;
        }
        let dir = testing::TestDir::new("inside-both");
        let ui = UnixListener::bind(dir.path().join("ui.sock")).unwrap();
        let mill = UnixListener::bind(dir.path().join("mill.sock")).unwrap();
        let _asks = UnixStream::connect(dir.path().join("mill.sock")).unwrap();
        let me = "both_sockets_are_told_apart_by_their_names";
        let named = format!("{PROGRAM_SOCKET}:{MILL_SOCKET}");
        let (passed, said) = again(me, mill, Some(ui), "&2", &named, &own.name);
        assert!(passed, "{said}");
    }

    /// The child of a test of refusals: takes the sockets for the users in
    /// [`CHILD`], the program's, the agent's and the workshop's own, the last
    /// empty where it stays who it is, and says what came of it. False where
    /// this process is no such child.
    fn takes_as_told() -> bool {
        let Ok(users) = std::env::var(CHILD) else {
            return false;
        };
        let users: Vec<&str> = users.split(':').collect();
        let own = Some(users[2]).filter(|own| !own.is_empty());
        match handed_sockets(users[0], users[1], own) {
            Ok(got) => println!(
                "taken for uids {:?} {:?}",
                got.program.map(|s| s.uid),
                got.mill.map(|s| s.uid)
            ),
            Err(why) => println!("refused: {why}"),
        }
        true
    }

    /// That what a child of [`takes_as_told`] said is a refusal for `why`.
    fn is_refused((passed, said): (bool, String), why: &str) {
        assert!(passed, "{said}");
        let refused = said.lines().find(|l| l.contains("refused: "));
        assert!(refused.is_some_and(|l| l.contains(why)), "{why}: {said}");
    }

    /// Root is on every machine, and no machine has the last user.
    #[test]
    fn a_socket_for_root_or_nobody_and_two_of_one_name_are_refused() {
        if takes_as_told() {
            return;
        }
        let own = User::from_uid(nix::unistd::getuid()).unwrap().unwrap();
        let one = format!("other:{PROGRAM_SOCKET}");
        let two = format!("{PROGRAM_SOCKET}:{PROGRAM_SOCKET}");
        let mill = format!("other:{MILL_SOCKET}");
        let mills = format!("{MILL_SOCKET}:{MILL_SOCKET}");
        let (own, none) = (own.name.as_str(), "no-such-user-here");
        let root = "the user \"root\" is root";
        for (third, named, program, agent, why) in [
            ("/dev/null", &one, "root", own, root),
            ("/dev/null", &one, none, own, "no user here"),
            ("&4", &two, own, own, "two descriptors are called \"ui\""),
            ("/dev/null", &mill, own, "root", root),
            ("/dev/null", &mill, own, none, "the socket \"mill\" is for"),
            (
                "&4",
                &mills,
                own,
                own,
                "two descriptors are called \"mill\"",
            ),
        ] {
            let dir = testing::TestDir::new("inside-refused");
            let listener = UnixListener::bind(dir.path().join("ui.sock")).unwrap();
            let me = "a_socket_for_root_or_nobody_and_two_of_one_name_are_refused";
            let users = format!("{program}:{agent}:root");
            is_refused(again(me, listener, None, third, named, &users), why);
        }
    }

    /// Two users with one uid: the two sockets', or a socket's and the
    /// workshop's own, whether it is that user already or is to become it.
    #[test]
    fn users_that_are_not_apart_are_refused() {
        if takes_as_told() {
            return;
        }
        let own = User::from_uid(getuid()).unwrap().unwrap().name;
        let both = format!("{PROGRAM_SOCKET}:{MILL_SOCKET}");
        let ui = format!("other:{PROGRAM_SOCKET}");
        let mill = format!("other:{MILL_SOCKET}");
        let own_of = |socket| format!("the socket {socket:?} is for uid");
        for (third, named, users, why) in [
            (
                "&2",
                &both,
                format!("{own}:{own}:root"),
                "are for one uid".to_owned(),
            ),
            (
                "/dev/null",
                &ui,
                format!("{own}:{OTHER}:"),
                own_of(PROGRAM_SOCKET),
            ),
            (
                "/dev/null",
                &ui,
                format!("{OTHER}:{own}:{OTHER}"),
                own_of(PROGRAM_SOCKET),
            ),
            (
                "/dev/null",
                &mill,
                format!("{OTHER}:{own}:"),
                own_of(MILL_SOCKET),
            ),
            (
                "/dev/null",
                &mill,
                format!("{own}:{OTHER}:{OTHER}"),
                own_of(MILL_SOCKET),
            ),
            (
                "/dev/null",
                &mill,
                format!("{own}:{OTHER}:no-such-user-here"),
                "no user".to_owned(),
            ),
        ] {
            let dir = testing::TestDir::new("inside-apart");
            let bind = |name| UnixListener::bind(dir.path().join(name)).unwrap();
            let (first, second) = (bind("first.sock"), bind("second.sock"));
            let me = "users_that_are_not_apart_are_refused";
            is_refused(again(me, second, Some(first), third, named, &users), &why);
        }
    }

    /// The sockets alone say who has the people's address, as they come from
    /// systemd: none, both in either order, and one, which is refused.
    #[test]
    fn both_sockets_or_none_say_who_has_the_people_s_address() {
        if let Ok(own) = std::env::var(CHILD) {
            match sockets_to_serve(&own, OTHER, WORKSHOP) {
                Ok((by, got)) => println!(
                    "served by {by:?} {} {}",
                    got.program.is_some(),
                    got.mill.is_some()
                ),
                Err(why) => println!("refused: {why}"),
            }
            return;
        }
        let own = User::from_uid(getuid()).unwrap().unwrap().name;
        let (ui, mill) = (PROGRAM_SOCKET, MILL_SOCKET);
        for (third, named, says) in [
            ("/dev/null", "one:other".to_owned(), "Workshop false false"),
            ("&2", format!("{ui}:{mill}"), "Program true true"),
            ("&2", format!("{mill}:{ui}"), "Program true true"),
            ("/dev/null", format!("other:{ui}"), "without \"mill\""),
            ("/dev/null", format!("other:{mill}"), "without \"ui\""),
        ] {
            let dir = testing::TestDir::new("inside-served-by");
            let bind = |name| UnixListener::bind(dir.path().join(name)).unwrap();
            let me = "both_sockets_or_none_say_who_has_the_people_s_address";
            let (first, second) = (bind("first.sock"), bind("second.sock"));
            let (passed, said) = again(me, second, Some(first), third, &named, &own);
            assert!(passed, "{said}");
            assert!(said.contains(says), "{named}: {said}");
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
            let refused = asker("ui", "someone", where_the_lookup_says(errno)).unwrap_err();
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
