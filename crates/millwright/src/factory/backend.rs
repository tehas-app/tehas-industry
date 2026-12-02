//! The tehas adapter's way onto a factory's host: ssh, as the factory's
//! user, with the factory's settings loaded as a login would. [`Ssh`] is
//! millwright's [`Backend`], so every `tehas` command the adapter runs is
//! named by factory-api's `Factory` and never spelled in millwright. The
//! GAP reads of the factory's files ([`Ssh::shell`], #2027) and `tehasbot
//! clean` go over the same login.

use std::future::Future;
use std::io;
use std::pin::pin;
use std::process::{Command, Stdio};
use std::task::{Context, Poll, Waker};

use factory_api::factory::{Backend, Output, quote};

use super::{Env, Read, capture, code_of, say};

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
    /// reads (#2027) and [`Ssh::tehasbot`] use it; a `tehas` command goes
    /// through [`Backend::run`].
    pub(super) fn shell(&self, remote: &str) -> Command {
        let mut c = self.login();
        c.arg(format!("source ~/tehas/env.sh; {remote}"));
        c
    }

    /// `tehasbot <args>`, a command of the factory API that is not `tehas`'s
    /// (host/docs/api.md, "tehasbot clean"), each argument quoted: its exit
    /// and its standard output, its stderr ours. No time limit, since a
    /// clean that is cut off stops between steps it would have finished.
    pub(super) fn tehasbot(&self, args: &[String]) -> Read {
        let words: Vec<String> = args.iter().map(|a| quote(a)).collect();
        let mut cmd = self.shell(&format!("tehas/bin/tehasbot {}", words.join(" ")));
        cmd.stdin(Stdio::null()).stderr(Stdio::inherit());
        match cmd.output() {
            Ok(o) => Read {
                code: code_of(o.status),
                out: String::from_utf8_lossy(&o.stdout).into_owned(),
            },
            Err(e) => {
                say(format!("ssh: {e}"));
                Read {
                    code: 127,
                    out: String::new(),
                }
            }
        }
    }
}

impl Backend for Ssh<'_> {
    /// `tehas <args>`, bounded as every read the adapter captures. The
    /// command runs here, and the future is
    /// ready when it is returned. Its stderr has gone to ours already (or
    /// nowhere, quiet), so `Output::stderr` is left empty, and the status is
    /// the code the adapter exits with: a signal is 128 and its number.
    fn run(
        &self,
        _factory: &str,
        args: &[String],
    ) -> impl Future<Output = io::Result<Output>> + Send {
        let mut cmd = self.shell(&tehas_line(args));
        let r = capture(&mut cmd, None, self.quiet);
        std::future::ready(Ok(Output {
            status: Some(i32::from(r.code)),
            stdout: r.out.into_bytes(),
            stderr: String::new(),
            stderr_bytes: 0,
        }))
    }
}

/// `tehas <args>` as a line for the far side's shell, each argument quoted:
/// some carry free text (a limit's reason, a host message), and ssh hands
/// the line to a shell. Paths are relative to the factory user's home.
fn tehas_line(args: &[String]) -> String {
    let words: Vec<String> = args.iter().map(|a| quote(a)).collect();
    format!("tehas/bin/tehas {}", words.join(" "))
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
    match settled(f) {
        Some(o) => read(&o),
        None => Read {
            code: 1,
            out: String::new(),
        },
    }
}

/// The factory's answer, when it gave one: exit 0, or its 3 (no, or not
/// yet), each with the answer printed whole. None for a command that
/// failed or ran out of time, whose output may be cut, so it is not shown.
pub(super) fn answer(f: impl Future<Output = io::Result<Output>>) -> Option<Read> {
    settled(f).filter(Output::answered).map(|o| read(&o))
}

/// The command's output, or None, said on stderr, when it did not run.
fn settled(f: impl Future<Output = io::Result<Output>>) -> Option<Output> {
    match now(f).unwrap_or_else(|| Err(io::Error::other("the factory did not answer at once"))) {
        Ok(o) => Some(o),
        Err(e) => {
            say(e);
            None
        }
    }
}

fn read(o: &Output) -> Read {
    Read {
        code: o.status.and_then(|c| u8::try_from(c).ok()).unwrap_or(1),
        out: String::from_utf8_lossy(&o.stdout).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use testing::{TestDir, write_exe};

    /// A word with every shell meaning reaches the factory's `tehas` as one
    /// argument, unchanged, as the far side's shell reads the line.
    #[test]
    fn a_word_with_shell_meaning_reaches_tehas_as_one_word() {
        let home = TestDir::new("millwright-ssh-line");
        write_exe(
            &home.join("tehas").join("bin").join("tehas"),
            "#!/bin/sh\nprintf '%s\\0' \"$@\"\n",
        );
        let word = "a'b ; $(id) `id` \"c\"\nnext line";
        let args = ["limit".to_owned(), word.to_owned(), String::new()];
        let out = Command::new("bash")
            .arg("-c")
            .arg(super::tehas_line(&args))
            .current_dir(&*home)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!("limit\0{word}\0\0")
        );
    }
}
