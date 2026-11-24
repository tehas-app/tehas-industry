//! Runs a program: real, or a fake in the tests.

use std::io::{self, Write};
use std::process::{Command, Stdio};

/// What a program did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// The exit status; None when a signal ended it.
    pub status: Option<i32>,
    pub stdout: Vec<u8>,
    /// The first line of standard error, for a message.
    pub stderr: String,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.status == Some(0)
    }

    /// Why it failed, in a few words.
    pub fn failure(&self) -> String {
        failure(self.status, &self.stderr)
    }
}

/// Why a program that exited `status`, with `stderr`'s first line, failed,
/// in a few words. A factory's answer through `Backend` is read this way too.
pub(crate) fn failure(status: Option<i32>, stderr: &str) -> String {
    match (status, stderr.trim()) {
        (Some(code), "") => format!("exit {code}"),
        (Some(code), e) => format!("exit {code}: {e}"),
        (None, _) => "ended by a signal".to_owned(),
    }
}

pub trait Runner {
    /// Run quietly and return what it printed.
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output>;
    /// Run with its output on the terminal, for the long steps.
    fn run(&self, program: &str, args: &[String]) -> io::Result<Output>;
    /// `ask`, with `stdin` as its standard input. Bytes go this way, never
    /// in an argument.
    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output>;
    /// `run`, with `env` set for the command. A runner that cannot set it
    /// refuses: run without the environment, a command would go on without
    /// what it was given, such as the `GIT_ASKPASS` that carries a push.
    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        let _ = (program, args, env);
        Err(no_env())
    }
    /// `run_env`, keeping the last line the command printed on standard
    /// error for its failure. A runner that cannot keep it keeps `run_env`.
    fn run_last_error(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.run_env(program, args, env)
    }
    /// `ask`, with `env` set for the command. Refused, as `run_env` is, by
    /// a runner that cannot set it.
    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        let _ = (program, args, env);
        Err(no_env())
    }
    /// The root of GitHub's API that [`crate::github`] asks. A fake points
    /// it at a test's server.
    fn github_api(&self) -> String {
        github_client::API.to_owned()
    }
    /// The code host's site of `repo` (`owner/name`) acting as `reach`,
    /// which [`crate::github`] reads releases and opens the pull request
    /// through: the adapter's, on [`Runner::github_api`]. A fake gives
    /// tehas's fake site over a `World` instead.
    fn code_host_site(
        &self,
        repo: &str,
        reach: github_client::ports::Reach,
    ) -> Result<std::sync::Arc<dyn tehas_ports::Site>, String> {
        crate::github::site(self, repo, reach)
    }
}

fn no_env() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "this runner sets no environment for a command",
    )
}

/// The laptop itself.
pub struct System;

fn captured(program: &str, mut command: Command, stdin: Option<&[u8]>) -> io::Result<Output> {
    command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| io::Error::new(e.kind(), format!("{program}: {e}")))?;
    if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
        pipe.write_all(bytes)?;
    }
    let out = child.wait_with_output()?;
    Ok(Output {
        status: out.status.code(),
        stdout: out.stdout,
        stderr: String::from_utf8_lossy(&out.stderr)
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("")
            .to_owned(),
    })
}

fn with_env(program: &str, args: &[String], env: &[(String, String)]) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    command
}

impl Runner for System {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        captured(program, with_env(program, args, &[]), None)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.run_env(program, args, &[])
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        captured(program, with_env(program, args, &[]), Some(stdin))
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        let status = with_env(program, args, env)
            .stdin(Stdio::null())
            .status()
            .map_err(|e| io::Error::new(e.kind(), format!("{program}: {e}")))?;
        Ok(Output {
            status: status.code(),
            stdout: Vec::new(),
            stderr: String::new(),
        })
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        captured(program, with_env(program, args, env), None)
    }
}
