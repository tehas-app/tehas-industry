//! The tehas adapter's way onto a factory's host: ssh, as the factory's
//! user, with the factory's settings loaded as a login would. [`Ssh`] is
//! millwright's [`Backend`], so every `tehas` command the adapter runs is
//! named by factory-api's `Factory` and never spelled in millwright. The
//! GAP reads of the factory's files ([`Ssh::shell`]) go over the same login.

use std::future::Future;
use std::io;
use std::pin::pin;
use std::process::Command;
use std::task::{Context, Poll, Waker};

use factory_api::factory::{Backend, Output};

use super::{Env, Read, capture, say};

/// The factory's host, as `MW_SSH_HOST`, `MW_SSH_USER` and `MW_SSH_KEY`
/// name it. What a command says on stderr goes on to ours, unless `quiet`.
pub(super) struct Ssh<'a> {
    env: &'a Env,
    quiet: bool,
}

impl<'a> Ssh<'a> {
    pub(super) fn new(env: &'a Env, quiet: bool) -> Ssh<'a> {
        Ssh { env, quiet }
    }

    /// ssh to the factory as its user.
    fn login(&self) -> Command {
        let mut c = Command::new("ssh");
        c.args(["-l", self.env.get("MW_SSH_USER")]);
        c.args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=20"]);
        c.args(["-o", "ServerAliveInterval=60"]);
        let key = self.env.get("MW_SSH_KEY");
        if !key.is_empty() {
            let key = match key.strip_prefix('~') {
                Some(rest) => format!("{}{rest}", self.env.get("HOME")),
                None => key.to_owned(),
            };
            c.args(["-i", &key, "-o", "IdentitiesOnly=yes"]);
        }
        c.arg(self.env.get("MW_SSH_HOST"));
        c
    }

    /// A shell line on the factory's host, its settings loaded. Paths are
    /// relative to the factory user's home, where ssh starts. Only the GAP
    /// reads use it; a `tehas` command goes through [`Backend::run`].
    pub(super) fn shell(&self, remote: &str) -> Command {
        let mut c = self.login();
        c.arg(format!("source ~/tehas/env.sh; {remote}"));
        c
    }
}

impl Backend for Ssh<'_> {
    /// `tehas <args>`, bounded as every read the adapter captures. The
    /// arguments are factory-api's words, none with a shell meaning, so they
    /// are joined as they are. The command runs here, and the future is
    /// ready when it is returned. Its stderr has gone to ours already (or
    /// nowhere, quiet), so `Output::stderr` is left empty, and the status is
    /// the code the adapter exits with: a signal is 128 and its number.
    fn run(
        &self,
        _factory: &str,
        args: &[String],
    ) -> impl Future<Output = io::Result<Output>> + Send {
        let mut cmd = self.shell(&format!("tehas/bin/tehas {}", args.join(" ")));
        let r = capture(&mut cmd, None, self.quiet);
        std::future::ready(Ok(Output {
            status: Some(i32::from(r.code)),
            stdout: r.out.into_bytes(),
            stderr: String::new(),
        }))
    }
}

/// The answer of one of [`Ssh`]'s futures, which are ready at once, so one
/// poll settles them; None if one were not.
pub(super) fn now<F: Future>(f: F) -> Option<F::Output> {
    match pin!(f).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(out) => Some(out),
        Poll::Pending => None,
    }
}

/// What a command of [`Ssh`]'s gave, as the adapter reads a capture.
pub(super) fn ran(f: impl Future<Output = io::Result<Output>>) -> Read {
    match now(f).unwrap_or_else(|| Err(io::Error::other("the factory did not answer at once"))) {
        Ok(o) => Read {
            code: o.status.and_then(|c| u8::try_from(c).ok()).unwrap_or(1),
            out: String::from_utf8_lossy(&o.stdout).into_owned(),
        },
        Err(e) => {
            say(e);
            Read {
                code: 1,
                out: String::new(),
            }
        }
    }
}
