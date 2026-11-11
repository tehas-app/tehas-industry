//! The fake host for the host tests, `testing::fake_host` on industry's
//! `Runner`, and a prompt that answers from a script.

#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::io;
use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use industry::backend::Output;
use industry::create::Runner;
use industry::host::prompt::Prompt;
use testing::fake_host::{self, Reply};
use testing::fake_http;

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

/// The installation token [`GitHub`] mints.
pub const MINTED: &str = "ghs_minted_by_the_fake";

/// A fake GitHub: it mints [`MINTED`] for any installation, and answers
/// `METHOD path` what a test sets; anything else is 404.
#[derive(Clone)]
pub struct GitHub {
    fake: fake_http::Fake,
    answers: Arc<Mutex<HashMap<String, fake_http::Answer>>>,
}

impl Default for GitHub {
    fn default() -> GitHub {
        let answers: Arc<Mutex<HashMap<String, fake_http::Answer>>> = Arc::default();
        let table = answers.clone();
        let fake = fake_http::start_with(move |s| {
            let key = format!("{} {}", s.method, s.path);
            if let Some(a) = table.lock().unwrap().get(&key) {
                return a.clone();
            }
            if s.method == "POST" && s.path.ends_with("/access_tokens") {
                return fake_http::Answer::new(
                    201,
                    format!(r#"{{"token":"{MINTED}","expires_at":"2099-01-01T00:00:00Z"}}"#),
                );
            }
            fake_http::Answer::new(404, "")
        });
        GitHub { fake, answers }
    }
}

impl GitHub {
    /// `line` (`METHOD path`) answers `status` with `body`.
    pub fn set(&self, line: &str, status: u16, body: &str) {
        self.answers
            .lock()
            .unwrap()
            .insert(line.to_owned(), fake_http::Answer::new(status, body));
    }

    pub fn url(&self) -> String {
        self.fake.url.clone()
    }

    /// Every request so far.
    pub fn seen(&self) -> Vec<fake_http::Seen> {
        self.fake.seen()
    }

    /// `METHOD path` of every request so far.
    pub fn lines(&self) -> Vec<String> {
        self.seen().iter().map(fake_http::Seen::line).collect()
    }
}
