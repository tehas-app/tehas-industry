//! A fake host for the host tests: answers by the start of a command line,
//! every call recorded, and a prompt that answers from a script.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::time::Duration;

use industry::backend::Output;
use industry::create::Runner;
use industry::host::prompt::Prompt;

/// A command line and the environment it was given.
pub type WithEnv = (String, Vec<(String, String)>);

#[derive(Default)]
pub struct Host {
    answers: RefCell<BTreeMap<String, (i32, String)>>,
    /// Answers that hold until a command starting so has run.
    until: RefCell<Vec<(String, String, i32, String)>>,
    pub calls: RefCell<Vec<String>>,
    /// Standard input given, by the line it was given to.
    pub inputs: RefCell<Vec<(String, String)>>,
    pub envs: RefCell<Vec<WithEnv>>,
    /// Answers for any line that has the text, before the others.
    containing: RefCell<Vec<(String, i32, String)>>,
    /// The bound each `ask_within` was given, by its line.
    pub bounds: RefCell<Vec<(String, Duration)>>,
}

impl Host {
    pub fn answer(&self, starts: &str, status: i32, stdout: &str) {
        self.answers
            .borrow_mut()
            .insert(starts.to_owned(), (status, stdout.to_owned()));
    }

    /// Any line with `text` in it answers so.
    pub fn answer_containing(&self, text: &str, status: i32, stdout: &str) {
        self.containing
            .borrow_mut()
            .push((text.to_owned(), status, stdout.to_owned()));
    }

    /// `starts` answers so until a command starting with `ran` has run.
    pub fn until(&self, ran: &str, starts: &str, status: i32, stdout: &str) {
        self.until.borrow_mut().push((
            ran.to_owned(),
            starts.to_owned(),
            status,
            stdout.to_owned(),
        ));
    }

    pub fn ran(&self, starts: &str) -> bool {
        self.calls.borrow().iter().any(|c| c.starts_with(starts))
    }

    pub fn count(&self, starts: &str) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|c| c.starts_with(starts))
            .count()
    }

    pub fn input_of(&self, starts: &str) -> Option<String> {
        self.inputs
            .borrow()
            .iter()
            .find(|(l, _)| l.starts_with(starts))
            .map(|(_, t)| t.clone())
    }

    fn reply(&self, line: &str) -> Output {
        let calls = self.calls.borrow();
        if let Some((_, status, stdout)) = self
            .containing
            .borrow()
            .iter()
            .rev()
            .find(|(t, _, _)| line.contains(t.as_str()))
        {
            return out(*status, stdout);
        }
        for (ran, starts, status, stdout) in self.until.borrow().iter() {
            if line.starts_with(starts.as_str())
                && !calls.iter().any(|c| c.starts_with(ran.as_str()))
            {
                return out(*status, stdout);
            }
        }
        let answers = self.answers.borrow();
        let best = answers
            .iter()
            .filter(|(k, _)| line.starts_with(k.as_str()))
            .max_by_key(|(k, _)| k.len());
        match best {
            Some((_, (status, stdout))) => out(*status, stdout),
            None => out(0, ""),
        }
    }

    fn call(&self, program: &str, args: &[String]) -> Output {
        let line = format!("{program} {}", args.join(" "));
        let o = self.reply(&line);
        self.calls.borrow_mut().push(line);
        o
    }
}

fn out(status: i32, stdout: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: if status == 0 {
            String::new()
        } else {
            "failed".to_owned()
        },
    }
}

impl Runner for Host {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Ok(self.call(program, args))
    }

    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        self.bounds
            .borrow_mut()
            .push((format!("{program} {}", args.join(" ")), bound));
        Ok(self.call(program, args))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Ok(self.call(program, args))
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.envs
            .borrow_mut()
            .push((format!("{program} {}", args.join(" ")), env.to_vec()));
        Ok(self.call(program, args))
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.envs
            .borrow_mut()
            .push((format!("{program} {}", args.join(" ")), env.to_vec()));
        Ok(self.call(program, args))
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let line = format!("{program} {}", args.join(" "));
        self.inputs
            .borrow_mut()
            .push((line, String::from_utf8_lossy(stdin).into_owned()));
        Ok(self.call(program, args))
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
