//! What stands round this tree's workshop on a host, for the hops from 2.1 and
//! 2.2: systemd, which makes the sockets of `deploy/workshop/*.socket` and hands
//! them over, the Interface's program, which has the people's address, and
//! Caddy, which asks for the annexes and the senders on a port of their own.
//!
//! All of it runs as the one user that runs the hop, without root, and what the
//! two programs ask of a host is answered so:
//! - The workshop answers on each socket one user alone, by the uid the kernel
//!   gives, and starts only where these are users apart from each other and from
//!   its own. A run has one uid. In a user namespace of the workshop's own, with
//!   an `/etc/passwd` of the hop's, that uid is `interface`'s, so the program's
//!   calls are looked at as on a host and let in. When the workshop asks who it is
//!   itself, it is told root ([`testing::calls_answered`]), so that it is another
//!   user than the program; it has no right of root's by that. The queue's users
//!   are in that file alone, and nobody here asks as one of them.
//! - The program knows its socket by the path `/run/industry/ui.sock` alone. In
//!   a mount namespace of its own the hop's folder is there. Both programs have
//!   an empty `/run` beside, so neither meets what runs on the computer.
//! - The annexes' port answers the bridge's address, which no made-up host has,
//!   and over loopback a port below 1024, which is root's. So it listens in a
//!   network of its own, where the stand-in for Caddy asks it from such a port.
//!   That stand-in passes bytes on and is no Caddy: what a real one takes off,
//!   adds or refuses is not in a hop.
//!
//! Not in it either: the units' fences, their limits, and `workshop create`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::process::{Child, Command};

use super::host::{Host, Programs, WITHIN, terminate, until_said};

/// The uid of [`workshop::PROGRAM_USER`] in the hop's `/etc/passwd`, which is
/// the run's own there. The queue's users have those after it.
const PROGRAM_UID: u32 = 990;

/// What the workshop says once it answers the program, and what the program says
/// once it has the people's address.
const ANSWERS: &str = "industry-workshop: answering the Interface's program, which has ";
const HAS_PEOPLE: &str = "industry-interface: industry ";

/// The sockets of a host, held as systemd holds them: while this lives they are
/// there, whether the workshop runs or not, and one that starts again gets the
/// same ones.
pub(super) struct Units {
    /// Holds the sockets, and stands in for Caddy at the annexes' port.
    _sockets: Child,
    run: PathBuf,
    program: Option<Child>,
}

impl Units {
    /// The sockets of `host`, made anew: the program's, one for each factory's
    /// queue, the annexes' port and the people's address.
    pub(super) async fn new(host: &Host) -> Result<Units, String> {
        let run = host.dir.join("run");
        let said = |e: std::io::Error| format!("{}: {e}", run.display());
        if run.exists() {
            std::fs::remove_dir_all(&run).map_err(said)?;
        }
        // The program sees `industry` alone, as a host's /run/industry.
        std::fs::create_dir_all(run.join("industry")).map_err(said)?;
        let mills: Vec<String> = host
            .factories
            .iter()
            .map(|f| workshop::mill_socket(f))
            .collect();
        let mut users = "root:x:0:0:root:/root:/bin/sh\n".to_owned();
        let named = [workshop::PROGRAM_USER].into_iter();
        for (user, uid) in named
            .chain(mills.iter().map(String::as_str))
            .zip(PROGRAM_UID..)
        {
            let _ = writeln!(
                users,
                "{user}:x:{uid}:{uid}::/nonexistent:/usr/sbin/nologin"
            );
        }
        std::fs::write(run.join("passwd"), users).map_err(said)?;

        let mut c = script(host, "sockets", &run);
        c.arg(host.port.at().to_string())
            .arg(host.door.at().to_string())
            .arg(settings::bridge::ANNEXES_PORT.to_string())
            .args(&mills)
            // It ends when this process does, whose end of the pipe is then closed.
            .stdin(Stdio::piped())
            .stdout(Stdio::null());
        let mut sockets = spawn(c, "the sockets")?;
        until_said(&mut sockets, "ready").await.map_err(|said| {
            format!(
                "the sockets of a host cannot be made here, which takes python3 and user, mount \
                 and network namespaces without root:\n{said}"
            )
        })?;
        Ok(Units {
            _sockets: sockets,
            run,
            program: None,
        })
    }

    /// The workshop of `p` as systemd starts it with its sockets, its arguments
    /// still to come.
    pub(super) fn workshop(&self, host: &Host, p: &Programs) -> std::process::Command {
        let mut c = script(host, "start", &self.run);
        c.args(["workshop", &PROGRAM_UID.to_string()])
            .args(testing::calls_answered(&[("getuid", 0), ("geteuid", 0)]))
            .arg(&p.workshop)
            .env(port_site::sites::MILLS_ENV, host.factories.join(" "));
        c
    }

    /// Starts the program of `p`, which has the people's address from then on. One
    /// that runs goes on, as it does on a host whose workshop alone ended.
    pub(super) fn start_program(&mut self, host: &Host, p: &Programs) -> Result<(), String> {
        if self.program.is_some() {
            return Ok(());
        }
        let program = p
            .interface
            .as_ref()
            .ok_or("a release has no such program")?;
        let mut c = script(host, "start", &self.run);
        c.args(["interface", &PROGRAM_UID.to_string()])
            .arg(program)
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        self.program = Some(spawn(c, "the Interface's program")?);
        Ok(())
    }

    /// Waits until the program, where it was started just now, has the people's address.
    pub(super) async fn program_is_up(&mut self) -> Result<(), String> {
        let program = self.program.as_mut().ok_or("no program was started")?;
        if let Some(ended) = program.try_wait().map_err(|e| e.to_string())? {
            return Err(format!("the Interface's program ended by itself: {ended}"));
        }
        if program.stderr.is_none() {
            return Ok(()); // It was up before.
        }
        until_said(program, HAS_PEOPLE)
            .await
            .map_err(|said| format!("the Interface's program did not start:\n{said}"))
    }

    /// Stops the program as systemd does, before the workshop it is a part of.
    pub(super) async fn stop_program(&mut self) -> Result<(), String> {
        let mut program = self.program.take().ok_or("no program runs")?;
        let pid = program
            .id()
            .ok_or("the Interface's program ended by itself")?;
        terminate(pid)?;
        match tokio::time::timeout(WITHIN, program.wait()).await {
            Ok(Ok(s)) if s.success() => Ok(()),
            Ok(Ok(s)) => Err(format!("the Interface's program ended with {s}")),
            Ok(Err(e)) => Err(format!("the Interface's program: {e}")),
            Err(_) => Err("the Interface's program does not stop".to_owned()),
        }
    }
}

/// What the workshop of `p` says once people are answered, by whoever has their
/// address.
pub(super) fn sign(p: &Programs) -> &'static str {
    match p.interface {
        Some(_) => ANSWERS,
        None => "industry-workshop: listening on ",
    }
}

/// The path of a call that Caddy sends to the annexes' port, by the rule of its
/// file (`split_site` of service-containers' names): an annex's door, and the
/// senders' messages and their answers.
pub(super) fn is_for_the_annexes(path: &str) -> bool {
    let path = path.split_once('?').map_or(path, |(path, _)| path);
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    match parts[..] {
        ["annex", name, _, ..] => !name.is_empty(),
        ["api", factory, "messages"] => !factory.is_empty(),
        ["api", factory, "messages", id] => !factory.is_empty() && !id.is_empty(),
        _ => false,
    }
}

/// [`UNITS`] in the part `part`, on the folder `run`, as this host runs a program.
fn script(host: &Host, part: &str, run: &Path) -> std::process::Command {
    let mut c = host.command(Path::new("python3"));
    c.args(["-I", "-c", UNITS, part]).arg(run);
    c
}

fn spawn(mut c: std::process::Command, what: &str) -> Result<Child, String> {
    c.stderr(Stdio::piped());
    Command::from(c)
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("{what}: {e}"))
}

/// Two parts of a host, by the first argument; the second is the folder where
/// their files are.
///
/// `sockets` makes the sockets and holds them, and hands them over to whoever
/// `start` starts, by `units.sock` in that folder. The annexes' port it makes in
/// a network of its own, and it passes on to it what comes at Caddy's address.
/// It ends when its input does.
///
/// `start` becomes its last arguments, with the sockets of a unit handed over as
/// systemd does it: from descriptor 3 on, named in `LISTEN_FDNAMES`, and said to
/// be for this process, which stays the same one.
const UNITS: &str = r#"
import ctypes, fcntl, os, socket, struct, sys, threading
NEWNS, NEWUSER, NEWNET = 0x00020000, 0x10000000, 0x40000000
BIND, REC, PRIVATE = 0x1000, 0x4000, 0x40000
libc = ctypes.CDLL(None, use_errno=True)

def done(answer, what):
    if answer:
        sys.exit(f"{what}: {os.strerror(ctypes.get_errno())}")

def write(path, text):
    with open(path, "w") as f:
        f.write(text)

def apart(kinds, uid):
    "Into namespaces of its own, where this user is `uid`."
    was = os.getuid(), os.getgid()
    done(libc.unshare(NEWUSER | kinds), "no namespaces")
    write("/proc/self/setgroups", "deny")
    write("/proc/self/uid_map", f"{uid} {was[0]} 1")
    write("/proc/self/gid_map", f"{uid} {was[1]} 1")

def mount(what, at, kind, flags):
    kind = kind and kind.encode()
    done(libc.mount(what.encode(), at.encode(), kind, ctypes.c_ulong(flags), None), f"no mount at {at}")

def tcp(at):
    host, port = at.rsplit(":", 1)
    s = socket.socket()
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind((host, int(port)))
    s.listen(4096)
    return s

def unix(at):
    s = socket.socket(socket.AF_UNIX)
    s.bind(at)
    s.listen(4096)
    return s

def passes(come, go):
    try:
        while data := come.recv(65536):
            go.sendall(data)
        go.shutdown(socket.SHUT_WR)
    except OSError:
        for s in (come, go):
            try:
                s.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

def asked(caller, port):
    with caller, socket.create_connection(("127.0.0.1", port)) as annexes:
        back = threading.Thread(target=passes, args=(annexes, caller))
        back.start()
        passes(caller, annexes)
        back.join()

def proxy(door, port):
    while True:
        caller, _ = door.accept()
        threading.Thread(target=asked, args=(caller, port), daemon=True).start()

def hand_over(units, of):
    while True:
        unit, _ = units.accept()
        with unit:
            names = of[unit.recv(64).decode()]
            socket.send_fds(unit, [":".join(names).encode()], [s.fileno() for s in names.values()])

def sockets(run, people, door, port, *mills):
    # By a short name: a socket's path has room for some hundred bytes.
    os.chdir(run)
    people, door, port = tcp(people), tcp(door), int(port)
    own = {"ui": unix("industry/ui.sock")} | {m: unix(f"industry/{m}.sock") for m in mills}
    units = unix("units.sock")
    apart(NEWNET, 0)
    with socket.socket() as s:
        up = struct.pack("16sH22x", b"lo", 0x41)
        fcntl.ioctl(s, 0x8914, up)
    # Of this network alone. A call goes out from a port of root's, as this is here.
    write("/proc/sys/net/ipv4/ip_unprivileged_port_start", "512")
    write("/proc/sys/net/ipv4/ip_local_port_range", "512 1023")
    own["annex"] = tcp(f"0.0.0.0:{port}")
    of = {"workshop": own, "interface": {"people": people}}
    threading.Thread(target=hand_over, args=(units, of), daemon=True).start()
    threading.Thread(target=proxy, args=(door, port), daemon=True).start()
    print("ready", file=sys.stderr, flush=True)
    sys.stdin.read()

def start(run, unit, uid, *program):
    # Its folder is the program's own, so it is come back to.
    here = os.getcwd()
    os.chdir(run)
    with socket.socket(socket.AF_UNIX) as units:
        units.connect("units.sock")
        units.send(unit.encode())
        names, fds, _, _ = socket.recv_fds(units, 4096, 64)
    os.chdir(here)
    apart(NEWNS, int(uid))
    mount("none", "/", None, REC | PRIVATE)
    mount(f"{run}/passwd", "/etc/passwd", None, BIND)
    mount("none", "/run", "tmpfs", 0)
    os.mkdir("/run/industry")
    mount(f"{run}/industry", "/run/industry", None, BIND)
    # Out of the way first: one may stand where another goes.
    high = [fcntl.fcntl(fd, fcntl.F_DUPFD_CLOEXEC, 100) for fd in fds]
    for n, fd in enumerate(high):
        os.dup2(fd, 3 + n)
    os.environ |= {"LISTEN_PID": str(os.getpid()), "LISTEN_FDS": str(len(fds)),
                   "LISTEN_FDNAMES": names.decode()}
    os.execvp(program[0], program)

{"sockets": sockets, "start": start}[sys.argv[1]](*sys.argv[2:])
"#;

#[cfg(test)]
mod tests {
    use super::*;

    /// A page's own calls go to the people's address, also those whose path
    /// begins as a sender's.
    #[test]
    fn the_annexes_port_is_asked_for_the_annexes_and_the_senders_alone() {
        for path in [
            "/annex/obeya/serves",
            "/annex/obeya/",
            "/api/acme-web/messages",
            "/api/acme-web/messages/7",
            "/api/acme-web/messages?a=b",
        ] {
            assert!(is_for_the_annexes(path), "{path}");
        }
        for path in [
            "/",
            "/annex",
            "/annex/obeya",
            "/api/acme-web/lines?after=0",
            "/api/acme-web/messages/",
            "/api/acme-web/messages/7/x",
            "/api//messages",
            "/host/bridge.json",
            "/x?/annex/obeya/serves",
        ] {
            assert!(!is_for_the_annexes(path), "{path}");
        }
    }
}
