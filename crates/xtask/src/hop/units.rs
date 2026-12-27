//! What stands round this tree's workshop on a host, for the hops from 2.1 and
//! 2.2: systemd, which makes the sockets of `deploy/workshop/*.socket` and hands
//! them over, and the Interface's program, which has the people's address.
//!
//! All of it runs as the one user that runs the hop, without root, and what the
//! two programs ask of a host is answered so:
//! - Each runs in a sandbox of `bwrap`, which gives it a user namespace, the
//!   hop's `/etc/passwd`, and a `/run` with the hop's `industry` in it and nothing
//!   beside. So neither meets what runs on the computer, and the program finds its
//!   socket, which it knows by the path `/run/industry/ui.sock` alone.
//! - The workshop answers on each socket one user alone, by the uid the kernel
//!   gives, and starts only where these are users apart from each other and from
//!   its own. A run has one uid, and in the sandbox that is `interface`'s, so the
//!   program's calls are looked at as on a host and let in. When the workshop asks
//!   who it is itself, it is told root ([`testing::calls_answered`]), so that it
//!   is another user than the program; it has no right of root's by that. The
//!   queue's users are in that file alone, and nobody here asks as one of them.
//! - The annexes' port answers the bridge's address, `[gateway] listen`. In the hop
//!   from 2.2 that is an address of this computer ([`address`]) for this tree's
//!   workshop, whose sandbox has the settings' file with it, and for nobody else.
//!   The browser asks there from the same address in the place of Caddy: what a
//!   real one takes off, adds or refuses is not in a hop. In the hop from 2.1 it
//!   stays the one that no machine has ([`super::host::NOWHERE`]), as that host has
//!   an annex, which the workshop asks at port 80 of this address; nobody asks at
//!   its annexes' port.
//!
//! Not in it either: the units' fences, their limits, and `workshop create`.
//!
//! Where there is no such sandbox or no such address the hop is not run, and says
//! so ([`sandbox`], [`sandbox_and_address`]).

use std::ffi::OsString;
use std::fmt::Write as _;
use std::net::{Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::process::{Child, Command};

use super::host::{Host, NOWHERE, Programs, WITHIN, signal, until_said};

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
    _sockets: Child,
    run: PathBuf,
    /// The words that start a program in its sandbox.
    sandbox: Vec<OsString>,
    /// The settings' file as the workshop's sandbox has it, where it is another
    /// there: the file, its copy, and what was written into that.
    settings: Option<(PathBuf, PathBuf, String)>,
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
        let settings = match host.address {
            Some(ip) => {
                let file = host.settings().join(settings::INDUSTRY_FILE);
                let text = super::read(&file)?.replace(NOWHERE, &ip.to_string());
                let copy = run.join(settings::INDUSTRY_FILE);
                std::fs::write(&copy, &text).map_err(said)?;
                Some((file, copy, text))
            }
            None => None,
        };

        let mut c = script(host, "sockets", &run);
        c.arg(host.port.at().to_string())
            .arg(host.door.at().to_string())
            .args(&mills)
            // It ends when this process does, whose end of the pipe is then closed.
            .stdin(Stdio::piped())
            .stdout(Stdio::null());
        let mut sockets = spawn(c, "the sockets")?;
        until_said(&mut sockets, "ready")
            .await
            .map_err(|said| format!("the sockets of a host cannot be made here:\n{said}"))?;
        Ok(Units {
            _sockets: sockets,
            sandbox: in_sandbox(&bwrap()?, &run),
            run,
            settings,
            program: None,
        })
    }

    /// The workshop of `p` as systemd starts it with its sockets, its arguments
    /// still to come.
    pub(super) fn workshop(&self, host: &Host, p: &Programs) -> std::process::Command {
        let mut c = host.command(Path::new(&self.sandbox[0]));
        c.args(&self.sandbox[1..]);
        if let Some((file, copy, _)) = &self.settings {
            c.arg("--bind").args([copy, file]);
        }
        started(&mut c, "workshop", &self.run)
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
        let mut c = host.command(Path::new(&self.sandbox[0]));
        c.args(&self.sandbox[1..]);
        started(&mut c, "interface", &self.run)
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
        signal("TERM", self.pid("interface")?)?;
        match tokio::time::timeout(WITHIN, program.wait()).await {
            Ok(Ok(s)) if s.success() => Ok(()),
            Ok(Ok(s)) => Err(format!("the Interface's program ended with {s}")),
            Ok(Err(e)) => Err(format!("the Interface's program: {e}")),
            Err(_) => Err("the Interface's program does not stop".to_owned()),
        }
    }

    /// The process that `unit` is itself, in its sandbox: `bwrap` stays beside
    /// it, passes no signal on, and ends with it and as it did.
    fn pid(&self, unit: &str) -> Result<u32, String> {
        let pid = super::read(&self.run.join(format!("{unit}.pid")))?;
        pid.parse()
            .map_err(|_| format!("{unit}: no process {pid:?}"))
    }

    /// The workshop's own process.
    pub(super) fn workshop_pid(&self) -> Result<u32, String> {
        self.pid("workshop")
    }

    /// Kills the workshop, whose sandbox is `child`, with SIGKILL, and sees that it
    /// is gone.
    pub(super) async fn kill_workshop(&self, child: &mut Child) -> Result<(), String> {
        let pid = self.workshop_pid()?;
        signal("KILL", pid)?;
        match tokio::time::timeout(WITHIN, child.wait()).await {
            Ok(Ok(_)) if !Path::new("/proc").join(pid.to_string()).exists() => Ok(()),
            Ok(Err(e)) => Err(format!("the workshop of this tree: {e}")),
            _ => Err("the workshop of this tree goes on after SIGKILL".to_owned()),
        }
    }

    /// Err when the workshop wrote into the settings' file that its sandbox has.
    pub(super) fn settings_are_as_given(&self) -> Result<(), String> {
        match &self.settings {
            Some((file, copy, text)) if super::read(copy)? != *text => {
                Err(format!("the workshop wrote into {}", file.display()))
            }
            _ => Ok(()),
        }
    }
}

/// `bwrap` on the PATH of this run, whatever the made-up host's is.
fn bwrap() -> Result<PathBuf, String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join("bwrap"))
        .find(|at| at.is_file())
        .ok_or_else(|| "bwrap is not on the PATH".to_owned())
}

/// The words that start a program in a sandbox with what is in `run`. `bwrap` ends
/// when whoever started it does.
fn in_sandbox(bwrap: &Path, run: &Path) -> Vec<OsString> {
    let uid = PROGRAM_UID.to_string();
    let mut words: Vec<OsString> = vec![bwrap.into()];
    let first = [
        "--die-with-parent",
        "--unshare-user",
        "--uid",
        &uid,
        "--gid",
        &uid,
    ];
    words.extend(first.map(OsString::from));
    words.extend(["--dev-bind", "/", "/", "--tmpfs", "/run", "--bind"].map(OsString::from));
    words.extend([run.join("industry").into(), "/run/industry".into()]);
    words.extend([
        "--ro-bind".into(),
        run.join("passwd").into(),
        "/etc/passwd".into(),
    ]);
    words
}

/// Why the sandbox of the two programs cannot be had here, if it cannot, tried in
/// the new folder `run`.
pub(super) fn sandbox(run: &Path) -> Result<Option<String>, String> {
    let bwrap = match bwrap() {
        Ok(bwrap) => bwrap,
        Err(why) => return Ok(Some(why)),
    };
    let said = |e: std::io::Error| format!("{}: {e}", run.display());
    std::fs::create_dir(run.join("industry")).map_err(said)?;
    let user = workshop::PROGRAM_USER;
    let users = format!("{user}:x:{PROGRAM_UID}:{PROGRAM_UID}::/nonexistent:/bin/sh\n");
    std::fs::write(run.join("passwd"), users).map_err(said)?;
    let tries = format!("test \"$(id -un)\" = {user} && test -d /run/industry");
    let out = std::process::Command::new("timeout")
        .args(["-k", "5", "30"])
        .args(in_sandbox(&bwrap, run))
        .args(["setpriv", "--no-new-privs", "sh", "-c", &tries])
        .output()
        .map_err(|e| format!("timeout: {e}"))?;
    if out.status.success() {
        return Ok(None);
    }
    let why = String::from_utf8_lossy(&out.stderr);
    let why: Vec<&str> = why.split_whitespace().collect();
    Ok(Some(format!(
        "bwrap gives no sandbox here ({}): {}",
        out.status,
        why.join(" ")
    )))
}

/// [`sandbox`], and [`address`] too.
pub(super) fn sandbox_and_address(run: &Path) -> Result<Option<String>, String> {
    let lacks = sandbox(run)?;
    let none = "this machine has no address but loopback for the annexes' port";
    Ok(lacks.or_else(|| address().is_none().then(|| none.to_owned())))
}

/// An address of this machine that is not loopback: the one from which it would
/// ask 192.0.2.1, which is set aside for examples. Nothing is sent.
pub(super) fn address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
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

/// `c`, a sandbox, with the start of `unit` in it, whose own words come next. It is
/// killed when its `bwrap` ends: `--die-with-parent` is over once `bwrap` has
/// started it.
fn started<'a>(
    c: &'a mut std::process::Command,
    unit: &str,
    run: &Path,
) -> &'a mut std::process::Command {
    c.args(["setpriv", "--pdeathsig", "KILL"])
        .args(["python3", "-I", "-c", UNITS, "start"])
        .arg(run)
        .arg(unit)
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
/// `start` starts, by `units.sock` in that folder. It ends when its input does.
///
/// `start` becomes its last arguments, with the sockets of a unit handed over as
/// systemd does it: from descriptor 3 on, named in `LISTEN_FDNAMES`, and said to
/// be for this process, which stays the same one and has its number in a file.
const UNITS: &str = r#"
import fcntl, os, socket, sys, threading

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

def hand_over(units, of):
    while True:
        unit, _ = units.accept()
        with unit:
            names = of[unit.recv(64).decode()]
            socket.send_fds(unit, [":".join(names).encode()], [s.fileno() for s in names.values()])

def sockets(run, people, annex, *mills):
    # By a short name: a socket's path has room for some hundred bytes.
    os.chdir(run)
    own = {"ui": unix("industry/ui.sock")} | {m: unix(f"industry/{m}.sock") for m in mills}
    own["annex"] = tcp(annex)
    of = {"workshop": own, "interface": {"people": tcp(people)}}
    threading.Thread(target=hand_over, args=(unix("units.sock"), of), daemon=True).start()
    print("ready", file=sys.stderr, flush=True)
    sys.stdin.read()

def start(run, unit, *program):
    # Its folder is the program's own, so it is come back to.
    here = os.getcwd()
    os.chdir(run)
    with socket.socket(socket.AF_UNIX) as units:
        units.connect("units.sock")
        units.send(unit.encode())
        names, fds, _, _ = socket.recv_fds(units, 4096, 64)
    with open(f"{unit}.pid", "w") as f:
        f.write(str(os.getpid()))
    os.chdir(here)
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
