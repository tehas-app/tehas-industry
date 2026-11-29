//! Runs a program: real, or a fake in the tests.

use std::io;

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
/// in a few words.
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
}
