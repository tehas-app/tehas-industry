//! The sockets systemd hands over: which descriptor each is, by the names of
//! `sd_listen_fds_with_names(3)`, and the one user each is for.
//!
//! systemd says it in the environment of the process it starts, and to that
//! process alone: `LISTEN_PID` is its pid, `LISTEN_FDS` how many descriptors
//! follow the standard three, and `LISTEN_FDNAMES` their names. A process
//! these were not meant for, as any other start of the workshop, takes
//! nothing.

use std::net::TcpListener;
use std::os::unix::net::UnixListener;

use listenfd::ListenFd;
use nix::unistd::{User, close, getuid};
use port_site::sites::{MILLS_ENV, mill_id};

use crate::user::user_named;

/// The name of the program's descriptor: `FileDescriptorName=` of the
/// socket's unit.
pub const PROGRAM_SOCKET: &str = "ui";

/// The name of the descriptor of the way to `factory`'s queue, and of the user
/// that may ask there: the one its sessions run as.
pub fn mill_socket(factory: &str) -> String {
    format!("mill-{}", mill_id(factory))
}

/// The names ([`mill_socket`]) of the queue's sockets this workshop is to be
/// handed, by the factories that its unit names.
pub fn mill_sockets() -> Vec<String> {
    let named = std::env::var(MILLS_ENV).unwrap_or_default();
    named.split_whitespace().map(mill_socket).collect()
}

/// The name of the descriptor of the port for the annexes and the senders.
pub const ANNEX_SOCKET: &str = "annex";

/// The user the Interface's program runs as, the only one answered.
pub const PROGRAM_USER: &str = "interface";

/// The program's socket, listening, and the uid that may ask on it.
pub struct ProgramSocket {
    pub listener: UnixListener,
    pub uid: u32,
}

/// A socket of the way to the queue, listening, and the uid that may ask on
/// it. A type of its own, so neither is served for the other.
pub struct MillSocket {
    /// Its descriptor's name, by which it was asked for.
    pub name: String,
    pub listener: UnixListener,
    pub uid: u32,
}

/// The port for the annexes and the senders, listening. Who may ask on it is
/// known by the address a call comes from ([`super::serve_annexes`]).
pub struct AnnexSocket {
    pub listener: TcpListener,
}

/// What systemd handed this process. Which of them go together is said in
/// [`HandedSockets::served_by`].
#[derive(Default)]
pub struct HandedSockets {
    pub program: Option<ProgramSocket>,
    /// Each has a user of its own, in the order they were asked for.
    pub mills: Vec<MillSocket>,
    pub annex: Option<AnnexSocket>,
}

/// What a start says that was handed no socket for the program. People are
/// answered by the program alone, so nobody would be: the unit is one that
/// `workshop create` of this release did not write.
pub const NOT_HANDED: &str = "systemd handed no socket: this workshop answers nobody. \
                              On industry's host run: sudo industry workshop create";

/// Who answers people at `[workshop] listen`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServedBy {
    /// The workshop, which was handed no socket but the queue's, or none.
    Workshop,
    /// The Interface's program, which asks the workshop on its socket.
    Program,
}

impl HandedSockets {
    /// Who has the people's address, which the program's socket alone says.
    /// Err: one is missing that goes with another, or there is none for the
    /// program ([`NOT_HANDED`]). `mills` are the queue's
    /// sockets of this workshop: all of them or none, since a session whose
    /// own is missing would have no way to its queue. With the program at the
    /// address they are the sessions' one way there, and the annexes' and the
    /// senders' one way in is their port, so then none may be missing.
    fn served_by(&self, mills: &[(&str, &str)]) -> Result<ServedBy, String> {
        let program = self.program.is_some();
        if mills.is_empty() && (program || self.annex.is_some()) {
            return Err(format!(
                "a socket was handed over without the queue's: {MILLS_ENV} names no factory"
            ));
        }
        let mut all = vec![
            (PROGRAM_SOCKET, program),
            (ANNEX_SOCKET, self.annex.is_some()),
        ];
        let of_mills = mills
            .iter()
            .map(|(name, _)| (*name, self.mills.iter().any(|m| m.name == *name)));
        if program || self.annex.is_some() {
            all.extend(of_mills);
        } else {
            all = of_mills.collect();
        }
        let (here, missing): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, handed)| *handed);
        if !here.is_empty() && !missing.is_empty() {
            let called = |of: &[(&str, bool)]| {
                let of: Vec<_> = of.iter().map(|(name, _)| format!("{name:?}")).collect();
                of.join(" and ")
            };
            return Err(format!(
                "the socket {} was handed over without {}, which goes with it",
                called(&here),
                called(&missing)
            ));
        }
        match program {
            true => Ok(ServedBy::Program),
            false => Err(NOT_HANDED.to_owned()),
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
/// has the people's address by them. Err: the start must stop. So it does with
/// no socket for the program ([`NOT_HANDED`]), also where the queue's are there.
///
/// Called first of all: nothing else has a descriptor open, and no secret was
/// read, no user changed and no store opened before a start that stops here.
pub fn sockets_to_serve(
    program: &str,
    mills: &[(&str, &str)],
    own: Option<&str>,
) -> Result<(ServedBy, HandedSockets), String> {
    let handed = handed_sockets(program, mills, own)?;
    Ok((handed.served_by(mills)?, handed))
}

/// The sockets named [`PROGRAM_SOCKET`], for the user `program`, those of the
/// queue, each of `mills` by its name and for its user, and [`ANNEX_SOCKET`],
/// each when systemd handed this process one. A descriptor of another name is closed,
/// and these are marked, so no program the workshop starts inherits any. Err: what was
/// handed over cannot be served, or not to its user alone, and the start
/// must stop.
///
/// `own` is the user the workshop becomes, or none where it stays who it is.
/// It, `program` and those of `mills` are to be users apart: of two with one uid, each
/// could ask as the other.
fn handed_sockets(
    program: &str,
    mills: &[(&str, &str)],
    own: Option<&str>,
) -> Result<HandedSockets, String> {
    let names = names(std::process::id(), |k| std::env::var(k).ok())?;
    if names.is_empty() {
        return Ok(HandedSockets::default());
    }
    let mut fds = ListenFd::from_env();
    if fds.len() != names.len() {
        return Err("the descriptors handed over cannot be read".to_owned());
    }
    let (mut ui, mut annex) = (None, None);
    let mut of_mills: Vec<Option<UnixListener>> = mills.iter().map(|_| None).collect();
    for (at, name) in names.iter().enumerate() {
        let found = match name.as_str() {
            PROGRAM_SOCKET => &mut ui,
            ANNEX_SOCKET => {
                let listener = fds
                    .take_tcp_listener(at)
                    .map_err(|e| format!("the descriptor {name:?}: {e}"))?;
                if annex.is_some() {
                    return Err(format!("two descriptors are called {name:?}"));
                }
                annex = listener.map(|listener| AnnexSocket { listener });
                continue;
            }
            name => {
                if let Some(n) = mills.iter().position(|(mill, _)| *mill == name) {
                    let listener = fds
                        .take_unix_listener(at)
                        .map_err(|e| format!("the descriptor {name:?}: {e}"))?;
                    if of_mills[n].is_some() {
                        return Err(format!("two descriptors are called {name:?}"));
                    }
                    of_mills[n] = listener;
                    continue;
                }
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
    let mut handed_mills = Vec::new();
    for ((name, user), listener) in mills.iter().zip(of_mills) {
        if let Some(listener) = listener {
            handed_mills.push(MillSocket {
                name: (*name).to_owned(),
                listener,
                uid: uid(name, user)?,
            });
        }
    }
    let handed = HandedSockets {
        program,
        mills: handed_mills,
        annex,
    };
    apart(&handed, own)?;
    Ok(handed)
}

/// Refuses two users of one uid among those of all the sockets `handed` and the
/// workshop's `own`.
fn apart(handed: &HandedSockets, own: Option<&str>) -> Result<(), String> {
    let program = handed.program.iter().map(|s| (PROGRAM_SOCKET, s.uid));
    let mills = handed.mills.iter().map(|s| (s.name.as_str(), s.uid));
    let all: Vec<(&str, u32)> = program.chain(mills).collect();
    for (n, (socket, uid)) in all.iter().enumerate() {
        if let Some((other, _)) = all[..n].iter().find(|(_, is)| is == uid) {
            return Err(format!(
                "the sockets {other:?} and {socket:?} are for one uid, {uid}"
            ));
        }
    }
    let own = match own.map(|name| (name, user_named(name))) {
        None => getuid(),
        Some((_, Ok(Some(user)))) => user.uid,
        Some((name, Ok(None))) => return Err(format!("no user {name:?}")),
        Some((name, Err(e))) => return Err(format!("the user {name:?}: {e}")),
    };
    for (socket, uid) in all {
        if uid == own.as_raw() {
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

    /// The name of a queue's socket here.
    const MILL_SOCKET: &str = "mill";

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
        again_with(me, listener, other, None, third, named, users)
    }

    /// [`again`] with `tcp` on descriptor 5, where there is one.
    fn again_with(
        me: &str,
        listener: UnixListener,
        other: Option<UnixListener>,
        tcp: Option<TcpListener>,
        third: &str,
        named: &str,
        users: &str,
    ) -> (bool, String) {
        let dir = testing::TestDir::new("inside-again");
        let says = dir.path().join("says");
        let mut child = std::process::Command::new("timeout");
        // The shell has the port as its 1, and all that is said goes to a file.
        let (count, fifth) = match tcp {
            Some(tcp) => {
                child.stdout(std::os::fd::OwnedFd::from(tcp));
                ("3", "5<&1")
            }
            None => ("2", ""),
        };
        if let Some(other) = other {
            child.stderr(std::os::fd::OwnedFd::from(other));
        }
        let out = child
            .args(["-k", "1", "20", "sh", "-c"])
            .arg(format!(
                "exec {fifth} 4<&0 3<{third} >\"$2\" 2>&1 </dev/null; LISTEN_PID=$$; export LISTEN_PID; \
                 exec \"$0\" --exact \"$1\" --nocapture"
            ))
            .arg(std::env::current_exe().unwrap())
            .arg(format!("inside::handed::tests::{me}"))
            .arg(&says)
            .env("LISTEN_FDS", count)
            .env("LISTEN_FDNAMES", named)
            .env(CHILD, users)
            .stdin(std::os::fd::OwnedFd::from(listener))
            .output()
            .unwrap();
        let said = std::fs::read(&says).unwrap_or_default();
        let said = String::from_utf8_lossy(&said);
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
            let mill = [(MILL_SOCKET, "no-such-user-here")];
            let handed = handed_sockets(&own.name, &mill, WORKSHOP).unwrap();
            assert!(handed.mills.is_empty());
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
            let got = handed_sockets(&own.name, &[(MILL_SOCKET, OTHER)], WORKSHOP).unwrap();
            let [mill] = &got.mills[..] else {
                panic!("one")
            };
            let ui = got.program.unwrap();
            assert_eq!(mill.name, MILL_SOCKET);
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

    /// A second socket of the queue's.
    const SECOND: &str = "mill-second";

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
        // A second one of the queue's for the user beside, where one is named.
        let mut mills = vec![(MILL_SOCKET, users[1])];
        mills.extend(users.get(3).map(|user| (SECOND, *user)));
        match handed_sockets(users[0], &mills, own) {
            Ok(got) => println!(
                "taken for uids {:?} {:?}",
                got.program.map(|s| s.uid),
                got.mills.iter().map(|s| s.uid).collect::<Vec<_>>()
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
        let queues = format!("{MILL_SOCKET}:{SECOND}");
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
            // Two of the queue's, though the program's is not among them.
            (
                "&2",
                &queues,
                format!("{OTHER}:{own}:root:{own}"),
                format!("the sockets {MILL_SOCKET:?} and {SECOND:?} are for one uid"),
            ),
            (
                "&2",
                &queues,
                format!("{own}:{OTHER}:{own}:{own}"),
                own_of(SECOND),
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

    /// Every two of the users are apart, however many sockets the queue has, and
    /// each is apart from the workshop's own.
    #[test]
    fn every_user_is_compared_with_every_other() {
        let dir = testing::TestDir::new("inside-apart");
        let own = getuid().as_raw();
        // The queue's are those of three factories, by the names they have.
        let mills = ["acme-web", "acme-api", "acme-app"].map(mill_socket);
        let [first, second, third] = mills.each_ref().map(String::as_str);
        let names = [PROGRAM_SOCKET, first, second, third];
        let handed = |uids: [u32; 4], round: usize| {
            let bind = |n: usize| {
                let at = dir.path().join(format!("{round}-{n}.sock"));
                UnixListener::bind(at).unwrap()
            };
            HandedSockets {
                program: Some(ProgramSocket {
                    listener: bind(0),
                    uid: uids[0],
                }),
                mills: (1..4)
                    .map(|n| MillSocket {
                        name: names[n].to_owned(),
                        listener: bind(n),
                        uid: uids[n],
                    })
                    .collect(),
                annex: None,
            }
        };
        let uids = [1, 2, 3, 4].map(|n| own + n);
        apart(&handed(uids, 0), None).unwrap();
        let mut round = 0;
        for (n, name) in names.iter().enumerate() {
            let mut of = uids;
            of[n] = own;
            round += 1;
            let said = apart(&handed(of, round), None).unwrap_err();
            assert!(said.contains(&format!("{name:?}")), "{said}");
            assert!(said.contains("the workshop's own"), "{said}");
            for (m, other) in names.iter().enumerate().take(n) {
                let mut of = uids;
                of[n] = of[m];
                round += 1;
                let said = apart(&handed(of, round), None).unwrap_err();
                let both = format!("the sockets {other:?} and {name:?} are for one uid");
                assert!(said.contains(&both), "{said}");
            }
        }
    }

    /// The sockets alone say who has the people's address, as they come from
    /// systemd: none, the queue's alone, all in any order, and some, which is
    /// refused and says which are missing.
    #[test]
    fn the_sockets_say_who_has_the_people_s_address() {
        if let Ok(own) = std::env::var(CHILD) {
            let users: Vec<&str> = own.split(':').collect();
            let mut mills = vec![(MILL_SOCKET, OTHER)];
            mills.extend(users.get(1).map(|user| (SECOND, *user)));
            match sockets_to_serve(users[0], &mills, WORKSHOP) {
                Ok((by, got)) => println!(
                    "served by {by:?} {} {} {}",
                    got.program.is_some(),
                    got.mills.len(),
                    got.annex.is_some()
                ),
                Err(why) => println!("refused: {why}"),
            }
            return;
        }
        let own = User::from_uid(getuid()).unwrap().unwrap().name;
        let (ui, mill, annex) = (PROGRAM_SOCKET, MILL_SOCKET, ANNEX_SOCKET);
        for (named, says) in [
            (["one", "two", "three"], NOT_HANDED),
            ([ui, mill, annex], "served by Program true 1 true"),
            ([mill, ui, annex], "served by Program true 1 true"),
            (
                ["one", mill, annex],
                "\"annex\" and \"mill\" was handed over without \"ui\"",
            ),
            (
                [ui, "two", annex],
                "\"ui\" and \"annex\" was handed over without \"mill\"",
            ),
            (
                [ui, mill, "three"],
                "\"ui\" and \"mill\" was handed over without \"annex\"",
            ),
            (
                [ui, "two", "three"],
                "\"ui\" was handed over without \"annex\" and \"mill\"",
            ),
            (["one", mill, "three"], NOT_HANDED),
            (
                ["one", "two", annex],
                "\"annex\" was handed over without \"ui\" and \"mill\"",
            ),
            // A socket of the other kind under a name is not taken for it.
            ([ui, annex, mill], "refused: the descriptor \"annex\": "),
        ] {
            let dir = testing::TestDir::new("inside-served-by");
            let bind = |name| UnixListener::bind(dir.path().join(name)).unwrap();
            let me = "the_sockets_say_who_has_the_people_s_address";
            let (first, second) = (bind("first.sock"), bind("second.sock"));
            let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
            let named = named.join(":");
            let (passed, said) = again_with(me, second, Some(first), Some(tcp), "&2", &named, &own);
            assert!(passed, "{said}");
            assert!(said.contains(says), "{named}: {said}");
        }
        // Where the workshop has two of the queue's, one alone stops the start
        // by the name of the other, with the program's and without.
        let nobody = "no-such-user-here";
        for (named, says) in [
            (["one", mill, "three"], "\"mill\" was handed over without"),
            ([ui, mill, annex], "\"mill\" was handed over without"),
        ] {
            let dir = testing::TestDir::new("inside-served-by-two");
            let bind = |name| UnixListener::bind(dir.path().join(name)).unwrap();
            let me = "the_sockets_say_who_has_the_people_s_address";
            let (first, second) = (bind("first.sock"), bind("second.sock"));
            let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
            let (named, users) = (named.join(":"), format!("{own}:{nobody}"));
            let (passed, said) =
                again_with(me, second, Some(first), Some(tcp), "&2", &named, &users);
            assert!(passed, "{said}");
            assert!(said.contains(says), "{named}: {said}");
            assert!(said.contains(&format!("without {SECOND:?}")), "{said}");
        }
    }

    /// The port is the very socket that was handed over, and is kept from
    /// children; a second of its name is refused.
    #[test]
    fn the_annexes_port_is_taken_by_its_name_and_kept_from_children() {
        if let Ok(at) = std::env::var(CHILD) {
            match handed_sockets(OTHER, &[(MILL_SOCKET, "no-such-user-here")], WORKSHOP) {
                Ok(got) => {
                    let port = got.annex.expect("the port").listener;
                    assert_eq!(port.local_addr().unwrap().to_string(), at);
                    assert_eq!(marked(5), Some(true));
                    println!("taken");
                }
                Err(why) => println!("refused: {why}"),
            }
            return;
        }
        let me = "the_annexes_port_is_taken_by_its_name_and_kept_from_children";
        let dir = testing::TestDir::new("inside-port");
        let unix = || UnixListener::bind(dir.path().join("other.sock")).unwrap();
        let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = tcp.local_addr().unwrap().to_string();
        let named = format!("one:two:{ANNEX_SOCKET}");
        let (passed, said) = again_with(me, unix(), None, Some(tcp), "/dev/null", &named, &at);
        assert!(passed && said.contains("taken"), "{said}");

        std::fs::remove_file(dir.path().join("other.sock")).unwrap();
        let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
        let named = format!("{ANNEX_SOCKET}:other:{ANNEX_SOCKET}");
        let got = again_with(me, unix(), None, Some(tcp), "&1", &named, &at);
        is_refused(got, "two descriptors are called \"annex\"");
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
