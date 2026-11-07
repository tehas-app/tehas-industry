//! A fake host for the fleet tests: a copy of the command-recording fake in
//! `crates/industry/tests/common/mod.rs`, on fleet's own `Runner`. It
//! answers by the start of a command line and records every call, as the
//! joined line and as its raw arguments. It also keeps what `tee` was given
//! and hands it back to `cat` of the same file, as a host would.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use fleet::hex::hex;
use fleet::layout::Layout;
use fleet::run::{Output, Runner};

/// A command line and the environment it was given.
pub type WithEnv = (String, Vec<(String, String)>);

#[derive(Default)]
pub struct Host {
    answers: RefCell<BTreeMap<String, (i32, String)>>,
    /// Answers that hold until a command starting so has run.
    until: RefCell<Vec<(String, String, i32, String)>>,
    pub calls: RefCell<Vec<String>>,
    /// Each call's program and arguments as given, before they are joined.
    pub argvs: RefCell<Vec<(String, Vec<String>)>>,
    /// Standard input given, by the line it was given to.
    pub inputs: RefCell<Vec<(String, Vec<u8>)>>,
    pub envs: RefCell<Vec<WithEnv>>,
    /// Answers for any line that has the text, before the others.
    containing: RefCell<Vec<(String, i32, String)>>,
    /// What `tee <file>` was given, by file.
    disk: RefCell<BTreeMap<String, Vec<u8>>>,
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

    pub fn input_of(&self, starts: &str) -> Option<Vec<u8>> {
        self.inputs
            .borrow()
            .iter()
            .find(|(l, _)| l.starts_with(starts))
            .map(|(_, t)| t.clone())
    }

    /// What the host holds at `file`, from `tee`.
    pub fn file(&self, file: &Path) -> Option<Vec<u8>> {
        self.disk.borrow().get(&file.display().to_string()).cloned()
    }

    fn reply(&self, line: &str, args: &[String]) -> Output {
        let calls = self.calls.borrow();
        if let Some((_, status, stdout)) = self
            .containing
            .borrow()
            .iter()
            .rev()
            .find(|(t, _, _)| line.contains(t.as_str()))
        {
            return out(*status, stdout.as_bytes());
        }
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

    fn call(&self, program: &str, args: &[String]) -> Output {
        let line = format!("{program} {}", args.join(" "));
        let o = self.reply(&line, args);
        self.calls.borrow_mut().push(line);
        self.argvs
            .borrow_mut()
            .push((program.to_owned(), args.to_vec()));
        o
    }

    /// `call`, and the environment it was given, by its line.
    fn call_env(&self, program: &str, args: &[String], env: &[(String, String)]) -> Output {
        let line = format!("{program} {}", args.join(" "));
        self.envs.borrow_mut().push((line, env.to_vec()));
        self.call(program, args)
    }

    /// The environment of the first call whose line starts so.
    pub fn env_of(&self, starts: &str) -> Option<Vec<(String, String)>> {
        self.envs
            .borrow()
            .iter()
            .find(|(l, _)| l.starts_with(starts))
            .map(|(_, e)| e.clone())
    }

    /// Fails the test when any command, argument, standard input or
    /// environment value the host was given holds `key`, raw or as hex.
    pub fn assert_never_given(&self, key: &[u8]) {
        let text = hex(key);
        let holds = |b: &[u8]| {
            b.windows(key.len()).any(|w| w == key)
                || b.windows(text.len()).any(|w| w == text.as_bytes())
        };
        for c in self.calls.borrow().iter() {
            assert!(!holds(c.as_bytes()), "a command holds the key: {c}");
        }
        for (p, args) in self.argvs.borrow().iter() {
            for a in std::iter::once(p).chain(args) {
                assert!(!holds(a.as_bytes()), "an argument holds the key: {a}");
            }
        }
        for (l, stdin) in self.inputs.borrow().iter() {
            assert!(!holds(stdin), "the standard input of {l} holds the key");
        }
        for (l, env) in self.envs.borrow().iter() {
            for (k, v) in env {
                assert!(!holds(v.as_bytes()), "{k} for {l} holds the key");
            }
        }
    }
}

fn out(status: i32, stdout: &[u8]) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.to_vec(),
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

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Ok(self.call(program, args))
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let line = format!("{program} {}", args.join(" "));
        self.inputs.borrow_mut().push((line, stdin.to_vec()));
        let o = self.call(program, args);
        if o.ok()
            && let Some(i) = args.iter().position(|a| a == "tee")
            && let Some(file) = args.get(i + 1)
        {
            self.disk.borrow_mut().insert(file.clone(), stdin.to_vec());
        }
        Ok(o)
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        Ok(self.call_env(program, args, env))
    }

    fn run_last_error(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        Ok(self.call_env(program, args, env))
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        Ok(self.call_env(program, args, env))
    }
}

/// The host as the fleet sees it from the laptop.
pub const TARGET: &str = "admin@tehas-host";

/// The system layout: the plan file's path on a real host. The fake keeps
/// files in memory, so nothing is written there.
pub fn host() -> Layout {
    Layout::system()
}

/// A key directory in `dir` holding `industry`'s key with these bytes, at
/// 0600.
pub fn key_in(dir: &Path, industry: &str, bytes: &[u8]) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let keys = dir.join("keys");
    std::fs::create_dir_all(&keys).unwrap();
    let file = fleet::keys::path(&keys, industry);
    std::fs::write(&file, bytes).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    keys
}
