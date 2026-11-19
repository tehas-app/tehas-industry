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

    /// The command worked and its answer, printed, is no or not yet: exit 3
    /// from tehas 1.0 (its contract's "Exit statuses"), exit 1 before it.
    /// `tehas status --json` says so when it is stale or `fail`, and `tehas
    /// drain` while cycles still run. In 1.0, 1 means the command failed, so a
    /// 1 that printed no object is a failure either way.
    pub fn not_yet(&self) -> bool {
        matches!(self.status, Some(1 | 3))
    }

    /// Exit 0, or [`Output::not_yet`]: the answer is printed.
    pub fn answered(&self) -> bool {
        self.ok() || self.not_yet()
    }

    /// `tehas status --json` prints its object and exits [`Output::not_yet`]
    /// when the status is stale or the state is `fail`: the command ran, the
    /// answer is "not yet". Any other exit prints no object.
    pub fn status(&self) -> Result<Status, String> {
        if !self.answered() {
            return Err(self.failure());
        }
        let text = std::str::from_utf8(&self.stdout).map_err(|_| "not UTF-8".to_owned())?;
        match Status::parse(text) {
            Ok(status) => Ok(status),
            // A "not yet" with no object is a plain refusal; its message helps more.
            Err(_) if self.not_yet() => Err(self.failure()),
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

    /// Run `tehasbot refresh --pr <pr>` as the factory's user: ask it to
    /// refresh one pull request (`control::refresh`). A backend that cannot
    /// says so, and the ask is made again next turn.
    fn refresh(&self, factory: &str, pr: u64) -> impl Future<Output = io::Result<Output>> + Send {
        let _ = (factory, pr);
        async {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "this backend runs no tehasbot refresh",
            ))
        }
    }

    /// Run `tehas start <issue> --json` as the factory's user: approve the
    /// issue from the host, for the factory's next poll (feature
    /// `host-start`). A backend that cannot says so, and nothing starts.
    fn start(&self, factory: &str, issue: u64) -> impl Future<Output = io::Result<Output>> + Send {
        let _ = (factory, issue);
        async {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "this backend runs no tehas start",
            ))
        }
    }

    /// Run `tehas disk [--full] --json` as the factory's user. A backend
    /// with no bound of its own for the walk runs it as any other command.
    fn disk(&self, factory: &str, full: bool) -> impl Future<Output = io::Result<Output>> + Send
    where
        Self: Sync,
    {
        let args = factory_api::disk::disk_args(full);
        async move { self.run(factory, &args).await }
    }
}

/// Why `factory disk` printed no reading.
#[derive(Debug, PartialEq, Eq)]
pub enum DiskUnread {
    /// The factory's `tehas api --json` does not name `disk`.
    Lacks,
    /// A command did not answer, failed, or printed what does not read.
    Failed(String),
}

/// The factory's disk by its own `tehas disk [--full] --json`, as the lines
/// of [`factory_api::disk`]. Asked only of a factory whose `tehas api`
/// names [`factory_api::DISK`]; nothing else runs in the machine.
pub async fn read_disk<B: Backend + Sync>(
    backend: &B,
    factory: &str,
    full: bool,
) -> Result<Vec<String>, DiskUnread> {
    let failed = DiskUnread::Failed;
    let api = backend
        .run(factory, &["api".to_owned(), "--json".to_owned()])
        .await
        .map_err(|e| failed(format!("tehas api: {e}")))?;
    if !api.ok() {
        return Err(failed(format!("tehas api: {}", api.failure())));
    }
    let api = std::str::from_utf8(&api.stdout)
        .map_err(|_| failed("tehas api: its answer is not UTF-8".to_owned()))
        .and_then(|t| {
            factory_api::Api::parse(t.trim()).map_err(|e| failed(format!("tehas api: {e}")))
        })?;
    if !api.has(factory_api::DISK) {
        return Err(DiskUnread::Lacks);
    }
    let shown = format!("tehas {}", factory_api::disk::disk_args(full).join(" "));
    let out = backend
        .disk(factory, full)
        .await
        .map_err(|e| failed(format!("{shown}: {e}")))?;
    if !out.ok() {
        return Err(failed(format!("{shown}: {}", out.failure())));
    }
    let text = std::str::from_utf8(&out.stdout)
        .map_err(|_| failed(format!("{shown}: its answer is not UTF-8")))?;
    factory_api::disk::Disk::parse(text.trim())
        .map(|d| d.lines())
        .map_err(|e| failed(format!("{shown}: {e}")))
}

/// The system part of the `PATH` a factory command run by industry gets,
/// after the factory's own `tehas/shim` and `tehas/bin`.
const FACTORY_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// A command that takes longer is taken as no answer. Reading makes no
/// network call and takes no lock, so this is generous.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(20);

/// How long `tehasbot refresh --pr N` may take. Its own calls to GitHub wait
/// up to 20 s, and the exec into the machine comes on top.
pub const REFRESH_TIMEOUT: Duration = Duration::from_secs(30);

/// How long `tehas start <issue>` may take. It reads the issue from GitHub
/// once and writes one row of the state store.
pub const START_TIMEOUT: Duration = Duration::from_secs(30);

/// `tehas disk --full` walks the factory's home, each outside call bounded
/// by the factory's `TEHAS_DISK_WAIT` and each walk by twice it, so this is
/// generous.
pub const DISK_TIMEOUT: Duration = Duration::from_secs(300);

/// The cleaner removes build output and prunes Docker, so it can run for a
/// while on a full host.
pub const CLEAN_TIMEOUT: Duration = Duration::from_secs(1800);

/// The most of standard error kept for the log.
const STDERR_MAX: usize = 200;

/// One Incus system container per factory, named after the project, with
/// the factory's user in `/home/<user>` (spec, "`incus`").
#[derive(Clone)]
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

    /// The arguments after `incus` for `cmd` as the factory's user, in its
    /// home. No shell: each argument reaches the command as it is.
    pub fn command_args(&self, factory: &str, cmd: &[&str]) -> Vec<String> {
        let mut out = self.as_user(factory);
        out.extend(cmd.iter().map(|a| (*a).to_owned()));
        out
    }

    /// The arguments after `incus` for the read of the factory's disk,
    /// `tehas disk [--full] --json`: the factory's own command, never one
    /// of industry's in the machine.
    pub fn disk_args(&self, factory: &str, full: bool) -> Vec<String> {
        self.args(factory, &factory_api::disk::disk_args(full))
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

    /// The arguments after `incus` for `tehasbot refresh --pr <pr>`, with
    /// the factory user's `HOME` as for the cleaner. The ask reads the pull
    /// request with `gh`, which in a factory is the shim under `tehas/shim`
    /// that only a login shell puts on `PATH`, so the `PATH` is given too.
    /// None for a number `factory_api::refresh_pr_args` refuses.
    pub fn refresh_pr_args(&self, factory: &str, pr: u64) -> Option<Vec<String>> {
        let home = self.home();
        let mut out = self.as_user(factory);
        out.extend([
            "env".to_owned(),
            format!("HOME={home}"),
            format!("PATH={home}/tehas/shim:{home}/tehas/bin:{FACTORY_PATH}"),
            format!("{home}/tehas/bin/tehasbot"),
        ]);
        out.extend(factory_api::refresh_pr_args(pr)?);
        Some(out)
    }

    /// The arguments after `incus` for `tehas start <issue> --json`, with
    /// the factory user's `HOME` and `PATH` as for the refresh ask: the start
    /// reads the issue with `gh`, the shim a login shell puts on `PATH`.
    /// None for a number `factory_api::start_args` refuses.
    pub fn start_args(&self, factory: &str, issue: u64) -> Option<Vec<String>> {
        let home = self.home();
        let mut out = self.as_user(factory);
        out.extend([
            "env".to_owned(),
            format!("HOME={home}"),
            format!("PATH={home}/tehas/shim:{home}/tehas/bin:{FACTORY_PATH}"),
            format!("{home}/tehas/bin/tehas"),
        ]);
        out.extend(factory_api::start_args(issue)?);
        Some(out)
    }

    /// Run the factory's cleaner.
    pub async fn clean(&self, factory: &str, dry_run: bool) -> io::Result<Output> {
        incus(&self.clean_args(factory, dry_run), CLEAN_TIMEOUT).await
    }

    /// The factory user's home in its machine.
    pub fn home(&self) -> String {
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

    async fn refresh(&self, factory: &str, pr: u64) -> io::Result<Output> {
        let Some(args) = self.refresh_pr_args(factory, pr) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{pr} is not a pull request number"),
            ));
        };
        incus(&args, REFRESH_TIMEOUT).await
    }

    async fn start(&self, factory: &str, issue: u64) -> io::Result<Output> {
        let Some(args) = self.start_args(factory, issue) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{issue} is not an issue number"),
            ));
        };
        incus(&args, START_TIMEOUT).await
    }

    async fn disk(&self, factory: &str, full: bool) -> io::Result<Output> {
        incus(&self.disk_args(factory, full), DISK_TIMEOUT).await
    }
}

impl crate::liveness::Probe for Incus {
    async fn exec(&self, args: &[String]) -> io::Result<Output> {
        incus(&crate::liveness::exec_args(args), RUN_TIMEOUT).await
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

/// The first line of `bytes`, cut to `STDERR_MAX` characters.
pub fn first_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    line.trim().chars().take(STDERR_MAX).collect()
}
