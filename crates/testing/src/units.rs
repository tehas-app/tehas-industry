//! What stands round a workshop on a host, for a test that starts the real
//! program: systemd, which makes the sockets of `deploy/workshop/*.socket` and
//! hands them over, and the Interface's program, which has the people's address.
//!
//! All of it runs as the one user that runs the test, without root, and what the
//! two programs ask of a host is answered so:
//! - Each runs in a sandbox of `bwrap`, which gives it a user namespace, an
//!   `/etc/passwd` of its own, and a `/run` with the test's `industry` in it and
//!   nothing beside. So neither meets what runs on the computer, and the program
//!   finds its socket, which it knows by the path `/run/industry/ui.sock` alone.
//! - The workshop answers on each socket one user alone, by the uid the kernel
//!   gives, and starts only where these are users apart from each other and from
//!   its own. A run has one uid, and in the sandbox that is the program's, so the
//!   program's calls are looked at as on a host and let in. When the workshop asks
//!   who it is itself, it is told root ([`AS_ROOT`]), so that it is another user
//!   than the program; it has no right of root's by that. The queue's users are in
//!   that file alone, and nobody here asks as one of them.
//!
//! Not in it: the units' fences, their limits, and `workshop create`.
//!
//! This crate names no crate of the workspace, so whoever starts a host says the
//! users, the programs and their arguments.

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;

/// The uid of the Interface's program in the sandbox, which is the run's own
/// there. The queue's users have those after it.
const PROGRAM_UID: u32 = 990;

/// How long one thing may take to come about.
pub const WITHIN: Duration = Duration::from_secs(30);

/// What the workshop says once it answers the program, and what the program says
/// once it has the people's address.
pub const ANSWERS: &str = "industry-workshop: answering the Interface's program, which has ";
const HAS_PEOPLE: &str = "industry-interface: industry ";

/// The answers of [`crate::calls_answered`] by which the workshop takes itself
/// for root.
pub const AS_ROOT: [(&str, i32); 2] = [("getuid", 0), ("geteuid", 0)];

/// What a host's sockets are made of.
pub struct Sockets<'a> {
    /// The user of the Interface's program.
    pub program: &'a str,
    /// The queue's sockets, each by its name, which is its user's too.
    pub mills: &'a [String],
    /// Users that the host has beside those.
    pub others: &'a [&'a str],
    /// The people's address, which the program is handed.
    pub people: SocketAddr,
    /// The port for the annexes and the senders.
    pub annexes: SocketAddr,
}

/// The sockets of a host, held as systemd holds them: while this lives they are
/// there, whether the workshop runs or not, and one that starts again gets the
/// same ones.
pub struct Units {
    /// It is dropped before the sockets are, and has ended by then.
    program: Option<Child>,
    /// All the program says, read to its end, once it has the people's address.
    program_says: Option<JoinHandle<String>>,
    _sockets: Child,
    run: PathBuf,
    /// The words that start a program in its sandbox.
    sandbox: Vec<OsString>,
}

impl Units {
    /// The sockets `of` a host, made anew in the folder `run`, which is made anew
    /// too. `command` gives a program as the host runs it.
    pub async fn new(
        run: PathBuf,
        of: &Sockets<'_>,
        command: impl Fn(&Path) -> std::process::Command,
    ) -> Result<Units, String> {
        let said = |e: std::io::Error| format!("{}: {e}", run.display());
        if run.exists() {
            std::fs::remove_dir_all(&run).map_err(said)?;
        }
        // The program sees `industry` alone, as a host's /run/industry.
        std::fs::create_dir_all(run.join("industry")).map_err(said)?;
        let mills = of.mills.iter().map(String::as_str);
        users(&run, of.program, mills.chain(of.others.iter().copied())).map_err(said)?;

        let mut c = command(Path::new("python3"));
        c.args(["-I", "-c", UNITS, "sockets"])
            .arg(&run)
            .arg(of.people.to_string())
            .arg(of.annexes.to_string())
            .args(of.mills)
            // It ends when this process does, whose end of the pipe is then closed.
            .stdin(Stdio::piped())
            .stdout(Stdio::null());
        let mut sockets = spawn(c, "the sockets")?;
        until_said(&mut sockets, "ready")
            .await
            .map_err(|said| format!("the sockets of a host cannot be made here:\n{said}"))?;
        Ok(Units {
            program: None,
            program_says: None,
            _sockets: sockets,
            sandbox: in_sandbox(&bwrap()?, &run),
            run,
        })
    }

    /// A program in the sandbox, started as systemd starts `unit` with its
    /// sockets: its own words are still to come. `command` gives a program as the
    /// host runs it, and each file of `binds` stands in the sandbox at the place
    /// after it.
    fn started(
        &self,
        unit: &str,
        binds: &[(&Path, &Path)],
        command: impl Fn(&Path) -> std::process::Command,
    ) -> std::process::Command {
        let mut c = command(Path::new(&self.sandbox[0]));
        c.args(&self.sandbox[1..]);
        for (file, at) in binds {
            c.arg("--bind").args([file, at]);
        }
        // It is killed when its `bwrap` ends: `--die-with-parent` is over once
        // `bwrap` has started it.
        c.args(["setpriv", "--pdeathsig", "KILL"])
            .args(["python3", "-I", "-c", UNITS, "start"])
            .arg(&self.run)
            .arg(unit);
        c
    }

    /// The workshop as systemd starts it with its sockets, its own words still to
    /// come, and before them [`crate::calls_answered`] with [`AS_ROOT`] where it is
    /// to be another user than the program. `command` and `binds` are as in the
    /// program's.
    pub fn workshop(
        &self,
        binds: &[(&Path, &Path)],
        command: impl Fn(&Path) -> std::process::Command,
    ) -> std::process::Command {
        self.started("workshop", binds, command)
    }

    /// Starts the Interface's program by its `words`, which has the people's
    /// address from then on. One that runs goes on, as it does on a host whose
    /// workshop alone ended.
    pub fn start_program(
        &mut self,
        words: &[impl AsRef<OsStr>],
        command: impl Fn(&Path) -> std::process::Command,
    ) -> Result<(), String> {
        if self.program.is_some() {
            return Ok(());
        }
        let mut c = self.started("interface", &[], command);
        c.args(words).stdin(Stdio::null()).stdout(Stdio::null());
        self.program = Some(spawn(c, "the Interface's program")?);
        Ok(())
    }

    /// Waits until the program, where it was started just now, has the people's address.
    pub async fn program_is_up(&mut self) -> Result<(), String> {
        let program = self.program.as_mut().ok_or("no program was started")?;
        if let Some(ended) = program.try_wait().map_err(|e| e.to_string())? {
            return Err(format!("the Interface's program ended by itself: {ended}"));
        }
        if program.stderr.is_none() {
            return Ok(()); // It was up before.
        }
        let says = says_on(program, HAS_PEOPLE).await;
        let says = says.map_err(|said| format!("the Interface's program did not start:\n{said}"));
        self.program_says = Some(says?);
        Ok(())
    }

    /// Stops the program as systemd does, before the workshop it is a part of. All it
    /// said, where it had the people's address.
    pub async fn stop_program(&mut self) -> Result<String, String> {
        let mut program = self.program.take().ok_or("no program runs")?;
        signal("TERM", self.pid("interface")?)?;
        match tokio::time::timeout(WITHIN, program.wait()).await {
            Ok(Ok(s)) if s.success() => {}
            Ok(Ok(s)) => return Err(format!("the Interface's program ended with {s}")),
            Ok(Err(e)) => return Err(format!("the Interface's program: {e}")),
            Err(_) => return Err("the Interface's program does not stop".to_owned()),
        }
        match self.program_says.take() {
            Some(says) => says.await.map_err(|e| e.to_string()),
            None => Ok(String::new()),
        }
    }

    /// The process that `unit` is itself, in its sandbox: `bwrap` stays beside
    /// it, passes no signal on, and ends with it and as it did.
    fn pid(&self, unit: &str) -> Result<u32, String> {
        let file = self.run.join(format!("{unit}.pid"));
        let pid = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        pid.parse()
            .map_err(|_| format!("{unit}: no process {pid:?}"))
    }

    /// The workshop's own process.
    pub fn workshop_pid(&self) -> Result<u32, String> {
        self.pid("workshop")
    }

    /// The process of the Interface's program.
    pub fn program_pid(&self) -> Result<u32, String> {
        self.pid("interface")
    }

    /// Kills the workshop, whose sandbox is `child`, with SIGKILL, and sees that it
    /// is gone.
    pub async fn kill_workshop(&self, child: &mut Child) -> Result<(), String> {
        let pid = self.workshop_pid()?;
        signal("KILL", pid)?;
        match tokio::time::timeout(WITHIN, child.wait()).await {
            Ok(Ok(_)) if !Path::new("/proc").join(pid.to_string()).exists() => Ok(()),
            Ok(Err(e)) => Err(format!("the workshop of this tree: {e}")),
            _ => Err("the workshop of this tree goes on after SIGKILL".to_owned()),
        }
    }

    /// Kills the sandbox `child` of `unit`, and waits a while until what ran in it
    /// has ended, for a value that is dropped: what goes on may still write into
    /// the folder of a test that is over.
    fn end(&self, unit: &str, child: &mut Child) {
        // None: it has ended, and been waited for.
        if child.id().is_none() || child.start_kill().is_err() {
            return;
        }
        let Ok(pid) = self.pid(unit) else { return };
        let end = Instant::now() + Duration::from_secs(5);
        while runs(pid) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Ends the workshop, whose sandbox is `child`, for a value that is dropped.
    pub fn end_workshop(&self, child: &mut Child) {
        self.end("workshop", child);
    }
}

impl Drop for Units {
    fn drop(&mut self) {
        if let Some(mut program) = self.program.take() {
            self.end("interface", &mut program);
        }
    }
}

/// Whether the process `pid` is there and has not ended.
fn runs(pid: u32) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    let state = stat
        .rsplit(") ")
        .next()
        .and_then(|rest| rest.chars().next());
    state.is_some_and(|state| state != 'Z')
}

/// Writes the users of a sandbox into `run`: root, `program`, and `others`.
fn users<'a>(
    run: &Path,
    program: &'a str,
    others: impl Iterator<Item = &'a str>,
) -> std::io::Result<()> {
    let mut users = "root:x:0:0:root:/root:/bin/sh\n".to_owned();
    for (user, uid) in std::iter::once(program).chain(others).zip(PROGRAM_UID..) {
        let _ = writeln!(
            users,
            "{user}:x:{uid}:{uid}::/nonexistent:/usr/sbin/nologin"
        );
    }
    std::fs::write(run.join("passwd"), users)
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

/// The words that start a program in a sandbox made in the new folder `run`,
/// whose folder `industry` is its `/run/industry`, and whose one user beside root
/// is `user`: for a program that asks at a socket the test holds itself.
pub fn sandboxed(run: &Path, user: &str) -> Result<Vec<OsString>, String> {
    let said = |e: std::io::Error| format!("{}: {e}", run.display());
    std::fs::create_dir(run.join("industry")).map_err(said)?;
    users(run, user, std::iter::empty()).map_err(said)?;
    Ok(in_sandbox(&bwrap()?, run))
}

/// Why the sandbox of the two programs cannot be had here, if it cannot, tried in
/// the new folder `run` with the user `user`.
pub fn lacks_sandbox(run: &Path, user: &str) -> Result<Option<String>, String> {
    if let Err(why) = bwrap() {
        return Ok(Some(why));
    }
    let tries = format!("test \"$(id -un)\" = {user} && test -d /run/industry");
    let out = std::process::Command::new("timeout")
        .args(["-k", "5", "30"])
        .args(sandboxed(run, user)?)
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

/// An address of this machine that is not loopback: the one from which it would
/// ask 192.0.2.1, which is set aside for examples. Nothing is sent. The annexes'
/// port answers the bridge's address, and a caller from this one is that where the
/// settings name it.
pub fn own_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

fn spawn(mut c: std::process::Command, what: &str) -> Result<Child, String> {
    c.stderr(Stdio::piped());
    Command::from(c)
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("{what}: {e}"))
}

/// Sends the process `pid` the signal `name`.
pub fn signal(name: &str, pid: u32) -> Result<(), String> {
    std::process::Command::new("sh")
        .args(["-c", "kill -\"$0\" \"$1\"", name, &pid.to_string()])
        .status()
        .map(|_| ())
        .map_err(|e| format!("sh: {e}"))
}

/// Waits until `child` says a line that begins with `sign` on its stderr, which is
/// then read on, so that it never waits on a full pipe. Err: all it said instead.
pub async fn until_said(child: &mut Child, sign: &str) -> Result<(), String> {
    says_on(child, sign).await.map(|_| ())
}

/// [`until_said`], with all that it says until it ends.
async fn says_on(child: &mut Child, sign: &str) -> Result<JoinHandle<String>, String> {
    let stderr = child.stderr.take().ok_or("its stderr is not read")?;
    let mut lines = BufReader::new(stderr).lines();
    let mut said = String::new();
    let says = async {
        while let Ok(Some(line)) = lines.next_line().await {
            said.push_str(&line);
            said.push('\n');
            if line.starts_with(sign) {
                return true;
            }
        }
        false
    };
    if !tokio::time::timeout(WITHIN, says).await.unwrap_or(false) {
        return Err(said);
    }
    Ok(tokio::spawn(async move {
        while let Ok(Some(line)) = lines.next_line().await {
            said.push_str(&line);
            said.push('\n');
        }
        said
    }))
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
    # As they came they are open in the program too, and in all it starts.
    for fd in fds:
        os.close(fd)
    for n, fd in enumerate(high):
        os.dup2(fd, 3 + n)
    os.environ |= {"LISTEN_PID": str(os.getpid()), "LISTEN_FDS": str(len(fds)),
                   "LISTEN_FDNAMES": names.decode()}
    os.execvp(program[0], program)

{"sockets": sockets, "start": start}[sys.argv[1]](*sys.argv[2:])
"#;
