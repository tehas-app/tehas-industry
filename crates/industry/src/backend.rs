//! How industry reaches a factory: one factory API command, run as the
//! factory's user on its machine (spec, "Backends", `run`). Everything the
//! loop does goes through it.

use std::future::Future;
use std::io;
use std::process::Stdio;
use std::time::Duration;

use factory_api::Status;
use tokio::process::Command;

/// What a command gave back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    /// The exit status; None when a signal ended it.
    pub status: Option<i32>,
    pub stdout: Vec<u8>,
    /// The first line of standard error, for the log.
    pub stderr: String,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.status == Some(0)
    }

    /// `tehas status --json` prints its object and exits 1 when the status is
    /// stale or the state is `fail`: the command ran, the answer is "not
    /// yet". Any other exit prints no object.
    pub fn status(&self) -> Result<Status, String> {
        if !matches!(self.status, Some(0 | 1)) {
            return Err(self.failure());
        }
        let text = std::str::from_utf8(&self.stdout).map_err(|_| "not UTF-8".to_owned())?;
        match Status::parse(text) {
            Ok(status) => Ok(status),
            // Exit 1 with no object is a plain refusal; its message helps more.
            Err(_) if self.status == Some(1) => Err(self.failure()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Why it did not succeed, in a few words for the log.
    pub fn failure(&self) -> String {
        let status = match self.status {
            Some(s) => format!("exit {s}"),
            None => "ended by a signal".to_owned(),
        };
        if self.stderr.is_empty() {
            status
        } else {
            format!("{status}: {}", self.stderr)
        }
    }
}

pub trait Backend {
    /// Run `tehas <args>` as the factory's user on its machine.
    fn run(
        &self,
        factory: &str,
        args: &[String],
    ) -> impl Future<Output = io::Result<Output>> + Send;
}

/// A command that takes longer is taken as no answer. Reading makes no
/// network call and takes no lock, so this is generous.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(20);

/// The read of the disk walks the factory's home with `du`, bounded in the
/// probe at less than this.
pub const DISK_TIMEOUT: Duration = Duration::from_secs(300);

/// The cleaner removes build output and prunes Docker, so it can run for a
/// while on a full host.
pub const CLEAN_TIMEOUT: Duration = Duration::from_secs(1800);

/// How long one step of the guard may take. The guard asks each step twice
/// over: `timeout` runs inside the container so a step that can be interrupted
/// is ended there, and the runner bounds the `incus` child outside it for a
/// step that ignores the TERM. The two are one fact, in [`STEP_SECONDS`], so
/// the outer bound is never shorter than the inner one and a slow prune is
/// never truncated by the wrong clock.
pub const STEP_SECONDS: u64 = 1500;

/// A step of the disk guard on one factory: prunes and pauses, so it can run
/// for as long as the cleaner does, and for the same reason.
pub const GUARD_TIMEOUT: Duration = Duration::from_secs(STEP_SECONDS);

/// The `timeout` the guard puts inside a factory's machine, as its argv asks
/// for it. Kept beside [`GUARD_TIMEOUT`] so the two bounds cannot drift.
pub fn step_timeout() -> String {
    format!("{STEP_SECONDS}")
}

/// The probe `factory disk` runs, the same text the skill's adapter sends
/// over SSH.
const DISK_PROBE: &str = include_str!("../../../skills/millwright/adapters/tehas/disk-probe.sh");

/// What the guard asks the factory's user to run, on its own machine, with
/// `HOME` where tehas expects it. `runuser` is no login, so `HOME` is named
/// for the command that needs it. `factory` names the machine, which the
/// caller knows and this function does not: the same argument list for every
/// factory of one host, so the tests can say what is run.
pub fn as_factory_user(factory: &str, user: &str, home: &str, cmd: &[&str]) -> Vec<String> {
    [
        "exec",
        factory,
        "--cwd",
        home,
        "--",
        "runuser",
        "-u",
        user,
        "--",
        "env",
        &format!("HOME={home}"),
    ]
    .into_iter()
    .map(str::to_owned)
    .chain(cmd.iter().map(|s| (*s).to_owned()))
    .collect()
}

/// `incus exec <factory> --user root -- nice -n 19 timeout <STEP_SECONDS> <cmd>`:
/// the guard reaches Docker and a container's processes as root, which the
/// factory's user cannot. Nothing a person typed reaches the shell here; each
/// argument goes to `incus` as it is. `timeout` is inside the container, so a
/// step that can be interrupted is ended there; the caller bounds `incus`
/// itself with [`Runner::ask_bound`] at [`GUARD_TIMEOUT`], which is the same
/// number, so neither bound truncates the other.
pub fn as_root(factory: &str, cmd: &[&str]) -> Vec<String> {
    let timeout = step_timeout();
    let mut out = [
        "exec", factory, "--user", "root", "--", "nice", "-n", "19", "timeout", &timeout,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<String>>();
    out.extend(cmd.iter().map(|s| (*s).to_owned()));
    out
}

/// What the guard asks the factory's user to run, on its own machine, as a
/// step: the same argv as [`as_factory_user`], with `nice` and `timeout` in
/// front of it as [`as_root`] has them. The one step of the guard that runs as
/// the factory's user is the cleaner removing work dirs from a machine that is
/// already full, which is the last thing that should run at normal priority
/// and the one that must be allowed to finish.
pub fn as_root_step(factory: &str, user: &str, home: &str, cmd: &[&str]) -> Vec<String> {
    let timeout = step_timeout();
    let mut out = [
        "exec",
        factory,
        "--cwd",
        home,
        "--",
        "runuser",
        "-u",
        user,
        "--",
        "env",
        &format!("HOME={home}"),
        "nice",
        "-n",
        "19",
        "timeout",
        &timeout,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<String>>();
    out.extend(cmd.iter().map(|s| (*s).to_owned()));
    out
}

/// One run of a program as root inside a factory's machine, with `timeout`
/// around it: the guard's Docker steps, which a wedged daemon can hold. The
/// guard asks them through `Runner::ask_bound` with [`GUARD_TIMEOUT`], which
/// is the same bound as the `timeout` [`as_root`] prints inside the container.
pub async fn root_cmd(factory: &str, cmd: &[&str]) -> io::Result<Output> {
    incus(&as_root(factory, cmd), GUARD_TIMEOUT).await
}

/// One run of a program as the factory's user on its own machine: tehas, run
/// the way [`Backend::run`] runs it, for the two verbs the guard needs.
pub async fn user_cmd(user: &str, factory: &str, cmd: &[&str]) -> io::Result<Output> {
    let home = format!("/home/{user}");
    incus(&as_factory_user(factory, user, &home, cmd), GUARD_TIMEOUT).await
}

/// The most of standard error kept for the log.
const STDERR_MAX: usize = 200;

/// One Incus system container per factory, named after the project, with
/// the factory's user in `/home/<user>` (spec, "`incus`").
pub struct Incus {
    pub user: String,
}

impl Incus {
    /// The arguments after `incus`. No shell is involved: each argument
    /// reaches tehas as it is.
    pub fn args(&self, factory: &str, args: &[String]) -> Vec<String> {
        let home = self.home();
        let mut out = self.as_user(factory);
        // The factory user's own command; /usr/local/bin/tehas is only the
        // login wrapper for other accounts.
        out.push(format!("{home}/tehas/bin/tehas"));
        out.extend(args.iter().cloned());
        out
    }

    /// The arguments after `incus` for the read of the factory's disk. The
    /// probe is a fixed text; nothing foreman wrote reaches the shell.
    pub fn disk_args(&self, factory: &str, full: bool) -> Vec<String> {
        let mut out = self.as_user(factory);
        out.extend(
            [
                "bash",
                "-c",
                DISK_PROBE,
                "disk-probe",
                &self.home(),
                if full { "full" } else { "brief" },
            ]
            .map(str::to_owned),
        );
        out
    }

    /// The arguments after `incus` for one run of the factory's cleaner.
    /// `runuser` keeps root's `HOME`, and the cleaner reads its settings from
    /// under the factory user's.
    pub fn clean_args(&self, factory: &str, dry_run: bool) -> Vec<String> {
        let home = self.home();
        let mut out = self.as_user(factory);
        out.extend(
            [
                "env".to_owned(),
                format!("HOME={home}"),
                format!("{home}/tehas/bin/tehasbot"),
                "clean".to_owned(),
            ]
            .into_iter()
            .chain(dry_run.then(|| "--dry-run".to_owned())),
        );
        out
    }

    /// Read the factory's disk.
    pub async fn disk(&self, factory: &str, full: bool) -> io::Result<Output> {
        incus(&self.disk_args(factory, full), DISK_TIMEOUT).await
    }

    /// Run the factory's cleaner.
    pub async fn clean(&self, factory: &str, dry_run: bool) -> io::Result<Output> {
        incus(&self.clean_args(factory, dry_run), CLEAN_TIMEOUT).await
    }

    fn home(&self) -> String {
        format!("/home/{}", self.user)
    }

    fn as_user(&self, factory: &str) -> Vec<String> {
        let home = self.home();
        [
            "exec", factory, "--cwd", &home, "--", "runuser", "-u", &self.user, "--",
        ]
        .map(str::to_owned)
        .to_vec()
    }
}

impl Backend for Incus {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        incus(&self.args(factory, args), RUN_TIMEOUT).await
    }
}

async fn incus(args: &[String], timeout: Duration) -> io::Result<Output> {
    let child = Command::new("incus")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| io::Error::new(e.kind(), format!("incus: {e}")))?;
    let out = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "no answer in time"))??;
    Ok(Output {
        status: out.status.code(),
        stdout: out.stdout,
        stderr: first_line(&out.stderr),
    })
}

/// The longest line the guard keeps of what a step printed, so one Docker
/// error cannot fill the journal.
const SHOWN_MAX: usize = 200;

/// The first line of `bytes` that is not blank, cut to [`SHOWN_MAX`] characters,
/// for the journal. A step of the guard answers nothing structured, so this is
/// the whole of what is kept of its output.
pub fn first_meaningful(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    line.trim().chars().take(SHOWN_MAX).collect()
}

/// The first line of `bytes`, cut to `STDERR_MAX` characters.
pub fn first_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    line.trim().chars().take(STDERR_MAX).collect()
}
