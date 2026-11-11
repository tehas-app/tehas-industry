//! A fake host that answers command lines and records every call. It answers
//! by the start of a line, longest match first, and keeps what each command
//! was given: the joined line, the raw arguments, the standard input, the
//! environment and the time bound. It also keeps what `tee <file>` was given
//! and hands it back to `cat <file>`, as a host would.
//!
//! fleet and industry each have a runner trait of their own, so this fake
//! knows neither: a crate's test wraps it and turns a [`Reply`] into its
//! `Output`. That keeps `testing` free of the crates it serves.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// A command line and the environment it was given.
pub type WithEnv = (String, Vec<(String, String)>);

/// What the host answered a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub status: i32,
    pub stdout: Vec<u8>,
}

impl Reply {
    pub fn ok(&self) -> bool {
        self.status == 0
    }
}

#[derive(Default)]
pub struct Host {
    answers: RefCell<BTreeMap<String, (i32, String)>>,
    /// Answers that hold until a command starting so has run.
    until: RefCell<Vec<(String, String, i32, String)>>,
    /// Answers for any line that has the text, before the others.
    containing: RefCell<Vec<(String, i32, String)>>,
    /// What `tee <file>` was given, by file.
    disk: RefCell<BTreeMap<String, Vec<u8>>>,
    /// Every call, as its program and arguments joined by spaces.
    pub calls: RefCell<Vec<String>>,
    /// Each call's program and arguments as given, before they are joined.
    pub argvs: RefCell<Vec<(String, Vec<String>)>>,
    /// Standard input given, by the line it was given to.
    pub inputs: RefCell<Vec<(String, Vec<u8>)>>,
    pub envs: RefCell<Vec<WithEnv>>,
    /// The bound each bounded call was given, by its line.
    pub bounds: RefCell<Vec<(String, Duration)>>,
}

fn line_of(program: &str, args: &[String]) -> String {
    format!("{program} {}", args.join(" "))
}

impl Host {
    /// A line starting with `starts` answers so. The longest match wins.
    pub fn answer(&self, starts: &str, status: i32, stdout: &str) {
        self.answers
            .borrow_mut()
            .insert(starts.to_owned(), (status, stdout.to_owned()));
    }

    /// Any line with `text` in it answers so, before the other answers. The
    /// latest one given wins.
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

    /// The standard input of the first call whose line starts so.
    pub fn input_of(&self, starts: &str) -> Option<Vec<u8>> {
        self.inputs
            .borrow()
            .iter()
            .find(|(l, _)| l.starts_with(starts))
            .map(|(_, t)| t.clone())
    }

    /// `input_of`, as text.
    pub fn input_text(&self, starts: &str) -> Option<String> {
        self.input_of(starts)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// The environment of the first call whose line starts so.
    pub fn env_of(&self, starts: &str) -> Option<Vec<(String, String)>> {
        self.envs
            .borrow()
            .iter()
            .find(|(l, _)| l.starts_with(starts))
            .map(|(_, e)| e.clone())
    }

    /// What the host holds at `file`, from `tee`.
    pub fn file(&self, file: &Path) -> Option<Vec<u8>> {
        self.disk.borrow().get(&file.display().to_string()).cloned()
    }

    fn reply(&self, line: &str, args: &[String]) -> Reply {
        let out = |status: i32, stdout: &[u8]| Reply {
            status,
            stdout: stdout.to_vec(),
        };
        if let Some((_, status, stdout)) = self
            .containing
            .borrow()
            .iter()
            .rev()
            .find(|(t, _, _)| line.contains(t.as_str()))
        {
            return out(*status, stdout.as_bytes());
        }
        let calls = self.calls.borrow();
        for (ran, starts, status, stdout) in self.until.borrow().iter() {
            if line.starts_with(starts.as_str())
                && !calls.iter().any(|c| c.starts_with(ran.as_str()))
            {
                return out(*status, stdout.as_bytes());
            }
        }
        let answers = self.answers.borrow();
        let best = answers
            .iter()
            .filter(|(k, _)| line.starts_with(k.as_str()))
            .max_by_key(|(k, _)| k.len());
        if let Some((_, (status, stdout))) = best {
            return out(*status, stdout.as_bytes());
        }
        if let Some(i) = args.iter().position(|a| a == "cat")
            && let Some(file) = args.get(i + 1)
            && let Some(bytes) = self.disk.borrow().get(file)
        {
            return out(0, bytes);
        }
        out(0, b"")
    }

    /// Answers a command and records it.
    pub fn call(&self, program: &str, args: &[String]) -> Reply {
        let line = line_of(program, args);
        let reply = self.reply(&line, args);
        self.calls.borrow_mut().push(line);
        self.argvs
            .borrow_mut()
            .push((program.to_owned(), args.to_vec()));
        reply
    }

    /// `call`, recording the environment it was given.
    pub fn call_env(&self, program: &str, args: &[String], env: &[(String, String)]) -> Reply {
        self.envs
            .borrow_mut()
            .push((line_of(program, args), env.to_vec()));
        self.call(program, args)
    }

    /// `call`, recording the bound it was given.
    pub fn call_within(&self, program: &str, args: &[String], bound: Duration) -> Reply {
        self.bounds
            .borrow_mut()
            .push((line_of(program, args), bound));
        self.call(program, args)
    }

    /// `call`, recording its standard input. A `tee <file>` that succeeds
    /// keeps the input as that file's content.
    pub fn call_input(&self, program: &str, args: &[String], stdin: &[u8]) -> Reply {
        self.inputs
            .borrow_mut()
            .push((line_of(program, args), stdin.to_vec()));
        let reply = self.call(program, args);
        if reply.ok()
            && let Some(i) = args.iter().position(|a| a == "tee")
            && let Some(file) = args.get(i + 1)
        {
            self.disk.borrow_mut().insert(file.clone(), stdin.to_vec());
        }
        reply
    }
}
