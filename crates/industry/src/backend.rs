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
        let home = format!("/home/{}", self.user);
        let mut out: Vec<String> = [
            "exec", factory, "--cwd", &home, "--", "runuser", "-u", &self.user, "--",
        ]
        .map(str::to_owned)
        .to_vec();
        // The factory user's own command; /usr/local/bin/tehas is only the
        // login wrapper for other accounts.
        out.push(format!("{home}/tehas/bin/tehas"));
        out.extend(args.iter().cloned());
        out
    }
}

impl Backend for Incus {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        let child = Command::new("incus")
            .args(self.args(factory, args))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| io::Error::new(e.kind(), format!("incus: {e}")))?;
        let out = tokio::time::timeout(RUN_TIMEOUT, child.wait_with_output())
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "no answer in time"))??;
        Ok(Output {
            status: out.status.code(),
            stdout: out.stdout,
            stderr: first_line(&out.stderr),
        })
    }
}

/// The first line of `bytes`, cut to `STDERR_MAX` characters.
pub fn first_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    line.trim().chars().take(STDERR_MAX).collect()
}
