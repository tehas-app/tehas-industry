//! The fake host for the host tests, `testing::fake_host` on provision's
//! `Runner` with `testing::fake_github_app` as its GitHub, and a prompt that
//! answers from a script.

#![allow(dead_code)]

use std::collections::VecDeque;
use std::io;
use std::ops::Deref;
use std::time::Duration;

use industry::host::prompt::Prompt;
use provision::backend::Output;
use provision::create::Runner;
pub use testing::fake_github_app::{GitHub, MINTED};
use testing::fake_host::{self, Reply};

/// The fake host, with a fake GitHub its runner asks.
#[derive(Default)]
pub struct Host(fake_host::Host, pub GitHub);

impl Deref for Host {
    type Target = fake_host::Host;

    fn deref(&self) -> &fake_host::Host {
        &self.0
    }
}

fn out(reply: Reply) -> io::Result<Output> {
    Ok(Output {
        status: Some(reply.status),
        stderr: if reply.ok() {
            String::new()
        } else {
            "failed".to_owned()
        },
        stdout: reply.stdout,
    })
}

impl Runner for Host {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        out(self.call(program, args))
    }

    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        out(self.call_within(program, args, bound))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        out(self.call(program, args))
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        out(self.call_input(program, args, stdin))
    }

    fn github_api(&self) -> String {
        self.1.url()
    }
}

/// Answers questions from a script; a question past its end is refused, as
/// a preseeded run refuses every one.
#[derive(Default)]
pub struct Script {
    pub lines: VecDeque<String>,
    pub hidden: VecDeque<String>,
    pub asked: Vec<String>,
    pub asked_hidden: Vec<String>,
    pub waits: Vec<String>,
}

impl Prompt for Script {
    fn line(&mut self, question: &str, default: Option<&str>) -> Result<String, String> {
        self.asked.push(question.to_owned());
        match self.lines.pop_front() {
            Some(a) if a.is_empty() => default
                .map(str::to_owned)
                .ok_or_else(|| "no answer".to_owned()),
            Some(a) => Ok(a),
            None => Err(format!("needs an answer: {question}")),
        }
    }

    fn hidden(&mut self, question: &str) -> Result<String, String> {
        self.asked_hidden.push(question.to_owned());
        self.hidden
            .pop_front()
            .ok_or_else(|| format!("needs an answer: {question}"))
    }

    fn wait(&mut self, message: &str) -> Result<(), String> {
        self.waits.push(message.to_owned());
        Ok(())
    }
}
